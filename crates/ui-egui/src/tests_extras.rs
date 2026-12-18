//! The playlist's track heights by Alt+wheel, its right-button sweep, marker lane and overview; the browser's
//! favourites, tags, Back and Collapse all; the shared menu row; and the Stop button's menu.

use egui::{Rect, pos2, vec2};
use loopcraft_engine::{Session, library};
use serde_json::json;

use crate::rig::{Rig, scratch_data};
use crate::widgets::{self, Mark, MenuRow};

/// A sixtieth of a second a frame: the notches of one request are one turn of the wheel.
const STEP: f32 = 1.0 / 60.0;

fn heights(rig: &Rig) -> Vec<f32> {
    rig.app().session.project.tracks.iter().map(|track| track.height).collect()
}

#[test]
fn alt_wheel_sets_a_tracks_height_one_undo_step_a_turn_and_a_short_track_keeps_one_line() {
    let mut rig = Rig::with(Session::default(), STEP);
    let name = rig.rect("playlist.track2.name").center();
    // Three notches up over the header: 18 points taller, one undo step.
    rig.send("ui.scroll", json!({"x": name.x, "y": name.y, "dy": 120.0, "alt": true}));
    assert_eq!(heights(&rig)[1..4], [48.0, 66.0, 48.0]);
    rig.run("edit.undo", json!({}));
    assert!(heights(&rig).iter().all(|h| *h == 48.0));
    // Over the grid too, and without Alt the wheel scrolls instead.
    let grid = rig.rect("playlist.grid");
    let row = pos2(grid.center().x, rig.rect("playlist.track0.name").center().y);
    rig.send("ui.scroll", json!({"x": row.x, "y": row.y, "dy": -40.0, "alt": true}));
    assert_eq!(heights(&rig)[0], 42.0);
    rig.send("ui.scroll", json!({"x": row.x, "y": row.y, "dy": -40.0}));
    assert_eq!(heights(&rig)[0], 42.0, "no Alt, no height");
    rig.send("ui.scroll", json!({"x": row.x, "y": row.y, "dy": 400.0}));
    // Alt+Shift: every track, to the height of the one under the pointer and a notch more; held to the least.
    rig.send("ui.scroll", json!({"x": name.x, "y": name.y, "dy": 40.0, "alt": true, "shift": true}));
    assert!(heights(&rig).iter().all(|h| *h == 54.0), "{:?}", heights(&rig));
    rig.run("playlist.trackHeight", json!({"height": 54.0}));
    let top = rig.rect("playlist.track0.name").center();
    rig.send("ui.scroll", json!({"x": top.x, "y": top.y, "dy": -40.0 * 10.0, "alt": true}));
    assert_eq!(heights(&rig)[0], 16.0);

    // Under 40 points a track keeps its name and mute light on one line: the second line goes.
    rig.run("playlist.trackHeight", json!({"track": 0, "height": 30.0}));
    rig.frames(2);
    assert!(!rig.has("playlist.track0.more") && !rig.has("playlist.track0.arm") && rig.has("playlist.track0.mute"));
    assert!(rig.has("playlist.track1.more") && rig.has("playlist.track1.arm"));
    let (short, tall) = (rig.rect("playlist.track0.name"), rig.rect("playlist.track1.name"));
    assert_eq!(tall.width() - short.width(), 20.0, "the name gives the mute light 26 points of the header, not 6");
    // The menu key opens the track's menu, whose heights are the named ones.
    rig.click("playlist.track1.more");
    rig.click("playlist.track1.menu.height");
    rig.click("playlist.track1.menu.large");
    assert_eq!(heights(&rig)[1], 80.0);
}

