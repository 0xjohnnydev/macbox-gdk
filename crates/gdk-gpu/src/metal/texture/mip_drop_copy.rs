//! Lazily backs the omitted leading mips when an explicit copy needs them.

use super::{MetalTexture, make_with_leading_mips};
use crate::resource::ResourceDesc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) static ALLOCATED: AtomicU64 = AtomicU64::new(0);

impl MetalTexture {
    pub(crate) fn omitted_copy_backing(&self, desc: &ResourceDesc) -> Option<Arc<Self>> {
        if self.host_mip_base == 0 {
            return None;
        }
        let mut backing = self
            .omitted_copy
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(texture) = backing.as_ref() {
            return Some(Arc::clone(texture));
        }
        // Keep the original tiled layout and materialize just its leading
        // levels. Submitted copy lists keep this backing alive independently
        // of the sampled texture.
        let texture = Arc::new(make_with_leading_mips(
            self.memory,
            desc,
            0,
            Some(self.host_mip_base),
        )?);
        ALLOCATED.fetch_add(1, Ordering::Relaxed);
        *backing = Some(Arc::clone(&texture));
        Some(texture)
    }
}
