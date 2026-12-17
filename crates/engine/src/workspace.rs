//! The workspace's own settings: where files are kept and how many backups of a project stay,
//! which plugins are offered (and which first), what the desk behind the windows looks like, and
//! playlist clips that are grouped to act as one. The settings are preferences (see [`prefs`]);
//! the windows that show them are one field of [`crate::View`].
//!
//! A backup is the project file as it was before a save replaced it, or a recovery copy autosave
//! wrote of a project that has a file, kept in the backup folder under the project's name, the time
//! that version was written and a key for the project file's full path. The engine has no clock:
//! the time is the written file's own modification time, as the file system reports it. Only
//! files named with a project's key count against its limit, so nothing else is ever removed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use loopcraft_project::{Clip, PluginKind, Project};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::commands::{Command, cmd, flag, no_history, text};
use crate::{Error, PROJECT_EXTENSION, Result, Session, arrange, autosave, bounce, library, prefs};

pub const COMMANDS: &[Command] = &[
    cmd("options.files", "File settings", "Options/File settings", "", "open? (toggles when omitted)", files),
    cmd(
        "options.plugins",
        "Manage plugins",
        "Options/Manage plugins",
        "",
        "open? (toggles when omitted) | kind (plugin id) or installed (its place in plugin.installed), favorite?, hidden? (a hidden plugin is not offered; projects that use it still play)",
        plugins,
    ),
    cmd(
        "view.background",
        "Background",
        "View/Background",
        "",
        "open? (toggles when omitted) | style? (shade|solid|grid), tone? (desk|panel|well|deep|accent|mint)",
        background,
    ),
    cmd("options.groups", "Enable groups", "Options/Enable groups", "", "on? (toggles when omitted)", |s, p| {
        let on = flag(p, "on").unwrap_or(!groups_on());
        bounce::sub(s, "options.set", &json!({"groups": on}))?;
        Ok(json!({"on": on}))
    }),
    cmd("playlist.group", "Group clips", "", "", "clips (indexes, two or more; with groups enabled they then act as one)", |s, p| regroup(s, p, true)),
    cmd("playlist.ungroup", "Ungroup clips", "", "", "clips (indexes)", |s, p| regroup(s, p, false)),
    cmd("file.backups", "List backups", "", "", "", |_, _| Ok(json!({"folder": backup_folder(), "backups": backups()}))),
    no_history(cmd("file.restoreBackup", "Restore a backup", "", "", "name (a backup's file name: see file.backups)", restore)),
];

/// The window of this module that is open: one shows at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Window {
    Files,
    Plugins,
    Background,
}

/// How the desk behind the windows is painted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backdrop {
    /// Lit from above: lighter at the top than at the bottom.
    #[default]
    Shade,
    Solid,
    /// Solid, with a faint grid.
    Grid,
}

impl Backdrop {
    pub const ALL: [Backdrop; 3] = [Backdrop::Shade, Backdrop::Solid, Backdrop::Grid];

    /// Its name in `view.background` and in ids.
    pub fn id(self) -> &'static str {
        match self {
            Backdrop::Shade => "shade",
            Backdrop::Solid => "solid",
            Backdrop::Grid => "grid",
        }
    }
}

/// The desk's colour, by the part of the theme it is taken from: every theme has its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    #[default]
    Desk,
    Panel,
    Well,
    Deep,
    Accent,
    Mint,
}

impl Tone {
    pub const ALL: [Tone; 6] = [Tone::Desk, Tone::Panel, Tone::Well, Tone::Deep, Tone::Accent, Tone::Mint];

    /// Its name in `view.background` and in ids.
    pub fn id(self) -> &'static str {
        match self {
            Tone::Desk => "desk",
            Tone::Panel => "panel",
            Tone::Well => "well",
            Tone::Deep => "deep",
            Tone::Accent => "accent",
            Tone::Mint => "mint",
        }
    }
}

/// The preferences of this module, kept among the others (see [`prefs::Prefs`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Backups kept of each project; 0 keeps none.
    pub backups_keep: u32,
    /// Where they go; empty is `backups` in the user data folder.
    pub backup_folder: String,
    /// Plugins listed first, by id.
    pub favorite_plugins: BTreeSet<String>,
    /// Plugins that are not offered, by id.
    pub hidden_plugins: BTreeSet<String>,
    /// Folders looked through for installed plugins, besides the standard ones.
    pub plugin_folders: Vec<String>,
    /// Installed plugins listed first, and those not offered, by key ([`crate::hosting::Found::key`]).
    pub favorite_installed: BTreeSet<String>,
    pub hidden_installed: BTreeSet<String>,
    pub background: Backdrop,
    pub background_tone: Tone,
    /// Grouped clips act as one (Options ▸ Enable groups).
    pub groups: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            backups_keep: 10,
            backup_folder: String::new(),
            favorite_plugins: BTreeSet::new(),
            hidden_plugins: BTreeSet::new(),
            plugin_folders: Vec::new(),
            favorite_installed: BTreeSet::new(),
            hidden_installed: BTreeSet::new(),
            background: Backdrop::default(),
            background_tone: Tone::default(),
            groups: true,
        }
    }
}

