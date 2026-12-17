//! Input monitoring: the live input reaches the output through its track's effects and fader,
//! nothing of it leaks while it is off, the ring loses its oldest sound and nothing else, and none
//! of it allocates.

use super::*;
use loopcraft_project::{EffectSlot, Plugin, PluginKind};

const BLOCK: usize = 256;

/// A renderer on a project that plays nothing, with a delay on mixer track 1 at half level.
fn quiet() -> Renderer {
    let mut p = Project::default();
    p.mixer[1].effects = vec![EffectSlot { plugin: Plugin::new(PluginKind::Delay), ..EffectSlot::default() }];
    p.mixer[1].volume = 0.5;
    Renderer::new(Arc::new(p), Arc::new(SampleBank::new()), 48000.0)
}

/// The left side of the next `blocks` blocks, the input handing over `input` (a frame's level per
/// frame) a block ahead of each, as a device's callbacks would.
fn played(r: &mut Renderer, blocks: usize, mut input: impl FnMut(usize) -> f32) -> Vec<f32> {
    let (ring, mut out, mut buf) = (r.monitor_ring(), Vec::new(), [0.0f32; BLOCK * 2]);
    for block in 0..blocks {
        for frame in 0..BLOCK {
            let level = input(block * BLOCK + frame);
            ring.push(level, level);
        }
        r.render(&mut buf);
        out.extend(buf.as_chunks::<2>().0.iter().map(|f| f[0]));
    }
    out
}

#[test]
fn the_monitored_input_plays_through_its_track_one_block_late_and_not_at_all_when_off() {
    let click = |frame: usize| if frame == 10 { 0.8 } else { 0.0 };
    // Off: the ring fills and nothing of it is heard.
    let mut r = quiet();
    assert!(played(&mut r, 8, click).iter().all(|s| *s == 0.0));

    // Into the master: as it came, once two blocks waited, so one block late.
    r.set_monitor(Some(0));
    let out = played(&mut r, 8, click);
    let at = out.iter().position(|s| *s != 0.0);
    assert_eq!((at, out[BLOCK + 10]), (Some(BLOCK + 10), 0.8), "what waited while it was off is not played");
    assert!(out.iter().enumerate().all(|(n, s)| n == BLOCK + 10 || *s == 0.0));

    // Into track 1: at its fader's level, and its delay answers.
    let mut r = quiet();
    r.set_monitor(Some(1));
    let out = played(&mut r, 400, click);
    assert_eq!(out.iter().position(|s| *s != 0.0), Some(BLOCK + 10));
    assert!(out[BLOCK + 10] > 0.0 && out[BLOCK + 10] <= 0.4, "the click at half level: {}", out[BLOCK + 10]);
    let echo = out[BLOCK + 11..].iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
    assert!(echo > 1e-3, "the delay's echoes peak at {echo}");
    // A track that is not there is the master; off again, the rest of the ring is let go.
    r.set_monitor(Some(999));
    assert!(played(&mut r, 4, |_| 0.25).contains(&0.25));
    r.set_monitor(None);
    assert!(played(&mut r, 400, |_| 0.25)[300 * BLOCK..].iter().all(|s| s.abs() < 1e-4), "nothing but the echoes dying away");
}

#[test]
fn a_ring_that_overflows_or_runs_dry_loses_sound_and_nothing_else() {
    let ring = MonitorRing::new(8);
    assert!(ring.is_empty() && ring.pop().is_none());
    // Twenty frames into room for eight: the last eight are left, oldest first.
    for n in 0..20 {
        ring.push(n as f32 / 100.0, 0.0);
    }
    assert_eq!(ring.len(), 8);
    let left: Vec<f32> = std::iter::from_fn(|| ring.pop()).map(|f| f.0).collect();
    assert_eq!(left, (12..20).map(|n| n as f32 / 100.0).collect::<Vec<_>>());
    // What is no sound is made safe on the way out.
    ring.push(f32::NAN, 7.0);
    ring.push(f32::NEG_INFINITY, -7.0);
    assert_eq!((ring.pop(), ring.pop(), ring.pop()), (Some((0.0, 1.0)), Some((0.0, -1.0)), None));

    // An input that stops: the block it ran dry in ends in silence, and playing waits for two blocks again.
    let mut r = quiet();
    r.set_monitor(Some(0));
    played(&mut r, 4, |_| 0.5);
    let mut buf = [0.0f32; BLOCK * 2];
    r.render(&mut buf);
    r.render(&mut buf);
    assert!(buf.iter().all(|s| *s == 0.0));
    let out = played(&mut r, 3, |_| 0.5);
    assert!(out[..BLOCK].iter().all(|s| *s == 0.0) && out[BLOCK..].iter().all(|s| *s == 0.5));
    // An output that stalls while the input runs on: no more than the ring holds comes back.
    let ring = r.monitor_ring();
    (0..RING_FRAMES * 3).for_each(|_| ring.push(0.1, 0.1));
    assert_eq!(ring.len(), RING_FRAMES);
    r.render(&mut buf);
    assert!(buf.iter().all(|s| *s == 0.1));
}

#[test]
fn an_output_opened_again_at_the_same_rate_is_no_later_than_before() {
    let mut r = quiet();
    r.set_monitor(Some(0));
    played(&mut r, 8, |_| 0.0);
    // The output is gone and the input runs on, until the ring is full.
    let ring = r.monitor_ring();
    (0..RING_FRAMES * 3).for_each(|_| ring.push(0.1, 0.1));
    let staged = r.basis().retune(48000.0);
    drop(r.install(staged));
    let out = played(&mut r, 8, |frame| if frame == 10 { 0.8 } else { 0.0 });
    assert_eq!(out.iter().position(|s| *s != 0.0), Some(BLOCK + 10), "one block late, and nothing of the outage");
}

#[test]
fn monitoring_allocates_nothing() {
    let mut r = quiet();
    r.set_monitor(Some(1));
    played(&mut r, 64, |frame| (frame as f32 * 0.05).sin() * 0.5);
    let warm = (r.load.allocations, r.held());
    let out = played(&mut r, 512, |frame| (frame as f32 * 0.05).sin() * 0.5);
    assert!(out.iter().any(|s| s.abs() > 0.1));
    assert_eq!((r.load.allocations, r.held()), warm);
}
