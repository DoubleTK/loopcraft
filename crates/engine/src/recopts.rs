//! Recording options and the recording in progress: the Options-menu switches (count-in, start on
//! input, blend, loop record, step edit, auto scrolling), the pass over a pattern that played notes
//! are recorded in, step recording, and the score log of what was played lately.
//!
//! A frontend arms Record (`transport.record`), sends every key of the typing keyboard and of its
//! MIDI inputs through `record.key`, and while a pattern plays with Record armed reports the pass
//! with `record.pass`: where it starts, each note, where it wraps and where it ends. The count-in
//! and the wait for input are the renderer's ([`LeadIn`]), so they are exact to the sample.

use std::collections::VecDeque;
use std::sync::Arc;

pub use loopcraft_audio::LeadIn;
use loopcraft_audio::{Renderer, ticks_to_secs};
use loopcraft_project::{MAX_TICK, Note, Project, ROOT_KEY, STEP, Tick};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::commands::{Command, cmd, flag, index, no_history, notes_mut, num, pattern_mut, tick};
use crate::recording::core;
use crate::steps::is_step;
use crate::{Error, Result, Session};

const ON: &str = "on? (toggles when omitted)";

pub const COMMANDS: &[Command] = &[
    cmd("options.precount", "Recording precount", "Options/Recording precount", "", ON, |s, p| option(s, p, |o| &mut o.precount)),
    cmd("options.startOnInput", "Start on input", "Options/Start on input", "", ON, |s, p| option(s, p, |o| &mut o.start_on_input)),
    cmd("options.blendNotes", "Blend recorded notes", "Options/Blend recorded notes", "", ON, |s, p| option(s, p, |o| &mut o.blend_notes)),
    cmd(
        "options.stepEdit",
        "Step edit",
        "Options/Step edit",
        "Ctrl+E",
        "on? (toggles when omitted), at? (moves the step cursor to this tick instead)",
        step_edit,
    ),
    cmd("options.loopRecord", "Loop record", "Options/Loop record", "", ON, |s, p| option(s, p, |o| &mut o.loop_record)),
    cmd("options.recordSteps", "Record as steps", "Options/Record as steps", "", ON, |s, p| option(s, p, |o| &mut o.record_steps)),
    cmd("options.punch", "Punch in and out", "Options/Punch in and out", "", ON, |s, p| option(s, p, |o| &mut o.punch)),
    cmd("options.autoScroll", "Auto scrolling", "Options/Auto scrolling", "", ON, |s, p| option(s, p, |o| &mut o.auto_scroll)),
    cmd("options.recordAutomation", "Record automation", "Options/Record automation", "", ON, |s, p| option(s, p, |o| &mut o.record_automation)),
    cmd("transport.record", "Record", "", "Shift+R", ON, |s, p| {
        s.live.armed = flag(p, "on").unwrap_or(!s.live.armed);
        Ok(json!({"on": s.live.armed}))
    }),
    no_history(cmd("transport.cancelRecording", "Cancel recording", "Tools/Macros/Cancel recording", "", "", cancel)),
    cmd("tools.recordAudio", "One-click audio recording", "Tools/One-click audio recording", "", "", one_click),
    cmd(
        "tools.dumpScoreLog",
        "Dump score log to selected pattern",
        "Tools/Dump score log to selected pattern",
        "",
        "pattern?, grid? (ticks to quantise to; as played when omitted or 1)",
        dump,
    ),
    no_history(cmd("tools.clearScoreLog", "Clear log", "Tools/Clear log", "", "", |s, _| {
        s.live.log.clear();
        Ok(Value::Null)
    })),
    cmd(
        "record.key",
        "Play a note",
        "",
        "",
        "key? (60), on? (true; false lets it go), channel?, vel? (0–1), seconds? (the clock, for the score log), grid? (step-edit note length in ticks)",
        key,
    ),
    cmd("record.rest", "Step edit: rest", "", "Period", "grid? (ticks; a step when omitted)", |s, p| {
        if s.live.armed && s.record.step_edit {
            s.live.advance(step_grid(p));
        }
        Ok(json!({"step": s.live.step}))
    }),
    cmd(
        "record.pass",
        "Record notes",
        "",
        "",
        "channel?, any of: from (the pass starts at this tick), key + start + len? + vel? (a note played in it), to (it has got to this tick: with from, it wrapped)",
        pass,
    ),
];