#[test]
fn a_right_button_drag_deletes_every_clip_it_crosses_in_one_undo_step() {
    let mut session = Session::default();
    // Ten seconds of a tone, for an audio clip with a gain handle.
    let tone = (0..80_000).map(|i| (i as f32 * 0.05).sin() * 0.4).collect();
    session.add_sample("take.wav", loopcraft_dsp::AudioBuffer { sample_rate: 8000, channels: vec![tone] });
    let channel = session.execute("channel.add", &json!({"kind": "sampler", "sample": "take.wav"})).unwrap()["channel"].clone();
    for (track, start) in [(0, 0), (0, 384), (0, 768), (1, 384)] {
        session.execute("playlist.addClip", &json!({"track": track, "start": start})).unwrap();
    }
    session.execute("playlist.addClip", &json!({"audio": channel, "track": 2, "start": 0, "len": 768})).unwrap();
    let mut rig = Rig::with(session, STEP);
    let clips = |rig: &Rig| rig.app().session.project.clips.iter().map(|c| (c.track, c.start)).collect::<Vec<_>>();
    let history = |rig: &Rig| rig.app().session.history().0.len();
    let drag_in = |rig: &mut Rig, from: egui::Pos2, to: egui::Pos2, steps: u32| {
        rig.send("ui.drag", json!({"from": [from.x, from.y], "to": [to.x, to.y], "steps": steps, "button": "secondary"}));
    };
    let right_drag = |rig: &mut Rig, from: egui::Pos2, to: egui::Pos2| drag_in(rig, from, to, 16);
    let (first, last) = (rig.rect("playlist.clip0"), rig.rect("playlist.clip2"));
    // Over empty space it neither deletes nor draws, whatever the tool in hand (the pencil, here).
    let empty = pos2(last.right() + 20.0, rig.rect("playlist.track2.name").center().y);
    let before = history(&rig);
    right_drag(&mut rig, empty, empty + vec2(200.0, 0.0));
    assert_eq!((clips(&rig).len(), history(&rig)), (5, before));
    assert!(rig.app().session.project.markers.is_empty());
    // Along the first track: its three clips go, the others stay.
    right_drag(&mut rig, first.left_center() + vec2(4.0, 0.0), last.right_center() - vec2(4.0, 0.0));
    assert_eq!(clips(&rig), [(1, 384), (2, 0)], "{}", rig.app().status);
    assert_eq!(history(&rig), before + 1, "the whole drag is one undo step");
    rig.run("edit.undo", json!({}));
    assert_eq!(clips(&rig).len(), 5);

    // Erasing a clip ahead of the selection lets go of it: the indexes it named have moved.
    rig.h.state_mut().playlist.selected = vec![2];
    right_drag(&mut rig, first.left_center() + vec2(4.0, 0.0), first.center());
    assert_eq!((clips(&rig).len(), rig.app().playlist.selected.clone()), (4, vec![]));
    rig.run("edit.undo", json!({}));

    // One quick movement that starts and ends beside a clip still takes it.
    let lone = rig.rect("playlist.clip3");
    drag_in(&mut rig, lone.left_center() - vec2(30.0, 0.0), lone.right_center() + vec2(30.0, 0.0), 1);
    assert_eq!(clips(&rig), [(0, 0), (0, 384), (0, 768), (2, 0)], "{}", rig.app().status);
    rig.run("edit.undo", json!({}));

    // Scrolled so that the clip lies behind the track's header, a drag into the header leaves it be.
    let (grid, ppt) = (rig.rect("playlist.grid"), rig.app().playlist.px_per_tick);
    rig.h.state_mut().playlist.scroll = 768.0 + 20.0 / ppt;
    rig.frames(2);
    let header = rig.rect("playlist.track1.name").center();
    assert!(header.x < grid.left() - 20.0 && rig.app().playlist.scroll == 768.0 + 20.0 / ppt && !rig.has("playlist.clip3"));
    right_drag(&mut rig, pos2(grid.left() + 20.0, header.y), header);
    assert_eq!(clips(&rig).len(), 5, "{}", rig.app().status);
    rig.h.state_mut().playlist.scroll = 0.0;
    rig.frames(2);

    // From an audio clip's gain handle the drag erases too and leaves the gain alone. The handle
    // goes with its clip, and the drag goes on to take the clip it crosses after, on the fourth track.
    rig.run("playlist.addClip", json!({"track": 3, "start": 192}));
    let handle = rig.rect("playlist.clip4.gain").center();
    // Just before it, a drag on the grid takes the first clip: an undo step of its own.
    right_drag(&mut rig, first.left_center() + vec2(4.0, 0.0), first.center());
    right_drag(&mut rig, handle, handle + vec2(0.0, 120.0));
    assert_eq!(clips(&rig), [(0, 384), (0, 768), (1, 384)], "{}", rig.app().status);
    rig.run("edit.undo", json!({}));
    assert_eq!(clips(&rig), [(0, 384), (0, 768), (1, 384), (2, 0), (3, 192)], "one undo takes back the second drag alone");
    assert_eq!(rig.app().session.project.clips[3].audio.gain, 0.0);
    rig.run("edit.undo", json!({}));
    assert_eq!(clips(&rig).len(), 6);

    // Escape calls the sweep off: the clip crossed after it, with the button still held, stays.
    let lone = rig.rect("playlist.clip3");
    let (from, to) = (lone.left_center() - vec2(30.0, 0.0), lone.right_center() + vec2(30.0, 0.0));
    let right =
        |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE };
    let escape = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    let before = history(&rig);
    for events in [
        vec![egui::Event::PointerMoved(from), right(from, true)],
        vec![egui::Event::PointerMoved(from - vec2(12.0, 0.0))],
        vec![escape],
        vec![egui::Event::PointerMoved(to)],
    ] {
        rig.h.input_mut().events.extend(events);
        rig.h.step();
    }
    assert!(rig.has("playlist.grid"), "the playlist is still shown");
    rig.h.input_mut().events.push(right(to, false));
    rig.frames(3);
    assert_eq!((clips(&rig).len(), history(&rig)), (6, before), "{}", rig.app().status);

    // Pressed, moved and let go all in one frame: a sweep all the same.
    let all_but_lone = [(0, 0), (0, 384), (0, 768), (2, 0), (3, 192)];
    rig.h.input_mut().events.extend([
        egui::Event::PointerMoved(from),
        right(from, true),
        egui::Event::PointerMoved(lone.center()),
        egui::Event::PointerMoved(to),
        right(to, false),
    ]);
    rig.frames(3);
    assert_eq!(clips(&rig), all_but_lone, "{}", rig.app().status);
    rig.run("edit.undo", json!({}));

    // Let go on the clip, further than a click may go and with no move before: that is the
    // sweep's, not a right-click on the clip as well (which would take the clip that moved into
    // its place).
    rig.h.input_mut().events.extend([egui::Event::PointerMoved(from), right(from, true)]);
    rig.h.step();
    rig.h.input_mut().events.push(right(lone.center(), false));
    rig.frames(3);
    assert_eq!(clips(&rig), all_but_lone, "{}", rig.app().status);
    rig.run("edit.undo", json!({}));
    assert_eq!(clips(&rig).len(), 6);

    // A right-click on a clip still deletes it alone.
    rig.click_at(rig.rect("playlist.clip3").center(), json!({"button": "secondary"}));
    assert_eq!(clips(&rig).len(), 5);
}

/// Three clips along the first track, the floating mixer over the last of them: the rig and the
/// first and last clips' rects.
fn last_clip_under_the_mixer() -> (Rig, egui::Rect, egui::Rect) {
    let mut rig = Rig::with(Session::default(), STEP);
    for start in [0, 384, 1152] {
        rig.run("playlist.addClip", json!({"track": 0, "start": start}));
    }
    let (first, covered) = (rig.rect("playlist.clip0"), rig.rect("playlist.clip2"));
    // The mixer floats over the playlist, its left edge in the gap before the last clip.
    let layer = crate::Panel::Mixer.layer();
    let app = rig.h.state_mut();
    (app.session.view.mixer, *app.floating(crate::Panel::Mixer)) = (true, true);
    app.win_frame(crate::Panel::Mixer).rect = Some([0.0, 0.0, 600.0, 400.0]);
    rig.frames(3);
    let placed = rig.h.ctx.memory(|m| m.area_rect(layer.id)).expect("the mixer floats");
    let to = pos2(covered.left() - 10.0, first.top() - 40.0) - placed.min;
    rig.h.state_mut().win_frame(crate::Panel::Mixer).rect = Some([to.x, to.y, 600.0, 400.0]);
    rig.frames(3);
    assert_eq!(rig.h.ctx.layer_id_at(covered.center()), Some(layer), "the last clip is under the mixer");
    let playlist = rig.h.ctx.layer_id_at(first.center());
    assert!(playlist.is_some() && playlist != Some(layer), "the first clip shows");
    (rig, first, covered)
}

#[test]
fn a_right_button_drag_leaves_the_clips_a_window_over_the_playlist_covers() {
    let (mut rig, first, covered) = last_clip_under_the_mixer();
    // From the first clip on along the track, into the mixer and across the clip it covers.
    let (from, end) = (first.left_center() + vec2(4.0, 0.0), covered.right_center() - vec2(4.0, 0.0));
    rig.send("ui.drag", json!({"from": [from.x, from.y], "to": [end.x, end.y], "steps": 16, "button": "secondary"}));
    let clips: Vec<_> = rig.app().session.project.clips.iter().map(|c| (c.track, c.start)).collect();
    assert_eq!(clips, [(0, 1152)], "{}", rig.app().status);
}

