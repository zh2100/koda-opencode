# Fast Builds

Keep local and multi-machine compile times, RAM usage, and `target/` churn low without changing production release quality.

## 1. Fastest loop (0 s Rust compile)

Most UI features belong in `plugins/*` (Psychoscript JS).

- **Debug builds (non-headless):** automatically load the repository's `plugins/` folders from disk and watch them for live reload on save.
- **Release builds (or external plugin folders):** built-ins run from embedded JS source unless loaded from disk via `--plugin-dir <path>` (or `<config>/plugins-override` / `<data>/plugins`). Pass `--plugin-hot` to watch disk-backed plugin folders and reload edits live in a running app:

```sh
# Debug build (or use scripts/dev-fast.{sh,ps1}, which pass --live --plugin-hot)
opencode-desktop --live --plugin-hot

# Prebuilt release binary watching a local plugins/ folder
opencode-desktop --live --plugin-dir ./plugins --plugin-hot
```

**Across multiple machines:** build once (or pull a dev build), sync only `plugins/` across machines, and launch with `--live --plugin-dir <path> --plugin-hot`. Zero Rust compiles on remote machines.

## 2. Fast Rust dev loop

Skip Vello, BetterOffice, ~6 MB of Office font packs (`office`), and the standalone storybook modules under `apps/desktop/src/stories/{composer,shell,timeline}/` (`stories`) via `--no-default-features --features knobs`, skip DWARF/PDB emission (`--profile dev-fast`), and keep JS plugin hot reload on (default builds keep `default = ["knobs", "office", "stories"]`):

```sh
# macOS / Linux
scripts/dev-fast.sh
scripts/dev-fast.sh --server http://127.0.0.1:4096
OPENCODE_DEV_OFFICE=1 scripts/dev-fast.sh          # opt back into Word/Excel/PPT previews
```

```powershell
# Windows (pwsh)
pwsh scripts/dev-fast.ps1
pwsh scripts/dev-fast.ps1 --server http://127.0.0.1:4096
pwsh scripts/dev-fast.ps1 -Office                  # opt back into Word/Excel/PPT previews
```

Dev dependencies compile at `opt-level = 1` with `debug = false`, keeping full `opt-level = 3` only on the frame-hot crates (`project-icon`, `rune`, `parley_engine`, `image`, `flate2`, `crc32fast`, `opencode-search`, `memchr`).

### Debugging streaming replies

For smoother streaming with Rune's debug checks enabled, run from the repository root with Node.js 18+, Git and the locked desktop dependencies already cached:

```sh
node scripts/dev-streaming.mjs build
node scripts/dev-streaming.mjs check --timings
node scripts/dev-streaming.mjs run --fixture apps/desktop/assets/fixture.json --scene streaming --size 1280x820 --scale 1 --at 4 --snap streaming.png
```

`run` forwards its arguments to the desktop app. `check` runs Cargo's type checker. The script uses `--locked --offline` and applies `scripts/rune-region.patch` to a cached copy of the pinned `rune` crate under `target/rune-streaming/`. A Cargo `paths` override selects that copy for this invocation only.

The first invocation resolves the pinned source with `cargo metadata`. Later invocations reuse the copy when the script, root manifest, lockfile, Cargo configuration, streaming profile, patch, platform and architecture match. The script checks the generated manifest and the presence of `src/lib.rs` before reuse. Treat the generated source tree as read-only. Cargo still checks build fingerprints on every invocation.

`build --timings` and `check --timings` write Cargo's report under `target/cargo-timings/`. Measure command wall time separately: discovering the source and checking for fresh units can take several seconds even when no crates compile. Switching back from ordinary Debug can relink the desktop binary while reusing the libraries. Use `check` for quick feedback on Rust edits between fixture runs; desktop library code generation can still take several minutes after a change to `session-view`.

