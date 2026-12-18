//! The export dialog: what File ▸ Export's WAV, FLAC, MP3, MIDI and stems items open instead of
//! rendering at once. It edits the [`RenderOptions`] in `Session::view.export` (so `inspect` shows
//! them), and Export asks the host where to write and then starts `file.export` with them in the
//! background: the dialog closes, and the render strip (`jobs.rs`) shows the export from there.

use egui::{Rect, Sense, Ui, pos2, vec2};
use loopcraft_engine::package::{Channels, Format, Range, RenderOptions, Split, Tail};
use serde_json::json;

use crate::theme as t;
use crate::widgets;
use crate::{FileDialog, LoopcraftApp};

const SIZE: egui::Vec2 = vec2(500.0, 436.0 + 4.0 * ROW);
const PAD: f32 = 12.0;
const ROW: f32 = 30.0;
const LABEL_W: f32 = 112.0;

/// Opens the dialog on the format of export command `id`, keeping what is already set when it
/// is open. Returns whether `id` was such a command.
pub fn open(app: &mut LoopcraftApp, id: &str) -> bool {
    let (format, split) = match id {
        "file.export" => (Format::Wav, Split::Single),
        "file.exportFlac" => (Format::Flac, Split::Single),
        "file.exportMp3" => (Format::Mp3, Split::Single),
        "file.exportOgg" => (Format::Ogg, Split::Single),
        "file.exportMidi" => (Format::Midi, Split::Single),
        "file.exportStems" => (Format::Wav, Split::Channels),
        _ => return false,
    };
    let session = &mut app.session;
    // Dither is the right default for a person; commands keep it off so their output never changes.
    let mode = if session.project.clips.is_empty() { Range::Pattern } else { Range::Song };
    let options = session.view.export.unwrap_or(RenderOptions { mode, dither: true, ..RenderOptions::default() });
    session.view.export = Some(RenderOptions { format, split, ..options });
    true
}

fn window_id() -> egui::Id {
    egui::Id::unique("export")
}

pub fn show(app: &mut LoopcraftApp, ctx: &egui::Context, workspace: Rect, frame: egui::Frame) {
    let Some(mut options) = app.session.view.export else { return };
    let mut done = false;
    let open =
        widgets::window(app, ctx, window_id(), "Export", workspace.center() - SIZE / 2.0, workspace, frame, |app, ui| done = body(app, ui, &mut options));
    app.session.view.export = (open && !done).then_some(options);
}

/// Asks the host where to write and starts the export there. Returns whether it was started: a
/// cancelled file dialog or an export that is refused (its reason is in the hint bar) keeps the
/// dialog open.
fn export(app: &mut LoopcraftApp, options: &RenderOptions) -> bool {
    let Some(path) = pick_path(app, options.format, options.split) else { return false };
    let mut params = json!(options);
    if options.format == Format::Midi {
        params["split"] = json!(Split::Single);
    }
    params["path"] = json!(path);
    // (A MIDI file is written at once: there is nothing to render.)
    params["background"] = json!(true);
    app.exec("file.export", params).is_some()
}

fn pick_path(app: &mut LoopcraftApp, format: Format, split: Split) -> Option<String> {
    let dialog = match (format, split) {
        (Format::Midi, _) => FileDialog::ExportMidi,
        (Format::Wav, Split::Single) => FileDialog::ExportWav,
        (Format::Flac, Split::Single) => FileDialog::ExportFlac,
        (Format::Mp3, Split::Single) => FileDialog::ExportMp3,
        (Format::Ogg, Split::Single) => FileDialog::ExportOgg,
        _ => FileDialog::ExportFolder,
    };
    let mut path = app.picker.as_mut()?(dialog)?;
    // A name typed without an extension gets the format's, as a saved project gets its own: not
    // every host's file dialog adds it.
    if dialog != FileDialog::ExportFolder && std::path::Path::new(&path).extension().is_none() {
        let extension = match format {
            Format::Wav => "wav",
            Format::Flac => "flac",
            Format::Mp3 => "mp3",
            Format::Ogg => "ogg",
            Format::Midi => "mid",
        };
        path = format!("{path}.{extension}");
    }
    Some(path)
}

pub(crate) fn piano_score(app: &mut LoopcraftApp) {
    if let Some(path) = pick_path(app, Format::Midi, Split::Single) {
        app.exec("file.exportMidi", json!({"path": path, "what": "channel"}));
    }
}