/// A right-button drag takes the clips it crossed and no others: not the rest of their clip
/// group, here one a window covers.
#[test]
fn a_right_button_drag_leaves_a_covered_clip_of_the_group_it_crosses() {
    let (mut rig, first, _) = last_clip_under_the_mixer();
    rig.run("options.groups", json!({"on": true}));
    rig.run("playlist.group", json!({"clips": [0, 2]}));
    let (from, end) = (first.left_center() + vec2(4.0, 0.0), first.right_center() - vec2(4.0, 0.0));
    rig.send("ui.drag", json!({"from": [from.x, from.y], "to": [end.x, end.y], "steps": 8, "button": "secondary"}));
    let clips: Vec<_> = rig.app().session.project.clips.iter().map(|c| (c.track, c.start)).collect();
    assert_eq!(clips, [(0, 384), (0, 1152)], "{}", rig.app().status);
}

/// The Delete tool's drag takes the groups of the clips it crosses, as its click does; the right
/// button's takes the crossed clips alone. Each in one undo step.
#[test]
fn a_delete_tool_drag_takes_the_group_and_a_right_button_drag_the_clip() {
    let mut rig = Rig::with(Session::default(), STEP);
    for start in [0, 384, 768] {
        rig.run("playlist.addClip", json!({"track": 0, "start": start}));
    }
    rig.run("options.groups", json!({"on": true}));
    rig.run("playlist.group", json!({"clips": [0, 2]}));
    rig.frames(2);
    let first = rig.rect("playlist.clip0");
    let (from, to) = (first.left_center() + vec2(4.0, 0.0), first.right_center() - vec2(4.0, 0.0));
    let starts = |rig: &Rig| rig.app().session.project.clips.iter().map(|c| c.start).collect::<Vec<_>>();
    let history = |rig: &Rig| rig.app().session.history().0.len();
    rig.send("ui.click", json!({"id": "playlist.tool.delete"}));
    let before = history(&rig);
    rig.send("ui.drag", json!({"from": [from.x, from.y], "to": [to.x, to.y], "steps": 8}));
    assert_eq!((starts(&rig), history(&rig)), (vec![384], before + 1), "{}", rig.app().status);
    rig.run("edit.undo", json!({}));
    rig.send("ui.drag", json!({"from": [from.x, from.y], "to": [to.x, to.y], "steps": 8, "button": "secondary"}));
    assert_eq!((starts(&rig), history(&rig)), (vec![384, 768], before + 1), "{}", rig.app().status);
}

/// A batch of input as a window hands it over, each click and drag in it taken in turn; before
/// each frame after the first, `between`.
fn batch(rig: &mut Rig, events: Vec<egui::Event>, mut between: impl FnMut(&mut Rig)) {
    let mut events = rig.h.state_mut().pace_input(events);
    loop {
        rig.h.input_mut().events.extend(events);
        rig.h.step();
        if !rig.app().input_waits() {
            break;
        }
        between(rig);
        events = rig.h.state_mut().pace_input(Vec::new());
    }
    rig.frames(3);
}

#[test]
fn a_batch_of_input_keeps_the_page_it_came_on_and_the_keys_each_press_was_made_with() {
    let mut rig = Rig::with(Session::default(), STEP);
    // Four bars a page: a clip on the first page, and one where it would be on the second.
    for start in [384, 1920] {
        rig.run("playlist.addClip", json!({"track": 0, "start": start}));
    }
    let clips = |rig: &Rig| rig.app().session.project.clips.iter().map(|c| (c.track, c.start)).collect::<Vec<_>>();
    let history = |rig: &Rig| rig.app().session.history().0.len();
    let grid = rig.rect("playlist.grid");
    let app = rig.h.state_mut();
    (app.playlist.px_per_tick, app.playlist.scroll, app.session.record.auto_scroll) = (grid.width() / 1536.0, 0.0, true);
    rig.run("transport.mode", json!({"mode": "song"}));
    rig.run("transport.seek", json!({"tick": 1500}));
    rig.run("transport.play", json!({}));
    assert_eq!(rig.app().playlist.scroll, 0.0);
    let first = rig.rect("playlist.clip0");
    let (y, header) = (first.center().y, rig.rect("playlist.track1.name").center().y);
    let (empty, from, to) = (pos2(first.center().x, header), pos2(first.left() - 10.0, y), first.center());
    let moved = egui::Event::PointerMoved;
    let button = |button, pos, pressed, modifiers| egui::Event::PointerButton { pos, button, pressed, modifiers };
    let (left, right) = (egui::PointerButton::Primary, egui::PointerButton::Secondary);
    let none = egui::Modifiers::NONE;
    // A click on the grid, then a whole sweep, in one batch; the playhead turns the page between
    // the frames that take them. The sweep takes the clip it crossed on the page it was made on,
    // not the one in that place on the next page.
    rig.h.state_mut().session.view.arrange.tool = widgets::Tool::Select;
    let next_page = |rig: &mut Rig| {
        rig.h.state_mut().session.with_renderer(|r| {
            for _ in 0..1000 {
                if r.pos_ticks() >= 1560.0 {
                    break;
                }
                r.render(&mut vec![0.0; 1024]);
            }
        });
    };
    let sweep = vec![moved(from), button(right, from, true, none), moved(to), button(right, to, false, none)];
    let click = vec![moved(empty), button(left, empty, true, none), button(left, empty, false, none)];
    batch(&mut rig, [click, sweep.clone()].concat(), next_page);
    assert_eq!(clips(&rig), [(0, 1920)], "{}", rig.app().status);
    assert!(rig.app().playlist.scroll >= 1536.0, "the page turned once the batch was taken");
    // The same with the sweep alone, the playhead past the page before the frame that takes it;
    // and with the page due to turn while the sweep is held.
    let replay = |rig: &mut Rig| {
        rig.run("edit.undo", json!({}));
        rig.run("transport.seek", json!({"tick": 1500}));
        rig.h.state_mut().playlist.scroll = 0.0;
        rig.frames(2);
        assert_eq!(rig.app().playlist.scroll, 0.0);
    };
    replay(&mut rig);
    next_page(&mut rig);
    batch(&mut rig, sweep.clone(), |_| {});
    assert_eq!(clips(&rig), [(0, 1920)], "{}", rig.app().status);
    assert!(rig.app().playlist.scroll >= 1536.0, "the page turned once the sweep was taken");
    replay(&mut rig);
    batch(&mut rig, sweep[..2].to_vec(), |_| {});
    next_page(&mut rig);
    rig.frames(2);
    assert_eq!(rig.app().playlist.scroll, 0.0, "the page holds while the sweep does");
    batch(&mut rig, sweep[2..].to_vec(), |_| {});
    assert_eq!(clips(&rig), [(0, 1920)], "{}", rig.app().status);
    assert!(rig.app().playlist.scroll >= 1536.0, "the page turned once the sweep was let go");
    rig.run("transport.stop", json!({}));
    rig.run("edit.undo", json!({}));
    rig.h.state_mut().playlist.scroll = 0.0;
    rig.frames(3);

    // Pressed with Alt or Ctrl held, let go of before the button: no sweep, whatever the keys are
    // by the end of the batch. Without, the same sweep takes the clip.
    let before = history(&rig);
    for held in [egui::Modifiers::ALT, egui::Modifiers::COMMAND] {
        batch(&mut rig, vec![moved(from), button(right, from, true, held), moved(to), button(right, to, false, none)], |_| {});
        assert_eq!((clips(&rig), history(&rig)), (vec![(0, 384), (0, 1920)], before), "{held:?}: {}", rig.app().status);
    }
    batch(&mut rig, vec![moved(from), button(right, from, true, none), moved(to), button(right, to, false, none)], |_| {});
    assert_eq!((clips(&rig), history(&rig)), (vec![(0, 1920)], before + 1), "{}", rig.app().status);
}

