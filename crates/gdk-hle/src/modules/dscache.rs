//! mac: `MACBOX_DSTORAGE_MEMCACHE=1` (off by default), an in-memory cache
//! of decoded BCPack results for `modules::dstorage`.
//!
//! A title can ask for the same BCPack data from the same file many times
//! in a run. The first request of a key decodes as always and a copy of
//! its result is kept; a later one copies those bytes into its destination
//! instead of reading and decoding its source, through the same
//! destination path as a decode (page windows, write guards and completion
//! are the same).
//!
//! - Only requests that read a file and unpack BCPack (with or without zlib
//!   before it) are looked up. Memory sources, zlib-only and plain requests,
//!   and requests whose read or decode fails are never kept or served.
//! - The key ([`Key`]) is everything that decides the bytes: the file (its
//!   name, size and modification time, read once when the title opened it),
//!   the offset, the source, intermediate and destination sizes, and the
//!   option bits (zlib and the BC format number). The BCPack tables are
//!   fixed for the process. A file changed while the title keeps the same
//!   handle open would be served its old results.
//! - `MACBOX_DSTORAGE_MEMCACHE_MB` (default 1024, clamped to 64..=16384):
//!   the budget, by bytes of results kept, split evenly over [`SHARDS`]
//!   shards; each shard evicts its least recently used results to stay in
//!   its share, and a result larger than a share is not kept.
//! - `MACBOX_DSTORAGE_MEMCACHE_CHECK=1`: a hit is decoded anyway and those
//!   bytes are delivered; a difference from the kept bytes is counted,
//!   logged (warn) and the entry dropped.
//!
//! Off: no file metadata at open, no allocation, one cached load per
//! request. On: one info line a minute with hits, misses, bytes served from
//! the cache and bytes kept.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

/// `MACBOX_DSTORAGE_MEMCACHE_MB` when unset or not a number.
pub(crate) const DEFAULT_MB: u64 = 1024;
/// Independent locks, each with an equal share of the budget.
pub(crate) const SHARDS: usize = 16;

/// Where a request's file came from: its name as the title opened it, its
/// size and modification time then.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct FileId {
    name: Arc<str>,
    size: u64,
    modified: u64,
}

impl FileId {
    pub(crate) fn new(name: &str, size: u64, modified: u64) -> FileId {
        FileId {
            name: name.replace('/', "\\").to_ascii_lowercase().into(),
            size,
            modified,
        }
    }
}

/// What decides a cached result's bytes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    file: FileId,
    offset: u64,
    sizes: [u32; 3],
    options: u64,
}

impl Key {
    /// `sizes`: source, intermediate, destination.
    pub(crate) fn new(file: &FileId, offset: u64, sizes: [u32; 3], options: u64) -> Key {
        Key {
            file: file.clone(),
            offset,
            sizes,
            options,
        }
    }

    /// Its shard: a fixed mix of the offset and the file's size and time.
    fn shard(&self) -> usize {
        let mix = self.offset ^ self.file.size.rotate_left(17) ^ self.file.modified.rotate_left(31);
        (mix.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 60) as usize % SHARDS
    }
}

/// One shard: results by key, with their place in the recency order.
#[derive(Default)]
struct Shard {
    map: HashMap<Key, (Arc<[u8]>, u64)>,
    order: BTreeMap<u64, Key>,
    tick: u64,
    bytes: u64,
}

/// The cache's counters since the start.
#[derive(Default)]
pub(crate) struct Counters {
    pub(crate) hits: AtomicU64,
    pub(crate) misses: AtomicU64,
    pub(crate) hit_bytes: AtomicU64,
    pub(crate) kept: AtomicU64,
    pub(crate) evicted: AtomicU64,
    pub(crate) checked: AtomicU64,
    pub(crate) mismatches: AtomicU64,
}

pub(crate) struct Cache {
    shards: Vec<Mutex<Shard>>,
    share: u64,
    /// `MACBOX_DSTORAGE_MEMCACHE_CHECK`.
    pub(crate) check: AtomicBool,
    pub(crate) counters: Counters,
    resident: AtomicU64,
}

impl Cache {
    pub(crate) fn new(budget: u64, check: bool) -> Cache {
        Cache {
            shards: (0..SHARDS).map(|_| Mutex::new(Shard::default())).collect(),
            share: budget / SHARDS as u64,
            check: AtomicBool::new(check),
            counters: Counters::default(),
            resident: AtomicU64::new(0),
        }
    }

    /// The kept result of `key`, counting a hit or a miss.
    pub(crate) fn get(&self, key: &Key) -> Option<Arc<[u8]>> {
        let mut s = self.shards[key.shard()]
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let s = &mut *s;
        s.tick += 1;
        let tick = s.tick;
        let Some((bytes, at)) = s.map.get_mut(key) else {
            self.counters.misses.fetch_add(1, Relaxed);
            return None;
        };
        let old = std::mem::replace(at, tick);
        let bytes = bytes.clone();
        if let Some(k) = s.order.remove(&old) {
            s.order.insert(tick, k);
        }
        self.counters.hits.fetch_add(1, Relaxed);
        self.counters
            .hit_bytes
            .fetch_add(bytes.len() as u64, Relaxed);
        Some(bytes)
    }

