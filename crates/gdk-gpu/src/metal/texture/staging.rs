//! Buffers retained until the GPU has consumed a texture upload.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
};

use crate::metal::Handle;

/// Standard chunks are suballocated from Metal's shared buffer heaps
/// (`make_buffer`), avoiding per-upload `VirtualAlloc` /
/// `newBufferWithBytesNoCopy` / residency-set churn.
const CHUNK_MIB: usize = 8;
const CHUNK_BYTES: usize = CHUNK_MIB << 20;
/// Idle 8 MiB chunks kept by default (256 MiB across parallel detile
/// workers); `MACBOX_METAL_STAGING_CACHE_MIB` lowers it.
const DEFAULT_IDLE_CHUNKS: usize = 32;
/// [`stage`]'s chunks: late entries take a few KiB a submission, and an
/// 8 MiB chunk each emptied the pool into new shared heaps.
const SMALL_CHUNK_BYTES: usize = 64 << 10;
const MAX_POOLED_SMALL: usize = 256;

fn idle_chunk_limit(value: Option<&str>) -> usize {
    value
        .and_then(|value| value.parse::<usize>().ok())
        .map_or(DEFAULT_IDLE_CHUNKS, |mib| {
            (mib / CHUNK_MIB).min(DEFAULT_IDLE_CHUNKS)
        })
}

fn cache_limit() -> usize {
    static LIMIT: OnceLock<usize> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        idle_chunk_limit(
            std::env::var("MACBOX_METAL_STAGING_CACHE_MIB")
                .ok()
                .as_deref(),
        )
    })
}

struct RawChunk {
    at: *mut u8,
    len: usize,
    handle: Handle,
    /// True if `at` came from `VirtualAlloc` (must be freed on drop); false
    /// when backed by `m.make_buffer` (owned by the Metal buffer).
    virtual_alloc: bool,
}

// SAFETY: plain memory of ours and a retained Metal buffer.
unsafe impl Send for RawChunk {}
// SAFETY: as above.
unsafe impl Sync for RawChunk {}

static FREE_CHUNKS: Mutex<Vec<RawChunk>> = Mutex::new(Vec::new());
static FREE_SMALL: Mutex<Vec<RawChunk>> = Mutex::new(Vec::new());
static REUSES: AtomicU64 = AtomicU64::new(0);
static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

/// The free pool chunks of `len` bytes return to, and its size limit.
fn pool(len: usize) -> Option<(&'static Mutex<Vec<RawChunk>>, usize)> {
    match len {
        CHUNK_BYTES => Some((&FREE_CHUNKS, cache_limit())),
        SMALL_CHUNK_BYTES => Some((&FREE_SMALL, MAX_POOLED_SMALL)),
        _ => None,
    }
}

/// Keeps `raw` in `pool` if it is a standard chunk and the pool is under
/// `limit`; otherwise hands it back to be freed.
fn cache_chunk(pool: &mut Vec<RawChunk>, limit: usize, raw: RawChunk) -> Option<RawChunk> {
    if raw.len == CHUNK_BYTES && pool.len() < limit {
        pool.push(raw);
        None
    } else {
        Some(raw)
    }
}

pub(super) fn stats() -> String {
    let idle_mib = FREE_CHUNKS.lock().unwrap_or_else(|e| e.into_inner()).len() * CHUNK_MIB;
    let limit_mib = cache_limit() * CHUNK_MIB;
    let reused = REUSES.swap(0, Ordering::Relaxed);
    let allocated = ALLOCATIONS.swap(0, Ordering::Relaxed);
    format!("staging_idle={idle_mib}/{limit_mib}MiB staging_reuse={reused} staging_new={allocated}")
}

fn count(counter: &AtomicU64) {
    if crate::metal::queue::stats_timing_on() {
        counter.fetch_add(1, Ordering::Relaxed);
    }
}

struct StagingChunk {
    raw: Option<RawChunk>,
}

impl StagingChunk {
    fn acquire(min_bytes: usize) -> Option<Self> {
        Self::sized(if min_bytes <= CHUNK_BYTES {
            CHUNK_BYTES
        } else {
            min_bytes.next_multiple_of(1 << 16)
        })
    }

