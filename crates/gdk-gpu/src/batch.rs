//! The clamps of many indirect executions in one dispatch
//! (`crate::indirect`, "batches"; from 64bitMango 131721b7): the table the
//! batch's program reads, and which clamps one table can hold. Plain std,
//! so its tests run everywhere; with them, a model of the clamp's program
//! and of the batch's, which the host GPU's results are compared with
//! where there is one.

// Used by `crate::indirect`, which is only built for Windows.
#![cfg_attr(not(windows), allow(dead_code))]

/// Words of a clamp in a batch's table (the program's `ENTRY`).
pub(crate) const ENTRY: usize = 10;
/// Buffers a batch's clamps read their records and counts from.
pub(crate) const SOURCES: usize = 4;

/// One clamp of a batch: what one dispatch of the clamp would be given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) kind: u32,
    pub(crate) stride: u32,
    pub(crate) records: u32,
    /// Bit 0: the records run under a count.
    pub(crate) flags: u32,
    /// The source buffer (of [`SOURCES`]) and byte offset of the records,
    /// and of the count.
    pub(crate) from: (u32, u32),
    pub(crate) count: (u32, u32),
    /// The byte offset of the clamped records in the destination.
    pub(crate) to: u32,
}

impl Entry {
    /// Its words in the table.
    pub(crate) fn words(&self) -> [u32; ENTRY] {
        [
            self.kind,
            self.stride,
            self.records,
            self.flags,
            self.from.0,
            self.from.1,
            self.count.0,
            self.count.1,
            self.to,
            0,
        ]
    }
}

/// Where `address` lies in the buffer that starts at `base`, as a batch's
/// program reads it: a byte offset of whole words that fits 32 bits. `None`
/// for any other: that clamp is recorded alone.
pub(crate) fn offset(base: u64, address: u64) -> Option<u32> {
    let offset = u32::try_from(address.checked_sub(base)?).ok()?;
    offset.is_multiple_of(4).then_some(offset)
}

/// The clamps of one batch, in the order they are walked (the order their
/// executions were recorded in), and the start of each buffer they read.
#[derive(Default, Debug)]
pub(crate) struct Table {
    pub(crate) entries: Vec<Entry>,
    pub(crate) sources: Vec<u64>,
}

impl Table {
    /// Adds the clamp of `records` records of `kind`, `stride` bytes apart
    /// at `from` (the start of their buffer and their offset in it), under
    /// the count at `count` if any, into the destination at `to`. False,
    /// with nothing added, if its buffers would be more than a batch
    /// reads: the caller records this batch and starts another.
    pub(crate) fn add(
        &mut self,
        (kind, stride, records): (u32, u32, u32),
        from: (u64, u32),
        count: Option<(u64, u32)>,
        to: u32,
    ) -> bool {
        let mut sources = self.sources.clone();
        for base in [Some(from.0), count.map(|c| c.0)].into_iter().flatten() {
            if !sources.contains(&base) {
                sources.push(base);
            }
        }
        if sources.len() > SOURCES {
            return false;
        }
        self.sources = sources;
        let slot = |base: u64| self.sources.iter().position(|s| *s == base).unwrap_or(0) as u32;
        let from = (slot(from.0), from.1);
        self.entries.push(Entry {
            kind,
            stride,
            records,
            flags: u32::from(count.is_some()),
            from,
            // Not read without a count; a place that can be.
            count: count.map_or(from, |(base, at)| (slot(base), at)),
            to,
        });
        true
    }

    /// The table as the program reads it.
    pub(crate) fn words(&self) -> Vec<u32> {
        self.entries.iter().flat_map(Entry::words).collect()
    }

    /// The buffers bound for the program, the unused ones as the first
    /// (a root view has to be set). `None` for an empty table.
    pub(crate) fn bound(&self) -> Option<[u64; SOURCES]> {
        let mut bound = [*self.sources.first()?; SOURCES];
        bound[..self.sources.len()].copy_from_slice(&self.sources);
        Some(bound)
    }
}

/// `D3D12_BARRIER_GROUP` parsing, elision, and Metal scope planning for
/// `list::metal::barrier_groups` (plain `std` so tests run everywhere).
pub(crate) mod barrier_groups {
    pub(crate) const GROUP_GLOBAL: u32 = 0;
    pub(crate) const GROUP_TEXTURE: u32 = 1;
    pub(crate) const GROUP_BUFFER: u32 = 2;

    pub(crate) const MOST_GROUPS: u32 = 256;
    pub(crate) const MOST_RECORDS: u32 = 1024;

    pub(crate) const SYNC_NONE: u32 = 0;
    pub(crate) const SYNC_ALL: u32 = 0x1;
    pub(crate) const SYNC_EXECUTE_INDIRECT: u32 = 0x800;
    pub(crate) const SYNC_SPLIT: u32 = 0x8000_0000;

    pub(crate) const ACCESS_COMMON: u32 = 0;
    pub(crate) const ACCESS_INDIRECT_ARGUMENT: u32 = 0x200;
    pub(crate) const ACCESS_NO_ACCESS: u32 = 0x8000_0000;
    pub(crate) const ACCESS_READ_ONLY: u32 =
        0x1 | 0x2 | 0x4 | 0x40 | 0x80 | 0x200 | 0x800 | 0x2000 | 0x4000 | 0x1_0000;

