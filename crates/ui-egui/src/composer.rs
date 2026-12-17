//! The generator windows of the Tools menu: the riff machine and the chord progression tool.
//!
//! Each edits its settings in `Session::view.composer` (so `inspect` shows them) and makes no
//! notes itself: the chord tool runs `tools.chordProgression` when asked to, and the riff
//! machine runs `tools.riffMachine` on every change, under one undo-merge key for the sitting,
//! so what is heard is always what the settings say and Cancel takes all of it back.

use std::fmt::Display;

use egui::{Align2, Rect, Sense, Ui, pos2, vec2};
use loopcraft_engine::composer::{self, Harmony, PROGRESSIONS, RiffParams};
use loopcraft_engine::pianoroll::SCALES;
use serde_json::json;

use crate::LoopcraftApp;
use crate::piano::{NOTE_NAMES, title};
use crate::theme as t;
use crate::widgets;

const PAD: f32 = 12.0;
const ROW: f32 = 30.0;
const HEAD: f32 = 24.0;
const LABEL_W: f32 = 96.0;
/// A column of controls, and the strip under the columns that holds a window's buttons.
const COLUMN_W: f32 = 400.0;
const FOOT: f32 = 36.0;
/// The space a column of `heads` section headings and `rows` rows takes.
const fn column_h(heads: f32, rows: f32) -> f32 {
    heads * HEAD + rows * ROW
}
const CHORDS_SIZE: egui::Vec2 = vec2(COLUMN_W + 2.0 * PAD + 20.0, column_h(2.0, 9.0) + 2.0 * PAD + 14.0 + FOOT);
const RIFF_SIZE: egui::Vec2 = vec2(2.0 * COLUMN_W + 2.0 * PAD + 44.0, column_h(4.0, 8.0) + 2.0 * PAD + 14.0 + FOOT);
/// Longest progression typed.
const MAX_TYPED: usize = 96;

pub fn show(app: &mut LoopcraftApp, ctx: &egui::Context, workspace: Rect, frame: egui::Frame) {
    riff(app, ctx, workspace, frame);
    chords(app, ctx, workspace, frame);
}

/// A generator's window: a well for its controls over a strip for its buttons. `body` paints
/// both and says what the buttons said: `Some(true)` to go ahead, `Some(false)` to leave, which
/// the title bar's close button says too.
fn window(
    app: &mut LoopcraftApp,
    ctx: &egui::Context,
    workspace: Rect,
    frame: egui::Frame,
    title: &str,
    size: egui::Vec2,
    body: impl FnOnce(&mut LoopcraftApp, &mut Ui, Rect, Rect) -> Option<bool>,
) -> Option<bool> {
    let (id, mut done) = (egui::Id::unique(("composer", title)), None);
    let open = widgets::window(app, ctx, id, title, workspace.center() - size / 2.0, workspace, frame, |app, ui| {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let p = ui.painter().clone();
        p.rect_filled(rect, egui::CornerRadius { nw: 0, ne: 0, sw: 4, se: 4 }, t::RACK());
        let (panel, foot) = rect.shrink(PAD).split_top_bottom_at_y(rect.bottom() - PAD - FOOT);
        widgets::sunken(&p, panel, 4.0, t::INSET());
        done = body(app, ui, panel.shrink2(vec2(10.0, 7.0)), foot.with_min_y(foot.bottom() - 24.0));
    });
    // Enter is the button that goes ahead.
    if open { done.or_else(|| app.entered(ctx, id).then_some(true)) } else { Some(false) }
}

/// What the generators write to, and the window's two buttons: `go` and `leave` are each a
/// caption and a hint. Returns which was clicked, as [`window`] wants it.
fn foot(app: &mut LoopcraftApp, ui: &Ui, prefix: &str, rect: Rect, go: (&str, &str), leave: (&str, &str)) -> Option<bool> {
    let session = &app.session;
    let channel = session.project.channels.get(session.channel).map_or("no channel", |ch| ch.name.as_str());
    let pattern = session.project.patterns.get(session.pattern).map_or("no pattern", |pat| pat.name.as_str());
    let (target, buttons) = rect.split_left_right_at_x(rect.right() - 196.0);
    widgets::label(ui.painter(), target.shrink2(vec2(2.0, 0.0)), &format!("Replaces the notes of {channel} in {pattern}"), 12.0, t::TEXT_DIM());
    let (left, right) = buttons.split_left_right_at_fraction(0.5);
    let left_it = widgets::text_button(app, ui, &format!("{prefix}.cancel"), left.shrink2(vec2(2.0, 0.0)), leave.0, false, leave.1);
    let went = widgets::text_button(app, ui, &format!("{prefix}.go"), right.shrink2(vec2(2.0, 0.0)), go.0, true, go.1);
    if went { Some(true) } else { left_it.then_some(false) }
}

