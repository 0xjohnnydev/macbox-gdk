# MacBox GDK

An open-source, clean-room Xbox Series X|S (GDK) compatibility layer for Apple Silicon Macs and Windows. It pairs a **native Apple Metal GPU backend** (`MACBOX_GPU=metal`) with an RDNA2-to-DXIL shader recompiler, a PE32+ loader, and standalone console runtime implementations.

> **Clean-room & user-supplied binaries only:** This repository ships zero third-party game assets, SDK headers/binaries, encryption keys, or proprietary decompression tables, and contains no DRM circumvention or title-specific patches. See [Clean-Room Design & DMCA Compliance](#clean-room-design--dmca-compliance).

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

# 59 synthetic Metal GPU integration tests under Wine (no external title data required)
tools/macos/test-metal.sh
```

### 3. Inspect or run a user-supplied GDK executable

Keep all title files, caches, and save data **outside this repository** (the runtime refuses paths inside the source tree).

Point `tools/macos/run.sh` at an unpacked GDK package executable (typically alongside its `MicrosoftGame.Config`, DLLs, and data files). POSIX macOS paths work directly—`run.sh` enables native Metal, configures Apple Silicon compatibility defaults, keeps Wine's prefix and caches outside the repo, and translates paths for Wine automatically:

```bash
# Inspect PE imports and metadata without executing
tools/macos/run.sh inspect /path/to/your/gdk-title/your_title.exe

# Run on native Metal (Series S profile by default)
tools/macos/run.sh run --execute /path/to/your/gdk-title/your_title.exe

# If the title uses DirectStorage BCPack decompression, supply your own external tables file
MACBOX_BCPACK_TABLES=/path/to/your/bcpack_tables.bin \
  tools/macos/run.sh run --execute /path/to/your/gdk-title/your_title.exe
```

#### Common Overrides

| Option / Variable | Effect |
|---|---|
| `--console series-x` | Report Xbox Series X instead of the default Series S profile |
| `MACBOX_GPU=d3d12` | Use Apple's D3DMetal instead of the default native Metal backend |
| `MACBOX_FIDELITYFX_SPATIAL=0` | Disable the default native Metal bilinear spatial upscaler (spatial mode disables temporal jitter) |
| `MACBOX_OUTPUT=1280x720` | Set the initial window resolution (`MACBOX_PRESENT_MAX` caps present size) |
| `MACBOX_CACHE_DIR` / `MACBOX_DATA_DIR` | Override shader-cache and save-data directories outside the repo (or configure [macbox.example.toml](macbox.example.toml)) |
| `MACBOX_METAL_STATS=1\|2\|3` | Enable built-in Metal hardware counters (`1`), pass timings (`2`), or hot-pipeline compute timings (`3`) |

See [docs/macos.md](docs/macos.md) for the full list of switches and controller setup.

---

## Native Metal Backend

Built from [tools/macos/metal-bridge.sh](tools/macos/metal-bridge.sh) into `macbox_metal.so` + `macbox_metal.dll`:

- **Direct D3D12.X → Metal translation:** Bypasses D3D12 emulation via a thin Wine Unix/PE bridge and Apple's Metal Shader Converter (`libmetalirconverter.dylib`).
- **Apple Silicon TBDR optimizations:** Two-fence cross-encoder render pipelining, hoisted indirect-draw argument clamping, batched write-mode depth-twin synchronization, full-SIMD compute/mesh PSOs, and persistent sharded `MTLBinaryArchive` caching.
- **Accurate compute & upscaling support:** Handles both group-counted and thread-counted compute dispatches (masking out-of-bounds lanes in partial groups) and includes a clean-room bilinear Metal spatial upscaler (`RGB9E5` and float targets) implementing the public MIT FidelityFX C ABI.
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
| `crates/gdk-formats` | Console texture detiling, page tables, XMA audio, and external-table BCPack decoder |
| `crates/gdk-pipeline` | On-disk shader and pipeline caching (strictly outside the repository) |
| `crates/gdk-core` | Configuration, logging, and runtime external-path policy enforcement |
| `xtask` | Static repository compliance & asset policy verifier (`cargo xtask policy`) |

---

## Clean-Room Design & DMCA Compliance

MacBox GDK is an independent interoperability project intended solely for executables you authored or are legally authorized to run:

| Safeguard | Implementation |
|---|---|
| **No third-party assets or media** | Zero game binaries, archives, textures, audio, screenshots, footage, console SDK files, keys, or proprietary compression tables. All tracked files are small, UTF-8 text files. |
| **Title-agnostic platform APIs** | Implements generic, documented interfaces (PE32+, GDK runtime, D3D12.X, DirectStorage, GameInput, XMA, RDNA2 ISA, MIT FidelityFX C ABI). Contains no title-specific patches, RVA offset tables, hardcoded title/shader hashes, or proprietary archive parsers. |
| **No DRM or license bypass** | Contains no decryption routines, keys, or copy-protection circumvention. Loads unencrypted user-supplied executables only; offline `XStore` returns a store network error and `false` for all license checks. |
| **Static & runtime guardrails** | `cargo xtask policy` (CI + `.githooks/pre-commit`) enforces a strict text-only allowlist and blocks binary magic, symlinks, media markup/URLs, fingerprint-shaped hex literals, and encoded payloads ([docs/asset-policy.md](docs/asset-policy.md)). Runtime code refuses any cache, save, capture, or external path inside the repo tree. |
| **100% synthetic test suite** | All workspace unit tests and all 59 Metal GPU tests (`tools/macos/test-metal.sh`) run exclusively on synthetic HLSL shaders and `tests/fixtures/hle-probe`. |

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