#[test]
fn a_right_button_drag_takes_the_clip_on_top_and_escape_leaves_the_release_no_click() {
    let mut rig = Rig::with(Session::default(), STEP);
    // The second clip is drawn over the end of the first.
    for start in [0, 64] {
        rig.run("playlist.addClip", json!({"track": 0, "start": start}));
    }
    let clips = |rig: &Rig| rig.app().session.project.clips.iter().map(|c| (c.track, c.start)).collect::<Vec<_>>();
    let (under, over) = (rig.rect("playlist.clip0"), rig.rect("playlist.clip1"));
    assert!(over.left() + 30.0 < under.right(), "they overlap");
    // A movement within the overlap takes the clip on top; the one under it, out of sight there, stays.
    let (from, to) = (pos2(over.left() + 4.0, over.center().y), pos2(under.right() - 4.0, over.center().y));
    rig.send("ui.drag", json!({"from": [from.x, from.y], "to": [to.x, to.y], "steps": 1, "button": "secondary"}));
    assert_eq!(clips(&rig), [(0, 0)], "{}", rig.app().status);
    rig.run("edit.undo", json!({}));
    assert_eq!(clips(&rig), [(0, 0), (0, 64)]);

    // Pressed on a selected clip and called off by Escape before it is a drag: letting go where
    // it was pressed is no right-click, which would have taken the selection.
    rig.h.state_mut().playlist.selected = vec![0, 1];
    let at = under.left_center() + vec2(10.0, 0.0);
    let right =
        |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE };
    let escape = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    for events in [vec![egui::Event::PointerMoved(at), right(at, true)], vec![escape], vec![right(at, false)]] {
        rig.h.input_mut().events.extend(events);
        rig.h.step();
    }
    rig.frames(3);
    assert_eq!(clips(&rig).len(), 2, "{}", rig.app().status);
    rig.h.state_mut().playlist.selected.clear();

    // Three clips along the second track.
    for start in [768, 1536, 2304] {
        rig.run("playlist.addClip", json!({"track": 1, "start": start}));
    }
    let all = [(0, 0), (0, 64), (1, 768), (1, 1536), (1, 2304)];
    let (a, b, c) = (rig.rect("playlist.clip2"), rig.rect("playlist.clip3"), rig.rect("playlist.clip4"));
    let frames = |rig: &mut Rig, frames: Vec<Vec<egui::Event>>| {
        for events in frames {
            rig.h.input_mut().events.extend(events);
            rig.h.step();
        }
        rig.frames(3);
    };
    let moved = egui::Event::PointerMoved;
    let history = |rig: &Rig| rig.app().session.history().0.len();
    // One sweep let go and the next pressed and moved in the same frame: each takes the clip it
    // crosses (not the one the second's place passes to), an undo step each.
    let before = history(&rig);
    let (start, next) = (a.left_center() - vec2(20.0, 0.0), b.left_center() - vec2(20.0, 0.0));
    frames(
        &mut rig,
        vec![
            vec![moved(start), right(start, true)],
            vec![moved(a.center()), right(a.center(), false), moved(next), right(next, true), moved(b.center())],
            vec![right(b.center(), false)],
        ],
    );
    assert_eq!((clips(&rig), history(&rig)), (vec![(0, 0), (0, 64), (1, 2304)], before + 2), "{}", rig.app().status);
    rig.run("edit.undo", json!({}));
    assert_eq!(clips(&rig), [(0, 0), (0, 64), (1, 1536), (1, 2304)]);
    rig.run("edit.undo", json!({}));
    assert_eq!(clips(&rig), all);

    // Both sweeps whole in one frame, press to release: the same, an undo step each.
    frames(
        &mut rig,
        vec![vec![
            moved(start),
            right(start, true),
            moved(a.center()),
            right(a.center(), false),
            moved(next),
            right(next, true),
            moved(b.center()),
            right(b.center(), false),
        ]],
    );
    assert_eq!((clips(&rig), history(&rig)), (vec![(0, 0), (0, 64), (1, 2304)], before + 2), "{}", rig.app().status);
    rig.run("edit.undo", json!({}));
    assert_eq!(clips(&rig), [(0, 0), (0, 64), (1, 1536), (1, 2304)]);
    rig.run("edit.undo", json!({}));
    assert_eq!(clips(&rig), all);

    // A sweep let go and a right-click on another clip in the same frame, the pointer then moving
    // on over a third: the sweep and the right-click take their clips, the third stays.
    frames(
        &mut rig,
        vec![
            vec![moved(start), right(start, true)],
            vec![moved(a.center()), right(a.center(), false), moved(c.center()), right(c.center(), true), right(c.center(), false), moved(b.center())],
        ],
    );
    assert_eq!(clips(&rig), [(0, 0), (0, 64), (1, 1536)], "{}", rig.app().status);
    rig.run("edit.undo", json!({}));
    rig.run("edit.undo", json!({}));
    assert_eq!(clips(&rig), all);

    // The same, then a right-button drag from the track's header let go over the third: that
    // release is no click, and the third stays.
    let header = rig.rect("playlist.track1.name").center();
    frames(
        &mut rig,
        vec![
            vec![moved(start), right(start, true)],
            vec![
                moved(a.center()),
                right(a.center(), false),
                moved(c.center()),
                right(c.center(), true),
                right(c.center(), false),
                moved(header),
                right(header, true),
                moved(b.center()),
                right(b.center(), false),
            ],
        ],
    );
    assert_eq!(clips(&rig), [(0, 0), (0, 64), (1, 1536)], "{}", rig.app().status);
    rig.run("edit.undo", json!({}));
    rig.run("edit.undo", json!({}));
    assert_eq!(clips(&rig), all);

    // A right-click between two sweeps that both end in one frame: all three take their clips.
    frames(
        &mut rig,
        vec![
            vec![moved(start), right(start, true)],
            vec![
                moved(a.center()),
                right(a.center(), false),
                moved(c.center()),
                right(c.center(), true),
                right(c.center(), false),
                moved(next),
                right(next, true),
                moved(b.center()),
                right(b.center(), false),
            ],
        ],
    );
    assert_eq!(clips(&rig), [(0, 0), (0, 64)], "{}", rig.app().status);
    for _ in 0..3 {
        rig.run("edit.undo", json!({}));
    }
    assert_eq!(clips(&rig), all);

    // A sweep let go while the playlist is hidden is over: back open, a move across a clip with
    // the button up takes nothing.
    let before = history(&rig);
    frames(&mut rig, vec![vec![moved(next), right(next, true)]]);
    rig.run("view.playlist", json!({"open": false}));
    frames(&mut rig, vec![vec![right(next, false)]]);
    rig.run("view.playlist", json!({"open": true}));
    frames(&mut rig, vec![vec![moved(b.center())]]);
    assert_eq!((clips(&rig), history(&rig)), (all.to_vec(), before), "{}", rig.app().status);

    let batch = |rig: &mut Rig, events| batch(rig, events, |_| {});
    // A right-click on the overlap, then a sweep across only the end of the clip on top, in one
    // batch: the click took that clip, so the one under it stays.
    let y = over.center().y;
    let (overlap, from, to) =
        (pos2((over.left() + under.right()) / 2.0, y), pos2(under.right() + (over.right() - under.right()) / 4.0, y), pos2(over.right() + 10.0, y));
    let sweep = vec![moved(from), right(from, true), moved(to), right(to, false)];
    let right_click = vec![moved(overlap), right(overlap, true), right(overlap, false)];
    batch(&mut rig, [right_click.clone(), sweep.clone()].concat());
    assert_eq!((clips(&rig), history(&rig)), (vec![(0, 0), (1, 768), (1, 1536), (1, 2304)], before + 1), "{}", rig.app().status);
    rig.run("edit.undo", json!({}));
    assert_eq!(clips(&rig), all);

    // A click on another clip, the same sweep and then the right-click on the overlap, in one
    // batch: the sweep takes the clip on top, then the right-click the one it uncovered, an undo
    // step each.
    rig.h.state_mut().session.view.arrange.tool = widgets::Tool::Select;
    let left =
        |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    batch(&mut rig, [vec![moved(c.center()), left(c.center(), true), left(c.center(), false)], sweep, right_click].concat());
    assert_eq!((clips(&rig), history(&rig)), (vec![(1, 768), (1, 1536), (1, 2304)], before + 2), "{}", rig.app().status);
    rig.run("edit.undo", json!({}));
    assert_eq!(clips(&rig), [(0, 0), (1, 768), (1, 1536), (1, 2304)]);
    rig.run("edit.undo", json!({}));
    assert_eq!(clips(&rig), all);
    rig.h.state_mut().playlist.selected.clear();

    // The window losing focus ends a sweep (its release goes elsewhere): back in focus, a move
    // across a clip takes nothing, nor is the release a click.
    let focus = egui::Event::WindowFocused;
    frames(&mut rig, vec![vec![moved(next), right(next, true)], vec![focus(false)], vec![focus(true)], vec![moved(b.center())]]);
    assert_eq!((clips(&rig), history(&rig)), (all.to_vec(), before), "{}", rig.app().status);
    frames(&mut rig, vec![vec![right(b.center(), false)]]);
    assert_eq!((clips(&rig), history(&rig)), (all.to_vec(), before), "{}", rig.app().status);

    // Pressed on a clip, out of focus and back, and let go where it was pressed: the release of
    // the press cut off is no click, and the clip stays. A fresh right-click takes it.
    frames(&mut rig, vec![vec![moved(b.center()), right(b.center(), true)], vec![focus(false)], vec![focus(true)], vec![right(b.center(), false)]]);
    assert_eq!((clips(&rig), history(&rig)), (all.to_vec(), before), "{}", rig.app().status);
    frames(&mut rig, vec![vec![right(b.center(), true), right(b.center(), false)]]);
    assert_eq!((clips(&rig), history(&rig)), (vec![(0, 0), (0, 64), (1, 768), (1, 2304)], before + 1), "{}", rig.app().status);
    rig.run("edit.undo", json!({}));
    assert_eq!(clips(&rig), all);

    // A sweep let go and a click on a later clip's menu button in the same frame: the menu is that
    // clip's, at its place after the sweep (its Mute mutes it, not the clip after it).
    let button = rig.rect("playlist.clip3.menu").center();
    let left =
        |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    frames(
        &mut rig,
        vec![vec![moved(start), right(start, true)], vec![moved(a.center()), right(a.center(), false), moved(button), left(button, true), left(button, false)]],
    );
    assert_eq!(clips(&rig), [(0, 0), (0, 64), (1, 1536), (1, 2304)], "{}", rig.app().status);
    rig.click("playlist.menu.mute");
    let muted: Vec<_> = rig.app().session.project.clips.iter().filter(|c| c.muted).map(|c| (c.track, c.start)).collect();
    assert_eq!(muted, [(1, 1536)], "{}", rig.app().status);
}

