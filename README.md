# MacBox GDK

An open-source, clean-room Xbox Series X|S (GDK) compatibility layer for Apple Silicon Macs and Windows. It pairs a **native Apple Metal GPU backend** (`MACBOX_GPU=metal`) with an RDNA2-to-DXIL shader recompiler, a PE32+ loader, and standalone console runtime implementations.

> **Clean-room & user-supplied binaries only:** This repository ships zero game executables, game assets, media/screenshots, encryption keys, DRM circumvention, or title-specific patches. See [Clean-Room Design & DMCA Compliance](#clean-room-design--dmca-compliance).

---

## Quick Start (Apple Silicon macOS)

### Prerequisites

- **Mac:** Apple Silicon (M1 or newer), macOS 15+ with Rosetta 2 (`softwareupdate --install-rosetta`)
- **Tools:** Xcode Command Line Tools (`xcode-select --install`) and [Homebrew](https://brew.sh)
- **Apple Toolkit:** Game Porting Toolkit `.dmg` downloaded into `~/Downloads` (provides `D3DMetal.framework` and `libmetalirconverter.dylib`)

### 1. Set up the toolchain and runtime

```bash
./setup.sh
```

Installs Rust (`x86_64-pc-windows-gnullvm`), builds patched x86_64 CrossOver Wine with SDL2 controller support, installs `D3DMetal.framework`, compiles the native Metal bridge (`target/metal`), and builds `gdk-run.exe`.

### 2. Verify with the synthetic test suite

```bash
# Host unit tests and static repository compliance check
cargo test --workspace
cargo xtask policy

# 65 synthetic Metal GPU integration tests under Wine (no external title data required)
tools/macos/test-metal.sh
```

### 3. Run a user-supplied GDK executable (Latest Stable Configuration)

Keep all title files, caches, and save data **outside this repository** (the runtime refuses paths inside the source tree).

Use [`tools/macos/run.sh`](tools/macos/run.sh) pointing at an unpacked GDK package executable (typically alongside its `MicrosoftGame.Config`, DLLs, and data files). POSIX macOS paths work directly—`run.sh` automatically selects native Metal, builds `target/metal` if needed, wires all verified Apple Silicon stability/clarity/performance flags, keeps Wine's prefix and caches outside the repo, and converts POSIX paths to Wine `Z:\` paths:

```bash
# Latest stable run (recommended): native Metal + Series S profile + all verified Apple Silicon defaults
tools/macos/run.sh run --execute /path/to/your/gdk-title/your_title.exe

# Optional: inspect PE imports and metadata without executing
tools/macos/run.sh inspect /path/to/your/gdk-title/your_title.exe

# Optional: store caches and saves in custom directories outside this repo
MACBOX_CACHE_DIR=/path/to/cache \
MACBOX_DATA_DIR=/path/to/saves \
MACBOX_METAL_CACHE=/path/to/metal-cache \
  tools/macos/run.sh run --execute /path/to/your/gdk-title/your_title.exe

# Optional: run with Xbox Series X profile (higher memory/GPU load; Series S is the recommended default)
tools/macos/run.sh run --execute /path/to/your/gdk-title/your_title.exe --console series-x
```

> **First launch:** The first run builds the translated DXIL shader cache and sharded Metal `MTLBinaryArchive` cache on disk (so initial frame times are slower while shaders compile). Subsequent launches reuse the warm cache automatically.

#### What `tools/macos/run.sh` Enables by Default

Every switch below is set automatically by `tools/macos/run.sh` and can be overridden in your shell environment (e.g., `MACBOX_BVH_BUILDER=0 tools/macos/run.sh ...`):

- **Backend & console profile:** `MACBOX_GPU=metal`, Series S profile (`--console series-s`, default), built-in BCPack tables, native Apple MetalFX temporal upscaler (`MACBOX_FIDELITYFX_METALFX=temporal` default, with Halton jitter, `spatial`, and `bilinear` modes), hardware linear aspect-preserving present, Series S multi-plane overlay compositing (`MACBOX_PRESENT_PLANE=0`, `MACBOX_PRESENT_COMPOSITE=1`), `MACBOX_SCREEN_PASS_WAIT=15`
- **Shader clarity & GPU compute optimizations:** `MACBOX_UAV_SIZE_LEVEL0=1` and `MACBOX_CODE_TABLE_LOADS=1` (also enabled by default under `MACBOX_GPU=metal`), `MACBOX_FAST_MATH=1`, `MACBOX_FAST_FLUSH=1`, `MACBOX_SHADER_CLEAN=1`, `MACBOX_HALVES_FAST_FIRST=1`, `MACBOX_SHADER_OPT=64`, `MACBOX_QUAD_SWAP=1`, `MACBOX_METAL_FAST_IR=1`
- **RDNA2 wave64-to-SIMD32 compatibility:** `MACBOX_HALVES_LOCAL=1`, `MACBOX_HALVES_SHARED_LDS=1`, `MACBOX_HALVES_EXCHANGE=1`, `MACBOX_HALVES_WALK=1`, `MACBOX_HALVES_LDS_ROUNDS=1`, `MACBOX_HALVES_WHOLE_WAVE=1`, `MACBOX_DESCRIPTOR_AS_DATA=1`
- **Memory, ray tracing, DirectStorage & input:** `MACBOX_FAULT_TRACKING=1`, `MACBOX_ALIAS_BUFFERS=1`, `MACBOX_COPY_ORDER=split`, `MACBOX_BVH_BUILDER=1`, `MACBOX_DISPATCH_CLAMPS=1`, `MACBOX_BATCH_CLAMPS=1`, `MACBOX_METAL_BC_CASTS=1`, `MACBOX_NULL_PAGE=1`, `MACBOX_PLACED_TWIN=1`, `MACBOX_VIEW_INLINE=all`, `MACBOX_DSTORAGE_ORDER=1`, `MACBOX_DSTORAGE_OPTIONS=1`, `MACBOX_INPUT_LATCH=1`

<details>
<summary>Running <code>gdk-run.exe</code> directly under Wine (without <code>tools/macos/run.sh</code>)</summary>

If you launch `gdk-run.exe` from your own script or Wine bottle instead of `tools/macos/run.sh`, export these variables to match the latest stable preset (converting paths passed to `gdk-run.exe` to Wine `Z:\...` paths):

```bash
export WINEDEBUG=-all
export WINEDLLOVERRIDES='mscoree,mshtml=;winedbg.exe=d;d3d12,d3d12core,dxgi=b'
export ROSETTA_ADVERTISE_AVX=1
export WINEDLLPATH="/path/to/macbox-gdk/target/metal"

export MACBOX_GPU=metal
export MACBOX_METAL_DLL='Z:\path\to\macbox-gdk\target\metal\x86_64-windows\macbox_metal.dll'
export MACBOX_MSC_LIB='/path/to/D3DMetal.framework/Versions/A/Resources/libmetalirconverter.dylib'
export MACBOX_METAL_CACHE="$HOME/Library/Caches/macbox-gdk/metal-cache"

export MACBOX_FAULT_TRACKING=1 MACBOX_ALIAS_BUFFERS=1 MACBOX_COPY_ORDER=split
export MACBOX_DSTORAGE_ORDER=1 MACBOX_DSTORAGE_OPTIONS=1
export MACBOX_HALVES_LOCAL=1 MACBOX_HALVES_SHARED_LDS=1 MACBOX_HALVES_EXCHANGE=1
export MACBOX_HALVES_WALK=1 MACBOX_HALVES_LDS_ROUNDS=1 MACBOX_HALVES_WHOLE_WAVE=1
export MACBOX_HALVES_FAST_FIRST=1 MACBOX_UAV_SIZE_LEVEL0=1 MACBOX_CODE_TABLE_LOADS=1
export MACBOX_SHADER_CLEAN=1 MACBOX_FAST_MATH=1 MACBOX_FAST_FLUSH=1
export MACBOX_DESCRIPTOR_AS_DATA=1 MACBOX_SHADER_OPT=64 MACBOX_QUAD_SWAP=1
export MACBOX_BVH_BUILDER=1 MACBOX_DISPATCH_CLAMPS=1 MACBOX_BATCH_CLAMPS=1
export MACBOX_METAL_BC_CASTS=1 MACBOX_NULL_PAGE=1 MACBOX_PLACED_TWIN=1
export MACBOX_VIEW_INLINE=all MACBOX_INPUT_LATCH=1
```

</details>

#### Useful Runtime Overrides

| Option / Variable | Effect |
|---|---|
| `--console series-x` | Report Xbox Series X instead of the default Series S profile |
| `MACBOX_WINDOW_MAX=1280x720` | Cap the initial window size (`MACBOX_PRESENT_MAX=1280x720` caps swapchain present size) |
| `MACBOX_METAL_FPS_OVERLAY=0` | Hide the built-in Metal FPS HUD overlay |
| `MACBOX_METAL_STATS=1\|2\|3` | Enable built-in Metal hardware counters (`1`), pass timings (`2`), or per-pipeline compute timings (`3`) |
| `MACBOX_LOG=info` | Print frame summaries (`fps`, `frame_ms`, `gpu_ms`, `upload_ms`) and runtime logs |
| `MACBOX_FIDELITYFX_METALFX=temporal\|spatial\|bilinear` | Select the native MetalFX upscaler backend (`temporal` default, `spatial`, or `bilinear` compute fallback) |
| `MACBOX_FIDELITYFX_SPATIAL=0` | Disable the native Metal FidelityFX upscaler stand-in |
| `MACBOX_METAL_STRETCH=1` | Stretch presented frame to fill the drawable instead of aspect-preserving letterboxing |
| `MACBOX_HOT_OPEN=<k\|0>` | Keep frequently-written tracked pages open after `k` consecutive hits (`4` by default on native Metal; `0` disables) |
| `MACBOX_COMPUTE_BUDGET_MS=<ms>` | Live-gameplay per-frame wait budget for newly compiled compute pipelines (default `20` ms; graphics default `12` ms via `MACBOX_GRAPHICS_BUDGET_MS`) |
| `MACBOX_BVH_BUILDER=0` | Disable ray-tracing acceleration-structure builder dispatches |
| `MACBOX_GPU=d3d12` | Use Apple's D3DMetal instead of the default native Metal backend |
| `MACBOX_CACHE_DIR` / `MACBOX_DATA_DIR` | Override shader-cache and save-data directories outside the repo (or configure [macbox.example.toml](macbox.example.toml)) |

See [docs/macos.md](docs/macos.md) for the full list of switches and controller setup.

---

## Native Metal Backend

Built from [tools/macos/metal-bridge.sh](tools/macos/metal-bridge.sh) into `macbox_metal.so` + `macbox_metal.dll`:

- **Direct D3D12.X → Metal translation:** Bypasses D3D12 emulation via a thin Wine Unix/PE bridge and Apple's Metal Shader Converter (`libmetalirconverter.dylib`).
- **Apple Silicon TBDR optimizations:** Two-fence cross-encoder render pipelining, hoisted indirect-draw argument clamping, batched write-mode depth-twin synchronization, full-SIMD compute/mesh PSOs, and persistent sharded `MTLBinaryArchive` caching.
- **Accurate compute & upscaling support:** Handles both group-counted and thread-counted compute dispatches (masking out-of-bounds lanes in partial groups) and includes a clean-room native Apple MetalFX temporal/spatial upscaler (plus bilinear fallback, `RGB9E5` and float targets, and optional RCAS sharpening) implementing the public MIT FidelityFX C ABI.
- **Hardware GPU profiler:** Built-in frame counters (`MACBOX_METAL_STATS=1`), Apple Silicon stage-boundary timestamps (`=2`), and isolated per-pipeline compute timing (`=3`).

---

## Architecture

| Crate | Responsibility |
|---|---|
| `apps/gdk-run` | CLI front end (`run`, `inspect`, `census`, `translate`, `shader-info`, `replay`, `config`, `gpu-check`) |
| `crates/gdk-pe` | PE32+ parsing, import/export inspection, and import-library enumeration |
| `crates/gdk-loader` | Relocating PE loader, TLS/unwind setup, and Rosetta instruction compatibility helpers |
| `crates/gdk-hle` | Console runtime libraries (`xgameruntime`, `d3d12_xs`, `dstorage`, `GameInput`, `XMem`, `XAudio2`/`XMA`, `XG`) |
| `crates/gdk-gpu` | D3D12.X translation layer with native Metal (`src/metal/`) and host D3D12 backends |
| `crates/gdk-shader` | Console RDNA2 (GFX10.3) ISA decoder, CFG structurizer, and DXIL emitter |
| `crates/gdk-formats` | Console texture detiling, page tables, XMA audio, and BCPack decoder |
| `crates/gdk-pipeline` | On-disk shader and pipeline caching (strictly outside the repository) |
| `crates/gdk-core` | Configuration, logging, and runtime external-path policy enforcement |
| `xtask` | Static repository compliance & asset policy verifier (`cargo xtask policy`) |

---

## Clean-Room Design & DMCA Compliance

MacBox GDK is an independent interoperability project intended solely for executables you authored or are legally authorized to run:

| Safeguard | Implementation |
|---|---|
| **No third-party game assets or media** | Zero game binaries, content archives, textures, audio, screenshots, gameplay footage, or encryption keys. All tracked files are small UTF-8 text files, except the explicitly exempted 76 KB BCPack format constant tables (`crates/gdk-formats/src/bcpack-tables.bin`). |
| **Title-agnostic platform APIs** | Implements generic, documented interfaces (PE32+, GDK runtime, D3D12.X, DirectStorage, GameInput, XMA, RDNA2 ISA, MIT FidelityFX C ABI). Contains no title-specific patches, RVA offset tables, hardcoded title/shader hashes, or proprietary archive parsers. |
| **No DRM or license bypass** | Contains no decryption routines, keys, or copy-protection circumvention. Loads unencrypted user-supplied executables only; offline `XStore` returns a store network error and `false` for all license checks. |
| **Static & runtime guardrails** | `cargo xtask policy` (CI + `.githooks/pre-commit`) enforces a strict text-only allowlist and blocks binary magic, symlinks, media markup/URLs, fingerprint-shaped hex literals, and encoded payloads ([docs/asset-policy.md](docs/asset-policy.md)). Runtime code refuses any cache, save, capture, or external path inside the repo tree. |
| **100% synthetic test suite** | All workspace unit tests and all 65 Metal GPU tests (`tools/macos/test-metal.sh`) run exclusively on synthetic HLSL shaders and `tests/fixtures/hle-probe`. |

---

## Changelog & Roadmap

### Recent Changes

- **Streaming CPU & write-watch pacing optimizations:** Enabled `MACBOX_HOT_OPEN=4` by default on native Metal with lock-free atomic read-side takes, frame-windowed streak promotion in `take_many` (opening genuinely per-frame dynamic pages while keeping cold streaming bursts guarded), shorter `take_many` guard-lock holds (`32` pages), batched `drop_many` / coalesced unprotects, read-side early exits for untracked remaps and unaliased maps, zero-syscall direct-reservation texture page hashing via an L1-hot `PAGE_SCRATCH` buffer, `WRAPS`-backed descriptor-heap sync range lookups (avoiding per-page `VirtualQuery` syscalls across write-watch protection boundaries), relaxed inner descriptor-entry stores, per-wrap/per-address ring validation (`REMOVED_RING` / `GROW_RING`) to skip unrelated segment re-resolution at submission, and a per-phase CPU breakdown under `MACBOX_METAL_STATS=1` (`65/65` synthetic Metal tests).
- **Native Metal shader-switch defaults:** `MACBOX_UAV_SIZE_LEVEL0` and `MACBOX_CODE_TABLE_LOADS` now default to enabled whenever `MACBOX_GPU=metal` is active (with explicit `=0` opt-out), preventing blocky writable-UAV dimension artifacts when launching `gdk-run.exe` outside `tools/macos/run.sh`.
- **Streaming memory, lock contention & compile-stall reductions:** Console-RAM-bounded Metal texture eviction, zero-copy skip for unwrapped detached pages in direct physical reservations, lock-light non-overlapping buffer wrapping, batched physical unmaps, 4–8 MiB coalesced physical spans with cold-span eviction, `WrapCacheGuard` in `MetalQueue::pump`, and live-gameplay compute (`20 ms`) / graphics (`12 ms`) pipeline wait budgets.
- **MetalFX temporal upscaling & linear aspect-preserving present:** Native `MTLFXTemporalScaler` (default, with Halton(2,3) jitter phase/offset queries), `MTLFXSpatialScaler`, bilinear fallback, `RGB9E5` destination packing, hardware linear presentation/overlay filtering, aspect-preserving letterboxing, and exact client-ratio window sizing (bridge ABI 16, macOS 15 SDK compatible).
- **Concurrent compute & fast IR defaults:** Pipeline-ordered concurrent Metal compute (`MACBOX_METAL_SERIAL_COMPUTE=pipeline`), `MACBOX_METAL_FAST_IR=1`, and AMD `clzero` clear-loop translation for non-CLZERO / Rosetta hosts.
- **DirectStorage & CI hardening:** Bundled BCPack format constant tables by default, cross-platform GitHub Actions CI (`policy`, host tests, Windows non-D3D12 tests, Clippy correctness), and `65/65` synthetic hardware Metal tests.

### Active Roadmap

- [ ] **Descriptor mirroring & high-load streaming pacing:** Further reduce CPU time spent scanning and mirroring large shader-visible descriptor heaps and eliminate remaining frame-gap spikes during heavy multi-zone asset bursts.
- [ ] **Long-session GPU memory cap:** Track and bound long-lived Metal texture/heap/staging allocations so extended multi-zone sessions stay flat on unified memory without drifting upward over time.
- [ ] **Wave64-to-SIMD32 compute accuracy:** Expand exact cross-half LDS/UAV ordering coverage (`MACBOX_HALVES_ORDER`, `MACBOX_HALVES_LDS_ORDER`, `MACBOX_HALVES_ACROSS`) with minimal barrier overhead.
- [ ] **GPU throughput & shader lowering:** Continue cutting per-frame `gpu_ms` via tighter Metal encoder batching, IR lowering cleanups, and redundant barrier/render-pass elimination.
- [ ] **Synthetic coverage & macOS UX:** Expand `tests/fixtures/hle-probe` and synthetic Metal GPU tests (`tools/macos/test-metal.sh`) for streaming/eviction and temporal upscaling edge cases.

---

## Reporting Issues & Contributing

### Found an Issue? (Humans & AI Assistants)

If you—or an AI coding assistant helping you build, test, or run MacBox GDK—encounter a setup failure, crash, missing console API, shader translation bug, or Metal rendering/performance issue, please open a report on [GitHub Issues](https://github.com/0xjohnnydev/macbox-gdk/issues) (or via `gh issue create -R 0xjohnnydev/macbox-gdk`).

To help triage and fix issues quickly, include:

- **Environment:** Apple Silicon model (or Windows GPU), OS version, Game Porting Toolkit version, and commit hash (`git rev-parse --short HEAD`)
- **Command & flags:** Exact launch or test command (e.g. `tools/macos/run.sh ...`, `--console series-s|series-x`, and any `MACBOX_*` overrides)
- **Diagnostic output:** Relevant `MACBOX_LOG=info` / `MACBOX_METAL_STATS=1` lines, compiler/linker errors, failing test output (`cargo test --workspace` or `tools/macos/test-metal.sh`), or a minimal synthetic repro
- **Clean-room details only:** Describe the generic platform behavior (GDK API, PE loader, RDNA2/DXIL instruction, D3D12.X/Metal call). **Never upload or paste** proprietary binaries, game assets, screenshots/videos, shader dumps, encryption keys, executable hashes, or commercial title-specific offsets.

### Pull Requests Welcome

Pull requests are very welcome—including clean-room fixes, new GDK/D3D12.X/Metal API coverage, shader recompiler improvements, and docs—whether written manually or with AI assistance:

1. Read [CONTRIBUTING.md](CONTRIBUTING.md), [AGENTS.md](AGENTS.md), and [docs/asset-policy.md](docs/asset-policy.md) first (keep every change strictly title-agnostic and GPL-3.0-or-later compatible).
2. Add synthetic unit or Metal/DXIL shader tests covering your change.
3. Verify locally before opening a PR on [0xjohnnydev/macbox-gdk](https://github.com/0xjohnnydev/macbox-gdk/pulls):
   ```bash
   cargo xtask policy
   cargo test --workspace
   tools/macos/test-metal.sh   # when changing Metal bridge / backend code
   ```

---

## Documentation

- [docs/macos.md](docs/macos.md) — Apple Silicon Metal backend, environment variables, controllers, and testing
- [docs/architecture.md](docs/architecture.md) — Crate boundaries and runtime data flow
- [docs/replay.md](docs/replay.md) — Single-frame GPU capture and offline replay benchmarking
- [docs/asset-policy.md](docs/asset-policy.md) — Asset policy and static compliance rules
- [DEVELOPING.md](DEVELOPING.md) — Local development workflow and hooks
- [CONTRIBUTING.md](CONTRIBUTING.md) — Contribution guidelines and PR checklist

## License

The workspace declares GPL-3.0-or-later. Inherited compatibility-layer components still require upstream license grant and import-revision verification; see [LICENSE](LICENSE) and [docs/provenance.md](docs/provenance.md).
