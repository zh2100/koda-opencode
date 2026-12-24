#!/usr/bin/env bash
# Generates signed-to-signed binary delta patches (ocpatch-v1) from up to the last K=4 distinct
# published releases to the newly signed desktop bundles for macOS (arm64, x64) and Windows
# (x64, arm64).
#
# Runs bidiff + Zstd ONCE per (platform, prior release) pair (processing prior releases in
# parallel waves), self-verifies the reconstructed tree byte-for-byte, and attaches ocpatch-v1
# entries to BOTH the primary `<target>-zst` (`.tar.zst`) target and the legacy `<target>`
# (`.zip`) target via fast `update-delta reheader` (rewriting only the JSON header without
# recompressing).
#
# Runs in an unprivileged job (no release environment, secrets, or id-token). Individual history
# fetch or diff failures are logged and skipped so transient history issues never block a release.
set -euo pipefail

: "${RELEASE:?RELEASE base URL required}"
: "${CHANNEL:?CHANNEL required}"
: "${VERSION:?VERSION required}"
: "${UPDATE_DELTA_BIN:?path to update-delta binary required}"
: "${OUT_DIR:?output directory required}"

RELEASE=${RELEASE%/}
ORIGIN=${RELEASE%/release}
TARGETS=${DELTA_TARGETS:-"macos-arm64 macos-x64 windows-x64 windows-arm64"}
HISTORY_COUNT=${DELTA_HISTORY_COUNT:-4}
MAX_SCAN=${DELTA_MAX_SCAN:-32}
MAX_PERCENT=${DELTA_MAX_PERCENT:-75}
ZSTD_LEVEL=${DELTA_ZSTD_LEVEL:-19}
PARTITIONS=${DELTA_PARTITIONS:-1}
JOBS=${DELTA_JOBS:-4}
ZSTD_THREADS=${DELTA_ZSTD_THREADS:-2}
RAYON_THREADS=${DELTA_RAYON_THREADS:-2}
DEADLINE_SECS=${DELTA_DEADLINE_SECS:-720}
SEMVER_RE='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(((0|[1-9][0-9]*)|[0-9]*[a-zA-Z-][0-9a-zA-Z-]*)(\.((0|[1-9][0-9]*)|[0-9]*[a-zA-Z-][0-9a-zA-Z-]*))*))?$'

log() { echo "deltas: $*" >&2; }

for num_var in HISTORY_COUNT MAX_SCAN MAX_PERCENT ZSTD_LEVEL PARTITIONS JOBS ZSTD_THREADS RAYON_THREADS; do
  val=${!num_var}
  if ! [[ "$val" =~ ^[1-9][0-9]*$ ]]; then
    log "$num_var must be a positive integer (got '$val')"
    exit 1
  fi
done
if [ "$ZSTD_LEVEL" -lt 1 ] || [ "$ZSTD_LEVEL" -gt 22 ]; then
  log "DELTA_ZSTD_LEVEL must be between 1 and 22 (got '$ZSTD_LEVEL')"
  exit 1
fi
if [ "$ZSTD_THREADS" -gt 64 ]; then
  log "DELTA_ZSTD_THREADS must be <= 64 (got '$ZSTD_THREADS')"
  exit 1
fi
if ! [[ "$DEADLINE_SECS" =~ ^[0-9]+$ ]]; then
  log "DELTA_DEADLINE_SECS must be a non-negative integer (got '$DEADLINE_SECS')"
  exit 1
fi

need_macos=0
need_windows=0
seen_targets=" "
read -r -a target_list <<< "$TARGETS"
if [ "${#target_list[@]}" -eq 0 ]; then
  log "DELTA_TARGETS must specify at least one target"
  exit 1
fi
for t in "${target_list[@]}"; do
  case "$seen_targets" in
    *" $t "*) log "duplicate target '$t' in DELTA_TARGETS"; exit 1 ;;
  esac
  seen_targets="$seen_targets$t "
  case "$t" in
    macos-arm64|macos-x64) need_macos=1 ;;
    windows-x64|windows-arm64) need_windows=1 ;;
    *) log "unsupported target '$t' in DELTA_TARGETS"; exit 1 ;;
  esac
