//! The Additive synth's bank of sine partials.
//!
//! A note is the sum of up to [`MAX_PARTIALS`] sines. A handful of parameters shape their levels
//! rather than a knob each: a spectral tilt (the brightness), the balance of odd and even
//! partials, one resonance at a fixed frequency (the formant) and a stretch of the series away
//! from whole multiples, as the stiffness of a string or a bar does: partial `n` sounds at
//! `n * sqrt(1 + B * n^2)` times the fundamental (Fletcher, "Normal vibration frequencies of a
//! stiff piano string", JASA 36, 1964), retuned here so the first partial stays on the note.
//!
//! Each sine is a rotating phasor (the coupled-form oscillator: two multiplies and adds per
//! sample instead of a sine call), pulled back to unit length every control block. The levels
//! are worked out once per block of [`BLOCK`] samples and ramped in between, so the brightness
//! can follow the envelope without zipper noise. Band-limiting is by construction: a partial at
//! or above half the sample rate gets no level, whatever the note and its bend.
//!
//! The Piano plays the same bank as a struck string ([`Strike`]): stretched as its key's strings
//! are, brighter the harder it is struck, ringing away in two stages and darker as it goes.

use std::f32::consts::TAU;

use loopcraft_dsp::{Noise, Svf, svf_g};
use loopcraft_project::{Plugin, additive as add, piano};

pub(crate) const MAX_PARTIALS: usize = 32;
/// Samples between two updates of the levels (and of the pitch, while a note glides).
const BLOCK: usize = 32;
/// The tilt at no brightness: the level of partial `n` is `n^-TILT`. At full brightness it is flat.
const TILT: f32 = 3.0;
/// The inharmonicity coefficient `B` at full stretch.
const STIFFNESS: f32 = 0.01;
/// The formant's range in Hz, its width in octaves and its gain at full amount.
const FORMANT_HZ: (f32, f32) = (200.0, 5000.0);
const FORMANT_OCTAVES: f32 = 0.5;
const FORMANT_GAIN: f32 = 7.0;
/// The level of a note: its RMS, and the most its partials may add up to.
const LEVEL: f32 = 0.4;
const PEAK: f32 = 0.9;

#[derive(Clone, Copy, Default)]
struct Partial {
    /// Its frequency over the fundamental's, and the logarithm of its number (for the tilt).
    ratio: f32,
    log: f32,
    /// Its level before the tilt: the odd/even balance and the formant; 0 above Nyquist.
    weight: f32,
    /// The phasor (sine, cosine) and the rotation that is one sample of it (cosine, sine).
    phase: (f32, f32),
    turn: (f32, f32),
    /// The level now and its change per sample.
    level: f32,
    step: f32,
}

pub(crate) struct Partials {
    partials: [Partial; MAX_PARTIALS],
    count: usize,
    /// The fundamental's frequency / sample rate, and the pitch bend the partials are tuned for.
    inc: f32,
    bend: f32,
    /// Samples until the next control block.
    wait: usize,
    brightness: f32,
    env_amount: f32,
    odd_even: f32,
    /// The formant's frequency / sample rate, and its amount.
    formant: f32,
    formant_amount: f32,
}

/// What sets the levels of the partials: the Additive's knobs, or what the Piano makes of a note.
struct Shape {
    harmonics: usize,
    brightness: f32,
    env_amount: f32,
    odd_even: f32,
    /// Where the formant sits (0..1 over [`FORMANT_HZ`]) and how far it lifts the partials.
    formant: f32,
    formant_amount: f32,
    /// The inharmonicity coefficient `B`.
    stiffness: f32,
}

impl Partials {
    /// `inc` is the note's frequency / sample rate.
    pub fn new(p: &Plugin, inc: f32, sample_rate: f32) -> Self {
        let shape = Shape {
            harmonics: (p.get(add::HARMONICS).round() as usize).clamp(1, MAX_PARTIALS),
            brightness: p.get(add::BRIGHTNESS),
            env_amount: p.get(add::ENV_AMOUNT),
            odd_even: p.get(add::ODD_EVEN),
            formant: p.get(add::FORMANT),
            formant_amount: p.get(add::FORMANT_AMOUNT),
            stiffness: STIFFNESS * p.get(add::STRETCH).powi(2),
        };
        Partials::shaped(&shape, inc, sample_rate)
    }

