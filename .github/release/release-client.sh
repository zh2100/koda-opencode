#!/usr/bin/env bash
# The Anomaly release service client, served at https://anoma.ly/release/client.sh.
# Runs in a GitHub Actions job with `permissions: id-token: write`; needs bash,
# curl, jq, split and sha256sum (or shasum). See docs/publishing.md.
#
#   client.sh publish --app <app> --artifact <artifact> --release <release.json> \
#     --target <target>=<path>[=<published name>]... [--existing-target <target>=<file>=<sha256>=<size>]... \
#     [--patches <patches.json>] [--patches-dir <dir>] [--out <manifest.json>] [--verify-downloads]
#   client.sh distribution --app <app> --artifact <artifact> --channel <channel> --entry '<json>'
#   client.sh action --app <app> --artifact <artifact> --channel <channel> --action <name> [--body '<json>']
#
# It trades the job's GitHub OIDC token (which expires within minutes) for a
# one-hour publish session scoped to one app, artifact and channel, uploads in
# parallel (skipping files the service already has), retries with backoff and
# then publishes. `release.json` holds the release fields (channel, version,
# notes_url, distributions, …); the client fills in `targets`. RELEASE is the
# service origin (default https://anoma.ly/release).
set -euo pipefail

RELEASE=${RELEASE:-https://anoma.ly/release}
RELEASE=${RELEASE%/}
SINGLE_LIMIT=$((95 * 1024 * 1024))
PART_SIZE=90m
PARALLEL=${RELEASE_PARALLEL:-4}
ATTEMPTS=6
# The service answers an upload only once it has hashed and stored the file, and
# no bytes flow while it does; only this much silence counts as a stalled request.
SILENCE=300
# Finishing a multipart upload reads the whole file twice and writes it once
# before the service answers, so it is timed as a whole instead.
FINISH_TIME=600
# Whole multipart uploads to try per file: the service forgets an upload as soon
# as it starts finishing it, so a failed finish is never retried as such.
UPLOADS=3

die() { echo "release: $*" >&2; exit 1; }
log() { echo "release: $*" >&2; }

for command in curl jq split; do command -v "$command" > /dev/null || die "needs $command"; done
if command -v sha256sum > /dev/null; then sha256_of() { sha256sum < "$1" | cut -d' ' -f1; }
elif command -v shasum > /dev/null; then sha256_of() { shasum -a 256 < "$1" | cut -d' ' -f1; }
else die "needs sha256sum or shasum"; fi
size_of() { wc -c < "$1" | tr -d ' '; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# request <body file> <curl arguments>: one call to the service with the
# session; writes the body to <body file> and sets STATUS. Network failures,
# 429 and 5xx are retried with exponential backoff; other answers return.
request() {
  local response=$1 attempt=1 delay=2 reason rc
  shift
  while :; do
    rc=0
    STATUS=$(curl -sS --config "$work/session.curl" --connect-timeout 20 --speed-limit 1024 --speed-time "$SILENCE" -o "$response" -w '%{http_code}' "$@") || rc=$?
    if [ "$rc" -eq 0 ]; then
      case "$STATUS" in 429 | 5??) ;; *) return 0 ;; esac
      reason="HTTP $STATUS: $(head -c 300 "$response")"
    else
      reason="curl exit $rc"
    fi
    [ "$attempt" -lt "$ATTEMPTS" ] || die "giving up after $attempt attempts ($reason): ${*: -1}"
    log "attempt $attempt ($reason); retrying in ${delay}s: ${*: -1}"
    sleep "$delay"
    attempt=$((attempt + 1))
    delay=$((delay * 2 > 60 ? 60 : delay * 2))
  done
}

# api <curl arguments>: a request that must succeed; prints its body.
api() {
  local response
  response=$(mktemp "$work/response.XXXXXX")
  request "$response" "$@"
  case "$STATUS" in 2??) cat "$response"; rm -f "$response" ;; *) die "HTTP $STATUS: $(head -c 1000 "$response") (${*: -1})" ;; esac
}

