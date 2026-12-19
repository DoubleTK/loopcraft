//! Time signature changes along the song: the metronome and the count-in go by the bar map.

use super::*;
use loopcraft_project::{Clip, Marker};

const SR: f32 = 8000.0;
/// Frames a quarter note at 120 BPM.
const QUARTER: usize = 4000;

/// A song of 1920 ticks at 120 BPM with the given signature changes.
fn song(changes: &[(Tick, u32, u32)]) -> Renderer {
    let mut p = Project { tempo: 120.0, ..Project::default() };
    p.clips.push(Clip {
        track: 0,
        start: 0,
        len: 1920,
        offset: 0,
        source: ClipSource::Pattern { index: 0 },
        muted: false,
        group: 0,
        audio: Default::default(),
    });
    p.markers = changes.iter().map(|&(tick, n, d)| Marker::signature(tick, n, d)).collect();
    let mut r = Renderer::new(Arc::new(p), Arc::new(SampleBank::new()), SR);
    (r.mode, r.metronome) = (PlayMode::Song, true);
    r
}

/// Two bars each of 4/4, 3/4 and 6/8.
fn changing() -> Renderer {
    song(&[(768, 3, 4), (1344, 6, 8)])
}

/// The frame and the accent of every click of `frames` of playback.
fn clicks(r: &mut Renderer, frames: usize) -> Vec<(usize, bool)> {
    block_clicks(r, frames, 512, 120.0)
}

fn block_clicks(r: &mut Renderer, frames: usize, block: usize, bpm: f32) -> Vec<(usize, bool)> {
    let (project, tps) = (r.project.clone(), r.ticks_per_sample(bpm));
    let mut heard = Vec::new();
    for from in (0..frames).step_by(block) {
        r.advance(&project.channels, block.min(frames - from), tps);
        heard.extend(r.clicks.drain(..).map(|c| (from + c.0, c.2 > 1000.0)));
    }
    heard
}

#[test]
fn the_metronome_follows_each_signature_of_the_song() {
    let mut r = changing();
    r.play();
    // (Short of the song's end by a hair: the click of the bar after it belongs to the next round.)
    let heard = clicks(&mut r, 20 * QUARTER - 8);
    // Eight quarters, six quarters, then twelve eighths: a click on each, high on the first of a bar.
    let beats = (0..8).map(|n| (n * QUARTER, n % 4 == 0)).chain((0..6).map(|n| ((8 + n) * QUARTER, n % 3 == 0)));
    let beats: Vec<(usize, bool)> = beats.chain((0..12).map(|n| (14 * QUARTER + n * QUARTER / 2, n % 6 == 0))).collect();
    assert_eq!(heard.len(), beats.len(), "{heard:?}");
    assert!(heard.iter().zip(&beats).all(|(heard, beat)| heard.0.abs_diff(beat.0) < 4 && heard.1 == beat.1), "{heard:?}");
    // A signature marker that changes nothing changes no click.
    let (mut plain, mut same) = (song(&[]), song(&[(768, 4, 4)]));
    plain.play();
    same.play();
    assert_eq!(clicks(&mut plain, 24 * QUARTER), clicks(&mut same, 24 * QUARTER));
}

#[test]
fn the_count_in_is_a_bar_of_the_signature_at_the_playhead() {
    for (at, ticks, beats) in [(0.0, 384.0, 4), (800.0, 288.0, 3), (1400.0, 288.0, 6)] {
        let mut r = changing();
        r.lead_in = LeadIn::Count;
        r.seek(at);
        r.play();
        assert_eq!(r.lead, Some(ticks), "from {at}");
        let frames = (ticks / r.ticks_per_sample(120.0)) as usize;
        let heard = clicks(&mut r, frames);
        assert_eq!((heard.len(), heard.iter().filter(|c| c.1).count(), heard[0]), (beats, 1, (0, true)), "from {at}: {heard:?}");
        assert!(r.pos_ticks() - at < 4.0, "the song waited the count out");
    }
    // Inside a pattern the count and the clicks are the base signature's, wherever the song's change.
    let mut r = changing();
    (r.mode, r.lead_in) = (PlayMode::Pattern(0), LeadIn::Count);
    r.seek(300.0);
    r.play();
    assert_eq!(r.lead, Some(384.0));
}

#[test]
fn a_count_in_of_two_bars_in_three_four_clicks_six_times_then_the_song_starts_where_it_stood() {
    for (rate, bpm, block, quarter) in [(SR, 120.0, 512, QUARTER), (44100.0, 63.0, 1000, 42000)] {
        let mut r = song(&[(0, 3, 4)]);
        r.set_sample_rate(rate);
        (r.lead_in, r.count_bars) = (LeadIn::Count, 2);
        r.seek(288.0);
        r.play();
        assert_eq!(r.lead, Some(576.0));
        // Six counted beats, high on each bar, then the song's own downbeat where it stood.
        let heard = block_clicks(&mut r, 6 * quarter + 100, block, bpm);
        assert_eq!(heard.len(), 7, "{heard:?}");
        for (n, (frame, high)) in heard.into_iter().enumerate() {
            assert!(frame.abs_diff(n * quarter) <= 1, "beat {n} at frame {frame}");
            assert_eq!(high, n % 3 == 0);
        }
        assert!(r.leading() == LeadIn::None && (288.0..292.0).contains(&r.pos_ticks()), "the song moves from where it stood: {}", r.pos_ticks());
    }
    // Bars set to none count one.
    let mut r = song(&[(0, 3, 4)]);
    (r.lead_in, r.count_bars) = (LeadIn::Count, 0);
    r.play();
    assert_eq!(r.lead, Some(288.0));
}

#[test]
fn a_song_that_changes_metre_allocates_nothing_and_sounds_like_one_that_does_not() {
    let mut r = changing();
    r.play();
    let mut out = vec![0.0; 2 * 512];
    let mut round = |r: &mut Renderer| (0..80).for_each(|_| r.render(&mut out));
    round(&mut r);
    let warm = (r.load.allocations, r.held());
    round(&mut r);
    assert_eq!((r.load.allocations, r.held()), warm, "twice round the song and nothing was made");
    // The same song with a marker that restates 4/4 is the plain song to the bit, clicks and all.
    let render = |changes: &[(Tick, u32, u32)]| {
        let mut r = song(changes);
        r.play();
        let mut out = vec![0.0; 2 * 24 * QUARTER];
        r.render(&mut out);
        out
    };
    let (plain, same, changed) = (render(&[]), render(&[(768, 4, 4)]), render(&[(768, 3, 4), (1344, 6, 8)]));
    assert!(plain == same && plain != changed);
    assert!(changed.iter().all(|s| s.is_finite() && s.abs() <= 1.0) && changed.iter().any(|s| s.abs() > 0.05));
}
