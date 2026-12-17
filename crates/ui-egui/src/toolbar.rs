//! The pieces of the top bar that read and tune the engine: the master pitch knob beside the
//! master volume, and the load well of the output monitor. The well shows the audio thread's
//! load (a bar and its percentage), a graph of the last readings, the app's memory and the
//! dropouts heard; clicked, the voices, the sample rate and the frame rate. All of it is read off
//! the audio thread, from the snapshot of the renderer a frame takes anyway.

use std::collections::VecDeque;

use egui::{Align2, Color32, Painter, Rect, Sense, Ui, pos2, vec2};
use loopcraft_project::MASTER_PITCH;
use serde_json::json;

use crate::theme as t;
use crate::{LoopcraftApp, widgets};

/// The readings the graph keeps, one 2 px column each, and how far apart they are taken.
pub const READINGS: usize = 30;
const EVERY_SECS: f64 = 0.5;
/// The graph's height.
const GRAPH_H: f32 = 11.0;
/// Above this share of its time the audio thread is close to dropping out: the warning colour.
pub const WARN: f32 = 0.8;

/// What the load well keeps from frame to frame.
pub(crate) struct LoadMeter {
    /// The last readings of the load, oldest first.
    readings: VecDeque<f32>,
    /// When the last was taken (on egui's clock), and the memory the app held then, in MB.
    taken: f64,
    memory: Option<f64>,
    /// The well shows the voices, the sample rate and the frame rate instead of the load.
    pub details: bool,
}

impl Default for LoadMeter {
    fn default() -> Self {
        LoadMeter { readings: VecDeque::with_capacity(READINGS), taken: f64::NEG_INFINITY, memory: None, details: false }
    }
}

impl LoadMeter {
    /// Keeps `load` as the newest reading; the oldest goes once there are [`READINGS`].
    pub fn push(&mut self, load: f32) {
        if self.readings.len() == READINGS {
            self.readings.pop_front();
        }
        self.readings.push_back(load);
    }

    /// Takes a reading of `load`, and of the memory, when [`EVERY_SECS`] have passed since the last.
    fn sample(&mut self, now: f64, load: f32) {
        if now - self.taken >= EVERY_SECS {
            self.taken = now;
            self.push(load);
            self.memory = loopcraft_engine::memory_mb();
        }
    }

    /// The graph's columns, oldest first: each reading's height (0 to 1) and its colour.
    pub fn columns(&self) -> impl Iterator<Item = (f32, Color32)> + '_ {
        self.readings.iter().map(|&load| (load.clamp(0.0, 1.0), colour(load)))
    }
}

/// What a load is shown in: the accent, or the warning colour above [`WARN`].
pub fn colour(load: f32) -> Color32 {
    if load > WARN { t::RECORD() } else { t::ACCENT() }
}

/// A master pitch as it reads: `+35 cents`, `-700 cents`, `0 cents`.
fn cents(cents: f32) -> String {
    if cents == 0.0 { "0 cents".into() } else { format!("{cents:+.0} cents") }
}

impl LoopcraftApp {
    /// The master pitch knob, in the middle of `slot`: an octave either way from the middle,
    /// ticked along its travel. A double-click puts every note back at its own pitch.
    pub(crate) fn master_pitch(&mut self, ui: &Ui, slot: Rect) {
        const ID: &str = "transport.masterPitch";
        let pitch = self.session.project.master_pitch;
        let reading = cents(pitch);
        let hint = format!("Master pitch: {reading}. Drag to tune every instrument (audio clips keep theirs), double-click to reset");
        let knob = Rect::from_center_size(slot.center(), vec2(30.0, 30.0));
        widgets::ticks(ui.painter(), knob.center(), 17.5, 20);
        if let Some(to) = widgets::knob(self, ui, ID, knob, (pitch / MASTER_PITCH + 1.0) / 2.0, 0.5, &hint) {
            let key = self.drag_key("master.pitch");
            self.exec(ID, json!({"cents": ((to * 2.0 - 1.0) * MASTER_PITCH).round(), "drag": key}));
        }
        widgets::access(self, ui, egui::Id::unique(ID), |node| node.set_value(reading));
    }