/// The recording switches of the Options menu. Remembered with the preferences.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordOptions {
    /// Record and Play count one bar of clicks before the song moves.
    pub precount: bool,
    /// Record and Play wait for the first note or sound (and then count nothing).
    pub start_on_input: bool,
    /// Recorded notes join what the pattern holds; off, a pass replaces what it passes over.
    pub blend_notes: bool,
    /// Recording goes on when the pattern wraps; off, it ends there.
    pub loop_record: bool,
    /// A note recorded into the playing pattern is written as a step of the channel rack: on the
    /// step nearest where its key went down, a step long however long it was held.
    pub record_steps: bool,
    /// With Record armed and the song stopped, played notes are written at the step cursor.
    pub step_edit: bool,
    /// The playlist and the piano roll follow the playhead.
    pub auto_scroll: bool,
    /// With Record armed and the song playing, a parameter that is moved writes its automation clip
    /// (see [`crate::autoedit`]).
    pub record_automation: bool,
    /// An audio take keeps only what falls inside the time selection, else the loop region.
    pub punch: bool,
}

impl Default for RecordOptions {
    fn default() -> Self {
        RecordOptions {
            precount: false,
            start_on_input: false,
            blend_notes: true,
            loop_record: true,
            record_steps: false,
            step_edit: false,
            auto_scroll: true,
            record_automation: false,
            punch: false,
        }
    }
}

/// What is being played and recorded right now. Not saved.
#[derive(Default)]
pub struct Live {
    /// Record is armed.
    pub armed: bool,
    /// The step cursor: the tick step edit writes the next played note at.
    pub step: Tick,
    /// A recording was cancelled: a frontend capturing audio lets its take go and resets this.
    pub cancelled: bool,
    /// The keys that are down.
    held: u32,
    /// The grid of the chord written at the step cursor: the cursor moves on when its keys are up.
    stepped: Option<Tick>,
    pass: Option<Pass>,
    /// The pass of automation recording in progress.
    pub(crate) automation: crate::autoedit::Take,
    /// The score log, oldest first.
    log: VecDeque<Played>,
}

/// One trip of a recording take through the pattern.
struct Pass {
    /// Where it began.
    from: Tick,
    /// The notes recorded in it: what a pass that replaces leaves alone.
    kept: Vec<Note>,
    /// The project before the take's first change: what cancelling goes back to.
    before: Option<Arc<Project>>,
}

/// A note in the score log.
struct Played {
    /// The id of the channel it was played on.
    channel: u32,
    key: u8,
    vel: Option<f32>,
    /// When it went down, on the frontend's clock, and for how many seconds (`None` while held).
    at: f64,
    secs: Option<f64>,
}

/// The score log remembers this many seconds…
const LOG_SECS: f64 = 300.0;
/// …and at most this many notes.
const LOG_NOTES: usize = 4096;

impl Live {
    fn advance(&mut self, grid: Tick) {
        self.step = self.step.saturating_add(grid).min(MAX_TICK);
    }

    fn log(&mut self, note: Played, on: bool) {
        if on {
            let now = note.at;
            self.log.push_back(note);
            while self.log.len() > LOG_NOTES || self.log.front().is_some_and(|old| now - old.at > LOG_SECS) {
                self.log.pop_front();
            }
        } else if let Some(down) = self.log.iter_mut().rev().find(|n| n.channel == note.channel && n.key == note.key && n.secs.is_none()) {
            down.secs = Some((note.at - down.at).max(0.0));
        }
    }
}

fn option(s: &mut Session, p: &Value, pick: fn(&mut RecordOptions) -> &mut bool) -> Result<Value> {
    let on = pick(&mut s.record);
    *on = flag(p, "on").unwrap_or(!*on);
    Ok(json!({"on": *on}))
}

/// The length of a step-edit step: the frontend's snap grid, or a step when snap is off.
fn step_grid(p: &Value) -> Tick {
    tick(p, "grid").filter(|grid| *grid > 1).unwrap_or(STEP)
}

fn step_edit(s: &mut Session, p: &Value) -> Result<Value> {
    match tick(p, "at") {
        Some(at) => s.live.step = at,
        None => drop(option(s, p, |o| &mut o.step_edit)?),
    }
    (s.live.held, s.live.stepped) = (0, None);
    Ok(json!({"on": s.record.step_edit, "step": s.live.step}))
}