# session <app> <artifact> <channel>: trades the job's OIDC token for a
# publish session, kept in a curl config file (never in argv or the log).
session() {
  : "${ACTIONS_ID_TOKEN_REQUEST_URL:?run in a GitHub Actions job with id-token: write}"
  : "${ACTIONS_ID_TOKEN_REQUEST_TOKEN:?run in a GitHub Actions job with id-token: write}"
  local oidc body attempt
  umask 077
  for attempt in 1 2 3 4; do
    oidc=$(curl -fsS --connect-timeout 20 --max-time 60 -H "Authorization: Bearer $ACTIONS_ID_TOKEN_REQUEST_TOKEN" "$ACTIONS_ID_TOKEN_REQUEST_URL&audience=$RELEASE" | jq -er .value) && break
    [ "$attempt" -lt 4 ] || die "could not get a GitHub OIDC token"
    sleep $((attempt * 2))
  done
  printf 'header = "Authorization: Bearer %s"\n' "$oidc" > "$work/session.curl"
  body=$(api -H 'content-type: application/json' -d "$(jq -cn --arg artifact "$2" --arg channel "$3" '{artifact: $artifact, channel: $channel}')" "$RELEASE/$1/sessions")
  printf 'header = "Authorization: Bearer %s"\n' "$(printf '%s' "$body" | jq -er .token)" > "$work/session.curl"
  log "publish session for $1/$2/$3 until $(printf '%s' "$body" | jq -r .expires_at)"
}

# content_length <headers>: extracts the final response block's Content-Length
# portably across GNU awk, mawk, and BSD awk (handling optional whitespace).
content_length() {
  printf '%s' "$1" | tr -d '\r' | awk '
    /^HTTP\// { v = "" }
    { l = tolower($0) }
    l ~ /^content-length:[ \t]*[0-9]+[ \t]*$/ { sub(/^content-length:[ \t]*/, "", l); sub(/[ \t]*$/, "", l); v = l }
    END { print v }
  '
}

# stored <app> <sha256> <name> <size>: whether the service already has exactly
# these bytes (the stored key carries the sha256 the service computed).
stored() {
  local head_out length
  head_out=$(curl -fsSI --connect-timeout 20 --max-time 60 --retry 3 "$RELEASE/$1/files/$2/$3" 2> /dev/null) || return 1
  length=$(content_length "$head_out")
  [ -n "$length" ] && [ "$length" = "$4" ]
}

# upload <app> <path> <name> <parts dir>: stores one file unless the service
# already has exactly these bytes; refused by the service unless its sha256 matches.
upload() {
  local app=$1 path=$2 name=$3 parts=$4 sha256 size started attempt=1
  sha256=$(sha256_of "$path")
  size=$(size_of "$path")
  if stored "$app" "$sha256" "$name" "$size"; then
    log "already stored: $name ($sha256)"
    return
  fi
  started=$(date +%s)
  if [ "$size" -le "$SINGLE_LIMIT" ]; then
    single_upload "$app" "$path" "$name" "$sha256" "$size"
  else
    trap 'rm -rf "$parts"' EXIT
    mkdir -p "$parts"
    split -b "$PART_SIZE" "$path" "$parts/part."
    # A failed finish may still have stored the file; otherwise start a new upload.
    until multipart "$app" "$name" "$sha256" "$parts"; do
      stored "$app" "$sha256" "$name" "$size" && break
      [ "$attempt" -lt "$UPLOADS" ] || die "giving up on $name after $attempt multipart uploads"
      log "multipart upload $attempt of $name failed; starting a new one in $((attempt * 2))s"
      sleep $((attempt * 2))
      attempt=$((attempt + 1))
    done
    rm -rf "$parts"
  fi
  log "uploaded $name ($size bytes, $sha256) in $(($(date +%s) - started))s"
}