    /// The load well in `well`, with the graph when the bar has the room for it (`graph`).
    pub(crate) fn load_well(&mut self, ui: &Ui, p: &Painter, well: Rect, graph: bool) {
        let (load, voices, rate) = (self.heard.load, self.heard.voices, self.heard.sample_rate as u32);
        let (now, dt) = ui.input(|i| (i.time, i.stable_dt));
        self.load_meter.sample(now, load.average);
        let used = load.average.clamp(0.0, 1.0);
        let fps = (1.0 / dt.max(1e-3)).round();
        let memory = self.load_meter.memory.map_or_else(|| "\u{2014} MB".to_string(), |mb| format!("{mb:.0} MB"));
        let dropouts = load.dropouts();
        let hint = "Engine load: the share of its time the audio thread takes and its last 15 seconds, the memory the app holds, the dropouts heard. Click for the voices and the frame rate";
        let resp = widgets::hit(self, ui, "monitor.load", well, Sense::click(), hint);
        widgets::sunken(p, well, 5.0, widgets::mix(t::INSET_DARK(), t::HAIRLINE(), 0.25 * widgets::hover(p, &resp)));
        widgets::access(self, ui, resp.id, |node| {
            node.set_value(format!("Load {:.0}%, memory {memory}, dropouts {dropouts}, voices {voices}, {rate} Hz, {fps} fps", used * 100.0));
        });
        if resp.clicked() {
            self.load_meter.details = !self.load_meter.details;
        }

        // The load, filling a slot from the bottom.
        let bar = Rect::from_min_max(well.left_top() + vec2(7.0, 6.0), pos2(well.left() + 10.0, well.bottom() - 6.0));
        p.rect_filled(bar, 1.0, t::TOOLBAR_LINE());
        if used > 0.0 {
            p.rect_filled(bar.with_min_y(bar.bottom() - (bar.height() * used).max(1.0)), 1.0, colour(used));
        }
        let (left, right, top, bottom) = (well.left() + 17.0, well.right() - 8.0, well.top() + 4.0, well.bottom() - 4.0);
        let small = |text: String, at: egui::Pos2, align: Align2, color: Color32| p.text(at, align, text, t::font(11.0), color);
        if self.load_meter.details {
            small(format!("{voices} voices"), pos2(left, top), Align2::LEFT_TOP, t::TEXT());
            small(format!("{rate} Hz"), pos2(left, bottom), Align2::LEFT_BOTTOM, t::TEXT_DIM());
            small(format!("{fps} fps"), pos2(right, top), Align2::RIGHT_TOP, t::TEXT());
        } else {
            p.text(pos2(left, top - 2.0), Align2::LEFT_TOP, format!("{:.0}%", used * 100.0), t::display(15.0), t::TEXT());
            small(memory, pos2(left, bottom), Align2::LEFT_BOTTOM, t::TEXT_DIM());
            if graph {
                // Newest on the right; the line under it is where an idle engine reads.
                let area = Rect::from_min_size(pos2(right - 2.0 * READINGS as f32, top), vec2(2.0 * READINGS as f32, GRAPH_H));
                p.rect_filled(area.with_min_y(area.bottom() - 1.0), 0.0, t::TOOLBAR_LINE());
                let n = self.load_meter.readings.len();
                for (k, (height, color)) in self.load_meter.columns().enumerate().filter(|(_, (height, _))| *height > 0.0) {
                    let x = area.right() - 2.0 * (n - k) as f32;
                    p.rect_filled(Rect::from_min_max(pos2(x, area.bottom() - (height * GRAPH_H).max(1.0)), pos2(x + 2.0, area.bottom())), 0.0, color);
                }
            }
        }
        if dropouts > 0 {
            small(format!("{dropouts} dropout{}", if dropouts == 1 { "" } else { "s" }), pos2(right, bottom), Align2::RIGHT_BOTTOM, t::RECORD());
        }
    }
}

