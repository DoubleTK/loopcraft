//! Where a take and the song part ways. While the output is gone (its device failed, or its
//! settings changed) nothing renders, so the song stands still, but the input is a stream of its
//! own and goes on filling the take: what it captured meanwhile belongs nowhere in the song. The
//! two callbacks note here how far each is, and what is to be left out of the take comes of it
//! ([`SongClock::end`]).
//!
//! Where the song stopped in the take, and for how long, is measured by time, not by the frames
//! counted so far, which come a buffer at a time and the input's buffers may be longer than the
//! output's. What ties the two is the input's lag: how far the frames of the take are behind the
//! clock, which stays the same for as long as the input runs ([`SongClock::capture`]). What follows
//! is back in place to within the jitter of the callbacks. That holds for an input that ran on. One
//! that stood still as well (both streams of one device, a sound server that went) captured less than
//! the time that passed, and the time would cut into what came after: its lag has grown, and then no
//! more is cut than it had captured by the time the output was back. Nor does one that captured its
//! first frame only during the pause, or after it, lose more than it captured in it.
//!
//! The other way round, the song may play while the input captures nothing: it came back after the
//! output, or was first heard after it. That time is missing from the take, and silence stands for
//! it ([`Gap::silence`]), or all that follows would be early. A take with no pause is left as it is.
//!
//! An output still gone as the take ends costs the take nothing: nothing follows that has to be in
//! place.

use std::ops::Range;
use std::sync::atomic::{
    AtomicI64, AtomicU32, AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How many of the input's blocks, before a pause and after it, tell its lag, which is the least of
/// theirs: one block may come late, and those after it catch up.
const WATCHED: u32 = 8;

/// No lag known: nothing is captured yet.
const UNKNOWN: i64 = i64::MAX;

/// The most an input's lag grows over a pause (microseconds) while it still counts as having run on:
/// the jitter of its callbacks (and no more than half a block of its own), and over a long pause
/// this part of it, for a device whose clock is not quite the computer's.
const JITTER: u64 = 5000;
const DRIFT: u64 = 5000;

/// What a pause makes of a take: these frames of it are left out, and as many frames of silence as
/// the song played with no input are in their place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gap {
    pub frames: Range<u64>,
    pub silence: u64,
}

/// What the callbacks tell, in the order it happened.
enum Note {
    Pause(Pause),
    /// The input's lag, after the pause told before it, by a block whose first frame was captured then.
    Lag(i64, u64),
}

/// The song stood still. Times in microseconds, on the clock.
struct Pause {
    /// When it stopped, and when it went on; and the frames captured by then.
    from: u64,
    to: u64,
    captured: u64,
    /// The input's lag before it stopped.
    lag: i64,
    /// Its lag once the song went on, if anything was captured before the next pause.
    after: Option<i64>,
}

/// A take's input: its rate, and the frames in a block of it.
struct Input {
    rate: u32,
    block: u64,
}

impl Input {
    fn frames(&self, time: u64) -> u64 {
        (time as f64 * f64::from(self.rate) / 1e6).round() as u64
    }

    /// The frames captured by a time, those of a block that is still to be handed over too.
    fn by(&self, time: u64, lag: i64) -> u64 {
        self.frames(u64::try_from(signed(time).saturating_sub(lag)).unwrap_or(0))
    }

    /// How much its lag may grow over `time` while it still counts as having run on.
    fn slack(&self, time: u64) -> i64 {
        let half_block = (self.block as f64 * 5e5 / f64::from(self.rate.max(1))) as u64;
        signed(JITTER.min(half_block).saturating_add(time / DRIFT))
    }

    /// The silence for `late` microseconds of song the input missed: none for what may be jitter.
    fn silence(&self, late: i64, slack: i64) -> u64 {
        if late > slack { self.frames(late.unsigned_abs()) } else { 0 }
    }

