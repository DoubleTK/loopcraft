//! Input monitoring: the live audio input, passed on to the output through a mixer track, so its
//! effects, fader and meter apply.
//!
//! Two audio callbacks meet here, the input's and the output's, and neither may wait or allocate.
//! The ring between them is a fixed row of atomics, one per sample (an `f32` kept as its bits),
//! with one count the input alone moves and one the output alone moves: no lock, no `unsafe`, and
//! nothing either side can be held up by. (A `Mutex<VecDeque>` taken with `try_lock` would drop a
//! whole block whenever the two callbacks met; this drops nothing for meeting.)
//!
//! What can be heard of it:
//! - **Latency.** Playing starts once two blocks of the output wait in the ring and then takes
//!   one a block, so one block rests there: monitoring is late by one output buffer on top of the
//!   input's and the output's own latency.
//! - **Underrun.** When the input falls behind and the ring runs dry, the rest of that block is
//!   silence (a gap) and playing waits for two blocks again.
//! - **Overflow.** When the output falls behind (two devices whose clocks drift apart, a stalled
//!   output), the input writes over the oldest sound, which is skipped (a click): the monitor
//!   never falls further behind than the ring is long ([`RING_FRAMES`]).
//! - **Outage.** What the input handed over while there was no output is let go when one opens
//!   again ([`Monitor::restart`]), or all that came after would be late by it.
//! - **Rate.** Frames are passed on as they come: the input must run at the output's rate. An
//!   output that comes back at another rate plays none of them ([`MonitorRing::set_rate`]).

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// Frames the ring holds: two of the longest buffer the audio settings offer.
pub const RING_FRAMES: usize = 16384;

/// The ring from the input's callback to the output's: stereo frames, oldest first.
pub struct MonitorRing {
    /// Interleaved samples as `f32` bits; a power of two of them, so the counts may wrap.
    slots: Vec<AtomicU32>,
    /// Samples ever written (the input's) and ever read (the output's).
    written: AtomicUsize,
    read: AtomicUsize,
    /// The rate of the input's frames in Hz (0: not said).
    rate: AtomicU32,
}

impl MonitorRing {
    pub fn new(frames: usize) -> Self {
        let slots = frames.max(1).next_power_of_two() * 2;
        MonitorRing { slots: (0..slots).map(|_| AtomicU32::new(0)).collect(), written: AtomicUsize::new(0), read: AtomicUsize::new(0), rate: AtomicU32::new(0) }
    }

    /// The input's frames are at `rate` Hz: an output at another rate does not play them.
    pub fn set_rate(&self, rate: u32) {
        self.rate.store(rate, Ordering::Relaxed);
    }

    fn slot(&self, sample: usize) -> Option<&AtomicU32> {
        self.slots.get(sample & (self.slots.len() - 1))
    }

    /// The input's: one more frame. Never waits; in a full ring it takes the oldest frame's place.
    pub fn push(&self, left: f32, right: f32) {
        let at = self.written.load(Ordering::Relaxed);
        for (n, sample) in [left, right].into_iter().enumerate() {
            if let Some(slot) = self.slot(at.wrapping_add(n)) {
                slot.store(sample.to_bits(), Ordering::Relaxed);
            }
        }
        self.written.store(at.wrapping_add(2), Ordering::Release);
    }

    /// Frames waiting to be played.
    pub fn len(&self) -> usize {
        self.written.load(Ordering::Acquire).wrapping_sub(self.read.load(Ordering::Relaxed)).min(self.slots.len()) / 2
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The output's: the oldest frame, made safe to play (inside full scale, silence for what is
    /// no number). What the input has written over is passed by.
    pub fn pop(&self) -> Option<(f32, f32)> {
        let (written, mut at) = (self.written.load(Ordering::Acquire), self.read.load(Ordering::Relaxed));
        let waiting = written.wrapping_sub(at);
        if waiting == 0 {
            return None;
        }
        if waiting > self.slots.len() {
            at = written.wrapping_sub(self.slots.len());
        }
        let sample = |n: usize| {
            let sample = self.slot(at.wrapping_add(n)).map_or(0.0, |slot| f32::from_bits(slot.load(Ordering::Relaxed)));
            if sample.is_finite() { sample.clamp(-1.0, 1.0) } else { 0.0 }
        };
        let frame = (sample(0), sample(1));
        self.read.store(at.wrapping_add(2), Ordering::Relaxed);
        Some(frame)
    }

    /// The output's: lets go of what waits.
    pub fn clear(&self) {
        self.read.store(self.written.load(Ordering::Acquire), Ordering::Relaxed);
    }
}

/// The renderer's end of the ring.
pub(crate) struct Monitor {
    pub ring: Arc<MonitorRing>,
    /// The mixer track the input is mixed into; `None` while monitoring is off.
    pub track: Option<usize>,
    /// Two blocks have waited: the ring is being played.
    primed: bool,
}

impl Default for Monitor {
    fn default() -> Self {
        Monitor { ring: Arc::new(MonitorRing::new(RING_FRAMES)), track: None, primed: false }
    }
}

impl Monitor {
    /// Switches monitoring on (into `track`) or off. What waited from before is not played.
    pub fn set(&mut self, track: Option<usize>) {
        if track.is_some() != self.track.is_some() {
            self.restart();
        }
        self.track = track;
    }

    /// Lets go of what waits in the ring: playing begins with what comes from now on.
    pub fn restart(&mut self) {
        self.ring.clear();
        self.primed = false;
    }

    /// Adds the next block of the input to a track's block, played at `rate`. Allocates nothing,
    /// waits for nothing.
    pub fn mix(&mut self, [left, right]: &mut [Vec<f32>; 2], rate: f32) {
        let input = self.ring.rate.load(Ordering::Relaxed);
        if input != 0 && input != rate as u32 {
            self.restart();
            return;
        }
        if !self.primed {
            if self.ring.len() < (left.len() * 2).min(self.ring.slots.len() / 2) {
                return;
            }
            self.primed = true;
        }
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let Some((a, b)) = self.ring.pop() else {
                self.primed = false;
                return;
            };
            *l += a;
            *r += b;
        }
    }
}
