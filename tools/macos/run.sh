#!/bin/sh
# Builds MacBox for Windows + native Apple Silicon macOS tools and launches
# under CrossOver Wine + Apple Metal / D3DMetal (Game Porting Toolkit).
#
# Apple Silicon Command Center & Runtime Controls:
#   - Auto-detects host Apple Silicon hardware (CPU P/E cores, Metal GPU cores,
#     unified memory, thermal state, Low Power Mode, Retina display & Hz,
#     MetalFX, Wine signature, D3DMetal version, cache size) via arm64 macbox-launcher.
#   - Resizable AppKit Control Center UI (`--ui` or invoked with 0 arguments).
#   - Hardware diagnostics (`--doctor`, `--doctor --json`) and Apple Silicon
#     presets (`--preset smooth|balanced|quality|thermal`).
#   - Fine-grained overrides (`--backend`, `--console`, `--fg`, `--upscale`,
#     `--scale`, `--sharpness`, `--hz`, `--res`, `--retina`, `--mip-cap`,
#     `--f16`, `--vsync`, `--hud`, `--caffeinate`, `--warm-cache`, `--clean-wine`,
#     `--fast`, `--stats`).
#
# Usage:
#   tools/macos/run.sh [--ui | --doctor [--json]]
#   tools/macos/run.sh [options] run --execute /path/to/your/title.exe
set -e
cd "$(dirname "$0")/../.."
ROOT="$PWD"
TARGET=x86_64-pc-windows-gnullvm
[ -d /opt/homebrew/opt/rustup/bin ] && export PATH="/opt/homebrew/opt/rustup/bin:$PATH"

