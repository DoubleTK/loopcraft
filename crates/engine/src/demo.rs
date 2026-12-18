//! The built-in demo song: sixteen bars in A minor, made only from LoopCraft's own synthesised
//! instruments (no samples), so it ships in every build and is original work under the project
//! licence.

use loopcraft_project::{Channel, Clip, ClipSource, EffectSlot, Note, Pattern, Plugin, PluginKind, Project, Rgb, STEP, drum, osc3};

pub(crate) const GREEN: Rgb = [88, 150, 118];
pub(crate) const BLUE: Rgb = [84, 132, 178];
pub(crate) const PURPLE: Rgb = [142, 108, 170];
pub(crate) const ORANGE: Rgb = [190, 128, 78];
pub(crate) const RED: Rgb = [176, 92, 104];
pub(crate) const TEAL: Rgb = [72, 148, 156];

pub(crate) fn note(step: u32, len: u32, key: u8, vel: f32) -> Note {
    Note { start: step * STEP, len: len * STEP, key, vel, ..Note::default() }
}

pub(crate) fn hits(steps: &[u32], vel: f32) -> Vec<Note> {
    steps.iter().map(|&s| note(s, 1, 60, vel)).collect()
}

fn synth(name: &str, color: Rgb, insert: usize, volume: f32, params: &[(usize, f32)]) -> Channel {
    let mut plugin = Plugin::new(PluginKind::TripleOsc);
    for &(i, v) in params {
        plugin.set(i, v);
    }
    Channel { name: name.into(), color, plugin, insert, volume, ..Channel::default() }
}

pub(crate) fn effect(kind: PluginKind, params: &[(&str, f32)]) -> EffectSlot {
    let mut plugin = Plugin::new(kind);
    for (id, v) in params {
        plugin.set_by_id(id, *v);
    }
    EffectSlot { plugin, ..EffectSlot::default() }
}

/// Am – F – C – G, one chord per bar: (bass root, chord tones).
const CHORDS: [(u8, [u8; 3]); 4] = [(33, [57, 60, 64]), (29, [53, 57, 60]), (36, [55, 60, 64]), (31, [55, 59, 62])];

