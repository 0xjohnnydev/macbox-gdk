#!/bin/sh
# Builds macbox-launcher, a native Apple Silicon Mach-O (arm64) hardware
# profiler, preset selector, and AppKit Command Center for MacBox on macOS:
#   tools/macos/macbox-launcher.sh OUTPUT
# Uses Cocoa, Metal, MetalFX, IOKit, and Security directly (zero proprietary data).
set -e
out="$1"
[ -n "$out" ] || { echo "usage: $0 OUTPUT" >&2; exit 2; }
mkdir -p "$(dirname "$out")"

/usr/bin/clang -arch arm64 -fobjc-arc -O2 -Wall -Wextra -Werror=implicit-function-declaration -Wno-deprecated-declarations -x objective-c \
    -framework Cocoa -framework Metal -framework MetalFX -framework Foundation -framework IOKit -framework Security \
    -o "$out" - <<'OBJC'
#import <Cocoa/Cocoa.h>
#import <IOKit/IOKitLib.h>
#import <Metal/Metal.h>
#import <MetalFX/MetalFX.h>
#import <Security/Security.h>
#if __has_include(<MetalFX/MTLFXFrameInterpolator.h>)
#import <MetalFX/MTLFXFrameInterpolator.h>
#define MACBOX_LAUNCHER_HAS_FI 1
#else
#define MACBOX_LAUNCHER_HAS_FI 0
#endif
#import <mach/mach.h>
#import <mach/mach_host.h>
#import <pthread/qos.h>
#import <sys/stat.h>
#import <sys/sysctl.h>
#import <dirent.h>
#import <stdio.h>
#import <stdlib.h>
#import <string.h>
#import <unistd.h>

struct hw_info {
    uint64_t mem_bytes;
    uint64_t working_set_bytes;
    uint64_t max_buf_bytes;
    uint64_t free_ram_bytes;
    uint64_t swap_used_bytes;
    uint64_t swap_total_bytes;
    uint64_t metal_cache_bytes;
    uint64_t wineprefix_bytes;
    uint32_t metal_cache_files;
    uint32_t p_cores;
    uint32_t e_cores;
    uint32_t total_cores;
    uint32_t gpu_cores;
    int macos_major;
    int macos_minor;
    int unified_mem;
    int apple_family;
    int thermal_state;
    int low_power_mode;
    int screen_px_w;
    int screen_px_h;
    int screen_hz;
    double screen_scale;
    int has_mfx_fi;
    int has_mfx_temp;
    int has_mfx_spat;
    int wine_present;
    int wine_signed;
    int has_bridge;
    int has_gdk_run;
    char model_id[64];
    char gpu_name[128];
    char cpu_brand[128];
    char d3dmetal_ver[64];
};

static uint64_t sysctl_u64(const char *name)
{
    uint64_t v = 0;
    size_t sz = sizeof(v);
    if (sysctlbyname(name, &v, &sz, NULL, 0) == 0) return v;
    uint32_t v32 = 0;
    sz = sizeof(v32);
    if (sysctlbyname(name, &v32, &sz, NULL, 0) == 0) return v32;
    return 0;
}

static void sysctl_str(const char *name, char *buf, size_t cap)
{
    size_t sz = cap;
    if (sysctlbyname(name, buf, &sz, NULL, 0) != 0) {
        buf[0] = '\0';
    } else if (cap > 0) {
        buf[cap - 1] = '\0';
    }
}

static uint64_t host_available_ram(void)
{
    vm_size_t page_sz = 16384;
    host_page_size(mach_host_self(), &page_sz);
    vm_statistics64_data_t vm;
    mach_msg_type_number_t cnt = HOST_VM_INFO64_COUNT;
    if (host_statistics64(mach_host_self(), HOST_VM_INFO64, (host_info64_t)&vm, &cnt) != KERN_SUCCESS) {
        return 0;
    }
    return (uint64_t)(vm.free_count + vm.inactive_count + vm.purgeable_count) * (uint64_t)page_sz;
}

static uint32_t probe_gpu_core_count(void)
{
    int cores = 0;
    mach_port_t main_port = 0;
#if defined(__MAC_12_0)
    main_port = kIOMainPortDefault;
#endif
    CFMutableDictionaryRef matching = IOServiceMatching("AGXAccelerator");
    io_iterator_t iter = IO_OBJECT_NULL;
    if (matching && IOServiceGetMatchingServices(main_port, matching, &iter) == KERN_SUCCESS) {
        io_service_t svc;
        while ((svc = IOIteratorNext(iter)) != IO_OBJECT_NULL) {
            CFTypeRef val = IORegistryEntryCreateCFProperty(svc, CFSTR("gpu-core-count"), kCFAllocatorDefault, 0);
            if (val) {
                if (CFGetTypeID(val) == CFNumberGetTypeID()) {
                    CFNumberGetValue((CFNumberRef)val, kCFNumberIntType, &cores);
                }
                CFRelease(val);
            }
            IOObjectRelease(svc);
            if (cores > 0) break;
        }
        IOObjectRelease(iter);
    }
    return cores > 0 ? (uint32_t)cores : 0u;
}

static int verify_code_signature(const char *path)
{
    if (!path || !path[0] || access(path, F_OK) != 0) return 0;
    NSURL *url = [NSURL fileURLWithPath:[NSString stringWithUTF8String:path]];
    SecStaticCodeRef code = NULL;
    if (SecStaticCodeCreateWithPath((__bridge CFURLRef)url, kSecCSDefaultFlags, &code) != errSecSuccess || !code) {
        return 0;
    }
    OSStatus st = SecStaticCodeCheckValidity(code, kSecCSBasicValidateOnly, NULL);
    CFRelease(code);
    return st == errSecSuccess ? 1 : 0;
}

static void dir_usage(NSString *root, uint64_t *bytes_out, uint32_t *files_out, NSUInteger max_depth)
{
    if (!root.length) return;
    NSFileManager *fm = [NSFileManager defaultManager];
    BOOL isDir = NO;
    if (![fm fileExistsAtPath:root isDirectory:&isDir] || !isDir) return;
    NSDirectoryEnumerator *en = [fm enumeratorAtURL:[NSURL fileURLWithPath:root]
                         includingPropertiesForKeys:@[NSURLFileSizeKey, NSURLIsRegularFileKey]
                                            options:NSDirectoryEnumerationSkipsHiddenFiles
                                       errorHandler:nil];
    for (NSURL *u in en) {
        if (en.level > max_depth) {
            [en skipDescendants];
            continue;
        }
        NSNumber *isReg = nil;
        if ([u getResourceValue:&isReg forKey:NSURLIsRegularFileKey error:nil] && isReg.boolValue) {
            NSNumber *sz = nil;
            if ([u getResourceValue:&sz forKey:NSURLFileSizeKey error:nil] && sz) {
                *bytes_out += sz.unsignedLongLongValue;
            }
            (*files_out)++;
        }
    }
}

static const char *thermal_label(int st)
{
    switch (st) {
        case NSProcessInfoThermalStateNominal:  return "Nominal";
        case NSProcessInfoThermalStateFair:     return "Fair";
        case NSProcessInfoThermalStateSerious:  return "Serious";
        case NSProcessInfoThermalStateCritical: return "Critical";
        default:                                return "Unknown";
    }
}

