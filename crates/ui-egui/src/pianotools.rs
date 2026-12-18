//! The piano roll's tool dialog: one small window for whichever note tool takes numbers
//! (quantize, strum, randomize, the LFO, a note's properties…). [`TOOLS`] says what each tool's
//! command takes; the dialog edits those parameters in `Session::view.piano.dialog` (so `inspect`
//! shows them) and Apply runs the command on what the piano roll's tools act on: the selected
//! notes, else the time selection, else every note.
//!
//! The playlist's clip tools that take numbers (consolidating, a clip's pitch and stretch, chopping
//! and stripping silence) use the same window: their commands are not `note.*`, the clip or clips
//! they work on ride along as a fixed parameter, and Apply runs the command as the playlist does.

use egui::{Rect, Ui, pos2, vec2};
use loopcraft_engine::pianoroll::{Dialog, SHAPES};
use serde_json::{Map, Value, json};

use crate::theme as t;
use crate::{LoopcraftApp, piano, pickers, widgets};

/// The control a parameter gets.
#[derive(Clone, Copy)]
pub(crate) enum Input {
    /// A number: the least, the most, where it starts and what a press of its keys changes it by.
    Number(f64, f64, f64, f64),
    /// One of these names; it starts on the first.
    Choice(&'static [&'static str]),
    /// On or off.
    Switch,
    /// On, off, or left as each note has it.
    Maybe,
    /// Always on, and not shown: what makes this tool differ from another on the same command.
    Fixed,
}

pub(crate) struct Tool {
    /// The interface's name for the tool: its menu entry is `piano.menu.dialog.<id>`.
    pub id: &'static str,
    pub label: &'static str,
    pub command: &'static str,
    /// Each parameter: its key, its caption and its control.
    pub fields: &'static [(&'static str, &'static str, Input)],
}

/// The properties of one note, and of several at once (as changes to each note's own).
pub(crate) const PROPS: &str = "props";
pub(crate) const PROPS_MANY: &str = "propsMany";

/// More ticks than a pattern is ever long.
const TICKS: f64 = 1e6;
const GRID: (&str, &str, Input) = ("grid", "Grid (ticks)", Input::Number(1.0, 384.0, 24.0, 6.0));
const SEED: (&str, &str, Input) = ("seed", "Seed", Input::Number(0.0, 9999.0, 1.0, 1.0));
const LEVEL: (&str, &str, Input) = ("field", "Level", Input::Choice(&["velocity", "pan", "fine", "cutoff", "resonance", "release"]));
const TIMING: f64 = 96.0;
/// What a clip tool works on: handed over as the dialog opens, and not shown.
const CLIP: (&str, &str, Input) = ("clip", "", Input::Fixed);
const CLIPS: (&str, &str, Input) = ("clips", "", Input::Fixed);

