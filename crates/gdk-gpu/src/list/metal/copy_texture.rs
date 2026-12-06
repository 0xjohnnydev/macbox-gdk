use crate::metal::texture::{self, MetalTexture};
use crate::object::This;
use std::sync::Arc;

pub(super) struct CopyTexture {
    pub texture: Arc<MetalTexture>,
    pub level: u32,
    pub host_level: u32,
    pub slice: u32,
    pub format: u32,
    pub omitted: bool,
}

impl CopyTexture {
    pub(super) fn resolve(resource: This, index: u32) -> Option<Self> {
        let (_, desc) = crate::resource::texture_memory(resource)?;
        let texture = texture::texture(resource)?;
        let mips = texture.mips.max(1);
        let layers = if texture.kind == texture::kind::THREE {
            1
        } else {
            texture.depth_or_layers.max(1)
        };
        let (level, slice, plane) = (index % mips, index / mips % layers, index / mips / layers);
        if plane != 0 {
            return None;
        }
        let omitted = texture.host_mip(level).is_none();
        let texture = if omitted {
            texture.omitted_copy_backing(&desc)?
        } else {
            texture
        };
        let host_level = texture.host_mip(level)?;
        Some(Self {
            texture,
            level,
            host_level,
            slice,
            format: desc.format,
            omitted,
        })
    }
}