#[test]
fn a_marker_tab_jumps_the_playhead_and_drags_on_the_grid_in_one_undo_step() {
    let mut rig = Rig::with(Session::default(), STEP);
    assert!(!rig.has("playlist.marker0"), "no markers, no lane");
    rig.run("marker.add", json!({"tick": 768, "name": "Verse"}));
    rig.click("transport.mode");
    let tab = rig.rect("playlist.marker0");
    assert_eq!(tab.height(), crate::markerlane::HEIGHT);
    assert!(tab.top() >= rig.rect("playlist.ruler").bottom() - 0.5 && tab.bottom() <= rig.rect("playlist.grid").top() + 0.5);
    rig.click("playlist.marker0");
    assert_eq!(rig.app().transport.tick, 768.0);
    // Two beats later, on the grid.
    let beat = rig.app().playlist.px_per_tick * 96.0;
    let from = tab.left_center() + vec2(4.0, 0.0);
    rig.drag(from, from + vec2(2.0 * beat + 3.0, 0.0));
    assert_eq!(rig.app().session.project.markers[0].tick, 960);
    rig.run("edit.undo", json!({}));
    assert_eq!(rig.app().session.project.markers[0].tick, 768, "the whole drag is one step");
    // A right-click opens its menu.
    rig.pick(rig.rect("playlist.marker0").center(), "playlist.marker.menu", "delete");
    assert!(rig.app().session.project.markers.is_empty());
}