/// A key of the typing keyboard or of a MIDI keyboard going down or coming up: it sounds, the
/// score log remembers it, and with Record armed it starts a song that waits for input, or (step
/// edit, the song stopped) is written at the step cursor. Keys held together share a step.
fn key(s: &mut Session, p: &Value) -> Result<Value> {
    let on = flag(p, "on").unwrap_or(true);
    core(s, if on { "channel.noteOn" } else { "channel.noteOff" }, p)?;
    let channel = index(p, "channel", s.channel)?;
    let key = num(p, "key").unwrap_or(f64::from(ROOT_KEY)).clamp(0.0, 127.0) as u8;
    if let (Some(id), Some(at)) = (s.project.channels.get(channel).map(|c| c.id), num(p, "seconds").filter(|at| at.is_finite())) {
        s.live.log(Played { channel: id, key, vel: num(p, "vel").map(|v| (v as f32).clamp(0.0, 1.0)), at, secs: None }, on);
    }
    if !on {
        s.live.held = s.live.held.saturating_sub(1);
        if let Some(grid) = s.live.stepped.take_if(|_| s.live.held == 0) {
            s.live.advance(grid);
        }
    } else {
        s.live.held = s.live.held.saturating_add(1);
        if s.live.armed {
            let playing = s.with_renderer(|r| {
                r.go();
                r.playing
            });
            if s.record.step_edit && !playing {
                let grid = step_grid(p);
                core(s, "note.add", &json!({"channel": channel, "start": s.live.step, "key": key, "len": grid, "vel": p.get("vel")}))?;
                s.live.stepped = Some(grid);
            }
        }
    }
    Ok(json!({"step": s.live.step}))
}

/// The addressed channel's notes in the selected pattern, to read; none when there is no such channel.
fn notes_of<'a>(s: &'a Session, p: &Value) -> &'a [Note] {
    let channel = index(p, "channel", s.channel).ok().and_then(|i| s.project.channels.get(i));
    channel.and_then(|ch| s.project.patterns.get(s.pattern)?.notes.get(&ch.id)).map_or(&[], Vec::as_slice)
}

fn pass(s: &mut Session, p: &Value) -> Result<Value> {
    // Lent out while the project is edited; kept whether or not that works.
    let mut open = s.live.pass.take();
    let out = record(s, p, &mut open);
    s.live.pass = open;
    out
}

/// One event of a recording pass. A frontend marks every `record.pass` of a take with the same
/// `drag`, so the take is one undo step.
fn record(s: &mut Session, p: &Value, open: &mut Option<Pass>) -> Result<Value> {
    let (from, to, before) = (tick(p, "from"), tick(p, "to"), s.project.clone());
    match (to, open.as_mut()) {
        (Some(to), Some(pass)) => {
            if !s.record.blend_notes {
                let replaced = |n: &Note| (pass.from..to).contains(&n.start) && !pass.kept.contains(n);
                // Only a pass with something to replace touches the project.
                if notes_of(s, p).iter().any(replaced) {
                    notes_mut(s, p)?.retain(|n| !replaced(n));
                }
            }
            pass.kept.clear();
            match from.filter(|_| s.record.loop_record) {
                Some(from) => pass.from = from,
                // The end of the take: Stop, or the wrap when loop recording is off.
                None => {
                    s.live.armed &= from.is_none();
                    *open = None;
                }
            }
        }
        (_, None) => {
            if let Some(from) = from.filter(|_| s.live.armed) {
                // A new take is a new undo step, even straight after the last one.
                s.last_drag = None;
                *open = Some(Pass { from, kept: Vec::new(), before: None });
            }
        }
        (None, Some(_)) => {}
    }
    if p.get("key").is_some() {
        let note = if s.record.record_steps { as_step(s, p)? } else { p.clone() };
        core(s, "note.add", &note)?;
        let added = notes_of(s, p).last().cloned();
        if let (Some(pass), Some(note)) = (open.as_mut(), &added) {
            pass.kept.push(note.clone());
        }
        // The key struck sounds the step already: the playhead reaching it does not start it again.
        let id = index(p, "channel", s.channel).ok().and_then(|i| s.project.channels.get(i)).map(|c| c.id);
        if let (true, Some(id), Some(n)) = (s.record.record_steps, id, &added) {
            s.with_renderer(|r| r.struck_live(id, n.start, n.key));
        }
    }
    if let Some(pass) = open.as_mut().filter(|_| !Arc::ptr_eq(&before, &s.project)) {
        pass.before.get_or_insert(before);
    }
    Ok(json!({"recording": open.is_some()}))
}

