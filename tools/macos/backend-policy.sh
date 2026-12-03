#!/bin/sh
# Choose a memory-safe default backend for shared-memory Apple Silicon Macs.
# An explicitly selected backend always wins.

MACBOX_LOW_MEMORY_BYTES=21474836480

macbox_configure_memory_defaults() {
    host_memory_bytes="$1"
    case "$host_memory_bytes" in
        ''|*[!0-9]*) return 0 ;;
    esac
    [ "$host_memory_bytes" -lt "$MACBOX_LOW_MEMORY_BYTES" ] || return 0

    if [ -z "${MACBOX_GPU+x}" ]; then
        MACBOX_GPU=metal
        export MACBOX_GPU
    fi

    # Spatial MetalFX avoids allocating temporal history buffers on machines
    # with less than 20 GiB of unified memory.
    [ -n "${MACBOX_FIDELITYFX_METALFX+x}" ] || export MACBOX_FIDELITYFX_METALFX=spatial

    [ "$MACBOX_GPU" = d3d12 ] || return 0

    # D3DMetal-specific working-set bounds when MACBOX_GPU=d3d12 is requested
    # explicitly on machines with less than 20 GiB of unified memory.
    [ -n "${MACBOX_ALIAS_BUFFERS+x}" ] || export MACBOX_ALIAS_BUFFERS=0
    [ -n "${MACBOX_TEXTURE_TRIM+x}" ] || export MACBOX_TEXTURE_TRIM=1
    [ -n "${MACBOX_RAM_LOW+x}" ] || export MACBOX_RAM_LOW=0.15
    [ -n "${MACBOX_RAM_FREE+x}" ] || export MACBOX_RAM_FREE=0.20
    [ -n "${MACBOX_GPU_BUDGET_MB+x}" ] || export MACBOX_GPU_BUDGET_MB=4096
}