/// A column of a generator window: section headings, and rows with a caption on the left and the
/// control's rect on the right. Its controls register as `<prefix>.<key>`.
struct Column<'a> {
    prefix: &'a str,
    area: Rect,
    y: f32,
}

impl Column<'_> {
    fn id(&self, key: &str) -> String {
        format!("{}.{key}", self.prefix)
    }

    /// A section's heading. With `dice` (a key and a hint) it has a button that throws them:
    /// returns whether that was clicked.
    fn section(&mut self, app: &mut LoopcraftApp, ui: &Ui, title: &str, dice: Option<(&str, &str)>) -> bool {
        let head = Rect::from_min_max(pos2(self.area.left(), self.y), pos2(self.area.right(), self.y + HEAD - 4.0));
        self.y += HEAD;
        ui.painter().text(head.left_center(), Align2::LEFT_CENTER, title.to_uppercase(), t::display(11.5), t::TEXT_DIM());
        dice.is_some_and(|(key, hint)| widgets::text_button(app, ui, &self.id(key), head.with_min_x(head.right() - 84.0), "Throw dice", false, hint))
    }

    fn next(&mut self, ui: &Ui, caption: &str) -> Rect {
        let row = Rect::from_min_max(pos2(self.area.left(), self.y), pos2(self.area.right(), self.y + ROW - 6.0));
        self.y += ROW;
        widgets::label(ui.painter(), row, caption, 12.0, t::TEXT());
        row.with_min_x(row.left() + LABEL_W)
    }

    /// A row of buttons, one per choice (value, caption) with the `current` one lit; returns the
    /// one clicked. Each registers as `<prefix>.<key>.<value>`.
    fn pick<T: Copy + PartialEq + Display>(
        &mut self,
        app: &mut LoopcraftApp,
        ui: &Ui,
        key: &str,
        caption: &str,
        current: T,
        choices: &[(T, &str)],
        hint: &str,
    ) -> Option<T> {
        let rect = self.next(ui, caption);
        let pitch = (rect.width() + 4.0) / choices.len().max(1) as f32;
        let mut picked = None;
        for (n, (choice, name)) in choices.iter().enumerate() {
            let at = Rect::from_min_size(rect.min + vec2(pitch * n as f32, 0.0), vec2(pitch - 4.0, rect.height()));
            if widgets::text_button(app, ui, &format!("{}.{choice}", self.id(key)), at, name, *choice == current, hint) {
                picked = Some(*choice);
            }
        }
        picked
    }

    /// A row of drop-down over `options`, showing `shown`; returns the entry picked.
    fn choose(
        &mut self,
        app: &mut LoopcraftApp,
        ui: &Ui,
        key: &str,
        caption: &str,
        shown: &str,
        options: &[&str],
        current: Option<usize>,
        hint: &str,
    ) -> Option<usize> {
        let rect = self.next(ui, caption);
        widgets::dropdown(app, ui, &self.id(key), rect, shown, options, current, hint)
    }
}

