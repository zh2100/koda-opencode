#!/usr/bin/env bash
# opencode-rune-check-engine.sh: validates the published browser engine index at
# https://anoma.ly/release/opencode-rune/browser-engine/stable.json.
#
# The manifest atomically carries 18 targets: 6 CEF runtimes (*-cef), 6 lightweight wrappers
# (*-wrapper), and 6 real signed legacy combined targets (<os>-<arch>) so un-updated rev-30
# clients cleanly report Fault::Incompatible instead of Fault::NotPublished. Pre-split releases
# with only the 6 bare targets are recognized as mode=legacy.
#
# Modes:
#   --plan-state --version <cef-rev> [--cef-version <cef>]
#       Prints `complete=true|false`, `mode=split|legacy|none`, `cef_complete=true|false`,
#       `linux_x64_sha256=...`, `linux_arm64_sha256=...`, `cef_linux_x64_sha256=...`, and
#       `cef_linux_arm64_sha256=...`.
#   --assert-not-complete --version <cef-rev>
#       Fails if <cef-rev> already has all 12 split targets or all 6 legacy targets in the live index.
#   --assert-published --version <cef-rev> [--cef-version <cef>]
#       --linux-x64-sha256 <64-hex> --linux-arm64-sha256 <64-hex>
#       [--cef-linux-x64-sha256 <64-hex> --cef-linux-arm64-sha256 <64-hex>]
#       [--source-rs <path>]
#       Verifies the live index serves <cef-rev>, all required targets are reachable (HEAD HTTP 200
#       + matching Content-Length), Linux sha256 pins match, and --source-rs configures the same
#       hardcoded URL and trust defaults.
#
# Testing only: --index-url http://127.0.0.1:<port>/... overrides the hardcoded URL strictly for
# loopback fixtures; release.yml never passes --index-url.
. "$(dirname "$0")/lib.sh"

readonly DEFAULT_INDEX_URL="https://anoma.ly/release/opencode-rune/browser-engine/stable.json"
readonly EXPECTED_WIN_TRUST="publisher:Anomaly Innovations, Inc https://anoma.ly/"
readonly EXPECTED_MAC_TRUST="publisher:5NZ4Q7NXJ4"
readonly ENGINE_TARGETS=(windows-x64 windows-arm64 macos-arm64 macos-x64 linux-x64 linux-arm64)
readonly CEF_TARGETS=(windows-x64-cef windows-arm64-cef macos-arm64-cef macos-x64-cef linux-x64-cef linux-arm64-cef)
readonly WRAPPER_TARGETS=(windows-x64-wrapper windows-arm64-wrapper macos-arm64-wrapper macos-x64-wrapper linux-x64-wrapper linux-arm64-wrapper)

for cmd in curl jq sed awk; do
  command -v "$cmd" > /dev/null || die "opencode-rune-check-engine.sh needs $cmd."
done

mode=""
version=""
cef_version=""
linux_x64_sha256=""
linux_x64_sha256_set=false
linux_arm64_sha256=""
linux_arm64_sha256_set=false
cef_linux_x64_sha256=""
cef_linux_arm64_sha256=""
source_rs=""
index_url="$DEFAULT_INDEX_URL"

