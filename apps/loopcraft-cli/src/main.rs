//! `loopcraft-cli`: LoopCraft without a window.

use std::io::{BufReader, Write};

use loopcraft_audiofile::{WavFormat, decode, encode_wav};
use loopcraft_automation::{Backend, Bridge, Headless, serve};
use loopcraft_engine::Session;
use loopcraft_engine::package::{Format, Range, RenderOptions, Split, Tail};
use serde_json::{Value, json};

/// Prints a line to stdout. A closed pipe (`loopcraft-cli commands | head`) is not worth a
/// panic, which is what `println!` makes of it: the rest of the output is dropped.
macro_rules! say {
    ($($arg:tt)*) => {
        drop(writeln!(std::io::stdout(), $($arg)*))
    };
}

mod craft;

const USAGE: &str = "\
loopcraft-cli: LoopCraft without a window

usage:
  loopcraft-cli help
  loopcraft-cli commands [filter] [--json]
      List every command (whose id or label contains the filter) with its parameters.
  loopcraft-cli describe <command id>
      One command as JSON, with a JSON line to fill in.
  loopcraft-cli script <file.jsonl | file.loopscript> [--project p] [--bounce out.wav|.ogg|.flac|.mp3]
                       [--rate hz] [--bits n] [--tail seconds|cut|wrap] [--normalize dBFS] [--pattern] [--save path] [--quiet]
      Run a script on a new project (or --project) and bounce it with no window, 48 kHz unless --rate.
      A .jsonl file holds one {id, params} object per line (# comments allowed).
      The song is bounced when there is an arrangement, else (or with --pattern) the selected pattern.
      --save needs a path other than --project's: `run <project> --save` is what saves in place.
  loopcraft-cli score --from-tempo <sheet.tempo.json> [--root midi-key] [--emit script.jsonl] [--bounce out.wav] [--save path]
      Build a score whose sections land on a cue sheet's bars (lrd_movie_writer cue_sheet.py tempo):
      tempo, signature, drums/bass/pad, one pattern + marker per shot, a final hit. --emit writes the
      JSON-lines script so it can be edited and re-run with `script`.
  loopcraft-cli info <project | --demo>
      Print a project's state as JSON.
  loopcraft-cli run [project | --demo] [-c '<command> [json params]']... [--script file.loopscript]... [--save [path]]
      Run commands on a project (a new one when none is given). A script holds one
      '<command> [json params]' per line, with variables, repeats and `stop if` (see
      docs/manual/scripts.md); each runs whole or not at all. Results are printed as JSON lines.
  loopcraft-cli render <project | --demo> <-o out.wav | -o out.flac | -o out.mp3 | --stems folder> [--pattern | --mode song|pattern]
                       [--rate hz] [--bits 16|24|32] [--kbps 128|160|192|256|320] [--tail seconds|cut|wrap] [--normalize dBFS]
      Render to a WAV file, to a lossless FLAC file (16 or 24 bits) when the output ends in .flac,
      or to an MP3 file (--kbps kbit/s, 192 unless given; at 32000, 44100 or 48000 Hz) when it ends in .mp3.
      --stems writes one WAV per mixer track into the folder instead. The song is rendered when
      the project has an arrangement, else (or with --pattern) its first pattern. --tail is how
      many seconds effects may ring on after the end (4), or `cut` to end on the last bar, or
      `wrap` to mix the remainder into the start for a seamless loop. --normalize brings the
      peak of each file to that level (0 or below).
  loopcraft-cli convert <audio file> <out.wav> [--bits 16|24|32]
      Decode WAV, AIFF, FLAC, MP3, Ogg Vorbis, AAC/M4A, ALAC or CAF and write WAV.
  loopcraft-cli convert <in.mid> <out.loopproj> [--split byTrack|byChannel|single] [--patterns one|perBars:N|byMarkers]
                        [--no-tempo] [--quantize ticks] [--soundfont file.sf2]
      Make a project of a MIDI file: a channel for each track (or MIDI channel, or one for all),
      one pattern (or one every N bars, or from marker to marker) with its clips, the file's
      tempo map (unless --no-tempo), time signature and markers. --soundfont plays every channel
      on that file's preset of its program instead of a built-in synth. What the project has no
      place for is listed as `dropped`, and warnings go to stderr.
  loopcraft-cli convert <in.loopproj | in.mid> <out.mid> [--what song|pattern] [--split single] [--expand]
      Write a MIDI file of a project (or of another MIDI file, read as above): the song when
      there is an arrangement, else (or with --what pattern) its first pattern; a track for each
      channel, or with --split single one track for all. --expand writes what is heard
      (arpeggios, echoes, layers, swing) instead of the notes as they are written.
  loopcraft-cli mcp [project | --demo] [--bridge <port>]
      Serve the Model Context Protocol on stdio: headless, or bridged to a running
      app started with `loopcraft --control <port>` (adds the UI tools).
  loopcraft-cli control <port> <method> [json params]
      Send one control-channel request to a running app and print the reply.
  loopcraft-cli --version
      Print the version.

--demo takes the name of a demo song (first-light, after-hours, rainy-window, tide-pools);
First Light without one.
";

/// Positional arguments and `--flag [value]` options, in order.
struct Args {
    positional: Vec<String>,
    options: Vec<(String, Option<String>)>,
}

impl Args {
    /// `valued` lists the options that take a value.
    fn parse(args: impl Iterator<Item = String>, valued: &[&str]) -> Result<Self, String> {
        let mut out = Args { positional: Vec::new(), options: Vec::new() };
        let mut args = args.peekable();
        while let Some(arg) = args.next() {
            if !arg.starts_with('-') {
                out.positional.push(arg);
            } else if valued.contains(&arg.as_str()) {
                // A following option is not a value (a negative number, `-1`, is).
                let value = args.next_if(|next| !next.starts_with("--")).ok_or_else(|| format!("{arg} needs a value"))?;
                out.options.push((arg, Some(value)));
            } else if arg == "--save" {
                // Optional value: the next argument unless it is another option.
                let value = args.next_if(|next| !next.starts_with('-'));
                out.options.push((arg, value));
            } else if arg == "--demo" {
                // Optional value: the next argument when it names a demo song (First Light without).
                let value = args.next_if(|next| loopcraft_engine::songs::find(next).is_some());
                out.options.push((arg, value));
            } else {
                out.options.push((arg, None));
            }
        }
        Ok(out)
    }

    fn has(&self, name: &str) -> bool {
        self.options.iter().any(|(n, _)| n == name)
    }

    fn value(&self, name: &str) -> Option<&str> {
        self.options.iter().find(|(n, _)| n == name).and_then(|(_, v)| v.as_deref())
    }

    /// Refuses options other than `allowed`, and options given twice.
    fn only(&self, sub: &str, allowed: &[&str]) -> Result<(), String> {
        for (i, (name, _)) in self.options.iter().enumerate() {
            if !allowed.contains(&name.as_str()) {
                return Err(format!("{sub} does not take {name} (see `loopcraft-cli help`)"));
            }
            if self.options[..i].iter().any(|(n, _)| n == name) {
                return Err(format!("{sub}: {name} is given twice"));
            }
        }
        Ok(())
    }

    fn number(&self, name: &str) -> Result<Option<f64>, String> {
        self.value(name).map(|v| v.parse::<f64>().map_err(|_| format!("{name} needs a number, not '{v}'"))).transpose()
    }
}

/// The session a subcommand works on: `--demo`, a project file, or a new project.
fn open(args: &Args) -> Result<Session, String> {
    let mut session = Session::default();
    if args.has("--demo") {
        session.execute("file.openDemo", &json!({"name": args.value("--demo")})).map_err(|e| e.to_string())?;
    } else if let Some(path) = args.positional.first() {
        open_project(&mut session, path, &mut std::io::stderr())?;
    }
    Ok(session)
}

fn run(mut argv: impl Iterator<Item = String>) -> Result<(), String> {
    let sub = argv.next().unwrap_or_default();
    match sub.as_str() {
        "commands" => {
            let args = Args::parse(argv, &[])?;
            let filter = args.positional.first().map(String::as_str);
            if !args.has("--json") {
                craft::list(filter);
            } else {
                let all = Session::default().control("engine.commands", &Value::Null).and_then(Result::ok).unwrap_or_default();
                let f = filter.map(str::to_ascii_lowercase);
                let hit = |c: &Value, key: &str| f.as_ref().is_none_or(|f| c[key].as_str().unwrap_or_default().to_ascii_lowercase().contains(f));
                let listed: Vec<&Value> = all.as_array().into_iter().flatten().filter(|c| hit(c, "id") || hit(c, "label")).collect();
                say!("{}", json!(listed));
            }
        }
        "describe" => {
            let args = Args::parse(argv, &[])?;
            craft::describe(args.positional.first().ok_or("describe needs a command id")?)?;
        }
        "script" | "score" => {
            let script = sub == "script";
            let valued = ["--project", "--bounce", "--rate", "--bits", "--tail", "--normalize", "--from-tempo", "--root", "--emit", "--save"];
            let args = Args::parse(argv, &valued)?;
            let shared = ["--bounce", "--rate", "--bits", "--tail", "--normalize", "--pattern", "--save", "--quiet"];
            let own: &[&str] = if script { &["--project"] } else { &["--from-tempo", "--root", "--emit"] };
            args.only(&sub, &[&shared[..], own].concat())?;
            // Everything is checked before anything runs or is written.
            let input = if script {
                let [file] = &args.positional[..] else { return Err("script needs one file".into()) };
                file.as_str()
            } else {
                match (args.value("--from-tempo"), &args.positional[..]) {
                    (Some(path), []) => path,
                    (None, [path]) => path.as_str(),
                    _ => return Err("score needs one cue sheet: --from-tempo <sheet.tempo.json>".into()),
                }
            };
            let bounce = match args.value("--bounce") {
                Some(path) => {
                    let (rate, bits, normalize) = (args.number("--rate")?, args.number("--bits")?, args.number("--normalize")?);
                    Some(craft::Bounce { path, rate, bits, tail: args.value("--tail"), normalize, pattern: args.has("--pattern") }.params()?)
                }
                None => match ["--rate", "--bits", "--tail", "--normalize", "--pattern"].into_iter().find(|o| args.has(o)) {
                    Some(o) => return Err(format!("{o} goes with --bounce")),
                    None => None,
                },
            };
            // Where `file.save` will write: it adds the extension to a path that has none.
            let save = args.value("--save").map(save_path).transpose()?;
            let root = match args.number("--root")? {
                None => 45,
                Some(r) if r.fract() == 0.0 && (0.0..=127.0).contains(&r) => r as u8,
                Some(r) => return Err(format!("--root is a MIDI key, 0–127, not {r}")),
            };
            // No output may replace an input or another output.
            let project = args.value("--project");
            let inputs: Vec<(&str, &str)> = [Some(("input", input)), project.map(|p| ("--project", p))].into_iter().flatten().collect();
            let outputs: Vec<(&str, &str)> = [("--emit", args.value("--emit")), ("--bounce", args.value("--bounce")), ("--save", save.as_deref())]
                .into_iter()
                .filter_map(|(name, path)| path.map(|path| (name, path)))
                .collect();
            for (i, (name, out)) in outputs.iter().enumerate() {
                for (other, path) in inputs.iter().chain(&outputs[..i]) {
                    if same_file(out, path) {
                        return Err(format!("{name} '{out}' is the same file as {other}: pick another path"));
                    }
                }
            }
            // The exporter stages each file at `<out>.<n>.tmp` before renaming it.
            if let Some(out) = args.value("--bounce") {
                if let Some(stale) = staging_files(out).first() {
                    return Err(format!("'{stale}' is in the way of --bounce '{out}' (it is staged there): move it or pick another path"));
                }
                for (name, path) in inputs.iter().chain(outputs.iter().filter(|(n, _)| *n != "--bounce")) {
                    if is_staging_of(path, out) {
                        return Err(format!("{name} '{path}' is where --bounce '{out}' is staged: pick another path"));
                    }
                }
            }
            let mut session = Session::default();
            if let Some(p) = project {
                open_project(&mut session, p, &mut std::io::stderr())?;
            }
            let quiet = args.has("--quiet");
            if script {
                craft::run_file(&mut session, input, quiet)?;
            } else {
                let text = craft::read_text(input, loopcraft_engine::scripts::MAX_BYTES)?;
                let tempo: Value = serde_json::from_str(&text).map_err(|e| format!("{input}: {e}"))?;
                let steps = craft::score_from_tempo(&tempo, root)?;
                let text = craft::script_text(&steps)?;
                if let Some(out) = args.value("--emit") {
                    craft_atomic::atomic_write(std::path::Path::new(out), text.as_bytes()).map_err(|e| format!("{out}: {e}"))?;
                }
                let numbered: Vec<_> = steps.into_iter().enumerate().map(|(i, s)| (i + 1, s)).collect();
                craft::run_steps(&mut session, &numbered, "score", quiet || bounce.is_some())?;
            }
            if let Some(params) = &bounce {
                let made = session.execute("file.export", params).map_err(|e| e.to_string())?;
                say!("{}", json!({"id": "file.export", "result": made}));
            }
            if let Some(path) = &save {
                let saved = session.execute("file.save", &json!({"path": path})).map_err(|e| e.to_string())?;
                say!("{}", json!({"id": "file.save", "result": saved}));
            }
        }
        "info" => say!("{:#}", open(&Args::parse(argv, &[])?)?.inspect()),
        "run" => {
            let args = Args::parse(argv, &["-c", "--script"])?;
            let mut session = open(&args)?;
            // Each -c line and each --script file runs as a script of its own (see `docs/manual/scripts.md`).
            for (name, value) in &args.options {
                let (params, source) = match (name.as_str(), value) {
                    ("-c", Some(line)) => (json!({"text": line}), "-c"),
                    ("--script", Some(path)) => (json!({"path": path}), path.as_str()),
                    _ => continue,
                };
                let ran = session.execute("script.run", &params).map_err(|e| format!("{source}: {e}"))?;
                for entry in ran["log"].as_array().into_iter().flatten() {
                    let command = entry["text"].as_str().unwrap_or_default().split_whitespace().next().unwrap_or_default();
                    say!("{}", json!({"line": entry["line"], "command": command, "result": entry["result"]["Ok"]}));
                }
            }
            if args.has("--save") {
                let saved = session.execute("file.save", &json!({"path": args.value("--save")})).map_err(|e| e.to_string())?;
                say!("{}", json!({"command": "file.save", "result": saved}));
            }
        }
        "render" => {
            let args = Args::parse(argv, &["-o", "--stems", "--bits", "--kbps", "--rate", "--mode", "--tail", "--normalize"])?;
            let stems = args.value("--stems");
            let path = stems.or(args.value("-o")).ok_or("render needs -o <out.wav | out.flac | out.mp3> or --stems <folder>")?;
            let defaults = RenderOptions::default();
            let (tail_mode, tail) = match args.value("--tail") {
                Some("cut") => (Tail::Cut, defaults.tail),
                Some("wrap") => (Tail::Wrap, defaults.tail),
                _ => (Tail::Leave, args.number("--tail")?.map_or(defaults.tail, |t| t as f32)),
            };
            let extension = path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
            let options = RenderOptions {
                format: match extension.as_str() {
                    "flac" if stems.is_none() => Format::Flac,
                    "mp3" if stems.is_none() => Format::Mp3,
                    _ => Format::Wav,
                },
                mode: match args.value("--mode") {
                    _ if args.has("--pattern") => Range::Pattern,
                    Some(mode) => serde_json::from_value(json!(mode)).map_err(|_| format!("--mode is song or pattern, not '{mode}'"))?,
                    None => defaults.mode,
                },
                sample_rate: args.number("--rate")?.map_or(defaults.sample_rate, |r| r as u32),
                bits: args.number("--bits")?.map_or(defaults.bits, |b| b as u8),
                bitrate: args.number("--kbps")?.map_or(defaults.bitrate, |b| b as u32),
                tail_mode,
                tail,
                normalize: args.number("--normalize")?.map(|n| n as f32),
                split: if stems.is_some() { Split::Tracks } else { Split::Single },
                ..defaults
            };
            // The options are the command's parameters.
            let mut params = json!(options);
            params["path"] = json!(path);
            say!("{}", open(&args)?.execute("file.export", &params).map_err(|e| e.to_string())?);
        }
        "convert" => {
            let args = Args::parse(argv, &["--bits", "--split", "--patterns", "--quantize", "--soundfont", "--what"])?;
            let [input, output] = &args.positional[..] else { return Err("convert needs <input> <output>".into()) };
            let kind = |path: &str| match std::path::Path::new(path).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
                Some("mid" | "midi") => "midi",
                Some(loopcraft_engine::PROJECT_EXTENSION) => "project",
                _ => "audio",
            };
            // Notes, not sound: a MIDI file or a project in, a project or a MIDI file out.
            if (kind(input), kind(output)) != ("audio", "audio") {
                let mut session = Session::default();
                let mut run = |id: &str, params: Value| session.execute(id, &params).map_err(|e| e.to_string());
                let split = args.value("--split");
                let read = match kind(input) {
                    "midi" => run(
                        "file.importMidi",
                        json!({
                            "path": input, "mode": "newProject", "split": split, "patterns": args.value("--patterns"), "tempo": !args.has("--no-tempo"),
                            "quantize": args.number("--quantize")?, "soundfont": args.value("--soundfont"),
                        }),
                    )?,
                    "project" => run("file.open", json!({"path": input}))?,
                    _ => {
                        return Err(format!(
                            "convert makes a project or a MIDI file of a MIDI file or a project: '{input}' is neither (see `render` for sound)"
                        ));
                    }
                };
                let written = match kind(output) {
                    "midi" => run(
                        "file.exportMidi",
                        json!({"path": output, "what": args.value("--what"), "split": split.filter(|s| *s == "single"), "expand": args.has("--expand")}),
                    )?,
                    "project" => run("file.save", json!({"path": output}))?,
                    _ => {
                        return Err(format!(
                            "convert writes a project (.{}) or a MIDI file (.mid) of '{input}': see `render` for sound",
                            loopcraft_engine::PROJECT_EXTENSION
                        ));
                    }
                };
                for warning in [&read, &written].iter().flat_map(|answer| answer["warnings"].as_array().into_iter().flatten()) {
                    eprintln!("warning: {}", warning.as_str().unwrap_or_default());
                }
                say!("{}", json!({"read": read, "written": written}));
                return Ok(());
            }
            let format = match args.number("--bits")? {
                None => WavFormat::default(),
                Some(bits) => WavFormat::from_bits(bits as u64).ok_or("--bits must be 16, 24 or 32")?,
            };
            let ext = std::path::Path::new(input).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
            let audio = decode(std::fs::read(input).map_err(|e| format!("{input}: {e}"))?, ext.as_deref()).map_err(|e| format!("{input}: {e}"))?;
            std::fs::write(output, encode_wav(&audio, format)).map_err(|e| format!("{output}: {e}"))?;
            say!("{}", json!({"path": output, "sample_rate": audio.sample_rate, "channels": audio.channels.len(), "frames": audio.frames()}));
        }
        "mcp" => {
            let args = Args::parse(argv, &["--bridge"])?;
            let mut backend: Box<dyn Backend> = match args.number("--bridge")? {
                Some(port) => Box::new(
                    Bridge::connect(port as u16)
                        .map_err(|e| format!("cannot reach the app on port {port}: {e} (start it with `loopcraft --control {port}`)"))?,
                ),
                None => Box::new(Headless(open(&args)?)),
            };
            serve(backend.as_mut(), BufReader::new(std::io::stdin()), std::io::stdout()).map_err(|e| e.to_string())?;
        }
        "control" => {
            let args = Args::parse(argv, &[])?;
            let [port, method, rest @ ..] = &args.positional[..] else { return Err("control needs <port> <method> [json params]".into()) };
            let port: u16 = port.parse().map_err(|_| format!("'{port}' is not a port"))?;
            let params = rest.first().map_or(Ok(json!({})), |p| serde_json::from_str(p).map_err(|e| format!("parameters are not JSON: {e}")))?;
            let result = Bridge::connect(port).map_err(|e| format!("cannot reach the app on port {port}: {e}"))?.call(method, &params)?;
            say!("{result}");
        }
        "" | "help" | "-h" | "--help" => say!("{}", USAGE.trim_end()),
        "-V" | "--version" => say!("loopcraft-cli {}", env!("CARGO_PKG_VERSION")),
        other => return Err(format!("unknown subcommand '{other}'\n\n{USAGE}")),
    }
    Ok(())
}

