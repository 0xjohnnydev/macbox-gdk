//! mac: named stopwatches on CPU paths, with `MACBOX_METAL_STATS` set.
//!
//! Each [`Timer`] sums its calls' time, counts them and keeps the longest,
//! timed while a guard lives (`let _t = stopwatch::scope(Timer::X);`).
//! Scopes nest (an inner timer's time is also in the outer one's) and run
//! on any thread; sums are over all threads, so timers of threads that run
//! side by side (DirectStorage's workers) can sum to more than a frame.
//! Something that starts on one thread and ends on another (a DirectStorage
//! request) is timed from a start tick instead ([`start`], [`add_since`]).
//!
//! "metal long frame" gets `timers=` with the timers that took
//! [`FRAME_MIN_MS`] or more in that frame (`name=<ms>(n=<calls>,max=<ms>)`);
//! a 5-second "metal timers" line gives each one's time and calls per frame
//! and its longest call ([`Reads`]). A call counts toward the frame in which
//! it ends (one ending after a frame's read, toward the next); calls before
//! the first present are in no line. Sums and longest call are separate
//! atomics, so in a rare race a `max` can exceed its sum.
//!
//! Cost: off (`MACBOX_METAL_STATS` unset or `0`), a scope is one relaxed
//! load: no clock read, allocation or system call. On, it is that load, two
//! `rdtsc` reads on x86-64 (Rosetta too; cheaper than Wine's clock) and two
//! to six relaxed atomic operations on the timer's own 128-byte line: two
//! adds and, per longest call, a load and a `fetch_max` only when longer.
//! Ticks become time when a line is written, by both clocks' ratio over that
//! read (a system sleep stops the ticks but not Wine's clock: it skews only
//! that read). Plain std, so its tests run everywhere.

#![cfg_attr(not(windows), allow(dead_code))]

use std::fmt::Write;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::Relaxed};
use std::time::Instant;

macro_rules! timers {
    ($($timer:ident = $name:literal, $doc:literal;)* @tests $($t:ident = $tn:literal;)*) => {
        /// A timed place.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Timer {
            $(#[doc = $doc] $timer,)*
            $(#[cfg(test)] $t,)*
        }
        /// The timers' names, in [`Timer`] order.
        #[cfg(not(test))]
        const NAMES: &[&str] = &[$($name,)*];
        #[cfg(test)]
        const NAMES: &[&str] = &[$($name,)* $($tn,)*];
    };
}

timers! {
    QueueExecute = "queue.execute", "ExecuteCommandLists on the title's thread, whole";
    QueueExecuteUpload = "queue.execute.upload",
        "a pass uploading viewed textures inside it (n = passes with something to check)";
    ListDraw = "list.draw", "recording DrawInstanced, DrawIndexedInstanced and DispatchMesh";
    ListDispatch = "list.dispatch", "recording Dispatch";
    ListIndirect = "list.indirect", "recording ExecuteIndirect";
    DescView = "desc.view", "writing a shader view or sampler into descriptor memory";
    TexLookup = "tex.lookup", "finding the Metal texture of a title texture (made on first use)";
    TexMake = "tex.make", "making a Metal texture";
    DsEnqueue = "ds.enqueue",
        "a DirectStorage EnqueueRequest or EnqueueStatus on the title's thread, \
         waits on a full queue included";
    DsStatus = "ds.status",
        "a DirectStorage status entry pending, from EnqueueStatus until a worker writes it: \
         the longest the title can have waited on it (across threads, not a call)";
    DsWorker = "ds.worker", "a DirectStorage worker running one request, whole";
    DsWorkerRead = "ds.worker.read", "reading its source (a file, or memory)";
    DsWorkerInflate = "ds.worker.inflate", "inflating zlib data";
    DsWorkerBcpack = "ds.worker.bcpack", "decoding BCPack data";
    DsWorkerPages = "ds.worker.pages",
        "finding and mapping its physical pages (waits for GPU work on them included), and copying \
         into them when they are not written in place";
    DsWorkerReport = "ds.worker.report",
        "telling the title's views where the written pages show \
         (inside ds.worker.pages when copied)";
    @tests TestOuter = "test.outer"; TestInner = "test.inner";
}

const COUNT: usize = NAMES.len();

/// The long-frame line names timers with at least this much time (ms).
pub(crate) const FRAME_MIN_MS: f64 = 1.0;

/// A timer's counters in ticks, on a line of its own (Apple Silicon's cache
/// lines are 128 bytes; title threads time the same places at once). `max`:
/// the frame's longest call, then the 5-second line's.
#[repr(align(128))]
struct Cell {
    total: AtomicU64,
    count: AtomicU64,
    max: [AtomicU64; 2],
}

static CELLS: [Cell; COUNT] = [const {
    Cell {
        total: AtomicU64::new(0),
        count: AtomicU64::new(0),
        max: [const { AtomicU64::new(0) }; 2],
    }
}; COUNT];

/// 0 until the environment is read, then [`ASKED`], with [`ON`] when the
/// timers run.
static STATE: AtomicU8 = AtomicU8::new(0);
const ASKED: u8 = 1;
const ON: u8 = 2;

/// Whether the timers run: `MACBOX_METAL_STATS` set and not `0` (read
/// once; then one relaxed load).
#[inline]
pub(crate) fn on() -> bool {
    let state = match STATE.load(Relaxed) {
        0 => init(),
        s => s,
    };
    state & ON != 0
}

#[cold]
fn init() -> u8 {
    let on = std::env::var_os("MACBOX_METAL_STATS").is_some_and(|v| v != "0");
    let state = ASKED | if on { ON } else { 0 };
    match STATE.compare_exchange(0, state, Relaxed, Relaxed) {
        Ok(_) => state,
        Err(now) => now,
    }
}

#[inline]
fn ticks() -> u64 {
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: every x86-64 CPU has `rdtsc` (and Rosetta gives it).
        unsafe { std::arch::x86_64::_rdtsc() }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        START.get_or_init(Instant::now).elapsed().as_nanos() as u64 + 1
    }
}

