use std::sync::OnceLock;
use std::sync::atomic::AtomicU64;

pub(super) static TRIMMED: AtomicU64 = AtomicU64::new(0);

pub(super) fn configured() -> u32 {
    static DROP: OnceLock<u32> = OnceLock::new();
    *DROP.get_or_init(|| {
        std::env::var("MACBOX_METAL_SAMPLED_MIP_DROP")
            .ok()
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(0)
            .min(2)
    })
}

pub(super) fn select(drop: u32, width: u64, height: u32, mips: u32) -> u32 {
    if width.min(u64::from(height)) < 512 {
        return 0;
    }
    drop.min(mips.saturating_sub(1))
}

/// Interpret a logical sampled range on a texture whose finest levels were
/// omitted. Ranges entirely in the omitted levels sample the finest retained
/// level.
pub(super) fn view(base: u32, level: u32, count: u32) -> (u32, u32) {
    if base == 0 {
        return (level, count);
    }
    let first = level.saturating_sub(base);
    let end = level.saturating_add(count).saturating_sub(base);
    (first, end.saturating_sub(first).max(1))
}

#[cfg(test)]
mod tests {
    use super::{select, view};

    #[test]
    fn only_large_mipped_textures_are_eligible() {
        assert_eq!(select(2, 1024, 512, 10), 2);
        assert_eq!(select(2, 1024, 511, 10), 0);
        assert_eq!(select(2, 1024, 512, 1), 0);
        assert_eq!(select(2, 1024, 512, 2), 1);
    }

    #[test]
    fn trims_or_clamps_view_ranges() {
        assert_eq!(view(2, 0, 10), (0, 8));
        assert_eq!(view(2, 0, 1), (0, 1));
        assert_eq!(view(2, 1, 3), (0, 2));
        assert_eq!(view(2, 4, 3), (2, 3));
        assert_eq!(view(0, 4, 3), (4, 3));
    }
}