# single_upload <app> <path> <name> <sha256> <size>: uploads a file <= SINGLE_LIMIT
# with retry and a stored() check after transient failures so a lost response after
# commit does not re-upload.
single_upload() {
  local app=$1 path=$2 name=$3 sha256=$4 size=$5 attempt=1 delay=2 reason rc resp
  resp=$(mktemp "$work/response.XXXXXX") || die "could not create response file for $name"
  while :; do
    rc=0
    STATUS=$(curl -sS --config "$work/session.curl" --connect-timeout 20 --speed-limit 1024 --speed-time "$SILENCE" -o "$resp" -w '%{http_code}' \
      -X PUT -H "x-checksum-sha256: $sha256" --data-binary @"$path" "$RELEASE/$app/files/$name") || rc=$?
    if [ "$rc" -eq 0 ]; then
      case "$STATUS" in
        2??) rm -f "$resp"; return 0 ;;
        408 | 429 | 5??) reason="HTTP $STATUS: $(head -c 300 "$resp")" ;;
        *)
          local body
          body=$(head -c 1000 "$resp")
          rm -f "$resp"
          die "HTTP $STATUS: $body ($RELEASE/$app/files/$name)"
          ;;
      esac
    else
      reason="curl exit $rc"
    fi
    if stored "$app" "$sha256" "$name" "$size"; then
      rm -f "$resp"
      return 0
    fi
    if [ "$attempt" -ge "$ATTEMPTS" ]; then
      rm -f "$resp"
      die "giving up after $attempt attempts ($reason): $RELEASE/$app/files/$name"
    fi
    log "attempt $attempt ($reason); retrying in ${delay}s: $RELEASE/$app/files/$name"
    sleep "$delay"
    attempt=$((attempt + 1))
    delay=$((delay * 2 > 60 ? 60 : delay * 2))
  done
}

# multipart <app> <name> <sha256> <parts dir>: one multipart upload. Returns 1
# when the service lost the upload or finishing it failed transiently. Runs as a
# condition, where set -e is off, so every step checks for itself.
multipart() {
  local app=$1 name=$2 sha256=$3 id part=1 chunk resp finish_started rc body
  id=$(api -X POST "$RELEASE/$app/files/$name?uploads" | jq -er '.upload | select(type == "string" and length > 0)') \
    || die "could not start an upload of $name"
  resp=$(mktemp "$work/response.XXXXXX") || die "could not create response file for $name"
  for chunk in "$4"/part.*; do
    [ -f "$chunk" ] || die "missing split chunk: $chunk"
    request "$resp" -X PUT --data-binary @"$chunk" "$RELEASE/$app/files/$name?upload=$id&part=$part"
    case "$STATUS" in
      2??) ;;
      404)
        log "upload $id of $name expired at part $part"
        rm -f "$resp"
        return 1
        ;;
      *)
        body=$(head -c 1000 "$resp")
        rm -f "$resp"
        die "HTTP $STATUS: $body ($name part $part)"
        ;;
    esac
    part=$((part + 1))
  done
  [ "$part" -gt 1 ] || die "no split chunks for $name"
  finish_started=$(date +%s)
  rc=0
  STATUS=$(curl -sS --config "$work/session.curl" --connect-timeout 20 --max-time "$FINISH_TIME" -o "$resp" -w '%{http_code}' \
    -X POST -H "x-checksum-sha256: $sha256" "$RELEASE/$app/files/$name?upload=$id") || rc=$?
  if [ "$rc" -eq 0 ]; then
    case "$STATUS" in
      2??)
        rm -f "$resp"
        return 0
        ;;
      404 | 408 | 429 | 5??)
        log "HTTP $STATUS finishing $name (upload $id) after $(($(date +%s) - finish_started))s: $(head -c 300 "$resp")"
        ;;
      *)
        body=$(head -c 1000 "$resp")
        rm -f "$resp"
        die "HTTP $STATUS finishing $name (upload $id): $body"
        ;;
    esac
  else
    log "finishing $name (upload $id) failed: curl exit $rc after $(($(date +%s) - finish_started))s"
  fi
  rm -f "$resp"
  return 1
}