    fn shaped(shape: &Shape, inc: f32, sample_rate: f32) -> Self {
        let stiffness = shape.stiffness;
        let partials = std::array::from_fn(|i| {
            let n = (i + 1) as f32;
            Partial { ratio: n * ((1.0 + stiffness * n * n) / (1.0 + stiffness)).sqrt(), log: n.ln(), phase: (0.0, 1.0), ..Partial::default() }
        });
        Partials {
            partials,
            count: shape.harmonics,
            inc: inc.clamp(0.0, 0.5),
            // No note is bent to nothing, so the first block tunes the partials.
            bend: 0.0,
            wait: 0,
            brightness: shape.brightness,
            env_amount: shape.env_amount,
            odd_even: shape.odd_even,
            formant: FORMANT_HZ.0 * (FORMANT_HZ.1 / FORMANT_HZ.0).powf(shape.formant) / sample_rate,
            formant_amount: shape.formant_amount,
        }
    }

    /// Tunes the partials for a pitch ratio of `bend`: their rotation, and what the formant and
    /// Nyquist make of each at its new frequency.
    fn tune(&mut self, bend: f32) {
        self.bend = bend;
        for (i, partial) in self.partials.iter_mut().take(self.count).enumerate() {
            let inc = self.inc * partial.ratio * bend;
            let (sin, cos) = (inc * TAU).sin_cos();
            partial.turn = (cos, sin);
            // Partial 1 is odd. Only what stays under half the sample rate sounds.
            let balance = 1.0 - if i % 2 == 0 { -self.odd_even } else { self.odd_even }.max(0.0);
            let octaves = (inc / self.formant).max(1e-9).log2() / FORMANT_OCTAVES;
            let formant = 1.0 + FORMANT_GAIN * self.formant_amount * (-0.5 * octaves * octaves).exp();
            partial.weight = if inc < 0.5 { balance * formant } else { 0.0 };
        }
    }

    /// Sets where the levels go over the next block, for an envelope at `env` (0..1).
    fn shape(&mut self, env: f32) {
        let tilt = TILT * (1.0 - (self.brightness - self.env_amount * (1.0 - env)).clamp(0.0, 1.0));
        let partials = self.partials.iter_mut().take(self.count);
        let (mut sum, mut squares) = (0.0, 0.0);
        for partial in partials {
            // `step` holds the level aimed for until the note's gain is known.
            partial.step = partial.weight * (-tilt * partial.log).exp();
            sum += partial.step;
            squares += partial.step * partial.step;
            // Rounding lets a phasor drift off the unit circle: one Newton step brings it back.
            let fix = 1.5 - 0.5 * (partial.phase.0 * partial.phase.0 + partial.phase.1 * partial.phase.1);
            partial.phase = (partial.phase.0 * fix, partial.phase.1 * fix);
        }
        // An even loudness whatever the spectrum, as long as the peak stays under full scale.
        let gain = if sum > 0.0 { (LEVEL / squares.sqrt()).min(PEAK / sum) } else { 0.0 };
        for partial in self.partials.iter_mut().take(self.count) {
            // A partial that just crossed Nyquist is silent at once, not a block later.
            if partial.weight == 0.0 {
                partial.level = 0.0;
            }
            partial.step = (partial.step * gain - partial.level) / BLOCK as f32;
        }
    }

    /// `bend` is the pitch ratio of a glide (1 = the note's own pitch), `env` the note's envelope.
    pub fn next(&mut self, bend: f32, env: f32) -> f32 {
        if self.wait == 0 {
            self.wait = BLOCK;
            if bend != self.bend {
                self.tune(bend);
            }
            self.shape(env);
        }
        self.wait -= 1;
        let mut out = 0.0;
        for partial in self.partials.iter_mut().take(self.count) {
            let ((sin, cos), (turn_cos, turn_sin)) = (partial.phase, partial.turn);
            out += sin * partial.level;
            partial.level += partial.step;
            partial.phase = (sin * turn_cos + cos * turn_sin, cos * turn_cos - sin * turn_sin);
        }
        out
    }
}