/// Most backups kept of one project.
pub const MAX_BACKUPS: u32 = 100;
/// Most folders of one's own looked through for plugins, and installed plugins marked.
const MAX_FOLDERS: usize = 64;
const MAX_KEYS: usize = 4096;
/// Longest folder path kept.
const MAX_PATH: usize = 1024;
/// Characters of a project's name a backup carries.
const MAX_STEM: usize = 100;
/// Files of the backup folder looked at.
const MAX_LISTED: usize = 10_000;
/// Length of a backup's time stamp: `YYYY-MM-DD HH-MM-SS`.
const STAMP: usize = 19;

impl Options {
    /// A hand-edited file cannot ask for a thousand backups or name plugins that do not exist.
    pub(crate) fn clamped(mut self) -> Self {
        self.backups_keep = self.backups_keep.min(MAX_BACKUPS);
        if self.backup_folder.chars().count() > MAX_PATH {
            self.backup_folder = self.backup_folder.chars().take(MAX_PATH).collect();
        }
        for kinds in [&mut self.favorite_plugins, &mut self.hidden_plugins] {
            kinds.retain(|id| PluginKind::from_id(id).is_some());
        }
        self.plugin_folders.retain(|folder| !folder.is_empty() && folder.chars().count() <= MAX_PATH);
        self.plugin_folders.dedup();
        self.plugin_folders.truncate(MAX_FOLDERS);
        for keys in [&mut self.favorite_installed, &mut self.hidden_installed] {
            keys.retain(|key| key.len() <= 2 * MAX_PATH);
            while keys.len() > MAX_KEYS {
                keys.pop_last();
            }
        }
        self
    }
}

fn window(s: &mut Session, p: &Value, window: Window) -> Result<Value> {
    let open = flag(p, "open").unwrap_or(s.view.workspace != Some(window));
    if open {
        s.view.workspace = Some(window);
    } else if s.view.workspace == Some(window) {
        s.view.workspace = None;
    }
    Ok(json!({"open": open}))
}

// ---- files and backups ----

/// LoopCraft's per-user data folder: preferences, the recovery copy, templates and backups.
pub fn data_folder() -> Option<PathBuf> {
    autosave::data_dir()
}

/// Where backups go: the folder the user chose, else `backups` in the data folder.
pub fn backup_folder() -> Option<PathBuf> {
    prefs::with(|p| Some(&p.workspace.backup_folder).filter(|f| !f.is_empty()).map(PathBuf::from)).or_else(|| Some(data_folder()?.join("backups")))
}

fn files(s: &mut Session, p: &Value) -> Result<Value> {
    let mut out = window(s, p, Window::Files)?;
    let prefs = s.prefs();
    for (key, value) in [
        ("data_folder", json!(data_folder())),
        ("backup_folder", json!(backup_folder())),
        ("backups_keep", json!(prefs.workspace.backups_keep)),
        ("autosave_secs", json!(prefs.autosave_secs)),
        ("search_folders", json!(library::folders())),
    ] {
        out[key] = value;
    }
    Ok(out)
}

/// A kept copy of a project file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Backup {
    /// Its file name in the backup folder.
    pub name: String,
    /// The project it is a copy of, by file name.
    pub project: String,
    /// When that version was saved (UTC), as in the file name.
    pub saved: String,
    /// The project file's key ([`key`]) in the name of a backup LoopCraft made; only these are
    /// ever dropped. Files named without one (or older backups) are listed, never removed.
    #[serde(skip)]
    key: Option<String>,
    /// Which of the versions written in the same second this is: later ones count up.
    #[serde(skip)]
    seq: u32,
}