    pub(crate) const LAYOUT_UNDEFINED: u32 = u32::MAX;
    pub(crate) const LAYOUT_UNORDERED_ACCESS: u32 = 3;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(crate) struct Group {
        pub(crate) kind: u32,
        pub(crate) count: u32,
        pub(crate) records: *const u8,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(crate) struct GlobalRecord {
        pub(crate) sync: [u32; 2],
        pub(crate) access: [u32; 2],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(crate) struct BufferRecord {
        pub(crate) sync: [u32; 2],
        pub(crate) access: [u32; 2],
        pub(crate) resource: usize,
        pub(crate) offset: u64,
        pub(crate) size: u64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(crate) struct TextureRecord {
        pub(crate) sync: [u32; 2],
        pub(crate) access: [u32; 2],
        pub(crate) layout: [u32; 2],
        pub(crate) resource: usize,
        pub(crate) sub: [u32; 6],
        pub(crate) flags: u32,
        pub(crate) _pad: u32,
    }

    const _: () = assert!(size_of::<Group>() == 16);
    const _: () = assert!(size_of::<GlobalRecord>() == 16);
    const _: () = assert!(size_of::<BufferRecord>() == 40);
    const _: () = assert!(size_of::<TextureRecord>() == 64);

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) struct BarrierPlan {
        pub(crate) need_barrier: bool,
        pub(crate) global_barrier: bool,
        pub(crate) any_buffer: bool,
        pub(crate) any_texture: bool,
        pub(crate) orders_indirect: bool,
    }

    #[inline]
    pub(crate) fn pure_read(access: u32) -> bool {
        access != 0 && (access & !ACCESS_READ_ONLY) == 0
    }

    #[inline]
    pub(crate) fn is_read_only_layout(layout: u32) -> bool {
        matches!(layout, 1 | 5 | 6 | 7 | 9 | 11 | 19 | 21 | 22)
    }

    #[inline]
    pub(crate) fn tex_read(layout: u32, access: u32) -> bool {
        layout != LAYOUT_UNDEFINED
            && (pure_read(access) || (access == ACCESS_COMMON && is_read_only_layout(layout)))
    }

    #[inline]
    pub(crate) fn orders_indirect(sync_after: u32, access_after: u32) -> bool {
        (sync_after & (SYNC_ALL | SYNC_EXECUTE_INDIRECT) != 0)
            && (access_after == ACCESS_COMMON || (access_after & ACCESS_INDIRECT_ARGUMENT) != 0)
    }

    #[inline]
    fn elide_common(sync: [u32; 2], access: [u32; 2]) -> bool {
        sync[0] == SYNC_NONE
            || sync[1] == SYNC_NONE
            || sync[1] == SYNC_SPLIT
            || access[0] == ACCESS_NO_ACCESS
            || access[1] == ACCESS_NO_ACCESS
    }

    pub(crate) fn analyze<T>(
        count: u32,
        groups: *const u8,
        touched: &mut Vec<usize>,
        mut depth_twin_tex: impl FnMut(usize) -> Option<T>,
        syncs: &mut Vec<(T, bool)>,
    ) -> BarrierPlan {
        touched.clear();
        syncs.clear();
        let mut plan = BarrierPlan::default();
        if count == 0 {
            return plan;
        }
        if groups.is_null() || count > MOST_GROUPS {
            plan.need_barrier = true;
            plan.global_barrier = true;
            plan.any_buffer = true;
            plan.any_texture = true;
            plan.orders_indirect = true;
            return plan;
        }
        // SAFETY: the caller passes `count` `D3D12_BARRIER_GROUP` entries.
        let slice = unsafe { std::slice::from_raw_parts(groups.cast::<Group>(), count as usize) };
        for g in slice {
            if g.count == 0 {
                continue;
            }
            if g.records.is_null() || g.count > MOST_RECORDS {
                plan.need_barrier = true;
                plan.global_barrier = true;
                plan.any_buffer = true;
                plan.any_texture = true;
                plan.orders_indirect = true;
                break;
            }
            match g.kind {
                GROUP_GLOBAL => {
                    // SAFETY: `g.records` holds `g.count` `GlobalRecord` entries.
                    let recs = unsafe {
                        std::slice::from_raw_parts(g.records.cast::<GlobalRecord>(), g.count as usize)
                    };
                    for r in recs {
                        if elide_common(r.sync, r.access)
                            || (pure_read(r.access[0]) && pure_read(r.access[1]))
                        {
                            continue;
                        }
                        plan.need_barrier = true;
                        plan.global_barrier = true;
                        plan.any_buffer = true;
                        plan.any_texture = true;
                        plan.orders_indirect |= orders_indirect(r.sync[1], r.access[1]);
                    }
                }
                GROUP_BUFFER => {
                    // SAFETY: `g.records` holds `g.count` `BufferRecord` entries.
                    let recs = unsafe {
                        std::slice::from_raw_parts(g.records.cast::<BufferRecord>(), g.count as usize)
                    };
                    for r in recs {
                        if elide_common(r.sync, r.access)
                            || (pure_read(r.access[0]) && pure_read(r.access[1]))
                        {
                            continue;
                        }
                        plan.need_barrier = true;
                        plan.any_buffer = true;
                        // Typed buffer views on Metal are `id<MTLTexture>`, so buffer barriers also flush textures.
                        plan.any_texture = true;
                        plan.orders_indirect |= orders_indirect(r.sync[1], r.access[1]);
                        if r.resource == 0 {
                            plan.global_barrier = true;
                        }
                    }
                }
                GROUP_TEXTURE => {
                    // SAFETY: `g.records` holds `g.count` `TextureRecord` entries.
                    let recs = unsafe {
                        std::slice::from_raw_parts(g.records.cast::<TextureRecord>(), g.count as usize)
                    };
                    for r in recs {
                        if r.resource != 0
                            && let Some(t) = depth_twin_tex(r.resource)
                        {
                            let [from, to] = r.layout;
                            if to == LAYOUT_UNORDERED_ACCESS
                                && !matches!(from, LAYOUT_UNORDERED_ACCESS | LAYOUT_UNDEFINED)
                            {
                                syncs.push((t, false));
                                plan.need_barrier = true;
                                plan.global_barrier = true;
                                plan.any_buffer = true;
                                plan.any_texture = true;
                                plan.orders_indirect |= orders_indirect(r.sync[1], r.access[1]);
                            } else if from == LAYOUT_UNORDERED_ACCESS
                                && !matches!(to, LAYOUT_UNORDERED_ACCESS | LAYOUT_UNDEFINED)
                            {
                                syncs.push((t, true));
                                plan.need_barrier = true;
                                plan.global_barrier = true;
                                plan.any_buffer = true;
                                plan.any_texture = true;
                                plan.orders_indirect |= orders_indirect(r.sync[1], r.access[1]);
                            }
                        }
                        if elide_common(r.sync, r.access)
                            || (tex_read(r.layout[0], r.access[0])
                                && tex_read(r.layout[1], r.access[1]))
                        {
                            continue;
                        }
                        plan.need_barrier = true;
                        plan.any_texture = true;
                        if r.resource == 0 {
                            plan.global_barrier = true;
                        } else {
                            touched.push(r.resource);
                        }
                    }
                }
                _ => {
                    plan.need_barrier = true;
                    plan.global_barrier = true;
                    plan.any_buffer = true;
                    plan.any_texture = true;
                    plan.orders_indirect = true;
                }
            }
        }
        plan
    }
}

/// A model of the clamp's programs, word for word what
/// `indirect::WORDS_SOURCE` and `indirect::BATCH_SOURCE` do to memory, for
/// tests: buffers are words, offsets are in bytes as the programs take them.
#[cfg(test)]
pub(crate) mod model {
    use super::{ENTRY, SOURCES};

    pub(crate) const BUDGET: u32 = 1 << 27;
    const GROUPS: u32 = 1 << 20;

    /// The programs' `clamped`: the record at byte `at` of `src` clamped
    /// into `dest` at byte `put`; its cost.
    fn clamped(kind: u32, widest: u32, src: &[u32], at: u32, dest: &mut [u32], put: u32) -> u32 {
        let w = |i: u32| src[(at / 4 + i) as usize];
        let put = (put / 4) as usize;
        if kind <= 1 {
            let count = w(0).min(1 << 24);
            let instances = w(1).min((1 << 26) / count.max(1));
            dest[put] = count;
            dest[put + 1] = instances;
            for i in 2..if kind == 1 { 5 } else { 4 } {
                dest[put + i] = w(i as u32);
            }
            count.wrapping_mul(instances)
        } else if kind == 2 {
            let mut g = [if w(0) <= widest { w(0) } else { 65_535 }, w(1).min(65_535), w(2).min(65_535)];
            if (g[1] != 0 && g[0] > GROUPS / g[1]) || (g[2] != 0 && g[0].wrapping_mul(g[1]) > GROUPS / g[2]) {
                g = [0; 3];
            }
            dest[put..put + 3].copy_from_slice(&g);
            g[0].wrapping_mul(g[1]).wrapping_mul(g[2]).wrapping_mul(64)
        } else {
            let g = [w(0).min(65_535), w(1).min(1), w(2).min(1)];
            dest[put..put + 3].copy_from_slice(&g);
            g[0] * g[1] * g[2] * 128
        }
    }

    /// The walk both programs make over one clamp's records, charging
    /// `left`.
    #[allow(clippy::too_many_arguments)]
    fn walk(
        left: &mut u32,
        (kind, stride, walked): (u32, u32, u32),
        widest: u32,
        src: &[u32],
        from: u32,
        dest: &mut [u32],
        to: u32,
    ) {
        for record in 0..walked {
            let (at, put) = (from + record * stride, to + record * stride);
            let cost = clamped(kind, widest, src, at, dest, put);
            if cost > *left {
                // The first record that does not fit takes what is left.
                dest[(put / 4) as usize] = 0;
                *left = 0;
            } else {
                *left -= cost;
            }
        }
    }

    /// One dispatch of the clamp alone: `records` records of `kind`,
    /// `stride` bytes apart at byte `from` of `src`, under `count` if any,
    /// into `dest` at byte `to`, charging the budget word `spent`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn alone(
        spent: &mut u32,
        (kind, stride, records): (u32, u32, u32),
        widest: u32,
        src: &[u32],
        from: u32,
        count: Option<u32>,
        dest: &mut [u32],
        to: u32,
    ) {
        let mut left = BUDGET - (*spent).min(BUDGET);
        let walked = count.map_or(records, |c| records.min(c));
        walk(&mut left, (kind, stride, walked), widest, src, from, dest, to);
        *spent = BUDGET - left;
    }

    /// One dispatch of the batch's program over the first `entries` clamps
    /// of `table`, reading `sources`.
    pub(crate) fn batch(
        spent: &mut u32,
        table: &[u32],
        entries: u32,
        widest: u32,
        sources: [&[u32]; SOURCES],
        dest: &mut [u32],
    ) {
        let mut left = BUDGET - (*spent).min(BUDGET);
        for e in table.chunks(ENTRY).take(entries as usize) {
            let (kind, stride, records, flags) = (e[0], e[1], e[2], e[3]);
            let mut walked = records;
            if flags & 1 != 0 {
                walked = records.min(sources[e[6] as usize][(e[7] / 4) as usize]);
            }
            walk(&mut left, (kind, stride, walked), widest, sources[e[4] as usize], e[5], dest, e[8]);
        }
        *spent = BUDGET - left;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::model::{self, BUDGET};
    use super::{SOURCES, Table, offset};

    /// One indirect execution's clamp, for the tests here and those on the
    /// host GPU: `words` are its records (`stride` bytes each), which lie in
    /// buffer `source`; its count, if any, lies in buffer `counter`.
    #[derive(Clone, Debug)]
    pub(crate) struct Spec {
        pub(crate) kind: u32,
        pub(crate) stride: u32,
        pub(crate) records: u32,
        pub(crate) words: Vec<u32>,
        pub(crate) count: Option<u32>,
        pub(crate) source: usize,
        pub(crate) counter: usize,
    }

    /// Buffers of records the specs choose from, and of counts.
    pub(crate) const RECORD_BUFFERS: usize = 3;
    pub(crate) const COUNT_BUFFERS: usize = 2;

    /// Where a spec lies: the byte offset of its records, of its count, and
    /// of its clamped records in the destination.
    pub(crate) type Place = (u32, u32, u32);

    /// The specs laid out in buffers: the buffers' words (records' buffers
    /// first, then counts'), and for each spec the byte offset of its
    /// records, of its count, and of its clamped records in the one
    /// destination, with the destination's words.
    pub(crate) fn laid_out(specs: &[Spec]) -> (Vec<Vec<u32>>, Vec<Place>, usize) {
        let mut buffers = vec![Vec::new(); RECORD_BUFFERS + COUNT_BUFFERS];
        let mut places = Vec::new();
        let mut to = 0;
        for s in specs {
            let from = buffers[s.source].len() as u32 * 4;
            buffers[s.source].extend(&s.words);
            let counter = &mut buffers[RECORD_BUFFERS + s.counter];
            let count_at = counter.len() as u32 * 4;
            counter.push(s.count.unwrap_or(0));
            places.push((from, count_at, to));
            to += (s.stride * s.records.max(1)).next_multiple_of(16);
        }
        for b in &mut buffers {
            if b.is_empty() {
                b.push(0);
            }
        }
        (buffers, places, to as usize / 4)
    }

    /// What the title list's executions give when each is clamped alone,
    /// one after the other in the order given, charging one budget from
    /// `spent` on: the destination's words (unwritten ones `FRESH`) and the
    /// budget word after. This is what the clamps recorded each before its
    /// draw do.
    pub(crate) fn alone(specs: &[Spec], spent: u32, widest: u32) -> (Vec<u32>, u32) {
        let (buffers, places, words) = laid_out(specs);
        let (mut dest, mut spent) = (vec![FRESH; words], spent);
        for (s, &(from, count_at, to)) in specs.iter().zip(&places) {
            let count = s.count.map(|_| buffers[RECORD_BUFFERS + s.counter][count_at as usize / 4]);
            let spec = (s.kind, s.stride, s.records);
            model::alone(&mut spent, spec, widest, &buffers[s.source], from, count, &mut dest, to);
        }
        (dest, spent)
    }

    /// The same executions through batches: each clamp added to a table in
    /// order, the table run and started again where a clamp does not fit
    /// it. Also how many batches ran.
    pub(crate) fn batched(specs: &[Spec], spent: u32, widest: u32) -> (Vec<u32>, u32, usize) {
        let (buffers, places, words) = laid_out(specs);
        let (mut dest, mut spent, mut batches) = (vec![FRESH; words], spent, 0);
        // A buffer's start, as a made-up address.
        let base = |i: usize| 0x1_0000_0000 * (i as u64 + 1);
        let mut run = |table: &Table, dest: &mut Vec<u32>, spent: &mut u32| {
            let Some(bound) = table.bound() else { return };
            let sources = bound.map(|b| &buffers[(b / 0x1_0000_0000 - 1) as usize][..]);
            model::batch(spent, &table.words(), table.entries.len() as u32, widest, sources, dest);
            batches += 1;
        };
        let mut table = Table::default();
        for (s, &(from, count_at, to)) in specs.iter().zip(&places) {
            let spec = (s.kind, s.stride, s.records);
            let from = (base(s.source), from);
            let count = s.count.map(|_| (base(RECORD_BUFFERS + s.counter), count_at));
            if !table.add(spec, from, count, to) {
                run(&table, &mut dest, &mut spent);
                table = Table::default();
                assert!(table.add(spec, from, count, to), "a clamp alone fits a batch");
            }
        }
        run(&table, &mut dest, &mut spent);
        (dest, spent, batches)
    }

    /// What a destination word nothing wrote holds in the model.
    pub(crate) const FRESH: u32 = 0xfeed_f00d;

    /// A draw of `records` records of `count` vertices or indices and
    /// `instances` instances each.
    pub(crate) fn draws(kind: u32, records: u32, count: u32, instances: u32, source: usize) -> Spec {
        let per = if kind == 1 { 5 } else { 4 };
        let mut words = Vec::new();
        for _ in 0..records {
            words.extend([count, instances, 7, 8, 9].iter().take(per));
        }
        Spec { kind, stride: per as u32 * 4, records, words, count: None, source, counter: 0 }
    }

    /// Every order of `items`.
    pub(crate) fn orders<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
        if items.len() <= 1 {
            return vec![items.to_vec()];
        }
        let mut all = Vec::new();
        for i in 0..items.len() {
            let mut rest = items.to_vec();
            let first = rest.remove(i);
            for mut order in orders(&rest) {
                order.insert(0, first.clone());
                all.push(order);
            }
        }
        all
    }

    /// Random specs of every kind, from records clamps cut or empty to
    /// records that run as they are, with and without counts, strides at
    /// and past the record's size, from all the buffers.
    pub(crate) fn random(next: &mut dyn FnMut() -> u64, most: u64) -> Vec<Spec> {
        let value = |next: &mut dyn FnMut() -> u64| -> u32 {
            match next() % 8 {
                0 => 0,
                1 => u32::MAX,
                2 => 1 << 24,
                3 => (1 << 23) + (next() % 1000) as u32,
                4 => 65_535 + (next() % 3) as u32,
                5 => (next() % 70_000) as u32,
                _ => (next() % 300) as u32,
            }
        };
        let n = 1 + (next() % most) as usize;
        (0..n)
            .map(|_| {
                let kind = [0, 1, 2, 10][(next() % 4) as usize];
                let size = match kind {
                    0 => 4,
                    1 => 5,
                    _ => 3,
                };
                let stride = 4 * (size + (next() % 3) as u32);
                let records = 1 + (next() % 40) as u32;
                let words = (0..stride / 4 * records).map(|_| value(&mut *next)).collect();
                let count = next().is_multiple_of(3).then(|| (next() % (u64::from(records) + 4)) as u32);
                Spec {
                    kind,
                    stride,
                    records,
                    words,
                    count,
                    source: (next() % RECORD_BUFFERS as u64) as usize,
                    counter: (next() % COUNT_BUFFERS as u64) as usize,
                }
            })
            .collect()
    }

    /// A small generator of numbers (xorshift) from `seed`.
    pub(crate) fn generator(mut seed: u64) -> impl FnMut() -> u64 {
        move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        }
    }