publish() {
  local app="" artifact="" release_file="" out="" verify=0 patches_file="" patches_dir="" targets=() existing_targets=() queued_files=() spec target path name rest sha256 size pinned='{}' patch_pinned='{}' channel version body manifest key queued="" queued_count=0 i
  while [ $# -gt 0 ]; do
    case "$1" in
      --app) app=$2; shift 2 ;;
      --artifact) artifact=$2; shift 2 ;;
      --release) release_file=$2; shift 2 ;;
      --target) targets+=("$2"); shift 2 ;;
      --existing-target) existing_targets+=("$2"); shift 2 ;;
      --patches) patches_file=$2; shift 2 ;;
      --patches-dir) patches_dir=$2; shift 2 ;;
      --out) out=$2; shift 2 ;;
      --verify-downloads) verify=1; shift ;;
      *) die "unknown option $1" ;;
    esac
  done
  [ -n "$app" ] && [ -n "$artifact" ] && [ -f "$release_file" ] || die "publish needs --app, --artifact and --release <file>"
  [ "${#targets[@]}" -gt 0 ] || [ "${#existing_targets[@]}" -gt 0 ] || die "publish needs at least one --target or --existing-target"
  [ -z "$patches_dir" ] || [ -n "$patches_file" ] || die "--patches-dir requires --patches"
  channel=$(jq -er .channel "$release_file")
  version=$(jq -er .version "$release_file")

  # Validate all target files, existing R2 targets, and patches before opening a session or uploading.
  for spec in "${targets[@]}"; do
    target=${spec%%=*}
    path=${spec#*=}
    name=$(basename -- "$path")
    case "$path" in *=*) name=${path#*=}; path=${path%%=*} ;; esac
    [ -f "$path" ] || die "$target: $path does not exist"
    pinned=$(printf '%s' "$pinned" | jq --arg target "$target" --arg file "$name" --arg path "$path" --arg sha256 "$(sha256_of "$path")" --arg size "$(size_of "$path")" \
      '.[$target] = {file: $file, sha256: $sha256, size: ($size | tonumber), path: $path, existing: false}')
  done
  for spec in "${existing_targets[@]}"; do
    target=${spec%%=*}
    rest=${spec#*=}
    name=${rest%%=*}
    rest=${rest#*=}
    sha256=${rest%%=*}
    size=${rest#*=}
    [ -n "$target" ] && [ -n "$name" ] && [ "$(basename -- "$name")" = "$name" ] && [[ "$name" != *".."* ]] &&
      [[ "$sha256" =~ ^[0-9a-f]{64}$ ]] && [[ "$size" =~ ^[1-9][0-9]*$ ]] ||
      die "invalid --existing-target '$spec' (expected target=file=sha256=size)"
    local head_out actual_size
    head_out=$(curl -fsSI --connect-timeout 20 --max-time 60 --retry 3 "$RELEASE/$app/files/$sha256/$name") ||
      die "$target: existing file $name ($sha256) is not stored on $RELEASE/$app/files"
    actual_size=$(content_length "$head_out")
    [ "$actual_size" = "$size" ] || die "$target: stored $name has Content-Length '$actual_size', expected '$size'"
    pinned=$(printf '%s' "$pinned" | jq --arg target "$target" --arg file "$name" --arg sha256 "$sha256" --arg size "$size" \
      '.[$target] = {file: $file, sha256: $sha256, size: ($size | tonumber), existing: true}')
    log "reusing stored: $name ($sha256)"
  done
  if [ -n "$patches_file" ]; then
    [ -f "$patches_file" ] || die "--patches: $patches_file does not exist"
    jq -e 'type == "object"' "$patches_file" > /dev/null || die "--patches: expected a JSON object"
    jq -e --argjson p "$pinned" '(keys - ($p | keys)) | length == 0' "$patches_file" > /dev/null \
      || die "--patches: unknown targets $(jq -r --argjson p "$pinned" '(keys - ($p | keys)) | join(", ")' "$patches_file")"
    [ -n "$patches_dir" ] || patches_dir=$(dirname -- "$patches_file")
    local total_patches=0
    local semver_re='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(((0|[1-9][0-9]*)|[0-9]*[a-zA-Z-][0-9a-zA-Z-]*)(\.((0|[1-9][0-9]*)|[0-9]*[a-zA-Z-][0-9a-zA-Z-]*))*))?$'
    while IFS= read -r target; do
      local pcount=0 target_sha seen_patches=" "
      target_sha=$(printf '%s' "$pinned" | jq -r --arg t "$target" '.[$t].sha256')
      jq -e --arg t "$target" '.[$t] == null or (.[$t] | type == "array")' "$patches_file" > /dev/null || die "$target: patches entry must be an array"
      while IFS= read -r pjson; do
        local pfile psha psize pfrom_sha pfrom_ver pformat ppath actual_sha actual_size pkey
        pcount=$((pcount + 1))
        total_patches=$((total_patches + 1))
        [ "$pcount" -le 16 ] || die "$target: more than 16 patches is not allowed"
        [ "$total_patches" -le 256 ] || die "--patches: more than 256 patches total is not allowed"
        pfile=$(printf '%s' "$pjson" | jq -er '.file | select(type == "string")') || die "$target patch: missing file"
        psha=$(printf '%s' "$pjson" | jq -er '.sha256 | select(type == "string")') || die "$target patch $pfile: missing sha256"
        psize=$(printf '%s' "$pjson" | jq -er '.size | select(type == "number")') || die "$target patch $pfile: missing size"
        pfrom_sha=$(printf '%s' "$pjson" | jq -er '.from_sha256 | select(type == "string")') || die "$target patch $pfile: missing from_sha256"
        pformat=$(printf '%s' "$pjson" | jq -er '.format | select(type == "string")') || die "$target patch $pfile: missing format"
        pfrom_ver=""
        if printf '%s' "$pjson" | jq -e 'has("from_version") and .from_version != null' > /dev/null; then
          pfrom_ver=$(printf '%s' "$pjson" | jq -er '.from_version | select(type == "string")') || die "$target patch $pfile: invalid from_version"
          [ "${#pfrom_ver}" -le 128 ] && [[ "$pfrom_ver" =~ $semver_re ]] || die "$target patch $pfile: invalid from_version $pfrom_ver"
        fi
        [ "$(basename -- "$pfile")" = "$pfile" ] && [[ "$pfile" != *".."* ]] && [[ "$pfile" =~ ^[A-Za-z0-9][A-Za-z0-9._+-]{0,199}$ ]] || die "$target patch: invalid filename $pfile"
        [[ "$psha" =~ ^[0-9a-f]{64}$ ]] || die "$target patch $pfile: invalid sha256"
        [[ "$pfrom_sha" =~ ^[0-9a-f]{64}$ ]] || die "$target patch $pfile: invalid from_sha256"
        [ "$pfrom_sha" != "$target_sha" ] || die "$target patch $pfile: from_sha256 matches target sha256"
        [ "$psha" != "$target_sha" ] || die "$target patch $pfile: sha256 matches target sha256"
        [ "$psha" != "$pfrom_sha" ] || die "$target patch $pfile: sha256 matches from_sha256"
        [[ "$pformat" =~ ^[a-z0-9][a-z0-9._-]{0,31}$ ]] || die "$target patch $pfile: invalid format $pformat"
        [[ "$psize" =~ ^[1-9][0-9]*$ ]] || die "$target patch $pfile: invalid size $psize"
        pkey="$pfrom_sha/$pformat"
        case "$seen_patches" in *" $pkey "*) die "$target patch $pfile: duplicate patch for $pfrom_sha ($pformat)" ;; esac
        seen_patches="${seen_patches}${pkey} "
        ppath="$patches_dir/$pfile"
        [ ! -L "$ppath" ] && [ -f "$ppath" ] || die "$target patch: $ppath is missing or not a regular file"
        actual_sha=$(sha256_of "$ppath")
        actual_size=$(size_of "$ppath")
        [ "$actual_sha" = "$psha" ] || die "$target patch $pfile: sha256 mismatch"
        [ "$actual_size" = "$psize" ] || die "$target patch $pfile: size mismatch"
        patch_pinned=$(printf '%s' "$patch_pinned" | jq \
          --arg target "$target" \
          --arg from_sha256 "$pfrom_sha" \
          --arg from_version "$pfrom_ver" \
          --arg format "$pformat" \
          --arg file "$pfile" \
          --arg sha256 "$psha" \
          --arg size "$psize" \
          --arg path "$ppath" \
          '.[$target] = ((.[$target] // []) + [({from_sha256: $from_sha256} + (if $from_version != "" then {from_version: $from_version} else {} end) + {format: $format, file: $file, sha256: $sha256, size: ($size | tonumber), path: $path})])')
      done < <(jq -c --arg t "$target" '.[$t][]?' "$patches_file")
    done < <(printf '%s' "$pinned" | jq -r 'keys[]')
  fi

  session "$app" "$artifact" "$channel"

  while IFS= read -r item; do
    local ufile upath usha
    ufile=$(printf '%s' "$item" | jq -r .file)
    upath=$(printf '%s' "$item" | jq -r .path)
    usha=$(printf '%s' "$item" | jq -r .sha256)
    # Several targets or patches may share one file; upload it once.
    key="$usha/$ufile"
    case " $queued " in *" $key "*) continue ;; esac
    queued="$queued $key"
    while [ "$(jobs -rp | wc -l)" -ge "$PARALLEL" ]; do wait -n || true; done
    queued_count=$((queued_count + 1))
    queued_files[$queued_count]=$ufile
    # Each worker marks its own success, so a worker that dies in any way fails the publish.
    { upload "$app" "$upath" "$ufile" "$work/parts/$queued_count"; touch "$work/uploaded.$queued_count"; } &
  done < <(jq -cn --argjson t "$pinned" --argjson p "$patch_pinned" '($t | .[] | select(.existing != true)), ($p | .[] | .[])')
  wait
  for ((i = 1; i <= queued_count; i++)); do [ -e "$work/uploaded.$i" ] || die "upload failed: ${queued_files[$i]}"; done

  body=$(jq --argjson pinned "$pinned" --argjson patches "$patch_pinned" \
    '. + {targets: ($pinned | to_entries | map({key: .key, value: ({file: .value.file, sha256: .value.sha256} + (if ($patches[.key] // [] | length) > 0 then {patches: ($patches[.key] | map(del(.size, .path)))} else {} end))}) | from_entries)}' "$release_file")
  printf '%s' "$body" > "$work/release.json"
  request "$work/published.json" -H 'content-type: application/json' --data-binary @"$work/release.json" "$RELEASE/$app/$artifact/releases"
  case "$STATUS" in
    2??) manifest=$(cat "$work/published.json") ;;
    *)
      # A retried or repeated publish: only fall back to checking the live manifest on the
      # "already current" refusal so real 400 validation errors are never masked.
      grep -q 'is already the current release' "$work/published.json" || die "HTTP $STATUS publishing $version: $(head -c 1000 "$work/published.json")"
      manifest=$(curl -fsS --connect-timeout 20 --max-time 60 --retry 3 "$RELEASE/$app/$artifact/$channel.json") || die "HTTP $STATUS publishing $version: $(head -c 1000 "$work/published.json")"
      [ "$(printf '%s' "$manifest" | jq -r .release.version)" = "$version" ] || die "HTTP $STATUS publishing $version: $(head -c 1000 "$work/published.json")"
      log "$channel already has $version; checking it is these files"
      ;;
  esac

  for target in $(printf '%s' "$pinned" | jq -r 'keys[]'); do
    local entry expected url is_existing
    expected=$(printf '%s' "$pinned" | jq -c --arg target "$target" '.[$target]')
    entry=$(printf '%s' "$manifest" | jq -c --arg target "$target" '.release.targets[$target] // empty')
    [ -n "$entry" ] || die "the published release has no $target"
    [ "$(printf '%s' "$entry" | jq -r .sha256)" = "$(printf '%s' "$expected" | jq -r .sha256)" ] || die "$target: published sha256 differs from the local file"
    [ "$(printf '%s' "$entry" | jq -r .size)" = "$(printf '%s' "$expected" | jq -r .size)" ] || die "$target: published size differs from the local file"
    if [ "$verify" = 1 ]; then
      url="${RELEASE%/release}$(printf '%s' "$entry" | jq -r .url)"
      is_existing=$(printf '%s' "$expected" | jq -r '.existing // false')
      if [ "$is_existing" = true ]; then
        local head_out actual_size
        head_out=$(curl -fsSI --connect-timeout 20 --max-time 60 --retry 3 "$url") || die "$target: carried-forward file unreachable at $url"
        actual_size=$(content_length "$head_out")
        [ "$actual_size" = "$(printf '%s' "$expected" | jq -r .size)" ] || die "$target: served Content-Length '$actual_size' differs from expected"
      else
        curl -fsS --connect-timeout 20 --speed-limit 1024 --speed-time 60 --retry 3 -o "$work/served" "$url"
        [ "$(sha256_of "$work/served")" = "$(printf '%s' "$expected" | jq -r .sha256)" ] || die "$target: the service serves different bytes at $url"
      fi
    fi
    local exp_pcount pub_pcount
    exp_pcount=$(printf '%s' "$patch_pinned" | jq -r --arg t "$target" '(.[$t] // []) | length')
    pub_pcount=$(printf '%s' "$entry" | jq -r '(.patches // []) | length')
    [ "$pub_pcount" = "$exp_pcount" ] || die "$target: published manifest has $pub_pcount patches, expected $exp_pcount"
    while IFS= read -r pexp; do
      local psha psize pfrom pfrom_ver pformat pub_patch purl
      psha=$(printf '%s' "$pexp" | jq -r .sha256)
      psize=$(printf '%s' "$pexp" | jq -r .size)
      pfrom=$(printf '%s' "$pexp" | jq -r .from_sha256)
      pfrom_ver=$(printf '%s' "$pexp" | jq -r '.from_version // ""')
      pformat=$(printf '%s' "$pexp" | jq -r .format)
      pub_patch=$(printf '%s' "$entry" | jq -c --arg sha "$psha" --arg from "$pfrom" --arg from_ver "$pfrom_ver" --arg fmt "$pformat" \
        '(.patches // []) | map(select(.sha256 == $sha and .from_sha256 == $from and .format == $fmt and ((.from_version // "") == $from_ver))) | .[0] // empty')
      [ -n "$pub_patch" ] || die "$target: published manifest missing patch $psha (from $pfrom, $pformat)"
      [ "$(printf '%s' "$pub_patch" | jq -r .size)" = "$psize" ] || die "$target: published patch $psha size differs from local file"
      if [ "$verify" = 1 ]; then
        purl=$(printf '%s' "$pub_patch" | jq -r .url)
        case "$purl" in https://*) ;; *) purl="${RELEASE%/release}$purl" ;; esac
        curl -fsS --connect-timeout 20 --speed-limit 1024 --speed-time 60 --retry 3 -o "$work/served-patch" "$purl"
        [ "$(sha256_of "$work/served-patch")" = "$psha" ] || die "$target: the service serves different patch bytes at $purl"
      fi
    done < <(printf '%s' "$patch_pinned" | jq -c --arg t "$target" '.[$t][]?')
  done
  [ -z "$out" ] || printf '%s\n' "$manifest" > "$out"
  log "published $app/$artifact/$channel $version"
}