pub(crate) const TOOLS: &[Tool] = &[
    Tool {
        id: "quantize",
        label: "Quantize",
        command: "note.quantize",
        fields: &[
            GRID,
            ("strength", "Strength", Input::Number(0.0, 1.0, 1.0, 0.05)),
            // Starts at most this far from a line move; the default reaches past any grid's.
            ("tolerance", "Tolerance (ticks)", Input::Number(0.0, 384.0, 384.0, 1.0)),
            ("lengths", "Lengths", Input::Choice(&["keep-length", "keep-end", "snap-length", "snap-end"])),
        ],
    },
    Tool { id: "staccato", label: "Staccato", command: "note.staccato", fields: &[("factor", "Length", Input::Number(0.0, 1.0, 0.5, 0.05))] },
    Tool {
        id: "arpeggiate",
        label: "Arpeggiate",
        command: "note.arpeggiate",
        fields: &[GRID, ("direction", "Pattern", Input::Choice(&["up", "down", "updown"])), ("range", "Octaves", Input::Number(1.0, 4.0, 1.0, 1.0))],
    },
    Tool {
        id: "strum",
        label: "Strum",
        command: "note.strum",
        fields: &[("amount", "Ticks apart", Input::Number(-TIMING, TIMING, 6.0, 1.0)), ("alternate", "Alternate", Input::Switch)],
    },
    Tool {
        id: "chop",
        label: "Chop",
        command: "note.chop",
        fields: &[GRID, ("gate", "Gate", Input::Number(0.0, 1.0, 1.0, 0.05)), ("align", "Align to", Input::Choice(&["note", "score"]))],
    },
    Tool {
        id: "claw",
        label: "Claw machine",
        command: "note.claw",
        fields: &[
            ("period", "Period (beats)", Input::Choice(&["1", "2", "4", "8", "16"])),
            ("parts", "Parts", Input::Choice(&["4", "3", "2", "none"])),
            ("cut", "Cut part", Input::Number(1.0, 4.0, 4.0, 1.0)),
            ("spread", "Time spread", Input::Number(-1.0, 1.0, 0.0, 0.05)),
            ("close_up", "Close up", Input::Switch),
            ("keep_short", "Keep short notes", Input::Switch),
        ],
    },
    Tool {
        id: "flam",
        label: "Flam",
        command: "note.flam",
        fields: &[
            ("ms", "Apart (ms)", Input::Number(-100.0, 100.0, -33.0, 1.0)),
            ("early", "Early", Input::Switch),
            ("velocity", "Velocity", Input::Number(0.0, 1.0, 0.66, 0.01)),
        ],
    },
    Tool {
        id: "thin",
        label: "Thin out",
        command: "note.thin",
        fields: &[("every", "Drop one in", Input::Number(2.0, 64.0, 2.0, 1.0)), ("offset", "Starting at", Input::Number(0.0, 63.0, 0.0, 1.0))],
    },
    Tool {
        id: "randomize",
        label: "Randomize",
        command: "note.randomize",
        fields: &[("velocity", "Velocity", Input::Number(0.0, 1.0, 0.2, 0.05)), ("timing", "Timing (ticks)", Input::Number(0.0, TIMING, 0.0, 1.0)), SEED],
    },
    Tool {
        id: "humanize",
        label: "Humanize",
        command: "note.humanize",
        fields: &[("velocity", "Velocity", Input::Number(0.0, 1.0, 0.08, 0.01)), ("timing", "Timing (ticks)", Input::Number(0.0, TIMING, 4.0, 1.0)), SEED],
    },
    Tool {
        id: "scaleLevels",
        label: "Scale levels",
        command: "note.scaleLevels",
        fields: &[
            LEVEL,
            ("multiply", "Multiply", Input::Number(0.0, 4.0, 1.0, 0.05)),
            ("offset", "Offset", Input::Number(-1.0, 1.0, 0.0, 0.05)),
            ("tension", "Tension", Input::Number(-1.0, 1.0, 0.0, 0.05)),
        ],
    },
    Tool {
        id: "lfo",
        label: "LFO",
        command: "note.lfo",
        fields: &[
            LEVEL,
            ("shape", "Shape", Input::Choice(SHAPES)),
            ("rate", "Beats a cycle", Input::Number(0.0625, 64.0, 1.0, 0.25)),
            ("depth", "Depth", Input::Number(0.0, 1.0, 0.3, 0.05)),
            ("phase", "Phase", Input::Number(0.0, 1.0, 0.0, 0.05)),
            SEED,
        ],
    },
    Tool { id: "transpose", label: "Transpose", command: "note.transpose", fields: &[("semitones", "Semitones", Input::Number(-48.0, 48.0, 0.0, 1.0))] },
    Tool { id: "length", label: "Length", command: "note.setLength", fields: &[("len", "Ticks", Input::Number(1.0, TICKS, 24.0, 6.0))] },
    Tool { id: "fine", label: "Fine pitch", command: "note.fine", fields: &[("cents", "Cents", Input::Number(-100.0, 100.0, 0.0, 5.0))] },
    Tool {
        id: "consolidate",
        label: "Consolidate to audio",
        command: "playlist.consolidate",
        fields: &[
            CLIPS,
            ("background", "", Input::Fixed),
            // (As the playlist shows them: a folded group's clips are out of reach.)
            ("inSight", "", Input::Fixed),
            ("tail", "Tail (seconds)", Input::Number(0.0, 60.0, 0.0, 0.5)),
            ("effects", "Through effects", Input::Switch),
        ],
    },
    Tool {
        id: "clipPitch",
        label: "Clip pitch and stretch",
        command: "playlist.clipProps",
        fields: &[
            CLIP,
            ("transpose", "Transpose (semitones)", Input::Number(-24.0, 24.0, 0.0, 1.0)),
            ("fine", "Fine pitch (cents)", Input::Number(-100.0, 100.0, 0.0, 5.0)),
            ("stretch", "Stretch (times)", Input::Number(0.25, 4.0, 1.0, 0.05)),
            ("keep_length", "Keep length", Input::Switch),
        ],
    },
    Tool { id: "fitBars", label: "Fit to bars", command: "playlist.clipProps", fields: &[CLIP, ("bars", "Bars", Input::Number(1.0, 64.0, 1.0, 1.0))] },
    Tool {
        id: "chopClip",
        label: "Chop at transients",
        command: "playlist.chop",
        fields: &[CLIP, ("sensitivity", "Sensitivity", Input::Number(0.0, 1.0, 0.5, 0.05))],
    },
    Tool {
        id: "stripSilence",
        label: "Strip silence",
        command: "playlist.stripSilence",
        fields: &[
            CLIP,
            ("threshold", "Threshold (dB)", Input::Number(-90.0, 0.0, -48.0, 1.0)),
            ("min", "Shortest silence (ms)", Input::Number(10.0, 5000.0, 100.0, 10.0)),
        ],
    },
    Tool {
        id: PROPS,
        label: "Note properties",
        command: "note.props",
        fields: &[
            ("velocity", "Velocity", Input::Number(0.0, 1.0, 0.8, 0.05)),
            ("pan", "Pan", Input::Number(-1.0, 1.0, 0.0, 0.05)),
            ("fine", "Fine pitch (cents)", Input::Number(-100.0, 100.0, 0.0, 5.0)),
            ("cutoff", "Filter cutoff", Input::Number(-1.0, 1.0, 0.0, 0.05)),
            ("resonance", "Resonance", Input::Number(-1.0, 1.0, 0.0, 0.05)),
            ("release", "Release", Input::Number(-1.0, 1.0, 0.0, 0.05)),
            ("start", "Start (ticks)", Input::Number(0.0, TICKS, 0.0, 6.0)),
            ("len", "Length (ticks)", Input::Number(1.0, TICKS, 24.0, 6.0)),
            ("muted", "Muted", Input::Maybe),
            ("slide", "Slide", Input::Maybe),
            ("porta", "Portamento", Input::Maybe),
        ],
    },
    Tool {
        id: PROPS_MANY,
        label: "Note properties: change by",
        command: "note.props",
        fields: &[
            ("relative", "", Input::Fixed),
            ("velocity", "Velocity", Input::Number(-1.0, 1.0, 0.0, 0.05)),
            ("pan", "Pan", Input::Number(-2.0, 2.0, 0.0, 0.05)),
            ("fine", "Fine pitch (cents)", Input::Number(-200.0, 200.0, 0.0, 5.0)),
            ("cutoff", "Filter cutoff", Input::Number(-2.0, 2.0, 0.0, 0.05)),
            ("resonance", "Resonance", Input::Number(-2.0, 2.0, 0.0, 0.05)),
            ("release", "Release", Input::Number(-2.0, 2.0, 0.0, 0.05)),
            ("start", "Start (ticks)", Input::Number(-TICKS, TICKS, 0.0, 6.0)),
            ("len", "Length (ticks)", Input::Number(-TICKS, TICKS, 0.0, 6.0)),
            ("muted", "Muted", Input::Maybe),
            ("slide", "Slide", Input::Maybe),
            ("porta", "Portamento", Input::Maybe),
        ],
    },
];

