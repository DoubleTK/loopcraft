//! `loopcraft-cli`: LoopCraft without a window. `run` is the whole program, so it can be tested
//! in-process as well as through the binary. `loopcraft-cli --help` lists the subcommands.
//! The conventions are RFC-0018's: exit 0, 1 (a command failed) or 2 (a usage error), results on
//! stdout, `error: <message>` on stderr.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod args;
mod error;

use std::ffi::OsString;
use std::io::{BufReader, Write};
use std::path::Path;

use clap::CommandFactory;
use loopcraft_audiofile::{WavFormat, decode, encode_wav};
use loopcraft_automation::{Backend, Bridge, Headless, serve};
use loopcraft_engine::package::{Format, Range, RenderOptions, Split, Tail};
use loopcraft_engine::{COMMANDS, Session};
use serde_json::{Value, json};

use args::{Cli, Command, CommandsArgs, ControlArgs, ConvertArgs, Kind, McpArgs, PatternsArg, RenderArgs, RunArgs, SourceArgs, Step, TailArg, parse};
use error::{CliError, unicode};

/// Writes a line. A closed pipe (`loopcraft-cli commands | head`) is not worth an error: the rest
/// of the output is dropped.
macro_rules! outln {
    ($to:expr, $($arg:tt)*) => {
        drop(writeln!($to, $($arg)*))
    };
}

/// The command line's clap definition.
pub fn command() -> clap::Command {
    Cli::command()
}

/// Run the CLI on its arguments (without the program name), writing results to `out` and
/// diagnostics to `err`. Returns the process exit code: 0 on success, 1 on failure, 2 for a usage
/// error. Help and the version go to `out`, exit 0.
pub fn run<I, T>(args: I, out: &mut dyn Write, err: &mut dyn Write) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<OsString>,
{
    let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
    // Help and the version (`help`, `-h`, `<subcommand> --help`, `-V`) come back as errors too.
    let cli = match parse(&args) {
        Ok(cli) => cli,
        Err(e) => {
            let to: &mut dyn Write = if e.use_stderr() { err } else { out };
            let _ = write!(to, "{}", e.render());
            return e.exit_code();
        }
    };
    match dispatch(cli.command, out, err) {
        Ok(()) => 0,
        Err(e) => {
            outln!(err, "error: {e}");
            1
        }
    }
}

fn dispatch(command: Command, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), CliError> {
    match command {
        Command::Commands(a) => commands(&a, out),
        Command::Info(a) => outln!(out, "{:#}", open(&a, err)?.inspect()),
        Command::Run(a) => run_commands(&a, out, err)?,
        Command::Render(a) => render(&a, out, err)?,
        Command::Convert(a) => convert(&a, out, err)?,
        Command::Mcp(a) => mcp(&a, err)?,
        Command::Control(a) => control(&a, out)?,
    }
    Ok(())
}

/// The session a subcommand works on: `--demo`, a project file, or a new project.
fn open(source: &SourceArgs, err: &mut dyn Write) -> Result<Session, CliError> {
    let mut session = Session::default();
    if let Some(name) = &source.demo {
        session.execute("file.openDemo", &json!({"name": name}))?;
    } else if let Some(path) = &source.project {
        let opened = session.execute("file.open", &json!({"path": unicode(path)?}))?;
        warnings(&opened, err);
    }
    Ok(session)
}

fn warnings(answer: &Value, err: &mut dyn Write) {
    for warning in answer["warnings"].as_array().into_iter().flatten() {
        outln!(err, "warning: {}", warning.as_str().unwrap_or_default());
    }
}

fn commands(args: &CommandsArgs, out: &mut dyn Write) {
    if args.json {
        outln!(out, "{}", Session::default().control("engine.commands", &Value::Null).and_then(Result::ok).unwrap_or_default());
    } else {
        for c in COMMANDS.iter() {
            outln!(out, "{:<22} {:<28} {}", c.id, c.label, c.params);
        }
    }
}

fn run_commands(args: &RunArgs, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), CliError> {
    let mut session = open(&args.source, err)?;
    // Each -c line and each --script file runs as a script of its own (see `docs/manual/scripts.md`).
    for step in &args.steps {
        let (params, source_name) = match step {
            Step::Command(line) => (json!({"text": line}), "-c".to_string()),
            Step::Script(path) => (json!({"path": unicode(path)?}), path.display().to_string()),
        };
        let ran = session.execute("script.run", &params).map_err(|source| CliError::Step { source_name, source })?;
        for entry in ran["log"].as_array().into_iter().flatten() {
            let command = entry["text"].as_str().unwrap_or_default().split_whitespace().next().unwrap_or_default();
            outln!(out, "{}", json!({"line": entry["line"], "command": command, "result": entry["result"]["Ok"]}));
        }
    }
    if let Some(path) = &args.save {
        let path = path.as_deref().map(unicode).transpose()?;
        let saved = session.execute("file.save", &json!({"path": path}))?;
        outln!(out, "{}", json!({"command": "file.save", "result": saved}));
    }
    Ok(())
}