/// `secs` since 1970 as `YYYY-MM-DD HH-MM-SS` (UTC): sorts by time, and is a file name everywhere.
/// The date is the proleptic Gregorian one, counted in 400-year eras from 1 March.
fn stamp(secs: u64) -> String {
    // Year 9999 is the last that fits the stamp.
    let secs = secs.min(253_402_300_799);
    let (days, rest) = (secs / 86_400 + 719_468, secs % 86_400);
    let (era, day_of_era) = (days / 146_097, days % 146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let (day, month) = (day_of_year - (153 * shifted + 2) / 5 + 1, if shifted < 10 { shifted + 3 } else { shifted - 9 });
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {:02}-{:02}-{:02}", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// The backup a file name stands for: `<project> <stamp> <key>[-<seq>].loopproj` as LoopCraft
/// names them, or `<project> <stamp>.loopproj` as earlier versions did.
fn parse(name: &str) -> Option<Backup> {
    let stem = name.strip_suffix(PROJECT_EXTENSION)?.strip_suffix('.')?;
    let tagged = stem.rsplit_once(' ').and_then(|(rest, tag)| {
        let (key, seq) = tag.split_once('-').unwrap_or((tag, "0"));
        let hex = key.len() == 8 && key.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        Some((rest, key.to_string(), seq.parse::<u32>().ok().filter(|_| hex && seq.bytes().all(|b| b.is_ascii_digit()))?))
    });
    let (stem, key, seq) = match tagged {
        Some((rest, key, seq)) => (rest, Some(key), seq),
        None => (stem, None, 0),
    };
    let at = stem.len().checked_sub(STAMP)?;
    let (project, saved) = (stem.get(..at)?.strip_suffix(' ')?, stem.get(at..)?);
    let stamped = saved.bytes().all(|b| b.is_ascii_digit() || b == b'-' || b == b' ');
    stamped.then(|| Backup { name: name.to_string(), project: project.to_string(), saved: saved.to_string(), key, seq })
}

/// The backups in the backup folder, newest first.
pub fn backups() -> Vec<Backup> {
    let Some(entries) = backup_folder().and_then(|dir| std::fs::read_dir(dir).ok()) else { return Vec::new() };
    let mut found: Vec<Backup> = entries.flatten().take(MAX_LISTED).filter_map(|e| parse(&e.file_name().to_string_lossy())).collect();
    found.sort_by(|a, b| b.saved.cmp(&a.saved).then(b.seq.cmp(&a.seq)).then_with(|| a.project.cmp(&b.project)));
    found
}

/// What tells a project file's backups from those of another file of the same name: its full
/// path, hashed.
fn key(path: &str) -> String {
    let full = std::path::absolute(path).unwrap_or_else(|_| PathBuf::from(path));
    format!("{:08x}", loopcraft_audiofile::zip::crc32(full.to_string_lossy().as_bytes()))
}

/// When the file at `path` was last written, in seconds since 1970 (0 if the file system cannot tell).
pub(crate) fn written(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_secs())
}

/// Keeps `bytes`, a version of the project file at `path` written `saved` seconds after 1970, in
/// the backup folder, and drops that file's oldest backups beyond the number kept. Saves keep the
/// file they replace; autosave keeps what it wrote of a project that has a file.
pub(crate) fn keep_backup(path: &str, saved: u64, bytes: &[u8]) -> std::result::Result<Option<String>, String> {
    let keep = prefs::with(|p| p.workspace.backups_keep) as usize;
    if keep == 0 {
        return Ok(None);
    }
    let dir = backup_folder().ok_or("no user data folder to keep backups in")?;
    let project: String = Path::new(path).file_stem().map(|stem| stem.to_string_lossy()).unwrap_or_default().chars().take(MAX_STEM).collect();
    let key = key(path);
    let io = |e: std::io::Error| format!("{}: {e}", dir.display());
    std::fs::create_dir_all(&dir).map_err(io)?;
    // Versions written in the same second each get a name of their own: none replaces another.
    let mut made = None;
    for seq in 0..MAX_BACKUPS {
        let tag = if seq == 0 { key.clone() } else { format!("{key}-{seq}") };
        let name = format!("{project} {} {tag}.{PROJECT_EXTENSION}", stamp(saved));
        match std::fs::File::create_new(dir.join(&name)) {
            Ok(mut file) => {
                if let Err(e) = std::io::Write::write_all(&mut file, bytes) {
                    // A part of a project is no backup.
                    let _ = std::fs::remove_file(dir.join(&name));
                    return Err(io(e));
                }
                made = Some(name);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(io(e)),
        }
    }
    let name = made.ok_or("too many backups in one second")?;
    for old in backups().into_iter().filter(|b| b.key.as_deref() == Some(key.as_str()) && b.project == project).skip(keep) {
        // One that will not go is offered for one more round.
        let _ = std::fs::remove_file(dir.join(old.name));
    }
    Ok(Some(name))
}

/// What `file.save` reports of the backup it made of the file it replaces: its name (none for a
/// first save), or why there is none. A backup that fails is a warning, never a failed save.
pub(crate) fn back_up(path: &str) -> Value {
    let file = Path::new(path);
    // A first save replaces nothing.
    let kept = if file.is_file() {
        std::fs::read(file).map_err(|e| format!("{path}: {e}")).and_then(|bytes| keep_backup(path, written(file), &bytes))
    } else {
        Ok(None)
    };
    match kept {
        Ok(name) => json!({"backup": name}),
        Err(e) => json!({"backup": null, "warning": format!("no backup: {e}")}),
    }
}

fn restore(s: &mut Session, p: &Value) -> Result<Value> {
    // A name, never a path: nothing outside the backup folder is opened.
    let name = text(p, "name").filter(|name| parse(name).is_some() && Path::new(name).file_name().is_some_and(|file| file == *name));
    let name = name.ok_or_else(|| Error::BadParam("'name' (a backup's file name: see file.backups) is required".into()))?;
    let path = backup_folder().map(|dir| dir.join(name)).filter(|path| path.is_file()).ok_or_else(|| Error::NotFound(format!("backup '{name}'")))?;
    let bytes = crate::read_file(&path).map_err(|e| Error::Io(format!("{}: {e}", path.display())))?;
    let project: Project = serde_json::from_slice(&bytes).map_err(|e| Error::Io(format!("{name} is not a LoopCraft project: {e}")))?;
    let warnings = s.replace_project(project, None);
    // Untitled and unsaved: saving asks where to, so it cannot silently replace the file it is a copy of.
    s.dirty = true;
    Ok(json!({"warnings": warnings}))
}

// ---- plugins ----

/// The plugins the pickers, the browser and the add menus offer: all but the hidden ones, the
/// favourites first.
pub fn visible_kinds() -> Vec<PluginKind> {
    prefs::with(|p| {
        let mut kinds: Vec<PluginKind> = PluginKind::ALL.iter().copied().filter(|k| !p.workspace.hidden_plugins.contains(k.id())).collect();
        kinds.sort_by_key(|k| !p.workspace.favorite_plugins.contains(k.id()));
        kinds
    })
}

pub fn is_favorite(kind: PluginKind) -> bool {
    prefs::with(|p| p.workspace.favorite_plugins.contains(kind.id()))
}

fn plugins(s: &mut Session, p: &Value) -> Result<Value> {
    let describe = |kind: PluginKind, o: &Options| {
        let has = |kinds: &BTreeSet<String>| kinds.contains(kind.id());
        json!({"kind": kind.id(), "label": kind.label(), "generator": kind.is_generator(), "favorite": has(&o.favorite_plugins), "hidden": has(&o.hidden_plugins)})
    };
    let mut options = s.prefs().workspace;
    if let Some(n) = p.get("installed").filter(|v| !v.is_null()) {
        return crate::hosting::mark(s, n, p);
    }
    let Some(id) = text(p, "kind") else {
        let mut out = window(s, p, Window::Plugins)?;
        out["plugins"] = PluginKind::ALL.iter().map(|kind| describe(*kind, &options)).collect();
        out["installed"] = crate::hosting::described();
        out["folders"] = json!(options.plugin_folders);
        out["scan"] = crate::hosting::scan_state();
        return Ok(out);
    };
    let kind = PluginKind::from_id(id).ok_or_else(|| Error::BadParam(format!("kind '{id}' is not a plugin")))?;
    for (key, kinds) in [("favorite", &mut options.favorite_plugins), ("hidden", &mut options.hidden_plugins)] {
        match flag(p, key) {
            Some(true) => drop(kinds.insert(kind.id().to_string())),
            Some(false) => drop(kinds.remove(kind.id())),
            None => {}
        }
    }
    bounce::sub(s, "options.set", &json!({"favorite_plugins": options.favorite_plugins, "hidden_plugins": options.hidden_plugins}))?;
    Ok(describe(kind, &options))
}

// ---- background ----

/// How the desk is painted, and in which tone.
pub fn backdrop() -> (Backdrop, Tone) {
    prefs::with(|p| (p.workspace.background, p.workspace.background_tone))
}

/// With a `style` or a `tone`, changes the desk (a preference, so it is remembered); without, the window.
fn background(s: &mut Session, p: &Value) -> Result<Value> {
    let given: serde_json::Map<String, Value> =
        [("background", "style"), ("background_tone", "tone")].into_iter().filter_map(|(key, param)| Some((key.to_string(), p.get(param)?.clone()))).collect();
    let mut out = if given.is_empty() {
        window(s, p, Window::Background)?
    } else {
        bounce::sub(s, "options.set", &Value::Object(given))?;
        json!({})
    };
    let (style, tone) = backdrop();
    (out["style"], out["tone"]) = (json!(style), json!(tone));
    Ok(out)
}

// ---- clip groups ----

pub fn groups_on() -> bool {
    prefs::with(|p| p.workspace.groups)
}

/// Whether the switch that the command `id` toggles is on, for the switches kept here (see
/// [`Session::checked`] for the others).
pub fn checked(id: &str) -> Option<bool> {
    (id == "options.groups").then(groups_on)
}

/// `clips` with every clip that shares a group with one of them, each once and in ascending
/// order: what acting on those clips acts on. With groups disabled, `clips` as given. `in_sight`
/// is the playlist's view of them: a member on the track of a folded track group is out of
/// sight, and of reach, and is taken only when named itself.
pub fn grouped(project: &Project, mut clips: Vec<usize>, in_sight: bool) -> Vec<usize> {
    let groups: BTreeSet<u32> = clips.iter().filter_map(|i| project.clips.get(*i)).map(|c| c.group).filter(|group| *group != 0).collect();
    if groups.is_empty() || !groups_on() {
        return clips;
    }
    let folded = |c: &Clip| in_sight && project.group_of(c.track).is_some_and(|g| g.folded);
    clips.extend(project.clips.iter().enumerate().filter(|(_, c)| groups.contains(&c.group) && !folded(c)).map(|(i, _)| i));
    clips.sort_unstable();
    clips.dedup();
    clips
}

/// The lowest group number no clip in `used` carries.
pub(crate) fn free_group(used: &BTreeSet<u32>) -> u32 {
    (1..=u32::MAX).find(|group| !used.contains(group)).unwrap_or(0)
}

/// Gives the clips from `from` on (copies that were just made) groups of their own: copies of one
/// group stay together, apart from the clips they were copied from.
pub(crate) fn fresh_groups(clips: &mut [Clip], from: usize) {
    let mut used: BTreeSet<u32> = clips.iter().map(|c| c.group).collect();
    let mut renamed = BTreeMap::new();
    for clip in clips.iter_mut().skip(from).filter(|c| c.group != 0) {
        clip.group = *renamed.entry(clip.group).or_insert_with(|| {
            let group = free_group(&used);
            used.insert(group);
            group
        });
    }
}

/// Puts the clips in a group of their own, or (`group` false) in none.
fn regroup(s: &mut Session, p: &Value, group: bool) -> Result<Value> {
    let list = arrange::clip_list(s, p)?;
    if group && list.len() < 2 {
        return Err(Error::BadParam("a group is two clips or more".into()));
    }
    let id = if group { free_group(&s.project.clips.iter().map(|c| c.group).collect()) } else { 0 };
    let clips = &mut s.edit().clips;
    for i in &list {
        if let Some(clip) = clips.get_mut(*i) {
            clip.group = id;
        }
    }
    Ok(json!({"group": id, "clips": list}))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn run(s: &mut Session, id: &str, p: Value) -> Value {
        s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
    }

    fn windows() {
        let mut s = Session::default();
        for (id, window) in [("options.files", "files"), ("options.plugins", "plugins"), ("view.background", "background")] {
            assert_eq!(run(&mut s, id, json!({}))["open"], true, "{id}");
            assert_eq!(s.inspect()["view"]["workspace"], window, "one shows at a time");
            assert_eq!(run(&mut s, id, json!({"open": true}))["open"], true);
        }
        assert_eq!(run(&mut s, "options.files", json!({"open": false}))["open"], false);
        assert_eq!(s.view.workspace, Some(Window::Background), "closing a window that is not the open one closes nothing");
        assert_eq!(run(&mut s, "view.background", json!({}))["open"], false);
        assert_eq!(s.view.workspace, None);
        let files = run(&mut s, "options.files", json!({}));
        assert_eq!((&files["backups_keep"], &files["autosave_secs"]), (&json!(10), &json!(15)));
        assert!(files["backup_folder"].as_str().unwrap().ends_with("backups") && files["data_folder"].is_string() && files["search_folders"].is_array());
        run(&mut s, "view.closeAll", json!({}));
        assert!(s.view.workspace.is_none() && !s.can_undo() && !s.dirty, "windows are not project edits");
    }

    fn plugins(s: &mut Session) {
        let (osc, pluck, reverb) = (PluginKind::TripleOsc, PluginKind::Pluck, PluginKind::Reverb);
        assert_eq!(visible_kinds(), PluginKind::ALL);
        let listed = run(s, "options.plugins", json!({}));
        assert_eq!(listed["plugins"].as_array().unwrap().len(), PluginKind::ALL.len());
        assert_eq!(listed["plugins"][0]["hidden"], false);

        let out = run(s, "options.plugins", json!({"kind": osc.id(), "hidden": true}));
        assert_eq!(out, json!({"kind": osc.id(), "label": osc.label(), "generator": true, "favorite": false, "hidden": true}));
        for kind in [reverb, pluck] {
            run(s, "options.plugins", json!({"kind": kind.id(), "favorite": true}));
        }
        let offered = visible_kinds();
        let ahead = |a: PluginKind, b: PluginKind| offered.iter().position(|k| *k == a) < offered.iter().position(|k| *k == b);
        assert_eq!(offered.len(), PluginKind::ALL.len() - 1);
        assert!(!offered.contains(&osc) && is_favorite(pluck) && !is_favorite(osc));
        let first: BTreeSet<&str> = offered.iter().take(2).map(|k| k.id()).collect();
        assert_eq!(first, BTreeSet::from([pluck.id(), reverb.id()]), "favourites first");
        assert!(ahead(PluginKind::Sampler, PluginKind::Delay), "the rest in their own order");
        assert_eq!(s.view.workspace, Some(Window::Plugins), "a switch leaves the window as it is");

        // Hidden is not gone: the command still adds one, and a project that uses one opens.
        let channel = run(s, "channel.add", json!({"kind": osc.id()}))["channel"].as_u64().unwrap() as usize;
        let path = data_folder().unwrap().join("hidden-kind.loopproj");
        run(s, "file.save", json!({"path": path.to_str().unwrap()}));
        run(s, "file.open", json!({"path": path.to_str().unwrap()}));
        assert_eq!(s.project.channels[channel].plugin.kind, osc);
        std::fs::remove_file(path).unwrap();

        run(s, "options.plugins", json!({"kind": osc.id(), "hidden": false, "favorite": true}));
        assert!(visible_kinds().contains(&osc) && is_favorite(osc));
        assert!(matches!(s.execute("options.plugins", &json!({"kind": "nope", "hidden": true})), Err(Error::BadParam(_))));
        // Plugins that do not exist are dropped from a file.
        assert_eq!(run(s, "options.set", json!({"hidden_plugins": ["nope", "delay"], "favorite_plugins": []}))["hidden_plugins"], json!(["delay"]));
    }

    fn background(s: &mut Session) {
        s.view.workspace = None;
        assert_eq!(backdrop(), (Backdrop::Shade, Tone::Desk));
        assert_eq!(run(s, "view.background", json!({"style": "grid", "tone": "mint"})), json!({"style": "grid", "tone": "mint"}));
        assert_eq!((backdrop(), s.view.workspace), ((Backdrop::Grid, Tone::Mint), None));
        assert_eq!(run(s, "view.background", json!({"style": "solid"}))["tone"], "mint");
        for bad in [json!({"style": "plaid"}), json!({"tone": 3})] {
            assert!(matches!(s.execute("view.background", &bad), Err(Error::BadParam(_))), "{bad}");
        }
        assert_eq!(backdrop(), (Backdrop::Solid, Tone::Mint));
        // The names the commands take are the ones the ids carry.
        assert!(Backdrop::ALL.into_iter().all(|style| json!(style) == style.id()) && Tone::ALL.into_iter().all(|tone| json!(tone) == tone.id()));
        assert_eq!(run(s, "view.background", json!({})), json!({"open": true, "style": "solid", "tone": "mint"}));
    }

    fn groups() {
        let mut s = Session::default();
        for start in [0, 384, 768, 1152] {
            run(&mut s, "playlist.addClip", json!({"start": start}));
        }
        let of = |s: &Session| s.project.clips.iter().map(|c| c.group).collect::<Vec<_>>();
        let starts = |s: &Session| s.project.clips.iter().map(|c| c.start).collect::<Vec<_>>();
        assert_eq!(run(&mut s, "playlist.group", json!({"clips": [1, 0]})), json!({"group": 1, "clips": [0, 1]}));
        assert_eq!(of(&s), [1, 1, 0, 0]);
        assert_eq!(s.inspect()["project"]["clips"][0]["group"], 1);
        assert!(matches!(s.execute("playlist.group", &json!({"clips": [2]})), Err(Error::BadParam(_))), "one clip is no group");
        assert!(s.execute("playlist.group", &json!({"clips": [2, 9]})).is_err() && s.execute("playlist.ungroup", &json!({})).is_err());

        // What is asked of one clip of a group happens to the group.
        run(&mut s, "playlist.moveClips", json!({"clips": [0], "dstart": 96}));
        assert_eq!(starts(&s), [96, 480, 768, 1152]);
        run(&mut s, "playlist.muteClips", json!({"clips": [1]}));
        assert_eq!(s.project.clips.iter().map(|c| c.muted).collect::<Vec<_>>(), [true, true, false, false]);
        assert_eq!(grouped(&s.project, vec![1, 3], false), [0, 1, 3]);
        // In the playlist's sight a member on the track of a folded track group is out of reach,
        // unless named itself; a command that does not ask for that takes it, folded or not.
        s.edit().clips[0].track = 1;
        run(&mut s, "playlist.groupTracks", json!({"from": 1, "to": 1}));
        for folded in [false, true] {
            run(&mut s, "playlist.trackGroup", json!({"group": 1, "folded": folded}));
            run(&mut s, "playlist.moveClips", json!({"clips": [1], "dstart": 96}));
            assert_eq!(starts(&s)[..2], [192, 576], "folded: {folded}");
            run(&mut s, "edit.undo", json!({}));
        }
        assert_eq!(
            (grouped(&s.project, vec![1], true), grouped(&s.project, vec![0], true), grouped(&s.project, vec![1], false)),
            (vec![1], vec![0, 1], vec![0, 1])
        );
        run(&mut s, "playlist.moveClips", json!({"clips": [1], "dstart": 96, "inSight": true}));
        assert_eq!(starts(&s)[..2], [96, 576], "the folded member stays");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(run(&mut s, "playlist.removeClips", json!({"clips": [1], "inSight": true}))["removed"], 1);
        run(&mut s, "edit.undo", json!({}));
        // Nor does anything land on a folded track in its sight: moved or pasted there.
        let on_folded = |s: &mut Session, id: &str, p: Value| s.execute(id, &p).is_err_and(|e| e.to_string().contains("folded"));
        assert!(on_folded(&mut s, "playlist.moveClips", json!({"clips": [2], "dtrack": 1, "inSight": true})));
        run(&mut s, "playlist.copyClips", json!({"clips": [2]}));
        assert!(on_folded(&mut s, "playlist.pasteClips", json!({"track": 1, "inSight": true})));
        assert_eq!(s.project.clips.len(), 4);
        // A paste that opens the song up is refused before it moves anything.
        run(&mut s, "playlist.copyClips", json!({"clips": [0, 2]}));
        assert!(on_folded(&mut s, "playlist.pasteTime", json!({"at": 0, "inSight": true})));
        assert_eq!((s.project.clips.len(), starts(&s)), (4, vec![96, 480, 768, 1152]));
        // Ungrouping the clip in sight leaves its folded partner in the group.
        run(&mut s, "playlist.ungroup", json!({"clips": [1], "inSight": true}));
        assert_eq!(of(&s)[..2], [1, 0]);
        run(&mut s, "edit.undo", json!({}));
        run(&mut s, "playlist.trackGroup", json!({"group": 1, "folded": false}));
        run(&mut s, "playlist.ungroupTracks", json!({"group": 1}));
        s.edit().clips[0].track = 0;

        // Disabled, the groups stay but each clip is its own again.
        assert_eq!((checked("options.groups"), checked("file.save")), (Some(true), None));
        assert_eq!(run(&mut s, "options.groups", json!({}))["on"], false);
        assert_eq!((checked("options.groups"), prefs::stored().workspace.groups), (Some(false), false));
        run(&mut s, "playlist.moveClips", json!({"clips": [0], "dstart": -96}));
        assert_eq!((starts(&s), of(&s), grouped(&s.project, vec![1], false)), (vec![0, 480, 768, 1152], vec![1, 1, 0, 0], vec![1]));
        run(&mut s, "playlist.moveClips", json!({"clips": [1], "dstart": -96}));
        assert_eq!(run(&mut s, "options.groups", json!({"on": true}))["on"], true);

        // Copies of a group are a group of their own; a lone copy is in none.
        assert_eq!(run(&mut s, "playlist.duplicateClips", json!({"clips": [1]}))["clips"], json!([4, 5]));
        assert_eq!(of(&s), [1, 1, 0, 0, 2, 2]);
        run(&mut s, "playlist.duplicateClip", json!({"clip": 0}));
        assert_eq!(run(&mut s, "playlist.group", json!({"clips": [2, 3]}))["group"], 3);
        assert_eq!(of(&s), [1, 1, 3, 3, 2, 2, 0]);
        // Grouping across groups joins them; ungrouping one clip dissolves its group.
        assert_eq!(run(&mut s, "playlist.group", json!({"clips": [0, 6, 2]})), json!({"group": 4, "clips": [0, 1, 2, 3, 6]}));
        assert_eq!(run(&mut s, "playlist.ungroup", json!({"clips": [4]})), json!({"group": 0, "clips": [4, 5]}));
        assert_eq!(of(&s), [4, 4, 4, 4, 0, 0, 4]);

        assert_eq!(run(&mut s, "playlist.removeClips", json!({"clips": [3], "alone": true}))["removed"], 1, "alone: only the clip named");
        assert_eq!(of(&s), [4, 4, 4, 0, 0, 4]);
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(run(&mut s, "playlist.removeClips", json!({"clips": [3]}))["removed"], 5);
        assert_eq!(of(&s), [0, 0]);
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(of(&s), [4, 4, 4, 4, 0, 0, 4], "grouping is part of the project");
        // A project from before groups has none.
        let old: Clip = serde_json::from_str(r#"{"track": 0, "start": 0, "len": 96, "source": {"type": "pattern", "index": 0}}"#).unwrap();
        assert_eq!(old.group, 0);
        let mut copies = vec![Clip { group: u32::MAX, ..old.clone() }, Clip { group: 7, ..old.clone() }, Clip { group: 7, ..old }];
        fresh_groups(&mut copies, 1);
        assert_eq!(copies.iter().map(|c| c.group).collect::<Vec<_>>(), [u32::MAX, 1, 1]);
    }

    fn backed_up(s: &mut Session) {
        assert_eq!(
            (stamp(0), stamp(951_782_400), stamp(1_709_251_199)),
            ("1970-01-01 00-00-00".into(), "2000-02-29 00-00-00".into(), "2024-02-29 23-59-59".into())
        );
        assert_eq!((stamp(u64::MAX).len(), stamp(1_700_000_000)), (STAMP, "2023-11-14 22-13-20".to_string()));
        assert_eq!(parse("my song 2023-11-14 22-13-20.loopproj").map(|b| (b.project, b.saved)), Some(("my song".into(), "2023-11-14 22-13-20".into())));
        assert_eq!(
            parse("my song 2023-11-14 22-13-20 0badf00d-2.loopproj").map(|b| (b.project, b.saved, b.key, b.seq)),
            Some(("my song".into(), "2023-11-14 22-13-20".into(), Some("0badf00d".into()), 2))
        );
        let bad =
            ["autosave.loopproj", "song 2023-11-14 22-13-20.wav", "é.loopproj", " 2023-11-14 22-13-2x.loopproj", "song 2023-11-14 22-13-20 0BADF00D.loopproj"];
        assert!(bad.iter().all(|name| parse(name).is_none()), "{bad:?}");

        let dir = data_folder().unwrap();
        let file = dir.join("rotate-test.loopproj");
        let path = file.to_str().unwrap();
        let rk = key(path);
        let _ = std::fs::remove_file(&file);
        let mine = || backups().into_iter().filter(|b| b.project == "rotate-test").map(|b| b.saved).collect::<Vec<_>>();
        let kept = format!("rotate-test 2023-11-14 22-16-20 {rk}.loopproj");
        let save = |s: &mut Session, bpm: u32, params: Value| {
            run(s, "transport.tempo", json!({"bpm": bpm}));
            run(s, "file.save", params)
        };
        run(s, "options.set", json!({"backups_keep": 3}));
        assert_eq!(save(s, 100, json!({"path": path})), json!({"path": path, "backup": null}), "a first save replaces nothing");
        for i in 1..=5u32 {
            // The version on disk was saved a minute after the one before it.
            let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + 60 * u64::from(i));
            std::fs::File::options().write(true).open(&file).unwrap().set_modified(at).unwrap();
            assert_eq!(save(s, 100 + i, json!({}))["backup"], format!("rotate-test 2023-11-14 22-{}-20 {rk}.loopproj", 13 + i));
        }
        assert_eq!(mine(), ["2023-11-14 22-18-20", "2023-11-14 22-17-20", "2023-11-14 22-16-20"], "the newest three stay");
        let listed = run(s, "file.backups", json!({}));
        assert!(listed["folder"].as_str().unwrap().ends_with("backups"));
        assert!(listed["backups"].as_array().unwrap().iter().any(|b| b["name"] == kept.as_str() && b.get("key").is_none()));

        // A restored backup is the version that save replaced, untitled and unsaved.
        s.view.workspace = None;
        run(s, "file.restoreBackup", json!({"name": kept}));
        assert_eq!((s.project.tempo, &s.path, s.dirty, s.can_undo()), (102.0, &None, true, false));
        assert!(matches!(s.execute("file.save", &json!({})), Err(Error::BadParam(_))), "saving it asks where to");
        for bad in [json!({}), json!({"name": "../rotate-test 2023-11-14 22-16-20.loopproj"}), json!({"name": "rotate-test.loopproj"}), json!({"name": path})] {
            assert!(matches!(s.execute("file.restoreBackup", &bad), Err(Error::BadParam(_))), "{bad}");
        }
        assert!(matches!(s.execute("file.restoreBackup", &json!({"name": "nope 2023-11-14 22-16-20.loopproj"})), Err(Error::NotFound(_))));
        assert_eq!(s.project.tempo, 102.0, "a refused restore leaves the project alone");

        // A backup that cannot be made is a warning: the save itself goes through.
        run(s, "options.set", json!({"backup_folder": path}));
        let out = save(s, 150, json!({"path": path}));
        assert!(out["warning"].as_str().unwrap().starts_with("no backup: ") && out["backup"].is_null() && !s.dirty);
        assert_eq!(serde_json::from_slice::<Project>(&std::fs::read(&file).unwrap()).unwrap().tempo, 150.0);
        // Keeping none makes none.
        run(s, "options.set", json!({"backup_folder": "", "backups_keep": 0}));
        assert_eq!(save(s, 151, json!({})), json!({"path": path, "backup": null}));
        assert_eq!(mine().len(), 3);
        assert_eq!(run(s, "options.set", json!({"backups_keep": 5000}))["backups_keep"], MAX_BACKUPS);

        for saved in mine() {
            std::fs::remove_file(backup_folder().unwrap().join(format!("rotate-test {saved} {rk}.loopproj"))).unwrap();
        }
        std::fs::remove_file(file).unwrap();

        // Autosave keeps each changed copy of a named project as a timed backup, under the same limit.
        let (folder, file) = (backup_folder().unwrap(), dir.join("timed-test.loopproj"));
        let path = file.to_str().unwrap();
        let k = key(path);
        let timed = |k: &str| backups().into_iter().filter(|b| b.key.as_deref() == Some(k)).map(|b| b.name).collect::<Vec<_>>();
        run(s, "options.set", json!({"backups_keep": 2}));
        // A project that only looks like a backup is never dropped as one.
        let lookalike = folder.join("timed-test 2000-01-01 00-00-00.loopproj");
        std::fs::write(&lookalike, b"mine").unwrap();
        save(s, 90, json!({"path": path}));
        assert!(!s.autosave().unwrap() && timed(&k).is_empty(), "a saved project has nothing to keep");
        for (i, bpm) in [100, 110, 120].into_iter().enumerate() {
            run(s, "transport.tempo", json!({"bpm": bpm}));
            assert!(s.autosave().unwrap());
            // Stamped now: dated back a minute apart, as copies one interval apart would be.
            let new = timed(&k).into_iter().find(|name| !name.contains(" 2023-")).unwrap();
            std::fs::rename(folder.join(new), folder.join(format!("timed-test 2023-11-14 22-1{i}-20 {k}.loopproj"))).unwrap();
        }
        assert!(!s.autosave().unwrap(), "nothing changed since the last copy");
        let names = timed(&k);
        let expected = [format!("timed-test 2023-11-14 22-12-20 {k}.loopproj"), format!("timed-test 2023-11-14 22-11-20 {k}.loopproj")];
        assert_eq!(names, expected, "the newest two, newest first");
        assert_eq!(std::fs::read(&lookalike).unwrap(), b"mine");
        run(s, "file.restoreBackup", json!({"name": names[1]}));
        assert_eq!((s.project.tempo, &s.path, s.dirty), (110.0, &None, true));
        assert!(s.autosave().unwrap() && timed(&k) == names, "an untitled project keeps no timed backups");
        run(s, "file.open", json!({"path": path}));
        assert_eq!(s.project.tempo, 90.0, "the project file is left as it was saved");

        // A timed backup that cannot be made is tried again at the next interval, edited or not.
        run(s, "options.set", json!({"backup_folder": path}));
        run(s, "transport.tempo", json!({"bpm": 130}));
        assert!(matches!(s.autosave(), Err(Error::Io(e)) if e.starts_with("no backup: ")));
        run(s, "options.set", json!({"backup_folder": ""}));
        assert!(s.autosave().unwrap() && !s.autosave().unwrap());
        let names = timed(&k);
        run(s, "file.restoreBackup", json!({"name": names[0]}));
        assert_eq!((names.len(), s.project.tempo), (2, 130.0));

        // Another folder's project of the same name keeps two of its own, and versions written in
        // the same second keep a name each.
        let other = dir.join("other").join("timed-test.loopproj");
        std::fs::create_dir_all(dir.join("other")).unwrap();
        let other_path = other.to_str().unwrap();
        let (ok, mut t) = (key(other_path), Session::default());
        assert_ne!(ok, k);
        save(&mut t, 60, json!({"path": other_path}));
        run(&mut t, "transport.tempo", json!({"bpm": 70}));
        assert!(t.autosave().unwrap());
        // The file on disk was written in the same second as that copy; the next save keeps it.
        let copied = std::fs::metadata(dir.join("autosave.loopproj")).unwrap().modified().unwrap();
        std::fs::File::options().write(true).open(&other).unwrap().set_modified(copied).unwrap();
        run(&mut t, "file.save", json!({}));
        let theirs = timed(&ok);
        assert_eq!((theirs.len(), timed(&k)), (2, names.clone()), "each project has its own limit");
        assert!(theirs[0].ends_with(&format!(" {ok}-1.loopproj")) && theirs[1].ends_with(&format!(" {ok}.loopproj")), "{theirs:?}");
        let mut tempos = Vec::new();
        for name in &theirs {
            run(&mut t, "file.restoreBackup", json!({"name": name}));
            tempos.push(t.project.tempo);
        }
        assert_eq!(tempos, [60.0, 70.0], "the version saved over, then the timed copy of the same second");

        for name in names.into_iter().chain(theirs) {
            std::fs::remove_file(folder.join(name)).unwrap();
        }
        for leftover in [lookalike, file, other] {
            std::fs::remove_file(leftover).unwrap();
        }
    }

    /// Run from the one test of the preferences (`prefs`): they are process-global state, and
    /// everything here reads or changes them.
    pub(crate) fn preferences(s: &mut Session) {
        s.execute("options.reset", &json!({})).unwrap();
        windows();
        plugins(s);
        background(s);
        groups();
        backed_up(s);
    }
}
