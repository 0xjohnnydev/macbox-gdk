//! mac: the time each title thread spends between timed calls, with
//! `MACBOX_METAL_STATS` set.
//!
//! A gap runs from a thread's exit from its outermost timed scope (a
//! [`super::scope`], or a present: [`call`]) to its next outermost entry. It
//! holds the title's own work and waits, and also every call into the layer
//! that is not timed. A gap of [`MIN_MS`] or more is counted, whole, at the
//! entry that ends it, toward that thread. "metal long frame" gets `gaps=`
//! with each thread's gaps that ended in that frame
//! (`t<i>=<ms>(n=<gaps>,max=<ms>)`), and a "metal gaps" line the same for
//! the gaps that ended since the last one (with the 5-second report).
//!
//! Title threads are those without a Rust thread name, and `title-main`;
//! the layer's named threads are left out. The first 32 to enter a timed
//! scope are numbered `t0`, `t1`, ... in that order; later ones are not
//! tracked.
//!
//! Limits: a gap is seen only when it ends, so a thread that never enters a
//! timed scope again shows nothing, and a gap that began before a frame is
//! counted whole in the frame where it ends (its `max` can exceed the
//! frame). While a scope that will end on another thread is open, its
//! thread counts as inside the layer. Whether a thread ran or waited in a
//! gap is not known: Wine's `GetThreadTimes` gives the process's times on
//! macOS. Gaps are counted from the second present on, and ticks become
//! time as the timers' do. Sums are separate atomics, as the timers'.
//!
//! Cost: off, none beyond the timers' (and one relaxed load per present).
//! On, an entry is a thread-local access, a relaxed load and a few plain
//! operations, an exit a thread-local access and two stores (on a layer
//! thread: none); a counted gap adds six relaxed atomic operations, and a
//! present two clock reads.

use std::cell::Cell;
use std::fmt::Write;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

use super::{Scope, on, rate, ticks};

/// The shortest gap counted (ms).
pub(crate) const MIN_MS: f64 = 10.0;
/// Title threads tracked.
const THREADS: usize = 32;

/// [`MIN_MS`] in ticks at the last frame read; none counted before.
static MIN_TICKS: AtomicU64 = AtomicU64::new(u64::MAX);
/// The next title thread's number.
static NEXT: AtomicUsize = AtomicUsize::new(0);
/// Per title thread: its scopes that ended on another thread (a scope can
/// be moved), taken off its open count at its next entry.
static MOVED: [AtomicU32; THREADS] = [const { AtomicU32::new(0) }; THREADS];
/// Per title thread since the frame's and the 5-second line's last read.
static FRAME: Sums = Sums::new();
static WINDOW: Sums = Sums::new();

/// Per title thread: gap ticks, gaps, the longest gap.
struct Sums([[AtomicU64; 3]; THREADS]);

impl Sums {
    const fn new() -> Self {
        Sums([const { [const { AtomicU64::new(0) }; 3] }; THREADS])
    }

    fn add(&self, thread: usize, ticks: u64) {
        let [total, count, max] = &self.0[thread];
        total.fetch_add(ticks, Relaxed);
        count.fetch_add(1, Relaxed);
        max.fetch_max(ticks, Relaxed);
    }

    fn take(&self) -> [[u64; 3]; THREADS] {
        std::array::from_fn(|i| self.0[i].each_ref().map(|c| c.swap(0, Relaxed)))
    }
}

/// One thread's state (no destructor: usable all through its life).
struct Local {
    /// Its timed scopes open.
    depth: Cell<u32>,
    /// Ticks at its last exit (0: none yet).
    last: Cell<u64>,
    /// 0: not known yet; 1: not tracked; 2 + its number: a title thread.
    who: Cell<usize>,
}

thread_local! {
    static LOCAL: Local = const { Local::new() };
}

impl Local {
    const fn new() -> Self {
        Local {
            depth: Cell::new(0),
            last: Cell::new(0),
            who: Cell::new(0),
        }
    }

