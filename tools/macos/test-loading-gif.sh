#!/bin/sh
# Synthetic ImageIO and Metal lifecycle test; writes all generated data to TMPDIR.
set -eu
work=$(mktemp -d "${TMPDIR:-/tmp}/macbox-gif-test.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
sh "$(dirname "$0")/loading-gif.sh" > "$work/loading-gif.h"
cat > "$work/test.m" <<'OBJC'
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <ImageIO/ImageIO.h>
#import <CoreGraphics/CoreGraphics.h>
#include <assert.h>
#include <stdint.h>
#include <stdlib.h>
#include <sys/stat.h>
typedef uint64_t u64;
static id<MTLDevice> device;
#include "loading-gif.h"
int main(int argc, char **argv) {
    @autoreleasepool {
        MTLViewport bounds = {0, 0, 1000, 900, 0, 1};
        MTLViewport top = loading_panel(bounds, 0), left = loading_panel(bounds, 1);
        MTLViewport right = loading_panel(bounds, 2), bottom = loading_panel(bounds, 3);
        assert(top.originX == 355 && top.originY == 0 && top.width == 290 && top.height == 300);
        assert(left.originX == 65 && left.originY == 300);
        assert(right.originX == 645 && right.originY == 300);
        assert(bottom.originX == 355 && bottom.originY == 600);
        device = MTLCreateSystemDefaultDevice(); assert(device);
        NSString *path = [NSString stringWithUTF8String:argv[1]];
        NSURL *url = [NSURL fileURLWithPath:path];
        CGImageDestinationRef out = CGImageDestinationCreateWithURL((__bridge CFURLRef)url, CFSTR("com.compuserve.gif"), 2, NULL); assert(out);
        unsigned char pixels[4 * 4 * 4];
        CGColorSpaceRef color = CGColorSpaceCreateDeviceRGB();
        for (int i = 0; i < 2; i++) {
            memset(pixels, i ? 220 : 40, sizeof(pixels));
            CGContextRef ctx = CGBitmapContextCreate(pixels, 4, 4, 8, 16, color, kCGImageAlphaNoneSkipLast | kCGBitmapByteOrder32Big); assert(ctx);
            CGImageRef image = CGBitmapContextCreateImage(ctx); assert(image);
            NSDictionary *props = @{(__bridge NSString *)kCGImagePropertyGIFDictionary: @{(__bridge NSString *)kCGImagePropertyGIFDelayTime: @0.1}};
            CGImageDestinationAddImage(out, image, (__bridge CFDictionaryRef)props);
            CGImageRelease(image); CGContextRelease(ctx);
        }
        assert(CGImageDestinationFinalize(out)); CFRelease(out); CGColorSpaceRelease(color);
        setenv("MACBOX_METAL_LOADING_GIF", "relative.gif", 1);
        assert(!loading_frame(100)); assert(loading_state == 2);
        loading_state = 0;
        setenv("MACBOX_METAL_LOADING_GIF", argv[1], 1);
        id<MTLTexture> first = loading_frame(100); assert(first && loading_index == 1);
        assert(loading_frame(10000000) == first && loading_index == 1);
        assert(loading_frame(200000000) && loading_index == 0);
        assert(!loading_frame(15000000100ull)); assert(loading_state == 2 && !loading_source && !loading_texture);
        assert(!loading_frame(16000000100ull));
    }
    return 0;
}
OBJC
/usr/bin/clang -fobjc-arc -Wall -Wno-unused-function -I "$work" "$work/test.m" -framework Foundation -framework Metal -framework ImageIO -framework CoreGraphics -o "$work/test"
"$work/test" "$work/fixture.gif"