static NSString *default_cache_dir(void)
{
    const char *env = getenv("MACBOX_METAL_CACHE");
    if (env && env[0]) return [NSString stringWithUTF8String:env];
    return [NSHomeDirectory() stringByAppendingPathComponent:@"Library/Caches/macbox-gdk/metal-cache"];
}

static NSString *default_prefix_dir(void)
{
    const char *env = getenv("WINEPREFIX");
    if (env && env[0]) return [NSString stringWithUTF8String:env];
    return [NSHomeDirectory() stringByAppendingPathComponent:@"Library/Caches/macbox-gdk/wineprefix"];
}

static struct hw_info probe_hw(void)
{
    struct hw_info hw;
    memset(&hw, 0, sizeof(hw));
    const char *wine_lib_dir = getenv("MACBOX_WINE_LIB") ?: "";
    const char *bridge_so = getenv("MACBOX_BRIDGE_SO") ?: "";
    const char *gdk_bin = getenv("MACBOX_GDK_BIN_HOST") ?: "";

    hw.mem_bytes = sysctl_u64("hw.memsize");
    hw.p_cores = (uint32_t)sysctl_u64("hw.perflevel0.physicalcpu");
    hw.e_cores = (uint32_t)sysctl_u64("hw.perflevel1.physicalcpu");
    hw.total_cores = (uint32_t)sysctl_u64("hw.ncpu");
    sysctl_str("machdep.cpu.brand_string", hw.cpu_brand, sizeof(hw.cpu_brand));
    sysctl_str("hw.model", hw.model_id, sizeof(hw.model_id));
    hw.free_ram_bytes = host_available_ram();
    hw.gpu_cores = probe_gpu_core_count();

    struct xsw_usage swap;
    size_t ssz = sizeof(swap);
    if (sysctlbyname("vm.swapusage", &swap, &ssz, NULL, 0) == 0) {
        hw.swap_used_bytes = (uint64_t)swap.xsu_used;
        hw.swap_total_bytes = (uint64_t)swap.xsu_total;
    }

    NSProcessInfo *pi = [NSProcessInfo processInfo];
    NSOperatingSystemVersion osv = [pi operatingSystemVersion];
    hw.macos_major = (int)osv.majorVersion;
    hw.macos_minor = (int)osv.minorVersion;
    hw.thermal_state = (int)pi.thermalState;
    hw.low_power_mode = pi.isLowPowerModeEnabled ? 1 : 0;

    NSScreen *scr = NSScreen.mainScreen;
    if (scr) {
        CGFloat sc = scr.backingScaleFactor >= 1.0 ? scr.backingScaleFactor : 1.0;
        hw.screen_scale = (double)sc;
        hw.screen_px_w = (int)(scr.frame.size.width * sc + 0.5);
        hw.screen_px_h = (int)(scr.frame.size.height * sc + 0.5);
        hw.screen_hz = (int)scr.maximumFramesPerSecond;
        if (hw.screen_hz <= 0) hw.screen_hz = 60;
    } else {
        hw.screen_scale = 1.0;
        hw.screen_px_w = 1920;
        hw.screen_px_h = 1080;
        hw.screen_hz = 60;
    }

    id<MTLDevice> dev = MTLCreateSystemDefaultDevice();
    if (dev) {
        strlcpy(hw.gpu_name, dev.name.UTF8String ?: "Apple GPU", sizeof(hw.gpu_name));
        hw.working_set_bytes = (uint64_t)dev.recommendedMaxWorkingSetSize;
        hw.max_buf_bytes = (uint64_t)dev.maxBufferLength;
        hw.unified_mem = dev.hasUnifiedMemory ? 1 : 0;
        for (int f = 10; f >= 5; f--) {
            MTLGPUFamily fam = (MTLGPUFamily)(1000 + f);
            if ([dev supportsFamily:fam]) {
                hw.apple_family = f;
                break;
            }
        }
        hw.has_mfx_spat = [MTLFXSpatialScalerDescriptor supportsDevice:dev] ? 1 : 0;
        hw.has_mfx_temp = [MTLFXTemporalScalerDescriptor supportsDevice:dev] ? 1 : 0;
#if MACBOX_LAUNCHER_HAS_FI && defined(__MAC_26_0)
        if (@available(macOS 26.0, *)) {
            hw.has_mfx_fi = [MTLFXFrameInterpolatorDescriptor supportsDevice:dev] ? 1 : 0;
        }
#endif
    }

    strlcpy(hw.d3dmetal_ver, "not found", sizeof(hw.d3dmetal_ver));
    if (wine_lib_dir[0]) {
        NSString *plistPath = [NSString stringWithFormat:@"%s/external/D3DMetal.framework/Resources/Info.plist", wine_lib_dir];
        NSDictionary *plist = [NSDictionary dictionaryWithContentsOfFile:plistPath];
        NSString *ver = plist[@"CFBundleShortVersionString"];
        if (ver.length > 0) {
            strlcpy(hw.d3dmetal_ver, ver.UTF8String, sizeof(hw.d3dmetal_ver));
        }
        NSString *loader = [NSString stringWithFormat:@"%s/wine/x86_64-unix/wine", wine_lib_dir];
        if (access(loader.UTF8String, F_OK) == 0) {
            hw.wine_present = 1;
            hw.wine_signed = verify_code_signature(loader.UTF8String);
        }
    }
    hw.has_bridge = (bridge_so[0] && access(bridge_so, F_OK) == 0) ? 1 : 0;
    hw.has_gdk_run = (gdk_bin[0] && access(gdk_bin, F_OK) == 0) ? 1 : 0;

    uint32_t dummy = 0;
    dir_usage(default_cache_dir(), &hw.metal_cache_bytes, &hw.metal_cache_files, 3);
    dir_usage(default_prefix_dir(), &hw.wineprefix_bytes, &dummy, 5);
    return hw;
}

