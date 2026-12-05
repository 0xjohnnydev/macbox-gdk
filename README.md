# MacBox GDK

Clean-room Xbox Series X|S (GDK) compatibility layer for Apple Silicon Macs and Windows. Combines a PE32+ loader, console runtime libraries (`xgameruntime`, `d3d12_xs`, `dstorage`, `GameInput`, `XMem`, `XAudio2`/`XMA`), an RDNA2-to-DXIL shader recompiler, and a native Apple Metal backend (`MACBOX_GPU=metal`).

User-supplied, unencrypted executables only. This repository contains no game files, keys, screenshots, title-specific patches, or DRM bypasses.

## Quick Start (macOS Apple Silicon)

Requires an Apple Silicon Mac on macOS 15+ with Rosetta 2 (`softwareupdate --install-rosetta`), Xcode Command Line Tools, Homebrew, and Apple's [Game Porting Toolkit](https://developer.apple.com/download/all/?q=game%20porting%20toolkit) (provides `D3DMetal.framework` and `libmetalirconverter.dylib`).

### 1. Build the runtime and toolchain

```bash
GPTK_DMG=/path/to/Game_Porting_Toolkit.dmg ./setup.sh
```

Installs Rust (`x86_64-pc-windows-gnullvm`), builds patched x86_64 CrossOver Wine, extracts `D3DMetal.framework` / `libmetalirconverter.dylib` (auto-detected from `~/Downloads` if `GPTK_DMG` is omitted), compiles the native Metal bridge (`target/metal`), and builds `gdk-run.exe`.

### 2. Run a title

Always launch through `tools/macos/run.sh` rather than invoking `gdk-run.exe` directly. `run.sh` sets the full verified Apple Silicon configuration (`MACBOX_GPU=metal`, `WINEMSYNC=1`, Series S profile, MetalFX temporal upscaling, wave64-to-SIMD32 compute compatibility switches, write-watch tracking, and tuned DirectStorage workers) and converts POSIX paths to Wine `Z:\` paths. Running `gdk-run.exe` manually without those switches often causes visual artifacts, missing UI overlays, or poor frame pacing.

```bash
tools/macos/run.sh run --execute /path/to/your/title/executable.exe
```

Keep title packages, caches, and save data outside this repository (the runtime rejects paths inside the source tree). The first launch compiles shaders and populates the on-disk DXIL and Metal binary archive caches, so frame times settle once the cache is warm.

Useful overrides (prefix the command above):

```bash
# Store caches and saves in custom directories
MACBOX_CACHE_DIR=/path/to/cache \
MACBOX_DATA_DIR=/path/to/saves \
MACBOX_METAL_CACHE=/path/to/metal-cache \
  tools/macos/run.sh run --execute /path/to/your/title/executable.exe