    /// A table gives each buffer its clamps read one slot, in the order
    /// they first appear, and takes no clamp that needs a fifth; an entry's
    /// words are in the order the program reads them.
    #[test]
    fn a_table_holds_clamps_from_four_buffers() {
        let mut table = Table::default();
        assert!(table.bound().is_none());
        assert!(table.add((0, 16, 3), (0x1000, 32), None, 0));
        assert!(table.add((1, 20, 2), (0x2000, 4), Some((0x3000, 8)), 48));
        assert!(table.add((10, 12, 1), (0x1000, 64), Some((0x1000, 96)), 96));
        assert_eq!(table.sources, [0x1000, 0x2000, 0x3000]);
        assert_eq!(table.words()[..10], [0, 16, 3, 0, 0, 32, 0, 32, 0, 0]);
        assert_eq!(table.words()[10..20], [1, 20, 2, 1, 1, 4, 2, 8, 48, 0]);
        assert_eq!(table.words()[20..], [10, 12, 1, 1, 0, 64, 0, 96, 96, 0]);
        // A fourth buffer fits, as records or as a count; a fifth does not,
        // and leaves the table as it was.
        assert!(!table.add((0, 16, 1), (0x4000, 0), Some((0x5000, 0)), 112));
        assert_eq!((table.entries.len(), table.sources.len()), (3, 3));
        assert!(table.add((0, 16, 1), (0x2000, 0), Some((0x4000, 0)), 112));
        assert!(!table.add((0, 16, 1), (0x5000, 0), None, 128));
        assert!(table.add((0, 16, 1), (0x3000, 0), None, 128));
        assert_eq!(table.sources.len(), SOURCES);
        assert_eq!(table.bound(), Some([0x1000, 0x2000, 0x3000, 0x4000]));
        let mut one = Table::default();
        assert!(one.add((2, 12, 1), (0x9000, 0), None, 0));
        assert_eq!(one.bound(), Some([0x9000; 4]));
    }

