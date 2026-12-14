//! The Craft-app scripting surface (Lost Rabbit Digital fork): `describe`, JSON-lines scripts,
//! `script <file> --bounce`, and `score --from-tempo`, which builds a score whose sections land
//! on the bars of a cue sheet's `<sheet>.tempo.json` (lrd_movie_writer `cue_sheet.py tempo`).

use loopcraft_engine::scripts::{MAX_BYTES, MAX_LINES};
use loopcraft_engine::{COMMANDS, Session};
use serde_json::{Value, json};
use std::io::Write;

/// Ticks per quarter note in a project.
const PPQ: u64 = 96;
/// The last tick a project holds (`loopcraft_project::MAX_TICK`): the engine clamps beyond it.
const MAX_TICK: u64 = (u32::MAX / 2) as u64;
/// The most bars a score is built of, all shots together: well past any cue sheet, and short of
/// a script the engine would refuse ([`MAX_LINES`] steps run in a few seconds).
pub const MAX_SCORE_BARS: u64 = 1024;
/// The tempo range a project holds (`loopcraft_project::TEMPO_RANGE`).
const TEMPO_RANGE: (f64, f64) = (10.0, 522.0);
/// The Drum Machine's keys: the key picks the piece (the kit starts at the root key, 60).
const KICK: i32 = 60;
const SNARE: i32 = 61;
const HAT: i32 = 62;
const CYMBAL: i32 = 70;

/// One `{"id": ..., "params": ...}` command of a JSON-lines script.
#[derive(Debug)]
pub struct Step {
    pub id: String,
    pub params: Value,
}

impl Step {
    fn new(id: &str, params: Value) -> Self {
        Step { id: id.to_owned(), params }
    }

    pub fn to_line(&self) -> String {
        json!({"id": self.id, "params": self.params}).to_string()
    }
}

/// Parses a JSON-lines script: one `{"id","params"}` object per line; blank lines and lines
/// starting with `#` or `//` are skipped. `params` may be left out.
pub fn parse_jsonl(text: &str, source: &str) -> Result<Vec<(usize, Step)>, String> {
    let mut steps = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let v: Value = serde_json::from_str(line).map_err(|e| format!("{source}:{}: not JSON: {e}", i + 1))?;
        let id = v["id"].as_str().ok_or_else(|| format!("{source}:{}: needs a string \"id\"", i + 1))?;
        let params = if v["params"].is_null() { json!({}) } else { v["params"].clone() };
        steps.push((i + 1, Step::new(id, params)));
    }
    Ok(steps)
}

/// Runs the steps in order, printing one JSON line per result, and stops at the first error.
pub fn run_steps(session: &mut Session, steps: &[(usize, Step)], source: &str, quiet: bool) -> Result<(), String> {
    for (line, step) in steps {
        let result = session.execute(&step.id, &step.params).map_err(|e| format!("{source}:{line}: {}: {e}", step.id))?;
        if !quiet {
            say!("{}", json!({"line": line, "id": step.id, "result": result}));
        }
    }
    Ok(())
}

/// Reads a JSON-lines script, held to the limits of a LoopCraft script (bytes and lines).
pub fn read_jsonl(path: &str) -> Result<Vec<(usize, Step)>, String> {
    let size = std::fs::metadata(path).map_err(|e| format!("{path}: {e}"))?.len();
    if size > MAX_BYTES as u64 {
        return Err(format!("{path}: {size} bytes; a script holds at most {MAX_BYTES}"));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    if text.lines().count() > MAX_LINES {
        return Err(format!("{path}: a script holds at most {MAX_LINES} lines"));
    }
    parse_jsonl(&text, path)
}

/// Whether a script file is JSON lines (by its extension) rather than a LoopCraft script.
pub fn is_jsonl(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".jsonl") || lower.ends_with(".json") || lower.ends_with(".ndjson")
}

