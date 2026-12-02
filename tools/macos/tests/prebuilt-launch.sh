#!/bin/sh
# Validate the prebuilt launch route without Wine or a title.
set -eu
root=$(cd "$(dirname "$0")/../../.." && pwd)
fixture=$(mktemp -d "${TMPDIR:-/tmp}/macbox-prebuilt.XXXXXX")
fixture=$(cd "$fixture" && pwd -P)
trap 'rm -rf "$fixture"' EXIT
mkdir -p "$fixture/tools/macos" "$fixture/bin" "$fixture/prefix" \
    "$fixture/target/metal/x86_64-unix" "$fixture/target/metal/x86_64-windows"
cp "$root/tools/macos/run.sh" "$fixture/tools/macos/run.sh"
touch "$fixture/gdk run.exe" "$fixture/converter.dylib" "$fixture/compiler.dylib"
cat > "$fixture/bin/wine" <<'WINE'
#!/bin/sh
printf '%s\n' "$MACBOX_GPU" "$MACBOX_GAME_DIR" "$WINEDLLPATH" "$@"
WINE
cat > "$fixture/tools/macos/metal-bridge.sh" <<'BUILD'
#!/bin/sh
echo 'unexpected bridge build'
exit 1
BUILD
cp "$fixture/tools/macos/metal-bridge.sh" "$fixture/tools/macos/dxc-d3dmetal.sh"
chmod +x "$fixture/bin/wine"
run() {
    env -i PATH=/usr/bin:/bin WINEPREFIX="$fixture/prefix" \
        WINE="$fixture/bin/wine" MACBOX_MSC_LIB="$fixture/converter.dylib" \
        DXC_LIB="$fixture/compiler.dylib" MACBOX_RUN_EXE="$1" MACBOX_GAME_DIR='/user data' \
        MACBOX_METAL_CACHE="$fixture/cache" \
        sh "$fixture/tools/macos/run.sh" run --execute '/path with spaces/title.exe' -- /literal
}
if run 'relative.exe' > "$fixture/output" 2>&1; then
    echo 'relative executable path was accepted' >&2
    exit 1
fi
grep -q 'MACBOX_RUN_EXE must be an absolute path' "$fixture/output"
if run "$fixture/missing.exe" > "$fixture/output" 2>&1; then
    echo 'missing executable was accepted' >&2
    exit 1
fi
grep -q 'cannot read MACBOX_RUN_EXE' "$fixture/output"
if run "$fixture/gdk run.exe" > "$fixture/output" 2>&1; then
    echo 'missing bridge was accepted' >&2
    exit 1
fi
grep -q 'needs the matching prebuilt Metal bridge' "$fixture/output"
touch "$fixture/target/metal/x86_64-unix/macbox_metal.so" "$fixture/target/metal/x86_64-windows/macbox_metal.dll"
# A newer source file must not replace the pinned native bridge.
touch -t 203012120101 "$fixture/tools/macos/metal-bridge.sh"
run "$fixture/gdk run.exe" > "$fixture/output"
printf '%s\n' metal 'Z:\user data' "$fixture/target/metal" "$fixture/gdk run.exe" \
    run --execute 'Z:\path with spaces\title.exe' -- /literal > "$fixture/expected"
cmp "$fixture/expected" "$fixture/output"