    /// Offsets a batch's program can read: whole words, within 32 bits.
    #[test]
    fn a_batch_reads_at_word_offsets_within_32_bits() {
        assert_eq!(offset(0x1000, 0x1000), Some(0));
        assert_eq!(offset(0x1000, 0x1ffc), Some(0xffc));
        assert_eq!(offset(0x1000, 0x1002), None);
        assert_eq!(offset(0x1000, 0xfff), None);
        assert_eq!(offset(0, 0xffff_fffc), Some(0xffff_fffc));
        assert_eq!(offset(0, 0x1_0000_0000), None);
    }

    /// The budget order, in every order: six executions that between them
    /// take more than a budget (large draws, a garbage draw, small draws,
    /// a dispatch, mesh dispatches under a count), from more buffers than
    /// one batch reads (three of records, two of counts). In each of their
    /// 720 orders the batches cut the
    /// same records, write the same words and leave the same budget as the
    /// clamps recorded one before each draw; and the order is what decides
    /// which records are cut.
    #[test]
    fn batches_cut_the_same_records_in_every_order() {
        let large = |source| draws(0, 3, 3 << 18, 40, source);
        let executions = [
            large(0),
            draws(1, 2, u32::MAX, u32::MAX, 1),
            Spec { count: Some(8), ..draws(0, 8, 300, 2, 2) },
            Spec { kind: 2, stride: 12, records: 2, words: vec![64, 64, 4, 1 << 21, 1, 1], count: None, source: 0, counter: 0 },
            Spec { kind: 10, stride: 12, records: 6, words: [70_000, 1, 1].repeat(6), count: Some(4), source: 2, counter: 1 },
            large(1),
        ];
        let mut outcomes = std::collections::HashSet::new();
        let mut split = 0;
        for order in orders(&executions) {
            for spent in [0, BUDGET / 2, BUDGET] {
                let each = alone(&order, spent, 1 << 20);
                let (words, left, batches) = batched(&order, spent, 1 << 20);
                assert_eq!((&words, left), (&each.0, each.1));
                split += usize::from(batches > 1);
                if spent == 0 {
                    assert_eq!(left, BUDGET, "they take more than a budget");
                    // Which executions have a record that ran empty.
                    let (_, places, _) = laid_out(&order);
                    let cut: Vec<u32> = order
                        .iter()
                        .zip(&places)
                        .filter(|(s, p)| (0..s.records).any(|r| words[((p.2 + r * s.stride) / 4) as usize] == 0))
                        .map(|(s, _)| s.words[0])
                        .collect();
                    outcomes.insert(cut);
                }
            }
        }
        assert!(outcomes.len() > 10, "the order decides what is cut: {}", outcomes.len());
        assert!(split > 0, "some orders need a second batch");
    }