pub fn project() -> Project {
    let mut p = Project { title: "First Light".into(), tempo: 126.0, channels: Vec::new(), patterns: Vec::new(), ..Project::default() };

    let drum_ch = |name: &str, kind: f32, color: Rgb, insert: usize, volume: f32| {
        let mut plugin = Plugin::new(PluginKind::DrumSynth);
        plugin.set(drum::KIND, kind);
        Channel { name: name.into(), color, plugin, insert, volume, ..Channel::default() }
    };
    let wave = |osc: usize| osc * osc3::OSC_STRIDE + osc3::WAVE;
    let level = |osc: usize| osc * osc3::OSC_STRIDE + osc3::LEVEL;
    let channels = [
        drum_ch("Kick", 0.0, RED, 1, 0.9),
        drum_ch("Clap", 2.0, ORANGE, 2, 0.6),
        drum_ch("Hat", 3.0, ORANGE, 3, 0.45),
        drum_ch("Open Hat", 4.0, ORANGE, 3, 0.3),
        drum_ch("Snare", 1.0, ORANGE, 2, 0.55),
        synth(
            "Bass",
            BLUE,
            4,
            0.7,
            &[
                (wave(0), 2.0),
                (wave(1), 3.0),
                (level(1), 0.6),
                (osc3::CUTOFF, 0.42),
                (osc3::RESONANCE, 0.35),
                (osc3::DECAY, 0.25),
                (osc3::SUSTAIN, 0.5),
                (osc3::RELEASE, 0.08),
            ],
        ),
        synth(
            "Chords",
            PURPLE,
            5,
            0.5,
            &[(wave(0), 2.0), (wave(1), 2.0), (level(1), 0.8), (osc3::CUTOFF, 0.62), (osc3::ATTACK, 0.04), (osc3::SUSTAIN, 0.8), (osc3::RELEASE, 0.5)],
        ),
        synth(
            "Lead",
            GREEN,
            6,
            0.5,
            &[(wave(0), 3.0), (wave(1), 2.0), (level(1), 0.5), (osc3::CUTOFF, 0.72), (osc3::RESONANCE, 0.2), (osc3::SUSTAIN, 0.6), (osc3::RELEASE, 0.25)],
        ),
        Channel { name: "Arp".into(), color: TEAL, plugin: Plugin::new(PluginKind::Pluck), insert: 7, volume: 0.6, ..Channel::default() },
    ];
    for c in channels {
        p.add_channel(c);
    }
    let ids: Vec<u32> = p.channels.iter().map(|c| c.id).collect();
    let [kick, clap, hat, open_hat, snare, bass, chords, lead, arp] = ids[..] else { return p };

    let pattern = |name: &str, color: Rgb, notes: Vec<(u32, Vec<Note>)>| Pattern { name: name.into(), color, notes: notes.into_iter().collect(), bars: 0 };
    let hats: Vec<Note> = (0..16).map(|s| note(s, 1, 60, if s % 4 == 2 { 0.8 } else { 0.4 })).collect();
    p.patterns = vec![
        pattern("Drums", RED, vec![(kick, hits(&[0, 4, 8, 12], 0.9)), (clap, hits(&[4, 12], 0.8)), (hat, hats.clone()), (open_hat, hits(&[14], 0.7))]),
        pattern(
            "Drum fill",
            ORANGE,
            vec![(kick, hits(&[0, 4, 8, 11, 14], 0.9)), (clap, hits(&[4, 12], 0.8)), (hat, hats), (snare, hits(&[10, 12, 13, 14, 15], 0.7))],
        ),
        pattern(
            "Bass",
            BLUE,
            vec![(bass, CHORDS.iter().zip(0u32..).flat_map(|((root, _), bar)| [0, 3, 6, 8, 11, 14].map(|s| note(bar * 16 + s, 2, *root, 0.85))).collect())],
        ),
        pattern("Chords", PURPLE, vec![(chords, CHORDS.iter().zip(0u32..).flat_map(|((_, tones), bar)| tones.map(|k| note(bar * 16, 15, k, 0.7))).collect())]),
        pattern(
            "Lead",
            GREEN,
            vec![(
                lead,
                [
                    (0, 4, 76),
                    (4, 2, 74),
                    (6, 2, 72),
                    (8, 6, 69),
                    (14, 2, 72),
                    (16, 4, 69),
                    (20, 2, 72),
                    (22, 2, 74),
                    (24, 8, 72),
                    (32, 4, 76),
                    (36, 4, 79),
                    (40, 4, 76),
                    (44, 4, 74),
                    (48, 6, 74),
                    (54, 2, 71),
                    (56, 8, 67),
                ]
                .map(|(s, l, k)| note(s, l, k, 0.8))
                .to_vec(),
            )],
        ),
        pattern(
            "Arp",
            TEAL,
            vec![(
                arp,
                CHORDS
                    .iter()
                    .zip(0u32..)
                    .flat_map(|((_, t), bar)| (0..16).map(move |s| note(bar * 16 + s, 1, [t[0], t[1], t[2], t[1]][s as usize % 4] + 12, 0.7)))
                    .collect(),
            )],
        ),
    ];

    for (track, (name, color)) in [("Drums", RED), ("Bass", BLUE), ("Chords", PURPLE), ("Lead", GREEN), ("Arp", TEAL)].into_iter().enumerate() {
        p.tracks[track].name = name.into();
        p.tracks[track].color = color;
    }
    let bar = p.bar_ticks();
    let mut clip = |track: usize, pattern: usize, at_bar: u32, bars: u32| {
        p.clips.push(Clip {
            track,
            start: at_bar * bar,
            len: bars * bar,
            offset: 0,
            source: ClipSource::Pattern { index: pattern },
            muted: false,
            group: 0,
            audio: Default::default(),
        })
    };
    for b in 4..16 {
        clip(0, if b % 4 == 3 { 1 } else { 0 }, b, 1);
    }
    for b in [4, 8, 12] {
        clip(1, 2, b, 4);
    }
    for b in [0, 4, 8, 12] {
        clip(2, 3, b, 4);
    }
    for b in [8, 12] {
        clip(3, 4, b, 4);
    }
    for b in [0, 8, 12] {
        clip(4, 5, b, 4);
    }

    for (i, (name, color)) in
        [("Kick", RED), ("Snare/Clap", ORANGE), ("Hats", ORANGE), ("Bass", BLUE), ("Chords", PURPLE), ("Lead", GREEN), ("Arp", TEAL)].into_iter().enumerate()
    {
        p.mixer[i + 1].name = name.into();
        p.mixer[i + 1].color = color;
    }
    // The Maximizer, looking ahead, brings the song up without clipping it: the Limiter at 3 dB
    // flattened more than one sample in a hundred against its ceiling.
    p.mixer[0].effects = vec![effect(PluginKind::Maximizer, &[("gain", 3.0), ("ceiling", -1.0), ("lookahead", 5.0)])];
    p.mixer[2].effects = vec![effect(PluginKind::Reverb, &[("wet", 0.15), ("size", 0.4)])];
    p.mixer[4].effects = vec![effect(PluginKind::Compressor, &[]), effect(PluginKind::Distortion, &[("drive", 0.12), ("level", 0.9)])];
    p.mixer[5].effects = vec![effect(PluginKind::Eq, &[("low", -6.0), ("high", 3.0)]), effect(PluginKind::Reverb, &[("wet", 0.35), ("size", 0.8)])];
    p.mixer[6].effects = vec![effect(PluginKind::Delay, &[("time", 0.75), ("wet", 0.3)]), effect(PluginKind::Reverb, &[("wet", 0.25)])];
    p.mixer[7].effects = vec![effect(PluginKind::Delay, &[("time", 0.5), ("feedback", 0.5), ("wet", 0.35)])];
    p
}