    /// An entry at `now`: the gap it ends, if outermost and `min` or longer.
    fn enter(&self, now: u64, min: u64) -> Option<u64> {
        let depth = self.depth.get();
        self.depth.set(depth.saturating_add(1));
        let (last, gap) = (self.last.get(), now.saturating_sub(self.last.get()));
        (depth == 0 && last != 0 && gap >= min).then_some(gap)
    }

    /// An exit at `now` (an inner scope's exit comes before its outer one's).
    fn exit(&self, now: u64) {
        self.depth.set(self.depth.get().saturating_sub(1));
        self.last.set(now);
    }

    /// This thread's number, if a tracked title thread (given at its first
    /// entry).
    fn number(&self) -> Option<usize> {
        if self.who.get() == 0 {
            let thread = std::thread::current();
            let own = thread.name().is_some_and(|n| n != "title-main");
            let n = (!own).then(|| NEXT.fetch_add(1, Relaxed));
            let who = n.filter(|&n| n < THREADS).map_or(1, |n| n + 2);
            self.who.set(who);
        }
        self.who.get().checked_sub(2)
    }
}

/// An entry into a timed scope at `now` (ticks), with the timers on: its
/// thread's number + 1 for [`exit`] (0: not tracked).
fn enter(now: u64) -> u8 {
    let entered = LOCAL.try_with(|l| {
        let n = l.number()?;
        let moved = MOVED[n].load(Relaxed);
        if moved != 0 {
            MOVED[n].fetch_sub(moved, Relaxed);
            l.depth.set(l.depth.get().saturating_sub(moved));
        }
        if let Some(gap) = l.enter(now, MIN_TICKS.load(Relaxed)) {
            FRAME.add(n, gap);
            WINDOW.add(n, gap);
        }
        Some(n as u8 + 1)
    });
    entered.ok().flatten().unwrap_or(0)
}

/// The exit at `now` from a scope [`enter`] gave `entered`, on any thread.
pub(super) fn exit(entered: u8, now: u64) {
    let Some(n) = usize::from(entered).checked_sub(1) else {
        return;
    };
    let here = LOCAL.try_with(|l| {
        let here = l.who.get() == n + 2;
        if here {
            l.exit(now);
        }
        here
    });
    if here != Ok(true) {
        MOVED[n].fetch_add(1, Relaxed);
    }
}

impl Scope {
    /// Enters its thread's gap count, with the timers on ([`super::scope`]).
    #[inline]
    pub(super) fn entered(mut self) -> Self {
        if self.start != 0 {
            self.gap = enter(self.start);
        }
        self
    }
}

/// A call into the layer that is not timed but is not a gap ([`call`]).
#[must_use = "a call ends when it is dropped"]
pub(crate) struct Call(u8);

/// Counts the time until the returned guard is dropped as inside the layer.
#[inline]
pub(crate) fn call() -> Call {
    Call(if on() { enter(ticks()) } else { 0 })
}

impl Drop for Call {
    #[inline]
    fn drop(&mut self) {
        if self.0 != 0 {
            exit(self.0, ticks());
        }
    }
}

/// One reader's clocks at its last read, and the rate over it.
#[derive(Default)]
struct Clock {
    at: Option<(Instant, u64)>,
    rate: f64,
}

impl Clock {
    /// Nanoseconds per tick since the last read, and whether there was one.
    fn read(&mut self) -> (f64, bool) {
        let now = (Instant::now(), ticks());
        let from = self.at.replace(now);
        self.rate = rate(from, now, self.rate);
        (self.rate, from.is_some())
    }
}

/// [`MIN_MS`] in ticks at `ns_per_tick`.
fn min_ticks(ns_per_tick: f64) -> u64 {
    ((MIN_MS * 1e6 / ns_per_tick) as u64).max(1)
}

/// The present path's reads, as the timers' (`super::Reads`).
#[derive(Default)]
pub(crate) struct Reads {
    frame: Clock,
    window: Clock,
    frame_read: bool,
}

impl Reads {
    /// The frame's gaps so far, for its long-frame line.
    pub(crate) fn frame_text(&mut self) -> String {
        self.frame_read = true;
        let rate = self.frame_rate();
        text(&FRAME.take(), rate)
    }