    /// The same over random runs of clamps of every kind.
    #[test]
    fn a_batch_clamps_as_each_alone_does() {
        let mut next = generator(0x9e37_79b9_7f4a_7c15);
        let mut spent_all = 0;
        for trial in 0..2000 {
            let specs = random(&mut next, 24);
            let spent = [0, 0, BUDGET - 5000, BUDGET][trial % 4];
            let widest = [65_535, 1 << 20][trial % 2];
            let each = alone(&specs, spent, widest);
            let (words, left, _) = batched(&specs, spent, widest);
            assert_eq!((&words, left), (&each.0, each.1), "trial {trial}");
            spent_all += usize::from(left == BUDGET && spent == 0);
        }
        assert!(spent_all > 0, "some runs spend the whole budget");
    }

    /// A walk in another order is seen by these comparisons: two clamps of
    /// two large draws each, of which a budget runs two.
    #[test]
    fn a_batch_in_another_order_is_seen() {
        let large = |source| draws(0, 2, 1 << 24, 4, source);
        let specs = [large(0), large(1)];
        let each = alone(&specs, 0, 65_535);
        assert_eq!(each.0[..8], [1 << 24, 4, 7, 8, 1 << 24, 4, 7, 8], "the first clamp's draws run");
        assert_eq!((each.0[8], each.0[12]), (0, 0), "the second's run empty");
        // The second execution's records walked first.
        let (buffers, places, words) = laid_out(&specs);
        let mut table = Table::default();
        for i in [1, 0] {
            assert!(table.add((0, 16, 2), (i as u64 + 1, places[i].0), None, places[i].2));
        }
        let (mut dest, mut spent) = (vec![FRESH; words], 0);
        let sources = table.bound().unwrap().map(|b| &buffers[b as usize - 1][..]);
        model::batch(&mut spent, &table.words(), 2, 65_535, sources, &mut dest);
        assert_ne!(dest, each.0);
        assert_eq!(spent, each.1, "the same budget spent either way");
    }

