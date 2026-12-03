#!/bin/zsh
# Verify the memory-aware backend defaults without starting Wine or a title.
set -eu
ROOT="${0:A:h:h:h:h}"

source "$ROOT/tools/macos/backend-policy.sh"

unset MACBOX_GPU MACBOX_ALIAS_BUFFERS MACBOX_TEXTURE_TRIM MACBOX_RAM_LOW \
  MACBOX_RAM_FREE MACBOX_GPU_BUDGET_MB MACBOX_FIDELITYFX_METALFX
macbox_configure_memory_defaults $((16 * 1024 * 1024 * 1024))
[[ "$MACBOX_GPU" == metal ]] || exit 1
[[ "$MACBOX_FIDELITYFX_METALFX" == spatial ]] || exit 1
[[ -z "${MACBOX_ALIAS_BUFFERS+x}" ]] || exit 1
[[ -z "${MACBOX_GPU_BUDGET_MB+x}" ]] || exit 1

unset MACBOX_GPU MACBOX_ALIAS_BUFFERS MACBOX_TEXTURE_TRIM MACBOX_RAM_LOW \
  MACBOX_RAM_FREE MACBOX_GPU_BUDGET_MB MACBOX_FIDELITYFX_METALFX
macbox_configure_memory_defaults $((24 * 1024 * 1024 * 1024))
[[ -z "${MACBOX_GPU+x}" ]] || exit 1

MACBOX_GPU=d3d12
export MACBOX_GPU
unset MACBOX_ALIAS_BUFFERS MACBOX_TEXTURE_TRIM MACBOX_RAM_LOW MACBOX_RAM_FREE \
  MACBOX_GPU_BUDGET_MB MACBOX_FIDELITYFX_METALFX
macbox_configure_memory_defaults $((16 * 1024 * 1024 * 1024))
[[ "$MACBOX_GPU" == d3d12 ]] || exit 1
[[ "$MACBOX_ALIAS_BUFFERS" == 0 ]] || exit 1
[[ "$MACBOX_TEXTURE_TRIM" == 1 ]] || exit 1
[[ "$MACBOX_RAM_LOW" == 0.15 ]] || exit 1
[[ "$MACBOX_RAM_FREE" == 0.20 ]] || exit 1
[[ "$MACBOX_GPU_BUDGET_MB" == 4096 ]] || exit 1
[[ "$MACBOX_FIDELITYFX_METALFX" == spatial ]] || exit 1

print 'backend policy: 3 checks passed'