const WIDTH: f32 = 372.0;
const ROW: f32 = 30.0;
const CAPTION: f32 = 124.0;
const FOOT: f32 = 34.0;
const KEY: f32 = 24.0;
/// The room a choice's name needs inside its button, both sides together.
const BUTTON_PAD: f32 = 12.0;

pub(crate) fn tool(id: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|tool| tool.id == id)
}

/// A number as the commands take it: whole where its tool steps by whole numbers (ticks, counts
/// and seeds are integers).
fn stored(value: f64, step: f64) -> Value {
    if step >= 1.0 { json!(value.round() as i64) } else { json!(value) }
}

/// Opens the dialog of the tool `id` on its defaults, with what `given` says of its parameters
/// over them.
pub(crate) fn open(app: &mut LoopcraftApp, id: &str, given: &Value) {
    let Some(tool) = tool(id) else { return };
    let start = |input: &Input| match *input {
        Input::Number(_, _, start, step) => stored(start, step),
        Input::Choice(names) => json!(names.first()),
        Input::Switch => json!(false),
        Input::Maybe => Value::Null,
        Input::Fixed => json!(true),
    };
    let params = tool.fields.iter().map(|(key, _, input)| (key.to_string(), given.get(*key).cloned().unwrap_or_else(|| start(input)))).collect();
    app.session.view.piano.dialog = Some(Dialog { tool: id.to_string(), params });
}