    /// The clamp's bounds, in the model as in the program (the host GPU
    /// tests of `crate::indirect` have the same numbers).
    #[test]
    fn the_model_clamps_as_the_program_does() {
        let one = |kind: u32, words: &[u32], widest: u32| {
            let spec = Spec { kind, stride: words.len() as u32 * 4, records: 1, words: words.to_vec(), count: None, source: 0, counter: 0 };
            alone(&[spec], 0, widest)
        };
        assert_eq!(one(0, &[u32::MAX; 4], 65_535), (vec![1 << 24, 4, u32::MAX, u32::MAX], 1 << 26));
        assert_eq!(one(1, &[6, 2, 1, 2, 3], 65_535), (vec![6, 2, 1, 2, 3, FRESH, FRESH, FRESH], 12));
        assert_eq!(one(2, &[70_000, 1, 1], 65_535).0[..3], [65_535, 1, 1]);
        assert_eq!(one(2, &[70_000, 1, 1], 1 << 20).0[..3], [70_000, 1, 1]);
        assert_eq!(one(2, &[65_535, 17, 1], 65_535).0[..3], [0, 0, 0]);
        assert_eq!(one(2, &[1 << 20, 4_096, 1], 1 << 20).0[..3], [0, 0, 0]);
        assert_eq!(one(2, &[8, 8, 0], 65_535), (vec![8, 8, 0, FRESH], 0));
        assert_eq!(one(10, &[70_000, 5, 9], 65_535), (vec![65_535, 1, 1, FRESH], 65_535 * 128));
        // A garbage draw takes what is left of the budget; under a count
        // the records past it are not read.
        let garbage = draws(0, 128, u32::MAX, u32::MAX, 0);
        let all = alone(std::slice::from_ref(&garbage), 0, 65_535);
        assert_eq!(all.0.iter().step_by(4).filter(|&&c| c != 0).count(), 2);
        let under = alone(&[Spec { count: Some(3), ..garbage }], 0, 65_535);
        assert_eq!(under.0[..12].iter().step_by(4).copied().collect::<Vec<_>>(), [1 << 24, 1 << 24, 0]);
        assert!(under.0[12..].iter().all(|&w| w == FRESH));
    }

    /// mac: `MACBOX_DISPATCH_BATCH` (`crate::indirect::dispatch_batch`): a
    /// run of indirect dispatches in a table of 64 entries, theirs in order
    /// and the rest all zero (an entry that asks for no records), clamps as
    /// each dispatch alone does, with the budget charged the same; and an
    /// entry whose records are set to 0 afterwards (a dispatch that did not
    /// run) is as if it had never been added.
    #[test]
    fn a_padded_table_of_dispatches_clamps_as_each_alone_does() {
        use super::{ENTRY, Entry};
        const CAP: usize = 64;
        let dispatch = |w: [u32; 3], source| Spec { kind: 2, stride: 12, records: 1, words: w.to_vec(), count: None, source, counter: 0 };
        let all = vec![
            dispatch([64, 64, 4], 0),
            dispatch([70_000, 1, 1], 1),
            dispatch([1 << 10, 1 << 9, 1], 0),
            dispatch([u32::MAX, 2, 1], 2),
            dispatch([0, 0, 1], 1),
            dispatch([1 << 10, 1 << 9, 1], 2),
            dispatch([2048, 2048, 16], 0),
            dispatch([1 << 10, 1 << 9, 1], 1),
            dispatch([1 << 10, 1 << 9, 1], 0),
            dispatch([3, 5, 7], 2),
        ];
        let padded = |specs: &[Spec], spent: u32, widest: u32, cancelled: Option<usize>| {
            let (buffers, places, words) = laid_out(specs);
            let mut table = vec![0u32; CAP * ENTRY];
            for (i, (s, &(from, _, to))) in specs.iter().zip(&places).enumerate() {
                let slot = s.source as u32;
                let e = Entry { kind: 2, stride: 12, records: 1, flags: 0, from: (slot, from), count: (slot, from), to };
                table[i * ENTRY..(i + 1) * ENTRY].copy_from_slice(&e.words());
            }
            if let Some(i) = cancelled {
                table[i * ENTRY + 2] = 0;
            }
            let sources = [&buffers[0][..], &buffers[1][..], &buffers[2][..], &buffers[0][..]];
            let (mut dest, mut spent) = (vec![FRESH; words], spent);
            model::batch(&mut spent, &table, CAP as u32, widest, sources, &mut dest);
            (dest, spent)
        };
        for widest in [65_535, 1 << 20] {
            for spent in [0, BUDGET - (1 << 26), BUDGET] {
                assert_eq!(padded(&all, spent, widest, None), alone(&all, spent, widest), "widest {widest}, spent {spent}");
                // Cancelled: the same as the run without it, its slot unwritten.
                let without: Vec<_> = all.iter().enumerate().map(|(i, s)| if i == 5 { Spec { records: 0, ..s.clone() } } else { s.clone() }).collect();
                let (dest, left) = padded(&all, spent, widest, Some(5));
                let (want, want_left) = alone(&without, spent, widest);
                assert_eq!(left, want_left, "a cancelled entry charges nothing");
                assert_eq!(dest, want, "and writes nothing");
            }
        }
    }