    fn sized(size: usize) -> Option<Self> {
        if let Some((free, limit)) = pool(size)
            && limit > 0
            && let Some(raw) = free.lock().unwrap_or_else(|e| e.into_inner()).pop()
        {
            if size == CHUNK_BYTES {
                count(&REUSES);
            }
            return Some(Self { raw: Some(raw) });
        }
        let m = crate::metal::metal()?;
        if let Some(b) = m.new_buffer_unzeroed(size) {
            if size >= CHUNK_BYTES {
                count(&ALLOCATIONS);
            }
            return Some(Self {
                raw: Some(RawChunk {
                    at: b.cpu as *mut u8,
                    len: size,
                    handle: b.handle,
                    virtual_alloc: false,
                }),
            });
        }
        // SAFETY: fallback allocation of ours.
        let at = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                size,
                MEM_RESERVE | MEM_COMMIT,
                PAGE_READWRITE,
            )
        }
        .cast::<u8>();
        if at.is_null() {
            return None;
        }
        let Some(w) = m.wrap(at, size) else {
            // SAFETY: ours, unused.
            unsafe { VirtualFree(at.cast(), 0, MEM_RELEASE) };
            return None;
        };
        if size >= CHUNK_BYTES {
            count(&ALLOCATIONS);
        }
        Some(Self {
            raw: Some(RawChunk {
                at,
                len: size,
                handle: w.handle,
                virtual_alloc: true,
            }),
        })
    }

    fn raw(&self) -> &RawChunk {
        self.raw.as_ref().expect("live staging chunk")
    }
}

impl Drop for StagingChunk {
    fn drop(&mut self) {
        let Some(mut raw) = self.raw.take() else {
            return;
        };
        if raw.len == CHUNK_BYTES {
            let limit = cache_limit();
            if limit > 0 {
                let mut pool = FREE_CHUNKS.lock().unwrap_or_else(|e| e.into_inner());
                let Some(rejected) = cache_chunk(&mut pool, limit, raw) else {
                    return;
                };
                raw = rejected;
            }
        } else if let Some((free, max)) = pool(raw.len) {
            let mut pool = free.lock().unwrap_or_else(|e| e.into_inner());
            if pool.len() < max {
                pool.push(raw);
                return;
            }
        }
        if let Some(m) = crate::metal::metal() {
            m.release(raw.handle);
        }
        if raw.virtual_alloc {
            // SAFETY: ours, no longer read by the GPU.
            unsafe { VirtualFree(raw.at.cast(), 0, MEM_RELEASE) };
        }
    }
}

#[derive(Default)]
pub(super) struct StagingBatch {
    done: Vec<StagingChunk>,
    current: Option<(StagingChunk, usize)>,
}

impl StagingBatch {
    pub(super) fn alloc(&mut self, bytes: usize) -> Option<(Handle, u64, *mut u8, usize)> {
        let aligned = bytes.next_multiple_of(256).max(256);
        let need_new = match &self.current {
            Some((chunk, used)) => used
                .checked_add(aligned)
                .is_none_or(|end| end > chunk.raw().len),
            None => true,
        };
        if need_new {
            if let Some((old, _)) = self.current.take() {
                self.done.push(old);
            }
            let chunk = StagingChunk::acquire(aligned)?;
            self.current = Some((chunk, 0));
        }
        let (chunk, used) = self.current.as_mut()?;
        let offset = *used;
        *used += aligned;
        let raw = chunk.raw();
        // SAFETY: `offset + bytes <= offset + aligned <= raw.len`.
        let ptr = unsafe { raw.at.add(offset) };
        Some((raw.handle, offset as u64, ptr, offset))
    }

    pub(super) fn rewind(&mut self, prev_used: usize) {
        if let Some((_, used)) = self.current.as_mut() {
            *used = prev_used;
        }
    }

    pub(super) fn finish(mut self) -> Option<Staging> {
        if let Some((chunk, used)) = self.current.take() {
            if used > 0 {
                self.done.push(chunk);
            }
        }
        (!self.done.is_empty()).then_some(Staging {
            _chunks: self.done,
            _late: None,
        })
    }
}

/// Staging memory of ours holding detiled texels, wrapped for the GPU;
/// returned to the pool (or freed) when dropped, which must come after the
/// GPU copied from it.
pub(crate) struct Staging {
    _chunks: Vec<StagingChunk>,
    _late: Option<crate::descriptor::metal::Published>,
}

// SAFETY: plain memory of ours and retained Metal buffers.
unsafe impl Send for Staging {}
// SAFETY: as above.
unsafe impl Sync for Staging {}

/// `bytes` of staging memory for the GPU to read from.
pub(crate) fn stage(bytes: usize) -> Option<(Handle, *mut u8, Staging)> {
    let chunk = StagingChunk::sized(bytes.max(1).next_multiple_of(SMALL_CHUNK_BYTES))?;
    let raw = chunk.raw();
    Some((
        raw.handle,
        raw.at,
        Staging {
            _chunks: vec![chunk],
            _late: None,
        },
    ))
}

impl Staging {
    /// Keeps `late` until the GPU ran what reads this memory.
    pub(crate) fn keep(&mut self, late: crate::descriptor::metal::Published) {
        self._late = Some(late);
    }
}

#[cfg(test)]
mod tests;