    /// What `pauses` make of the take: one pause, or several with nothing captured between them.
    /// `before` is the input's lag before them; the one after the last tells what it did meanwhile.
    fn gaps(&self, pauses: &[Pause], before: i64) -> Vec<Gap> {
        // An input that captured nothing until some time into the pause (its lag is when that was) lost
        // only what came from there on, and nothing if that was after it.
        let start = |pause: &Pause| pause.from.max(u64::try_from(before).unwrap_or(0));
        let stood = |pause: &Pause| pause.to.saturating_sub(start(pause));
        let (Some(head), Some(last)) = (pauses.first(), pauses.last()) else { return Vec::new() };
        let time = last.to.saturating_sub(start(head));
        let grown = last.after.map(|after| after.saturating_sub(before));
        let slack = self.slack(time);
        let Some((after, grown)) = last.after.zip(grown).filter(|(_, grown)| *grown > slack) else {
            // It ran on, or never came back: then it had captured no more than it had handed over.
            let cut = |pause: &Pause| {
                let from = self.by(start(pause), before);
                let most = if grown.is_some() { u64::MAX } else { pause.captured.saturating_sub(from) };
                Gap { frames: from..from.saturating_add(self.frames(stood(pause)).min(most)), silence: 0 }
            };
            return pauses.iter().map(cut).collect();
        };
        // It stood still for a while too. (One that came back only after the output had captured no more
        // than it had handed over.)
        let from = self.by(start(head), before);
        let cut = self.by(last.to, after).max(last.captured).saturating_sub(from).min(self.frames(time));
        // What follows the cut moves by as much as the lag grew, less the time the song stood still.
        let stood = pauses.iter().map(stood).fold(0, u64::saturating_add);
        let cut_time = (cut as f64 * 1e6 / f64::from(self.rate.max(1))) as i64;
        let silence = self.silence(cut_time.saturating_add(grown).saturating_sub(signed(stood)), slack);
        // (The last block before the pause may never have come: the silence goes where the frames end.)
        let from = if cut == 0 { from.min(last.captured) } else { from };
        vec![Gap { frames: from..from.saturating_add(cut), silence }]
    }
}

/// Atomics and a channel: neither callback waits.
pub struct SongClock {
    epoch: Instant,
    /// When the take began.
    begun: AtomicU64,
    /// The input's: frames of the take captured so far, and in its latest block; the lags
    /// (microseconds) of the take's first blocks (the least of them, and how many are still to come)
    /// and of the latest ones, and how many more blocks tell theirs.
    captured: AtomicU64,
    input_block: AtomicU64,
    first_lag: AtomicI64,
    first_left: AtomicU32,
    lags: [AtomicI64; WATCHED as usize],
    watched: AtomicU32,
    /// The output's latest block: the input's lag as it began, and when it ends.
    at_lag: AtomicI64,
    until: AtomicU64,
    tell: Sender<Note>,
    /// Read only where a take begins and ends, off the callbacks.
    told: Mutex<Receiver<Note>>,
}

impl Default for SongClock {
    fn default() -> Self {
        let (tell, told) = mpsc::channel();
        let zero = AtomicU64::default;
        SongClock {
            epoch: Instant::now(),
            begun: zero(),
            captured: zero(),
            input_block: zero(),
            first_lag: AtomicI64::new(UNKNOWN),
            first_left: AtomicU32::new(WATCHED),
            lags: std::array::from_fn(|_| AtomicI64::new(UNKNOWN)),
            watched: AtomicU32::default(),
            at_lag: AtomicI64::new(UNKNOWN),
            until: zero(),
            tell,
            told: Mutex::new(told),
        }
    }
}

impl SongClock {
    /// The time now, as the others take it.
    pub fn now(&self) -> Duration {
        self.epoch.elapsed()
    }

    /// The input's callback: the take grew by `frames`, at `rate`.
    pub fn capture(&self, now: Duration, frames: usize, rate: f64) {
        self.input_block.store(frames as u64, Relaxed);
        let captured = self.captured.fetch_add(frames as u64, Relaxed).saturating_add(frames as u64);
        let lag = signed(micros(now)).saturating_sub((captured as f64 * 1e6 / rate.max(1.0)) as i64);
        let first_left = self.first_left.load(Relaxed);
        if first_left != 0 {
            self.first_lag.fetch_min(lag, Relaxed);
            self.first_left.store(first_left - 1, Relaxed);
        }
        let left = self.watched.load(Acquire);
        // The input may have stood still over a pause: the lags before it say nothing of the next one.
        let afresh = left == WATCHED;
        if afresh {
            self.lags.iter().for_each(|slot| slot.store(UNKNOWN, Relaxed));
        }
        // The latest first, each of the others one further on.
        self.lags.iter().fold(lag, |lag, slot| slot.swap(lag, Relaxed));
        // (The receiver is in `self`: it is there.)
        if left != 0 {
            // (Where the output has just set it anew, that stands.)
            let _ = self.watched.compare_exchange(left, left - 1, Relaxed, Relaxed);
            let length = (frames as f64 * 1e6 / rate.max(1.0)) as u64;
            let _ = self.tell.send(Note::Lag(lag, micros(now).saturating_sub(length)));
        }
    }