    /// Once per present, after its lines: the frame's read moves on (unless
    /// [`Reads::frame_text`] did); the first starts the 5-second clock.
    pub(crate) fn presented(&mut self) {
        if !std::mem::take(&mut self.frame_read) {
            self.frame_rate();
            FRAME.take();
        }
        if self.window.at.is_none() {
            self.window.read();
            WINDOW.take();
        }
    }

    /// The 5-second line's text.
    pub(crate) fn window_text(&mut self) -> String {
        let (rate, _) = self.window.read();
        text(&WINDOW.take(), rate)
    }

    /// The frame read's rate; from the second read on, also the threshold.
    fn frame_rate(&mut self) -> f64 {
        let (rate, known) = self.frame.read();
        if known {
            MIN_TICKS.store(min_ticks(rate), Relaxed);
        }
        rate
    }
}

/// `t<i>=<ms>(n=<gaps>,max=<ms>)` per thread with a gap; `-` if none.
fn text(sums: &[[u64; 3]; THREADS], ns_per_tick: f64) -> String {
    let ms = |ticks: u64| ticks as f64 * ns_per_tick / 1e6;
    let mut out = String::new();
    for (i, &[total, count, max]) in sums.iter().enumerate() {
        if count == 0 {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        let (total, max) = (ms(total), ms(max));
        let _ = write!(out, "t{i}={total:.1}(n={count},max={max:.1})");
    }
    if out.is_empty() {
        out.push('-');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gap_runs_from_the_outermost_exit_to_the_next_outermost_entry() {
        let l = Local::new();
        assert_eq!(l.enter(100, 10), None); // No exit before it.
        assert_eq!(l.enter(105, 10), None); // Nested.
        l.exit(110);
        assert_eq!(l.enter(200, 10), None); // Still inside the outer scope.
        l.exit(210);
        l.exit(220);
        assert_eq!(l.enter(225, 10), None); // Shorter than the minimum.
        l.exit(230);
        assert_eq!(l.enter(300, 10), Some(70));
        l.exit(301);
        // A clock read earlier than the exit (another core) is no gap.
        assert_eq!(l.enter(250, 10), None);
    }

    #[test]
    fn named_threads_but_the_titles_main_are_left_out() {
        let number = |name: Option<&str>| {
            let b = std::thread::Builder::new();
            let b = if let Some(n) = name {
                b.name(n.into())
            } else {
                b
            };
            b.spawn(|| Local::new().number()).unwrap().join().unwrap()
        };
        assert_eq!(number(Some("macbox metal submit")), None);
        assert!(number(Some("title-main")).is_some());
        assert!(number(None).is_some());
    }

    #[test]
    fn a_scope_ended_on_another_thread_leaves_its_thread() {
        // A title thread of its own (unnamed): no other thread has its number.
        let open = std::thread::spawn(|| {
            let entered = enter(100);
            assert_ne!(entered, 0);
            std::thread::spawn(move || exit(entered, 150))
                .join()
                .unwrap();
            let again = enter(200);
            let open = LOCAL.with(|l| l.depth.get());
            exit(again, 210);
            (open, LOCAL.with(|l| (l.depth.get(), l.last.get())))
        });
        assert_eq!(open.join().unwrap(), (1, (0, 210)));
    }

    #[test]
    fn lines_show_each_threads_gaps() {
        let s = Sums::new();
        assert_eq!(text(&s.take(), 1.0), "-");
        s.add(0, 30_000_000);
        s.add(0, 12_000_000);
        s.add(5, 50_000_000);
        let got = s.take();
        let line = "t0=42.0(n=2,max=30.0) t5=50.0(n=1,max=50.0)";
        assert_eq!(text(&got, 1.0), line);
        // Ticks become milliseconds at the read's rate.
        assert_eq!(
            text(&got, 0.5),
            "t0=21.0(n=2,max=15.0) t5=25.0(n=1,max=25.0)"
        );
        assert_eq!(text(&s.take(), 1.0), "-");
        assert_eq!((min_ticks(1.0), min_ticks(0.25)), (10_000_000, 40_000_000));
    }
}