distribution() {
  local app="" artifact="" channel="" entry=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --app) app=$2; shift 2 ;;
      --artifact) artifact=$2; shift 2 ;;
      --channel) channel=$2; shift 2 ;;
      --entry) entry=$2; shift 2 ;;
      *) die "unknown option $1" ;;
    esac
  done
  [ -n "$app" ] && [ -n "$artifact" ] && [ -n "$channel" ] && [ -n "$entry" ] || die "distribution needs --app, --artifact, --channel and --entry"
  session "$app" "$artifact" "$channel"
  api -H 'content-type: application/json' --data-binary "$entry" "$RELEASE/$app/$artifact/$channel/distribution" \
    | jq -e --argjson entry "$entry" '.release.distributions | any(.kind == $entry.kind and .version == $entry.version)' > /dev/null \
    || die "the service did not record $entry"
  log "recorded $(printf '%s' "$entry" | jq -r '"\(.kind) \(.version)"') on $app/$artifact/$channel"
}

action() {
  local app="" artifact="" channel="" name="" body='{}'
  while [ $# -gt 0 ]; do
    case "$1" in
      --app) app=$2; shift 2 ;;
      --artifact) artifact=$2; shift 2 ;;
      --channel) channel=$2; shift 2 ;;
      --action) name=$2; shift 2 ;;
      --body) body=$2; shift 2 ;;
      *) die "unknown option $1" ;;
    esac
  done
  [ -n "$app" ] && [ -n "$artifact" ] && [ -n "$channel" ] && [ -n "$name" ] || die "action needs --app, --artifact, --channel and --action"
  session "$app" "$artifact" "$channel"
  api -H 'content-type: application/json' --data-binary "$body" "$RELEASE/$app/$artifact/$channel/$name"
}

command=${1:-}
[ $# -gt 0 ] && shift
case "$command" in
  publish) publish "$@" ;;
  distribution) distribution "$@" ;;
  action) action "$@" ;;
  *) die "usage: client.sh publish|distribution|action … (see the header of this script)" ;;
esac