    #[test]
    fn barrier_groups_elides_sync_none_split_no_access_and_read_only() {
        use super::barrier_groups::*;
        let tex_rec = |sync: [u32; 2], access: [u32; 2], layout: [u32; 2], resource: usize| TextureRecord {
            sync,
            access,
            layout,
            resource,
            sub: [u32::MAX, 0, 0, 0, 0, 0],
            flags: 0,
            _pad: 0,
        };
        let buf_rec = |sync: [u32; 2], access: [u32; 2], resource: usize| BufferRecord {
            sync,
            access,
            resource,
            offset: 0,
            size: u64::MAX,
        };
        let glob_rec = |sync: [u32; 2], access: [u32; 2]| GlobalRecord { sync, access };

        let mut touched = Vec::new();
        let mut syncs: Vec<(usize, bool)> = Vec::new();
        let no_twin = |_: usize| None;

        // count == 0 is a no-op even with null pointer.
        let p = analyze(0, std::ptr::null(), &mut touched, no_twin, &mut syncs);
        assert_eq!(p, BarrierPlan::default());

        // Dropped texture transitions: SYNC_NONE, SYNC_SPLIT, ACCESS_NO_ACCESS, read->read.
        let tex_recs = [
            tex_rec([SYNC_NONE, SYNC_ALL], [ACCESS_COMMON, 0x8], [LAYOUT_UNDEFINED, 2], 0x100),
            tex_rec([SYNC_ALL, SYNC_NONE], [0x8, ACCESS_COMMON], [2, 6], 0x100),
            tex_rec([SYNC_ALL, SYNC_SPLIT], [0x8, 0x80], [2, 6], 0x100),
            tex_rec([SYNC_ALL, SYNC_ALL], [ACCESS_NO_ACCESS, 0x80], [LAYOUT_UNDEFINED, 6], 0x100),
            tex_rec([SYNC_ALL, SYNC_ALL], [0x8, ACCESS_NO_ACCESS], [2, LAYOUT_UNDEFINED], 0x100),
            tex_rec([0x10, 0x80], [0x80, 0x80], [6, 1], 0x100),
            tex_rec([0x10, 0x200], [ACCESS_COMMON, ACCESS_COMMON], [6, 7], 0x100),
        ];
        let buf_recs = [
            buf_rec([SYNC_NONE, SYNC_ALL], [0x10, 0x80], 0x200),
            buf_rec([0x80, 0x10], [0x80 | 0x800, 0x200], 0x200),
        ];
        let glob_recs = [
            glob_rec([0x80, SYNC_NONE], [0x10, 0x80]),
            glob_rec([0x80, 0x80], [0x2 | 0x80, 0x800]),
        ];
        let groups = [
            Group { kind: GROUP_TEXTURE, count: tex_recs.len() as u32, records: tex_recs.as_ptr().cast() },
            Group { kind: GROUP_BUFFER, count: buf_recs.len() as u32, records: buf_recs.as_ptr().cast() },
            Group { kind: GROUP_GLOBAL, count: glob_recs.len() as u32, records: glob_recs.as_ptr().cast() },
            Group { kind: GROUP_TEXTURE, count: 0, records: std::ptr::null() },
        ];
        let p = analyze(groups.len() as u32, groups.as_ptr().cast(), &mut touched, no_twin, &mut syncs);
        assert_eq!(p, BarrierPlan::default());
        assert!(touched.is_empty());

        // LAYOUT_UNDEFINED -> SHADER_RESOURCE with ACCESS_COMMON is NOT elided.
        let undef_rec = [tex_rec([SYNC_ALL, SYNC_ALL], [ACCESS_COMMON, 0x80], [LAYOUT_UNDEFINED, 6], 0x300)];
        let g_undef = [Group { kind: GROUP_TEXTURE, count: 1, records: undef_rec.as_ptr().cast() }];
        let p = analyze(1, g_undef.as_ptr().cast(), &mut touched, no_twin, &mut syncs);
        assert_eq!(
            p,
            BarrierPlan { need_barrier: true, global_barrier: false, any_buffer: false, any_texture: true, orders_indirect: false }
        );
        assert_eq!(touched, vec![0x300]);

        // LAYOUT_COMMON (0) with ACCESS_COMMON is NOT elided.
        let common_rec = [tex_rec([SYNC_ALL, SYNC_ALL], [ACCESS_COMMON, 0x80], [0, 6], 0x400)];
        let g_common = [Group { kind: GROUP_TEXTURE, count: 1, records: common_rec.as_ptr().cast() }];
        let p = analyze(1, g_common.as_ptr().cast(), &mut touched, no_twin, &mut syncs);
        assert!(p.need_barrier && p.any_texture && !p.any_buffer);
        assert_eq!(touched, vec![0x400]);
    }