d() { eval "[ -n \"\${$1+x}\" ]" || export "$1=$2"; }
winpath() {
    case "$1" in
        /*) printf 'Z:%s' "$1" | tr '/' '\\' ;;
        *)  printf '%s' "$1" ;;
    esac
}

if [ -z "${WINE:-}" ]; then
    WINE="$ROOT/target/wine-cx/bin/wine"
    [ -x "$WINE" ] || WINE="$HOME/Library/Caches/macbox-gdk/target/wine-cx/bin/wine"
fi
[ -x "$WINE" ] || { echo "no Wine at $WINE: run ./setup.sh first" >&2; exit 1; }
WINE_BIN_DIR="$(dirname "$WINE")"
WINE_LIB="$WINE_BIN_DIR/../lib"
[ -d "$WINE_LIB/external/D3DMetal.framework" ] || [ -f "${MACBOX_MSC_LIB:-}" ] || {
    echo "D3DMetal is missing: run ./setup.sh (or set MACBOX_MSC_LIB to libmetalirconverter.dylib)" >&2
    exit 1
}

export WINEPREFIX="${WINEPREFIX:-$HOME/Library/Caches/macbox-gdk/wineprefix}"
mkdir -p "$WINEPREFIX"
export MACBOX_WINE_LIB="$WINE_LIB"

target_dir="${CARGO_TARGET_DIR:-$ROOT/target}"
GDK_BIN="$target_dir/$TARGET/release/gdk-run.exe"
export MACBOX_BRIDGE_SO="$ROOT/target/metal/x86_64-unix/macbox_metal.so"
export MACBOX_GDK_BIN_HOST="$GDK_BIN"

# Build the native Apple Silicon arm64 launcher if missing or updated.
LAUNCHER="$ROOT/target/macbox-launcher"
if [ ! -x "$LAUNCHER" ] || [ tools/macos/macbox-launcher.sh -nt "$LAUNCHER" ]; then
    sh tools/macos/macbox-launcher.sh "$LAUNCHER"
fi

# Parse launcher flags anywhere before `--`, preserving gdk-run positional args.
UI_MODE=0
DOCTOR_MODE=0
DOCTOR_JSON=0
CLEAN_WINE="${MACBOX_CLEAN_WINE:-0}"
FAST_SKIP="${MACBOX_FAST_SKIP_BUILD:-0}"
WARM_CACHE="${MACBOX_WARM_CACHE:-0}"
KEEP_AWAKE="${MACBOX_CAFFEINATE:-0}"
PRESET="${MACBOX_PRESET:-}"
CONSOLE_PROFILE="${MACBOX_CONSOLE_PROFILE:-}"
if [ "$#" -eq 0 ]; then
    UI_MODE=1
fi

set_fwd() {
    FWD_COUNT=$((FWD_COUNT + 1))
    eval "FWD_ARG_${FWD_COUNT}=\$1"
}
set_toggle_env() {
    var="$1"; val="$2"; opt="$3"
    case "$val" in
        on|1|true) export "$var=1" ;;
        off|0|false) export "$var=0" ;;
        auto) unset "$var" ;;
        *) echo "unknown $opt '$val' (expected on, off, or auto)" >&2; exit 2 ;;
    esac
}
FWD_COUNT=0
PAST_DD=0
while [ "$#" -gt 0 ]; do
    arg="$1"
    shift
    if [ "$PAST_DD" -eq 1 ]; then
        set_fwd "$arg"
        continue
    fi
    case "$arg" in
        --)
            PAST_DD=1
            set_fwd "$arg"
            ;;
        --ui)
            UI_MODE=1
            ;;
        --doctor)
            DOCTOR_MODE=1
            ;;
        --json)
            DOCTOR_JSON=1
            ;;
        --clean-wine)
            CLEAN_WINE=1
            ;;
        --fast)
            FAST_SKIP=1
            ;;
        --warm-cache)
            WARM_CACHE=1
            ;;
        --caffeinate)
            KEEP_AWAKE=1
            ;;
        --no-caffeinate)
            KEEP_AWAKE=0
            ;;
        --backend)
            [ "$#" -gt 0 ] || { echo "--backend requires metal|gptk|d3d12" >&2; exit 2; }
            case "$1" in
                gptk|d3dmetal|d3d12) export MACBOX_GPU=d3d12 ;;
                metal) export MACBOX_GPU=metal ;;
                *) echo "unknown --backend '$1' (expected metal, gptk, or d3d12)" >&2; exit 2 ;;
            esac
            shift
            ;;
        --backend=*)
            val="${arg#*=}"
            case "$val" in
                gptk|d3dmetal|d3d12) export MACBOX_GPU=d3d12 ;;
                metal) export MACBOX_GPU=metal ;;
                *) echo "unknown --backend '$val' (expected metal, gptk, or d3d12)" >&2; exit 2 ;;
            esac
            ;;
        --preset)
            [ "$#" -gt 0 ] || { echo "--preset requires smooth|balanced|quality|thermal" >&2; exit 2; }
            PRESET="$1"
            shift
            ;;
        --preset=*)
            PRESET="${arg#*=}"
            ;;
        --console-profile)
            [ "$#" -gt 0 ] || { echo "--console-profile requires series-s|series-x" >&2; exit 2; }
            CONSOLE_PROFILE="$1"
            shift
            ;;
        --console-profile=*)
            CONSOLE_PROFILE="${arg#*=}"
            ;;
        --fg)
            [ "$#" -gt 0 ] || { echo "--fg requires on|off" >&2; exit 2; }
            set_toggle_env MACBOX_METALFX_FG "$1" "--fg"
            shift
            ;;
        --fg=*)
            set_toggle_env MACBOX_METALFX_FG "${arg#*=}" "--fg"
            ;;
        --upscale)
            [ "$#" -gt 0 ] || { echo "--upscale requires spatial|temporal|bilinear" >&2; exit 2; }
            export MACBOX_FIDELITYFX_METALFX="$1"
            shift
            ;;
        --upscale=*)
            export MACBOX_FIDELITYFX_METALFX="${arg#*=}"
            ;;
        --scale)
            [ "$#" -gt 0 ] || { echo "--scale requires 1.0..3.0" >&2; exit 2; }
            export MACBOX_FIDELITYFX_SCALE="$1"
            shift
            ;;
        --scale=*)
            export MACBOX_FIDELITYFX_SCALE="${arg#*=}"
            ;;
        --sharpness)
            [ "$#" -gt 0 ] || { echo "--sharpness requires 0.0..1.0" >&2; exit 2; }
            export MACBOX_METALFX_SHARPNESS="$1"
            shift
            ;;
        --sharpness=*)
            export MACBOX_METALFX_SHARPNESS="${arg#*=}"
            ;;
        --hz)
            [ "$#" -gt 0 ] || { echo "--hz requires auto|<hz>" >&2; exit 2; }
            if [ "$1" = auto ]; then unset MACBOX_FRAME_HZ; else export MACBOX_FRAME_HZ="$1"; fi
            shift
            ;;
        --hz=*)
            val="${arg#*=}"
            if [ "$val" = auto ]; then unset MACBOX_FRAME_HZ; else export MACBOX_FRAME_HZ="$val"; fi
            ;;
        --res)
            [ "$#" -gt 0 ] || { echo "--res requires auto|<WxH>" >&2; exit 2; }
            if [ "$1" = auto ]; then unset MACBOX_WINDOW_MAX; else export MACBOX_WINDOW_MAX="$1"; fi
            shift
            ;;
        --res=*)
            val="${arg#*=}"
            if [ "$val" = auto ]; then unset MACBOX_WINDOW_MAX; else export MACBOX_WINDOW_MAX="$val"; fi
            ;;
        --retina)
            [ "$#" -gt 0 ] || { echo "--retina requires on|off" >&2; exit 2; }
            set_toggle_env MACBOX_METAL_RETINA "$1" "--retina"
            shift
            ;;
        --retina=*)
            set_toggle_env MACBOX_METAL_RETINA "${arg#*=}" "--retina"
            ;;
        --mip-cap)
            [ "$#" -gt 0 ] || { echo "--mip-cap requires auto|on|off" >&2; exit 2; }
            set_toggle_env MACBOX_METAL_MIP_CAP "$1" "--mip-cap"
            shift
            ;;
        --mip-cap=*)
            set_toggle_env MACBOX_METAL_MIP_CAP "${arg#*=}" "--mip-cap"
            ;;
        --f16)
            [ "$#" -gt 0 ] || { echo "--f16 requires on|off" >&2; exit 2; }
            set_toggle_env MACBOX_F16_HOST "$1" "--f16"
            shift
            ;;
        --f16=*)
            set_toggle_env MACBOX_F16_HOST "${arg#*=}" "--f16"
            ;;
        --vsync)
            [ "$#" -gt 0 ] || { echo "--vsync requires auto|on|off" >&2; exit 2; }
            set_toggle_env MACBOX_METAL_VSYNC "$1" "--vsync"
            shift
            ;;
        --vsync=*)
            set_toggle_env MACBOX_METAL_VSYNC "${arg#*=}" "--vsync"
            ;;
        --hud)
            [ "$#" -gt 0 ] || { echo "--hud requires on|off" >&2; exit 2; }
            case "$1" in
                on|1|true) export MACBOX_METAL_FPS_OVERLAY=1 MTL_HUD_ENABLED=1 ;;
                off|0|false) export MACBOX_METAL_FPS_OVERLAY=0 MTL_HUD_ENABLED=0 ;;
                *) echo "unknown --hud '$1' (expected on or off)" >&2; exit 2 ;;
            esac
            shift
            ;;
        --hud=*)
            val="${arg#*=}"
            case "$val" in
                on|1|true) export MACBOX_METAL_FPS_OVERLAY=1 MTL_HUD_ENABLED=1 ;;
                off|0|false) export MACBOX_METAL_FPS_OVERLAY=0 MTL_HUD_ENABLED=0 ;;
                *) echo "unknown --hud '$val' (expected on or off)" >&2; exit 2 ;;
            esac
            ;;
        --stats)
            [ "$#" -gt 0 ] || { echo "--stats requires 1|2|3" >&2; exit 2; }
            export MACBOX_METAL_STATS="$1"
            shift
            ;;
        --stats=*)
            export MACBOX_METAL_STATS="${arg#*=}"
            ;;
        *)
            set_fwd "$arg"
            ;;
    esac
done

if [ "$DOCTOR_MODE" -eq 1 ]; then
    if [ "$DOCTOR_JSON" -eq 1 ]; then
        exec "$LAUNCHER" --doctor --json
    fi
    exec "$LAUNCHER" --doctor
fi

if [ "$UI_MODE" -eq 1 ]; then
    ui_out="$("$LAUNCHER" --ui)" || exit 0
    ui_exe=""
    while IFS= read -r line; do
        case "$line" in
            exe=*) ui_exe="${line#exe=}" ;;
            backend=*) export MACBOX_GPU="${line#backend=}" ;;
            console=*) CONSOLE_PROFILE="${line#console=}" ;;
            upscale=*) export MACBOX_FIDELITYFX_METALFX="${line#upscale=}" ;;
            scale=*) export MACBOX_FIDELITYFX_SCALE="${line#scale=}" ;;
            hz=auto) unset MACBOX_FRAME_HZ ;;
            hz=*) export MACBOX_FRAME_HZ="${line#hz=}" ;;
            res=auto) unset MACBOX_WINDOW_MAX ;;
            res=*) export MACBOX_WINDOW_MAX="${line#res=}" ;;
            sharpness=*) export MACBOX_METALFX_SHARPNESS="${line#sharpness=}" ;;
            fg=*) export MACBOX_METALFX_FG="${line#fg=}" ;;
            mip_cap=*) export MACBOX_METAL_MIP_CAP="${line#mip_cap=}" ;;
            retina=*) export MACBOX_METAL_RETINA="${line#retina=}" ;;
            f16=*) export MACBOX_F16_HOST="${line#f16=}" ;;
            awake=*) KEEP_AWAKE="${line#awake=}" ;;
            hud=1) export MACBOX_METAL_FPS_OVERLAY=1 MTL_HUD_ENABLED=1 ;;
            hud=0) export MACBOX_METAL_FPS_OVERLAY=0 MTL_HUD_ENABLED=0 ;;
            warm=*) WARM_CACHE="${line#warm=}" ;;
            clean=*) CLEAN_WINE="${line#clean=}" ;;
        esac
    done <<EOF
$ui_out
EOF
    [ -n "$ui_exe" ] || exit 0
    PRESET=""
    FWD_COUNT=0
    set_fwd "run"
    set_fwd "--execute"
    set_fwd "$ui_exe"
fi

if [ -n "$PRESET" ]; then
    preset_env="$("$LAUNCHER" --preset-env "$PRESET")" || exit $?
    while IFS= read -r kv; do
        [ -n "$kv" ] || continue
        key="${kv%%=*}"
        val="${kv#*=}"
        if [ "$key" = "MACBOX_CONSOLE_PROFILE" ]; then
            [ -n "$CONSOLE_PROFILE" ] || CONSOLE_PROFILE="$val"
        else
            d "$key" "$val"
        fi
    done <<EOF
$preset_env
EOF
fi

if [ "$CLEAN_WINE" -eq 1 ] && [ -x "$WINE_BIN_DIR/wineserver" ]; then
    "$WINE_BIN_DIR/wineserver" -k 2>/dev/null || true
    sleep 0.3
fi

# Build the D3DMetal DXC helper if available so build-time shader probes work.
DXC_LIB="${DXC_LIB:-$WINE_LIB/external/D3DMetal.framework/Versions/A/Resources/libdxcompiler.dylib}"
if [ -z "${MACBOX_HELPER_DXC:-}" ] && [ -f "$DXC_LIB" ]; then
    helper="$ROOT/target/dxc-d3dmetal"
    mkdir -p "$ROOT/target"
    if [ ! -x "$helper" ] || [ tools/macos/dxc-d3dmetal.sh -nt "$helper" ]; then
        sh tools/macos/dxc-d3dmetal.sh "$helper" || helper=
    fi
    if [ -n "$helper" ]; then
        export DXC_LIB MACBOX_HELPER_DXC="$helper"
    fi
fi

# On unified-memory Macs under 20 GiB, choose memory-conscious defaults
# (native Metal with spatial MetalFX; D3DMetal tuning if MACBOX_GPU=d3d12 is
# explicitly selected). MACBOX_GPU remains an override.
. "$ROOT/tools/macos/backend-policy.sh"
host_memory_bytes="$(sysctl -n hw.memsize 2>/dev/null || printf '0')"
macbox_configure_memory_defaults "$host_memory_bytes"

# Default to the native Metal backend and auto-wire its Unix/PE bridge + MSC.
d MACBOX_GPU metal
if [ "$MACBOX_GPU" = metal ]; then
    BRIDGE="$ROOT/target/metal"
    STUB="$BRIDGE/x86_64-windows/macbox_metal.dll"
    UNIX_SO="$BRIDGE/x86_64-unix/macbox_metal.so"
    if [ ! -f "$STUB" ] || [ ! -f "$UNIX_SO" ] || [ tools/macos/metal-bridge.sh -nt "$UNIX_SO" ]; then
        CC_WIN="${CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER:-$ROOT/tools/macos/gnullvm-cc.sh}"
        sh tools/macos/metal-bridge.sh "$BRIDGE" "$CC_WIN"
    fi
    d MACBOX_METAL_DLL "$(winpath "$STUB")"
    d MACBOX_MSC_LIB "$WINE_LIB/external/D3DMetal.framework/Versions/A/Resources/libmetalirconverter.dylib"
    d MACBOX_METAL_CACHE "$HOME/Library/Caches/macbox-gdk/metal-cache"
    export WINEDLLPATH="$BRIDGE${WINEDLLPATH:+:$WINEDLLPATH}"
else
    # Apple Game Porting Toolkit (D3DMetal) defaults when selected explicitly.
    d D3DM_ENABLE_METALFX 1
fi

# Generic Apple Silicon / RDNA2 wave64-to-SIMD32 / DirectStorage compatibility
# defaults (override any switch in your environment).
MACOS_MAJOR="$(sw_vers -productVersion 2>/dev/null | cut -d. -f1)"
if [ "${MACOS_MAJOR:-0}" -ge 27 ] 2>/dev/null; then
    d MACBOX_FAULT_TRACKING 1
else
    d MACBOX_FAULT_TRACKING 0
fi
# With fault tracking on (macOS 27+) and the Metal backend, default to the
# picture-safe staged-copy rules (`MACBOX_NMT_PAGES=1`: count, copies and
# views): full write-fault guarding of streaming memory stutters. Set
# MACBOX_NMT_PAGES=0 to guard everything as before.
if [ "$MACBOX_GPU" = metal ] && [ "$MACBOX_FAULT_TRACKING" = 1 ]; then
    d MACBOX_NMT_PAGES 1
fi
d MACBOX_VETTED_PAGES 1
d MACBOX_OPENED_FAULTS 1
d MACBOX_WATCH_RUNS 1
d MACBOX_NMT_COPIES locks
d MACBOX_ALIAS_BUFFERS 1
d MACBOX_COPY_ORDER split
d MACBOX_DSTORAGE_ORDER 1
d MACBOX_DSTORAGE_WORKERS 6
d MACBOX_DSTORAGE_OPTIONS 1
d MACBOX_SCREEN_PASS_WAIT 15
d MACBOX_PRESENT_COMPOSITE 1
d MACBOX_HALVES_LOCAL 1
d MACBOX_HALVES_SHARED_LDS 1
d MACBOX_HALVES_EXCHANGE 1
d MACBOX_HALVES_WALK 1
d MACBOX_HALVES_LDS_ROUNDS 1
d MACBOX_HALVES_WHOLE_WAVE 1
d MACBOX_HALVES_FAST_FIRST 1
d MACBOX_UAV_SIZE_LEVEL0 1
d MACBOX_CODE_TABLE_LOADS 1
d MACBOX_SHADER_CLEAN 1
d MACBOX_FAST_MATH 1
d MACBOX_FAST_FLUSH 1
d MACBOX_DESCRIPTOR_AS_DATA 1
d MACBOX_SHADER_OPT 64
d MACBOX_QUAD_SWAP 1
d MACBOX_BVH_BUILDER 1
d MACBOX_DISPATCH_CLAMPS 1
d MACBOX_BATCH_CLAMPS 1
d MACBOX_METAL_BC_CASTS 1
d MACBOX_METAL_FAST_IR 1
d MACBOX_NULL_PAGE 1
d MACBOX_PLACED_TWIN 1
d MACBOX_VIEW_INLINE all
d MACBOX_INPUT_LATCH 1

# Convert POSIX /... path env vars to Wine Z:\... paths for gdk-run.exe.
for var in MACBOX_GAME_DIR MACBOX_CACHE_DIR MACBOX_DATA_DIR MACBOX_FIDELITYFX_DIR MACBOX_BCPACK_TABLES MACBOX_CONFIG; do
    eval "val=\${$var:-}"
    if [ -n "$val" ]; then
        export "$var=$(winpath "$val")"
    fi
done

NEED_BUILD=1
if [ "${MACBOX_DIAGNOSTICS:-0}" != 1 ] && [ "${MACBOX_FORCE_BUILD:-0}" != 1 ] && [ -x "$GDK_BIN" ]; then
    if [ "$FAST_SKIP" -eq 1 ]; then
        NEED_BUILD=0
    elif [ -z "$(find apps crates Cargo.toml Cargo.lock -type f \( -name '*.rs' -o -name '*.toml' -o -name '*.lock' -o -name '*.hlsl' \) -newer "$GDK_BIN" 2>/dev/null | head -n 1)" ]; then
        NEED_BUILD=0
    fi
fi

if [ "$NEED_BUILD" -eq 1 ]; then
    if [ "${MACBOX_DIAGNOSTICS:-0}" = 1 ]; then
        cargo build --quiet --release -p gdk-run --features diagnostics --target "$TARGET"
    else
        cargo build --quiet --release -p gdk-run --target "$TARGET"
    fi
    metadata=$(cargo metadata --format-version 1 --no-deps)
    target_dir=$(printf '%s\n' "$metadata" | /usr/bin/plutil -extract target_directory raw -o - -)
    GDK_BIN="$target_dir/$TARGET/release/gdk-run.exe"
fi

export WINEDEBUG="${WINEDEBUG:--all}"
d WINEMSYNC 1
d STAGING_SHARED_MEMORY 1
d WINE_LARGE_ADDRESS_AWARE 1
d MVK_ALLOW_METAL_FENCES 1
export WINEDLLOVERRIDES="mscoree,mshtml=;winedbg.exe=d;d3d12,d3d12core,dxgi=b${WINEDLLOVERRIDES:+;$WINEDLLOVERRIDES}"
export ROSETTA_ADVERTISE_AVX=1

# Inspect forwarded `run` args for executable path and existing `--console` flag.
EXE_POSIX=""
HAS_CONSOLE_ARG=0
IS_RUN_SUBCMD=0
expect_exe=0
i=1
while [ "$i" -le "$FWD_COUNT" ]; do
    eval "arg=\$FWD_ARG_${i}"
    i=$((i + 1))
    [ "$arg" != "--" ] || break
    if [ "$i" -eq 2 ] && [ "$arg" = "run" ]; then
        IS_RUN_SUBCMD=1
    elif [ "$expect_exe" -eq 1 ]; then
        EXE_POSIX="$arg"
        expect_exe=0
    elif [ "$arg" = "--execute" ]; then
        expect_exe=1
    elif [ "${arg#--execute=}" != "$arg" ]; then
        EXE_POSIX="${arg#*=}"
    elif [ "$arg" = "--console" ] || [ "${arg#--console=}" != "$arg" ]; then
        HAS_CONSOLE_ARG=1
    elif [ "$IS_RUN_SUBCMD" -eq 1 ] && [ -z "$EXE_POSIX" ]; then
        case "$arg" in
            -*) ;;
            *) EXE_POSIX="$arg" ;;
        esac
    fi
done

if [ "$WARM_CACHE" -eq 1 ] && [ "$IS_RUN_SUBCMD" -eq 1 ] && [ -n "$EXE_POSIX" ]; then
    EXE_DIR="$(dirname "$EXE_POSIX")"
    if [ -d "$EXE_DIR" ]; then
        echo "macbox-launcher: pre-warming shader cache for $EXE_DIR..." >&2
        "$LAUNCHER" --exec "$WINE" "$GDK_BIN" translate --cache "$(winpath "$EXE_DIR")" || true
    fi
fi

# Reconstruct forwarded arguments, converting POSIX paths before `--` to Wine Z:\... paths.
set --
pass_raw=0
injected_console=0
i=1
while [ "$i" -le "$FWD_COUNT" ]; do
    eval "arg=\$FWD_ARG_${i}"
    i=$((i + 1))
    if [ "$pass_raw" -eq 0 ] && [ "$arg" = "--" ]; then
        if [ "$IS_RUN_SUBCMD" -eq 1 ] && [ -n "$CONSOLE_PROFILE" ] && [ "$HAS_CONSOLE_ARG" -eq 0 ] && [ "$injected_console" -eq 0 ]; then
            set -- "$@" "--console" "$CONSOLE_PROFILE"
            injected_console=1
        fi
        pass_raw=1
        set -- "$@" "$arg"
    elif [ "$pass_raw" -eq 0 ]; then
        set -- "$@" "$(winpath "$arg")"
    else
        set -- "$@" "$arg"
    fi
done
if [ "$IS_RUN_SUBCMD" -eq 1 ] && [ -n "$CONSOLE_PROFILE" ] && [ "$HAS_CONSOLE_ARG" -eq 0 ] && [ "$injected_console" -eq 0 ]; then
    set -- "$@" "--console" "$CONSOLE_PROFILE"
fi

if [ "$KEEP_AWAKE" -eq 1 ] && [ -x /usr/bin/caffeinate ]; then
    exec /usr/bin/caffeinate -di "$LAUNCHER" --exec "$WINE" "$GDK_BIN" "$@"
fi
exec "$LAUNCHER" --exec "$WINE" "$GDK_BIN" "$@"
