//! Arithmetic checks for array and page lengths passed to the runtime.
//! These do not replace the caller's lifetime and mapping requirements.

/// Return the byte count if both the slice and its exclusive end are
/// representable. Zero length touches nothing, even at the last address.
pub(super) fn bytes(start: usize, count: usize, stride: usize) -> Option<usize> {
    let len = count.checked_mul(stride)?;
    if len > isize::MAX as usize {
        return None;
    }
    start.checked_add(len)?;
    Some(len)
}

/// A storage decoder sees only the requested bytes, even if a reusable
/// scratch allocation is larger. Its reported count bounds the later copy.
pub(super) fn fill<E>(
    storage: &mut [u8],
    requested: usize,
    invalid: E,
    decode: impl FnOnce(&mut [u8]) -> Result<usize, E>,
) -> Result<usize, E> {
    let Some(target) = storage.get_mut(..requested) else {
        return Err(invalid);
    };
    let written = decode(target)?;
    if written <= requested {
        Ok(written)
    } else {
        Err(invalid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_and_addresses_are_checked_separately() {
        const PAGE: usize = 64 << 10;
        assert_eq!(bytes(usize::MAX, 0, PAGE), Some(0));
        assert_eq!(bytes(0, usize::MAX / PAGE + 1, PAGE), None);
        assert_eq!(bytes(0, isize::MAX as usize + 1, 1), None);
        assert_eq!(bytes(usize::MAX - PAGE + 1, 1, PAGE), None);
        assert_eq!(bytes(usize::MAX - PAGE, 1, PAGE), Some(PAGE));
        assert_eq!(bytes(2 * PAGE, 3, PAGE), Some(3 * PAGE));
    }

    #[test]
    fn agrees_with_wide_arithmetic_on_boundaries() {
        let last = usize::MAX;
        let mid = isize::MAX as usize;
        for stride in [1, 4, 8, 4096, 65536, 2 << 20] {
            for start in [0, 1, stride, mid, last - stride, last] {
                for count in [0, 1, 2, mid / stride, mid / stride + 1, last / stride, last] {
                    let size = count as u128 * stride as u128;
                    let valid = size <= mid as u128 && start as u128 + size <= last as u128;
                    assert_eq!(bytes(start, count, stride), valid.then_some(size as usize));
                }
            }
        }
    }

    #[test]
    fn a_reused_output_only_exposes_the_requested_prefix() {
        for requested in [0, 1, 15, 4096, 65535, 65536] {
            let mut slot = vec![0x88; 65536 + 32];
            assert_eq!(
                fill(&mut slot, requested, -1, |out| {
                    assert_eq!(out.len(), requested);
                    out.fill(0x41);
                    Ok(requested)
                }),
                Ok(requested)
            );
            assert!(slot[requested..].iter().all(|&b| b == 0x88));
            assert_eq!(
                fill(&mut slot, requested, -1, |_| Ok(requested + 1)),
                Err(-1)
            );
            assert_eq!(
                fill(&mut slot, requested, -1, |_| Ok(requested / 2)),
                Ok(requested / 2)
            );
            assert_eq!(fill(&mut slot, requested, -1, |_| Err(-2)), Err(-2));
        }
        assert_eq!(fill(&mut [0; 7], 8, -1, |_| unreachable!()), Err(-1));
    }
}
