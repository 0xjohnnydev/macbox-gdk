//! Spatial color scaling for native Metal applications using the FidelityFX
//! upscaler API. A spatial pass does not accumulate jittered frames.
use super::*;

fn selected_for(gpu: Option<&str>, spatial: Option<&str>) -> bool {
    gpu == Some("metal") && spatial.map(str::trim) != Some("0")
}

pub(super) fn selected() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        selected_for(
            std::env::var("MACBOX_GPU").ok().as_deref(),
            std::env::var("MACBOX_FIDELITYFX_SPATIAL").ok().as_deref(),
        )
    })
}

struct Spatial {
    max_render: [u32; 2],
    max_output: [u32; 2],
}

#[repr(C)]
struct Ratio { header: Header, quality: u32, out: *mut f32 }
#[repr(C)]
struct Resolution { header: Header, width: u32, height: u32, quality: u32, w: *mut u32, h: *mut u32 }
#[repr(C)]
struct Phase { header: Header, render: u32, display: u32, out: *mut i32 }
#[repr(C)]
struct Jitter { header: Header, index: i32, phases: i32, x: *mut f32, y: *mut f32 }

const NAME: &CStr = c"MacBox Metal spatial";
const PROVIDER: u64 = u64::from_le_bytes(*b"MBoxScal");

fn ratio(quality: u32) -> Option<f32> {
    [1.0, 1.5, 1.7, 2.0, 3.0].get(quality as usize).copied()
}

extern "C" fn ffxCreateContext(context: *mut *mut c_void, desc: *mut Header, memory: *const c_void) -> u32 {
    if context.is_null() || desc.is_null() || !memory.is_null() { return PARAMETER; }
    // SAFETY: The caller supplies a writable context slot and a typed descriptor.
    unsafe {
        if (*desc).kind != CREATE_UPSCALE { return NO_PROVIDER; }
        let config = &*desc.cast::<CreateUpscale>();
        if config.max_render.contains(&0) || config.max_output.contains(&0) { return PARAMETER; }
        *context = Box::into_raw(Box::new(Spatial { max_render: config.max_render, max_output: config.max_output })).cast();
    }
    OK
}

extern "C" fn ffxDestroyContext(context: *mut *mut c_void, memory: *const c_void) -> u32 {
    if context.is_null() || !memory.is_null() { return PARAMETER; }
    // SAFETY: The caller owns this context, created by ffxCreateContext.
    unsafe {
        let ptr = context.replace(null_mut());
        if ptr.is_null() { return PARAMETER; }
        drop(Box::from_raw(ptr.cast::<Spatial>()));
    }
    OK
}

extern "C" fn ffxConfigure(_: *mut *mut c_void, _: *mut Header) -> u32 { UNKNOWN_TYPE }

extern "C" fn ffxQuery(_: *mut *mut c_void, desc: *mut Header) -> u32 {
    if desc.is_null() { return PARAMETER; }
    // SAFETY: Each descriptor type defines its layout and writable output slots.
    unsafe {
        match (*desc).kind {
            GET_VERSIONS => {
                let q = &mut *desc.cast::<GetVersions>();
                if q.count.is_null() || q.create_kind != CREATE_UPSCALE { return NO_PROVIDER; }
                let capacity = *q.count;
                *q.count = 1;
                if capacity > 0 {
                    if !q.ids.is_null() { *q.ids = PROVIDER; }
                    if !q.names.is_null() { *q.names = NAME.as_ptr(); }
                }
            }
            GET_PROVIDER_VERSION => {
                let v = &mut *desc.cast::<ProviderVersion>();
                v.id = PROVIDER;
                v.name = NAME.as_ptr();
            }
            0x1_0002 => {
                let q = &*desc.cast::<Ratio>();
                let Some(r) = ratio(q.quality) else { return PARAMETER };
                if q.out.is_null() { return PARAMETER; }
                *q.out = r;
            }
            0x1_0003 => {
                let q = &*desc.cast::<Resolution>();
                let Some(r) = ratio(q.quality) else { return PARAMETER };
                if q.w.is_null() || q.h.is_null() || q.width == 0 || q.height == 0 { return PARAMETER; }
                *q.w = (q.width as f32 / r).max(1.0) as u32;
                *q.h = (q.height as f32 / r).max(1.0) as u32;
            }
            0x1_0004 => {
                let q = &*desc.cast::<Phase>();
                if q.out.is_null() || q.render == 0 || q.display == 0 { return PARAMETER; }
                *q.out = 1;
            }
            0x1_0005 => {
                let q = &*desc.cast::<Jitter>();
                if q.x.is_null() || q.y.is_null() { return PARAMETER; }
                *q.x = 0.0;
                *q.y = 0.0;
            }
            _ => return UNKNOWN_TYPE,
        }
    }
    OK
}

extern "C" fn ffxDispatch(context: *mut *mut c_void, desc: *mut Header) -> u32 {
    if context.is_null() || desc.is_null() { return PARAMETER; }
    // SAFETY: The application passes an active context and a dispatch descriptor.
    unsafe {
        if (*desc).kind != DISPATCH_UPSCALE { return UNKNOWN_TYPE; }
        let Some(ctx) = (*context).cast::<Spatial>().as_ref() else { return PARAMETER };
        let d = &*desc.cast::<DispatchUpscale>();
        let input = [d.rest[4], d.rest[5]];
        let mut output = [d.rest[6], d.rest[7]];
        if output == [0; 2] { output = ctx.max_output; }
        if (0..2).any(|i| input[i] > ctx.max_render[i] || output[i] > ctx.max_output[i]) { return PARAMETER; }
        if !gdk_gpu::external::spatial_upscale(d.list.cast(), d.resources[0].resource.cast(), d.resources[6].resource.cast(), input, output) {
            once!(warn, ?input, ?output, "Metal spatial upscaling rejected the resources");
            return PARAMETER;
        }
        once!(info, ?input, ?output, "Metal spatial upscaling recorded");
    }
    OK
}

pub(super) fn module() -> HleModule {
    HleModule {
        name: "fidelityfx",
        dlls: &["amd_fidelityfx_loader_xbox.dll"],
        exports: vec![hle_export!(ffxConfigure), hle_export!(ffxCreateContext), hle_export!(ffxDestroyContext), hle_export!(ffxDispatch), hle_export!(ffxQuery)],
    }
}

#[cfg(test)]
mod tests {
    use super::selected_for;

    #[test]
    fn metal_spatial_upscaler_defaults_on_for_metal() {
        assert!(selected_for(Some("metal"), None));
        assert!(selected_for(Some("metal"), Some("")));
        assert!(selected_for(Some("metal"), Some("1")));
        assert!(!selected_for(Some("metal"), Some("0")));
        assert!(!selected_for(None, Some("1")));
    }
}