/// Where `file.save` writes `path`: it adds the project extension to a path that has none.
/// Refuses what would make that addition land somewhere else (an empty path, a folder, a
/// path ending in a separator, which `file.save` would extend a second time).
fn save_path(path: &str) -> Result<String, String> {
    let bad = || format!("--save needs a project file name, not '{path}'");
    if path.is_empty() || path.ends_with(['/', '\\']) {
        return Err(bad());
    }
    let full = match std::path::Path::new(path).extension() {
        Some(_) => path.to_string(),
        None => format!("{path}.{}", loopcraft_engine::PROJECT_EXTENSION),
    };
    // What `file.save` will do with the path given to it must be a no-op.
    if std::path::Path::new(&full).extension().is_none() || std::path::Path::new(&full).is_dir() {
        return Err(bad());
    }
    Ok(full)
}

/// Whether `name` is a file name the exporter stages `out_name` at (`<out>.<n>.tmp`), with
/// case ignored where file systems usually do.
fn is_staging_name(name: &str, out_name: &str) -> bool {
    let fold = |t: &str| if cfg!(any(windows, target_os = "macos")) { t.to_lowercase() } else { t.to_string() };
    let (name, out_name) = (fold(name), fold(out_name));
    name.strip_prefix(&out_name)
        .and_then(|rest| rest.strip_prefix('.'))
        .and_then(|rest| rest.strip_suffix(".tmp"))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn folder_of(path: &std::path::Path) -> std::path::PathBuf {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => std::path::PathBuf::from("."),
    }
}