    #[test]
    fn barrier_groups_scope_orders_indirect_and_fallbacks() {
        use super::barrier_groups::*;
        let mut touched = Vec::new();
        let mut syncs: Vec<(usize, bool)> = Vec::new();
        let no_twin = |_: usize| None;

        // Buffer write -> shader read (does NOT order indirect).
        let buf_non_ind = [BufferRecord {
            sync: [0x80, 0x10],
            access: [0x10, 0x80],
            resource: 0x500,
            offset: 0,
            size: 256,
        }];
        let g1 = [Group { kind: GROUP_BUFFER, count: 1, records: buf_non_ind.as_ptr().cast() }];
        let p = analyze(1, g1.as_ptr().cast(), &mut touched, no_twin, &mut syncs);
        assert_eq!(
            p,
            BarrierPlan { need_barrier: true, global_barrier: false, any_buffer: true, any_texture: true, orders_indirect: false }
        );
        assert!(touched.is_empty());

        // Buffer write -> indirect argument read (orders indirect).
        let buf_ind = [BufferRecord {
            sync: [0x80, SYNC_EXECUTE_INDIRECT],
            access: [0x10, ACCESS_INDIRECT_ARGUMENT],
            resource: 0x500,
            offset: 0,
            size: 256,
        }];
        let g2 = [Group { kind: GROUP_BUFFER, count: 1, records: buf_ind.as_ptr().cast() }];
        let p = analyze(1, g2.as_ptr().cast(), &mut touched, no_twin, &mut syncs);
        assert_eq!(
            p,
            BarrierPlan { need_barrier: true, global_barrier: false, any_buffer: true, any_texture: true, orders_indirect: true }
        );

        // Null pointer or overflow or unknown group falls back to full global barrier.
        let p_null = analyze(1, std::ptr::null(), &mut touched, no_twin, &mut syncs);
        assert_eq!(
            p_null,
            BarrierPlan { need_barrier: true, global_barrier: true, any_buffer: true, any_texture: true, orders_indirect: true }
        );
        let p_over = analyze(MOST_GROUPS + 1, std::ptr::NonNull::<u8>::dangling().as_ptr(), &mut touched, no_twin, &mut syncs);
        assert_eq!(p_over, p_null);
        let unknown_g = [Group { kind: 99, count: 1, records: buf_non_ind.as_ptr().cast() }];
        let p_unk = analyze(1, unknown_g.as_ptr().cast(), &mut touched, no_twin, &mut syncs);
        assert_eq!(p_unk, p_null);
    }

    #[test]
    fn barrier_groups_depth_twin_uav_transitions() {
        use super::barrier_groups::*;
        let tex_rec = |sync: [u32; 2], access: [u32; 2], layout: [u32; 2], resource: usize| TextureRecord {
            sync,
            access,
            layout,
            resource,
            sub: [u32::MAX, 0, 0, 0, 0, 0],
            flags: 0,
            _pad: 0,
        };
        let mut touched = Vec::new();
        let mut syncs: Vec<(usize, bool)> = Vec::new();
        let depth_res = 0xdead_0001usize;
        let lookup = |res: usize| (res == depth_res).then_some(res);

        // Entering UAV from depth write (even with SYNC_NONE) records depth -> twin (false).
        let enter = [tex_rec([SYNC_NONE, 0x80], [0x20, 0x10], [4, LAYOUT_UNORDERED_ACCESS], depth_res)];
        let g_enter = [Group { kind: GROUP_TEXTURE, count: 1, records: enter.as_ptr().cast() }];
        let p = analyze(1, g_enter.as_ptr().cast(), &mut touched, lookup, &mut syncs);
        assert!(p.need_barrier && p.global_barrier);
        assert_eq!(syncs, vec![(depth_res, false)]);

        // Leaving UAV to shader resource records twin -> depth (true).
        let leave = [tex_rec([0x80, 0x10], [0x10, 0x80], [LAYOUT_UNORDERED_ACCESS, 6], depth_res)];
        let g_leave = [Group { kind: GROUP_TEXTURE, count: 1, records: leave.as_ptr().cast() }];
        let p = analyze(1, g_leave.as_ptr().cast(), &mut touched, lookup, &mut syncs);
        assert!(p.need_barrier && p.global_barrier);
        assert_eq!(syncs, vec![(depth_res, true)]);

        // UNDEFINED <-> UAV or UAV -> UAV does not push a twin copy.
        let noop_twin = [
            tex_rec([SYNC_NONE, 0x80], [ACCESS_NO_ACCESS, 0x10], [LAYOUT_UNDEFINED, LAYOUT_UNORDERED_ACCESS], depth_res),
            tex_rec([0x80, 0x80], [0x10, 0x10], [LAYOUT_UNORDERED_ACCESS, LAYOUT_UNORDERED_ACCESS], depth_res),
            tex_rec([0x80, SYNC_NONE], [0x10, ACCESS_NO_ACCESS], [LAYOUT_UNORDERED_ACCESS, LAYOUT_UNDEFINED], depth_res),
        ];
        let g_noop = [Group { kind: GROUP_TEXTURE, count: 3, records: noop_twin.as_ptr().cast() }];
        let p = analyze(1, g_noop.as_ptr().cast(), &mut touched, lookup, &mut syncs);
        assert!(syncs.is_empty());
        assert!(!p.global_barrier);
        // Middle record (UAV -> UAV) still requires a texture barrier.
        assert!(p.need_barrier && p.any_texture);
    }
}
