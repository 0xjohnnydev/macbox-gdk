#!/bin/sh
# Emits the private Objective-C implementation included by metal-bridge.sh.
cat <<'OBJC'
#import <ImageIO/ImageIO.h>
#import <CoreGraphics/CoreGraphics.h>

// A single decoded frame is retained. The source and texture are discarded
// after the initial window, including when input validation fails.
static CGImageSourceRef loading_source;
static id<MTLTexture> loading_texture;
static u64 loading_started, loading_next;
static size_t loading_index, loading_count;
static int loading_state; // 0 unexamined, 1 active, 2 finished

static void loading_finish(void) {
    if (loading_source) CFRelease(loading_source);
    loading_source = NULL;
    loading_texture = nil;
    loading_state = 2;
}

static id<MTLTexture> loading_frame(u64 now) {
    if (loading_state == 2) return nil;
    if (!loading_state) {
        loading_state = 2;
        const char *path = getenv("MACBOX_METAL_LOADING_GIF");
        if (!path || path[0] != '/') return nil;
        struct stat st;
        if (stat(path, &st) || !S_ISREG(st.st_mode) || st.st_size <= 0 || st.st_size > 16 * 1024 * 1024) return nil;
        NSString *name = [[NSString alloc] initWithUTF8String:path];
        if (!name) return nil;
        NSURL *url = [NSURL fileURLWithPath:name];
        NSDictionary *options = @{(__bridge NSString *)kCGImageSourceShouldCache: @NO};
        loading_source = CGImageSourceCreateWithURL((__bridge CFURLRef)url, (__bridge CFDictionaryRef)options);
        if (!loading_source || !CGImageSourceGetType(loading_source) || !CFEqual(CGImageSourceGetType(loading_source), CFSTR("com.compuserve.gif"))) {
            loading_finish(); return nil;
        }
        loading_count = CGImageSourceGetCount(loading_source);
        if (!loading_count || loading_count > 120) { loading_finish(); return nil; }
        loading_started = now;
        loading_state = 1;
    }
    if (now - loading_started >= 15ull * 1000000000ull) { loading_finish(); return nil; }
    if (loading_texture && now < loading_next) return loading_texture;
    NSDictionary *properties = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(loading_source, loading_index, NULL));
    size_t w = [properties[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedIntegerValue];
    size_t h = [properties[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedIntegerValue];
    if (!w || !h || w > 512 || h > 512) { loading_finish(); return nil; }
    NSDictionary *options = @{(__bridge NSString *)kCGImageSourceShouldCache: @NO};
    CGImageRef image = CGImageSourceCreateImageAtIndex(loading_source, loading_index, (__bridge CFDictionaryRef)options);
    if (!image) { loading_finish(); return nil; }
    void *pixels = calloc(w * h, 4);
    CGColorSpaceRef color = CGColorSpaceCreateDeviceRGB();
    CGContextRef ctx = pixels && color ? CGBitmapContextCreate(pixels, w, h, 8, w * 4, color, kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big) : NULL;
    if (ctx) CGContextDrawImage(ctx, CGRectMake(0, 0, w, h), image);
    CGImageRelease(image);
    if (color) CGColorSpaceRelease(color);
    if (!ctx) { free(pixels); loading_finish(); return nil; }
    CGContextRelease(ctx);
    MTLTextureDescriptor *desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm width:w height:h mipmapped:NO];
    desc.usage = MTLTextureUsageShaderRead;
    id<MTLTexture> frame = [device newTextureWithDescriptor:desc];
    if (frame) [frame replaceRegion:MTLRegionMake2D(0, 0, w, h) mipmapLevel:0 withBytes:pixels bytesPerRow:w * 4];
    free(pixels);
    if (!frame) { loading_finish(); return nil; }
    loading_texture = frame;
    NSDictionary *gif = properties[(__bridge NSString *)kCGImagePropertyGIFDictionary];
    double delay = [gif[(__bridge NSString *)kCGImagePropertyGIFUnclampedDelayTime] doubleValue];
    if (!(delay >= 0.02 && delay <= 10.0)) delay = [gif[(__bridge NSString *)kCGImagePropertyGIFDelayTime] doubleValue];
    if (!(delay >= 0.02 && delay <= 10.0)) delay = 0.1;
    loading_next = now + (u64)(delay * 1000000000.0);
    loading_index = (loading_index + 1) % loading_count;
    return loading_texture;
}

static MTLViewport loading_panel(MTLViewport viewport, int i) {
    static const double rects[4][4] = {
        { 0.355, 0.0, 0.29, 1.0 / 3.0 }, // top
        { 0.065, 1.0 / 3.0, 0.29, 1.0 / 3.0 }, // left
        { 0.645, 1.0 / 3.0, 0.29, 1.0 / 3.0 }, // right
        { 0.355, 2.0 / 3.0, 0.29, 1.0 / 3.0 }, // bottom
    };
    const double *r = rects[i];
    return (MTLViewport){viewport.originX + viewport.width * r[0],
                         viewport.originY + viewport.height * r[1],
                         viewport.width * r[2], viewport.height * r[3], 0, 1};
}

static void draw_loading(id<MTLRenderCommandEncoder> encoder, id<MTLRenderPipelineState> pipeline,
                         id<MTLTexture> frame, MTLViewport viewport) {
    if (!frame || !pipeline) return;
    [encoder setRenderPipelineState:pipeline];
    [encoder setFragmentTexture:frame atIndex:0];
    // Centered panels on each side leave the middle unobscured.
    for (int i = 0; i < 4; i++) {
        MTLViewport panel = loading_panel(viewport, i);
        double scale = fmin(panel.width / frame.width, panel.height / frame.height);
        double w = frame.width * scale, h = frame.height * scale;
        panel.originX += (panel.width - w) * 0.5;
        panel.originY += (panel.height - h) * 0.5;
        panel.width = w; panel.height = h;
        [encoder setViewport:panel];
        [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    }
    [encoder setViewport:viewport];
}
OBJC
