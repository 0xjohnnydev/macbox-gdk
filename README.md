# MacBox GDK

A general-purpose Xbox Series X|S (GDK) compatibility layer for Apple Silicon Macs and Windows, featuring a **native Metal GPU backend** (`MACBOX_GPU=metal`), an RDNA2-to-DXIL shader recompiler, a PE32+ title loader, and console runtime library implementations.

Use executables you authored or have permission to test. The repository includes source for a synthetic loader probe and Metal shaders. The offline store cannot verify package ownership. Applications that require a verified store license receive an error. For scripted input, `MACBOX_KEYS` accepts timed key presses. It no longer infers menu state from draw counts.

## Architecture

| Crate | Purpose |
|---|---|
| `apps/gdk-run` | CLI front end (`inspect`, `census`, `lib-exports`, `shader-info`, `translate`, `run`, `replay`, `config`, `gpu-check`) |
| `crates/gdk-pe` | PE32+ parser, import/export inspection, and import-library enumeration |
| `crates/gdk-loader` | Relocating PE loader, TLS/unwind setup, and Rosetta store helpers |
| `crates/gdk-hle` | Console system library implementations (`xgameruntime`, `d3d12_xs`, `dstorage`, `GameInput`, `XMem`, `XAudio2`/`XMA`, `XG`, etc.) |
| `crates/gdk-gpu` | D3D12.X translation layer with a **native Metal backend** (`src/metal/`, `src/list/metal.rs`, `src/pipeline/metal.rs`) and host D3D12 backend |
| `crates/gdk-shader` | Console RDNA2 (GFX10.3) ISA decoder, CFG structurizer, and DXIL emitter |
| `crates/gdk-formats` | Console texture detiling, page tables, XMA audio, and external-table BCPack decoder |
| `crates/gdk-pipeline` | On-disk shader and pipeline caching (strictly outside the repository) |
| `crates/gdk-core` | Configuration, logging, and runtime asset-policy enforcement |
| `xtask` | Static repository compliance & asset policy verifier (`cargo xtask policy`) |

## Native Metal Backend Highlights (`tools/macos/metal-bridge.sh`)

- Compute dispatches support both group counts and individual thread counts. In a partial final group, only the requested threads can write output.
- **Direct D3D12.X → Metal translation** via a thin Wine-to-macOS Unix/PE bridge (`macbox_metal.so` / `macbox_metal.dll`) + Apple's Metal Shader Converter (`libmetalirconverter.dylib`).
- **Apple Silicon TBDR optimizations:** two-fence cross-encoder render pipelining, hoisted indirect-draw argument clamping, batched write-mode depth-twin synchronization, full-SIMD compute/mesh PSO descriptors, and persistent sharded `MTLBinaryArchive` pipeline caching.
- **Built-in hardware GPU profiler:** `MACBOX_METAL_STATS=1` (per-frame encoder/draw/dispatch/memory counters), `MACBOX_METAL_STATS=2` (Apple Silicon stage-boundary hardware GPU timestamps), and `MACBOX_METAL_STATS=3` (isolated compute pass timing and hot-pipeline breakdown).

## Quick Start (Apple Silicon macOS)

### Prerequisites
- Apple Silicon Mac (M1 or newer), macOS 15+ with Rosetta 2 (`softwareupdate --install-rosetta`)
- Xcode Command Line Tools (`xcode-select --install`) and [Homebrew](https://brew.sh)
- Apple's Game Porting Toolkit `.dmg` (for `D3DMetal.framework` and `libmetalirconverter.dylib`) downloaded into `~/Downloads`

### 1. One-step setup

```bash
./setup.sh
```

Installs Rust + `x86_64-pc-windows-gnullvm`, builds patched x86_64 CrossOver Wine with SDL2 controller support, installs `D3DMetal.framework` (including `libmetalirconverter.dylib`), compiles the native Metal bridge (`target/metal`), and builds `gdk-run.exe`.

### 2. Run the test suite

```bash
# Host unit tests + static repository compliance check
cargo test --workspace
cargo xtask policy

# Synthetic Metal GPU integration tests under Wine (no external title data needed)
tools/macos/test-metal.sh
```

### 3. Supply and run a GDK / homebrew title

Keep all title files, caches, and save data **outside this repository** (the runtime refuses paths inside the source tree).

A standard unpacked GDK package folder contains the title's PE32+ executable alongside its `MicrosoftGame.Config` and any title DLLs/content files. Pass the macOS path directly to `tools/macos/run.sh` — it automatically enables native Metal (`MACBOX_GPU=metal`), wires up the Metal bridge and Apple Silicon compatibility switches, keeps Wine's prefix/caches outside the repo, and converts POSIX paths to Wine paths:

```bash
# Inspect PE imports/metadata without running
tools/macos/run.sh inspect /path/to/your/gdk-title/your_title.exe

# Run on native Metal (reports Xbox Series S by default; pass --console series-x for Series X)
tools/macos/run.sh run --execute /path/to/your/gdk-title/your_title.exe
```

If a title uses **DirectStorage BCPack** decompression, pass your own external constant-tables file (no proprietary tables ship in this repository):

```bash
MACBOX_BCPACK_TABLES=/path/to/your/bcpack_tables.bin \
  tools/macos/run.sh run --execute /path/to/your/gdk-title/your_title.exe
```

Common optional overrides (see [docs/macos.md](docs/macos.md) for the full list):
- `--console series-x` — report Xbox Series X instead of the default Series S profile.
- `MACBOX_GPU=d3d12` — run through Apple's D3DMetal instead of native Metal.
- `MACBOX_FIDELITYFX_SPATIAL=0` — disable the default native Metal bilinear spatial upscaler (note: spatial mode disables temporal jitter).
- `MACBOX_OUTPUT=1280x720` or `MACBOX_PRESENT_MAX=1920x1080` — cap window/output size.
- `MACBOX_CACHE_DIR` / `MACBOX_DATA_DIR` (or `macbox.toml`, see [macbox.example.toml](macbox.example.toml)) — customize shader-cache and save-data folders outside the repo.

## Documentation

- [docs/architecture.md](docs/architecture.md) — Crate boundaries and runtime data flow
- [docs/macos.md](docs/macos.md) — Apple Silicon Metal backend, Wine build, controllers, and profiling flags
- [docs/replay.md](docs/replay.md) — Single-frame GPU capture and offline replay benchmarking
- [docs/asset-policy.md](docs/asset-policy.md) — Asset policy and review requirements
- [DEVELOPING.md](DEVELOPING.md) — Local workflow, hooks, and testing
- [CONTRIBUTING.md](CONTRIBUTING.md) — Contribution guidelines and PR checklist

## License

The workspace declares GPL-3.0-or-later. The loader, runtime and shader compiler include inherited compatibility-layer code. The original license grant and import revision for each inherited component still need verification. See [LICENSE](LICENSE) and [third-party notices](docs/provenance.md).
