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

Installs Rust + `x86_64-pc-windows-gnullvm`, builds patched x86_64 CrossOver Wine with SDL2 controller support, installs `D3DMetal.framework`, and builds `gdk-run.exe`.

### 2. Build the native Metal bridge

```bash
sh tools/macos/metal-bridge.sh target/metal tools/macos/gnullvm-cc.sh
```

### 3. Run the test suite

```bash
# Host unit tests + static repository compliance check
cargo test --workspace
cargo xtask policy

# Synthetic Metal GPU integration tests under Wine (no external title data needed)
tools/macos/test-metal.sh
```

### 4. Inspect or run a user-supplied GDK / homebrew binary

The runtime reports Xbox Series S by default. Pass `--console series-x` to test Xbox Series X.

Configure paths outside this repository in `macbox.toml` (see [macbox.example.toml](macbox.example.toml)):

```bash
tools/macos/run.sh config
tools/macos/run.sh inspect /path/to/your/title.exe
MACBOX_GPU=metal tools/macos/run.sh run --execute /path/to/your/title.exe
```

With native Metal (`MACBOX_GPU=metal`), FidelityFX upscaling defaults to a clean-room bilinear spatial pass (set `MACBOX_FIDELITYFX_SPATIAL=0` to let a title's own FidelityFX DLLs run instead). This mode disables temporal jitter.

If a title uses BCPack DirectStorage decompression, supply external format tables via `MACBOX_BCPACK_TABLES=/path/to/external-tables.bin` (no proprietary tables ship in this repository).

## Documentation

- [docs/architecture.md](docs/architecture.md) — Crate boundaries and runtime data flow
- [docs/macos.md](docs/macos.md) — Apple Silicon Metal backend, Wine build, controllers, and profiling flags
- [docs/replay.md](docs/replay.md) — Single-frame GPU capture and offline replay benchmarking
- [docs/asset-policy.md](docs/asset-policy.md) — Asset policy and review requirements
- [DEVELOPING.md](DEVELOPING.md) — Local workflow, hooks, and testing
- [CONTRIBUTING.md](CONTRIBUTING.md) — Contribution guidelines and PR checklist

## License

The workspace declares GPL-3.0-or-later. The loader, runtime and shader compiler include inherited compatibility-layer code. The original license grant and import revision for each inherited component still need verification. See [LICENSE](LICENSE) and [third-party notices](docs/provenance.md).
