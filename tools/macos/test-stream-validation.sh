#!/bin/sh
# Exercise the Rust writer and the bridge's real record validator on the CPU.
# The fixture contains no live resources. No Metal device is created.
set -eu
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/macbox-validation.XXXXXX")
trap 'rm -rf "$work"' EXIT
cp tools/macos/test-stream-records.rs "$work/main.rs"
cp crates/gdk-gpu/src/metal/stream.rs "$work/"
rustc --edition 2024 --cfg test "$work/main.rs" -o "$work/emit"
"$work/emit" > "$work/headers"
{
    cat <<'C'
#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef uint64_t u64;
C
    awk '/^\/\/ The command stream: 64-bit words/{p=1} p{print} p && /^};/{exit}' tools/macos/metal-bridge.sh
    awk '/^struct submit_args /{p=1} /^static NTSTATUS submit\(/{p=0} p{print}' tools/macos/metal-bridge.sh
    cat <<'C'
static void check(const u64 *w, size_t count, size_t valid) {
    struct submit_args a = {.stream=(uintptr_t)w, .words=count, .ok=1, .serial=12};
    int ok = validate_submit_stream(&a);
    assert(ok == (valid == count));
    if (!ok) assert(!a.ok && a.bad == valid && !a.serial);
}

int main(void) {
    u64 data[4096];
    size_t count = fread(data, sizeof(u64), 4096, stdin);
    assert(count > 0 && count < 4096 && feof(stdin) && !ferror(stdin));
    check(NULL, 0, 0);
    check(NULL, 1, 0);
    check(data, count, count);

    // Every truncated prefix fails at the first incomplete record.
    // Use exact allocations so a sanitizer build also checks short tails.
    size_t last = 0;
    for (size_t i = 1; i <= count; i++) {
        if (i - last == ((data[last] >> 16) & 0xffff)) last = i;
        u64 *shorter = malloc(i * sizeof(u64));
        assert(shorter);
        memcpy(shorter, data, i * sizeof(u64));
        check(shorter, i, last);
        free(shorter);
    }
    assert(last == count);

    // A temporal pass earlier in the stream must not hide a bad tail.
    for (unsigned kind = 0; kind <= 0xffff; kind++) {
        if ((kind >= 1 && kind <= 23) || (kind >= 25 && kind <= 29) || kind == 31) continue;
        data[count] = kind | (1ull << 16);
        check(data, count + 1, count);
    }
    for (size_t at = 0; at < count;) {
        const u64 h = data[at], n = (h >> 16) & 0xffff, k = h & 0xffff;
        data[at] = h & ~(0xffffull << 16);
        check(data, count, at);
        data[at] = h + (1ull << 16);
        check(data, count, at);
        data[at] = h;
        if (k == K_VIEWPORTS || k == K_SCISSORS || k == K_VERTEX_BUFFERS || k == K_EXPAND_RECTS_INDIRECT) {
            const size_t field = at + (k == K_EXPAND_RECTS_INDIRECT ? 6 : 1);
            const u64 saved = data[field];
            data[field] = UINT64_MAX;
            check(data, count, at);
            data[field] = saved;
        }
        at += n;
    }
    check(data, count, count);
    puts("submit stream validation passed");
}
C
} > "$work/check.c"
cc -std=c11 -O2 -Wall -Wextra -Werror "$work/check.c" -o "$work/check"
"$work/check" < "$work/headers"
