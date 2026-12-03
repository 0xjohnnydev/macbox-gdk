#!/bin/zsh
# Verify the native Apple Silicon launcher compiles cleanly and emits valid
# hardware diagnostics and preset environments without launching Wine.
set -eu
ROOT="${0:A:h:h:h:h}"

tmp_bin="$(mktemp "$TMPDIR/macbox-launcher-test.XXXXXX")"
trap 'rm -f "$tmp_bin"' EXIT

sh "$ROOT/tools/macos/macbox-launcher.sh" "$tmp_bin"

doc_out="$("$tmp_bin" --doctor)"
print -r -- "$doc_out" | grep -q "MacBox Native Apple Silicon Diagnostics"
print -r -- "$doc_out" | grep -q "Power/Thermal :"

json_out="$("$tmp_bin" --doctor --json)"
printf '%s\n' "$json_out" | python3 -m json.tool >/dev/null

for preset in smooth balanced quality thermal; do
    p_out="$("$tmp_bin" --preset-env "$preset")"
    print -r -- "$p_out" | grep -q '^MACBOX_FIDELITYFX_METALFX='
    print -r -- "$p_out" | grep -q '^MACBOX_METAL_MIP_CAP='
done

if "$tmp_bin" --preset-env invalid 2>/dev/null; then
    exit 1
fi

"$ROOT/tools/macos/run.sh" --doctor --json | python3 -m json.tool >/dev/null

print 'launcher: 5 checks passed'