/// The rows of a dialog of options: a caption on the left, the control's rect on the right. Its
/// controls register under `prefix`.
pub(crate) struct Rows {
    pub area: Rect,
    pub y: f32,
    pub prefix: &'static str,
}

impl Rows {
    pub(crate) fn next(&mut self, ui: &Ui, caption: &str) -> Rect {
        let row = Rect::from_min_max(pos2(self.area.left(), self.y), pos2(self.area.right(), self.y + ROW - 6.0));
        self.y += ROW;
        widgets::label(ui.painter(), row, caption, 12.0, t::TEXT());
        Rect::from_min_max(pos2(row.left() + LABEL_W, row.top()), row.max)
    }

    /// A row of buttons, one per choice (value, id, caption) with the current one lit. Each
    /// registers as `<prefix>.<key>.<id>`.
    pub(crate) fn pick<T: Copy + PartialEq>(
        &mut self,
        app: &mut LoopcraftApp,
        ui: &Ui,
        key: &str,
        caption: &str,
        value: &mut T,
        choices: &[(T, &str, &str)],
        hint: &str,
    ) {
        let rect = self.next(ui, caption);
        let pitch = (rect.width() + 4.0) / choices.len() as f32;
        for (n, (choice, id, name)) in choices.iter().enumerate() {
            let at = Rect::from_min_size(rect.min + vec2(pitch * n as f32, 0.0), vec2(pitch - 4.0, rect.height()));
            let id = format!("{}.{key}.{id}", self.prefix);
            if widgets::text_button(app, ui, &id, at, name, choice == value, hint) {
                *value = *choice;
            }
            // A screen reader hears which choice is lit, as the eye sees it.
            widgets::access(app, ui, egui::Id::unique(&id), |node| node.set_selected(choice == value));
        }
    }

    /// An on/off light, registered as `<prefix>.<key>`.
    pub(crate) fn toggle(&mut self, app: &mut LoopcraftApp, ui: &Ui, key: &str, caption: &str, value: &mut bool, hint: &str) {
        let rect = self.next(ui, caption);
        let lamp = Rect::from_min_size(rect.min, vec2(rect.height(), rect.height()));
        if widgets::led(app, ui, &format!("{}.{key}", self.prefix), lamp, *value, hint).clicked() {
            *value = !*value;
        }
    }
}

/// How long and how large the export will be, or why there is nothing to export.
fn estimate(app: &LoopcraftApp, o: &RenderOptions) -> Result<String, &'static str> {
    let seconds = o.seconds(&app.session).map_err(|_| "No loop region is set: mark one in the playlist first")?;
    if seconds <= 0.0 {
        return Err("Nothing to export yet: the playlist is empty");
    }
    let length = format!("Length {}:{:04.1}", (seconds / 60.0) as u32, seconds % 60.0);
    if o.format == Format::Midi {
        return Ok(length);
    }
    let rings = o.tail_mode == Tail::Leave && o.tail > 0.0;
    // An MP3 or Ogg Vorbis file is its bitrate (kilobits, so 125 bytes, a second); the others their channels of samples.
    let channels = if o.format == Format::Wav && o.channels != Channels::Stereo { 1.0 } else { 2.0 };
    let rate =
        if matches!(o.format, Format::Mp3 | Format::Ogg) { f64::from(o.bitrate) * 125.0 } else { f64::from(o.sample_rate) * channels * f64::from(o.bits / 8) };
    let megabytes = (seconds + if rings { f64::from(o.tail) } else { 0.0 }) * rate / 1e6;
    // A tail ends when it is silent, and lossless packing depends on the music: both only shrink the file.
    Ok(format!(
        "{length}{}, {}{megabytes:.1} MB{}",
        if rings { format!(" + up to {} s tail", o.tail) } else { String::new() },
        if rings || o.format == Format::Flac { "up to " } else { "" },
        if o.split == Split::Single { "" } else { " per file" },
    ))
}