Rune still rebuilds every reused region for verification. It compares common fields directly, including borders, corner radii and transforms. An icon with the same source and color can match without formatting the icon data. Extended layout styles and populated complex paint fields still use debug formatting. A mismatch falls back to the original full diagnostic, including text redaction.

The script also loads `scripts/dev-streaming.toml` for `opt-level=1` in `opencode-desktop`, `session-view` and `opencode-ui`. Debug symbols, overflow checks and performance warnings stay enabled. The first build can take longer and the debugger may skip inlined code or lose access to some locals. All these commands share `target/debug`; use the same command for subsequent builds.

For the compiler settings alone, use `cargo run --config scripts/dev-streaming.toml -p opencode-desktop`. For normal stepping, use `cargo run -p opencode-desktop`. Both use the original Rune dependency. The script stops on a Rune revision change: review the comparison against `print_el`, `CompactStyle`, `Cold`, `VisualBox` and `VisualCold` before updating the revision guard. Remove the local patch once the pinned Rune includes the optimization.

For a timing comparison, alternate the two binaries with compilation idle. Use `--at 4` for the busy part of the stream and `--at 9` for the whole reply. Rune excludes the first frame from the CPU mean and the count over 16.67 ms. Its reported CPU percentiles include the first frame.

Run diagnostics separately. Set `RUNE_REGION_MISS=1` to inspect row invalidations. Add `--plugin-metrics --plugin-metrics-from 2` to compare VM calls, renders and surface memo hits/misses across builds, both overall and from the first poll at or after two seconds. Keep plugins enabled for both runs.

For long sessions, use a separate fixture with older prompt/reply pairs prepended to `messages[stream.session]`. Give them unique ordered IDs and earlier timestamps. Keep the original final messages and `stream.events` intact. Compare screenshots at the same history length. Sample process memory in a separate run.

Record the first frame separately. A versioned session opened at the bottom starts with roughly 300 recent messages. Inspect `timeline.projection` over subsequent polls: each batch targets 512 messages or 2 MiB of text, whichever comes first, extending to a safe turn boundary. A single large turn can exceed either limit. Compare the maximum poll cost, sum of batch times and time until the last batch. The list receives the older rows together, so an early navigation request may wait several frames for its target. A page inserted above the partial projection restarts the batches. Edits with an uncertain offset recheck the staged spans' boundaries and structural hashes.

The `conversation-node-rail-…` memo covers the buttons. It can miss when a target, selection, prompt summary, status, navigation scope, theme or motion preference changes. Streaming reply text alone can reuse the buttons. When comparing with builds that predate this memo, count its `rune-miss` lines separately from existing regions. The current row, navigation requests and hover/focus preview still update outside the memo.

Each prompt keeps its focusable button and hit area. Above 64 prompts the pinned rail reads the window height and keeps decorative dots for two window heights. Until a measurement is available it draws all dots. Expect a `layout window` miss when the measurement arrives or the height changes. Check `--tree` for button keys, labels, focus and bounds; compare `--snap` for the visible dots.

Desktop schedules `timeline.navigation` after `timeline.projection`. It delivers pending requests after the view has resolved their row keys. To exercise this path, use `--script` to click an older prompt while history is still being projected, then select another before the last batch lands. Check the first visible message rows as well as button focus: focus alone can move before the list scrolls. The last selection should win.

For a main-thread stall, set `OPENCODE_RUNE_TRACE_POLL=1` before launching a native Debug build. Each `poll-us` line on stderr gives the frame clock (`at`, seconds), total wall time, setup (`begin`), cleanup (`end`) and each scheduled system taking at least one microsecond. All durations are in whole microseconds. Check startup separately from playback and compare a slow sample with Rune's thread CPU warning: elapsed time includes time the thread was waiting or descheduled. Timing calls add overhead, and formatting and printing the line affect the frame even though they follow the `total` measurement. Leave the variable unset for frame comparisons.

### Local streaming measurements