#[test]
fn a_marker_tab_selects_its_section_on_double_click_or_ctrl_click_on_its_left_edge() {
    const BAR: u32 = 384;
    let mut rig = Rig::with(Session::default(), STEP);
    rig.run("playlist.addClip", json!({"track": 0, "start": 0, "len": 8 * BAR}));
    rig.run("marker.add", json!({"tick": 2 * BAR, "name": "Verse"}));
    rig.run("marker.add", json!({"tick": 6 * BAR, "name": "Outro"}));
    rig.click("transport.mode");
    let time = |rig: &Rig| rig.app().session.view.arrange.time;
    rig.double_click("playlist.marker0");
    assert_eq!(time(&rig), Some((2 * BAR, 6 * BAR)), "bars 3–7");
    assert_eq!(rig.app().transport.tick, (2 * BAR) as f64);
    rig.run("playlist.selectTime", json!({}));
    // Ctrl selects only from the left edge; further in, a click still jumps there.
    let tab = rig.rect("playlist.marker0");
    rig.click_at(tab.center(), json!({"ctrl": true}));
    assert_eq!(time(&rig), None);
    rig.run("transport.seek", json!({"tick": 0}));
    rig.click_at(tab.left_center() + vec2(1.0, 0.0), json!({"ctrl": true}));
    assert_eq!(time(&rig), Some((2 * BAR, 6 * BAR)), "the same range");
    assert_eq!(rig.app().transport.tick, 0.0);
    rig.double_click("playlist.marker1");
    assert_eq!(time(&rig), Some((6 * BAR, 8 * BAR)), "the last marker selects to the song end, bar 9");
    assert!(rig.app().prompt.is_none(), "a double-click renames nothing");

    rig.run("marker.signature", json!({"bar": 5, "numerator": 4, "denominator": 4}));
    rig.double_click("playlist.marker0");
    assert_eq!(time(&rig), Some((2 * BAR, 4 * BAR)), "bars 3–5");
    rig.run("playlist.selectTime", json!({}));
    rig.click_at(rig.rect("playlist.marker0").left_center() + vec2(1.0, 0.0), json!({"ctrl": true}));
    assert_eq!(time(&rig), Some((2 * BAR, 4 * BAR)), "the signature bounds both gestures");
}

#[test]
fn the_overview_scrolls_by_its_window_zooms_by_its_edges_and_centres_where_clicked() {
    let mut rig = Rig::with(Session::default(), STEP);
    rig.run("file.openDemo", json!({}));
    let (bar, grid) = (rig.rect("playlist.scroll.x"), rig.rect("playlist.grid"));
    assert!((bar.left() - grid.left()).abs() < 0.5 && (bar.right() - grid.right()).abs() < 0.5 && bar.height() == crate::overview::HEIGHT);
    // What the strip stands for, and where the window lies on it.
    let window = |rig: &Rig| {
        let (project, view) = (&rig.app().session.project, &rig.app().playlist);
        let page = grid.width() / view.px_per_tick;
        let total = (project.song_len().saturating_add(project.bar_ticks() * 8) as f32).max(view.scroll + page);
        let x = |tick: f32| bar.left() + tick / total * bar.width();
        (x(view.scroll), x(view.scroll + page), total)
    };
    let (left, right, total) = window(&rig);
    let middle = pos2((left + right) / 2.0, bar.center().y);
    rig.drag(middle, middle + vec2(60.0, 0.0));
    let scrolled = rig.app().playlist.scroll;
    assert!((scrolled - 60.0 / bar.width() * total).abs() < total / bar.width() * 2.0, "{scrolled}");

    // The right edge drawn out shows more of the song: the zoom goes down; the left edge drawn in, up.
    let (zoom, (_, right, _)) = (rig.app().playlist.px_per_tick, window(&rig));
    rig.drag(pos2(right - 1.0, bar.center().y), pos2(right + 80.0, bar.center().y));
    let wider = rig.app().playlist.px_per_tick;
    assert!(wider < zoom && rig.app().playlist.scroll == scrolled, "{zoom} {wider}");
    let (left, ..) = window(&rig);
    rig.drag(pos2(left + 1.0, bar.center().y), pos2(left + 50.0, bar.center().y));
    assert!(rig.app().playlist.px_per_tick > wider && rig.app().playlist.scroll > scrolled);

    // A click beside the window centres the grid there.
    let (.., total) = window(&rig);
    let at = bar.right() - 4.0;
    rig.click_at(pos2(at, bar.center().y), json!({}));
    let page = grid.width() / rig.app().playlist.px_per_tick;
    let centre = rig.app().playlist.scroll + page / 2.0;
    assert!((centre - (at - bar.left()) / bar.width() * total).abs() < total / bar.width() * 2.0, "{centre}");
}

#[test]
fn favourites_are_starred_from_a_menu_or_the_star_and_kept_for_a_new_start() {
    scratch_data();
    let mut rig = Rig::with(Session::default(), STEP);
    rig.h.state_mut().browser_tab = 2;
    rig.h.state_mut().browser_closed.extend(["generators", "presets"]);
    rig.frames(3);
    let reverb = rig.rect("browser.plugin.reverb").center();
    rig.pick(reverb, "browser.plugin.reverb.menu", "addToFavourites");
    // The star shows on the row under the pointer.
    let delay = rig.rect("browser.plugin.delay");
    rig.h.event(egui::Event::PointerMoved(delay.center()));
    rig.frames(3);
    rig.click("browser.plugin.delay.star");
    assert_eq!(library::favorite_items(), ["browser.plugin.reverb", "browser.plugin.delay"]);
    drop(rig);

    // A new start reads them again, and the Favourites tab shows them.
    library::reload();
    let mut rig = Rig::with(Session::default(), STEP);
    rig.click("browser.tab.favorites");
    assert!(rig.has("browser.plugin.reverb") && rig.has("browser.plugin.delay") && !rig.has("browser.plugin.chorus"));
    // Its star takes one off again.
    rig.click("browser.plugin.delay.star");
    assert!(!rig.has("browser.plugin.delay") && rig.has("browser.plugin.reverb"));
}

#[test]
fn the_tags_key_narrows_the_tree_to_what_carries_the_tags_chosen() {
    scratch_data();
    let mut rig = Rig::with(Session::default(), STEP);
    rig.run("browser.tag", json!({"key": "browser.plugin.reverb", "tag": "Space"}));
    rig.run("browser.tag", json!({"key": "browser.plugin.pluck", "tag": "Keys"}));
    assert!(rig.has("browser.pattern0"));
    rig.click("browser.tags");
    rig.click("browser.tags.menu.space");
    assert!(rig.has("browser.plugin.reverb") && !rig.has("browser.plugin.pluck") && !rig.has("browser.pattern0") && !rig.has("browser.addFolder"));
    rig.click("browser.tags");
    rig.click("browser.tags.menu.keys");
    assert!(rig.has("browser.plugin.reverb") && rig.has("browser.plugin.pluck"));
    rig.click("browser.tags");
    rig.click("browser.tags.menu.clear");
    assert!(rig.has("browser.pattern0"));
    // A row's menu ticks a tag on it, from the tags there are.
    rig.pick(rig.rect("browser.pattern0").center(), "browser.pattern0.menu", "tags.keys");
    assert!(library::tags().get("browser.pattern0").is_some_and(|tags| tags == &["Keys"]));
}