pub fn show(app: &mut LoopcraftApp, ctx: &egui::Context, workspace: Rect, frame: egui::Frame) {
    let Some(shown) = app.session.view.piano.dialog.clone() else { return };
    let Some(tool) = tool(&shown.tool) else {
        app.session.view.piano.dialog = None;
        return;
    };
    let mut params = shown.params.clone();
    let rows: usize = tool.fields.iter().filter(|field| !matches!(field.2, Input::Fixed)).map(|field| lines(ctx, &field.2)).sum();
    let size = vec2(WIDTH, rows as f32 * ROW + FOOT + 34.0);
    // Each tool's window has its own size, which egui remembers by the id.
    let (id, mut done) = (egui::Id::unique(("piano.dialog", tool.id)), None);
    let open = widgets::window(app, ctx, id, tool.label, workspace.center() - size / 2.0, workspace, frame, |app, ui| {
        let area = pickers::well(ui, size);
        done = body(app, ui, area, tool, &mut params);
    });
    // Enter applies (and Escape leaves, as in every window), unless a number is being typed.
    done = done.or_else(|| app.entered(ctx, id).then_some(true));
    // A command that refuses its parameters keeps the dialog open on the reason (in the hint bar).
    let closed = match done.filter(|_| open) {
        Some(true) if on_clips(tool) => app.clip_command(tool.command, Value::Object(params.clone())).is_some(),
        Some(true) => app.note_tool(tool.command, Value::Object(params.clone())),
        Some(false) => true,
        None => !open,
    };
    app.session.view.piano.dialog = (!closed).then_some(Dialog { params, ..shown });
}

/// Whether the tool is one of the playlist's, on clips, not one of the piano roll's, on notes.
fn on_clips(tool: &Tool) -> bool {
    !tool.command.starts_with("note.")
}

/// Paints the dialog and applies what is clicked to `params`. Returns what its buttons said:
/// `Some(true)` to apply, `Some(false)` to leave.
fn body(app: &mut LoopcraftApp, ui: &mut Ui, area: Rect, tool: &Tool, params: &mut Map<String, Value>) -> Option<bool> {
    let mut y = area.top();
    for (key, caption, input) in tool.fields {
        if matches!(input, Input::Fixed) {
            continue;
        }
        let tall = lines(ui.ctx(), input) as f32 * ROW;
        let row = Rect::from_min_max(pos2(area.left(), y), pos2(area.right(), y + tall - 6.0));
        y += tall;
        widgets::label(ui.painter(), row.with_max_y(row.top() + ROW - 6.0), caption, 12.0, t::TEXT());
        let (rect, id) = (row.with_min_x(row.left() + CAPTION), format!("piano.dialog.{key}"));
        let Some(value) = params.get_mut(*key) else { continue };
        match *input {
            Input::Number(min, max, _, step) => {
                if let Some(to) = number(app, ui, (&id, caption), rect, value.as_f64().unwrap_or(min), (min, max, step)) {
                    *value = stored(to, step);
                }
            }
            Input::Choice(names) => {
                let choices: Vec<(Value, String)> = names.iter().map(|name| (json!(name), piano::title(name))).collect();
                // Names too wide to share one line share two (or more), each the same height as a row.
                let per = names.len().div_ceil(lines(ui.ctx(), input)).max(1);
                for (n, part) in choices.chunks(per).enumerate() {
                    let line = Rect::from_min_size(rect.min + vec2(0.0, ROW * n as f32), vec2(rect.width(), ROW - 6.0));
                    pick(app, ui, (&id, caption), line, value, part, n * per);
                }
            }
            Input::Switch => {
                let lamp = Rect::from_min_size(rect.min, vec2(rect.height(), rect.height()));
                if widgets::led(app, ui, &id, lamp, value.as_bool() == Some(true), caption).clicked() {
                    *value = json!(value.as_bool() != Some(true));
                }
            }
            Input::Maybe => {
                pick(app, ui, (&id, caption), rect, value, &[(Value::Null, "Keep".into()), (json!(true), "On".into()), (json!(false), "Off".into())], 0);
            }
            Input::Fixed => {}
        }
    }

    let foot = Rect::from_min_max(pos2(area.left(), area.bottom() - 24.0), area.max);
    let (target, buttons) = foot.split_left_right_at_x(foot.right() - 172.0);
    let clips = params.get("clips").and_then(Value::as_array).map_or(1, Vec::len);
    let on = match app.note_targets() {
        _ if on_clips(tool) && clips == 1 => "On the clip".to_string(),
        _ if on_clips(tool) => format!("On the {clips} selected clips"),
        Some(notes) if app.piano.selected.is_empty() => format!("On the {} notes in the time selection", notes.len()),
        Some(notes) if notes.len() == 1 => "On the selected note".to_string(),
        Some(notes) => format!("On the {} selected notes", notes.len()),
        None => "On every note".to_string(),
    };
    widgets::label(ui.painter(), target, &on, 12.0, t::TEXT_DIM());
    let (left, right) = buttons.split_left_right_at_fraction(0.5);
    let what = if on_clips(tool) { "clips" } else { "notes" };
    let leave = widgets::text_button(
        app,
        ui,
        "piano.dialog.cancel",
        left.shrink2(vec2(2.0, 0.0)),
        "Close",
        false,
        &format!("Close without changing the {what} (Escape)"),
    );
    let go = widgets::text_button(
        app,
        ui,
        "piano.dialog.go",
        right.shrink2(vec2(2.0, 0.0)),
        "Apply",
        true,
        &format!("Change the {what}, as one step to undo (Enter)"),
    );
    if go { Some(true) } else { leave.then_some(false) }
}