/// A played note as Record as steps writes it: moved to the step nearest where it began (the
/// pattern's first step when that is past its end) and a step long, in place of the step that cell
/// had, so the rack shows one trigger there with the played key and velocity.
fn as_step(s: &mut Session, p: &Value) -> Result<Value> {
    let mut note = p.clone();
    let Some(start) = tick(p, "start") else { return Ok(note) };
    let len = s.project.pattern_len(index(p, "pattern", s.pattern)?);
    let at = Some(start.saturating_add(STEP / 2) / STEP * STEP).filter(|at| *at < len).unwrap_or(0);
    notes_mut(s, p)?.retain(|n| !(is_step(n) && n.start / STEP == at / STEP));
    (note["start"], note["len"]) = (json!(at), json!(STEP));
    Ok(note)
}

/// Stops, and takes back what the take in progress recorded: its notes by undoing its one step
/// (redo has them), its audio by telling the frontend to let the take go.
fn cancel(s: &mut Session, _: &Value) -> Result<Value> {
    s.with_renderer(Renderer::stop);
    s.live.cancelled = true;
    // Only a take whose step is still in the history can be undone.
    let before = s.live.pass.take().and_then(|pass| pass.before).filter(|before| s.undo.iter().any(|(old, _)| Arc::ptr_eq(old, before)));
    if let Some(before) = &before {
        while !Arc::ptr_eq(&s.project, before) && s.step_history(true) {}
    }
    Ok(json!({"notes": before.is_some()}))
}

/// Arms the audio input and Record and plays, in song mode: audio is recorded into the playlist.
fn one_click(s: &mut Session, p: &Value) -> Result<Value> {
    (s.record_audio, s.live.armed) = (true, true);
    if !s.song_mode {
        core(s, "transport.mode", &json!({"mode": "song"}))?;
    }
    // The renderer hears that Record is armed before it starts, so a count-in or a wait happens.
    s.sync();
    core(s, "transport.play", p)
}

/// Writes the score log into a pattern: the first note at its start, the rest as far behind it as
/// they were played, in ticks at the project tempo.
fn dump(s: &mut Session, p: &Value) -> Result<Value> {
    let (first, grid) = (s.live.log.front().map_or(0.0, |n| n.at), tick(p, "grid").filter(|grid| *grid > 1));
    let ticks = |secs: f64| {
        let ticks = (secs / ticks_to_secs(&s.project, 1)).clamp(0.0, f64::from(MAX_TICK));
        grid.map_or(ticks.round(), |grid| (ticks / f64::from(grid)).round() * f64::from(grid)) as Tick
    };
    let played: Vec<(u32, Note)> = s
        .live
        .log
        .iter()
        .filter(|n| s.project.channels.iter().any(|c| c.id == n.channel))
        .map(|n| {
            // A key that is still down is a step long.
            let len = n.secs.map_or(STEP, |secs| ticks(secs).max(grid.unwrap_or(1)));
            (n.channel, Note { start: ticks(n.at - first), len, key: n.key, vel: n.vel.unwrap_or(Note::default().vel), ..Note::default() })
        })
        .collect();
    if played.is_empty() {
        return Err(Error::BadParam("the score log is empty: play some notes first".into()));
    }
    let pattern = pattern_mut(s, p)?;
    for (channel, note) in &played {
        pattern.notes.entry(*channel).or_default().push(note.clone());
    }
    Ok(json!({"notes": played.len()}))
}

impl Session {
    /// What Play starts with: nothing unless Record is armed; then the wait for input, else the count-in.
    pub(crate) fn lead_in(&self) -> LeadIn {
        match (self.live.armed, self.record.start_on_input, self.record.precount) {
            (true, true, _) => LeadIn::Input,
            (true, false, true) => LeadIn::Count,
            _ => LeadIn::None,
        }
    }

    /// Whether the switch that the command `id` toggles is on; `None` for a command that is not
    /// a switch. Menus mark the ones that are on.
    pub fn checked(&self, id: &str) -> Option<bool> {
        let o = &self.record;
        Some(match id {
            "options.precount" => o.precount,
            "options.startOnInput" => o.start_on_input,
            "options.blendNotes" => o.blend_notes,
            "options.stepEdit" => o.step_edit,
            "options.loopRecord" => o.loop_record,
            "options.recordSteps" => o.record_steps,
            "options.autoScroll" => o.auto_scroll,
            "options.recordAutomation" => o.record_automation,
            "options.punch" => o.punch,
            "options.monitorInput" => self.monitor_input,
            "options.metronome" => self.metronome,
            "options.typingKeyboard" => self.typing_keyboard,
            "options.recordAudio" => self.record_audio,
            "perform.toggle" => self.perform.on,
            "script.record" => self.scripts.recording().is_some(),
            "view.layout" => self.view.layout == crate::views::Layout::Tiled,
            _ => return None,
        })
    }