while [ $# -gt 0 ]; do
  case "$1" in
    --plan-state | --assert-not-complete | --assert-published)
      [ -z "$mode" ] || die "Specify only one mode."
      mode=$1
      shift
      ;;
    --version)
      [ $# -ge 2 ] || die "--version requires a value."
      version=$2
      shift 2
      ;;
    --cef-version)
      [ $# -ge 2 ] || die "--cef-version requires a value."
      cef_version=$2
      shift 2
      ;;
    --linux-x64-sha256 | --linux-sha256)
      [ $# -ge 2 ] || die "$1 requires a value."
      [[ "$2" =~ ^[0-9a-f]{64}$ ]] || die "Invalid $1 '$2' (expected 64 lowercase hex characters)."
      linux_x64_sha256=$2
      linux_x64_sha256_set=true
      shift 2
      ;;
    --linux-arm64-sha256)
      [ $# -ge 2 ] || die "--linux-arm64-sha256 requires a value."
      [[ "$2" =~ ^[0-9a-f]{64}$ ]] || die "Invalid --linux-arm64-sha256 '$2' (expected 64 lowercase hex characters)."
      linux_arm64_sha256=$2
      linux_arm64_sha256_set=true
      shift 2
      ;;
    --cef-linux-x64-sha256)
      [ $# -ge 2 ] || die "--cef-linux-x64-sha256 requires a value."
      if [ -n "$2" ]; then
        [[ "$2" =~ ^[0-9a-f]{64}$ ]] || die "Invalid --cef-linux-x64-sha256 '$2' (expected 64 lowercase hex characters)."
        cef_linux_x64_sha256=$2
      fi
      shift 2
      ;;
    --cef-linux-arm64-sha256)
      [ $# -ge 2 ] || die "--cef-linux-arm64-sha256 requires a value."
      if [ -n "$2" ]; then
        [[ "$2" =~ ^[0-9a-f]{64}$ ]] || die "Invalid --cef-linux-arm64-sha256 '$2' (expected 64 lowercase hex characters)."
        cef_linux_arm64_sha256=$2
      fi
      shift 2
      ;;
    --source-rs)
      [ $# -ge 2 ] || die "--source-rs requires a value."
      source_rs=$2
      shift 2
      ;;
    --index-url)
      [ $# -ge 2 ] || die "--index-url requires a value."
      case "$2" in
        http://127.0.0.1:*/*) index_url=$2 ;;
        *) die "--index-url only accepts loopback http://127.0.0.1:<port>/... for local fixture tests." ;;
      esac
      shift 2
      ;;
    *)
      die "Unknown argument: $1"
      ;;
  esac
done

[ -n "$mode" ] || die "Usage: opencode-rune-check-engine.sh --plan-state|--assert-not-complete|--assert-published --version <cef-rev> ..."
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+-[0-9]+$ ]] || die "Invalid engine release version '$version' (expected X.Y.Z-R)."
if [ -z "$cef_version" ]; then
  cef_version="${version%-*}"
fi
[[ "$cef_version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "Invalid CEF version '$cef_version' (expected X.Y.Z)."
if [ "$mode" = --assert-published ]; then
  [ "$linux_x64_sha256_set" = true ] || die "--assert-published requires --linux-x64-sha256 <64-hex>."
  [ "$linux_arm64_sha256_set" = true ] || die "--assert-published requires --linux-arm64-sha256 <64-hex>."
  if [ -n "$cef_linux_x64_sha256" ] || [ -n "$cef_linux_arm64_sha256" ]; then
    [ -n "$cef_linux_x64_sha256" ] && [ -n "$cef_linux_arm64_sha256" ] ||
      die "Specify both --cef-linux-x64-sha256 and --cef-linux-arm64-sha256 for split mode."
  fi
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

fetch_index() {
  local out="$work/index.json"
  curl -fsS --retry 3 --connect-timeout 15 --max-time 30 "$index_url" -o "$out" ||
    die "Could not fetch browser engine index $index_url."
  jq -e 'type == "object" and (.release | type == "object") and (.release.version | type == "string") and (.release.targets | type == "object")' "$out" > /dev/null ||
    die "Browser engine index $index_url is not valid release JSON."
  printf '%s' "$out"
}

target_valid() {
  local file=$1 target=$2
  jq -e --arg t "$target" '
    .release.targets[$t] as $entry
    | ($entry | type == "object")
    and ($entry.url | type == "string") and ($entry.url | length > 0)
    and ($entry.size | type == "number") and ($entry.size > 0) and ($entry.size == ($entry.size | floor))
    and ($entry.sha256 | type == "string") and ($entry.sha256 | test("^[0-9a-f]{64}$"))
  ' "$file" > /dev/null
}

cef_targets_complete_for() {
  local file=$1 want_cef=$2 live_ver live_cef target rel_url
  live_ver=$(jq -r '.release.version' "$file")
  live_cef="${live_ver%-*}"
  [ "$live_cef" = "$want_cef" ] || return 1
  for target in "${CEF_TARGETS[@]}"; do
    target_valid "$file" "$target" || return 1
    rel_url=$(jq -r --arg t "$target" '.release.targets[$t].url' "$file")
    case "$rel_url" in
      *"OpenCode-Browser-CEF-$want_cef-"*) ;;
      *) return 1 ;;
    esac
  done
  return 0
}