/// The Piano's inharmonicity coefficient on middle C; it doubles every octave up (to [`STIFFNESS`]).
const PIANO_STIFFNESS: f32 = 4e-4;
/// Semitones up the keyboard that halve how long a note rings.
const DECAY_HALVES: f32 = 18.0;
/// The two stages of a struck string's ring: the prompt sound (its share of the start, and how many
/// times as fast it dies away) and the long aftersound.
const PROMPT: (f32, f32) = (0.6, 6.0);
/// How far the brightness falls as the ring dies away: the high partials go first.
const PIANO_DARKENS: f32 = 0.6;
/// The soundboard: a broad formant low in the range (about 500 Hz), lifted a little.
const SOUNDBOARD: (f32, f32) = (0.3, 0.15);
/// The hammer's knock at full: its share of the note, its band (Hz, soft to hard), its damping
/// and the seconds it takes to fall by a factor of e.
const KNOCK_SHARE: f32 = 0.3;
const KNOCK_HZ: (f32, f32) = (600.0, 4000.0);
const KNOCK_DAMPING: f32 = 1.2;
const KNOCK_SECS: f32 = 0.005;
/// Below this a ring or a knock is over (-80 dB).
const SILENT: f32 = 1e-4;

/// What a Piano note adds to its partials: how the string's ring and the hammer's knock die away.
pub(crate) struct Strike {
    /// The level of each stage of the ring and of the knock, and what one sample leaves of it.
    prompt: (f32, f32),
    after: (f32, f32),
    knock: (f32, f32),
    /// The knock's share of the output, and its noise through a band-pass at `g`.
    share: f32,
    noise: Noise,
    filter: Svf,
    g: f32,
}

impl Strike {
    /// A Piano note `semis` (MIDI) struck at `vel`: its partials and how it rings. `seed` picks the knock's noise.
    pub fn new(p: &Plugin, semis: f32, vel: f32, sample_rate: f32, seed: u32) -> (Partials, Strike) {
        let touch = if vel.is_finite() { vel.clamp(0.0, 1.0) } else { 1.0 };
        let octaves = (semis - 60.0) / 12.0;
        let soft = p.get(piano::TOUCH) * (1.0 - touch);
        let shape = Shape {
            harmonics: MAX_PARTIALS,
            brightness: (0.3 + 0.6 * p.get(piano::TONE)) * (1.0 - soft),
            env_amount: PIANO_DARKENS,
            odd_even: 0.0,
            formant: SOUNDBOARD.0,
            formant_amount: SOUNDBOARD.1,
            stiffness: (PIANO_STIFFNESS * octaves.exp2()).min(STIFFNESS),
        };
        let secs = (p.get(piano::DECAY) * (-12.0 * octaves / DECAY_HALVES).exp2()).clamp(0.05, 60.0);
        let fall = |secs: f32| (-5.0 / (secs * sample_rate)).exp();
        let strike = Strike {
            prompt: (PROMPT.0, fall(secs / PROMPT.1)),
            after: (1.0 - PROMPT.0, fall(secs)),
            knock: (1.0, (-1.0 / (KNOCK_SECS * sample_rate)).exp()),
            share: KNOCK_SHARE * p.get(piano::HAMMER) * (0.3 + 0.7 * touch),
            noise: Noise(seed.wrapping_mul(7919) | 1),
            filter: Svf::default(),
            g: svf_g(KNOCK_HZ.0 + (KNOCK_HZ.1 - KNOCK_HZ.0) * touch, sample_rate),
        };
        (Partials::shaped(&shape, loopcraft_dsp::note_hz(semis) / sample_rate, sample_rate), strike)
    }

    /// The next sample of the note at a pitch ratio of `bend`; `None` once it has died away.
    pub fn next(&mut self, partials: &mut Partials, bend: f32) -> Option<f32> {
        let ring = self.prompt.0 + self.after.0;
        if ring < SILENT && self.knock.0 == 0.0 {
            return None;
        }
        self.prompt.0 *= self.prompt.1;
        self.after.0 *= self.after.1;
        let mut knock = 0.0;
        if self.knock.0 > 0.0 {
            // The band-pass rings no louder than full scale, so the sum stays inside it.
            knock = self.filter.process(self.noise.next(), self.g, KNOCK_DAMPING).1.clamp(-1.0, 1.0) * self.knock.0;
            self.knock.0 = if self.knock.0 < SILENT { 0.0 } else { self.knock.0 * self.knock.1 };
        }
        Some(partials.next(bend, ring) * ring * (1.0 - self.share) + knock * self.share)
    }
}