One Windows run (Core i7-4790, RTX 2070 SUPER, Dx12, 1280×820 at 1×) compared enhanced Debug before and after batched history, faster text scans and rail changes. The history pairs used long replies (about 24,240 characters each). Both builds played the same 136 stream events. The table shows the 9-second runs. CPU times are in milliseconds; P95 is the average of the per-run percentiles.

| Messages | Runs per build | Mean CPU, before → after | P95, before → after | Frames over 16.67 ms, before → after |
| ---: | ---: | ---: | ---: | ---: |
| 6 | 12 | 6.785 → 6.792 | 12.160 → 12.146 | 43 → 56 of 6,480 |
| 54 | 4 | 7.055 → 7.003 | 12.671 → 12.481 | 34 → 22 of 2,160 |
| 198 | 4 | 7.563 → 7.339 | 13.171 → 12.876 | 39 → 37 of 2,160 |
| 774 | 4 | 9.673 → 8.646 | 16.459 → 14.844 | 102 → 46 of 2,160 |
| 1,542 | 4 | 12.313 → 9.773 | 20.425 → 16.360 | 688 → 88 of 2,160 |

Including the 4-second runs at the same repetition counts, the frame-weighted mean went from 7.779 to 7.215 ms, with 1,207 → 356 over budget out of 21,840 frames per build. Most of the gain came from long histories. The six-message fixture had a similar mean and more over-budget frames. All runs are included.

In three separate traces at 1,542 messages, the largest history poll went from 110–118 ms to 1.3–2.1 ms. Eight polls took 9–11 ms in total and finished at 0.133 s on the fixture clock. With short replies at the same message count, three polls took 4.0–5.3 ms in total versus 3.8–4.1 ms for a single poll. Batching can increase total work while reducing the longest pause.

On the same machine, caching Rune source discovery brought an unchanged enhanced build from about 9.5 s to 5.9 s (708 fresh units). Switching from regular Debug back to enhanced took about 60 s, with one dirty binary. A desktop-only comment edit still took about four minutes to rebuild. The discovery cache saves no Rust code generation time.

## 3. Profile matrix

All profiles defined in the root `Cargo.toml`:

| Profile | Key settings | Peak RAM (`rustc`) | Clean build | Use case / scripts |
| --- | --- | --- | --- | --- |
| `dev` | `opt-level=0` workspace, `debug=2`, `opt-level=1` / `debug=false` deps (`opt-level=3` on hot crates) | ~2–4 GB | ~1–3 min | Debugger (`lldb`/WinDbg), full stack traces, `apps/desktop/scripts/dev.sh` |
| `dev-fast` | `inherits = "dev"`, `debug=0`, `codegen-units=64` | ~1.5–3 GB | ~1–2 min (fast relink) | Default local Rust iteration (`scripts/dev-fast.sh`, `scripts/dev-fast.ps1`) |
| `release-quick` | `inherits = "release"`, `lto=false`, `codegen-units=16` (`opt-level=3`, `incremental=false`) | ~3–5 GB | ~2–5 min | Fast optimized iteration, quick perf checks, Linux release packaging (`.github/workflows/release.yml` + `apps/desktop/scripts/package-linux.sh`) |
| `release-thin` | `inherits = "release"`, `lto="thin"`, `codegen-units=16` (`opt-level=3`, `incremental=false`) | ~4–6 GB | ~4–10 min | Near-release speed for perf checks and daily dogfooding |
| `perf` | `inherits = "release-quick"`, `incremental=false`, `debug=1` | ~3–5 GB | ~2–5 min | Native profiler symbols without fat-LTO cost |
| `release` | `opt-level=3`, `lto="fat"`, `codegen-units=1`, `incremental=false` | ~10 GB | ~25–60 min | Shipped binaries & PGO builds (`apps/desktop/scripts/release.ps1` on Windows x64, `apps/desktop/scripts/build-app.sh` on macOS, `apps/desktop/scripts/dev.sh --release`) |

## 4. Shared build caching, fast linkers, and disk cleanup