done
if [ "$need_macos" = 1 ]; then
  : "${MACOS_DIR:?path to downloaded signed macos artifacts required}"
fi
if [ "$need_windows" = 1 ]; then
  : "${WINDOWS_DIR:?path to downloaded signed windows artifacts required}"
fi

if command -v sha256sum > /dev/null; then
  sha256_of() { sha256sum < "$1" | cut -d' ' -f1; }
elif command -v shasum > /dev/null; then
  sha256_of() { shasum -a 256 < "$1" | cut -d' ' -f1; }
else
  log "needs sha256sum or shasum"; exit 1
fi
size_of() { wc -c < "$1" | tr -d ' '; }

mkdir -p "$OUT_DIR"
manifest_out="$OUT_DIR/patches-manifest.json"
printf '{}\n' > "$manifest_out"

work=$(mktemp -d)
active_pids=()
cleanup() {
  local pid
  for pid in "${active_pids[@]}"; do
    kill "$pid" 2>/dev/null || true
  done
  for pid in "${active_pids[@]}"; do
    wait "$pid" 2>/dev/null || true
  done
  rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 143' TERM
trap 'exit 130' INT

current_json="$work/current.json"
if ! curl -fsS --connect-timeout 15 --max-time 30 --retry 3 "$RELEASE/opencode/desktop-rune/$CHANNEL.json" -o "$current_json"; then
  log "no live $CHANNEL manifest yet; skipping delta generation"
  exit 0
fi

latest_seq=$(jq -r '.sequence // empty' "$current_json" 2>/dev/null || true)
if [ -z "$latest_seq" ] || ! [[ "$latest_seq" =~ ^[0-9]+$ ]]; then
  log "could not read sequence from live manifest; skipping delta generation"
  exit 0
fi
latest_seq=$((10#$latest_seq))

# Fetch up to MAX_SCAN history manifests concurrently (16 in flight), then walk backwards
# from latest_seq stopping at the first missing sequence to preserve exact lookback semantics.
min_seq=$((latest_seq - MAX_SCAN + 1))
if [ "$min_seq" -lt 1 ]; then
  min_seq=1
fi
active_pids=()
for ((s = latest_seq; s >= min_seq; s--)); do
  (
    tmp="$work/history-$s.json.tmp"
    err="$work/history-$s.err"
    if curl -fsS --connect-timeout 15 --max-time 30 --retry 3 "$RELEASE/opencode/history/desktop-rune/$CHANNEL/$s.json" -o "$tmp" 2>"$err"; then
      mv "$tmp" "$work/history-$s.json"
      rm -f "$err"
    else
      rm -f "$tmp"
    fi
  ) &
  active_pids+=("$!")
  if [ "${#active_pids[@]}" -ge 16 ]; then
    for pid in "${active_pids[@]}"; do
      wait "$pid" || true
    done
    active_pids=()
  fi
done
for pid in "${active_pids[@]}"; do
  wait "$pid" || true
done
active_pids=()

history_files=()
for ((seq = latest_seq; seq >= min_seq; seq--)); do
  hist="$work/history-$seq.json"
  if [ -f "$hist" ]; then
    hist_ver=$(jq -r '.release.version // empty' "$hist" 2>/dev/null || true)
    if [ -n "$hist_ver" ] && [ "$hist_ver" != "$VERSION" ]; then
      history_files+=("$hist")
    fi
  else
    err_msg=""
    if [ -s "$work/history-$seq.err" ]; then
      err_msg=$(tr '\n' ' ' < "$work/history-$seq.err")
    fi
    log "could not fetch history sequence $seq (${err_msg:-missing}); stopping lookback"
    break
  fi
done

if [ "${#history_files[@]}" -eq 0 ]; then
  log "no prior releases found for delta generation"
  exit 0
fi

log "scanned ${#history_files[@]} history manifest(s); selecting up to $HISTORY_COUNT distinct base release(s) per platform (jobs=$JOBS zstd_level=$ZSTD_LEVEL partitions=$PARTITIONS deadline=${DEADLINE_SECS}s)"

resolve_download_url() {
  local raw=$1
  case "$raw" in
    https://*) printf '%s\n' "$raw" ;;
    /release/*) printf '%s%s\n' "$ORIGIN" "$raw" ;;
    *) return 1 ;;
  esac
}

zip_has_appledouble() {
  local zip_path=$1 list_file=$2
  if unzip -Z1 "$zip_path" > "$list_file" 2>/dev/null && grep -q '^__MACOSX/' "$list_file"; then
    rm -f "$list_file"
    return 0
  fi
  rm -f "$list_file"
  return 1
}

unpack_bundle_root() {
  local base_target=$1 archive_path=$2 dest=$3
  mkdir -p "$dest"
  case "$archive_path" in
    *.tar.zst)
      tar --zstd -xf "$archive_path" -C "$dest" || return 1
      ;;
    *.zip)
      if [[ "$base_target" == macos-* ]] && zip_has_appledouble "$archive_path" "$dest.ziplist"; then
        log "$base_target: $archive_path contains __MACOSX AppleDouble entries; skipping to preserve xattrs"
        return 1
      fi
      unzip -q "$archive_path" -d "$dest" || return 1
      ;;
    *)
      log "$base_target: unsupported archive extension $archive_path"
      return 1
      ;;
  esac
  case "$base_target" in
    macos-*)
      local apps=()
      while IFS= read -r -d '' app; do apps+=("$app"); done < <(find "$dest" -maxdepth 1 -type d -name '*.app' -print0)
      if [ "${#apps[@]}" -ne 1 ]; then
        log "$base_target: expected 1 .app in $archive_path, found ${#apps[@]}"
        return 1
      fi
      printf '%s\n' "${apps[0]}"
      ;;
    windows-*)
      if [ ! -f "$dest/opencode-desktop.exe" ]; then
        log "$base_target: unpacked archive $archive_path lacks opencode-desktop.exe"
        return 1
      fi
      printf '%s\n' "$dest"
      ;;
    *)
      return 1
      ;;
  esac
}

verify_trees_match() {
  local expected_dir=$1 actual_dir=$2
  python3 - "$expected_dir" "$actual_dir" <<'PY'
import hashlib, os, stat, sys

def snapshot(root):
    out = {}
    for cur, dirs, files in os.walk(root):
        dirs.sort()
        files.sort()
        for name in dirs:
            full = os.path.join(cur, name)
            rel = os.path.relpath(full, root).replace(os.sep, "/")
            if os.path.islink(full):
                out[rel] = ("symlink", os.readlink(full))
        for name in files:
            full = os.path.join(cur, name)
            rel = os.path.relpath(full, root).replace(os.sep, "/")
            st = os.lstat(full)
            if stat.S_ISLNK(st.st_mode):
                out[rel] = ("symlink", os.readlink(full))
            else:
                h = hashlib.sha256()
                with open(full, "rb") as f:
                    for chunk in iter(lambda: f.read(65536), b""):
                        h.update(chunk)
                exec_bit = bool(st.st_mode & 0o111)
                out[rel] = ("file", st.st_size, h.hexdigest(), exec_bit)
    return out

exp = snapshot(sys.argv[1])
act = snapshot(sys.argv[2])
if exp != act:
    print(f"tree mismatch: expected {len(exp)} entries, got {len(act)}", file=sys.stderr)
    sys.exit(1)
PY
}

append_patch() {
  local target=$1 from_sha=$2 from_ver=$3 filename=$4 patch_size=$5 patch_sha=$6
  local tmp="$work/manifest.tmp.json"
  jq \
    --arg target "$target" \
    --arg from_sha256 "$from_sha" \
    --arg from_version "$from_ver" \
    --arg format "ocpatch-v1" \
    --arg file "$filename" \
    --argjson size "$patch_size" \
    --arg sha256 "$patch_sha" \
    '.[$target] = ((.[$target] // []) + [{
      from_sha256: $from_sha256,
      from_version: $from_version,
      format: $format,
      file: $file,
      size: $size,
      sha256: $sha256
    }])' "$manifest_out" > "$tmp"
  mv "$tmp" "$manifest_out"
}

# Runs in a background subshell. Stages verified .ocpatch files inside $slot_dir/staged and
# writes $result_file atomically so a crash/OOM never leaves orphaned files in $OUT_DIR.
process_candidate() {
  local slot=$1 base_target=$2 zst_target=$3 new_root=$4
  local new_zst_sha=$5 new_zst_size=$6 new_zip_sha=$7 new_zip_size=$8
  local from_ver=$9 dl_sha=${10} download_url=${11} dl_ext=${12}
  local zst_from_sha=${13} old_zip_sha=${14} want_zst=${15} want_zip=${16}
  local slot_dir=${17} result_file=${18}

  mkdir -p "$slot_dir/staged"
  local staged_dir="$slot_dir/staged"
  local slot_records="$slot_dir/records.json"
  printf '[]\n' > "$slot_records"

  local old_archive="$slot_dir/old.$dl_ext"
  if ! curl -fsS --connect-timeout 15 --max-time 300 --retry 3 "$download_url" -o "$old_archive"; then
    log "[slot=$slot] $base_target: failed to download prior release $from_ver ($download_url); skipping"
    return 0
  fi
  local actual_old_sha
  actual_old_sha=$(sha256_of "$old_archive")
  if [ "$actual_old_sha" != "$dl_sha" ]; then
    log "[slot=$slot] $base_target: prior release $from_ver SHA-256 mismatch ($actual_old_sha != $dl_sha); skipping"
    return 0
  fi

  local old_extract="$slot_dir/old_extract"
  local old_root
  if ! old_root=$(unpack_bundle_root "$base_target" "$old_archive" "$old_extract"); then
    return 0
  fi
  rm -f "$old_archive"

  # Compute the compressed bidiff payload ONCE, targeting -zst (or .zip if -zst is absent).
  local primary_from="" primary_to=""
  if [ "$want_zst" = 1 ]; then
    primary_from="$zst_from_sha"; primary_to="$new_zst_sha"
  else
    primary_from="$old_zip_sha"; primary_to="$new_zip_sha"
  fi
  local base_patch="$slot_dir/base.ocpatch"
  local verify_dir="$slot_dir/verify"

  if RAYON_NUM_THREADS="$RAYON_THREADS" "$UPDATE_DELTA_BIN" diff "$old_root" "$new_root" "$base_patch" \
      --from-sha256 "$primary_from" \
      --to-sha256 "$primary_to" \
      --level "$ZSTD_LEVEL" \
      --zstd-threads "$ZSTD_THREADS" \
      --partitions "$PARTITIONS" \
      --chunk-mb 4; then
    if "$UPDATE_DELTA_BIN" apply "$old_root" "$base_patch" "$verify_dir" --expect-from-sha256 "$primary_from" --expect-to-sha256 "$primary_to" \
        && verify_trees_match "$new_root" "$verify_dir"; then

      if [ "$want_zst" = 1 ]; then
        local zst_name="OpenCode-Rune-$from_ver-to-$VERSION-$zst_target.ocpatch"
        local zst_path="$staged_dir/$zst_name"
        if cp "$base_patch" "$zst_path"; then
          local zst_psize zst_psha
          zst_psize=$(size_of "$zst_path")
          zst_psha=$(sha256_of "$zst_path")
          if [ $((zst_psize * 100)) -ge $((new_zst_size * MAX_PERCENT)) ]; then
            log "[slot=$slot] $zst_target ($from_ver -> $VERSION): patch ($zst_psize B) >= ${MAX_PERCENT}% of tar.zst ($new_zst_size B); skipping"
            rm -f "$zst_path"
          elif [ "$zst_psha" = "$new_zst_sha" ] || [ "$zst_psha" = "$zst_from_sha" ]; then
            log "[slot=$slot] $zst_target ($from_ver -> $VERSION): degenerate patch digest; skipping"
            rm -f "$zst_path"
          else
            local pct=$((zst_psize * 100 / new_zst_size))
            log "[slot=$slot] $zst_target ($from_ver -> $VERSION): $zst_name ($zst_psize B, ${pct}% of tar.zst $new_zst_size B) verified"
            jq \
              --arg kind "zst" \
              --arg target "$zst_target" \
              --arg from_sha256 "$zst_from_sha" \
              --arg from_version "$from_ver" \
              --arg file "$zst_name" \
              --argjson size "$zst_psize" \
              --arg sha256 "$zst_psha" \
              '. + [{kind: $kind, target: $target, from_sha256: $from_sha256, from_version: $from_version, file: $file, size: $size, sha256: $sha256}]' \
              "$slot_records" > "$slot_records.tmp"
            mv "$slot_records.tmp" "$slot_records"
          fi
        else
          log "[slot=$slot] $zst_target ($from_ver -> $VERSION): staging copy failed; skipping"
          rm -f "$zst_path"
        fi
      fi

      if [ "$want_zip" = 1 ]; then
        local zip_name="OpenCode-Rune-$from_ver-to-$VERSION-$base_target.ocpatch"
        local zip_path="$staged_dir/$zip_name"
        local zip_ok=1
        if [ "$want_zst" = 1 ]; then
          if ! "$UPDATE_DELTA_BIN" reheader "$base_patch" "$zip_path" --from-sha256 "$old_zip_sha" --to-sha256 "$new_zip_sha" || ! "$UPDATE_DELTA_BIN" inspect "$zip_path" >/dev/null; then
            log "[slot=$slot] $base_target ($from_ver -> $VERSION): reheader failed; skipping zip patch"
            rm -f "$zip_path"
            zip_ok=0
          fi
        else
          if ! cp "$base_patch" "$zip_path"; then
            log "[slot=$slot] $base_target ($from_ver -> $VERSION): staging copy failed; skipping zip patch"
            rm -f "$zip_path"
            zip_ok=0
          fi
        fi
        if [ "$zip_ok" = 1 ]; then
          local zip_psize zip_psha
          zip_psize=$(size_of "$zip_path")
          zip_psha=$(sha256_of "$zip_path")
          if [ $((zip_psize * 100)) -ge $((new_zip_size * MAX_PERCENT)) ]; then
            log "[slot=$slot] $base_target ($from_ver -> $VERSION): patch ($zip_psize B) >= ${MAX_PERCENT}% of zip ($new_zip_size B); skipping"
            rm -f "$zip_path"
          elif [ "$zip_psha" = "$new_zip_sha" ] || [ "$zip_psha" = "$old_zip_sha" ]; then
            log "[slot=$slot] $base_target ($from_ver -> $VERSION): degenerate patch digest; skipping"
            rm -f "$zip_path"
          else
            local pct=$((zip_psize * 100 / new_zip_size))
            log "[slot=$slot] $base_target ($from_ver -> $VERSION): $zip_name ($zip_psize B, ${pct}% of zip $new_zip_size B) verified"
            jq \
              --arg kind "zip" \
              --arg target "$base_target" \
              --arg from_sha256 "$old_zip_sha" \
              --arg from_version "$from_ver" \
              --arg file "$zip_name" \
              --argjson size "$zip_psize" \
              --arg sha256 "$zip_psha" \
              '. + [{kind: $kind, target: $target, from_sha256: $from_sha256, from_version: $from_version, file: $file, size: $size, sha256: $sha256}]' \
              "$slot_records" > "$slot_records.tmp"
            mv "$slot_records.tmp" "$slot_records"
          fi
        fi
      fi
    else
      log "[slot=$slot] $base_target ($from_ver -> $VERSION): apply or tree verification failed; discarding patch"
    fi
  else
    log "[slot=$slot] $base_target ($from_ver -> $VERSION): diff failed; skipping"
  fi

  mv "$slot_records" "$result_file"
}

for base_target in "${target_list[@]}"; do
  if [ "$DEADLINE_SECS" -gt 0 ] && [ "$SECONDS" -ge "$DEADLINE_SECS" ]; then
    log "$base_target: reached soft deadline (${SECONDS}s >= ${DEADLINE_SECS}s); keeping verified patches"
    break
  fi
  zst_target="${base_target}-zst"
  case "$base_target" in
    macos-*)
      arch=${base_target#macos-}
      stem="$MACOS_DIR/sign-opencode-rune-macos-$arch/OpenCode-Rune-$VERSION-macos-$arch"
      ;;
    windows-*)
      arch=${base_target#windows-}
      app_stem="$WINDOWS_DIR/sign-opencode-rune-windows-app/OpenCode-Rune-$VERSION-windows-$arch"
      if [ -f "$app_stem.tar.zst" ] || [ -f "$app_stem.zip" ]; then
        stem="$app_stem"
      else
        stem="$WINDOWS_DIR/sign-opencode-rune-windows/OpenCode-Rune-$VERSION-windows-$arch"
      fi
      ;;
  esac
  new_zip="$stem.zip"
  new_zst="$stem.tar.zst"
  if [ ! -f "$new_zst" ] && [ ! -f "$new_zip" ]; then
    log "$base_target: missing signed archives ($new_zst / $new_zip); skipping"
    continue
  fi

  has_new_zst=0
  new_zst_sha=""
  new_zst_size=0
  if [ -f "$new_zst" ]; then
    has_new_zst=1
    new_zst_sha=$(sha256_of "$new_zst")
    new_zst_size=$(size_of "$new_zst")
  fi

  has_new_zip=0
  new_zip_sha=""
  new_zip_size=0
  if [ -f "$new_zip" ]; then
    if [[ "$base_target" == macos-* ]] && zip_has_appledouble "$new_zip" "$work/new-$base_target.ziplist"; then
      log "$base_target: $new_zip contains __MACOSX AppleDouble entries; skipping zip-target patches"
    else
      has_new_zip=1
      new_zip_sha=$(sha256_of "$new_zip")
      new_zip_size=$(size_of "$new_zip")
    fi
  fi

  if [ "$has_new_zst" = 1 ]; then
    new_root=$(unpack_bundle_root "$base_target" "$new_zst" "$work/new/$base_target") || continue
  elif [ "$has_new_zip" = 1 ]; then
    new_root=$(unpack_bundle_root "$base_target" "$new_zip" "$work/new/$base_target") || continue
  else
    continue
  fi

  # Pre-scan history to detect any version mapped to multiple distinct SHAs on either target.
  declare -A ver_zst_sha=()
  declare -A ver_zip_sha=()
  declare -A ambiguous_ver=()
  for hist in "${history_files[@]}"; do
    hv=$(jq -r '.release.version // empty' "$hist" 2>/dev/null) || continue
    [[ "$hv" =~ $SEMVER_RE ]] && [ "${#hv}" -le 128 ] || continue
    hz=$(jq -r --arg t "$zst_target" '.release.targets[$t].sha256 // empty' "$hist" 2>/dev/null) || hz=""
    hp=$(jq -r --arg t "$base_target" '.release.targets[$t].sha256 // empty' "$hist" 2>/dev/null) || hp=""
    if [[ "$hz" =~ ^[0-9a-f]{64}$ ]]; then
      if [ -n "${ver_zst_sha[$hv]:-}" ] && [ "${ver_zst_sha[$hv]}" != "$hz" ]; then
        ambiguous_ver["$hv"]=1
      else
        ver_zst_sha["$hv"]="$hz"
      fi
    fi
    if [[ "$hp" =~ ^[0-9a-f]{64}$ ]]; then
      if [ -n "${ver_zip_sha[$hv]:-}" ] && [ "${ver_zip_sha[$hv]}" != "$hp" ]; then
        ambiguous_ver["$hv"]=1
      else
        ver_zip_sha["$hv"]="$hp"
      fi
    fi
  done

  seen_vers=" $VERSION "
  seen_zst_shas=" $new_zst_sha "
  seen_zip_shas=" $new_zip_sha "
  generated=0
  hist_idx=0
  slot_counter=0
  hist_total=${#history_files[@]}

  while [ "$generated" -lt "$HISTORY_COUNT" ] && [ "$hist_idx" -lt "$hist_total" ]; do
    if [ "$DEADLINE_SECS" -gt 0 ] && [ "$SECONDS" -ge "$DEADLINE_SECS" ]; then
      log "$base_target: reached soft deadline (${SECONDS}s >= ${DEADLINE_SECS}s) with $generated/$HISTORY_COUNT patch(es); stopping waves"
      break
    fi

    need=$((HISTORY_COUNT - generated))
    batch_limit=$((need < JOBS ? need : JOBS))
    batch_zst_shas="$seen_zst_shas"
    batch_zip_shas="$seen_zip_shas"
    wave_pids=()
    wave_slots=()
    wave_slot_dirs=()
    wave_results=()

    while [ "${#wave_pids[@]}" -lt "$batch_limit" ] && [ "$hist_idx" -lt "$hist_total" ]; do
      hist="${history_files[$hist_idx]}"
      hist_idx=$((hist_idx + 1))

      from_ver=$(jq -r '.release.version // empty' "$hist" 2>/dev/null) || continue
      [[ "$from_ver" =~ $SEMVER_RE ]] && [ "${#from_ver}" -le 128 ] || continue
      if [ -n "${ambiguous_ver[$from_ver]:-}" ]; then
        log "$base_target: skipping ambiguous version $from_ver (multiple SHAs in history)"
        continue
      fi
      case "$seen_vers" in *" $from_ver "*) continue ;; esac

      old_zst_sha=$(jq -r --arg t "$zst_target" '.release.targets[$t].sha256 // empty' "$hist" 2>/dev/null) || old_zst_sha=""
      old_zst_url=$(jq -r --arg t "$zst_target" '.release.targets[$t].url // empty' "$hist" 2>/dev/null) || old_zst_url=""
      old_zip_sha=$(jq -r --arg t "$base_target" '.release.targets[$t].sha256 // empty' "$hist" 2>/dev/null) || old_zip_sha=""
      old_zip_url=$(jq -r --arg t "$base_target" '.release.targets[$t].url // empty' "$hist" 2>/dev/null) || old_zip_url=""
      [[ "$old_zst_sha" =~ ^[0-9a-f]{64}$ ]] || { old_zst_sha=""; old_zst_url=""; }
      [[ "$old_zip_sha" =~ ^[0-9a-f]{64}$ ]] || { old_zip_sha=""; old_zip_url=""; }

      # Prefer downloading the smaller prior .tar.zst when published; fall back to .zip for pre-#1747 history.
      dl_sha="" dl_url="" dl_ext=""
      if [ -n "$old_zst_sha" ] && [ -n "$old_zst_url" ]; then
        dl_sha="$old_zst_sha"; dl_url="$old_zst_url"; dl_ext="tar.zst"
      elif [ -n "$old_zip_sha" ] && [ -n "$old_zip_url" ]; then
        dl_sha="$old_zip_sha"; dl_url="$old_zip_url"; dl_ext="zip"
      else
        continue
      fi

      # Determine from_sha256 for the -zst target (uses prior -zst sha when present, else prior .zip sha
      # so users upgrading from a pre-#1747 .zip build still match from_sha256 directly on -zst).
      zst_from_sha="${old_zst_sha:-$old_zip_sha}"
      want_zst=0
      if [ "$has_new_zst" = 1 ] && [ -n "$zst_from_sha" ]; then
        case "$batch_zst_shas" in *" $zst_from_sha "*) ;; *) want_zst=1 ;; esac
      fi
      want_zip=0
      if [ "$has_new_zip" = 1 ] && [ -n "$old_zip_sha" ]; then
        case "$batch_zip_shas" in *" $old_zip_sha "*) ;; *) want_zip=1 ;; esac
      fi
      if [ "$want_zst" = 0 ] && [ "$want_zip" = 0 ]; then
        continue
      fi

      download_url=$(resolve_download_url "$dl_url") || {
        log "$base_target: unsupported URL $dl_url for $from_ver; skipping"
        continue
      }
      seen_vers="$seen_vers$from_ver "
      if [ "$want_zst" = 1 ]; then
        batch_zst_shas="$batch_zst_shas$zst_from_sha "
      fi
      if [ "$want_zip" = 1 ]; then
        batch_zip_shas="$batch_zip_shas$old_zip_sha "
      fi

      slot_counter=$((slot_counter + 1))
      slot_dir="$work/slot-$base_target-$slot_counter"
      res_file="$work/result-$base_target-$slot_counter.json"
      process_candidate \
        "$slot_counter" "$base_target" "$zst_target" "$new_root" \
        "$new_zst_sha" "$new_zst_size" "$new_zip_sha" "$new_zip_size" \
        "$from_ver" "$dl_sha" "$download_url" "$dl_ext" \
        "$zst_from_sha" "$old_zip_sha" "$want_zst" "$want_zip" \
        "$slot_dir" "$res_file" &
      pid=$!
      wave_pids+=("$pid")
      wave_slots+=("$slot_counter")
      wave_slot_dirs+=("$slot_dir")
      wave_results+=("$res_file")
    done

    if [ "${#wave_pids[@]}" -eq 0 ]; then
      break
    fi

    active_pids=("${wave_pids[@]}")
    for i in "${!wave_pids[@]}"; do
      rc=0
      wait "${wave_pids[$i]}" || rc=$?
      if [ "$rc" -ne 0 ]; then
        log "[slot=${wave_slots[$i]}] $base_target: worker exited abnormally (rc=$rc); discarding slot"
      fi
    done
    active_pids=()

    for i in "${!wave_results[@]}"; do
      res_file="${wave_results[$i]}"
      slot_dir="${wave_slot_dirs[$i]}"
      if [ -s "$res_file" ]; then
        added_any=0
        while IFS=$'\t' read -r rec_kind rec_target rec_from_sha rec_from_ver rec_file rec_size rec_sha; do
          [ -n "$rec_target" ] || continue
          staged_path="$slot_dir/staged/$rec_file"
          if [ ! -f "$staged_path" ]; then
            log "[slot=${wave_slots[$i]}] $rec_target: staged patch $rec_file missing; skipping"
            continue
          fi
          mv "$staged_path" "$OUT_DIR/$rec_file"
          append_patch "$rec_target" "$rec_from_sha" "$rec_from_ver" "$rec_file" "$rec_size" "$rec_sha"
          if [ "$rec_kind" = "zst" ]; then
            seen_zst_shas="$seen_zst_shas$rec_from_sha "
          else
            seen_zip_shas="$seen_zip_shas$rec_from_sha "
          fi
          added_any=1
        done < <(jq -r '.[] | [.kind, .target, .from_sha256, .from_version, .file, (.size | tostring), .sha256] | @tsv' "$res_file")
        if [ "$added_any" = 1 ]; then
          generated=$((generated + 1))
        fi
      fi
      rm -rf "$slot_dir" "$res_file"
    done
  done

  unset ver_zst_sha ver_zip_sha ambiguous_ver
  rm -rf "$work/new/$base_target"
done

log "delta manifest written to $manifest_out"
