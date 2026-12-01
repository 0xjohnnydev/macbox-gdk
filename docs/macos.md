# MacBox GDK on Apple Silicon macOS

MacBox GDK runs Xbox Series X|S (GDK) executables on Apple Silicon Macs under Rosetta 2 + patched x86_64 CrossOver Wine, translating D3D12.X directly to **Apple Metal** (`MACBOX_GPU=metal`) or via Apple's D3DMetal (`MACBOX_GPU=d3d12`).

## Setup

Run `./setup.sh` from the repository root on macOS 15+ (Apple Silicon):
1. Installs required build tools via Homebrew (`rustup`, `llvm`, `lld`, `mingw-w64`, `bison`, `flex`, `pkgconf`).
2. Installs the pinned Rust toolchain and `x86_64-pc-windows-gnullvm` target.
3. Builds x86_64 dependencies (`tools/macos/build-deps.sh`) and patched CrossOver Wine (`tools/macos/build-crossover-wine.sh`) with SDL2 controller support and the virtual-memory patches in `tools/macos/patches/`.
4. Extracts `D3DMetal.framework` (and `libmetalirconverter.dylib`) from Apple's Game Porting Toolkit `.dmg`.
5. Builds `gdk-run.exe`.

## Building the Native Metal Bridge

```bash
sh tools/macos/metal-bridge.sh target/metal tools/macos/gnullvm-cc.sh
```

This builds:
- `target/metal/x86_64-unix/macbox_metal.so` — x86_64 macOS dynamic library calling Metal and `libmetalirconverter.dylib`.
- `target/metal/x86_64-windows/macbox_metal.dll` — Windows PE thunk DLL loaded by `gdk-run.exe` under Wine.

When running with `MACBOX_GPU=metal`, set:
- `MACBOX_METAL_DLL=Z:\path\to\target\metal\x86_64-windows\macbox_metal.dll`
- `MACBOX_MSC_LIB=/path/to/libmetalirconverter.dylib`

## Key Environment Variables

| Variable | Effect |
|---|---|
| `MACBOX_GPU=metal` | Use the native Metal backend (default: `d3d12`) |
| `MACBOX_METAL_STATS=1` | Print per-frame command-buffer, encoder, draw/dispatch, residency, and archive counters |
| `MACBOX_METAL_STATS=2` | Add Apple Silicon stage-boundary hardware GPU pass timings (`gpu_ms/frame`) |
| `MACBOX_METAL_STATS=3` | Isolate compute encoders for per-pipeline hot-shader GPU timing (`gpu_hot/frame`) |
| `MACBOX_METAL_FPS_OVERLAY=0` | Disable the Metal present FPS HUD overlay |
| `MACBOX_METAL_CACHE=<dir>` | Override sharded `MTLBinaryArchive` cache directory |
| `MACBOX_METAL_NO_CACHE=1` | Disable `MTLBinaryArchive` persistence |
| `MACBOX_BCPACK_TABLES=<file>` | Path to external user-supplied BCPack constant tables |
| `MACBOX_FAST_MATH=1` | Enable fast-math lowering in `gdk-shader` |
| `MACBOX_SHADER_CLEAN=1` | Enable IR cleanup passes in `gdk-shader` |
| `MACBOX_DIAGNOSTICS=1` | Build `tools/macos/run.sh` with the `diagnostics` Cargo feature |

## Controllers

Wine is built with SDL2 (`tools/macos/build-deps.sh`). Wireless Xbox controllers work out of the box. For DualShock 4 / DualSense controllers, if HID input conflicts with SDL2, disable hidraw in the Wine prefix registry (`HKLM\System\CurrentControlSet\Services\WineBus` → `DisableHidraw = 1`).

## Running Tests Under Wine

```bash
# Host-native unit tests and static asset/compliance policy
cargo test --workspace
cargo xtask policy

# Synthetic Metal GPU backend tests under Wine
tools/macos/test-metal.sh
```

The Metal test runner requires the local bridge, Wine, a shader compiler and Apple's Metal Shader Converter. It checks the full test count and reports missing hardware cases as failures. Set `WINE` for a custom Wine build. For a separately installed toolkit, set `DXC_LIB` and `MACBOX_MSC_LIB` to its compiler and converter libraries.
