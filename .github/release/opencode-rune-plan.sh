#!/usr/bin/env bash
# opencode-rune-plan.sh: decides what .github/workflows/release.yml builds and publishes, from the
# event, the ref, the repository's tags, and the live browser-engine and office-engine indexes.
#
#   dev            the schedule (or a dispatch from dev): 0.0.0-dev-<run + 400> on the release
#                  service's dev channel, then tagged v0.0.0-dev-<run + 400>. Distinguishes
#                  `build-cef` (only when CEF in apps/browser-engine/Cargo.lock changes) from
#                  `build-wrapper` (when ENGINE_REVISION bumps), and builds office-engine only
#                  when its live stable.json lacks this commit's version.
#   check          a dispatch from dev: builds, signs and verifies all desktop targets, all six
#                  CEF runtimes, all six browser wrappers + combined targets, and all six office
#                  engines, published nowhere.
#   engine         a dispatch from dev: builds, signs, verifies and publishes CEF (only if missing)
#                  and the browser engine wrappers + legacy combined targets without building desktop.
#   office-engine  a dispatch from dev: builds, signs, verifies and publishes the six office engines.
. "$(dirname "$0")/lib.sh"

[ -n "$SHA" ] && [ "$SHA" = "${GITHUB_SHA:-}" ] || die "The checked-out commit $SHA is not this run's commit ${GITHUB_SHA:-}."
[ "$REF_NAME" = dev ] || die "Releases run from dev, not $REF_NAME."

release_dir=$(cd "$(dirname "$0")" && pwd)
build_desktop=true
tag=""
number=$((GITHUB_RUN_NUMBER + 400))

case "$CHANNEL" in
  dev)
    release_channel=dev release_version="0.0.0-dev-$number"
    tag="v$release_version"
    notes="https://github.com/$GITHUB_REPOSITORY/releases/tag/$tag"
    ;;
  check)
    release_channel=dev release_version="0.0.0-dev-$number"
    tag="v0.0.0-test-$number"
    notes="https://github.com/$GITHUB_REPOSITORY/commit/$SHA"
    ;;
  engine | office-engine)
    [ "$EVENT" = workflow_dispatch ] || die "Engine-only releases are dispatched from dev."
    build_desktop=false
    release_channel=stable release_version=""
    notes="https://github.com/$GITHUB_REPOSITORY/commit/$SHA"
    ;;
  *) die "Unknown channel $CHANNEL." ;;
esac

# Browser engine version from apps/browser-engine/Cargo.lock + crates/browser-pane/src/installer.rs
[ -f apps/browser-engine/Cargo.lock ] || die "Missing apps/browser-engine/Cargo.lock."
[ -f crates/browser-pane/src/installer.rs ] || die "Missing crates/browser-pane/src/installer.rs."
cef_build=$(grep -A1 '^name = "cef-dll-sys"$' apps/browser-engine/Cargo.lock |
  sed -n 's/^version = "[^"]*+\([0-9][0-9]*\.[0-9][0-9]*\.[0-9][0-9]*\)"$/\1/p')