static void print_doctor(const struct hw_info *hw, int as_json)
{
    const char *rec = (hw->mem_bytes > 0 && hw->mem_bytes < (20ull << 30))
        ? "metal + spatial MetalFX + mip cap + Series S (smooth/balanced preset)"
        : "metal + temporal MetalFX + Series X (quality preset)";

    if (as_json) {
        NSDictionary *d = @{
            @"model": [NSString stringWithUTF8String:hw->model_id[0] ? hw->model_id : "unknown"],
            @"macos": [NSString stringWithFormat:@"%d.%d", hw->macos_major, hw->macos_minor],
            @"cpu": [NSString stringWithUTF8String:hw->cpu_brand[0] ? hw->cpu_brand : "Apple Silicon"],
            @"p_cores": @(hw->p_cores),
            @"e_cores": @(hw->e_cores),
            @"total_cores": @(hw->total_cores),
            @"gpu": [NSString stringWithUTF8String:hw->gpu_name],
            @"gpu_cores": @(hw->gpu_cores),
            @"apple_family": @(hw->apple_family),
            @"unified_memory": @(hw->unified_mem != 0),
            @"mem_bytes": @(hw->mem_bytes),
            @"free_ram_bytes": @(hw->free_ram_bytes),
            @"swap_used_bytes": @(hw->swap_used_bytes),
            @"working_set_bytes": @(hw->working_set_bytes),
            @"display_px": [NSString stringWithFormat:@"%dx%d@%dHz", hw->screen_px_w, hw->screen_px_h, hw->screen_hz],
            @"display_scale": @(hw->screen_scale),
            @"thermal_state": [NSString stringWithUTF8String:thermal_label(hw->thermal_state)],
            @"low_power_mode": @(hw->low_power_mode != 0),
            @"metalfx_spatial": @(hw->has_mfx_spat != 0),
            @"metalfx_temporal": @(hw->has_mfx_temp != 0),
            @"metalfx_frame_interpolator": @(hw->has_mfx_fi != 0),
            @"d3dmetal": [NSString stringWithUTF8String:hw->d3dmetal_ver],
            @"wine_present": @(hw->wine_present != 0),
            @"wine_signed": @(hw->wine_signed != 0),
            @"metal_cache_files": @(hw->metal_cache_files),
            @"metal_cache_bytes": @(hw->metal_cache_bytes),
            @"recommended": [NSString stringWithUTF8String:rec],
        };
        NSData *json = [NSJSONSerialization dataWithJSONObject:d options:NSJSONWritingPrettyPrinted error:nil];
        if (json) {
            fwrite(json.bytes, 1, json.length, stdout);
            putchar('\n');
        }
        return;
    }

    printf("MacBox Native Apple Silicon Diagnostics\n");
    printf("  Machine       : %s (macOS %d.%d)\n", hw->model_id[0] ? hw->model_id : "Apple Silicon", hw->macos_major, hw->macos_minor);
    printf("  CPU           : %s (%uP + %uE = %u cores)\n",
           hw->cpu_brand[0] ? hw->cpu_brand : "Apple Silicon", hw->p_cores, hw->e_cores, hw->total_cores);
    printf("  GPU           : %s (%u GPU cores, Apple Family %d, Unified=%s)\n",
           hw->gpu_name, hw->gpu_cores, hw->apple_family, hw->unified_mem ? "yes" : "no");
    printf("  Display       : %dx%d px @ %d Hz (%.1fx backing scale)\n",
           hw->screen_px_w, hw->screen_px_h, hw->screen_hz, hw->screen_scale);
    printf("  Memory        : %.1f GiB physical (%.2f GiB available now), %.2f GiB Metal working set, %.2f GiB swap\n",
           hw->mem_bytes / 1073741824.0, hw->free_ram_bytes / 1073741824.0,
           hw->working_set_bytes / 1073741824.0, hw->swap_used_bytes / 1073741824.0);
    printf("  Power/Thermal : Thermal=%s | LowPowerMode=%s\n",
           thermal_label(hw->thermal_state), hw->low_power_mode ? "ON (throttling!)" : "off");
    printf("  MetalFX       : Spatial=%s Temporal=%s FrameInterpolator=%s\n",
           hw->has_mfx_spat ? "yes" : "no", hw->has_mfx_temp ? "yes" : "no", hw->has_mfx_fi ? "yes" : "no");
    printf("  Runtime       : D3DMetal=%s | Wine=%s (Signed=%s) | Bridge=%s | gdk-run=%s\n",
           hw->d3dmetal_ver,
           hw->wine_present ? "ready" : "missing",
           hw->wine_signed ? "yes" : "no",
           hw->has_bridge ? "built" : "auto-build",
           hw->has_gdk_run ? "built" : "auto-build");
    printf("  Caches        : Metal archive %.1f MiB (%u files) | Prefix %.1f MiB\n",
           hw->metal_cache_bytes / 1048576.0, hw->metal_cache_files, hw->wineprefix_bytes / 1048576.0);
    printf("  Recommended   : %s\n", rec);
    if (hw->low_power_mode) {
        printf("  Warning       : macOS Low Power Mode is active; disable it for full CPU/GPU clocks.\n");
    }
    if (hw->thermal_state >= NSProcessInfoThermalStateSerious) {
        printf("  Warning       : Thermal state is %s; consider --preset thermal (30 Hz) to avoid throttling.\n",
               thermal_label(hw->thermal_state));
    }
    if (hw->wine_present && !hw->wine_signed) {
        printf("  Note          : Wine loader lacks an ad hoc signature (run ./setup.sh for Temporal MetalFX).\n");
    }
}

static int print_preset_env(const struct hw_info *hw, const char *preset)
{
    int low_mem = (hw->mem_bytes > 0 && hw->mem_bytes < (20ull << 30));
    int hz_cap = (hw->screen_hz >= 120) ? 120 : 60;
    if (strcmp(preset, "smooth") == 0) {
        printf("MACBOX_FIDELITYFX_METALFX=spatial\n");
        printf("MACBOX_FIDELITYFX_SCALE=1.5\n");
        printf("MACBOX_METAL_MIP_CAP=1\n");
        printf("MACBOX_WINDOW_MAX=1280x720\n");
        printf("MACBOX_METAL_RETINA=0\n");
        printf("MACBOX_F16_HOST=1\n");
        printf("MACBOX_FRAME_HZ=%d\n", hz_cap);
        printf("MACBOX_CONSOLE_PROFILE=%s\n", low_mem ? "series-s" : "series-x");
        if (hw->has_mfx_fi) printf("MACBOX_METALFX_FG=1\n");
        return 0;
    }
    if (strcmp(preset, "balanced") == 0) {
        printf("MACBOX_FIDELITYFX_METALFX=spatial\n");
        printf("MACBOX_FIDELITYFX_SCALE=1.0\n");
        printf("MACBOX_METAL_MIP_CAP=%d\n", low_mem ? 1 : 0);
        printf("MACBOX_WINDOW_MAX=1280x720\n");
        printf("MACBOX_METAL_RETINA=1\n");
        printf("MACBOX_F16_HOST=1\n");
        printf("MACBOX_FRAME_HZ=%d\n", hz_cap);
        printf("MACBOX_CONSOLE_PROFILE=%s\n", low_mem ? "series-s" : "series-x");
        if (hw->has_mfx_fi) printf("MACBOX_METALFX_FG=1\n");
        return 0;
    }
    if (strcmp(preset, "quality") == 0) {
        printf("MACBOX_FIDELITYFX_METALFX=%s\n", hw->has_mfx_temp ? "temporal" : "spatial");
        printf("MACBOX_FIDELITYFX_SCALE=1.0\n");
        printf("MACBOX_METAL_MIP_CAP=0\n");
        printf("MACBOX_METAL_RETINA=1\n");
        printf("MACBOX_F16_HOST=0\n");
        printf("MACBOX_CONSOLE_PROFILE=%s\n", low_mem ? "series-s" : "series-x");
        if (hw->has_mfx_fi) printf("MACBOX_METALFX_FG=1\n");
        return 0;
    }
    if (strcmp(preset, "thermal") == 0) {
        printf("MACBOX_FIDELITYFX_METALFX=spatial\n");
        printf("MACBOX_FIDELITYFX_SCALE=1.5\n");
        printf("MACBOX_METAL_MIP_CAP=1\n");
        printf("MACBOX_WINDOW_MAX=1280x720\n");
        printf("MACBOX_METAL_RETINA=0\n");
        printf("MACBOX_F16_HOST=1\n");
        printf("MACBOX_FRAME_HZ=30\n");
        printf("MACBOX_METALFX_FG=0\n");
        printf("MACBOX_CONSOLE_PROFILE=series-s\n");
        return 0;
    }
    fprintf(stderr, "macbox-launcher: unknown preset '%s' (expected smooth, balanced, quality, or thermal)\n", preset);
    return 2;
}

static NSString *state_file_path(void)
{
    return [NSHomeDirectory() stringByAppendingPathComponent:@"Library/Caches/macbox-gdk/launcher-state.plist"];
}