#[cfg(test)]
mod tests {
    use loopcraft_engine::Session;
    use serde_json::json;

    use super::*;
    use crate::rig::Rig;

    #[test]
    fn the_load_well_keeps_the_newest_readings_and_warns_above_eighty_percent() {
        let mut rig = Rig::with(Session::default(), 0.25);
        // The quick actions give way, so that the monitor has the room at the harness's width.
        rig.run("view.toolbars", json!({"group": "actions", "shown": false}));
        let meter = &mut rig.h.state_mut().load_meter;
        for i in 0..40 {
            meter.push(i as f32 / 40.0);
        }
        let columns: Vec<(f32, Color32)> = meter.columns().collect();
        assert_eq!(columns.len(), READINGS);
        assert_eq!((columns[0].0, columns[READINGS - 1].0), (10.0 / 40.0, 39.0 / 40.0), "the newest, oldest first");
        // 32 / 40 is the threshold itself; above it the warning colour.
        for (height, color) in columns {
            assert_eq!(color, if height > WARN { t::RECORD() } else { t::ACCENT() }, "at {height}");
        }
        assert_eq!((colour(0.8), colour(0.81)), (t::ACCENT(), t::RECORD()));

        // The renderer reports a load of 90% and dropouts (injected: nothing here is timed).
        rig.h.state_mut().session.with_renderer(|r| {
            r.load.average = 0.9;
            (r.load.contended, r.load.overruns) = (2, 1);
        });
        let widgets = rig.send("ui.widgets", json!({"prefix": "monitor."}));
        let value = widgets[0]["value"].as_str().unwrap_or_default().to_string();
        assert!(value.starts_with("Load 90%, memory ") && value.contains("dropouts 3, voices 0"), "{value}");
        let newest = rig.app().load_meter.columns().last();
        assert_eq!(newest, Some((0.9, t::RECORD())), "the frames since took readings of it");
        let monitor = rig.send("engine.inspect", json!({}))["monitor"].clone();
        assert!((monitor["load"].as_f64().unwrap() - 0.9).abs() < 1e-6 && monitor["dropouts"] == 3, "{monitor}");

        // A click shows the voices and the frame rate, another the load again.
        rig.click("monitor.load");
        assert!(rig.app().load_meter.details);
        rig.click("monitor.load");
        assert!(!rig.app().load_meter.details);
    }

    #[test]
    fn a_part_of_a_group_gives_way_before_the_group() {
        crate::rig::scratch_data();
        let groups = [("volume", 30.0), ("volume.pitch", 39.0), ("seek", 190.0)];
        let away = |room: f32| crate::Row::away(&groups, &["seek", "volume.pitch", "volume"], room);
        assert!(away(1000.0).is_empty());
        assert_eq!(away(100.0), ["seek"]);
        // The pitch knob takes no rule of its own: the volume knob alone still fits in 39.
        assert_eq!(away(60.0), ["seek", "volume.pitch"]);
        assert_eq!(away(20.0), ["seek", "volume.pitch", "volume"]);
    }

    #[test]
    fn the_master_pitch_knob_tunes_by_drag_and_resets_on_a_double_click() {
        let mut rig = Rig::with(Session::default(), 0.25);
        let knob = rig.rect("transport.masterPitch");
        rig.drag(knob.center(), knob.center() - vec2(0.0, 35.0));
        let up = rig.app().session.project.master_pitch;
        assert!(up > 0.0 && up == up.round(), "a drag up tunes up, in whole cents: {up}");
        let value = rig.send("ui.widgets", json!({"prefix": "transport.masterPitch"}))[0]["value"].clone();
        assert_eq!(value, json!(format!("+{up} cents")));
        // The whole drag is one undo step.
        rig.run("edit.undo", json!({}));
        assert_eq!((rig.app().session.project.master_pitch, rig.app().session.can_undo()), (0.0, false));
        rig.run("edit.redo", json!({}));
        rig.double_click("transport.masterPitch");
        assert_eq!(rig.app().session.project.master_pitch, 0.0);
    }
}
