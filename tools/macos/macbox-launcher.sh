#!/bin/sh
# Builds macbox-launcher, a native Apple Silicon Mach-O (arm64) hardware
# profiler, preset selector, and optional Cocoa UI for MacBox on macOS:
#   tools/macos/macbox-launcher.sh OUTPUT
# Uses Cocoa, Metal, MetalFX, and sysctl directly (zero proprietary data).
set -e
out="$1"
[ -n "$out" ] || { echo "usage: $0 OUTPUT" >&2; exit 2; }
mkdir -p "$(dirname "$out")"

/usr/bin/clang -arch arm64 -fobjc-arc -O2 -Wall -Wextra -Werror=implicit-function-declaration -Wno-deprecated-declarations -x objective-c \
    -framework Cocoa -framework Metal -framework MetalFX -framework Foundation \
    -o "$out" - <<'OBJC'
#import <Cocoa/Cocoa.h>
#import <Metal/Metal.h>
#import <MetalFX/MetalFX.h>
#if __has_include(<MetalFX/MTLFXFrameInterpolator.h>)
#import <MetalFX/MTLFXFrameInterpolator.h>
#define MACBOX_LAUNCHER_HAS_FI 1
#else
#define MACBOX_LAUNCHER_HAS_FI 0
#endif
#import <mach/mach.h>
#import <mach/mach_host.h>
#import <pthread/qos.h>
#import <sys/sysctl.h>
#import <stdio.h>
#import <stdlib.h>
#import <string.h>
#import <unistd.h>

struct hw_info {
    uint64_t mem_bytes;
    uint64_t working_set_bytes;
    uint64_t max_buf_bytes;
    uint64_t free_ram_bytes;
    uint32_t p_cores;
    uint32_t e_cores;
    uint32_t total_cores;
    int macos_major;
    int unified_mem;
    int apple_family;
    int has_mfx_fi;
    int has_mfx_temp;
    int has_mfx_spat;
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

static struct hw_info probe_hw(const char *wine_lib_dir)
{
    struct hw_info hw;
    memset(&hw, 0, sizeof(hw));
    hw.mem_bytes = sysctl_u64("hw.memsize");
    hw.p_cores = (uint32_t)sysctl_u64("hw.perflevel0.physicalcpu");
    hw.e_cores = (uint32_t)sysctl_u64("hw.perflevel1.physicalcpu");
    hw.total_cores = (uint32_t)sysctl_u64("hw.ncpu");
    sysctl_str("machdep.cpu.brand_string", hw.cpu_brand, sizeof(hw.cpu_brand));
    hw.free_ram_bytes = host_available_ram();