/// The rows both generators share: key, scale and progression, then how the chords are laid
/// out. `seed` is the riff machine's: with it the progression has dice to throw.
fn harmony(app: &mut LoopcraftApp, ui: &mut Ui, col: &mut Column, h: &mut Harmony, seed: Option<&mut u32>) {
    let dice = seed.is_some().then_some(("dice.progression", "Throws another progression"));
    if let (true, Some(seed)) = (col.section(app, ui, "Progression", dice), seed) {
        *seed = composer::roll(*seed);
        h.progression = composer::thrown(*seed).to_string();
    }
    let keys: Vec<(u8, &str)> = (0..).zip(NOTE_NAMES).collect();
    if let Some(root) = col.pick(app, ui, "root", "Key", h.root, &keys, "The note the scale starts on") {
        h.root = root;
    }
    let scales: Vec<String> = SCALES.iter().map(|scale| title(scale.0)).collect();
    let scales: Vec<&str> = scales.iter().map(String::as_str).collect();
    let current = SCALES.iter().position(|scale| scale.0 == h.scale);
    if let Some(scale) =
        col.choose(app, ui, "scale", "Scale", &title(&h.scale), &scales, current, "Every note written is in this scale").and_then(|n| SCALES.get(n))
    {
        h.scale = scale.0.to_string();
    }
    let presets: Vec<&str> = PROGRESSIONS.iter().map(|preset| preset.0).collect();
    let current = PROGRESSIONS.iter().position(|preset| preset.1 == h.progression.trim());
    let shown = current.and_then(|n| presets.get(n)).copied().unwrap_or(if h.progression.trim().is_empty() { "Picked by the dice" } else { "Your own" });
    if let Some(preset) =
        col.choose(app, ui, "preset", "Progression", shown, &presets, current, "Well-worn chord progressions").and_then(|n| PROGRESSIONS.get(n))
    {
        h.progression = preset.1.to_string();
    }
    let well = col.next(ui, "Chords");
    widgets::sunken(ui.painter(), well, 3.0, t::INSET_DARK());
    let inside = well.shrink2(vec2(8.0, 0.0));
    let mut typed = ui.new_child(egui::UiBuilder::new().max_rect(inside).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let edit = egui::TextEdit::singleline(&mut h.progression).char_limit(MAX_TYPED).frame(egui::Frame::NONE).margin(0.0);
    let edit = typed.add(edit.hint_text("1 5 6 4").font(t::font(13.0)).text_color(t::TEXT()).desired_width(inside.width()));
    app.register(&col.id("progression"), edit.rect);
    if edit.hovered() {
        app.hint = "The chords by scale degree, 1 to 7, as digits or roman numerals: 1 5 6 4".into();
    }

    col.section(app, ui, "Chords", None);
    let voicings = [("triad", "Triad"), ("seventh", "Seventh"), ("open", "Open"), ("power", "Power")];
    if let Some(voicing) = col.pick(app, ui, "voicing", "Voicing", h.voicing.as_str(), &voicings, "Three tones, four, a triad spread wide, or root and fifth") {
        h.voicing = voicing.to_string();
    }
    let inversions = [(0, "Root"), (1, "1st"), (2, "2nd"), (3, "3rd")];
    if let Some(inversion) = col.pick(app, ui, "inversion", "Inversion", h.inversion, &inversions, "How many of a chord's lowest tones go up an octave") {
        h.inversion = inversion;
    }
    let octaves = [(3, "3"), (4, "4"), (5, "5"), (6, "6"), (7, "7")];
    if let Some(octave) = col.pick(app, ui, "octave", "Octave", h.octave, &octaves, "The octave the chords are built in") {
        h.octave = octave;
    }
    let lengths = [(1, "1 bar"), (2, "2 bars"), (4, "4 bars")];
    if let Some(bars) = col.pick(app, ui, "chordBars", "Each chord", h.chord_bars, &lengths, "How long a chord lasts") {
        h.chord_bars = bars;
    }
    let levels = [(0.5, "50%"), (0.65, "65%"), (0.78, "78%"), (0.9, "90%"), (1.0, "100%")];
    if let Some(velocity) = col.pick(app, ui, "velocity", "Velocity", h.velocity, &levels, "How hard the notes are played") {
        h.velocity = velocity;
    }
}

/// Tools ▸ Chord progression tool: Write puts the chords into the selected channel and pattern.
fn chords(app: &mut LoopcraftApp, ctx: &egui::Context, workspace: Rect, frame: egui::Frame) {
    let Some(mut h) = app.session.view.composer.chords.clone() else { return };
    let done = window(app, ctx, workspace, frame, "Chord progression", CHORDS_SIZE, |app, ui, panel, strip| {
        harmony(app, ui, &mut Column { prefix: "chords", area: panel, y: panel.top() }, &mut h, None);
        foot(app, ui, "chords", strip, ("Write", "Write the chords, as one step to undo"), ("Close", "Close without writing"))
    });
    // A progression that cannot be written keeps the window open on the reason (in the hint bar).
    let close = match done {
        Some(true) => app.exec("tools.chordProgression", json!(h)).is_some(),
        Some(false) => true,
        None => false,
    };
    app.session.view.composer.chords = (!close).then_some(h);
}

/// The riff machine's own half: arpeggio, mirrors, levels and length.
fn riff_rows(app: &mut LoopcraftApp, ui: &Ui, col: &mut Column, p: &mut RiffParams) {
    if col.section(app, ui, "Arpeggio", Some(("dice.arp", "Throws another random order of the chord's tones"))) {
        (p.arp, p.arp_seed) = ("random".into(), composer::roll(p.arp_seed));
    }
    let patterns = [("off", "Off"), ("up", "Up"), ("down", "Down"), ("updown", "Up-down"), ("random", "Random")];
    if let Some(arp) = col.pick(app, ui, "arp", "Pattern", p.arp.as_str(), &patterns, "Chords played whole, or tone by tone in this order") {
        p.arp = arp.to_string();
    }
    let ranges = [(1, "1 octave"), (2, "2"), (3, "3"), (4, "4")];
    if let Some(range) = col.pick(app, ui, "range", "Range", p.range, &ranges, "How many octaves the arpeggio climbs through") {
        p.range = range;
    }
    let steps = [(96, "1/4"), (48, "1/8"), (24, "1/16"), (12, "1/32")];
    if let Some(step) = col.pick(app, ui, "step", "Step", p.step, &steps, "The time from one arpeggio note to the next") {
        p.step = step;
    }
    let gates = [(0.25, "25%"), (0.5, "50%"), (0.75, "75%"), (1.0, "100%")];
    if let Some(gate) = col.pick(app, ui, "gate", "Gate", p.gate, &gates, "How much of its step a note sounds for") {
        p.gate = gate;
    }

    col.section(app, ui, "Mirror", None);
    let row = col.next(ui, "Flip");
    for (n, (key, name, on, hint)) in [
        ("flipTime", "In time", &mut p.flip_time, "Plays the riff backwards"),
        ("flipPitch", "In pitch", &mut p.flip_pitch, "Turns the riff upside down, within the scale"),
    ]
    .into_iter()
    .enumerate()
    {
        let lamp = Rect::from_min_size(row.min + vec2(n as f32 * 120.0, 0.0), vec2(row.height(), row.height()));
        if widgets::led(app, ui, &col.id(key), lamp, *on, hint).clicked() {
            *on = !*on;
        }
        widgets::label(ui.painter(), Rect::from_min_size(lamp.right_top() + vec2(4.0, 0.0), vec2(86.0, row.height())), name, 12.0, t::TEXT());
    }

    if col.section(app, ui, "Levels", Some(("dice.levels", "Throws other velocities"))) {
        p.level_seed = composer::roll(p.level_seed);
        // Dice thrown at steady levels would show nothing.
        if p.humanize <= 0.0 {
            p.humanize = 0.25;
        }
    }
    let accents = [(0, "Off"), (2, "2nd"), (3, "3rd"), (4, "4th"), (8, "8th")];
    if let Some(accent) = col.pick(app, ui, "accent", "Accent", p.accent, &accents, "Which steps of a bar are played harder") {
        p.accent = accent;
    }
    let strays = [(0.0, "Off"), (0.1, "10%"), (0.25, "25%"), (0.5, "50%")];
    if let Some(humanize) = col.pick(app, ui, "humanize", "Randomise", p.humanize, &strays, "How far velocities stray from note to note") {
        p.humanize = humanize;
    }

    col.section(app, ui, "Fit", None);
    let lengths = [(1, "1 bar"), (2, "2"), (4, "4"), (8, "8"), (16, "16")];
    if let Some(bars) = col.pick(app, ui, "bars", "Length", p.bars, &lengths, "The progression goes round until the riff is this long") {
        p.bars = bars;
    }
}

/// Tools ▸ Riff machine: every change is written at once, into one undo step for the sitting.
fn riff(app: &mut LoopcraftApp, ctx: &egui::Context, workspace: Rect, frame: egui::Frame) {
    let Some(shown) = app.session.view.composer.riff.clone() else { return };
    let mut p = shown.clone();
    let done = window(app, ctx, workspace, frame, "Riff machine", RIFF_SIZE, |app, ui, panel, strip| {
        let (left, right) = panel.split_left_right_at_x(panel.center().x);
        harmony(app, ui, &mut Column { prefix: "riff", area: left.with_max_x(left.right() - 12.0), y: panel.top() }, &mut p.harmony, Some(&mut p.seed));
        ui.painter().vline(panel.center().x, panel.y_range(), t::line(t::BORDER()));
        riff_rows(app, ui, &mut Column { prefix: "riff", area: right.with_min_x(right.left() + 12.0), y: panel.top() }, &mut p);
        foot(app, ui, "riff", strip, ("Accept", "Keep the riff: one step to undo"), ("Cancel", "Take the riff back out and close"))
    });
    let drag = format!("riff{}", app.session.view.composer.sitting);
    let write = |app: &mut LoopcraftApp, p: &RiffParams| {
        let mut params = json!(p);
        params["drag"] = json!(drag);
        app.exec("tools.riffMachine", params).is_some()
    };
    match done {
        Some(false) => drop(app.exec("tools.riffMachine", json!({"cancel": true, "drag": drag}))),
        // Accept writes what is shown (into the preview's step, when there is one) and closes;
        // a riff that cannot be written keeps the window open on the reason.
        Some(true) => app.session.view.composer.riff = (!write(app, &p)).then_some(p),
        None if p != shown => {
            app.session.view.composer.riff = Some(p.clone());
            write(app, &p);
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;
    use loopcraft_engine::Session;

    use super::*;

    fn harness() -> Harness<'static, LoopcraftApp> {
        // Without the browser: what commands ask of it waits process-wide for the first browser
        // to draw, and the browser's own test must be the one to take it.
        let mut session = Session::default();
        session.view.browser = false;
        Harness::builder().with_size(vec2(1400.0, 900.0)).build_eframe(|_| LoopcraftApp::new(session))
    }

    /// Clicks the control registered as `id`, whole within one frame: another test may change the
    /// interface scale at any moment (the preferences are process-wide), and egui resolves a
    /// frame's input against the frame the place was read from.
    fn click(h: &mut Harness<'_, LoopcraftApp>, id: &str) {
        let at = h.state().widgets.iter().rev().find(|w| w.0 == id).unwrap_or_else(|| panic!("no control '{id}' on screen")).1.center();
        h.event(egui::Event::PointerMoved(at));
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        }
        h.run_steps(3);
    }

    fn notes(h: &Harness<'_, LoopcraftApp>) -> usize {
        let session = &h.state().session;
        session.project.patterns[0].notes.get(&session.project.channels[session.channel].id).map_or(0, Vec::len)
    }

    #[test]
    fn the_riff_machine_previews_each_change_and_cancel_or_accept_ends_the_sitting() {
        let mut h = harness();
        h.state_mut().invoke("tools.riffMachine");
        h.run_steps(3);
        assert!(notes(&h) == 0 && !h.state().session.can_undo(), "opening writes nothing");

        // Each control clicked writes the riff anew, all of it one step to undo.
        click(&mut h, "riff.bars.2");
        assert_eq!((notes(&h), h.state().session.view.composer.riff.as_ref().map(|p| p.bars)), (32, Some(2)));
        click(&mut h, "riff.arp.off");
        click(&mut h, "riff.root.9");
        click(&mut h, "riff.flipPitch");
        let shown = h.state().session.view.composer.riff.clone().unwrap();
        assert_eq!((shown.arp.as_str(), shown.harmony.root, shown.flip_pitch, notes(&h)), ("off", 9, true, 6));
        assert_eq!(h.state().session.history().0, ["Riff machine"]);
        // The dice change what they are for, and say so in the settings.
        click(&mut h, "riff.dice.progression");
        click(&mut h, "riff.dice.arp");
        click(&mut h, "riff.dice.levels");
        let thrown = h.state().session.view.composer.riff.clone().unwrap();
        assert_eq!((thrown.harmony.progression.as_str(), thrown.arp.as_str(), thrown.humanize), (composer::thrown(thrown.seed), "random", 0.25));
        assert!(thrown.seed != shown.seed && thrown.arp_seed != shown.arp_seed && thrown.level_seed != shown.level_seed);

        click(&mut h, "riff.cancel");
        assert!(notes(&h) == 0 && !h.state().session.can_undo() && h.state().session.view.composer.riff.is_none(), "Cancel leaves no trace");

        // Accept alone writes what the window shows.
        h.state_mut().invoke("tools.riffMachine");
        h.run_steps(3);
        click(&mut h, "riff.go");
        assert_eq!((notes(&h), h.state().session.history().0.len(), h.state().session.view.composer.riff.is_none()), (64, 1, true));
    }

    #[test]
    fn the_chord_tool_writes_only_when_asked_and_stays_open_on_what_it_cannot_write() {
        let mut h = harness();
        h.state_mut().invoke("tools.chordProgression");
        h.run_steps(3);
        click(&mut h, "chords.voicing.seventh");
        click(&mut h, "chords.chordBars.2");
        assert!(notes(&h) == 0, "nothing is written until Write");
        h.state_mut().session.view.composer.chords.as_mut().unwrap().progression = "1 9".into();
        click(&mut h, "chords.go");
        assert!(notes(&h) == 0 && h.state().session.view.composer.chords.is_some() && h.state().status.contains("progression"), "{}", h.state().status);
        h.state_mut().session.view.composer.chords.as_mut().unwrap().progression = "2 5 1".into();
        click(&mut h, "chords.go");
        assert_eq!((notes(&h), h.state().session.view.composer.chords.is_none(), h.state().session.history().0), (12, true, vec!["Chord progression tool"]));
        // The Patterns menu's requests reach the playlist's selection.
        h.state_mut().exec("playlist.addClip", json!({"start": 0}));
        h.state_mut().exec("playlist.addClip", json!({"start": 768}));
        h.state_mut().invoke("pattern.selectInPlaylist");
        h.run_steps(2);
        assert_eq!(h.state().playlist.selected, [0, 1]);
    }
}