    /// Keeps `bytes` as `key`'s result, evicting the shard's least recently
    /// used results to stay in its share; a result larger than the share is
    /// not kept. Evicted results are freed after the lock is let go.
    pub(crate) fn put(&self, key: Key, bytes: &[u8]) {
        let len = bytes.len() as u64;
        if len == 0 || len > self.share {
            return;
        }
        let bytes: Arc<[u8]> = bytes.into();
        let mut gone = Vec::new();
        {
            let mut s = self.shards[key.shard()]
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let s = &mut *s;
            if s.map.contains_key(&key) {
                return;
            }
            while s.bytes + len > self.share {
                let Some((_, old)) = s.order.pop_first() else {
                    break;
                };
                if let Some((b, _)) = s.map.remove(&old) {
                    s.bytes -= b.len() as u64;
                    self.resident.fetch_sub(b.len() as u64, Relaxed);
                    self.counters.evicted.fetch_add(1, Relaxed);
                    gone.push(b);
                }
            }
            s.tick += 1;
            s.order.insert(s.tick, key.clone());
            s.map.insert(key, (bytes, s.tick));
            s.bytes += len;
        }
        self.resident.fetch_add(len, Relaxed);
        self.counters.kept.fetch_add(1, Relaxed);
        drop(gone);
    }

    /// `MACBOX_DSTORAGE_MEMCACHE_CHECK`: `decoded` (delivered) against the
    /// `kept` result of `key`; a difference is counted, logged and the entry
    /// dropped.
    pub(crate) fn compare(&self, key: &Key, kept: &[u8], decoded: &[u8]) {
        self.counters.checked.fetch_add(1, Relaxed);
        if kept != decoded {
            self.counters.mismatches.fetch_add(1, Relaxed);
            tracing::warn!(
                ?key,
                "dstorage: MACBOX_DSTORAGE_MEMCACHE_CHECK: a kept result differs from its decode; dropped"
            );
            self.drop_key(key);
        }
    }

    /// Drops `key`'s result (a check found it different).
    pub(crate) fn drop_key(&self, key: &Key) {
        let gone = {
            let mut s = self.shards[key.shard()]
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let s = &mut *s;
            let gone = s.map.remove(key);
            if let Some((b, at)) = &gone {
                s.order.remove(at);
                s.bytes -= b.len() as u64;
                self.resident.fetch_sub(b.len() as u64, Relaxed);
            }
            gone
        };
        drop(gone);
    }

    /// Bytes of results kept now.
    pub(crate) fn resident(&self) -> u64 {
        self.resident.load(Relaxed)
    }

    /// The minute's info line, at most once a minute (`now_s`: seconds on
    /// any steady clock).
    pub(crate) fn maybe_log(&self, now_s: u64) {
        static LAST: AtomicU64 = AtomicU64::new(0);
        let last = LAST.load(Relaxed);
        if last == 0 {
            let _ = LAST.compare_exchange(0, now_s.max(1), Relaxed, Relaxed);
            return;
        }
        if now_s < last + 60
            || LAST
                .compare_exchange(last, now_s, Relaxed, Relaxed)
                .is_err()
        {
            return;
        }
        let c = &self.counters;
        let (hits, misses) = (c.hits.load(Relaxed), c.misses.load(Relaxed));
        tracing::info!(
            hits,
            misses,
            hit_rate = format_args!(
                "{:.1}%",
                100.0 * hits as f64 / (hits + misses).max(1) as f64
            ),
            served_mib = c.hit_bytes.load(Relaxed) >> 20,
            kept = c.kept.load(Relaxed),
            evicted = c.evicted.load(Relaxed),
            resident_mib = self.resident() >> 20,
            budget_mib = (self.share * SHARDS as u64) >> 20,
            checked = c.checked.load(Relaxed),
            mismatches = c.mismatches.load(Relaxed),
            "dstorage: MACBOX_DSTORAGE_MEMCACHE since the start"
        );
    }
}

/// The switches, read once: the cache, or `None` when off.
pub(crate) fn cache() -> Option<&'static Cache> {
    #[cfg(test)]
    if let Some(c) = TEST_CACHE.get() {
        return Some(c);
    }
    static CACHE: OnceLock<Option<Cache>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let (on, mb, check) = settings(|name| std::env::var(name).ok());
            on.then(|| {
                tracing::info!(
                    budget_mib = mb,
                    check,
                    "dstorage: MACBOX_DSTORAGE_MEMCACHE=1: decoded BCPack results are kept in memory"
                );
                Cache::new(mb << 20, check)
            })
        })
        .as_ref()
}

/// Tests turn the cache on for the rest of the test process by setting this.
#[cfg(test)]
pub(crate) static TEST_CACHE: OnceLock<Cache> = OnceLock::new();

