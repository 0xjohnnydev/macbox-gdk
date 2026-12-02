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
tools/macos/test-metal.sh     # 65 synthetic Metal GPU tests under Wine
```

## Changelog

- **Streaming CPU & write-watch pacing:** Defaulted `MACBOX_HOT_OPEN=4` on native Metal with lock-free atomic read-side takes, frame-windowed streak promotion for dynamic texture pages, shorter guard-lock holds, batched unprotects, direct-reservation `PAGE_SCRATCH` texture hashing, `WRAPS`-backed descriptor-heap sync (eliminating per-page `VirtualQuery` calls), relaxed inner descriptor writes, and per-wrap/per-address ring validation (`REMOVED_RING` / `GROW_RING`) to avoid unnecessary segment re-resolution. Added per-phase CPU breakdown telemetry under `MACBOX_METAL_STATS=1`.
- **Native Metal shader defaults:** Defaulted `MACBOX_UAV_SIZE_LEVEL0` and `MACBOX_CODE_TABLE_LOADS` on whenever `MACBOX_GPU=metal` is active.
- **Memory & compile-stall reductions:** Added console-RAM-bounded Metal texture eviction, zero-copy skip for detached pages in direct physical reservations, lock-light non-overlapping wrapping, batched physical unmaps, 4–8 MiB coalesced spans with cold-span eviction, `WrapCacheGuard` in `MetalQueue::pump`, and live-gameplay compute (`20 ms`) / graphics (`12 ms`) pipeline wait budgets.
- **MetalFX & presentation:** Added native `MTLFXTemporalScaler` (default, with Halton jitter queries), `MTLFXSpatialScaler`, bilinear fallback, `RGB9E5` destination packing, hardware linear presentation/overlay filtering, aspect-preserving letterboxing, and exact client-ratio window sizing.
- **Concurrent compute & CI:** Enabled pipeline-ordered concurrent compute encoders (`MACBOX_METAL_SERIAL_COMPUTE=pipeline`), `MACBOX_METAL_FAST_IR=1`, AMD `clzero` translation for Rosetta, bundled BCPack tables, and `65/65` synthetic Metal tests.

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