@interface LauncherController : NSObject <NSApplicationDelegate, NSWindowDelegate>
@property (nonatomic, strong) NSWindow *window;
@property (nonatomic, strong) NSTextField *hwSummaryLabel;
@property (nonatomic, strong) NSTextField *healthWarnLabel;
@property (nonatomic, strong) NSTextField *exeField;
@property (nonatomic, strong) NSPopUpButton *recentPop;
@property (nonatomic, strong) NSPopUpButton *backendPop;
@property (nonatomic, strong) NSPopUpButton *consolePop;
@property (nonatomic, strong) NSPopUpButton *presetPop;
@property (nonatomic, strong) NSPopUpButton *upscalePop;
@property (nonatomic, strong) NSPopUpButton *scalePop;
@property (nonatomic, strong) NSPopUpButton *hzPop;
@property (nonatomic, strong) NSPopUpButton *resPop;
@property (nonatomic, strong) NSSlider *sharpSlider;
@property (nonatomic, strong) NSTextField *sharpValueLabel;
@property (nonatomic, strong) NSButton *fgCheck;
@property (nonatomic, strong) NSButton *mipCapCheck;
@property (nonatomic, strong) NSButton *retinaCheck;
@property (nonatomic, strong) NSButton *f16Check;
@property (nonatomic, strong) NSButton *awakeCheck;
@property (nonatomic, strong) NSButton *hudCheck;
@property (nonatomic, strong) NSButton *warmCheck;
@property (nonatomic, strong) NSButton *cleanCheck;
@property (nonatomic, strong) NSTextField *previewField;
@property (nonatomic, strong) NSArray<NSString *> *recentExes;
@property (nonatomic, assign) struct hw_info hw;
@property (nonatomic, assign) int launchAccepted;
@property (nonatomic, assign) int suppressPresetSync;
@end

@implementation LauncherController

static NSTextField *make_label(NSString *text, NSRect frame, NSFont *font, NSColor *color)
{
    NSTextField *lbl = [NSTextField labelWithString:text];
    lbl.frame = frame;
    if (font) lbl.font = font;
    if (color) lbl.textColor = color;
    return lbl;
}

- (void)refreshHardware:(id)sender
{
    (void)sender;
    self.hw = probe_hw();
    struct hw_info hw = self.hw;
    NSString *summary = [NSString stringWithFormat:
        @"%s (%uP+%uE)  •  %s (%u GPU Cores, Apple%d)\n"
        @"Memory: %.1f GiB (%.2f GiB Free, %.2f GiB Swap)  •  Working Set: %.2f GiB  •  Display: %dx%d @ %d Hz\n"
        @"Thermal: %s  •  Low Power: %s  •  MetalFX FG: %s  •  D3DMetal: %s  •  Metal Cache: %.1f MiB (%u)",
        hw.cpu_brand[0] ? hw.cpu_brand : "Apple Silicon", hw.p_cores, hw.e_cores,
        hw.gpu_name, hw.gpu_cores, hw.apple_family,
        hw.mem_bytes / 1073741824.0, hw.free_ram_bytes / 1073741824.0, hw.swap_used_bytes / 1073741824.0,
        hw.working_set_bytes / 1073741824.0, hw.screen_px_w, hw.screen_px_h, hw.screen_hz,
        thermal_label(hw.thermal_state), hw.low_power_mode ? "ON" : "Off",
        hw.has_mfx_fi ? "Ready" : "N/A", hw.d3dmetal_ver,
        hw.metal_cache_bytes / 1048576.0, hw.metal_cache_files];
    self.hwSummaryLabel.stringValue = summary;

    NSMutableArray<NSString *> *warns = [NSMutableArray new];
    if (hw.low_power_mode) [warns addObject:@"Low Power Mode is ON (reduces clocks)"];
    if (hw.thermal_state >= NSProcessInfoThermalStateSerious) [warns addObject:@"Thermal throttling active (try Cool/Thermal preset)"];
    if (hw.free_ram_bytes > 0 && hw.free_ram_bytes < (2500ull << 20)) [warns addObject:@"Low free RAM (<2.5 GiB)"];
    if (hw.wine_present && !hw.wine_signed) [warns addObject:@"Wine unsigned (Temporal MetalFX needs ./setup.sh)"];

    if (warns.count > 0) {
        self.healthWarnLabel.stringValue = [NSString stringWithFormat:@"Notice: %@", [warns componentsJoinedByString:@"  |  "]];
        self.healthWarnLabel.textColor = [NSColor systemOrangeColor];
    } else {
        self.healthWarnLabel.stringValue = @"System Health: Optimal for Metal / MetalFX execution.";
        self.healthWarnLabel.textColor = [NSColor systemGreenColor];
    }
    [self updatePreview];
}

- (void)selectRecent:(id)sender
{
    (void)sender;
    NSInteger idx = self.recentPop.indexOfSelectedItem;
    if (idx > 0 && (NSUInteger)(idx - 1) < self.recentExes.count) {
        self.exeField.stringValue = self.recentExes[(NSUInteger)(idx - 1)];
        [self updatePreview];
    }
}

- (void)browseExe:(id)sender
{
    (void)sender;
    NSOpenPanel *panel = [NSOpenPanel openPanel];
    panel.canChooseFiles = YES;
    panel.canChooseDirectories = NO;
    panel.allowsMultipleSelection = NO;
    panel.message = @"Select Windows/GDK executable (.exe) to launch with MacBox";
    if ([panel runModal] == NSModalResponseOK && panel.URL) {
        self.exeField.stringValue = panel.URL.path;
        [self updatePreview];
    }
}

- (void)applyPresetSelection:(id)sender
{
    (void)sender;
    if (self.suppressPresetSync) return;
    NSInteger idx = self.presetPop.indexOfSelectedItem;
    if (idx == 4) return; // Custom
    self.suppressPresetSync = 1;
    int low_mem = (self.hw.mem_bytes > 0 && self.hw.mem_bytes < (20ull << 30));
    if (idx == 0) { // Smooth
        [self.upscalePop selectItemAtIndex:0]; // spatial
        [self.scalePop selectItemAtIndex:2];   // 1.5x
        [self.hzPop selectItemAtIndex:3];      // 60
        [self.resPop selectItemAtIndex:2];     // 1280x720
        [self.consolePop selectItemAtIndex:low_mem ? 0 : 1];
        self.fgCheck.state = self.hw.has_mfx_fi ? NSControlStateValueOn : NSControlStateValueOff;
        self.mipCapCheck.state = NSControlStateValueOn;
        self.retinaCheck.state = NSControlStateValueOff;
        self.f16Check.state = NSControlStateValueOn;
    } else if (idx == 1) { // Balanced
        [self.upscalePop selectItemAtIndex:0]; // spatial
        [self.scalePop selectItemAtIndex:0];   // 1.0x
        [self.hzPop selectItemAtIndex:3];      // 60
        [self.resPop selectItemAtIndex:2];     // 1280x720
        [self.consolePop selectItemAtIndex:low_mem ? 0 : 1];
        self.fgCheck.state = self.hw.has_mfx_fi ? NSControlStateValueOn : NSControlStateValueOff;
        self.mipCapCheck.state = low_mem ? NSControlStateValueOn : NSControlStateValueOff;
        self.retinaCheck.state = NSControlStateValueOn;
        self.f16Check.state = NSControlStateValueOn;
    } else if (idx == 2) { // Quality
        [self.upscalePop selectItemAtIndex:self.hw.has_mfx_temp ? 1 : 0]; // temporal if supported
        [self.scalePop selectItemAtIndex:0];   // 1.0x
        [self.hzPop selectItemAtIndex:0];      // auto
        [self.resPop selectItemAtIndex:0];     // auto
        [self.consolePop selectItemAtIndex:low_mem ? 0 : 1];
        self.fgCheck.state = self.hw.has_mfx_fi ? NSControlStateValueOn : NSControlStateValueOff;
        self.mipCapCheck.state = NSControlStateValueOff;
        self.retinaCheck.state = NSControlStateValueOn;
        self.f16Check.state = NSControlStateValueOff;
    } else if (idx == 3) { // Cool / Thermal
        [self.upscalePop selectItemAtIndex:0]; // spatial
        [self.scalePop selectItemAtIndex:2];   // 1.5x
        [self.hzPop selectItemAtIndex:1];      // 30 Hz
        [self.resPop selectItemAtIndex:2];     // 1280x720
        [self.consolePop selectItemAtIndex:0]; // series-s
        self.fgCheck.state = NSControlStateValueOff;
        self.mipCapCheck.state = NSControlStateValueOn;
        self.retinaCheck.state = NSControlStateValueOff;
        self.f16Check.state = NSControlStateValueOn;
    }
    self.suppressPresetSync = 0;
    [self updatePreview];
}