engine_revision=$(sed -n 's/^pub const ENGINE_REVISION: u32 = \([0-9][0-9]*\);$/\1/p' crates/browser-pane/src/installer.rs)
[[ "$cef_build" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "Could not parse CEF build from apps/browser-engine/Cargo.lock (got '$cef_build')."
[[ "$engine_revision" =~ ^[0-9]+$ ]] || die "Could not parse ENGINE_REVISION from crates/browser-pane/src/installer.rs (got '$engine_revision')."
engine_version="$cef_build.$engine_revision"
engine_release_version="$cef_build-$engine_revision"

# Office engine version from apps/office-engine/Cargo.lock + features/office/src/engine/installer.rs
[ -f apps/office-engine/Cargo.lock ] || die "Missing apps/office-engine/Cargo.lock."
[ -f features/office/src/engine/installer.rs ] || die "Missing features/office/src/engine/installer.rs."
bo_ver=$(grep -A1 '^name = "betteroffice-opc"$' apps/office-engine/Cargo.lock |
  sed -n 's/^version = "\([0-9][0-9]*\.[0-9][0-9]*\.[0-9][0-9]*\)"$/\1/p')
office_revision=$(sed -n 's/^pub const OFFICE_ENGINE_REVISION: u32 = \([0-9][0-9]*\);$/\1/p' features/office/src/engine/installer.rs)
[[ "$bo_ver" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "Could not parse betteroffice-opc version from apps/office-engine/Cargo.lock (got '$bo_ver')."
[[ "$office_revision" =~ ^[0-9]+$ ]] || die "Could not parse OFFICE_ENGINE_REVISION from features/office/src/engine/installer.rs (got '$office_revision')."
office_version="$bo_ver.$office_revision"
office_release_version="$bo_ver-$office_revision"

# Query the live browser-engine index unless this is an office-engine-only dispatch.
engine_complete=true
engine_mode=none
cef_complete=true
live_linux_x64_sha256=""
live_linux_arm64_sha256=""
live_cef_linux_x64_sha256=""
live_cef_linux_arm64_sha256=""
if [ "$CHANNEL" != office-engine ]; then
  engine_state=$(bash "$release_dir/opencode-rune-check-engine.sh" --plan-state --version "$engine_release_version" --cef-version "$cef_build")
  engine_complete=$(sed -n 's/^complete=//p' <<< "$engine_state")
  engine_mode=$(sed -n 's/^mode=//p' <<< "$engine_state")
  cef_complete=$(sed -n 's/^cef_complete=//p' <<< "$engine_state")
  live_linux_x64_sha256=$(sed -n 's/^linux_x64_sha256=//p' <<< "$engine_state")
  live_linux_arm64_sha256=$(sed -n 's/^linux_arm64_sha256=//p' <<< "$engine_state")
  live_cef_linux_x64_sha256=$(sed -n 's/^cef_linux_x64_sha256=//p' <<< "$engine_state")
  live_cef_linux_arm64_sha256=$(sed -n 's/^cef_linux_arm64_sha256=//p' <<< "$engine_state")
  [[ "$engine_complete" = true || "$engine_complete" = false ]] || die "Unexpected browser engine index state '$engine_complete'."
  [[ "$cef_complete" = true || "$cef_complete" = false ]] || die "Unexpected CEF index state '$cef_complete'."
  if [ "$engine_complete" = true ]; then
    [[ "$live_linux_x64_sha256" =~ ^[0-9a-f]{64}$ ]] || die "Invalid linux-x64 sha256 '$live_linux_x64_sha256' from browser engine index."
    [[ "$live_linux_arm64_sha256" =~ ^[0-9a-f]{64}$ ]] || die "Invalid linux-arm64 sha256 '$live_linux_arm64_sha256' from browser engine index."
  fi
  if [ "$cef_complete" = true ]; then
    [[ "$live_cef_linux_x64_sha256" =~ ^[0-9a-f]{64}$ ]] || die "Invalid CEF linux-x64 sha256 '$live_cef_linux_x64_sha256' from browser engine index."
    [[ "$live_cef_linux_arm64_sha256" =~ ^[0-9a-f]{64}$ ]] || die "Invalid CEF linux-arm64 sha256 '$live_cef_linux_arm64_sha256' from browser engine index."
  fi
fi

# Query the live office-engine index unless this is a browser-engine-only dispatch.
office_complete=true
live_office_linux_x64_sha256=""
live_office_linux_arm64_sha256=""
if [ "$CHANNEL" != engine ]; then
  office_state=$(bash "$release_dir/opencode-rune-check-office.sh" --plan-state --version "$office_release_version")
  office_complete=$(sed -n 's/^complete=//p' <<< "$office_state")
  live_office_linux_x64_sha256=$(sed -n 's/^linux_x64_sha256=//p' <<< "$office_state")
  live_office_linux_arm64_sha256=$(sed -n 's/^linux_arm64_sha256=//p' <<< "$office_state")
  [[ "$office_complete" = true || "$office_complete" = false ]] || die "Unexpected office engine index state '$office_complete'."
  if [ "$office_complete" = true ]; then
    [[ "$live_office_linux_x64_sha256" =~ ^[0-9a-f]{64}$ ]] || die "Invalid linux-x64 sha256 '$live_office_linux_x64_sha256' from office engine index."
    [[ "$live_office_linux_arm64_sha256" =~ ^[0-9a-f]{64}$ ]] || die "Invalid linux-arm64 sha256 '$live_office_linux_arm64_sha256' from office engine index."
  fi
fi

reason=""
if [ "$EVENT" = schedule ] && [ "$CHANNEL" = dev ]; then
  prefix="dev: full desktop matrix"
  last=$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/release.yml/runs?branch=dev&status=success&per_page=100" \
    --jq "[.workflow_runs[] | select(.id != $GITHUB_RUN_ID and (.display_title | startswith(\"$prefix\")))][0].head_sha // empty" || true)
  if [ "$last" = "$SHA" ]; then
    reason="dev is still at ${SHA:0:9}."
  elif [ -n "$last" ]; then
    files=$(gh api "repos/$GITHUB_REPOSITORY/compare/$last...$SHA" --jq '.files[]?.filename' || true)
    count=$(grep -c . <<< "$files" || true)
    app='^(apps/desktop/|apps/installer/|apps/browser-engine/|apps/office-engine/|crates/|features/|vendor/|plugins/|Cargo\.toml$|Cargo\.lock$|rust-toolchain\.toml$|\.cargo/|\.github/workflows/release\.yml$|\.github/release/)'
    if [ "$count" -gt 0 ] && [ "$count" -lt 300 ] && ! grep -Eq "$app" <<< "$files"; then
      reason="no app or engine file changed between ${last:0:9} and ${SHA:0:9}."
    fi
  fi
  [ -z "$reason" ] || build_desktop=false
fi

build_cef=false
build_wrapper=false
build_office_engine=false
linux_x64_sha256=""
linux_arm64_sha256=""
cef_linux_x64_sha256=""
cef_linux_arm64_sha256=""
office_linux_x64_sha256=""
office_linux_arm64_sha256=""

case "$CHANNEL" in
  check)
    build_cef=true
    build_wrapper=true
    build_office_engine=true
    ;;
  engine)
    if [ "$engine_complete" = true ]; then
      die "Browser engine $engine_release_version is already complete; bump ENGINE_REVISION or CEF to publish a new engine."
    fi
    build_wrapper=true
    if [ "$cef_complete" = false ]; then
      build_cef=true
    else
      cef_linux_x64_sha256=$live_cef_linux_x64_sha256
      cef_linux_arm64_sha256=$live_cef_linux_arm64_sha256
    fi
    ;;
  office-engine)
    if [ "$office_complete" = true ]; then
      die "Office engine $office_release_version is already complete; bump OFFICE_ENGINE_REVISION or BetterOffice to publish a new engine."
    fi
    build_office_engine=true
    ;;
  dev)
    if [ "$engine_complete" = false ]; then
      build_wrapper=true
      if [ "$cef_complete" = false ]; then
        build_cef=true
      else
        cef_linux_x64_sha256=$live_cef_linux_x64_sha256
        cef_linux_arm64_sha256=$live_cef_linux_arm64_sha256
      fi
      build_desktop=true
      reason=""
    else
      linux_x64_sha256=$live_linux_x64_sha256
      linux_arm64_sha256=$live_linux_arm64_sha256
      if [ "$engine_mode" = split ]; then
        cef_linux_x64_sha256=$live_cef_linux_x64_sha256
        cef_linux_arm64_sha256=$live_cef_linux_arm64_sha256
      fi
    fi
    if [ "$office_complete" = false ]; then
      build_office_engine=true
      build_desktop=true
      reason=""
    else
      office_linux_x64_sha256=$live_office_linux_x64_sha256
      office_linux_arm64_sha256=$live_office_linux_arm64_sha256
    fi
    ;;
esac

build_engine=false
if [ "$build_cef" = true ] || [ "$build_wrapper" = true ]; then
  build_engine=true
fi

if [ "$build_wrapper" = false ] && [ "$build_desktop" = true ]; then
  [[ "$linux_x64_sha256" =~ ^[0-9a-f]{64}$ ]] || die "Missing valid browser linux-x64 sha256 for desktop build."
  [[ "$linux_arm64_sha256" =~ ^[0-9a-f]{64}$ ]] || die "Missing valid browser linux-arm64 sha256 for desktop build."
fi
if [ "$build_office_engine" = false ] && [ "$build_desktop" = true ]; then
  [[ "$office_linux_x64_sha256" =~ ^[0-9a-f]{64}$ ]] || die "Missing valid office linux-x64 sha256 for desktop build."
  [[ "$office_linux_arm64_sha256" =~ ^[0-9a-f]{64}$ ]] || die "Missing valid office linux-arm64 sha256 for desktop build."
fi

{
  echo "channel=$CHANNEL"
  echo "service=https://anoma.ly/release"
  echo "tag=$tag"
  echo "notes-url=$notes"
  echo "release-channel=$release_channel"
  echo "release-version=$release_version"
  echo "build-desktop=$build_desktop"
  echo "cef-version=$cef_build"
  echo "engine-version=$engine_version"
  echo "engine-release-version=$engine_release_version"
  echo "build-cef=$build_cef"
  echo "build-wrapper=$build_wrapper"
  echo "build-engine=$build_engine"
  echo "linux-x64-sha256=$linux_x64_sha256"
  echo "linux-arm64-sha256=$linux_arm64_sha256"
  echo "cef-linux-x64-sha256=$cef_linux_x64_sha256"
  echo "cef-linux-arm64-sha256=$cef_linux_arm64_sha256"
  echo "office-version=$office_version"
  echo "office-release-version=$office_release_version"
  echo "build-office-engine=$build_office_engine"
  echo "office-linux-x64-sha256=$office_linux_x64_sha256"
  echo "office-linux-arm64-sha256=$office_linux_arm64_sha256"
} >> "$GITHUB_OUTPUT"
if [ "$build_desktop" = false ] && [ "$build_engine" = false ] && [ "$build_office_engine" = false ]; then
  echo "Nothing to build: $reason (browser $engine_release_version [mode=$engine_mode] and office $office_release_version are already complete)." >> "$GITHUB_STEP_SUMMARY"
elif [ "$CHANNEL" = engine ]; then
  echo "Planned browser engine ($CHANNEL): $engine_release_version (CEF $cef_build, build-cef=$build_cef, build-wrapper=$build_wrapper) at $SHA." >> "$GITHUB_STEP_SUMMARY"
elif [ "$CHANNEL" = office-engine ]; then
  echo "Planned office engine ($CHANNEL): $office_release_version ($office_version) at $SHA." >> "$GITHUB_STEP_SUMMARY"
else
  echo "Planned OpenCode (Rune) ($CHANNEL): $release_channel $release_version${tag:+ ($tag)}, browser $engine_release_version (CEF $cef_build, build-cef=$build_cef, build-wrapper=$build_wrapper), office $office_release_version (build=$build_office_engine), every platform at $SHA." >> "$GITHUB_STEP_SUMMARY"
fi
