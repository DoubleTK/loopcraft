use std::path::{Path, PathBuf};

use loopcraft_audiofile::Error as AudioError;
use loopcraft_engine::Error as EngineError;

/// Why a subcommand failed: printed as `error: {e}`, exit 1.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CliError {
    #[error(transparent)]
    Engine(#[from] EngineError),
    /// A command of `run -c` or a `--script` file.
    #[error("{source_name}: {source}")]
    Step { source_name: String, source: EngineError },
    /// What is wrong with a JSON-lines script or a cue sheet, or the step of one that failed.
    #[error("{0}")]
    Script(String),
    /// What a running app (`control`, `mcp --bridge`) or the engine's control channel answered.
    #[error("{0}")]
    Remote(String),
    #[error("cannot reach the app on port {port}: {source}")]
    Connect { port: u16, source: std::io::Error },
    /// The engine's commands take paths as JSON, which holds only text.
    #[error("{}: the path is not valid Unicode", .0.display())]
    NotUnicode(PathBuf),
    #[error("{}: {source}", path.display())]
    File { path: PathBuf, source: std::io::Error },
    #[error("{}: {source}", path.display())]
    Audio { path: PathBuf, source: AudioError },
    #[error("convert makes a project or a MIDI file of a MIDI file or a project: '{}' is neither (see `render` for sound)", .0.display())]
    NotNotes(PathBuf),
    #[error("convert writes a project (.{extension}) or a MIDI file (.mid) of '{}': see `render` for sound", input.display())]
    NotAProjectOrMidi { input: PathBuf, extension: &'static str },
    #[error("serving on stdio failed: {0}")]
    Serve(std::io::Error),
}

/// A path as the text the engine's commands take.
pub(crate) fn unicode(path: &Path) -> Result<&str, CliError> {
    path.to_str().ok_or_else(|| CliError::NotUnicode(path.to_owned()))
}