    NSOperatingSystemVersion osv = [[NSProcessInfo processInfo] operatingSystemVersion];
    hw.macos_major = (int)osv.majorVersion;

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
    if (wine_lib_dir && wine_lib_dir[0]) {
        NSString *plistPath = [NSString stringWithFormat:@"%s/external/D3DMetal.framework/Resources/Info.plist", wine_lib_dir];
        NSDictionary *plist = [NSDictionary dictionaryWithContentsOfFile:plistPath];
        NSString *ver = plist[@"CFBundleShortVersionString"];
        if (ver.length > 0) {
            strlcpy(hw.d3dmetal_ver, ver.UTF8String, sizeof(hw.d3dmetal_ver));
        }
    }
    return hw;
}

static void print_doctor(const struct hw_info *hw)
{
    printf("MacBox Native Apple Silicon Diagnostics\n");
    printf("  Host OS       : macOS %d\n", hw->macos_major);
    printf("  CPU           : %s (%uP + %uE = %u cores)\n",
           hw->cpu_brand[0] ? hw->cpu_brand : "Apple Silicon", hw->p_cores, hw->e_cores, hw->total_cores);
    printf("  GPU           : %s (Apple GPU Family %d, Unified=%s)\n",
           hw->gpu_name, hw->apple_family, hw->unified_mem ? "yes" : "no");
    printf("  Memory        : %.1f GiB physical (%.2f GiB available now), %.2f GiB Metal working set\n",
           hw->mem_bytes / 1073741824.0, hw->free_ram_bytes / 1073741824.0, hw->working_set_bytes / 1073741824.0);
    printf("  MetalFX       : Spatial=%s Temporal=%s FrameInterpolator=%s\n",
           hw->has_mfx_spat ? "yes" : "no", hw->has_mfx_temp ? "yes" : "no", hw->has_mfx_fi ? "yes" : "no");
    printf("  D3DMetal      : %s\n", hw->d3dmetal_ver);
    const char *rec = (hw->mem_bytes > 0 && hw->mem_bytes < (20ull << 30))
        ? "metal + spatial MetalFX + mip cap (smooth/balanced preset)"
        : "metal + temporal MetalFX (quality preset)";
    printf("  Recommended   : %s\n", rec);
}

static int print_preset_env(const struct hw_info *hw, const char *preset)
{
    if (strcmp(preset, "smooth") == 0) {
        printf("MACBOX_FIDELITYFX_METALFX=spatial\n");
        printf("MACBOX_METAL_MIP_CAP=1\n");
        printf("MACBOX_WINDOW_MAX=1280x720\n");
        printf("MACBOX_FIDELITYFX_SCALE=1.5\n");
        if (hw->has_mfx_fi) {
            printf("MACBOX_METALFX_FG=1\n");
        }
        return 0;
    }
    if (strcmp(preset, "balanced") == 0) {
        printf("MACBOX_FIDELITYFX_METALFX=spatial\n");
        printf("MACBOX_METAL_MIP_CAP=1\n");
        printf("MACBOX_WINDOW_MAX=1280x720\n");
        printf("MACBOX_FIDELITYFX_SCALE=1.0\n");
        if (hw->has_mfx_fi) {
            printf("MACBOX_METALFX_FG=1\n");
        }
        return 0;
    }
    if (strcmp(preset, "quality") == 0) {
        printf("MACBOX_FIDELITYFX_METALFX=%s\n", hw->has_mfx_temp ? "temporal" : "spatial");
        printf("MACBOX_METAL_MIP_CAP=0\n");
        printf("MACBOX_FIDELITYFX_SCALE=1.0\n");
        if (hw->has_mfx_fi) {
            printf("MACBOX_METALFX_FG=1\n");
        }
        return 0;
    }
    fprintf(stderr, "macbox-launcher: unknown preset '%s' (expected smooth, balanced, or quality)\n", preset);
    return 2;
}

@interface LauncherPanel : NSObject
@property (nonatomic, strong) NSTextField *exeField;
@property (nonatomic, strong) NSPopUpButton *backendPop;
@property (nonatomic, strong) NSPopUpButton *presetPop;
@property (nonatomic, strong) NSButton *fgCheck;
@property (nonatomic, strong) NSButton *hudCheck;
@property (nonatomic, strong) NSButton *cleanCheck;
@end

@implementation LauncherPanel
- (void)browseExe:(id)sender
{
    (void)sender;
    NSOpenPanel *panel = [NSOpenPanel openPanel];
    panel.canChooseFiles = YES;
    panel.canChooseDirectories = NO;
    panel.allowsMultipleSelection = NO;
    panel.message = @"Select executable (.exe) to launch with MacBox";
    if ([panel runModal] == NSModalResponseOK && panel.URL) {
        self.exeField.stringValue = panel.URL.path;
    }
}
@end

static NSString *state_file_path(void)
{
    NSString *home = NSHomeDirectory();
    return [home stringByAppendingPathComponent:@"Library/Caches/macbox-gdk/launcher-state.plist"];
}

static int run_ui(const struct hw_info *hw, const char *default_exe)
{
    [NSApplication sharedApplication];
    [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
    [NSApp activateIgnoringOtherApps:YES];

    NSString *cfgPath = state_file_path();
    NSDictionary *saved = [NSDictionary dictionaryWithContentsOfFile:cfgPath] ?: @{};
    NSString *initExe = (default_exe && default_exe[0])
        ? [NSString stringWithUTF8String:default_exe]
        : (saved[@"exe"] ?: @"");

    NSAlert *alert = [[NSAlert alloc] init];
    alert.messageText = @"MacBox Native Apple Silicon Launcher";
    alert.informativeText = [NSString stringWithFormat:
        @"GPU: %s (Apple%d) | RAM: %.0f GiB (%.2f GiB Free) | Metal Working Set: %.2f GiB\n"
        @"MetalFX Frame Interpolation: %s | Apple D3DMetal: %s",
        hw->gpu_name, hw->apple_family, hw->mem_bytes / 1073741824.0,
        hw->free_ram_bytes / 1073741824.0, hw->working_set_bytes / 1073741824.0,
        hw->has_mfx_fi ? "Ready" : "Unavailable", hw->d3dmetal_ver];
    [alert addButtonWithTitle:@"Launch"];
    [alert addButtonWithTitle:@"Cancel"];

    NSView *acc = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 500, 178)];
    LauncherPanel *lp = [LauncherPanel new];