/// Nanoseconds per tick between two reads of both clocks; `last` (else 1)
/// without an earlier read or over too short an interval to tell.
fn rate(from: Option<(Instant, u64)>, to: (Instant, u64), last: f64) -> f64 {
    let last = if last > 0.0 { last } else { 1.0 };
    let Some((at, t0)) = from else { return last };
    let (ns, ticks) = (
        to.0.saturating_duration_since(at).as_nanos(),
        to.1.wrapping_sub(t0),
    );
    if ns < 100_000 || ticks < 1000 {
        last
    } else {
        ns as f64 / ticks as f64
    }
}

/// Adds one call of `ticks` to `timer`.
fn add(timer: Timer, ticks: u64) {
    let c = &CELLS[timer as usize];
    c.total.fetch_add(ticks, Relaxed);
    c.count.fetch_add(1, Relaxed);
    for max in &c.max {
        if ticks > max.load(Relaxed) {
            max.fetch_max(ticks, Relaxed);
        }
    }
}

/// A start tick for [`add_since`], for what ends on another thread; 0
/// with the timers off.
#[inline]
pub fn start() -> u64 {
    if on() { ticks() } else { 0 }
}

/// Adds the time since `start` ([`start`]) to `timer` as one call; nothing
/// for a start of 0.
#[inline]
pub fn add_since(timer: Timer, start: u64) {
    if start != 0 {
        add(timer, ticks().saturating_sub(start));
    }
}

/// Times its own life into a timer ([`scope`]).
#[must_use = "a scope times until it is dropped"]
pub struct Scope {
    timer: Timer,
    /// The clock at the start; 0 with the timers off.
    start: u64,
}

impl Drop for Scope {
    #[inline]
    fn drop(&mut self) {
        if self.start != 0 {
            add(self.timer, ticks().saturating_sub(self.start));
        }
    }
}

/// Times from now until the returned guard is dropped.
#[inline]
pub fn scope(timer: Timer) -> Scope {
    Scope {
        timer,
        start: if on() { ticks() } else { 0 },
    }
}

/// The sums as one reader (the frame, or the 5-second line) last saw them,
/// and both clocks then.
#[derive(Default)]
struct Snap {
    total: [u64; COUNT],
    count: [u64; COUNT],
    clock: Option<(Instant, u64)>,
    rate: f64,
}

/// What each timer added between two reads (ticks), and its longest call.
struct Delta {
    ticks: [u64; COUNT],
    count: [u64; COUNT],
    max: [u64; COUNT],
    ns_per_tick: f64,
}

