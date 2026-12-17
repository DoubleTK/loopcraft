//! A note's own release: it makes its instrument's release longer or shorter for that note, on
//! the instruments with a release stage, and leaves one without a release sounding as it did.

use super::*;
use loopcraft_project::{Channel, Clip, Note, Plugin, PluginKind};

const SR: u32 = 24000;

/// `kind` (its parameters `set`, by id) playing a quarter of a second of one note of release
/// `release` at 120 BPM, and what rings after it.
fn render(kind: PluginKind, set: &[(&str, f32)], release: f32) -> Vec<f32> {
    let mut p = Project { tempo: 120.0, ..Project::default() };
    p.patterns[0].notes.clear();
    let mut plugin = Plugin::new(kind);
    plugin.sample = "noise".into();
    for (id, value) in set {
        plugin.set(kind.param_index(id).unwrap_or_else(|| panic!("{kind:?} {id}")), *value);
    }
    let ch = p.add_channel(Channel { plugin, ..Channel::default() }).unwrap();
    let id = p.channels[ch].id;
    p.patterns[0].notes.insert(id, vec![Note { key: 60, start: 0, len: 48, release, ..Note::default() }]);
    p.clips.push(Clip { track: 0, start: 0, len: 96, offset: 0, source: ClipSource::Pattern { index: 0 }, muted: false, group: 0, audio: Default::default() });
    let mut bank = SampleBank::new();
    // Two seconds of white noise for the sampler.
    let mut x = 1u32;
    let noise = (0..2 * SR).map(|_| {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (x >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    });
    bank.insert("noise".into(), Arc::new(AudioBuffer { sample_rate: SR, channels: vec![noise.collect()] }));
    let out = render_offline(Arc::new(p), Arc::new(bank), SR, PlayMode::Song, 3.0).channels[0].clone();
    assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.0), "{kind:?}");
    out
}

/// The energy from `from` to `to` seconds.
fn energy(left: &[f32], from: f32, to: f32) -> f32 {
    let (a, b) = ((from * SR as f32) as usize, (to * SR as f32) as usize);
    left.get(a..b.min(left.len())).map_or(0.0, |part| part.iter().map(|s| s * s).sum())
}

#[test]
fn a_notes_release_makes_its_instruments_release_longer_or_shorter() {
    // A fifth of a second of release, from the end of the note at a quarter of a second. The
    // Sampler plays its own envelope (`Stages`) once it holds or its curve is linear, and the
    // shared one (`Env`) else.
    let sampler = |more: &[(&'static str, f32)]| [&[("one_shot", 0.0), ("release", 0.2)][..], more].concat();
    for (kind, set) in [
        (PluginKind::TripleOsc, vec![("release", 0.2)]),
        (PluginKind::Sampler, sampler(&[])),
        (PluginKind::Sampler, sampler(&[("hold", 0.01)])),
        (PluginKind::Sampler, sampler(&[("curve", 1.0)])),
    ] {
        let ring = |release: f32| energy(&render(kind, &set, release), 0.3, 0.9);
        let (short, own, long) = (ring(-1.0), ring(0.0), ring(1.0));
        assert!(short < own * 0.5 && own < long * 0.5, "{kind:?} {set:?}: {short} {own} {long}");
        // As it is held, the note sounds as it did.
        let held = |release: f32| energy(&render(kind, &set, release), 0.05, 0.2);
        assert!((held(1.0) - held(0.0)).abs() <= held(0.0) * 1e-3, "{kind:?} {set:?}");
    }
}

#[test]
fn an_instrument_without_a_release_takes_no_notice_of_a_notes() {
    let plain = render(PluginKind::DrumSynth, &[], 0.0);
    assert_eq!(render(PluginKind::DrumSynth, &[], 1.0), plain);
    assert_eq!(render(PluginKind::DrumSynth, &[], -1.0), plain);
}
