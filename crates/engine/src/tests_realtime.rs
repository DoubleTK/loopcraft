//! The demo song on the realtime path: its render bit for bit, and that playing it and editing
//! it allocates nothing where the audio callback would have to wait for it.

use std::sync::Arc;

use loopcraft_audio::{PlayMode, Renderer, SampleBank, fingerprint, render_offline, song_secs};
use serde_json::json;

use crate::Session;

/// The fingerprint of the demo song's offline render, last re-taken when First Light's master
/// became the Maximizer. Sines and exponentials come from the platform's maths library, so the last bit
/// is only the same where it was taken.
const DEMO: u64 = 0x9596_7d46_2757_c9be;
const PINNED: bool = cfg!(all(target_os = "windows", target_arch = "x86_64"));

#[test]
fn the_demo_song_renders_what_it_did_bit_for_bit() {
    let out = render_offline(Arc::new(crate::demo::project()), Arc::new(SampleBank::new()), 22050, PlayMode::Song, 1.0);
    assert!(out.peak() > 0.1 && out.channels.iter().flatten().all(|s| s.is_finite()));
    assert!(!PINNED || fingerprint(&out) == DEMO, "{:#018x}", fingerprint(&out));
}

#[test]
fn the_demo_song_is_not_clipped_by_its_master() {
    // A master that clips flattens the loudest moments against its ceiling: many samples sit on
    // the peak. A limiter that comes down in time leaves only the odd one there.
    let out = render_offline(Arc::new(crate::demo::project()), Arc::new(SampleBank::new()), 44100, PlayMode::Song, 1.0);
    let peak = out.peak();
    let total = out.channels.iter().map(Vec::len).sum::<usize>();
    let flat = out.channels.iter().flatten().filter(|s| s.abs() >= peak * 0.9999).count();
    assert!(peak > 0.5 && flat * 2000 < total, "{flat} of {total} samples at the peak of {peak}");
}

#[test]
fn the_demo_song_plays_without_an_allocation_once_it_is_warm() {
    const SR: f32 = 8000.0;
    let project = Arc::new(crate::demo::project());
    let song = (song_secs(&project, f64::from(project.song_len())) * f64::from(SR)) as usize;
    for block in [64, 256, 1024] {
        let mut r = Renderer::new(project.clone(), Arc::new(SampleBank::new()), SR);
        r.mode = PlayMode::Song;
        r.play();
        let mut buf = vec![0.0f32; block * 2];
        let mut play = |r: &mut Renderer, frames: usize| (0..frames / block).for_each(|_| r.render(&mut buf));
        // Once round and a bar into the next: every note has sounded, over the tail of the round before.
        play(&mut r, song + song / 8);
        let warm = r.load.allocations;
        play(&mut r, song);
        assert_eq!(r.load.allocations, warm, "{block} frames a block");
        assert!(r.playing && r.load.contended == 0);
    }
}

#[test]
fn an_edit_reaches_the_renderer_staged() {
    let mut s = Session::new(crate::demo::project());
    s.execute("transport.play", &json!({})).unwrap();
    let mut block = [0.0f32; 512];
    let mut play = |s: &Session| (0..200).for_each(|_| s.with_renderer(|r| r.render(&mut block)));
    play(&s);
    let warm = s.with_renderer(|r| r.load.allocations);
    // New effects, a new mixer track's worth of routing, parameter edits: none of it is made by the render.
    s.execute("mixer.addEffect", &json!({"insert": 2, "kind": "delay"})).unwrap();
    s.execute("mixer.addEffect", &json!({"insert": 3, "kind": "convolution"})).unwrap();
    s.execute("transport.tempo", &json!({"bpm": 99})).unwrap();
    play(&s);
    assert_eq!(s.with_renderer(|r| (r.load.allocations, r.playing)), (warm, true));
    let audio = &s.execute("view.performanceMonitor", &json!({})).unwrap()["audio"];
    assert_eq!((&audio["allocations"], &audio["contended"]), (&json!(warm), &json!(0)));
}