/// Runs a script file: `.jsonl` / `.json` as JSON lines, anything else as a LoopCraft script
/// (`<command> [json params]` per line, see docs/manual/scripts.md).
pub fn run_file(session: &mut Session, path: &str, quiet: bool) -> Result<(), String> {
    if is_jsonl(path) {
        run_steps(session, &read_jsonl(path)?, path, quiet)
    } else {
        let ran = session.execute("script.run", &json!({"path": path})).map_err(|e| format!("{path}: {e}"))?;
        if !quiet {
            for entry in ran["log"].as_array().into_iter().flatten() {
                let command = entry["text"].as_str().unwrap_or_default().split_whitespace().next().unwrap_or_default();
                say!("{}", json!({"line": entry["line"], "id": command, "result": entry["result"]["Ok"]}));
            }
        }
        Ok(())
    }
}

/// Bounce options shared by `script` and `score`, checked before anything runs.
pub struct Bounce<'a> {
    pub path: &'a str,
    pub rate: u32,
    pub bits: Option<u8>,
    pub tail: Tail,
    pub normalize: Option<f64>,
    pub pattern: bool,
}

/// What follows the last bar of a bounce.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tail {
    Default,
    Cut,
    Wrap,
    Seconds(f64),
}

impl Tail {
    pub fn parse(text: Option<&str>) -> Result<Self, String> {
        Ok(match text {
            None => Tail::Default,
            Some("cut") => Tail::Cut,
            Some("wrap") => Tail::Wrap,
            Some(secs) => match secs.parse::<f64>() {
                Ok(s) if s.is_finite() && s >= 0.0 => Tail::Seconds(s),
                _ => return Err(format!("--tail is seconds (0 or more), cut or wrap, not '{secs}'")),
            },
        })
    }
}

/// Renders the session to WAV, FLAC, MP3 or Ogg Vorbis (by the path's extension), 48 kHz unless
/// told otherwise, and returns `file.export`'s answer.
pub fn bounce(session: &mut Session, b: &Bounce) -> Result<Value, String> {
    let ext = b.path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    let format = match ext.as_str() {
        "flac" | "mp3" | "ogg" => ext.as_str(),
        _ => "wav",
    };
    let mut p = json!({"path": b.path, "format": format, "sample_rate": b.rate, "mode": if b.pattern { "pattern" } else { "song" }});
    if let Some(bits) = b.bits {
        p["bits"] = json!(bits);
    }
    match b.tail {
        Tail::Cut => p["tail_mode"] = json!("cut"),
        Tail::Wrap => p["tail_mode"] = json!("wrap"),
        Tail::Seconds(secs) => {
            p["tail_mode"] = json!("leave");
            p["tail"] = json!(secs);
        }
        Tail::Default => {}
    }
    if let Some(n) = b.normalize {
        p["normalize"] = json!(n);
    }
    session.execute("file.export", &p).map_err(|e| e.to_string())
}

/// `commands [filter]`: commands whose id or label contains the filter (case ignored).
pub fn list(filter: Option<&str>) {
    let f = filter.map(str::to_ascii_lowercase);
    for c in COMMANDS.iter() {
        if f.as_ref().is_none_or(|f| c.id.to_ascii_lowercase().contains(f) || c.label.to_ascii_lowercase().contains(f)) {
            say!("{:<26} {:<28} {}", c.id, c.label, c.params);
        }
    }
}

/// `describe <id>`: one command as JSON.
pub fn describe(id: &str) -> Result<(), String> {
    let c = COMMANDS
        .iter()
        .find(|c| c.id == id)
        .ok_or_else(|| format!("unknown command '{id}' (see `loopcraft-cli commands {}`)", id.split('.').next().unwrap_or(id)))?;
    let required = required_params(c.params);
    let params: serde_json::Map<String, Value> = required.iter().map(|name| (name.clone(), json!(format!("<{name}>")))).collect();
    let example = json!({"id": c.id, "params": params}).to_string();
    say!("{:#}", json!({"id": c.id, "label": c.label, "menu": c.menu, "params": c.params, "required": required, "undoable": c.history, "jsonl": example}));
    Ok(())
}