- (void)controlDidChange:(id)sender
{
    (void)sender;
    if (!self.suppressPresetSync && sender != self.hudCheck && sender != self.awakeCheck
        && sender != self.warmCheck && sender != self.cleanCheck && sender != self.sharpSlider) {
        [self.presetPop selectItemAtIndex:4]; // Custom
    }
    self.sharpValueLabel.stringValue = [NSString stringWithFormat:@"%.2f", self.sharpSlider.doubleValue];
    [self updatePreview];
}

- (NSString *)currentCliCommand
{
    NSString *exe = [self.exeField.stringValue stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
    if (exe.length == 0) exe = @"/path/to/title.exe";
    const char *be = (self.backendPop.indexOfSelectedItem == 1) ? "gptk" : "metal";
    const char *con = (self.consolePop.indexOfSelectedItem == 1) ? "series-x" : "series-s";
    NSArray<NSString *> *ups = @[@"spatial", @"temporal", @"bilinear"];
    NSString *up = ups[(NSUInteger)MAX(0, self.upscalePop.indexOfSelectedItem)];
    NSArray<NSString *> *scs = @[@"1.0", @"1.3", @"1.5", @"1.7", @"2.0"];
    NSString *sc = scs[(NSUInteger)MAX(0, self.scalePop.indexOfSelectedItem)];
    NSArray<NSString *> *hzs = @[@"auto", @"30", @"40", @"60", @"120"];
    NSString *hz = hzs[(NSUInteger)MAX(0, self.hzPop.indexOfSelectedItem)];
    NSArray<NSString *> *ress = @[@"auto", @"960x540", @"1280x720", @"1600x900", @"1920x1080"];
    NSString *res = ress[(NSUInteger)MAX(0, self.resPop.indexOfSelectedItem)];

    NSMutableString *cmd = [NSMutableString stringWithFormat:
        @"tools/macos/run.sh --backend %s --console-profile %s --upscale %@ --scale %@ --sharpness %.2f --hz %@ --res %@ --retina %s --mip-cap %s --f16 %s --fg %s --hud %s",
        be, con, up, sc, self.sharpSlider.doubleValue, hz, res,
        self.retinaCheck.state == NSControlStateValueOn ? "on" : "off",
        self.mipCapCheck.state == NSControlStateValueOn ? "on" : "off",
        self.f16Check.state == NSControlStateValueOn ? "on" : "off",
        (self.hw.has_mfx_fi && self.fgCheck.state == NSControlStateValueOn) ? "on" : "off",
        self.hudCheck.state == NSControlStateValueOn ? "on" : "off"];
    if (self.awakeCheck.state == NSControlStateValueOff) [cmd appendString:@" --no-caffeinate"];
    if (self.warmCheck.state == NSControlStateValueOn) [cmd appendString:@" --warm-cache"];
    if (self.cleanCheck.state == NSControlStateValueOn) [cmd appendString:@" --clean-wine"];
    [cmd appendFormat:@" --fast run --execute \"%@\"", exe];
    return cmd;
}

- (void)updatePreview
{
    self.previewField.stringValue = [self currentCliCommand];
}

- (void)copyCommand:(id)sender
{
    (void)sender;
    NSPasteboard *pb = [NSPasteboard generalPasteboard];
    [pb clearContents];
    [pb setString:[self currentCliCommand] forType:NSPasteboardTypeString];
}

- (void)stopWine:(id)sender
{
    (void)sender;
    const char *wine_lib = getenv("MACBOX_WINE_LIB") ?: "";
    if (wine_lib[0]) {
        NSString *ws = [NSString stringWithFormat:@"%s/../bin/wineserver", wine_lib];
        if (access(ws.UTF8String, X_OK) == 0) {
            NSTask *t = [NSTask new];
            t.executableURL = [NSURL fileURLWithPath:ws];
            t.arguments = @[@"-k"];
            [t launchAndReturnError:nil];
            [t waitUntilExit];
        }
    }
    [self refreshHardware:nil];
}

- (void)revealCache:(id)sender
{
    (void)sender;
    NSString *dir = [default_cache_dir() stringByDeletingLastPathComponent];
    [[NSFileManager defaultManager] createDirectoryAtPath:dir withIntermediateDirectories:YES attributes:nil error:nil];
    [[NSWorkspace sharedWorkspace] activateFileViewerSelectingURLs:@[[NSURL fileURLWithPath:dir]]];
}

- (void)launchClicked:(id)sender
{
    (void)sender;
    NSString *exe = [self.exeField.stringValue stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
    if (exe.length == 0) {
        NSAlert *a = [NSAlert new];
        a.messageText = @"No executable selected";
        a.informativeText = @"Choose or enter a path to a .exe file before launching.";
        [a runModal];
        return;
    }
    self.launchAccepted = 1;
    [NSApp stopModalWithCode:NSModalResponseOK];
    [self.window orderOut:nil];
}

- (void)cancelClicked:(id)sender
{
    (void)sender;
    self.launchAccepted = 0;
    [NSApp stopModalWithCode:NSModalResponseCancel];
    [self.window orderOut:nil];
}

- (BOOL)windowShouldClose:(NSWindow *)sender
{
    (void)sender;
    [self cancelClicked:nil];
    return NO;
}
@end

static int run_ui(struct hw_info hw, const char *default_exe)
{
    [NSApplication sharedApplication];
    [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
    [NSApp activateIgnoringOtherApps:YES];

    NSString *cfgPath = state_file_path();
    NSDictionary *saved = [NSDictionary dictionaryWithContentsOfFile:cfgPath] ?: @{};
    NSArray<NSString *> *recent = [saved[@"recent"] isKindOfClass:[NSArray class]] ? saved[@"recent"] : @[];
    NSString *initExe = (default_exe && default_exe[0])
        ? [NSString stringWithUTF8String:default_exe]
        : (saved[@"exe"] ?: (recent.firstObject ?: @""));

    LauncherController *ctl = [LauncherController new];
    ctl.hw = hw;
    ctl.recentExes = recent;

    NSRect winRect = NSMakeRect(0, 0, 720, 580);
    NSWindow *win = [[NSWindow alloc] initWithContentRect:winRect
                                                styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable)
                                                  backing:NSBackingStoreBuffered
                                                    defer:NO];
    win.title = @"MacBox Apple Silicon Control Center";
    win.delegate = ctl;
    [win center];
    ctl.window = win;

    NSView *root = win.contentView;
    NSFont *titleFont = [NSFont boldSystemFontOfSize:13];
    NSFont *smallFont = [NSFont systemFontOfSize:11];
    NSFont *monoFont = [NSFont monospacedSystemFontOfSize:11 weight:NSFontWeightRegular];

    // 1. Live Hardware & Health Card
    NSBox *hwBox = [[NSBox alloc] initWithFrame:NSMakeRect(16, 468, 688, 98)];
    hwBox.title = @"Host Silicon & Runtime Telemetry";
    NSView *hwContent = hwBox.contentView;
    ctl.hwSummaryLabel = make_label(@"", NSMakeRect(10, 26, 660, 48), smallFont, nil);
    ctl.hwSummaryLabel.maximumNumberOfLines = 3;
    [hwContent addSubview:ctl.hwSummaryLabel];
    ctl.healthWarnLabel = make_label(@"", NSMakeRect(10, 6, 660, 16), [NSFont boldSystemFontOfSize:11], nil);
    [hwContent addSubview:ctl.healthWarnLabel];
    [root addSubview:hwBox];

    // 2. Executable + Recent History
    [root addSubview:make_label(@"Executable:", NSMakeRect(16, 434, 86, 20), titleFont, nil)];
    ctl.exeField = [[NSTextField alloc] initWithFrame:NSMakeRect(106, 432, 404, 24)];
    ctl.exeField.placeholderString = @"/path/to/your/gdk-title/title.exe";
    ctl.exeField.stringValue = initExe;
    [root addSubview:ctl.exeField];

    NSButton *browseBtn = [NSButton buttonWithTitle:@"Browse..." target:ctl action:@selector(browseExe:)];
    browseBtn.frame = NSMakeRect(516, 430, 88, 28);
    [root addSubview:browseBtn];

    ctl.recentPop = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(610, 431, 94, 26) pullsDown:YES];
    [ctl.recentPop addItemWithTitle:@"Recent"];
    for (NSString *r in recent) {
        [ctl.recentPop addItemWithTitle:[r lastPathComponent] ?: r];
    }
    ctl.recentPop.target = ctl;
    ctl.recentPop.action = @selector(selectRecent:);
    [root addSubview:ctl.recentPop];

    // 3. Core Engine & Preset Box
    NSBox *cfgBox = [[NSBox alloc] initWithFrame:NSMakeRect(16, 152, 688, 268)];
    cfgBox.title = @"Graphics, Memory & Frame Pacing";
    NSView *cv = cfgBox.contentView;

    [cv addSubview:make_label(@"Backend:", NSMakeRect(12, 212, 90, 20), nil, nil)];
    ctl.backendPop = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(106, 210, 240, 25) pullsDown:NO];
    [ctl.backendPop addItemsWithTitles:@[@"Native Metal + MetalFX", @"Apple D3DMetal (GPTK)"]];
    [ctl.backendPop selectItemAtIndex:([saved[@"backend"] isEqualToString:@"d3d12"] ? 1 : 0)];
    ctl.backendPop.target = ctl;
    ctl.backendPop.action = @selector(controlDidChange:);
    [cv addSubview:ctl.backendPop];

    [cv addSubview:make_label(@"Console Target:", NSMakeRect(364, 212, 102, 20), nil, nil)];
    ctl.consolePop = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(470, 210, 196, 25) pullsDown:NO];
    [ctl.consolePop addItemsWithTitles:@[@"Series S (Low RAM Default)", @"Series X (High Spec)"]];
    int defSeriesX = (hw.mem_bytes >= (20ull << 30)) ? 1 : 0;
    NSInteger cIdx = saved[@"console"] ? ([saved[@"console"] isEqualToString:@"series-x"] ? 1 : 0) : defSeriesX;
    [ctl.consolePop selectItemAtIndex:cIdx];
    ctl.consolePop.target = ctl;
    ctl.consolePop.action = @selector(controlDidChange:);
    [cv addSubview:ctl.consolePop];

    [cv addSubview:make_label(@"Preset:", NSMakeRect(12, 178, 90, 20), nil, nil)];
    ctl.presetPop = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(106, 176, 560, 25) pullsDown:NO];
    [ctl.presetPop addItemsWithTitles:@[
        @"Smooth — Maximum FPS (720p • Spatial 1.5x • Mip Cap • FG • FP16)",
        @"Balanced — Crisp Retina (720p • Spatial 1.0x • Mip Cap • FG)",
        @"Quality — Native Resolution (Temporal MetalFX • Full Mips • FG)",
        @"Cool Air — Low Heat / Battery (30 Hz • 720p • Spatial 1.5x • FG Off)",
        @"Custom"
    ]];
    NSString *defPreset = (hw.mem_bytes > 0 && hw.mem_bytes < (20ull << 30)) ? @"smooth" : @"quality";
    NSString *sp = saved[@"preset"] ?: defPreset;
    NSInteger pIdx = 0;
    if ([sp isEqualToString:@"balanced"]) pIdx = 1;
    else if ([sp isEqualToString:@"quality"]) pIdx = 2;
    else if ([sp isEqualToString:@"thermal"]) pIdx = 3;
    else if ([sp isEqualToString:@"custom"]) pIdx = 4;
    [ctl.presetPop selectItemAtIndex:pIdx];
    ctl.presetPop.target = ctl;
    ctl.presetPop.action = @selector(applyPresetSelection:);
    [cv addSubview:ctl.presetPop];

    [cv addSubview:make_label(@"Upscaler:", NSMakeRect(12, 144, 90, 20), nil, nil)];
    ctl.upscalePop = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(106, 142, 140, 25) pullsDown:NO];
    [ctl.upscalePop addItemsWithTitles:@[@"Spatial", @"Temporal", @"Bilinear"]];
    ctl.upscalePop.target = ctl;
    ctl.upscalePop.action = @selector(controlDidChange:);
    [cv addSubview:ctl.upscalePop];

    [cv addSubview:make_label(@"Scale Floor:", NSMakeRect(258, 144, 78, 20), nil, nil)];
    ctl.scalePop = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(340, 142, 110, 25) pullsDown:NO];
    [ctl.scalePop addItemsWithTitles:@[@"1.0x Auto", @"1.3x", @"1.5x", @"1.7x", @"2.0x"]];
    ctl.scalePop.target = ctl;
    ctl.scalePop.action = @selector(controlDidChange:);
    [cv addSubview:ctl.scalePop];

    [cv addSubview:make_label(@"FPS Cap:", NSMakeRect(466, 144, 64, 20), nil, nil)];
    ctl.hzPop = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(534, 142, 132, 25) pullsDown:NO];
    [ctl.hzPop addItemsWithTitles:@[@"Title Auto", @"30 Hz", @"40 Hz", @"60 Hz", @"120 Hz"]];
    ctl.hzPop.target = ctl;
    ctl.hzPop.action = @selector(controlDidChange:);
    [cv addSubview:ctl.hzPop];

    [cv addSubview:make_label(@"Window Max:", NSMakeRect(12, 110, 90, 20), nil, nil)];
    ctl.resPop = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(106, 108, 140, 25) pullsDown:NO];
    [ctl.resPop addItemsWithTitles:@[@"Auto", @"960x540", @"1280x720", @"1600x900", @"1920x1080"]];
    ctl.resPop.target = ctl;
    ctl.resPop.action = @selector(controlDidChange:);
    [cv addSubview:ctl.resPop];

    [cv addSubview:make_label(@"Sharpness:", NSMakeRect(258, 110, 78, 20), nil, nil)];
    ctl.sharpSlider = [NSSlider sliderWithValue:0.0 minValue:0.0 maxValue:1.0 target:ctl action:@selector(controlDidChange:)];
    ctl.sharpSlider.frame = NSMakeRect(340, 110, 260, 22);
    [cv addSubview:ctl.sharpSlider];
    ctl.sharpValueLabel = make_label(@"0.00", NSMakeRect(610, 110, 48, 20), monoFont, nil);
    [cv addSubview:ctl.sharpValueLabel];

    // Checkboxes Grid
    ctl.fgCheck = [NSButton checkboxWithTitle:@"MetalFX Frame Gen (2x)" target:ctl action:@selector(controlDidChange:)];
    ctl.fgCheck.frame = NSMakeRect(14, 74, 200, 20);
    ctl.fgCheck.enabled = hw.has_mfx_fi ? YES : NO;
    [cv addSubview:ctl.fgCheck];

    ctl.mipCapCheck = [NSButton checkboxWithTitle:@"Mip Cap (<18 GiB RAM Saver)" target:ctl action:@selector(controlDidChange:)];
    ctl.mipCapCheck.frame = NSMakeRect(230, 74, 220, 20);
    [cv addSubview:ctl.mipCapCheck];

    ctl.retinaCheck = [NSButton checkboxWithTitle:@"Native Retina Scale" target:ctl action:@selector(controlDidChange:)];
    ctl.retinaCheck.frame = NSMakeRect(466, 74, 200, 20);
    [cv addSubview:ctl.retinaCheck];

    ctl.f16Check = [NSButton checkboxWithTitle:@"Apple GPU FP16 Fast-Path" target:ctl action:@selector(controlDidChange:)];
    ctl.f16Check.frame = NSMakeRect(14, 44, 200, 20);
    [cv addSubview:ctl.f16Check];

    ctl.awakeCheck = [NSButton checkboxWithTitle:@"Prevent Sleep (caffeinate)" target:ctl action:@selector(controlDidChange:)];
    ctl.awakeCheck.frame = NSMakeRect(230, 44, 220, 20);
    [cv addSubview:ctl.awakeCheck];

    ctl.hudCheck = [NSButton checkboxWithTitle:@"Live FPS / Metal HUD" target:ctl action:@selector(controlDidChange:)];
    ctl.hudCheck.frame = NSMakeRect(466, 44, 200, 20);
    [cv addSubview:ctl.hudCheck];

    ctl.warmCheck = [NSButton checkboxWithTitle:@"Pre-Warm Shader Cache First" target:ctl action:@selector(controlDidChange:)];
    ctl.warmCheck.frame = NSMakeRect(14, 14, 220, 20);
    [cv addSubview:ctl.warmCheck];

    ctl.cleanCheck = [NSButton checkboxWithTitle:@"Purge Stale Wine Before Launch" target:ctl action:@selector(controlDidChange:)];
    ctl.cleanCheck.frame = NSMakeRect(230, 14, 240, 20);
    [cv addSubview:ctl.cleanCheck];

    [root addSubview:cfgBox];

    // 4. Command Preview Box
    [root addSubview:make_label(@"Resolved CLI:", NSMakeRect(16, 122, 90, 18), smallFont, [NSColor secondaryLabelColor])];
    ctl.previewField = [[NSTextField alloc] initWithFrame:NSMakeRect(16, 62, 688, 56)];
    ctl.previewField.editable = NO;
    ctl.previewField.selectable = YES;
    ctl.previewField.font = monoFont;
    ctl.previewField.lineBreakMode = NSLineBreakByCharWrapping;
    [root addSubview:ctl.previewField];

    // 5. Action Buttons Footer
    NSButton *refreshBtn = [NSButton buttonWithTitle:@"Refresh" target:ctl action:@selector(refreshHardware:)];
    refreshBtn.frame = NSMakeRect(16, 16, 84, 32);
    [root addSubview:refreshBtn];

    NSButton *copyBtn = [NSButton buttonWithTitle:@"Copy CLI" target:ctl action:@selector(copyCommand:)];
    copyBtn.frame = NSMakeRect(106, 16, 88, 32);
    [root addSubview:copyBtn];

    NSButton *stopWineBtn = [NSButton buttonWithTitle:@"Stop Wine" target:ctl action:@selector(stopWine:)];
    stopWineBtn.frame = NSMakeRect(200, 16, 94, 32);
    [root addSubview:stopWineBtn];

    NSButton *cacheBtn = [NSButton buttonWithTitle:@"Open Cache" target:ctl action:@selector(revealCache:)];
    cacheBtn.frame = NSMakeRect(300, 16, 102, 32);
    [root addSubview:cacheBtn];

    NSButton *cancelBtn = [NSButton buttonWithTitle:@"Cancel" target:ctl action:@selector(cancelClicked:)];
    cancelBtn.frame = NSMakeRect(508, 16, 92, 32);
    cancelBtn.keyEquivalent = @"\e";
    [root addSubview:cancelBtn];

    NSButton *launchBtn = [NSButton buttonWithTitle:@"Launch" target:ctl action:@selector(launchClicked:)];
    launchBtn.frame = NSMakeRect(606, 16, 98, 32);
    launchBtn.keyEquivalent = @"\r";
    launchBtn.bezelStyle = NSBezelStyleRounded;
    [root addSubview:launchBtn];

    // Apply initial preset defaults then restore saved custom overrides cleanly
    [ctl applyPresetSelection:nil];
    ctl.suppressPresetSync = 1;
    if (saved[@"upscale"]) {
        NSString *u = saved[@"upscale"];
        [ctl.upscalePop selectItemAtIndex:([u isEqualToString:@"temporal"] ? 1 : ([u isEqualToString:@"bilinear"] ? 2 : 0))];
    }
    if (saved[@"scale"]) {
        NSString *s = saved[@"scale"];
        NSInteger si = [s isEqualToString:@"1.3"] ? 1 : ([s isEqualToString:@"1.5"] ? 2 : ([s isEqualToString:@"1.7"] ? 3 : ([s isEqualToString:@"2.0"] ? 4 : 0)));
        [ctl.scalePop selectItemAtIndex:si];
    }
    if (saved[@"hz"]) {
        NSString *h = saved[@"hz"];
        NSInteger hi = [h isEqualToString:@"30"] ? 1 : ([h isEqualToString:@"40"] ? 2 : ([h isEqualToString:@"60"] ? 3 : ([h isEqualToString:@"120"] ? 4 : 0)));
        [ctl.hzPop selectItemAtIndex:hi];
    }
    if (saved[@"res"]) {
        NSString *r = saved[@"res"];
        NSInteger ri = [r isEqualToString:@"960x540"] ? 1 : ([r isEqualToString:@"1280x720"] ? 2 : ([r isEqualToString:@"1600x900"] ? 3 : ([r isEqualToString:@"1920x1080"] ? 4 : 0)));
        [ctl.resPop selectItemAtIndex:ri];
    }
    if (saved[@"sharpness"]) ctl.sharpSlider.doubleValue = [saved[@"sharpness"] doubleValue];
    if (saved[@"fg"]) ctl.fgCheck.state = (hw.has_mfx_fi && [saved[@"fg"] boolValue]) ? NSControlStateValueOn : NSControlStateValueOff;
    if (saved[@"mip_cap"]) ctl.mipCapCheck.state = [saved[@"mip_cap"] boolValue] ? NSControlStateValueOn : NSControlStateValueOff;
    if (saved[@"retina"]) ctl.retinaCheck.state = [saved[@"retina"] boolValue] ? NSControlStateValueOn : NSControlStateValueOff;
    if (saved[@"f16"]) ctl.f16Check.state = [saved[@"f16"] boolValue] ? NSControlStateValueOn : NSControlStateValueOff;
    ctl.awakeCheck.state = (saved[@"awake"] && ![saved[@"awake"] boolValue]) ? NSControlStateValueOff : NSControlStateValueOn;
    ctl.hudCheck.state = (saved[@"hud"] && [saved[@"hud"] boolValue]) ? NSControlStateValueOn : NSControlStateValueOff;
    ctl.warmCheck.state = (saved[@"warm"] && [saved[@"warm"] boolValue]) ? NSControlStateValueOn : NSControlStateValueOff;
    ctl.cleanCheck.state = (saved[@"clean"] && ![saved[@"clean"] boolValue]) ? NSControlStateValueOff : NSControlStateValueOn;
    ctl.sharpValueLabel.stringValue = [NSString stringWithFormat:@"%.2f", ctl.sharpSlider.doubleValue];
    ctl.suppressPresetSync = 0;

    [ctl refreshHardware:nil];
    [win makeKeyAndOrderFront:nil];
    [NSApp runModalForWindow:win];

    if (!ctl.launchAccepted) return 1;

    NSString *exe = [ctl.exeField.stringValue stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
    const char *be = (ctl.backendPop.indexOfSelectedItem == 1) ? "d3d12" : "metal";
    const char *con = (ctl.consolePop.indexOfSelectedItem == 1) ? "series-x" : "series-s";
    NSArray<NSString *> *presets = @[@"smooth", @"balanced", @"quality", @"thermal", @"custom"];
    NSString *pre = presets[(NSUInteger)MAX(0, ctl.presetPop.indexOfSelectedItem)];
    NSArray<NSString *> *ups = @[@"spatial", @"temporal", @"bilinear"];
    NSString *up = ups[(NSUInteger)MAX(0, ctl.upscalePop.indexOfSelectedItem)];
    NSArray<NSString *> *scs = @[@"1.0", @"1.3", @"1.5", @"1.7", @"2.0"];
    NSString *sc = scs[(NSUInteger)MAX(0, ctl.scalePop.indexOfSelectedItem)];
    NSArray<NSString *> *hzs = @[@"auto", @"30", @"40", @"60", @"120"];
    NSString *hz = hzs[(NSUInteger)MAX(0, ctl.hzPop.indexOfSelectedItem)];
    NSArray<NSString *> *ress = @[@"auto", @"960x540", @"1280x720", @"1600x900", @"1920x1080"];
    NSString *res = ress[(NSUInteger)MAX(0, ctl.resPop.indexOfSelectedItem)];
    double sharp = ctl.sharpSlider.doubleValue;
    int fg = (hw.has_mfx_fi && ctl.fgCheck.state == NSControlStateValueOn) ? 1 : 0;
    int mip_cap = (ctl.mipCapCheck.state == NSControlStateValueOn) ? 1 : 0;
    int retina = (ctl.retinaCheck.state == NSControlStateValueOn) ? 1 : 0;
    int f16 = (ctl.f16Check.state == NSControlStateValueOn) ? 1 : 0;
    int awake = (ctl.awakeCheck.state == NSControlStateValueOn) ? 1 : 0;
    int hud = (ctl.hudCheck.state == NSControlStateValueOn) ? 1 : 0;
    int warm = (ctl.warmCheck.state == NSControlStateValueOn) ? 1 : 0;
    int clean = (ctl.cleanCheck.state == NSControlStateValueOn) ? 1 : 0;

    NSMutableArray<NSString *> *newRecent = [NSMutableArray arrayWithObject:exe];
    for (NSString *r in recent) {
        if (![r isEqualToString:exe] && newRecent.count < 8) [newRecent addObject:r];
    }

    [[NSFileManager defaultManager] createDirectoryAtPath:[cfgPath stringByDeletingLastPathComponent]
                              withIntermediateDirectories:YES attributes:nil error:nil];
    NSDictionary *toSave = @{
        @"exe": exe,
        @"recent": newRecent,
        @"backend": [NSString stringWithUTF8String:be],
        @"console": [NSString stringWithUTF8String:con],
        @"preset": pre,
        @"upscale": up,
        @"scale": sc,
        @"hz": hz,
        @"res": res,
        @"sharpness": @(sharp),
        @"fg": @(fg),
        @"mip_cap": @(mip_cap),
        @"retina": @(retina),
        @"f16": @(f16),
        @"awake": @(awake),
        @"hud": @(hud),
        @"warm": @(warm),
        @"clean": @(clean),
    };
    [toSave writeToFile:cfgPath atomically:YES];

    printf("exe=%s\n", exe.UTF8String);
    printf("backend=%s\n", be);
    printf("console=%s\n", con);
    printf("preset=%s\n", pre.UTF8String);
    printf("upscale=%s\n", up.UTF8String);
    printf("scale=%s\n", sc.UTF8String);
    printf("hz=%s\n", hz.UTF8String);
    printf("res=%s\n", res.UTF8String);
    printf("sharpness=%.2f\n", sharp);
    printf("fg=%d\n", fg);
    printf("mip_cap=%d\n", mip_cap);
    printf("retina=%d\n", retina);
    printf("f16=%d\n", f16);
    printf("awake=%d\n", awake);
    printf("hud=%d\n", hud);
    printf("warm=%d\n", warm);
    printf("clean=%d\n", clean);
    return 0;
}

int main(int argc, char **argv)
{
    @autoreleasepool {
        pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
        const char *mode = (argc >= 2) ? argv[1] : "--doctor";
        if (strcmp(mode, "--exec") == 0 && argc >= 3) {
            execvp(argv[2], &argv[2]);
            perror("macbox-launcher execvp");
            return 127;
        }
        struct hw_info hw = probe_hw();
        if (strcmp(mode, "--doctor") == 0) {
            int as_json = (argc >= 3 && strcmp(argv[2], "--json") == 0);
            print_doctor(&hw, as_json);
            return 0;
        }
        if (strcmp(mode, "--ui") == 0) {
            const char *def_exe = (argc >= 3) ? argv[2] : "";
            return run_ui(hw, def_exe);
        }
        if (strcmp(mode, "--preset-env") == 0 && argc >= 3) {
            return print_preset_env(&hw, argv[2]);
        }
        fprintf(stderr, "Usage: %s [--doctor [--json] | --ui [exe] | --preset-env smooth|balanced|quality|thermal | --exec cmd args...]\n", argv[0]);
        return 2;
    }
}
OBJC