    /// The `options` of [`Session::inspect`]: the switches, and where recording stands.
    pub(crate) fn options(&self) -> Value {
        let mut out = json!(self.record);
        for (name, value) in [
            ("record_audio", json!(self.record_audio)),
            ("monitor_input", json!(self.monitor_input)),
            ("record_track", json!(self.view.arrange.armed)),
            ("armed", json!(self.live.armed)),
            ("step_cursor", json!(self.live.step)),
            ("score_log", json!(self.live.log.len())),
        ] {
            out[name] = value;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &mut Session, id: &str, p: Value) -> Value {
        s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
    }

    /// A session with Record armed and notes at these (start, key)s on the selected channel.
    fn armed(notes: &[(u32, u8)]) -> Session {
        let mut s = Session::default();
        for (start, key) in notes {
            run(&mut s, "note.add", json!({"start": start, "key": key}));
        }
        run(&mut s, "transport.record", json!({}));
        s
    }

    /// (start, key, len) of the selected channel's notes in the selected pattern, in order.
    fn notes(s: &Session) -> Vec<(u32, u8, u32)> {
        let mut notes: Vec<_> = notes_of(s, &json!({})).iter().map(|n| (n.start, n.key, n.len)).collect();
        notes.sort_unstable();
        notes
    }

    /// One event of a take, marked as a frontend marks it.
    fn take(s: &mut Session, mut event: Value) -> Value {
        event["drag"] = json!("take");
        run(s, "record.pass", event)
    }

    #[test]
    fn the_switches_toggle_show_in_inspect_and_choose_the_lead_in() {
        let mut s = Session::default();
        assert_eq!(s.record, RecordOptions::default());
        for (id, name, default) in [
            ("options.precount", "precount", false),
            ("options.startOnInput", "start_on_input", false),
            ("options.blendNotes", "blend_notes", true),
            ("options.stepEdit", "step_edit", false),
            ("options.loopRecord", "loop_record", true),
            ("options.autoScroll", "auto_scroll", true),
        ] {
            assert_eq!((s.checked(id), &s.inspect()["options"][name]), (Some(default), &json!(default)), "{id}");
            assert_eq!(run(&mut s, id, json!({}))["on"], !default);
            assert_eq!((s.checked(id), &s.inspect()["options"][name], &json!(s.prefs())[name]), (Some(!default), &json!(!default), &json!(!default)));
            assert_eq!(run(&mut s, id, json!({"on": default}))["on"], default);
        }
        assert!(s.checked("file.save").is_none() && s.checked("options.metronome") == Some(false) && !s.can_undo() && !s.dirty);

        // Play counts in or waits only with Record armed; the wait wins over the count.
        let lead_in = |s: &Session| s.with_renderer(|r| (r.lead_in, r.leading()));
        run(&mut s, "options.precount", json!({}));
        run(&mut s, "transport.play", json!({}));
        assert_eq!(lead_in(&s), (LeadIn::None, LeadIn::None));
        run(&mut s, "transport.stop", json!({}));
        assert_eq!(run(&mut s, "transport.record", json!({}))["on"], true);
        assert_eq!(s.inspect()["options"]["armed"], true);
        run(&mut s, "transport.play", json!({}));
        assert_eq!(lead_in(&s), (LeadIn::Count, LeadIn::Count));
        run(&mut s, "record.key", json!({"key": 60}));
        assert_eq!(lead_in(&s).1, LeadIn::Count, "a note does not cut the count short");
        run(&mut s, "transport.stop", json!({}));
        run(&mut s, "options.startOnInput", json!({}));
        run(&mut s, "transport.play", json!({}));
        assert_eq!(lead_in(&s), (LeadIn::Input, LeadIn::Input));
        run(&mut s, "record.key", json!({"key": 60}));
        assert_eq!((lead_in(&s).1, s.inspect()["transport"]["playing"].clone()), (LeadIn::None, json!(true)), "the first note starts the song");
        run(&mut s, "transport.record", json!({"on": false}));
        assert_eq!(lead_in(&s).0, LeadIn::None);
    }

    #[test]
    fn a_take_blends_into_the_pattern_as_one_undo_step() {
        let mut s = armed(&[(0, 60), (96, 62)]);
        let steps = s.history().0.len();
        assert_eq!(take(&mut s, json!({"from": 0}))["recording"], true);
        take(&mut s, json!({"key": 64, "start": 0, "len": 48, "vel": 0.5}));
        take(&mut s, json!({"to": 384, "from": 0}));
        take(&mut s, json!({"key": 65, "start": 48}));
        assert_eq!(take(&mut s, json!({"to": 100}))["recording"], false);
        assert_eq!(notes(&s), [(0, 60, 24), (0, 64, 48), (48, 65, 24), (96, 62, 24)], "every lap layers onto what was there");
        assert_eq!(s.history().0.len(), steps + 1);
        assert_eq!(s.history().0.last(), Some(&"Record notes"));

        // The next take is its own step, even with nothing in between.
        take(&mut s, json!({"from": 0}));
        take(&mut s, json!({"key": 67, "start": 24}));
        take(&mut s, json!({"to": 60}));
        assert_eq!(s.history().0.len(), steps + 2);
        run(&mut s, "edit.undo", json!({}));
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(notes(&s), [(0, 60, 24), (96, 62, 24)]);

        // A note without a pass (a frontend that does not follow one) is simply added; a bad one is an error.
        take(&mut s, json!({"key": 70, "start": 12}));
        assert_eq!(notes(&s).len(), 3);
        assert!(s.execute("record.pass", &json!({"key": 70})).is_err() && s.execute("record.pass", &json!({"key": 70, "start": 0, "channel": 99})).is_err());
        assert_eq!(notes(&s).len(), 3);
    }

    #[test]
    fn with_blend_off_a_pass_replaces_what_it_passes_over_and_loop_record_decides_what_a_wrap_does() {
        let mut s = armed(&[(0, 60), (96, 62), (200, 70)]);
        run(&mut s, "options.blendNotes", json!({"on": false}));
        let steps = s.history().0.len();
        take(&mut s, json!({"from": 0}));
        take(&mut s, json!({"key": 64, "start": 0}));
        take(&mut s, json!({"to": 100}));
        assert_eq!(notes(&s), [(0, 64, 24), (200, 70, 24)], "the notes behind the playhead went, the one ahead stayed");
        assert_eq!(s.history().0.len(), steps + 1);
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(notes(&s), [(0, 60, 24), (96, 62, 24), (200, 70, 24)]);

        // Each lap replaces the lap before it, and a lap that plays nothing leaves nothing.
        take(&mut s, json!({"from": 0}));
        take(&mut s, json!({"key": 64, "start": 0}));
        take(&mut s, json!({"to": 384, "from": 0}));
        assert_eq!(notes(&s), [(0, 64, 24)]);
        take(&mut s, json!({"key": 65, "start": 24}));
        take(&mut s, json!({"to": 384, "from": 0}));
        assert_eq!(notes(&s), [(24, 65, 24)]);
        take(&mut s, json!({"to": 384, "from": 0}));
        take(&mut s, json!({"to": 10}));
        assert!(notes(&s).is_empty());
        assert_eq!(s.history().0.len(), steps + 1, "the whole take is one step");
        run(&mut s, "edit.undo", json!({}));

        // Loop record off: the take ends at the first wrap and Record lets go.
        run(&mut s, "options.loopRecord", json!({"on": false}));
        take(&mut s, json!({"from": 192}));
        assert_eq!(take(&mut s, json!({"to": 384, "from": 0}))["recording"], false);
        assert!(!s.live.armed && notes(&s) == [(0, 60, 24), (96, 62, 24)], "only what lay from where it began to the end was replaced");
        assert_eq!(take(&mut s, json!({"from": 0}))["recording"], false, "nothing is recorded with Record off");

        // An empty pass over a project without channels is not an error.
        let mut s = armed(&[]);
        run(&mut s, "options.blendNotes", json!({"on": false}));
        while !s.project.channels.is_empty() {
            run(&mut s, "channel.remove", json!({}));
        }
        take(&mut s, json!({"from": 0}));
        take(&mut s, json!({"to": 384}));
    }

    #[test]
    fn record_as_steps_writes_a_held_key_as_one_editable_step() {
        let mut s = armed(&[]);
        assert_eq!(run(&mut s, "options.recordSteps", json!({}))["on"], true);
        assert_eq!((s.checked("options.recordSteps"), &s.inspect()["options"]["record_steps"]), (Some(true), &json!(true)));
        // A longer note already starts in the third step's cell: it stays, and is not what the rack edits there.
        run(&mut s, "note.add", json!({"start": 2 * STEP, "len": 4 * STEP, "key": 70, "vel": 0.9}));
        // A key struck just before the third step and held through the sixth.
        take(&mut s, json!({"from": 0}));
        take(&mut s, json!({"key": 40, "start": 2 * STEP - 3, "len": 6 * STEP - (2 * STEP - 3), "vel": 0.4}));
        // Struck again on that step, it takes the place of the step; just before the pattern ends, it is the first step.
        take(&mut s, json!({"key": 41, "start": 3 * STEP + 11, "len": STEP * 3, "vel": 0.6}));
        take(&mut s, json!({"key": 42, "start": 3 * STEP + 2, "len": STEP * 3, "vel": 0.9}));
        take(&mut s, json!({"key": 43, "start": 384 - 5, "len": 48}));
        take(&mut s, json!({"to": 384}));
        assert_eq!(notes(&s), [(0, 43, STEP), (2 * STEP, 40, STEP), (2 * STEP, 70, 4 * STEP), (3 * STEP, 42, STEP)]);
        let note = notes_of(&s, &json!({})).iter().find(|n| n.key == 40).cloned().unwrap();
        assert_eq!(note.vel, 0.4);

        // A step like any other: the graph editor edits it, and the edit is in the saved file.
        run(&mut s, "step.set", json!({"step": 2, "velocity": 0.25, "pitch": -12}));
        let dir = std::env::temp_dir().join(format!("loopcraft-record-steps-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = run(&mut s, "file.save", json!({"path": dir.join("steps").to_str().unwrap()}))["path"].as_str().unwrap().to_string();
        run(&mut s, "file.new", json!({}));
        run(&mut s, "file.open", json!({"path": path}));
        let mut cell: Vec<_> = notes_of(&s, &json!({})).iter().filter(|n| n.start == 2 * STEP).map(|n| (n.key, n.vel, n.len)).collect();
        cell.sort_by_key(|n| n.0);
        assert_eq!(cell, [(ROOT_KEY - 12, 0.25, STEP), (70, 0.9, 4 * STEP)], "only the recorded step changed");
        let _ = std::fs::remove_dir_all(dir);

        // Off, a held key is as long as it was held.
        run(&mut s, "options.recordSteps", json!({"on": false}));
        take(&mut s, json!({"key": 50, "start": 300, "len": 72}));
        assert!(notes(&s).contains(&(300, 50, 72)));
    }

    #[test]
    fn cancelling_stops_and_takes_back_the_take() {
        let mut s = armed(&[(0, 60)]);
        run(&mut s, "options.blendNotes", json!({"on": false}));
        run(&mut s, "transport.play", json!({}));
        take(&mut s, json!({"from": 0}));
        take(&mut s, json!({"key": 64, "start": 0}));
        take(&mut s, json!({"to": 384, "from": 0}));
        take(&mut s, json!({"key": 65, "start": 24}));
        assert_eq!(notes(&s), [(0, 64, 24), (24, 65, 24)]);
        assert_eq!(run(&mut s, "transport.cancelRecording", json!({}))["notes"], true);
        assert_eq!(notes(&s), [(0, 60, 24)]);
        assert!(s.live.cancelled && s.live.armed && s.can_redo() && !s.with_renderer(|r| r.playing));
        // The pass is over: what the frontend still reports of it changes nothing.
        take(&mut s, json!({"to": 30}));
        assert_eq!(notes(&s), [(0, 60, 24)]);

        // With nothing recorded there is nothing to take back.
        take(&mut s, json!({"from": 0}));
        assert_eq!(run(&mut s, "transport.cancelRecording", json!({}))["notes"], false);
        assert_eq!(run(&mut s, "transport.cancelRecording", json!({}))["notes"], false);
        assert_eq!(notes(&s), [(0, 60, 24)]);
    }

    #[test]
    fn step_edit_writes_chords_at_the_cursor_and_moves_on() {
        let mut s = armed(&[]);
        let key = |s: &mut Session, key: u8, on: bool| run(s, "record.key", json!({"key": key, "on": on, "vel": 0.5, "grid": 48}))["step"].clone();
        key(&mut s, 60, true);
        key(&mut s, 60, false);
        assert!(notes(&s).is_empty(), "off: keys only sound");
        assert_eq!(run(&mut s, "options.stepEdit", json!({})), json!({"on": true, "step": 0}));

        // Keys held together land on one step; the cursor moves when the last is up.
        key(&mut s, 60, true);
        key(&mut s, 64, true);
        assert_eq!(key(&mut s, 60, false), 0);
        assert_eq!(key(&mut s, 64, false), 48);
        key(&mut s, 67, true);
        key(&mut s, 67, false);
        assert_eq!(notes(&s), [(0, 60, 48), (0, 64, 48), (48, 67, 48)]);
        assert_eq!(notes_of(&s, &json!({}))[0].vel, 0.5);

        // A rest moves on without a note; with snap off a step is a step.
        assert_eq!(run(&mut s, "record.rest", json!({"grid": 48}))["step"], 144);
        assert_eq!(run(&mut s, "record.rest", json!({"grid": 1}))["step"], 144 + STEP);
        assert_eq!(s.inspect()["options"]["step_cursor"], 144 + STEP);
        assert_eq!(run(&mut s, "options.stepEdit", json!({"at": 384})), json!({"on": true, "step": 384}));
        key(&mut s, 72, true);
        key(&mut s, 72, false);
        assert_eq!(notes(&s).last(), Some(&(384, 72, 48)));

        // Not while the song plays, and not with Record off.
        run(&mut s, "transport.play", json!({}));
        key(&mut s, 74, true);
        key(&mut s, 74, false);
        run(&mut s, "transport.stop", json!({}));
        run(&mut s, "transport.record", json!({"on": false}));
        key(&mut s, 76, true);
        key(&mut s, 76, false);
        assert_eq!((notes(&s).len(), run(&mut s, "record.rest", json!({}))["step"].clone()), (4, json!(432)));
    }

    #[test]
    fn the_score_log_remembers_what_was_played_and_dumps_it_at_the_tempo() {
        let mut s = Session::default();
        run(&mut s, "transport.tempo", json!({"bpm": 120}));
        assert!(s.execute("tools.dumpScoreLog", &json!({})).is_err(), "nothing played yet");
        // 192 ticks a second: a half-second note, then one 0.26 s long a second after the first.
        for (key, on, seconds) in [(60, true, 10.0), (60, false, 10.5), (64, true, 11.0), (64, false, 11.26), (67, true, 12.0)] {
            run(&mut s, "record.key", json!({"key": key, "on": on, "seconds": seconds, "vel": 0.25}));
        }
        run(&mut s, "record.key", json!({"key": 70}));
        assert_eq!(s.inspect()["options"]["score_log"], 3, "a key without a clock reading is not logged");
        assert!(notes(&s).is_empty() && s.history().0 == ["Set tempo"], "playing writes nothing");

        assert_eq!(run(&mut s, "tools.dumpScoreLog", json!({}))["notes"], 3);
        assert_eq!(notes(&s), [(0, 60, 96), (192, 64, 50), (384, 67, STEP)], "as played; the held key is a step long");
        assert_eq!(notes_of(&s, &json!({}))[0].vel, 0.25);
        run(&mut s, "edit.undo", json!({}));
        assert!(notes(&s).is_empty(), "one undo step");
        run(&mut s, "pattern.add", json!({}));
        assert_eq!(run(&mut s, "tools.dumpScoreLog", json!({"grid": 24}))["notes"], 3);
        assert_eq!((s.pattern, notes(&s)), (1, vec![(0, 60, 96), (192, 64, 48), (384, 67, STEP)]), "quantised, into the selected pattern");

        // Notes of a channel that is gone are left out; clearing empties the log.
        let channels = s.project.channels.len();
        run(&mut s, "channel.remove", json!({"channel": 0}));
        assert!(s.execute("tools.dumpScoreLog", &json!({})).is_err() && s.project.channels.len() == channels - 1);
        run(&mut s, "tools.clearScoreLog", json!({}));
        assert_eq!(s.inspect()["options"]["score_log"], 0);

        // The log is bounded in notes and in time.
        for i in 0..LOG_NOTES + 10 {
            run(&mut s, "record.key", json!({"key": 60, "seconds": i as f64 * 0.001}));
        }
        assert_eq!(s.live.log.len(), LOG_NOTES);
        run(&mut s, "record.key", json!({"key": 60, "seconds": LOG_SECS + 1.0005}));
        assert_eq!(s.live.log.len(), LOG_NOTES - 990, "the notes of the first second went: they are older than the window");
    }

    #[test]
    fn one_click_audio_recording_arms_everything_and_plays() {
        let mut s = Session::default();
        run(&mut s, "options.precount", json!({}));
        assert_eq!(run(&mut s, "tools.recordAudio", json!({}))["playing"], true);
        assert!(s.record_audio && s.live.armed && s.song_mode);
        assert_eq!(s.with_renderer(|r| (r.playing, r.leading(), r.mode)), (true, LeadIn::Count, loopcraft_audio::PlayMode::Song));
    }
}