/// The parameters a command's description names without a `?`: `"channel?, param (id or index),
/// value"` gives `param` and `value`. Commas inside brackets belong to a parameter's note.
pub fn required_params(described: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (i, ch) in described.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' | ';' | ':' if depth == 0 => {
                parts.push(&described[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&described[start..]);
    parts
        .into_iter()
        .filter_map(|part| {
            let part = part.trim();
            let name: String = part.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            let rest = &part[name.len()..];
            let required = !name.is_empty() && !rest.starts_with('?') && !rest.trim_start().starts_with("or ");
            required.then_some(name)
        })
        .collect()
}

/// A section of the score: a shot of the cue sheet.
struct Section {
    name: String,
    bars: u64,
}

/// Builds the JSON-lines script of a score from a `<sheet>.tempo.json`: the tempo and time
/// signature, a drum kit, a bass and a pad, one pattern per shot placed at that shot's first bar
/// with a marker of its name, an accent on every section's downbeat, and a final hit.
/// `root` is the MIDI key of the tonic (minor).
pub fn score_from_tempo(tempo: &Value, root: u8) -> Result<Vec<Step>, String> {
    // Every value that moves a cut is checked, never defaulted or clamped: a score that ran would
    // otherwise cut somewhere the sheet does not.
    let bpm = tempo["bpm"].as_f64().ok_or("tempo.json needs a number \"bpm\"")?;
    if !(TEMPO_RANGE.0..=TEMPO_RANGE.1).contains(&bpm) {
        return Err(format!("tempo.json: bpm {bpm} is outside {}–{}", TEMPO_RANGE.0, TEMPO_RANGE.1));
    }
    let beats = match &tempo["beats_per_bar"] {
        Value::Null => return Err("tempo.json needs \"beats_per_bar\" (a whole number, 1–32)".into()),
        v => v.as_u64().filter(|b| (1..=32).contains(b)).ok_or_else(|| format!("tempo.json: beats_per_bar is a whole number 1–32, not {v}"))?,
    };
    let shots = tempo["shots"].as_array().ok_or("tempo.json needs a \"shots\" array")?;
    if shots.is_empty() {
        return Err("tempo.json has no shots".into());
    }
    let mut sections = Vec::with_capacity(shots.len());
    let mut total = 0u64;
    for (i, s) in shots.iter().enumerate() {
        let name = s["name"].as_str().map_or_else(|| format!("section {}", i + 1), str::to_owned);
        let bars = s["bars"]
            .as_u64()
            .filter(|b| *b >= 1)
            .ok_or_else(|| format!("tempo.json: shot {} ('{name}') needs \"bars\", a whole number 1 or more, not {}", i + 1, s["bars"]))?;
        total = total.saturating_add(bars);
        if total > MAX_SCORE_BARS {
            return Err(format!("tempo.json: the shots add up to more than {MAX_SCORE_BARS} bars"));
        }
        sections.push(Section { name, bars });
    }
    let bar = PPQ * beats;
    // The final hit's bar included.
    if (total + 1) * bar > MAX_TICK {
        return Err("tempo.json: the score runs past the end of a project".into());
    }
    let mut s = vec![
        Step::new("file.newFromTemplate", json!({"template": "empty"})),
        Step::new("transport.tempo", json!({"bpm": bpm})),
        Step::new("marker.signature", json!({"bar": 1, "numerator": beats, "denominator": 4})),
        // The Drum Machine plays a different piece for each key (the Drum Synth plays one drum).
        Step::new("channel.add", json!({"kind": "drum-machine", "name": "Drums"})),
        Step::new("channel.add", json!({"kind": "bass-line", "name": "Bass"})),
        Step::new("channel.add", json!({"kind": "super-saw", "name": "Pad"})),
        Step::new("channel.set", json!({"channel": 2, "volume": 0.45})),
    ];
    // i - VI - III - VII in the minor key of `root`, as offsets of each chord's root.
    const PROGRESSION: [i32; 4] = [0, 8, 3, 10];
    const MINOR: [i32; 3] = [0, 3, 7];
    const MAJOR: [i32; 3] = [0, 4, 7];
    let key = |offset: i32| (i32::from(root) + offset).clamp(0, 127);
    let mut tick = 0;
    let last = sections.len() - 1;
    for (i, sec) in sections.iter().enumerate() {
        // The empty template brings pattern 0; every later section adds its own.
        if i == 0 {
            s.push(Step::new("pattern.set", json!({"pattern": 0, "name": sec.name})));
        } else {
            s.push(Step::new("pattern.add", json!({"name": sec.name})));
        }
        // Energy rises through the sections and the last one settles.
        let busy = i > 0 && i < last;
        for b in 0..sec.bars {
            let at = b * bar;
            let chord = PROGRESSION[((i as u64 + b) % 4) as usize];
            // Drums: kick on the downbeat (and beat 3 when busy), snare on 2 and 4 when busy.
            s.push(note(0, i, at, KICK, PPQ / 2, 0.9));
            if busy && beats >= 4 {
                s.push(note(0, i, at + 2 * PPQ, KICK, PPQ / 2, 0.7));
                s.push(note(0, i, at + PPQ, SNARE, PPQ / 2, 0.55));
                s.push(note(0, i, at + 3 * PPQ, SNARE, PPQ / 2, 0.6));
            }
            if busy {
                for beat in 0..beats {
                    s.push(note(0, i, at + beat * PPQ + PPQ / 2, HAT, PPQ / 4, 0.35));
                }
            }
            // Bass: the chord's root, an octave below the tonic.
            s.push(note(1, i, at, key(chord - 12), bar - PPQ / 4, 0.8));
            // Pad: a sustained triad.
            let shape = if chord == 0 { MINOR } else { MAJOR };
            for iv in shape {
                s.push(note(2, i, at, key(chord + iv + 12), bar, 0.55));
            }
        }
        // The cut: a crash on the section's downbeat.
        s.push(note(0, i, 0, CYMBAL, bar, if i == 0 { 0.6 } else { 0.85 }));
        let len = sec.bars * bar;
        s.push(Step::new("playlist.addClip", json!({"track": 0, "start": tick, "pattern": i, "len": len})));
        s.push(Step::new("marker.add", json!({"tick": tick, "name": sec.name})));
        tick += len;
    }
    // A last hit on the bar after the final shot, so the score resolves on the cut to the title.
    s.push(Step::new("pattern.add", json!({"name": "end"})));
    let end = sections.len();
    s.push(note(0, end, 0, CYMBAL, bar, 0.9));
    s.push(note(0, end, 0, KICK, PPQ, 1.0));
    s.push(note(1, end, 0, key(-12), bar, 0.8));
    for iv in MINOR {
        s.push(note(2, end, 0, key(iv + 12), bar, 0.6));
    }
    s.push(Step::new("playlist.addClip", json!({"track": 0, "start": tick, "pattern": end, "len": PPQ})));
    s.push(Step::new("marker.add", json!({"tick": tick, "name": "end"})));
    Ok(s)
}

fn note(channel: u64, pattern: usize, start: u64, key: i32, len: u64, vel: f64) -> Step {
    Step::new("note.add", json!({"channel": channel, "pattern": pattern, "start": start, "key": key, "len": len, "vel": vel}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempo() -> Value {
        json!({"bpm": 120.0, "beats_per_bar": 4, "bar_secs": 2.0, "shots": [
            {"name": "logo", "bars": 2}, {"name": "title", "bars": 3}, {"name": "fade", "bars": 1}
        ]})
    }

    #[test]
    fn jsonl_parses_and_skips_comments() {
        let steps = parse_jsonl("# c\n\n{\"id\":\"transport.tempo\",\"params\":{\"bpm\":90}}\n{\"id\":\"pattern.add\"}\n", "t").unwrap();
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0].0, 3);
        assert_eq!(steps[1].1.params, json!({}));
        assert!(parse_jsonl("{\"params\":{}}", "t").is_err());
    }

    #[test]
    fn score_sections_land_on_bars_and_render() {
        let mut session = Session::default();
        let steps: Vec<(usize, Step)> = score_from_tempo(&tempo(), 45).unwrap().into_iter().enumerate().collect();
        run_steps(&mut session, &steps, "score", true).unwrap();
        let state = session.inspect();
        let project = &state["project"];
        assert_eq!(project["tempo"], json!(120.0));
        let markers: Vec<(String, u64)> = project["markers"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["name"].as_str().is_some_and(|n| !n.is_empty()))
            .map(|m| (m["name"].as_str().unwrap().to_owned(), m["tick"].as_u64().unwrap()))
            .collect();
        let bar = 4 * PPQ;
        for (name, at) in [("logo", 0), ("title", 2 * bar), ("fade", 5 * bar), ("end", 6 * bar)] {
            assert!(markers.contains(&(name.to_owned(), at)), "{name} at {at}: {markers:?}");
        }
        let out = std::env::temp_dir().join(format!("loopcraft-cli-score-{}.wav", std::process::id()));
        let path = out.to_string_lossy().into_owned();
        let b = Bounce { path: &path, rate: 48000, bits: None, tail: Tail::Seconds(1.0), normalize: Some(-1.0), pattern: false };
        let done = bounce(&mut session, &b).unwrap();
        // 6 bars + one beat at 120 bpm = 12.5 s, plus the 1 s tail.
        let secs = done["seconds"].as_f64().unwrap();
        assert!((12.4..=13.6).contains(&secs), "{done}");
        assert!(done["peak"].as_f64().unwrap() > 0.5, "{done}");
        let bytes = std::fs::read(&out).unwrap();
        // 48 kHz in the fmt chunk.
        let fmt = bytes.windows(4).position(|w| w == b"fmt ").expect("fmt chunk");
        assert_eq!(u32::from_le_bytes(bytes[fmt + 12..fmt + 16].try_into().unwrap()), 48000);
        drop(std::fs::remove_file(out));
    }

    #[test]
    fn cue_sheet_values_that_move_cuts_are_refused() {
        let with = |f: &dyn Fn(&mut Value)| {
            let mut t = tempo();
            f(&mut t);
            score_from_tempo(&t, 45)
        };
        assert!(with(&|t| t["shots"][1]["bars"] = json!(null)).is_err());
        assert!(with(&|t| t["shots"][1]["bars"] = json!(-2)).is_err());
        assert!(with(&|t| t["shots"][1]["bars"] = json!(2.5)).is_err());
        assert!(with(&|t| t["shots"][1]["bars"] = json!(0)).is_err());
        assert!(with(&|t| t["beats_per_bar"] = json!(40)).is_err());
        assert!(with(&|t| t["beats_per_bar"] = json!(null)).is_err());
        assert!(with(&|t| t["bpm"] = json!(600.0)).is_err());
        assert!(with(&|t| t["bpm"] = json!(5.0)).is_err());
    }

    #[test]
    fn huge_shots_are_refused_before_expanding() {
        let t = json!({"bpm": 120.0, "beats_per_bar": 4, "shots": [{"name": "x", "bars": u64::MAX}]});
        assert!(score_from_tempo(&t, 45).unwrap_err().contains("bars"));
        let many = json!({"bpm": 120.0, "beats_per_bar": 4, "shots": vec![json!({"bars": 600}); 2]});
        assert!(score_from_tempo(&many, 45).is_err());
    }

    #[test]
    fn drums_play_different_pieces() {
        let steps = score_from_tempo(&tempo(), 45).unwrap();
        assert!(steps.iter().any(|s| s.id == "channel.add" && s.params["kind"] == "drum-machine"));
        let keys: std::collections::BTreeSet<i64> =
            steps.iter().filter(|s| s.id == "note.add" && s.params["channel"] == 0).map(|s| s.params["key"].as_i64().unwrap()).collect();
        assert_eq!(keys, [KICK, SNARE, HAT, CYMBAL].into_iter().map(i64::from).collect());
    }

    #[test]
    fn required_params_skip_optional_and_bracketed() {
        assert_eq!(required_params("channel?, param (id or index), value"), ["param", "value"]);
        assert_eq!(required_params("tick? or bar? (1 = the first, as the ruler counts), numerator (1–32), denominator? (1, 2, 4)"), ["numerator"]);
        assert!(required_params("").is_empty());
    }

    #[test]
    fn oversized_jsonl_is_refused() {
        let path = std::env::temp_dir().join(format!("loopcraft-cli-big-{}.jsonl", std::process::id()));
        std::fs::write(&path, "#\n".repeat(MAX_LINES + 1)).unwrap();
        assert!(read_jsonl(&path.to_string_lossy()).unwrap_err().contains("lines"));
        drop(std::fs::remove_file(path));
    }
}