    /// The output's callback: the song moves on by a block of `secs` seconds. `first`: the first
    /// that this stream renders, so the song stood still since the last one of the stream before.
    pub fn render(&self, now: Duration, secs: f64, first: bool) {
        let (now, captured) = (micros(now), self.captured.load(Relaxed));
        if first {
            let _ = self.tell.send(Note::Pause(Pause { from: self.until.load(Relaxed), to: now, captured, lag: self.at_lag.load(Relaxed), after: None }));
            // (After the pause is told, so the lags that are told next are the ones after it.)
            self.watched.store(WATCHED, Release);
        }
        // (Nothing captured since the pause: the lags are still those before it.)
        let heard = self.watched.load(Relaxed) != WATCHED;
        let lag = self.lags.iter().map(|lag| lag.load(Relaxed)).min().filter(|_| heard).unwrap_or(UNKNOWN);
        self.at_lag.store(lag, Relaxed);
        self.until.store(now.saturating_add((secs * 1e6) as u64), Relaxed);
    }

    /// A take begins, with no frame captured yet.
    pub fn begin(&self, now: Duration) {
        self.watched.store(0, Relaxed);
        self.told.lock().unwrap_or_else(PoisonError::into_inner).try_iter().for_each(drop);
        self.captured.store(0, Relaxed);
        self.lags.iter().chain([&self.first_lag, &self.at_lag]).for_each(|lag| lag.store(UNKNOWN, Relaxed));
        self.first_left.store(WATCHED, Relaxed);
        self.begun.store(micros(now), Relaxed);
        self.until.store(micros(now), Relaxed);
    }

    /// The take ends: where it and the song part ways, in frames at the input's `rate` and in order.
    pub fn end(&self, rate: u32) -> Vec<Gap> {
        let (mut pauses, mut lags): (Vec<Pause>, Vec<(i64, u64)>) = Default::default();
        // The lag once the song went on, until it stopped again: a block begun later is not of that time.
        let after = |lags: &mut Vec<(i64, u64)>, until: u64| lags.drain(..).filter(|(_, at)| *at < until).map(|(lag, _)| lag).min();
        for note in self.told.lock().unwrap_or_else(PoisonError::into_inner).try_iter() {
            match note {
                Note::Pause(pause) => {
                    if let Some(last) = pauses.last_mut() {
                        last.after = after(&mut lags, pause.from);
                    }
                    pauses.push(pause);
                }
                Note::Lag(lag, at) => lags.push((lag, at)),
            }
        }
        if let Some(last) = pauses.last_mut() {
            last.after = after(&mut lags, u64::MAX);
        }
        let first = self.first_lag.load(Relaxed);
        if pauses.is_empty() || first == UNKNOWN {
            return Vec::new();
        }
        let input = Input { rate, block: self.input_block.load(Relaxed) };
        // What the song played before the input's first frame.
        let (begun, heard) = (self.begun.load(Relaxed), u64::try_from(first).unwrap_or(0));
        let stood = pauses.iter().map(|pause| pause.to.min(heard).saturating_sub(pause.from)).fold(0, u64::saturating_add);
        let missed = signed(heard.saturating_sub(begun).saturating_sub(stood));
        let mut gaps = vec![Gap { frames: 0..0, silence: input.silence(missed, input.slack(0)) }];
        // (A song that stopped before a block was handed over: the first one that was tells the lag.)
        let mut known = first;
        for pauses in pauses.chunk_by(|pause, _| pause.after.is_none()) {
            let before = pauses.first().map(|pause| pause.lag).filter(|lag| *lag != UNKNOWN).unwrap_or(known);
            gaps.extend(input.gaps(pauses, before));
            known = pauses.last().and_then(|pause| pause.after).unwrap_or(known);
        }
        gaps.retain(|gap| !gap.frames.is_empty() || gap.silence != 0);
        gaps
    }
}