/// The files already at a place the exporter would stage `out` (`<out>.<n>.tmp`): it writes over
/// them, so none may be there.
fn staging_files(out: &str) -> Vec<String> {
    let out_path = std::path::Path::new(out);
    let Some(out_name) = out_path.file_name().and_then(|n| n.to_str()) else { return Vec::new() };
    std::fs::read_dir(folder_of(out_path))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name().to_str().is_some_and(|n| is_staging_name(n, out_name)))
        .map(|entry| entry.path().to_string_lossy().into_owned())
        .collect()
}

/// Whether `path` (an input or another output) names a place the exporter stages `out` at.
fn is_staging_of(path: &str, out: &str) -> bool {
    let (path, out_path) = (std::path::Path::new(path), std::path::Path::new(out));
    let (Some(name), Some(out_name)) = (path.file_name().and_then(|n| n.to_str()), out_path.file_name().and_then(|n| n.to_str())) else {
        return false;
    };
    let here = |p: &std::path::Path| folder_of(p).join("x").to_string_lossy().into_owned();
    is_staging_name(name, out_name) && same_file(&here(path), &here(out_path))
}

/// Opens a project, writing what `file.open` warns of (missing samples, repairs) to `warn`.
fn open_project(session: &mut Session, path: &str, warn: &mut impl Write) -> Result<(), String> {
    let opened = session.execute("file.open", &json!({"path": path})).map_err(|e| e.to_string())?;
    for warning in opened["warnings"].as_array().into_iter().flatten() {
        let _ = writeln!(warn, "warning: {}", warning.as_str().unwrap_or_default());
    }
    Ok(())
}