# Common tuning / debug switches
MACBOX_METAL_FPS_OVERLAY=0               # hide the FPS overlay
MACBOX_WINDOW_MAX=1280x720               # cap window size
MACBOX_FIDELITYFX_METALFX=spatial        # temporal (default), spatial, or bilinear
MACBOX_LOG=info MACBOX_METAL_STATS=1     # print per-frame GPU/CPU/memory stats
```

Add `--console series-x` after the executable path to report Series X instead of the default Series S profile (Series S is recommended for lower memory and GPU load). See [docs/macos.md](docs/macos.md) for the full list of switches and keyboard/controller mappings.

## Testing

```bash
cargo test --workspace        # host unit tests
cargo xtask policy            # clean-room asset and compliance checks
tools/macos/test-metal.sh     # 83 synthetic Metal GPU tests under Wine
```

## Changelog

Grouped by day, then by area. PR numbers and contributor names are noted where a change came from outside the core team. Days before 2026-12-02 are collapsed.

### 2026-12-05

**Metal**
- `02e6a4b` — Count interpolated frames and show frame generation in the FPS HUD overlay (Jesus Velez Rodriguez, #61).
- `5eb556c` — `MACBOX_METAL_STATS` logs long GPU idle gaps and long frames (Nickolay Shuliak, #49).
- `30f8cb0` — Count typed views that miss every GPU wrap (Alexander, #65).

**Wine / audio**
- `5558f45` — Follow the macOS default audio output for live device switching via `coreaudio-follow-default-output.patch` (Ahmet Dedeler, #56).

### 2026-12-04

**Metal**
- `73e1d67` — Release held work promptly in the loader and rewrite AMD-only traps.
- `f387bd3` — Copy the depth plane between `Depth32Float_Stencil8` and `Depth32Float`.
- `9344fd0` — Cache texture descriptors, compact the viewed scan, and stage late entries after pending uploads.
- `6d6fafb` — Attach the residency set per command buffer and raise the native mesh-link threshold to 32 KiB.

**Streaming and I/O**
- `6308b27` — Write-watch/XMem: fix orphan alias page leaks, shard guard locks, coalesce remap/alias tracking.
- `cdddb37` — DirectStorage: bypass staging stalls for unstaged reads, pool request buffers, target worker wakes.
- `6de6897` — Faster BCPack decoding with cache-aligned rows and a rebuild thread.

**Docs**
- `374bc36` — Metal test count now 83; documented trap-rewrite, residency, and RT-compression switches.

### 2026-12-03

**Metal**
- `96c1fc4` — Opt-in MetalFX Frame Interpolation (`MACBOX_METALFX_FG`).
- `8dd23d1` — Direct indirect compute, per-kind archive shards, and an XPC compile throttle.
- `cb5a093` — Hardware MSAA `ResolveSubresource` (`K_RESOLVE`) with drop/refusal telemetry.
- `a06ef56` — Defaulted the proven shader, write-watch, and staged-copy switches on.
- `56417ca` — Dropped converter compatibility flag `0x100` on Apple 8/9 and keyed the cache on flags.
- `3d4f061` — Suppress App Nap per process and log wire-limit diagnostics.
- `d7f92f4` / `500f84c` — Log VM state on unwrapped typed views; rate-limit wrap retry logs (test count 70).

**Shader**
- `cd41540` — Selective `MACBOX_F16_HOST` allowlist/denylist and an FP16 GPU test.
- `d368159` — Hoist wave64 half-wave exec ballots out of divergent branches (Julian Naijm).

**D3D12.X / runtime**
- `f405fac` — Adaptive live pipeline wait budgets and a skipped-use counter.
- `ca053f4` — Hoist the `GUARDS` read lock in the `take_many` views check and guard `wrap_neighbours` overflow.
- `1c8ea00` — Allow a `MACBOX_FRAME_HZ` override in release builds.

**Quality and docs**
- `7aafa38` — Satisfy strict Clippy (`-D warnings`) on Apple Silicon (Michael McCrimmons, #28).
- `81b8d63` — List `MACBOX_SKIP_PIPELINES` in the macOS environment variables (maaalrey).

### 2026-12-02

**Metal**
- `67beea2` — Isolated MetalFX temporal/spatial encoding in dedicated retained command buffers with synchronous initialization, input usage checks, and transient `MTLCompilerService` XPC retries (`66/66` Metal tests).
- `e635978` — Use MetalFX spatial in a process without a valid code signature (Tathatvama).
- `3263232` — Draw at the window's backing scale on Retina displays (Jay Jay Bos).
- `7fe4030` — Retry a refused wrap after lifting read-only pages again (Jay Jay Bos).
- `e185eea` / `5877606` — Report pipeline archive write failures and count shards; name the nearest wraps when a typed view is refused (maxdp66).
- `60c3ac4` — Cut streaming write-watch, texture upload, descriptor-heap sync, and segment-resolution CPU overhead (`MACBOX_HOT_OPEN=4` Metal default, frame-windowed `take_many` streaks, `PAGE_SCRATCH` direct-reservation hashing, `WRAPS`-backed descriptor sync, `REMOVED_RING`/`GROW_RING` validation, `MACBOX_METAL_STATS=1` CPU breakdown; `65/65` Metal tests).
- `6a23247` — Defaulted `MACBOX_UAV_SIZE_LEVEL0` and `MACBOX_CODE_TABLE_LOADS` on native Metal.

**D3D12.X**
- `68188b2` — Stripe write-watch locks, shard lookups, and inline buffer descriptor sync.
- `da13630` / `c2b7d56` — Default `MACBOX_NMT_PAGES` on with Metal fault tracking and keep batched takes with it (maxdp66, maaalrey).

**Wine / audio**
- `d7ebcb4` / `b5a55e0` — Skip the CoreAudio event timer for polling streams, with tests (kfiramar).
- `42581ed` — Honor the restart byte in `NtQueryDirectoryObject` (Gauthier BARON).

**Tests**
- `c846567` / `ef965fb` — GPU-produced counted indirect dispatch and dispatches beyond the D3D12 group limit (Fabio Carneiro, Gauthier BARON).
- `dce631e` — `test-metal.sh` requires a signed Wine loader and a clean MetalFX temporal run (Tathatvama).

**Scripts and setup**
- `f816a81` — Defaulted `MACBOX_FAULT_TRACKING` off below macOS 27 in `tools/macos/run.sh` and fixed `docs/macos.md` env documentation.
- `6ec2754` — Refreshed `tools/macos/patches/wineserver-view-tree.patch` against CrossOver 26.3.0 so `./setup.sh` applies cleanly.
- `9aae538` — Aligned `tools/macos/run.sh` defaults (`WINEMSYNC=1`, `MACBOX_DSTORAGE_WORKERS=6`, `MACBOX_SCREEN_PASS_WAIT=15`, `MACBOX_PRESENT_COMPOSITE=1`).
- `dffcb7f` — `setup.sh` signs Wine's loaders ad hoc (Tathatvama).

<details>
<summary><strong>2026-12-01 and earlier</strong></summary>

- `7a267fd` — Cut moving memory footprint, lock contention, and compile stalls (console-RAM-bounded texture eviction, lock-light wrapping, coalesced physical spans, `WrapCacheGuard`, live compute/graphics pipeline wait budgets; `64/64` Metal tests).
- `f1bae74` — Added native MetalFX temporal upscaling (`MTLFXTemporalScaler`), `RGB9E5` packing, linear aspect-preserving presentation, and exact client-ratio window sizing.
- `bf16169` — Enabled pipeline-ordered concurrent Metal compute (`MACBOX_METAL_SERIAL_COMPUTE=pipeline`) and `MACBOX_METAL_FAST_IR=1` (`60/60` Metal tests).
- `25076a8` — Sized Metal texture eviction to host working set and reduced write-watch contention.
- `42d0a52` — Translated AMD `clzero` clear loops on non-CLZERO / Rosetta hosts.
- `3dbfac8` — Enabled generic shader clarity and compute defaults in `tools/macos/run.sh`.
- `4a83a22` / `ca7d552` — Added GitHub Actions CI (`policy`, host tests, Windows non-GPU tests, Clippy correctness).
- `414e2db` — Bundled BCPack format constant tables by default.
- `1c39214` — Streamlined the native Metal macOS launcher, setup script, and docs (`59/59` Metal tests).
- `f59bbea` — Initial clean-room MacBox GDK repository with native Metal backend (`58/58` Metal tests).

</details>

## Roadmap

- [ ] Cut remaining CPU time spent scanning and mirroring large shader-visible descriptor heaps during heavy multi-zone streaming.
- [ ] Cap long-session Metal texture/heap/staging allocations so extended runs stay flat on unified memory.
- [ ] Expand exact wave64-to-SIMD32 cross-half LDS/UAV ordering (`MACBOX_HALVES_ORDER`, `MACBOX_HALVES_LDS_ORDER`, `MACBOX_HALVES_ACROSS`) with minimal barrier cost.
- [ ] Reduce per-frame `gpu_ms` through tighter encoder batching, IR lowering cleanup, and redundant barrier elimination.
- [ ] Grow synthetic test coverage in `tests/fixtures/hle-probe` and `tools/macos/test-metal.sh`.

## Docs & Contributing

- [docs/macos.md](docs/macos.md) — macOS Metal backend, environment switches, and controls
- [docs/architecture.md](docs/architecture.md) — crate layout and runtime data flow
- [docs/replay.md](docs/replay.md) — single-frame GPU capture and offline replay
- [docs/asset-policy.md](docs/asset-policy.md) — clean-room and static policy rules
- [CONTRIBUTING.md](CONTRIBUTING.md) / [DEVELOPING.md](DEVELOPING.md) — workflow and PR guidelines

Bug reports and PRs are welcome on [GitHub](https://github.com/0xjohnnydev/macbox-gdk/issues). Include your Apple Silicon model, commit hash, exact command, and relevant `MACBOX_LOG=info` / `MACBOX_METAL_STATS=1` output — keep everything clean-room (no proprietary binaries, assets, screenshots, or hashes).

## License

Declared GPL-3.0-or-later; see [LICENSE](LICENSE) and [docs/provenance.md](docs/provenance.md).