fn signed(time: u64) -> i64 {
    i64::try_from(time).unwrap_or(i64::MAX)
}

fn micros(time: Duration) -> u64 {
    u64::try_from(time.as_micros()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 10 ms blocks on both sides, the input at 48 kHz.
    const BLOCK: u64 = 480;

    fn cut_out(frames: Range<u64>) -> Gap {
        Gap { frames, silence: 0 }
    }

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// Both streams run from `from` to `to` (ms), the output's first block being its stream's first.
    fn both(clock: &SongClock, from: u64, to: u64) {
        for at in (from..to).step_by(10) {
            clock.render(ms(at), 0.01, at == from);
            capture(clock, at);
        }
    }

    /// The input hands over the block it captured in the 10 ms up to `at`: a take that begins as it
    /// does so has that block before the song, and all that follows one block further on.
    fn capture(clock: &SongClock, at: u64) {
        clock.capture(ms(at), BLOCK as usize, 48000.0);
    }

    /// The input alone runs for `blocks` blocks from `from` (ms).
    fn input_alone(clock: &SongClock, from: u64, blocks: u64) {
        (0..blocks).for_each(|n| capture(clock, from + n * 10));
    }

    #[test]
    fn what_the_input_captured_while_the_output_was_gone_is_left_out() {
        let clock = SongClock::default();
        // An outage before the take is not the take's.
        both(&clock, 0, 100);
        both(&clock, 900, 1000);
        clock.begin(ms(1000));
        both(&clock, 1000, 2000);
        assert!(clock.end(48000).iter().all(|gap| gap.frames.start == 0), "no outage, nothing cut from the middle");

        clock.begin(ms(3000));
        (0..100).for_each(|n| {
            clock.render(ms(3000 + n * 10), 0.01, false);
            capture(&clock, 3000 + n * 10);
        });
        input_alone(&clock, 4000, 200);
        both(&clock, 6000, 7000);
        // The output fails again and is still gone as the take ends: what was played on is kept.
        input_alone(&clock, 7000, 50);
        let cut = clock.end(48000);
        assert_eq!(cut, [cut_out(101 * BLOCK..301 * BLOCK)]);
    }

    #[test]
    fn a_take_begun_with_no_output_starts_with_the_song_and_a_dead_input_loses_nothing() {
        let clock = SongClock::default();
        clock.begin(ms(1000));
        input_alone(&clock, 1000, 50);
        both(&clock, 1500, 2000);
        assert_eq!(clock.end(48000), [cut_out(BLOCK..51 * BLOCK)]);

        // The input stopped with the output, and only the output came back.
        clock.begin(ms(3000));
        clock.render(ms(3000), 0.01, false);
        capture(&clock, 3000);
        clock.render(ms(5000), 0.01, true);
        let cut: u64 = clock.end(48000).iter().map(|gap| gap.frames.end - gap.frames.start).sum();
        assert!(cut <= BLOCK, "{cut} frames cut that were never captured");
    }

    #[test]
    fn nothing_captured_after_the_output_is_back_is_cut() {
        // Both streams stood still, for long or not, and the output is back first.
        for pause in [20, 2000] {
            let clock = SongClock::default();
            clock.begin(ms(0));
            (0..100).for_each(|n| {
                clock.render(ms(n * 10), 0.01, false);
                capture(&clock, n * 10);
            });
            both(&clock, 1000 + pause, 2000 + pause);
            assert_eq!(clock.end(48000), [], "a pause of {pause} ms");
        }

        // The input came back half a second before the output: that much of it, no more.
        let clock = SongClock::default();
        clock.begin(ms(0));
        (0..100).for_each(|n| {
            clock.render(ms(n * 10), 0.01, false);
            capture(&clock, n * 10);
        });
        input_alone(&clock, 2500, 50);
        both(&clock, 3000, 4000);
        let cut = clock.end(48000);
        assert_eq!(cut, [cut_out(101 * BLOCK..151 * BLOCK)]);
    }

    #[test]
    fn a_late_block_does_not_pass_for_an_input_that_stood_still() {
        let clock = SongClock::default();
        clock.begin(ms(0));
        (0..100).for_each(|n| {
            clock.render(ms(n * 10), 0.01, false);
            capture(&clock, n * 10);
        });
        // Blocks a little out of step with the song's, as two devices' are: the pause ends inside one.
        input_alone(&clock, 1000, 50);
        clock.render(ms(1504), 0.01, true);
        // The first after it comes 8 ms late, the next on time.
        capture(&clock, 1508);
        capture(&clock, 1510);
        let cut = clock.end(48000);
        assert_eq!(cut, [cut_out(101 * BLOCK..101 * BLOCK + 504 * 48)]);
    }

    /// Both streams run for a second and stand still until `back` (ms), the output in blocks of
    /// `output` ms and the input in blocks of `input` ms, the first of them captured by `input_back`.
    /// A block is handed over once captured, `late` ms late for the last one before the pause.
    fn unequal(output: u64, input: u64, late: u64, back: u64, input_back: u64) -> Vec<Gap> {
        let clock = SongClock::default();
        clock.begin(ms(0));
        // (What falls at one time: the input first, or the output.)
        let mut calls: Vec<(u64, bool, bool)> = Vec::new();
        calls.extend((0..1000).step_by(output as usize).map(|at| (at, false, false)));
        calls.extend((input..=1000).step_by(input as usize).map(|at| (if at + input > 1000 { at + late } else { at }, true, false)));
        calls.extend((back..back + 1000).step_by(output as usize).map(|at| (at, false, at == back)));
        calls.extend((input_back + input..back + 1000).step_by(input as usize).map(|at| (at, true, false)));
        calls.sort();
        for (at, is_input, first) in calls {
            if is_input {
                clock.capture(ms(at), (input * 48) as usize, 48000.0);
            } else {
                clock.render(ms(at), output as f64 / 1000.0, first);
            }
        }
        clock.end(48000)
    }

    #[test]
    fn blocks_of_unequal_lengths_cut_nothing_the_song_played_to() {
        let one = |cut: Range<u64>| vec![cut_out(cut)];
        for (output, input) in [(10, 40), (40, 10), (10, 10), (20, 50), (50, 20)] {
            for late in [0, 8] {
                let blocks = format!("output {output} ms, input {input} ms, the last block {late} ms late");
                assert_eq!(unequal(output, input, late, 3000, 3000), [], "{blocks}: both stood still");
                // The song played half a second without it.
                assert_eq!(unequal(output, input, late, 3000, 3500), [Gap { frames: 48000..48000, silence: 24000 }], "{blocks}: the input is back last");
                assert_eq!(unequal(output, input, late, 3000, 1000), one(48000..3 * 48000), "{blocks}: the input ran on");
                // Back 505 ms before the output: that is cut, the part of a block not handed over yet too.
                assert_eq!(unequal(output, input, late, 3000, 2495), one(48000..48000 + 505 * 48), "{blocks}: the input is back first");
            }
        }
    }

    /// A take begins with the output gone until 2 s, and the input (blocks of `input` ms, the first
    /// `late` ms late) captures from `input_back` (ms) on.
    fn nothing_before(output: u64, input: u64, late: u64, input_back: u64) -> Vec<Gap> {
        let clock = SongClock::default();
        clock.begin(ms(0));
        let mut calls: Vec<(u64, bool)> = (2000..4000).step_by(output as usize).map(|at| (at, false)).collect();
        let first = input_back + input;
        calls.extend((first..4000).step_by(input as usize).map(|at| (if at == first { at + late } else { at }, true)));
        calls.sort();
        for (at, is_input) in calls {
            if is_input {
                clock.capture(ms(at), (input * 48) as usize, 48000.0);
            } else {
                clock.render(ms(at), output as f64 / 1000.0, at == 2000);
            }
        }
        clock.end(48000)
    }

    #[test]
    fn an_input_first_heard_after_the_song_stopped_starts_where_the_song_was() {
        for (output, input) in [(10, 40), (40, 10), (10, 10), (20, 50), (50, 20)] {
            for late in [0, 8] {
                // Back with the output or after it, shortly before it, a second before it, and there all along.
                for (input_back, cut, silence) in [(2000, 0, 0), (2500, 0, 500), (1995, 5, 0), (1000, 1000, 0), (0, 2000, 0)] {
                    let cuts = nothing_before(output, input, late, input_back);
                    let gap = Gap { frames: 0..cut * 48, silence: silence * 48 };
                    let expected: Vec<_> = Some(gap).into_iter().filter(|gap| *gap != cut_out(0..0)).collect();
                    assert_eq!(cuts, expected, "output {output} ms, input {input} ms from {input_back} ms, the first block {late} ms late");
                }
            }
        }
    }

    #[test]
    fn an_input_first_heard_in_a_second_outage_is_cut_for_that_one_and_starts_where_the_song_was() {
        let clock = SongClock::default();
        clock.begin(ms(0));
        // The song plays from 1 s to 1.1 s with no input yet, which is back at 2 s, and the output at 3 s.
        (0..10).for_each(|n| clock.render(ms(1000 + n * 10), 0.01, n == 0));
        input_alone(&clock, 2010, 99);
        both(&clock, 3000, 4000);
        let cut = clock.end(48000);
        assert_eq!(cut, [Gap { frames: 0..0, silence: 4800 }, cut_out(0..48000)]);
    }

    /// Runs both streams whenever they are up (ms, from a take's begin at 1 s on), and gives for each
    /// block of the input that came whole while the song played: when the song was there, and where the
    /// block lands in the take (both ms).
    fn landed(output: u64, input: u64, song: &[(u64, u64)], heard: &[(u64, u64)]) -> Vec<(u64, u64)> {
        const BEGIN: u64 = 1000;
        let clock = SongClock::default();
        clock.begin(ms(BEGIN));
        // (At one time, the input first.)
        let mut calls: Vec<(u64, bool, bool)> = Vec::new();
        for &(from, to) in song {
            calls.extend((from..to).step_by(output as usize).map(|at| (at, true, at == from && from != 0)));
        }
        for &(from, to) in heard {
            calls.extend((from + input..=to).step_by(input as usize).map(|at| (at, false, false)));
        }
        calls.sort();
        let (mut blocks, mut captured) = (Vec::new(), 0);
        for (at, is_output, first) in calls {
            if is_output {
                clock.render(ms(BEGIN + at), output as f64 / 1000.0, first);
            } else {
                clock.capture(ms(BEGIN + at), (input * 48) as usize, 48000.0);
                blocks.push((at - input, captured));
                captured += input;
            }
        }
        let gaps = clock.end(48000);
        let place = |frame: u64| {
            let before = gaps.iter().filter(|gap| gap.frames.start <= frame);
            before.fold(frame, |at, gap| at + gap.silence - (gap.frames.end.min(frame) - gap.frames.start))
        };
        let played = |at: u64| song.iter().map(|&(from, to)| to.min(at).saturating_sub(from)).sum::<u64>();
        let within = |at: u64| song.iter().any(|&(from, to)| from <= at && at + input <= to);
        blocks.into_iter().filter(|(at, _)| within(*at)).map(|(at, frame)| (played(at), place(frame * 48) / 48)).collect()
    }

    #[test]
    fn whenever_the_input_comes_and_goes_what_it_captures_lands_where_the_song_was() {
        // Multiples of every block's length. The song is there from the start, or comes later; one outage or two.
        let songs: [&[(u64, u64)]; 4] =
            [&[(0, 2000), (4000, 6000)], &[(2000, 5000)], &[(0, 2000), (4000, 5000), (7000, 9000)], &[(1000, 2000), (4000, 4600), (7000, 9000)]];
        let heard: [&[(u64, u64)]; 10] = [
            &[(0, 9000)],
            &[(2600, 9000)],
            &[(3000, 9000)],
            &[(4200, 9000)],
            &[(0, 2000), (4600, 9000)],
            &[(0, 2000), (3000, 9000)],
            &[(0, 2600), (4400, 9000)],
            &[(0, 2600), (3400, 9000)],
            &[(0, 2000), (7400, 9000)],
            &[(0, 2000), (6000, 9000)],
        ];
        for song in songs {
            for heard in heard {
                // An input that fails on its own, the song playing on, is not told here.
                let alone = |gap: &[(u64, u64)]| song.iter().any(|&(from, to)| from < gap[0].1 && gap[1].0 < to);
                if heard.windows(2).any(alone) {
                    continue;
                }
                for (output, input) in [(10, 40), (40, 10), (10, 10), (20, 50), (50, 20)] {
                    let blocks = landed(output, input, song, heard);
                    let off = blocks.iter().find(|(song, take)| song.abs_diff(*take) > 1);
                    assert_eq!(off, None, "song {song:?}, input {heard:?}, output {output} ms, input {input} ms");
                }
            }
        }
    }
}
