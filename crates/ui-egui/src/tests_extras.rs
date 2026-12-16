//! The playlist's track heights by Alt+wheel, its marker lane and overview; the browser's
//! favourites, tags, Back and Collapse all; and the shared menu row.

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