/// A row of buttons, one per choice (value, caption), the one `value` is on lit: a click sets
/// it. Each registers as `<id>.<n>` and says in the hint bar what it sets `caption` to.
fn pick(app: &mut LoopcraftApp, ui: &Ui, (id, caption): (&str, &str), rect: Rect, value: &mut Value, choices: &[(Value, String)], first: usize) {
    let pitch = (rect.width() + 4.0) / choices.len().max(1) as f32;
    for (n, (choice, name)) in choices.iter().enumerate() {
        let at = Rect::from_min_size(rect.min + vec2(pitch * n as f32, 0.0), vec2(pitch - 4.0, rect.height()));
        if widgets::text_button(app, ui, &format!("{id}.{}", first + n), at, name, choice == value, &format!("{caption}: {name}")) {
            *value = choice.clone();
        }
    }
}

/// How many lines of the dialog a field takes: one, but for a choice whose names, side by side,
/// would not each fit their button with room around them.
fn lines(ctx: &egui::Context, input: &Input) -> usize {
    let Input::Choice(names) = input else { return 1 };
    let widest =
        names.iter().map(|name| ctx.fonts_mut(|fonts| fonts.layout_no_wrap(piano::title(name), t::font(12.0), t::TEXT()).size().x)).fold(0.0, f32::max);
    // The buttons' room: the dialog's well, less its caption column and the gaps between buttons.
    let room = WIDTH - 2.0 * (pickers::PAD + 8.0) - CAPTION + 4.0;
    let fit = ((room / (widest + BUTTON_PAD + 4.0)).floor() as usize).max(1);
    names.len().div_ceil(fit).max(1)
}

/// A number set into the dialog, to drag or to type (`<id>`), between a key that lowers it by a
/// step and one that raises it (`<id>.less`, `<id>.more`). Returns what it was changed to.
fn number(app: &mut LoopcraftApp, ui: &mut Ui, (id, caption): (&str, &str), rect: Rect, value: f64, (min, max, step): (f64, f64, f64)) -> Option<f64> {
    let well = rect.shrink2(vec2(KEY + 6.0, 0.0));
    widgets::sunken(ui.painter(), well, 3.0, t::INSET_DARK());
    let mut typed = value;
    let mut inside =
        ui.new_child(egui::UiBuilder::new().max_rect(well.shrink2(vec2(4.0, 2.0))).layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight)));
    // The well is the frame: the field itself is bare until the pointer is on it.
    let look = &mut inside.visuals_mut().widgets;
    (look.inactive.weak_bg_fill, look.inactive.bg_stroke) = (egui::Color32::TRANSPARENT, egui::Stroke::NONE);
    let field = inside.add(egui::DragValue::new(&mut typed).range(min..=max).speed(step / 4.0).max_decimals(if step >= 1.0 { 0 } else { 2 }));
    app.register(id, field.rect);
    // Named by its caption, which is painted beside it and so not part of it for a screen reader.
    widgets::access(app, ui, field.id, |node| node.set_label(caption));
    if field.hovered() {
        app.hint = "Drag to change, click to type a value".into();
    }
    let mut to = (typed != value).then_some(typed);
    for (name, sign, x, by) in [("less", "−", rect.left(), -step), ("more", "+", rect.right() - KEY, step)] {
        let key = Rect::from_min_size(pos2(x, rect.top()), vec2(KEY, rect.height()));
        if widgets::text_button(app, ui, &format!("{id}.{name}"), key, sign, false, &format!("{caption}: one step {name}")) {
            // Steps of a tenth must not drift: kept to the hundredths the field shows.
            to = Some(((value + by) * 100.0).round() / 100.0);
        }
    }
    to.map(|to| to.clamp(min, max))
}