#[test]
fn back_returns_to_the_row_selected_before_and_collapse_all_closes_every_folder() {
    let mut rig = Rig::with(Session::default(), STEP);
    let selected = |rig: &Rig| crate::browser::selected(&rig.h.ctx);
    rig.click("browser.back");
    assert_eq!(selected(&rig), "", "nothing to go back to");
    rig.click("browser.channel0");
    rig.click("browser.channel2");
    rig.click("browser.channel1");
    assert_eq!(selected(&rig), "browser.channel1");
    rig.click("browser.back");
    assert_eq!(selected(&rig), "browser.channel2");
    rig.click("browser.back");
    assert_eq!(selected(&rig), "browser.channel0");

    rig.click("browser.collapse");
    let folders: Vec<String> = rig.app().last_widgets.iter().map(|(id, _)| id.clone()).filter(|id| id.starts_with("browser.folder.")).collect();
    assert_eq!(folders, ["browser.folder.project", "browser.folder.plugins", "browser.folder.files"]);
    assert!(!rig.has("browser.channel0"));
    // The options menu shows a tab, and lists what the keys do.
    rig.click("browser.options");
    rig.click("browser.options.menu.plugins");
    assert_eq!(rig.app().browser_tab, 2);
}

#[test]
fn a_file_selected_shows_its_title_date_size_and_path() {
    let dir = crate::rig::sandbox("extras-about");
    let songs = dir.join("Songs");
    std::fs::create_dir_all(&songs).unwrap();
    std::fs::write(songs.join("Groove.mid"), b"MThd").unwrap();
    let mut rig = Rig::with(Session::default(), STEP);
    let folder = songs.to_string_lossy().into_owned();
    rig.run("browser.addFolder", json!({"path": folder}));
    rig.click("browser.tab.files");
    rig.click(&format!("browser.dir.{folder}"));
    assert!(!rig.has("browser.about"), "a folder is no file");
    let file = songs.join("Groove.mid").to_string_lossy().into_owned();
    rig.click(&format!("browser.file.{file}"));
    let panel = rig.rect("browser.about");
    // Over the footer, whose middle the tags key is in.
    let footer_top = rig.rect("browser.tags").center().y - 13.5;
    assert!(panel.height() == 84.0 && (panel.bottom() - footer_top).abs() < 1.0, "{panel:?} {footer_top}");
    let said = rig.send("ui.widgets", json!({"prefix": "browser.about"}));
    assert_eq!(said[0]["value"], format!("Selected file: {file}"));
    let _ = std::fs::remove_dir_all(dir);

    assert_eq!(crate::browser::date(0), "1970-01-01 00:00 UTC");
    assert_eq!(crate::browser::date(1_700_000_000), "2023-11-14 22:13 UTC");
    assert_eq!(crate::browser::date(951_782_400), "2000-02-29 00:00 UTC");
    assert_eq!([crate::browser::size(512), crate::browser::size(14_540), crate::browser::size(3_250_586)], ["512 bytes", "14.2 KB", "3.1 MB"]);
}

#[test]
fn a_menu_row_lays_out_its_tick_shortcut_and_arrow_within_its_bounds() {
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut rows: Vec<(Rect, Vec<egui::epaint::ClippedShape>)> = Vec::new();
    for frame in 0..3 {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.set_width(260.0);
            ui.set_max_width(260.0);
            let made = [
                MenuRow::new("Metronome").shortcut("Ctrl+M").mark(Mark::Tick(true)),
                MenuRow::new("Small").mark(Mark::Radio(true)),
                MenuRow::new("Large").mark(Mark::Radio(false)),
                MenuRow::new("Layout").sub(),
                MenuRow::new("A label longer than the menu, which widens its row").shortcut("Alt+F8"),
            ];
            let laid: Vec<Rect> = made.into_iter().map(|row| widgets::menu_row(ui, row, egui::Sense::click()).rect).collect();
            if frame == 2 {
                rows = laid.into_iter().map(|rect| (rect, Vec::new())).collect();
            }
        });
        output.textures_delta.clear();
        if frame == 2 {
            for shape in output.shapes {
                let bounds = shape.shape.visual_bounding_rect().intersect(shape.clip_rect);
                if let Some(row) = rows.iter_mut().find(|(rect, _)| rect.expand(0.5).intersects(bounds)) {
                    row.1.push(shape);
                }
            }
        }
    }
    assert_eq!(rows.len(), 5);
    for (rect, shapes) in &rows {
        assert_eq!(rect.height(), widgets::MENU_ROW_H);
        assert!(!shapes.is_empty());
        for shape in shapes {
            let bounds = shape.shape.visual_bounding_rect().intersect(shape.clip_rect);
            assert!(rect.expand(1.0).contains_rect(bounds), "{bounds:?} outside {rect:?}");
        }
    }
    // The tick and the radios at 10 points in; the arrow 11 from the right; the shortcut 8 from it.
    let (tick, radio, arrow, long) = (&rows[0], &rows[1], &rows[3], &rows[4]);
    let near = |shapes: &[egui::epaint::ClippedShape], x: f32| shapes.iter().any(|s| (s.shape.visual_bounding_rect().center().x - x).abs() < 1.5);
    assert!(near(&tick.1, tick.0.left() + widgets::MENU_MARK_X) && near(&radio.1, radio.0.left() + widgets::MENU_MARK_X));
    assert!(near(&arrow.1, arrow.0.right() - widgets::MENU_ARROW_X));
    let texts: Vec<Rect> =
        long.1.iter().filter(|s| matches!(s.shape, egui::Shape::Text(_))).map(|s| s.shape.visual_bounding_rect().intersect(s.clip_rect)).collect();
    // (Italics lean out past the end of their lettering by a point or so.)
    assert!(
        texts.iter().any(|text| (text.right() - (long.0.right() - widgets::MENU_SHORTCUT_PAD.1)).abs() < 3.0),
        "the shortcut ends 8 from the edge: {texts:?} in {:?}",
        long.0
    );
    assert!(
        texts.iter().any(|text| text.right() <= long.0.right() - widgets::MENU_LABEL_CLIP + 0.5 && text.left() >= long.0.left() + widgets::MENU_LABEL_X - 0.5)
    );
}