impl Snap {
    /// What each timer added since the last take, and its longest call
    /// (`window`: the 5-second line's, else the frame's), which starts again.
    fn take(&mut self, window: bool) -> Delta {
        let now = (Instant::now(), ticks());
        self.rate = rate(self.clock.replace(now), now, self.rate);
        let mut d = Delta {
            ticks: [0; COUNT],
            count: [0; COUNT],
            max: [0; COUNT],
            ns_per_tick: self.rate,
        };
        for (i, c) in CELLS.iter().enumerate() {
            let (total, count) = (c.total.load(Relaxed), c.count.load(Relaxed));
            d.ticks[i] = total.wrapping_sub(self.total[i]);
            d.count[i] = count.wrapping_sub(self.count[i]);
            d.max[i] = c.max[usize::from(window)].swap(0, Relaxed);
            (self.total[i], self.count[i]) = (total, count);
        }
        d
    }
}

/// The present path's reads: the frame's and the 5-second line's.
#[derive(Default)]
pub(crate) struct Reads {
    frame: Snap,
    window: Snap,
    /// The frame was read for its long-frame line ([`Reads::frame_text`]).
    frame_read: bool,
    started: bool,
}

impl Reads {
    /// The frame's timers so far, for its long-frame line.
    pub(crate) fn frame_text(&mut self) -> String {
        self.frame_read = true;
        self.frame.take(false).frame_text()
    }

    /// Once per present, after its lines: the frame's read moves on (unless
    /// [`Reads::frame_text`] did); at the first, the 5-second read too.
    pub(crate) fn presented(&mut self) {
        if !std::mem::take(&mut self.frame_read) {
            self.frame.take(false);
        }
        if !std::mem::replace(&mut self.started, true) {
            self.window.take(true);
        }
    }

    /// The 5-second line's text over `frames` frames.
    pub(crate) fn window_text(&mut self, frames: f64) -> String {
        self.window.take(true).per_frame(frames)
    }
}

impl Delta {
    fn ms(&self, ticks: u64) -> f64 {
        ticks as f64 * self.ns_per_tick / 1e6
    }

    /// For one frame: `name=<ms>(n=<calls>,max=<ms>)` of every timer with
    /// [`FRAME_MIN_MS`] or more, space-separated; `-` if none.
    fn frame_text(&self) -> String {
        let mut out = String::new();
        for (i, name) in NAMES.iter().enumerate() {
            let ms = self.ms(self.ticks[i]);
            if self.count[i] == 0 || ms < FRAME_MIN_MS {
                continue;
            }
            if !out.is_empty() {
                out.push(' ');
            }
            let max = self.ms(self.max[i]);
            let _ = write!(out, "{name}={ms:.1}(n={},max={max:.1})", self.count[i]);
        }
        if out.is_empty() {
            out.push('-');
        }
        out
    }

    /// Per frame of `frames`: `name=<ms>(n=<calls>,max=<longest ms>)` of
    /// every timer that ran.
    fn per_frame(&self, frames: f64) -> String {
        let f = frames.max(1.0);
        let mut out = String::new();
        for (i, name) in NAMES.iter().enumerate() {
            if self.count[i] == 0 {
                continue;
            }
            if !out.is_empty() {
                out.push(' ');
            }
            let (ms, n) = (self.ms(self.ticks[i]) / f, self.count[i] as f64 / f);
            let max = self.ms(self.max[i]);
            let _ = write!(out, "{name}={ms:.2}(n={n:.1},max={max:.1})");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    /// The timers are process-wide: one test at a time. The tests time only
    /// the test timers, which no other code can reach, so tests elsewhere
    /// running in parallel (with the switch forced on) cannot change them.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn force(on: bool) {
        STATE.store(ASKED | if on { ON } else { 0 }, Relaxed);
    }

    const OUTER: usize = Timer::TestOuter as usize;
    const INNER: usize = Timer::TestInner as usize;

    /// Ticks, calls and longest call of the inner test timer.
    fn inner(d: &Delta) -> (u64, u64, u64) {
        (d.ticks[INNER], d.count[INNER], d.max[INNER])
    }

    #[test]
    fn off_reads_no_clock_and_counts_nothing() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        force(false);
        let mut snap = Snap::default();
        snap.take(false);
        let s = scope(Timer::TestInner);
        assert_eq!(s.start, 0);
        drop(s);
        assert_eq!(inner(&snap.take(false)), (0, 0, 0));
    }