#[cfg(test)]
mod tests {
    use egui::accesskit::Role;
    use egui_kittest::kittest::{NodeT, Queryable};
    use loopcraft_engine::Session;
    use serde_json::json;

    use super::{Input, PROPS, PROPS_MANY, TOOLS};
    use crate::rig::Rig;

    #[test]
    fn every_level_of_scale_levels_and_the_lfo_has_a_button_its_name_fits_and_picks_it() {
        let mut rig = Rig::with(Session::default(), 1.0 / 60.0);
        let names = ["velocity", "pan", "fine", "cutoff", "resonance", "release"];
        for id in ["scaleLevels", "lfo"] {
            super::open(rig.h.state_mut(), id, &json!({}));
            rig.frames(2);
            let field = TOOLS.iter().find(|tool| tool.id == id).and_then(|tool| tool.fields.iter().find(|f| f.0 == "field"));
            assert!(matches!(field, Some((_, _, Input::Choice(of))) if *of == names), "{id}");
            let buttons: Vec<egui::Rect> = (0..names.len()).map(|n| rig.rect(&format!("piano.dialog.field.{n}"))).collect();
            for (n, (name, at)) in names.iter().zip(&buttons).enumerate() {
                let wide = rig.h.ctx.fonts_mut(|f| f.layout_no_wrap(crate::piano::title(name), crate::theme::font(12.0), egui::Color32::WHITE).size().x);
                assert!(at.width() >= wide + 8.0, "{id}: {name} is {wide} wide in a {} button", at.width());
                assert!(buttons.iter().enumerate().all(|(m, other)| m == n || !other.intersects(*at)), "{id}: {name} overlaps another");
            }
            for (n, name) in names.iter().enumerate() {
                rig.click(&format!("piano.dialog.field.{n}"));
                let picked = rig.app().session.view.piano.dialog.as_ref().map(|d| d.params["field"].clone());
                assert_eq!(picked, Some(json!(name)), "{id}");
            }
            rig.key("Escape");
        }
    }

    #[test]
    fn the_strum_dialog_alternates_chords_past_a_lone_note_as_one_undo_step() {
        let mut session = Session::default();
        let source = [(0, 96, 60), (0, 96, 64), (0, 96, 67), (96, 48, 72), (192, 96, 60), (192, 96, 64), (192, 96, 67)];
        for (start, len, key) in source {
            session.execute("note.add", &json!({"start": start, "len": len, "key": key})).unwrap();
        }
        let mut rig = Rig::with(session, 1.0 / 60.0);
        let notes = |rig: &Rig| {
            let s = &rig.app().session;
            s.project.patterns[0].notes[&s.project.channels[s.channel].id].iter().map(|n| (n.start, n.len, n.key)).collect::<Vec<_>>()
        };
        super::open(rig.h.state_mut(), "strum", &json!({}));
        rig.frames(2);
        rig.click("piano.dialog.alternate");
        rig.click("piano.dialog.go");
        // The first triad up, the lone note where it was, the second triad down.
        assert_eq!(notes(&rig), [(0, 96, 60), (6, 90, 64), (12, 84, 67), (96, 48, 72), (204, 84, 60), (198, 90, 64), (192, 96, 67)]);
        rig.run("edit.undo", json!({}));
        assert_eq!(notes(&rig), source, "one undo puts the attacks together again");
    }

    #[test]
    fn each_number_of_the_note_properties_dialogs_is_named_by_its_caption() {
        let mut rig = Rig::with(Session::default(), 1.0 / 60.0);
        for id in [PROPS, PROPS_MANY] {
            super::open(rig.h.state_mut(), id, &json!({}));
            rig.frames(2);
            let fields = TOOLS.iter().find(|tool| tool.id == id).map_or(&[][..], |tool| tool.fields);
            for (_, caption, _) in fields.iter().filter(|(_, _, input)| matches!(input, Input::Number(..))) {
                let field = rig.h.query_all_by_role_and_label(Role::SpinButton, caption).next();
                assert!(field.is_some_and(|field| field.accesskit_node().numeric_value().is_some()), "{id}: no number named {caption} that tells its value");
            }
            rig.key("Escape");
        }
    }
}