/// Whether the cache is on (one cached load).
pub(crate) fn on() -> bool {
    cache().is_some()
}

/// The switches from `var`: on, the budget (MiB), the check.
fn settings(var: impl Fn(&str) -> Option<String>) -> (bool, u64, bool) {
    let on = var("MACBOX_DSTORAGE_MEMCACHE").is_some_and(|v| v.trim() == "1");
    let mb = var("MACBOX_DSTORAGE_MEMCACHE_MB")
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_MB)
        .clamp(64, 16384);
    let check = var("MACBOX_DSTORAGE_MEMCACHE_CHECK").is_some_and(|v| v.trim() == "1");
    (on, mb, check)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(offset: u64) -> Key {
        Key::new(
            &FileId::new("D:/Data/a.pak", 1 << 30, 7),
            offset,
            [100, 0, 64],
            4 << 1,
        )
    }

    #[test]
    fn unset_is_off_and_the_budget_is_clamped() {
        let vars = |list: &'static [(&'static str, &'static str)]| {
            move |n: &str| {
                list.iter()
                    .find(|(k, _)| *k == n)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert_eq!(settings(vars(&[])), (false, 1024, false));
        assert_eq!(
            settings(vars(&[("MACBOX_DSTORAGE_MEMCACHE", "0")])),
            (false, 1024, false)
        );
        assert_eq!(
            settings(vars(&[
                ("MACBOX_DSTORAGE_MEMCACHE", "1"),
                ("MACBOX_DSTORAGE_MEMCACHE_MB", "8")
            ])),
            (true, 64, false)
        );
        assert_eq!(
            settings(vars(&[
                ("MACBOX_DSTORAGE_MEMCACHE", "1"),
                ("MACBOX_DSTORAGE_MEMCACHE_MB", "2048"),
                ("MACBOX_DSTORAGE_MEMCACHE_CHECK", "1")
            ])),
            (true, 2048, true)
        );
    }

    #[test]
    fn a_kept_result_is_served_and_counted() {
        let c = Cache::new(64 << 20, false);
        assert!(c.get(&key(0)).is_none());
        c.put(key(0), &[1, 2, 3]);
        assert_eq!(&*c.get(&key(0)).unwrap(), &[1, 2, 3]);
        assert!(c.get(&key(16)).is_none(), "another offset is another key");
        let other_file = Key::new(
            &FileId::new("D:/Data/a.pak", 1 << 30, 8),
            0,
            [100, 0, 64],
            4 << 1,
        );
        assert!(
            c.get(&other_file).is_none(),
            "a file changed since is another key"
        );
        let same_name = Key::new(
            &FileId::new("d:\\data\\A.PAK", 1 << 30, 7),
            0,
            [100, 0, 64],
            4 << 1,
        );
        assert!(
            c.get(&same_name).is_some(),
            "names compare as Windows paths do"
        );
        assert_eq!(c.counters.hits.load(Relaxed), 2);
        assert_eq!(c.counters.misses.load(Relaxed), 3);
        assert_eq!(c.counters.hit_bytes.load(Relaxed), 6);
        assert_eq!(c.resident(), 3);
        let other_options = Key::new(
            &FileId::new("D:/Data/a.pak", 1 << 30, 7),
            0,
            [100, 0, 64],
            1 | 4 << 1,
        );
        assert!(
            c.get(&other_options).is_none(),
            "other option bits are another key"
        );
        let other_sizes = Key::new(
            &FileId::new("D:/Data/a.pak", 1 << 30, 7),
            0,
            [100, 0, 128],
            4 << 1,
        );
        assert!(c.get(&other_sizes).is_none(), "other sizes are another key");
        c.drop_key(&key(0));
        assert!(c.get(&key(0)).is_none());
        assert_eq!(c.resident(), 0);
    }

    #[test]
    fn a_shard_evicts_its_least_recently_used_to_stay_in_its_share() {
        // A share of 1 KiB per shard; keys of one shard only.
        let c = Cache::new(SHARDS as u64 * 1024, false);
        let shard = key(0).shard();
        let same: Vec<Key> = (0..10_000u64)
            .map(|i| key(i * 4096))
            .filter(|k| k.shard() == shard)
            .take(4)
            .collect();
        assert_eq!(same.len(), 4);
        for k in &same[..3] {
            c.put(k.clone(), &[0; 400]);
        }
        // 1200 bytes > 1024: the oldest went when the third came.
        assert!(c.get(&same[0]).is_none());
        // Touch the second, then a fourth evicts the third (now the oldest).
        assert!(c.get(&same[1]).is_some());
        c.put(same[3].clone(), &[0; 400]);
        assert!(c.get(&same[2]).is_none());
        assert!(c.get(&same[1]).is_some());
        assert!(c.get(&same[3]).is_some());
        assert_eq!(c.resident(), 800);
        assert_eq!(c.counters.evicted.load(Relaxed), 2);
        // Larger than a share: never kept.
        c.put(key(1 << 40), &[0; 2000]);
        assert!(c.get(&key(1 << 40)).is_none());
    }
}