    #[test]
    fn on_counts_calls_nested_and_on_any_thread() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        force(true);
        let mut snap = Snap::default();
        snap.take(false);
        {
            let _outer = scope(Timer::TestOuter);
            for _ in 0..3 {
                let _inner = scope(Timer::TestInner);
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let d = snap.take(false);
        let (ticks, calls, max) = inner(&d);
        assert_eq!((d.count[OUTER], calls), (1, 3));
        assert!(ticks > 0 && d.ticks[OUTER] >= ticks);
        assert!(max * 3 >= ticks && max <= ticks);

        let threads: Vec<_> = (0..4)
            .map(|_| std::thread::spawn(|| (0..100).for_each(|_| drop(scope(Timer::TestInner)))))
            .collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
        assert_eq!(snap.take(false).count[INNER], 400);
        force(false);
    }

    #[test]
    fn a_start_tick_is_added_on_another_thread() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        force(false);
        let mut snap = Snap::default();
        snap.take(false);
        assert_eq!(start(), 0);
        add_since(Timer::TestInner, 0);
        assert_eq!(inner(&snap.take(false)), (0, 0, 0));

        force(true);
        // As a DirectStorage status entry: enqueued here, written by a worker.
        let since = start();
        assert_ne!(since, 0);
        std::thread::sleep(Duration::from_millis(2));
        let worker = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1));
            add_since(Timer::TestInner, since);
        });
        worker.join().unwrap();
        force(false);
        let d = snap.take(false);
        let (ticks, calls, max) = inner(&d);
        assert_eq!((calls, max), (1, ticks));
        // Both sleeps (3 ms) are in it.
        assert!(d.ms(ticks) >= 2.5, "{} ms", d.ms(ticks));
    }

    #[test]
    fn reads_start_at_the_first_present_and_lose_no_call() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let mut r = Reads::default();
        add(Timer::TestInner, 1_000_000); // Loading, before the first present.
        r.presented();
        add(Timer::TestInner, 5);
        add(Timer::TestInner, 9);
        r.frame_text(); // A long frame's line.
        add(Timer::TestInner, 3); // Ends after that read, before `presented`.
        r.presented();
        add(Timer::TestInner, 2);
        // The next frame has the call that ended in between.
        assert_eq!(inner(&r.frame.take(false)), (5, 2, 3));
        // The window keeps the frames' calls and its own longest.
        assert_eq!(inner(&r.window.take(true)), (19, 4, 9));
        assert_eq!(inner(&r.window.take(true)), (0, 0, 0));
    }

    #[test]
    fn ticks_become_time_over_each_read() {
        let at = Instant::now();
        let later = |ms| at + Duration::from_millis(ms);
        assert_eq!(rate(None, (at, 1000), 0.0), 1.0);
        // 2 ms over 4,000,000 ticks, then a read too short to tell.
        assert_eq!(rate(Some((at, 1000)), (later(2), 4_001_000), 0.0), 0.5);
        assert_eq!(rate(Some((at, 1000)), (at, 1500), 0.5), 0.5);
        // A read skewed by a sleep (rate 9) does not carry over.
        assert_eq!(
            rate(Some((later(2), 4_001_000)), (later(4), 8_001_000), 9.0),
            0.5
        );
    }

    #[test]
    fn lines_show_milliseconds_calls_and_longest() {
        let mut d = Delta {
            ticks: [0; COUNT],
            count: [0; COUNT],
            max: [0; COUNT],
            ns_per_tick: 1.0,
        };
        assert_eq!(
            (d.frame_text().as_str(), d.per_frame(2.0).as_str()),
            ("-", "")
        );
        let (draw, make) = (Timer::ListDraw as usize, Timer::TexMake as usize);
        (d.ticks[draw], d.count[draw], d.max[draw]) = (6_000_000, 3000, 2_500_000);
        (d.ticks[make], d.count[make], d.max[make]) = (500_000, 1, 500_000);
        // Under a millisecond in the frame: left out of the long-frame line.
        assert_eq!(d.frame_text(), "list.draw=6.0(n=3000,max=2.5)");
        let window = "list.draw=3.00(n=1500.0,max=2.5) tex.make=0.25(n=0.5,max=0.5)";
        assert_eq!(d.per_frame(2.0), window);
        d.ns_per_tick = 2.0;
        let frame = "list.draw=12.0(n=3000,max=5.0) tex.make=1.0(n=1,max=1.0)";
        assert_eq!(d.frame_text(), frame);
    }
}