#[test]
fn tracks_grouped_from_their_menu_fold_under_a_header_row_that_mutes_and_ungroups_them() {
    let mut rig = Rig::with(Session::default(), STEP);
    rig.run("channel.step", json!({"channel": 0, "step": 0}));
    rig.run("playlist.addClip", json!({"track": 2, "start": 0}));
    rig.frames(2);
    let below = rig.rect("playlist.track3.name");
    rig.pick(rig.rect("playlist.track1.name").center(), "playlist.track1.menu", "group");
    rig.pick(rig.rect("playlist.track2.name").center(), "playlist.track2.menu", "groupBelow");
    let project = |rig: &Rig| rig.app().session.project.clone();
    assert_eq!(project(&rig).tracks[..5].iter().map(|t| t.group).collect::<Vec<_>>(), [0, 1, 1, 1, 0]);
    rig.frames(2);
    // The header row sits above the group's first track, and pushes the tracks down by its height.
    let row = rig.rect("playlist.group1.name");
    assert!(row.bottom() <= rig.rect("playlist.track1.name").top() + 2.0 && row.top() >= rig.rect("playlist.track0.name").bottom() - 2.0);
    assert_eq!(rig.rect("playlist.track3.name").top() - below.top(), super::playlist::GROUP_H);

    // Folded, its tracks and their clips go out of sight, and the track below comes up under the row.
    rig.click("playlist.group1.fold");
    assert!(project(&rig).track_groups[0].folded);
    rig.frames(2);
    assert!(!rig.has("playlist.track1.name") && !rig.has("playlist.track3.name") && !rig.has("playlist.clip0"));
    let next = rig.rect("playlist.track4.name");
    assert!((next.top() - rig.rect("playlist.group1.name").bottom()).abs() < 4.0, "{next:?}");
    rig.click("playlist.group1.mute");
    assert!(project(&rig).track_groups[0].muted && !project(&rig).track_audible(2));
    rig.click("playlist.group1.fold");
    rig.frames(2);
    assert!(rig.has("playlist.track2.name") && rig.has("playlist.clip0"));
    rig.pick(rig.rect("playlist.group1.name").center(), "playlist.group1.menu", "ungroup");
    assert!(project(&rig).track_groups.is_empty() && project(&rig).track_audible(2));
}

#[test]
fn a_folded_groups_tracks_stay_hidden_above_the_header_row_of_the_group_after_it() {
    let mut rig = Rig::with(Session::default(), STEP);
    rig.run("channel.step", json!({"channel": 0, "step": 0}));
    rig.run("playlist.addClip", json!({"track": 2, "start": 0}));
    rig.run("playlist.groupTracks", json!({"from": 1, "to": 2}));
    rig.run("playlist.groupTracks", json!({"from": 3, "to": 4}));
    rig.frames(2);
    // A track ends where its own height does: the next group's header row is not part of it.
    let (clip, second) = (rig.rect("playlist.clip0"), rig.rect("playlist.group2.name"));
    assert!(clip.bottom() <= second.top(), "{clip:?} runs into {second:?}");
    rig.click("playlist.group1.fold");
    rig.frames(2);
    assert!(!rig.has("playlist.clip0") && !rig.has("playlist.track2.name"));
    let (first, second) = (rig.rect("playlist.group1.name"), rig.rect("playlist.group2.name"));
    assert!((second.top() - first.bottom()).abs() < 4.0, "{first:?} {second:?}");
}

#[test]
fn a_folded_groups_clips_are_out_of_reach_of_the_selection_and_of_what_is_put_down() {
    let mut rig = Rig::with(Session::default(), STEP);
    rig.run("channel.step", json!({"channel": 0, "step": 0}));
    rig.run("playlist.addClip", json!({"track": 1, "start": 0}));
    rig.run("playlist.groupTracks", json!({"from": 1, "to": 2}));
    rig.frames(2);
    // A selected clip leaves the selection as its group folds, so Delete cannot reach it.
    rig.h.state_mut().playlist.selected = vec![0];
    rig.run("playlist.trackGroup", json!({"group": 1, "folded": true}));
    rig.frames(2);
    assert!(rig.app().playlist.selected.is_empty());
    // A click on the folded group's overview puts nothing down, on it or on a track beside it; one
    // on a lane in sight does.
    let (grid, header, lane) = (rig.rect("playlist.grid"), rig.rect("playlist.group1.name"), rig.rect("playlist.track3.name"));
    let clips = |rig: &Rig| rig.app().session.project.clips.iter().map(|c| c.track).collect::<Vec<_>>();
    rig.click_at(pos2(grid.left() + 200.0, header.center().y), json!({}));
    assert_eq!(clips(&rig), [1]);
    rig.click_at(pos2(grid.left() + 200.0, lane.center().y), json!({}));
    assert_eq!(clips(&rig), [1, 3]);
    // Ctrl+A over the grid selects only the clips in sight.
    rig.h.event(egui::Event::PointerMoved(pos2(grid.left() + 400.0, lane.center().y)));
    rig.frames(2);
    rig.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    rig.frames(2);
    assert_eq!(rig.app().playlist.selected, [1]);
}

#[test]
fn the_stop_buttons_menu_switches_remembering_the_start_position() {
    let mut rig = Rig::with(Session::default(), STEP);
    for on in [true, false] {
        rig.send("ui.click", json!({"id": "transport.stop", "button": "secondary"}));
        rig.click("transport.stop.menu.rememberStart");
        assert_eq!(rig.app().session.checked("options.rememberStart"), Some(on));
    }
}

#[test]
fn successive_plays_start_where_the_playlist_ruler_was_clicked() {
    let mut rig = Rig::with(Session::default(), STEP);
    rig.run("transport.mode", json!({"mode": "song"}));
    rig.run("options.rememberStart", json!({"on": true}));
    let bar = |n: f64| (n - 1.0) * 384.0;
    let pos = |rig: &Rig| rig.app().session.with_renderer(|r| r.pos_ticks());
    for start in [bar(5.0), bar(3.0)] {
        // Just past the bar line, which the ruler puts on the grid.
        let (grid, ruler, app) = (rig.rect("playlist.grid"), rig.rect("playlist.ruler"), rig.app());
        let x = grid.left() + (start as f32 - app.playlist.scroll) * app.playlist.px_per_tick + 2.0;
        rig.click_at(pos2(x, ruler.center().y), json!({}));
        for take in 0..2 {
            rig.click("transport.play");
            assert_eq!(pos(&rig), start, "take {take} starts at the ruler's tick");
            // The audio device plays the song on into the next bar.
            let mut block = vec![0.0; 2 * 512];
            for _ in 0..2000 {
                if pos(&rig) >= start + 384.0 {
                    break;
                }
                rig.app().session.with_renderer(|r| r.render(&mut block));
            }
            assert!(pos(&rig) >= start + 384.0, "take {take} played into the next bar: {}", pos(&rig));
            rig.click("transport.stop");
            assert_eq!(pos(&rig), start, "take {take} stops back at the ruler's tick");
        }
    }
}