/// Paints the dialog and applies what is clicked to `o`. Returns whether the dialog is done with
/// (exported or cancelled).
fn body(app: &mut LoopcraftApp, ui: &mut Ui, o: &mut RenderOptions) -> bool {
    let (rect, _) = ui.allocate_exact_size(SIZE, Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(rect, egui::CornerRadius { nw: 0, ne: 0, sw: 4, se: 4 }, t::RACK());
    let inner = rect.shrink(PAD);
    let panel = Rect::from_min_max(inner.min, inner.max - vec2(0.0, 60.0));
    widgets::sunken(&p, panel, 4.0, t::INSET());
    let mut rows = Rows { area: panel.shrink(10.0), y: panel.top() + 10.0, prefix: "export" };

    // What does not apply to the choices made stays in place, faded and out of reach.
    let mut off = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    off.disable();
    let ui = &*ui;
    let when = |applies: bool| if applies { ui } else { &off };

    let formats =
        [(Format::Wav, "wav", "WAV"), (Format::Flac, "flac", "FLAC"), (Format::Mp3, "mp3", "MP3"), (Format::Ogg, "ogg", "OGG"), (Format::Midi, "midi", "MIDI")];
    rows.pick(
        app,
        ui,
        "format",
        "Format",
        &mut o.format,
        &formats,
        "WAV and FLAC hold the sound exactly, MP3 and OGG a small copy of it, a MIDI file the notes",
    );
    let (audio, mp3) = (o.format != Format::Midi, o.format == Format::Mp3);
    let lossy = mp3 || o.format == Format::Ogg;
    // What the format cannot hold falls back to what it can.
    if o.format == Format::Flac && o.bits == 32 {
        o.bits = 24;
    }
    if mp3 && o.sample_rate > 48000 {
        o.sample_rate = 48000;
    }
    if !audio && o.mode == Range::Loop {
        o.mode = Range::Song;
    }
    let ranges = [(Range::Song, "song", "Full song"), (Range::Pattern, "pattern", "Pattern"), (Range::Loop, "loop", "Loop region")];
    let ranges = ranges.get(..if audio { 3 } else { 2 }).unwrap_or_default();
    rows.pick(app, ui, "mode", "Range", &mut o.mode, ranges, "The whole playlist, the selected pattern or the loop region");

    let u = when(audio);
    // A pattern has no playlist tracks to split.
    let song = o.mode != Range::Pattern;
    if !song && o.split == Split::Lanes {
        o.split = Split::Single;
    }
    let splits = [
        (Split::Single, "single", "One file"),
        (Split::Tracks, "tracks", "Mixer tracks"),
        (Split::Channels, "channels", "Channels"),
        (Split::Lanes, "lanes", "Playlist tracks"),
    ];
    let splits = splits.get(..if song { 4 } else { 3 }).unwrap_or_default();
    rows.pick(app, u, "split", "Files", &mut o.split, splits, "The mix in one file, or a folder with a file per mixer track, channel or playlist track");
    let rates = [(44100, "44100", "44.1 kHz"), (48000, "48000", "48 kHz"), (88200, "88200", "88.2 kHz"), (96000, "96000", "96 kHz")];
    let rates = rates.get(..if mp3 { 2 } else { 4 }).unwrap_or_default();
    rows.pick(app, u, "rate", "Sample rate", &mut o.sample_rate, rates, "44.1 kHz is the standard for music, 48 kHz for video");
    // A lossy file has a bitrate where the others have a depth.
    if lossy {
        let bitrates =
            [(128, "128", "128 kbit/s"), (160, "160", "160 kbit/s"), (192, "192", "192 kbit/s"), (256, "256", "256 kbit/s"), (320, "320", "320 kbit/s")];
        rows.pick(app, u, "bitrate", "Bitrate", &mut o.bitrate, &bitrates, "More bits a second keep more of the sound in a larger file");
    } else {
        let depths = [(16, "16", "16 bit"), (24, "24", "24 bit"), (32, "32", "32 bit float")];
        let depths = depths.get(..if o.format == Format::Flac { 2 } else { 3 }).unwrap_or_default();
        rows.pick(app, u, "bits", "Bit depth", &mut o.bits, depths, "16 bit for release; 24 bit or float to work on further");
    }
    let layouts = [
        (Channels::Stereo, "stereo", "Stereo"),
        (Channels::Mono, "mono", "Mono"),
        (Channels::Left, "left", "Left only"),
        (Channels::Right, "right", "Right only"),
    ];
    rows.pick(
        app,
        when(o.format == Format::Wav),
        "channels",
        "Channels",
        &mut o.channels,
        &layouts,
        "WAV: both sides, the two mixed into one channel, or one side alone",
    );
    // Dither is for 16 bits only: at other depths its light is out, and the choice kept.
    let dithers = audio && !lossy && o.bits == 16;
    let mut dither = o.dither && dithers;
    rows.toggle(app, when(dithers), "dither", "Dither", &mut dither, "A trace of noise that hides the rounding to 16 bits");
    if dithers {
        o.dither = dither;
    }
    let tails = [(Tail::Cut, "cut", "Cut at the end"), (Tail::Leave, "leave", "Ring out"), (Tail::Wrap, "wrap", "Wrap to the start")];
    rows.pick(app, u, "tail", "Tail", &mut o.tail_mode, &tails, "Sound past the end: cut off, left to ring, or mixed into the start");
    let lengths = [(1.0, "1", "1 s"), (2.0, "2", "2 s"), (4.0, "4", "4 s"), (8.0, "8", "8 s"), (16.0, "16", "16 s")];
    rows.pick(app, when(audio && o.tail_mode != Tail::Cut), "tailSecs", "Longest tail", &mut o.tail, &lengths, "The tail ends at silence, or after this long");
    let peaks = [(None, "off", "Off"), (Some(0.0), "0", "0 dB"), (Some(-0.3), "0.3", "-0.3 dB"), (Some(-1.0), "1", "-1 dB"), (Some(-3.0), "3", "-3 dB")];
    rows.pick(app, u, "normalize", "Normalise", &mut o.normalize, &peaks, "Brings the loudest peak of each file to this level");
    rows.toggle(
        app,
        when(audio && o.split == Split::Tracks),
        "includeMaster",
        "Include master",
        &mut o.include_master,
        "Include master: write the full mix alongside the mixer tracks",
    );
    rows.toggle(app, u, "insertFx", "Insert effects", &mut o.insert_fx, "Off bypasses effects on every mixer track except the master for this export");
    rows.toggle(
        app,
        when(audio && (o.split != Split::Tracks || o.include_master)),
        "masterFx",
        "Master effects",
        &mut o.master_fx,
        "Off exports without the effects on the master track",
    );
    // A MIDI file's own choices, out of reach for sound.
    let m = when(!audio);
    rows.toggle(app, m, "expand", "As heard", &mut o.expand, "Write arpeggios, echoes, layers and swing as they play, not the notes as written");
    rows.toggle(app, m, "oneTrack", "One track", &mut o.one_track, "All channels in one track (a format 0 file), for players that read only one");

    let estimate = estimate(app, o);
    let line = Rect::from_min_max(pos2(inner.left() + 2.0, panel.bottom() + 4.0), pos2(inner.right(), panel.bottom() + 28.0));
    match &estimate {
        Ok(text) => widgets::label(&p, line, text, 12.0, t::TEXT_DIM()),
        Err(why) => widgets::label(&p, line, why, 12.0, t::RECORD()),
    }

    let foot = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 24.0), inner.max);
    let (cancel, go) = Rect::from_min_max(pos2(foot.right() - 196.0, foot.top()), foot.max).split_left_right_at_fraction(0.5);
    let cancelled = widgets::text_button(app, ui, "export.cancel", cancel.shrink2(vec2(2.0, 0.0)), "Cancel", false, "Close without exporting");
    let ready = estimate.is_ok();
    let clicked = widgets::text_button(
        app,
        when(ready),
        "export.go",
        go.shrink2(vec2(2.0, 0.0)),
        "Export…",
        ready,
        "Choose where to save, then export in the background",
    );
    // Enter is the Export button.
    let go = clicked || (ready && app.entered(ui.ctx(), window_id()));
    cancelled || (go && export(app, o))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    #[test]
    fn export_items_open_the_dialog_and_export_asks_for_the_path_then_runs_the_command() {
        let dir = std::env::temp_dir().join(format!("loopcraft-ui-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // The host's file dialog: records what it was asked for and answers with `answer`.
        let (asked, answer) = (Rc::new(RefCell::new(Vec::new())), Rc::new(RefCell::new(None::<String>)));
        let (log, reply) = (asked.clone(), answer.clone());
        let mut app = LoopcraftApp::new(loopcraft_engine::Session::default()).with_file_picker(Box::new(move |dialog| {
            log.borrow_mut().push(dialog);
            reply.borrow().clone()
        }));
        app.exec("channel.step", json!({"channel": 0, "step": 0}));
        // An export is started, and done once the session has carried it on: here, not on a worker.
        app.session.jobs.sliced = true;
        let exported = |app: &mut LoopcraftApp, options: &RenderOptions| {
            let started = export(app, options);
            while app.session.jobs.busy() {
                app.session.poll_jobs();
            }
            started && app.session.jobs.finished.last().is_none_or(|ended| ended.result.is_ok())
        };

        // Nothing is asked and nothing rendered until Export: the items only open the dialog.
        app.invoke("file.exportFlac");
        let opened = app.session.view.export.unwrap();
        assert_eq!((opened.format, opened.split, opened.mode, opened.dither), (Format::Flac, Split::Single, Range::Pattern, true));
        app.session.view.export = Some(RenderOptions { sample_rate: 8000, tail_mode: Tail::Cut, ..opened });
        app.invoke("file.exportStems");
        let options = app.session.view.export.unwrap();
        assert_eq!((options.format, options.split, options.sample_rate), (Format::Wav, Split::Channels, 8000), "another item keeps what was set");
        assert!(asked.borrow().is_empty() && !open(&mut app, "file.exportZip"));
        assert_eq!(estimate(&app, &options).unwrap(), "Length 0:01.8, 0.1 MB per file");
        // A WAV file of one channel is half the size; other formats stay stereo.
        let big = RenderOptions { sample_rate: 96000, bits: 32, ..options };
        let sized = |format, channels| estimate(&app, &RenderOptions { format, channels, ..big }).unwrap();
        assert_eq!(
            [sized(Format::Wav, Channels::Stereo), sized(Format::Wav, Channels::Left), sized(Format::Flac, Channels::Mono)],
            ["Length 0:01.8, 1.4 MB per file", "Length 0:01.8, 0.7 MB per file", "Length 0:01.8, up to 1.4 MB per file"]
        );
        assert!(
            estimate(&app, &RenderOptions { mode: Range::Loop, ..options }).is_err()
                && estimate(&app, &RenderOptions { mode: Range::Song, ..options }).is_err()
        );

        // A cancelled file dialog leaves the dialog as it was; so does an export that fails.
        assert!(!export(&mut app, &options) && *asked.borrow() == [FileDialog::ExportFolder]);
        *answer.borrow_mut() = Some(dir.join("stems").to_str().unwrap().to_string());
        assert!(!export(&mut app, &RenderOptions { mode: Range::Loop, ..options }) && app.status.contains("loop region") && !dir.join("stems").exists());
        assert!(export(&mut app, &options) && app.status.is_empty() && app.session.jobs.busy() && !dir.join("stems").exists(), "started, not yet made");
        while app.session.jobs.busy() {
            app.session.poll_jobs();
        }
        assert!(dir.join("stems").join("01 Kick.wav").is_file());
        // Each format asks for its own kind of file. An MP3 file's size is its bitrate's.
        let mp3 = RenderOptions { format: Format::Mp3, split: Split::Single, sample_rate: 44100, bitrate: 320, ..options };
        assert_eq!(
            (estimate(&app, &mp3).unwrap(), estimate(&app, &RenderOptions { bitrate: 128, ..mp3 }).unwrap()),
            ("Length 0:01.8, 0.1 MB".into(), "Length 0:01.8, 0.0 MB".into())
        );
        app.invoke("file.exportMp3");
        assert_eq!(app.session.view.export.map(|o| (o.format, o.split, o.bitrate)), Some((Format::Mp3, Split::Single, 192)));
        for (format, dialog, name) in [
            (Format::Wav, FileDialog::ExportWav, "a.wav"),
            (Format::Flac, FileDialog::ExportFlac, "a.flac"),
            (Format::Mp3, FileDialog::ExportMp3, "a.mp3"),
            (Format::Midi, FileDialog::ExportMidi, "a.mid"),
        ] {
            *answer.borrow_mut() = Some(dir.join(name).to_str().unwrap().to_string());
            let options = if format == Format::Mp3 { mp3 } else { options };
            let single = RenderOptions { format, split: if format == Format::Midi { Split::Lanes } else { Split::Single }, ..options };
            assert!(exported(&mut app, &single) && asked.borrow().last() == Some(&dialog) && dir.join(name).is_file(), "{name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn insert_effects_can_be_toggled_independently_for_audio() {
        let mut rig = crate::rig::Rig::with(loopcraft_engine::Session::default(), 1.0 / 60.0);
        rig.h.state_mut().invoke("file.export");
        rig.frames(2);
        let effects = |rig: &crate::rig::Rig| rig.app().session.view.export.map(|o| (o.insert_fx, o.master_fx));
        assert_eq!(effects(&rig), Some((true, true)));
        rig.click("export.insertFx");
        assert_eq!(effects(&rig), Some((false, true)));
        rig.click("export.format.midi");
        rig.click("export.insertFx");
        assert_eq!(effects(&rig), Some((false, true)));
        rig.click("export.format.wav");
        rig.click("export.masterFx");
        rig.click("export.insertFx");
        assert_eq!(effects(&rig), Some((true, false)));
    }

    #[test]
    fn wav_channels_are_picked_in_the_dialog_and_out_of_reach_for_other_formats() {
        let mut rig = crate::rig::Rig::with(loopcraft_engine::Session::default(), 1.0 / 60.0);
        let channels = |rig: &crate::rig::Rig| rig.app().session.view.export.map(|o| o.channels);
        rig.h.state_mut().invoke("file.export");
        rig.frames(2);
        assert_eq!(channels(&rig), Some(Channels::Stereo));
        rig.click("export.channels.right");
        assert_eq!(channels(&rig), Some(Channels::Right));
        rig.click("export.format.flac");
        rig.click("export.channels.mono");
        assert_eq!(channels(&rig), Some(Channels::Right), "kept, and out of reach");
        rig.click("export.format.wav");
        rig.click("export.channels.mono");
        assert_eq!(channels(&rig), Some(Channels::Mono));
    }

    #[test]
    fn a_screen_reader_hears_which_wav_layout_is_selected() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::{NodeT, Queryable};

        let mut rig = crate::rig::Rig::with(loopcraft_engine::Session::default(), 1.0 / 60.0);
        rig.h.state_mut().invoke("file.export");
        rig.frames(2);
        let selected = |rig: &crate::rig::Rig| {
            ["Stereo", "Mono", "Left only", "Right only"].map(|label| rig.h.get_by_role_and_label(Role::Button, label).accesskit_node().is_selected())
        };
        assert_eq!(selected(&rig), [Some(true), Some(false), Some(false), Some(false)]);
        rig.h.get_by_role_and_label(Role::Button, "Right only").click_accesskit();
        rig.frames(4);
        assert_eq!(rig.app().session.view.export.map(|o| o.channels), Some(Channels::Right));
        assert_eq!(selected(&rig), [Some(false), Some(false), Some(false), Some(true)]);
    }

    #[test]
    fn a_screen_reader_finds_include_master_by_its_label_and_hears_it_turn() {
        use egui::accesskit::{Role, Toggled};
        use egui_kittest::kittest::{NodeT, Queryable};

        let mut rig = crate::rig::Rig::with(loopcraft_engine::Session::default(), 1.0 / 60.0);
        rig.h.state_mut().invoke("file.export");
        rig.frames(2);
        rig.click("export.split.tracks");
        let told = |rig: &crate::rig::Rig| rig.h.get_by_role_and_label(Role::Switch, "Include master").accesskit_node().toggled();
        let before = rig.app().session.view.export.map(|o| o.include_master).unwrap();
        assert_eq!(told(&rig), Some(Toggled::from(before)));
        rig.h.get_by_role_and_label(Role::Switch, "Include master").click_accesskit();
        rig.frames(4);
        assert_eq!(rig.app().session.view.export.map(|o| o.include_master), Some(!before));
        assert_eq!(told(&rig), Some(Toggled::from(!before)));
    }

    #[test]
    fn a_midi_files_own_choices_are_in_the_dialog_and_out_of_reach_for_sound() {
        let mut rig = crate::rig::Rig::with(loopcraft_engine::Session::default(), 1.0 / 60.0);
        let options = |rig: &crate::rig::Rig| rig.app().session.view.export.map(|o| (o.format, o.expand, o.one_track));
        rig.h.state_mut().invoke("file.exportMidi");
        rig.frames(2);
        rig.click("export.expand");
        rig.click("export.oneTrack");
        assert_eq!(options(&rig), Some((Format::Midi, true, true)));
        // The two rows sit under the others, inside the dialog, above its buttons.
        let (above, last) = (rig.rect("export.masterFx"), rig.rect("export.oneTrack"));
        assert!(rig.rect("export.expand").top() > above.bottom() && last.bottom() < rig.rect("export.go").top(), "{above:?} {last:?}");
        // For sound they stay as set, and out of reach.
        rig.click("export.format.wav");
        rig.click("export.oneTrack");
        assert_eq!(options(&rig), Some((Format::Wav, true, true)));
    }
}