    NSTextField *exeLbl = [NSTextField labelWithString:@"Executable:"];
    exeLbl.frame = NSMakeRect(0, 146, 95, 22);
    [acc addSubview:exeLbl];

    lp.exeField = [[NSTextField alloc] initWithFrame:NSMakeRect(100, 145, 315, 24)];
    lp.exeField.stringValue = initExe;
    [acc addSubview:lp.exeField];

    NSButton *browseBtn = [NSButton buttonWithTitle:@"Browse..." target:lp action:@selector(browseExe:)];
    browseBtn.frame = NSMakeRect(420, 142, 80, 28);
    [acc addSubview:browseBtn];

    NSTextField *beLbl = [NSTextField labelWithString:@"Backend:"];
    beLbl.frame = NSMakeRect(0, 110, 95, 22);
    [acc addSubview:beLbl];

    lp.backendPop = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(100, 108, 395, 26) pullsDown:NO];
    [lp.backendPop addItemsWithTitles:@[
        @"Native Metal + MetalFX (Recommended)",
        @"Apple Game Porting Toolkit D3DMetal (d3d12)"
    ]];
    NSInteger beIdx = [saved[@"backend"] isEqualToString:@"d3d12"] ? 1 : 0;
    [lp.backendPop selectItemAtIndex:beIdx];
    [acc addSubview:lp.backendPop];

    NSTextField *preLbl = [NSTextField labelWithString:@"Preset:"];
    preLbl.frame = NSMakeRect(0, 74, 95, 22);
    [acc addSubview:preLbl];

    lp.presetPop = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(100, 72, 395, 26) pullsDown:NO];
    [lp.presetPop addItemsWithTitles:@[
        @"Smooth (720p + Spatial MetalFX 1.5x + Mip Cap)",
        @"Balanced (720p + Spatial MetalFX + Mip Cap)",
        @"Quality (Native Res + Temporal MetalFX)"
    ]];
    NSString *defaultPreset = (hw->mem_bytes > 0 && hw->mem_bytes < (20ull << 30)) ? @"balanced" : @"quality";
    NSString *sp = saved[@"preset"] ?: defaultPreset;
    NSInteger pIdx = [sp isEqualToString:@"quality"] ? 2 : ([sp isEqualToString:@"balanced"] ? 1 : 0);
    [lp.presetPop selectItemAtIndex:pIdx];
    [acc addSubview:lp.presetPop];

    lp.fgCheck = [NSButton checkboxWithTitle:@"Enable MetalFX Frame Interpolation (MACBOX_METALFX_FG)" target:nil action:nil];
    lp.fgCheck.frame = NSMakeRect(100, 42, 395, 22);
    BOOL defaultFg = hw->has_mfx_fi ? YES : NO;
    lp.fgCheck.state = (saved[@"fg"] ? [saved[@"fg"] boolValue] : defaultFg) ? NSControlStateValueOn : NSControlStateValueOff;
    lp.fgCheck.enabled = hw->has_mfx_fi ? YES : NO;
    [acc addSubview:lp.fgCheck];

    lp.hudCheck = [NSButton checkboxWithTitle:@"Show Live FPS / Memory HUD Overlay" target:nil action:nil];
    lp.hudCheck.frame = NSMakeRect(100, 20, 260, 22);
    lp.hudCheck.state = (saved[@"hud"] && [saved[@"hud"] boolValue]) ? NSControlStateValueOn : NSControlStateValueOff;
    [acc addSubview:lp.hudCheck];

    lp.cleanCheck = [NSButton checkboxWithTitle:@"Purge stale Wine before launch" target:nil action:nil];
    lp.cleanCheck.frame = NSMakeRect(100, 0, 260, 22);
    lp.cleanCheck.state = NSControlStateValueOn;
    [acc addSubview:lp.cleanCheck];

    alert.accessoryView = acc;
    NSModalResponse resp = [alert runModal];
    if (resp != NSAlertFirstButtonReturn) return 1;

    NSString *exe = [lp.exeField.stringValue stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
    if (exe.length == 0) return 1;

    const char *be = (lp.backendPop.indexOfSelectedItem == 1) ? "d3d12" : "metal";
    NSInteger pi = lp.presetPop.indexOfSelectedItem;
    const char *pre = (pi == 2) ? "quality" : (pi == 1 ? "balanced" : "smooth");
    int fg = (hw->has_mfx_fi && lp.fgCheck.state == NSControlStateValueOn) ? 1 : 0;
    int hud = (lp.hudCheck.state == NSControlStateValueOn) ? 1 : 0;
    int clean = (lp.cleanCheck.state == NSControlStateValueOn) ? 1 : 0;

    [[NSFileManager defaultManager] createDirectoryAtPath:[cfgPath stringByDeletingLastPathComponent]
                              withIntermediateDirectories:YES attributes:nil error:nil];
    NSDictionary *toSave = @{
        @"exe": exe,
        @"backend": [NSString stringWithUTF8String:be],
        @"preset": [NSString stringWithUTF8String:pre],
        @"fg": @(fg),
        @"hud": @(hud),
    };
    [toSave writeToFile:cfgPath atomically:YES];

    printf("exe=%s\n", exe.UTF8String);
    printf("backend=%s\n", be);
    printf("preset=%s\n", pre);
    printf("fg=%d\n", fg);
    printf("hud=%d\n", hud);
    printf("clean=%d\n", clean);
    return 0;
}

int main(int argc, char **argv)
{
    @autoreleasepool {
        pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
        const char *wine_lib = getenv("MACBOX_WINE_LIB") ?: "";
        struct hw_info hw = probe_hw(wine_lib);

        const char *mode = (argc >= 2) ? argv[1] : "--doctor";
        if (strcmp(mode, "--doctor") == 0) {
            print_doctor(&hw);
            return 0;
        }
        if (strcmp(mode, "--ui") == 0) {
            const char *def_exe = (argc >= 3) ? argv[2] : "";
            return run_ui(&hw, def_exe);
        }
        if (strcmp(mode, "--preset-env") == 0 && argc >= 3) {
            return print_preset_env(&hw, argv[2]);
        }
        if (strcmp(mode, "--exec") == 0 && argc >= 3) {
            execvp(argv[2], &argv[2]);
            perror("macbox-launcher execvp");
            return 127;
        }
        fprintf(stderr, "Usage: %s [--doctor | --ui [exe] | --preset-env smooth|balanced|quality | --exec cmd args...]\n", argv[0]);
        return 2;
    }
}
OBJC