/// Whether two paths name one file: for files that exist, by what they are on disk (links of either
/// kind included); else by path, with the folder's links resolved and case ignored where file
/// systems usually do.
fn same_file(a: &str, b: &str) -> bool {
    // (Only regular files are opened to compare: opening a pipe waits for its other end.)
    let is_file = |p: &str| std::fs::metadata(p).is_ok_and(|meta| meta.is_file());
    if is_file(a) && is_file(b) && same_file::is_same_file(a, b).unwrap_or(false) {
        return true;
    }
    let key = |p: &str| {
        let full = std::path::absolute(p).unwrap_or_else(|_| p.into());
        let resolved = std::fs::canonicalize(&full).ok().or_else(|| Some(std::fs::canonicalize(full.parent()?).ok()?.join(full.file_name()?)));
        let text = resolved.unwrap_or(full).to_string_lossy().into_owned();
        if cfg!(any(windows, target_os = "macos")) { text.to_lowercase() } else { text }
    };
    key(a) == key(b)
}

fn main() {
    if let Err(e) = run(std::env::args().skip(1)) {
        // A closed stdout (piping into `head`) is not worth a second error.
        let _ = writeln!(std::io::stderr(), "loopcraft-cli: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(line: &str) -> Result<(), String> {
        run(line.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn outputs_never_replace_inputs_or_each_other() {
        let dir = std::env::temp_dir().join(format!("loopcraft-cli-paths-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sheet = dir.join("s.tempo.json");
        let text = r#"{"bpm":120,"beats_per_bar":4,"shots":[{"name":"a","bars":1}]}"#;
        std::fs::write(&sheet, text).unwrap();
        let sheet = sheet.to_string_lossy();
        let err = call(&format!("score --from-tempo {sheet} --emit {sheet}")).unwrap_err();
        assert!(err.contains("same file"), "{err}");
        assert_eq!(std::fs::read_to_string(sheet.as_ref()).unwrap(), text, "the sheet is untouched");
        let out = dir.join("o.wav").to_string_lossy().into_owned();
        assert!(call(&format!("score {sheet} --bounce {out} --save {out}")).unwrap_err().contains("same file"));
        // `file.save` adds the extension, and a hard link is another name of the same file.
        let project = dir.join("song.loopproj");
        std::fs::write(&project, "{}").unwrap();
        let (project, bare) = (project.to_string_lossy(), dir.join("song").to_string_lossy().into_owned());
        assert!(call(&format!("script x.jsonl --project {project} --save {bare}")).unwrap_err().contains("same file"));
        assert!(call(&format!("script x.jsonl --project {project} --save")).unwrap_err().contains("needs a value"));
        let link = dir.join("link.jsonl");
        std::fs::hard_link(sheet.as_ref(), &link).unwrap();
        assert!(call(&format!("score {sheet} --emit {}", link.to_string_lossy())).unwrap_err().contains("same file"));
        assert_eq!(std::fs::read_to_string(sheet.as_ref()).unwrap(), text, "the sheet is untouched");
        drop(std::fs::remove_dir_all(dir));
    }

    #[test]
    fn save_paths_land_where_they_are_checked() {
        assert_eq!(save_path("song").unwrap(), format!("song.{}", loopcraft_engine::PROJECT_EXTENSION));
        assert_eq!(save_path("a/song.loopproj").unwrap(), "a/song.loopproj");
        for bad in ["", "output/", "output\\"] {
            assert!(save_path(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn bounce_staging_never_replaces_inputs() {
        let dir = std::env::temp_dir().join(format!("loopcraft-cli-staging-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let text = r#"{"bpm":120,"beats_per_bar":4,"shots":[{"name":"a","bars":1}]}"#;
        let sheet = dir.join("cue.wav.0.tmp");
        std::fs::write(&sheet, text).unwrap();
        let out = dir.join("cue.wav").to_string_lossy().into_owned();
        let err = call(&format!("score --from-tempo {} --bounce {out}", sheet.to_string_lossy())).unwrap_err();
        assert!(err.contains("staged"), "{err}");
        // A staging file linked to a normally named input.
        let named = dir.join("named.tempo.json");
        std::fs::write(&named, text).unwrap();
        std::fs::hard_link(&named, dir.join("o.wav.3.tmp")).unwrap();
        let out = dir.join("o.wav").to_string_lossy().into_owned();
        let err = call(&format!("score {} --bounce {out}", named.to_string_lossy())).unwrap_err();
        assert!(err.contains("staged"), "{err}");
        assert_eq!(std::fs::read_to_string(&named).unwrap(), text, "the sheet is untouched");
        // Another output at the staging place, and the case of a name.
        let fresh = dir.join("f.wav").to_string_lossy().into_owned();
        let err = call(&format!("score {} --emit {fresh}.0.tmp --bounce {fresh}", named.to_string_lossy())).unwrap_err();
        assert!(err.contains("staged"), "{err}");
        if cfg!(windows) {
            std::fs::write(dir.join("UP.WAV.0.TMP"), text).unwrap();
            let err = call(&format!("score {} --bounce {}", named.to_string_lossy(), dir.join("up.wav").to_string_lossy())).unwrap_err();
            assert!(err.contains("staged"), "{err}");
        }
        drop(std::fs::remove_dir_all(dir));
    }

    #[test]
    fn project_warnings_are_reported() {
        let dir = std::env::temp_dir().join(format!("loopcraft-cli-warn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (missing, project) = (dir.join("gone.wav"), dir.join("song.loopproj"));
        let mut session = Session::default();
        session.execute("channel.add", &json!({"kind": "sampler", "sample": missing.to_string_lossy()})).unwrap();
        session.execute("file.save", &json!({"path": project.to_string_lossy()})).unwrap();
        let mut warned = Vec::new();
        open_project(&mut Session::default(), &project.to_string_lossy(), &mut warned).unwrap();
        let warned = String::from_utf8(warned).unwrap();
        assert!(warned.starts_with("warning: ") && warned.contains("gone.wav"), "{warned}");
        drop(std::fs::remove_dir_all(dir));
    }

    #[test]
    fn options_are_checked_before_running() {
        assert!(call("script x.jsonl --bounce --save").unwrap_err().contains("needs a value"));
        assert!(call("script x.jsonl --frobnicate").unwrap_err().contains("does not take"));
        assert!(call("script x.jsonl --emit e.jsonl").unwrap_err().contains("does not take"));
        assert!(call("script x.jsonl --bounce o.wav --bits 12").unwrap_err().contains("--bits"));
        assert!(call("script x.jsonl --bounce o.wav --tail soon").unwrap_err().contains("--tail"));
        assert!(call("script x.jsonl --rate 44100").unwrap_err().contains("goes with --bounce"));
        assert!(call("script a.jsonl b.jsonl").unwrap_err().contains("one file"));
        assert!(call("score --root 200 --from-tempo s.json").unwrap_err().contains("--root"));
    }
}