targets_complete() {
  local file=$1 expected_ver=$2
  shift 2
  local live_version target
  live_version=$(jq -r '.release.version' "$file")
  [ "$live_version" = "$expected_ver" ] || return 1
  for target in "$@"; do
    target_valid "$file" "$target" || return 1
  done
  return 0
}

resolve_url() {
  local base=$1 rel=$2 origin dir
  case "$rel" in
    https://* | http://*) printf '%s' "$rel" ;;
    /*)
      origin=$(printf '%s' "$base" | sed -E 's|^([a-zA-Z]+://[^/]+).*|\1|')
      printf '%s%s' "$origin" "$rel"
      ;;
    *)
      dir=${base%/*}
      printf '%s/%s' "$dir" "$rel"
      ;;
  esac
}

verify_targets_reachable() {
  local base_url=$1 file=$2
  shift 2
  local target rel_url expected_size resolved headers actual_size
  for target in "$@"; do
    target_valid "$file" "$target" ||
      die "Index $base_url lacks a valid '$target' target."
    rel_url=$(jq -r --arg t "$target" '.release.targets[$t].url' "$file")
    expected_size=$(jq -r --arg t "$target" '.release.targets[$t].size' "$file")
    resolved=$(resolve_url "$base_url" "$rel_url")
    headers="$work/head-$target.txt"
    curl -fsSI --location --retry 3 --connect-timeout 15 --max-time 30 "$resolved" -o "$headers" ||
      die "Target '$target' archive is not reachable at $resolved."
    actual_size=$(tr -d '\r' < "$headers" | awk 'BEGIN{IGNORECASE=1} /^content-length:[[:space:]]*[0-9]+[[:space:]]*$/ {v=$2} END{print v}')
    [ -n "$actual_size" ] || die "Target '$target' at $resolved returned no Content-Length header."
    [ "$actual_size" = "$expected_size" ] ||
      die "Target '$target' at $resolved has Content-Length $actual_size, expected $expected_size."
  done
}

check_source_rs() {
  local file=$1
  [ -f "$file" ] || die "Missing source.rs at $file."
  awk \
    -v expected="$DEFAULT_INDEX_URL" \
    -v win_trust="$EXPECTED_WIN_TRUST" \
    -v mac_trust="$EXPECTED_MAC_TRUST" \
    -v debug_loopback="http://127.0.0.1:47981/index.json" \
    '
    BEGIN {
      cfg = ""
      release_source = ""
      in_target = 0
      has_win = 0; has_mac_arm64 = 0; has_mac_x64 = 0; has_linux_x64 = 0; has_linux_arm64 = 0
      has_win_trust = 0; has_mac_arm64_trust = 0; has_mac_x64_trust = 0
      has_t_win_x64 = 0; has_t_win_arm64 = 0; has_t_mac_arm64 = 0; has_t_mac_x64 = 0; has_t_linux_x64 = 0; has_t_linux_arm64 = 0
      err = ""
    }
    {
      line = $0
      sub(/\r$/, "", line)
      gsub(/^[[:space:]]+|[[:space:]]+$/, "", line)
      if (line == "" || line ~ /^\/\//) next
      if (in_target) {
        if (line ~ /"windows-x64"/) has_t_win_x64 = 1
        if (line ~ /"windows-arm64"/) has_t_win_arm64 = 1
        if (line ~ /"macos-arm64"/) has_t_mac_arm64 = 1
        if (line ~ /"macos-x64"/) has_t_mac_x64 = 1
        if (line ~ /"linux-x64"/) has_t_linux_x64 = 1
        if (line ~ /"linux-arm64"/) has_t_linux_arm64 = 1
        if (line ~ /^};$/) in_target = 0
        next
      }
      if (line ~ /^const[[:space:]]+TARGET[[:space:]]*:[[:space:]]*&str[[:space:]]*=/) {
        in_target = 1; cfg = ""; next
      }
      if (line ~ /^#\[cfg\(/) {
        cfg = line; next
      }
      if (line ~ /^(pub[[:space:]]+)?const[[:space:]]+[A-Z0-9_]*SOURCE[[:space:]]*:[[:space:]]*&str[[:space:]]*=[[:space:]]*/) {
        name = line
        sub(/^(pub[[:space:]]+)?const[[:space:]]+/, "", name)
        sub(/[[:space:]]*:.*/, "", name)
        rhs = line
        sub(/^[^=]*=[[:space:]]*/, "", rhs)
        sub(/[[:space:]]*;[[:space:]]*$/, "", rhs)
        if (name == "SOURCE" && rhs == "match option_env!(\"OPENCODE_BROWSER_ENGINE_SOURCE\") {") {
          cfg = ""; next
        }
        if (rhs ~ /^".*"$/) {
          val = substr(rhs, 2, length(rhs) - 2)
        } else if (rhs == "RELEASE_SOURCE" && release_source != "") {
          val = release_source
        } else {
          err = err "unsupported SOURCE expression for " name ": " rhs "\n"
          cfg = ""; next
        }
        if (name == "RELEASE_SOURCE") {
          if (val != expected) err = err "RELEASE_SOURCE is \"" val "\", expected \"" expected "\"\n"
          else release_source = val
          cfg = ""; next
        }
        if (val != "" && val != expected) {
          if (!(cfg == "#[cfg(all(windows, debug_assertions))]" && val == debug_loopback)) {
            err = err name " under " (cfg == "" ? "<unconditional>" : cfg) " is \"" val "\", expected \"" expected "\"\n"
          }
        }
        if (name == "DEV_SOURCE") {
          if (cfg == "#[cfg(all(windows, not(debug_assertions)))]" && val == expected) has_win = 1
          else if ((cfg == "#[cfg(target_os = \"macos\")]" || cfg == "#[cfg(all(target_os = \"macos\", any(target_arch = \"aarch64\", target_arch = \"x86_64\")))]") && val == expected) { has_mac_arm64 = 1; has_mac_x64 = 1 }
          else if (cfg == "#[cfg(all(target_os = \"macos\", target_arch = \"aarch64\"))]" && val == expected) has_mac_arm64 = 1
          else if (cfg == "#[cfg(all(target_os = \"macos\", target_arch = \"x86_64\"))]" && val == expected) has_mac_x64 = 1
          else if ((cfg == "#[cfg(target_os = \"linux\")]" || cfg == "#[cfg(all(target_os = \"linux\", any(target_arch = \"x86_64\", target_arch = \"aarch64\")))]") && val == expected) { has_linux_x64 = 1; has_linux_arm64 = 1 }
          else if (cfg == "#[cfg(all(target_os = \"linux\", target_arch = \"x86_64\"))]" && val == expected) has_linux_x64 = 1
          else if (cfg == "#[cfg(all(target_os = \"linux\", target_arch = \"aarch64\"))]" && val == expected) has_linux_arm64 = 1
        }
        cfg = ""; next
      }
      if (line ~ /^(pub[[:space:]]+)?const[[:space:]]+DEV_TRUST[[:space:]]*:[[:space:]]*&str[[:space:]]*=[[:space:]]*".*";$/) {
        rhs = line
        sub(/^[^=]*=[[:space:]]*"/, "", rhs)
        sub(/";$/, "", rhs)
        if (cfg == "#[cfg(all(windows, not(debug_assertions)))]") {
          if (rhs == win_trust) has_win_trust = 1
          else err = err "windows release DEV_TRUST is \"" rhs "\", expected \"" win_trust "\"\n"
        } else if (cfg == "#[cfg(target_os = \"macos\")]" || cfg == "#[cfg(all(target_os = \"macos\", any(target_arch = \"aarch64\", target_arch = \"x86_64\")))]") {
          if (rhs == mac_trust) { has_mac_arm64_trust = 1; has_mac_x64_trust = 1 }
          else err = err "macos DEV_TRUST is \"" rhs "\", expected \"" mac_trust "\"\n"
        }
        cfg = ""; next
      }
      if (line !~ /^#\[/) cfg = ""
    }
    END {
      if (!has_win) err = err "missing windows release DEV_SOURCE == " expected "\n"
      if (!has_mac_arm64) err = err "missing macos arm64 DEV_SOURCE == " expected "\n"
      if (!has_mac_x64) err = err "missing macos x64 DEV_SOURCE == " expected "\n"
      if (!has_linux_x64) err = err "missing linux x86_64 DEV_SOURCE == " expected "\n"
      if (!has_linux_arm64) err = err "missing linux aarch64 DEV_SOURCE == " expected "\n"
      if (!has_win_trust) err = err "missing windows release DEV_TRUST == " win_trust "\n"
      if (!has_mac_arm64_trust) err = err "missing macos arm64 DEV_TRUST == " mac_trust "\n"
      if (!has_mac_x64_trust) err = err "missing macos x64 DEV_TRUST == " mac_trust "\n"
      if (!has_t_win_x64) err = err "TARGET missing windows-x64\n"
      if (!has_t_win_arm64) err = err "TARGET missing windows-arm64\n"
      if (!has_t_mac_arm64) err = err "TARGET missing macos-arm64\n"
      if (!has_t_mac_x64) err = err "TARGET missing macos-x64\n"
      if (!has_t_linux_x64) err = err "TARGET missing linux-x64\n"
      if (!has_t_linux_arm64) err = err "TARGET missing linux-arm64\n"
      if (err != "") {
        printf "%s", err > "/dev/stderr"
        exit 1
      }
    }
    ' "$file" || die "$file does not configure the required release engine defaults for all six targets."
}

index_file=$(fetch_index)

case "$mode" in
  --plan-state)
    cef_complete=false
    cef_x64=""
    cef_arm64=""
    if cef_targets_complete_for "$index_file" "$cef_version"; then
      cef_x64=$(jq -r '.release.targets["linux-x64-cef"].sha256' "$index_file")
      cef_arm64=$(jq -r '.release.targets["linux-arm64-cef"].sha256' "$index_file")
      [[ "$cef_x64" =~ ^[0-9a-f]{64}$ ]] || die "Invalid linux-x64-cef sha256 '$cef_x64' in $index_url."
      [[ "$cef_arm64" =~ ^[0-9a-f]{64}$ ]] || die "Invalid linux-arm64-cef sha256 '$cef_arm64' in $index_url."
      cef_complete=true
    fi

    if [ "$cef_complete" = true ] && targets_complete "$index_file" "$version" "${WRAPPER_TARGETS[@]}" "${ENGINE_TARGETS[@]}"; then
      linux_x64_hash=$(jq -r '.release.targets["linux-x64-wrapper"].sha256' "$index_file")
      linux_arm64_hash=$(jq -r '.release.targets["linux-arm64-wrapper"].sha256' "$index_file")
      echo "complete=true"
      echo "mode=split"
      echo "cef_complete=true"
      echo "linux_x64_sha256=$linux_x64_hash"
      echo "linux_arm64_sha256=$linux_arm64_hash"
      echo "cef_linux_x64_sha256=$cef_x64"
      echo "cef_linux_arm64_sha256=$cef_arm64"
    elif targets_complete "$index_file" "$version" "${ENGINE_TARGETS[@]}"; then
      linux_x64_hash=$(jq -r '.release.targets["linux-x64"].sha256' "$index_file")
      linux_arm64_hash=$(jq -r '.release.targets["linux-arm64"].sha256' "$index_file")
      echo "complete=true"
      echo "mode=legacy"
      echo "cef_complete=$cef_complete"
      echo "linux_x64_sha256=$linux_x64_hash"
      echo "linux_arm64_sha256=$linux_arm64_hash"
      echo "cef_linux_x64_sha256=$cef_x64"
      echo "cef_linux_arm64_sha256=$cef_arm64"
    else
      echo "complete=false"
      echo "mode=none"
      echo "cef_complete=$cef_complete"
      echo "linux_x64_sha256="
      echo "linux_arm64_sha256="
      echo "cef_linux_x64_sha256=$cef_x64"
      echo "cef_linux_arm64_sha256=$cef_arm64"
    fi
    ;;

  --assert-not-complete)
    if (cef_targets_complete_for "$index_file" "$cef_version" && targets_complete "$index_file" "$version" "${WRAPPER_TARGETS[@]}" "${ENGINE_TARGETS[@]}") ||
       (! cef_targets_complete_for "$index_file" "$cef_version" && targets_complete "$index_file" "$version" "${ENGINE_TARGETS[@]}"); then
      die "Browser engine $version is already complete in $index_url; bump ENGINE_REVISION (or CEF in apps/browser-engine/Cargo.lock) to publish a new engine."
    fi
    echo "ok - $index_url does not yet have complete browser engine $version"
    ;;

  --assert-published)
    if [ -n "$source_rs" ]; then
      check_source_rs "$source_rs"
    fi
    live_version=$(jq -r '.release.version' "$index_file")
    [ "$live_version" = "$version" ] ||
      die "Browser engine index $index_url serves '$live_version', expected '$version'."

    if [ -n "$cef_linux_x64_sha256" ]; then
      cef_targets_complete_for "$index_file" "$cef_version" ||
        die "Browser engine index $index_url lacks valid *-cef targets for CEF $cef_version."
      verify_targets_reachable "$index_url" "$index_file" "${CEF_TARGETS[@]}" "${WRAPPER_TARGETS[@]}" "${ENGINE_TARGETS[@]}"
      live_cef_x64=$(jq -r '.release.targets["linux-x64-cef"].sha256' "$index_file")
      [ "$live_cef_x64" = "$cef_linux_x64_sha256" ] ||
        die "Published linux-x64-cef sha256 '$live_cef_x64' does not match Linux x64 app pin '$cef_linux_x64_sha256'."
      live_cef_arm64=$(jq -r '.release.targets["linux-arm64-cef"].sha256' "$index_file")
      [ "$live_cef_arm64" = "$cef_linux_arm64_sha256" ] ||
        die "Published linux-arm64-cef sha256 '$live_cef_arm64' does not match Linux arm64 app pin '$cef_linux_arm64_sha256'."
      live_linux_x64=$(jq -r '.release.targets["linux-x64-wrapper"].sha256' "$index_file")
      [ "$live_linux_x64" = "$linux_x64_sha256" ] ||
        die "Published linux-x64-wrapper sha256 '$live_linux_x64' does not match Linux x64 app pin '$linux_x64_sha256'."
      live_linux_arm64=$(jq -r '.release.targets["linux-arm64-wrapper"].sha256' "$index_file")
      [ "$live_linux_arm64" = "$linux_arm64_sha256" ] ||
        die "Published linux-arm64-wrapper sha256 '$live_linux_arm64' does not match Linux arm64 app pin '$linux_arm64_sha256'."
      echo "ok - atomic dual release verified: $index_url serves $version (18 targets: 6 *-cef + 6 *-wrapper + 6 combined + 4 Linux pins matched)"
    else
      verify_targets_reachable "$index_url" "$index_file" "${ENGINE_TARGETS[@]}"
      live_linux_x64=$(jq -r '.release.targets["linux-x64"].sha256' "$index_file")
      [ "$live_linux_x64" = "$linux_x64_sha256" ] ||
        die "Published linux-x64 sha256 '$live_linux_x64' does not match Linux x64 app pin '$linux_x64_sha256'."
      live_linux_arm64=$(jq -r '.release.targets["linux-arm64"].sha256' "$index_file")
      [ "$live_linux_arm64" = "$linux_arm64_sha256" ] ||
        die "Published linux-arm64 sha256 '$live_linux_arm64' does not match Linux arm64 app pin '$linux_arm64_sha256'."
      echo "ok - legacy combined release verified: $index_url serves $version (${#ENGINE_TARGETS[@]} targets + 2 Linux pins matched)"
    fi
    ;;
esac
