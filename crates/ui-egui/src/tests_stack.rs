//! Stack depth of a frame. The interface runs on the main thread, which has 1 MiB on Windows, and
//! a stack that overflows ends the app with no failing test named. So the fullest frame there is
//! (every panel floating, a window for every plugin, the tool windows, the editors, the settings
//! and the song playing) is drawn here on a thread with a small stack and a telling name: a frame
//! that outgrows it kills this test, by that name. (Measured when this was written: making this
//! app and drawing these frames takes some 70 KB.)

use loopcraft_engine::{Session, prefs};
use serde_json::json;

use crate::rig::{Rig, scratch_data};
use crate::{LoopcraftApp, Panel, PluginTarget};

/// A quarter of the stack of the smallest main thread we run on.
const STACK: usize = 256 * 1024;

#[test]
fn a_frame_with_every_window_open_fits_a_small_stack() {
    let work = || {
        scratch_data();
        let mut session = Session::default();
        session.execute("file.openDemo", &json!({})).unwrap();
        session.add_sample(
            "tone.wav",
            loopcraft_dsp::AudioBuffer { sample_rate: 8000, channels: vec![(0..4000).map(|i| (i as f32 * 0.3).sin() * 0.5).collect()] },
        );
        for kind in ["sampler", "slicer", "granular", "sound-font", "wavetable", "additive", "strings"] {
            session.execute("channel.add", &json!({"kind": kind, "sample": "tone.wav"})).unwrap();
        }
        for kind in ["parametric-eq", "analyser", "loudness", "tuner", "convolution", "multiband", "vocoder", "maximizer"] {
            session.execute("mixer.addEffect", &json!({"insert": 1, "kind": kind})).unwrap();
        }
        session.execute("automation.add", &json!({"target": {"type": "tempo"}, "place": true, "points": [[0, 0.2], [384, 0.8]]})).unwrap();
        let channels = session.project.channels.clone();
        let mut rig = Rig::hosted(session, 0.25, LoopcraftApp::with_custom_chrome);
        let app = rig.h.state_mut();
        for (command, params) in [
            ("transport.mode", json!({"mode": "song"})),
            ("view.pianoRoll", json!({"open": true})),
            ("view.channelSettings", json!({"open": true})),
            ("tools.riffMachine", json!({})),
            ("audio.edit", json!({"channel": channels.len() - 7})),
            ("automation.edit", json!({"automation": 0})),
            ("automation.props", json!({"automation": 0})),
            ("transport.play", json!({})),
        ] {
            app.session.execute(command, &params).unwrap_or_else(|e| panic!("{command}: {e}"));
        }
        for panel in Panel::ALL {
            *app.floating(panel) = true;
        }
        for channel in &channels {
            app.open_plugin(PluginTarget::Channel(channel.id));
        }
        (0..8).for_each(|slot| app.open_plugin(PluginTarget::Effect(1, slot)));
        let view = &mut app.session.view;
        let tools = &mut view.tools;
        (tools.generators, tools.effects, tools.performance, tools.toolbars, tools.log) = (true, true, true, true, true);
        (view.remote_control, view.touch_controller, view.about, view.control_creator) = (true, true, true, true);
        let mut most = 0;
        for tab in prefs::Tab::ALL {
            rig.h.state_mut().session.view.settings = Some(tab);
            rig.frames(3);
            most = most.max(rig.send("ui.widgets", json!({})).as_array().map_or(0, Vec::len));
        }
        (most, rig.app().plugin_windows.len())
    };
    let thread = std::thread::Builder::new().name("a frame of every window on a 256 KB stack".into()).stack_size(STACK);
    let (controls, plugins) = thread.spawn(work).unwrap().join().unwrap();
    assert!(controls > 1000 && plugins > 20, "the frame was a full one: {controls} controls, {plugins} plugin windows");
}