Configure these in your **user** `~/.cargo/config.toml` or environment — do **not** edit the repo's `.cargo/config.toml` (it pins `git-fetch-with-cli`, Windows `+crt-static`, WASM `getrandom_backend="wasm_js"` + `+simd128`, and `LIBSQLITE3_FLAGS`).

### Shared `sccache` (Windows / macOS / Linux)

Install once per machine (`cargo install sccache --locked`, `brew install sccache`, or `winget install Mozilla.sccache`), then enable in `~/.cargo/config.toml`:

```toml
[build]
rustc-wrapper = "sccache"
```

Point each machine at one shared cache backend:

| Backend | Required env vars |
| --- | --- |
| **Cloudflare R2 / S3** | `SCCACHE_BUCKET`, `SCCACHE_ENDPOINT`, `SCCACHE_REGION=auto`, `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` |
| **LAN WebDAV** | `SCCACHE_WEBDAV_ENDPOINT` (optional `SCCACHE_WEBDAV_USERNAME`, `SCCACHE_WEBDAV_PASSWORD`) |
| **LAN Redis** | `SCCACHE_REDIS=redis://<lan-host>:6379` |

```sh
sccache --show-stats
```

External crates never build incrementally, so `sccache` shares the full dependency graph even during incremental dev builds. For cold CI or shared-cache pre-warm runs, set `CARGO_INCREMENTAL=0` so workspace crates populate the cache too.

### Fast linkers

Add the matching target block to **`~/.cargo/config.toml`**:

| OS | Linker | Install | `~/.cargo/config.toml` |
| --- | --- | --- | --- |
| **Windows** | `lld-link` | `winget install LLVM.LLVM` (or VS LLVM component) | `[target.x86_64-pc-windows-msvc]`<br>`linker = "lld-link"` |
| **Linux** | `lld` or `wild` | `sudo apt install lld clang` or `cargo install --locked wild-linker` | `[target.x86_64-unknown-linux-gnu]`<br>`linker = "clang"`<br>`rustflags = ["-C", "link-arg=-fuse-ld=lld"]` |
| **macOS** | `ld_prime` (default) / `lld` | Built into Xcode 15+ (`brew install lld` optional) | Default is fast; optional `rustflags = ["-C", "link-arg=-fuse-ld=lld"]` |

For `wild` on Linux, swap the flag to `rustflags = ["-C", "link-arg=--ld-path=wild"]`. On Windows, **never** set a global `RUSTFLAGS` env var — it overrides `.cargo/config.toml`'s `+crt-static` flags; `linker = "lld-link"` preserves them.

### Reclaim `target/` disk space

```sh
cargo install cargo-sweep --locked
cargo sweep --time 14          # prune build artifacts untouched for 14+ days
cargo sweep --installed        # prune artifacts from old rustc toolchains
```

## 5. Non-generic (`dyn`) crate boundaries

Keep `features/*` entrypoints non-generic (`&dyn Host` / `&mut dyn Host` or concrete data) rather than generic over the host type (`<H: Host>`), leaving thin `H: Host + 'static` wrappers strictly at `rune::El` / `Tx` callback edges:

| Boundary style | Where LLVM compiles feature code | Rebuild cost on `apps/desktop` edit |
| --- | --- | --- |
| Generic (`fn view<H: Host>(h: &mut H)`) | Deferred into `apps/desktop` (re-monomorphized per host) | Re-optimizes feature codegen inside the final crate; breaks parallel leaf caching |
| Dynamic (`fn view(h: &mut dyn Host)`) | Once inside `features/<name>` (`.rlib`) | Leaf crate stays cached (`sccache` + Cargo); `apps/desktop` compiles only the thin adapter |

A vtable call at a feature/surface boundary costs ~1 ns against a multi-millisecond frame. Reserve generics for tiny inner loops (`#[inline]` pixel/glyph helpers) where monomorphization actually pays off.