fn render(args: &RenderArgs, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), CliError> {
    let stems = args.stems.as_deref();
    // The group makes one of `-o` and `--stems` required, and clap refuses both together only
    // through the group, which allows one member.
    let Some(path) = stems.or(args.output.as_deref()) else { return Ok(()) };
    let defaults = RenderOptions::default();
    let (tail_mode, tail) = match args.tail {
        Some(TailArg::Cut) => (Tail::Cut, defaults.tail),
        Some(TailArg::Wrap) => (Tail::Wrap, defaults.tail),
        Some(TailArg::Seconds(seconds)) => (Tail::Leave, seconds),
        None => (Tail::Leave, defaults.tail),
    };
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    let options = RenderOptions {
        format: match extension.as_str() {
            "flac" if stems.is_none() => Format::Flac,
            "mp3" if stems.is_none() => Format::Mp3,
            _ => Format::Wav,
        },
        mode: match (args.pattern, args.mode) {
            (true, _) => Range::Pattern,
            (false, Some(mode)) => serde_json::from_value(json!(mode.name())).unwrap_or(defaults.mode),
            (false, None) => defaults.mode,
        },
        sample_rate: args.rate.unwrap_or(defaults.sample_rate),
        bits: args.bits.unwrap_or(defaults.bits),
        bitrate: args.kbps.unwrap_or(defaults.bitrate),
        tail_mode,
        tail,
        normalize: args.normalize,
        split: if stems.is_some() { Split::Tracks } else { Split::Single },
        ..defaults
    };
    // The options are the command's parameters.
    let mut params = json!(options);
    params["path"] = json!(unicode(path)?);
    let rendered = open(&args.source, err)?.execute("file.export", &params)?;
    outln!(out, "{rendered}");
    Ok(())
}

fn convert(args: &ConvertArgs, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), CliError> {
    let (input, output) = (Kind::of(&args.input), Kind::of(&args.output));
    // Notes, not sound: a MIDI file or a project in, a project or a MIDI file out.
    if (input, output) != (Kind::Audio, Kind::Audio) {
        return convert_notes(args, (input, output), out, err);
    }
    let format = match args.bits {
        None => WavFormat::default(),
        Some(bits) => WavFormat::from_bits(u64::from(bits)).unwrap_or_default(),
    };
    let ext = args.input.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    let file = |path: &Path| {
        let path = path.to_owned();
        move |source| CliError::File { path, source }
    };
    let bytes = std::fs::read(&args.input).map_err(file(&args.input))?;
    let audio = decode(bytes, ext.as_deref()).map_err(|source| CliError::Audio { path: args.input.clone(), source })?;
    std::fs::write(&args.output, encode_wav(&audio, format)).map_err(file(&args.output))?;
    outln!(
        out,
        "{}",
        json!({"path": args.output.to_string_lossy(), "sample_rate": audio.sample_rate, "channels": audio.channels.len(), "frames": audio.frames()})
    );
    Ok(())
}

fn convert_notes(args: &ConvertArgs, (input, output): (Kind, Kind), out: &mut dyn Write, err: &mut dyn Write) -> Result<(), CliError> {
    let mut session = Session::default();
    let split = args.split.map(|s| s.name());
    let read = match input {
        Kind::Midi => session.execute(
            "file.importMidi",
            &json!({
                "path": unicode(&args.input)?, "mode": "newProject", "split": split, "patterns": args.patterns.map(PatternsArg::engine_name),
                "tempo": !args.no_tempo, "quantize": args.quantize, "soundfont": args.soundfont.as_deref().map(unicode).transpose()?,
            }),
        )?,
        Kind::Project => session.execute("file.open", &json!({"path": unicode(&args.input)?}))?,
        Kind::Audio => return Err(CliError::NotNotes(args.input.clone())),
    };
    let written = match output {
        Kind::Midi => session.execute(
            "file.exportMidi",
            &json!({"path": unicode(&args.output)?, "what": args.what.map(|w| w.name()), "split": split.filter(|s| *s == "single"), "expand": args.expand}),
        )?,
        Kind::Project => session.execute("file.save", &json!({"path": unicode(&args.output)?}))?,
        Kind::Audio => return Err(CliError::NotAProjectOrMidi { input: args.input.clone(), extension: loopcraft_engine::PROJECT_EXTENSION }),
    };
    warnings(&read, err);
    warnings(&written, err);
    outln!(out, "{}", json!({"read": read, "written": written}));
    Ok(())
}

fn mcp(args: &McpArgs, err: &mut dyn Write) -> Result<(), CliError> {
    let mut backend: Box<dyn Backend> = match args.bridge {
        Some(port) => Box::new(
            Bridge::connect(port)
                .map_err(|source| CliError::Connect { port, source })
                .inspect_err(|_| outln!(err, "start it with `loopcraft --control {port}`"))?,
        ),
        None => Box::new(Headless(open(&args.source, err)?)),
    };
    serve(backend.as_mut(), BufReader::new(std::io::stdin()), std::io::stdout()).map_err(CliError::Serve)
}

fn control(args: &ControlArgs, out: &mut dyn Write) -> Result<(), CliError> {
    let params = args.params.clone().unwrap_or_else(|| json!({}));
    let port = args.port;
    let result = Bridge::connect(port).map_err(|source| CliError::Connect { port, source })?.call(&args.method, &params).map_err(CliError::Remote)?;
    outln!(out, "{result}");
    Ok(())
}
