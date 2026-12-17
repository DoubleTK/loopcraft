//! Integration tests, built as one test binary: each file is a module. They call `run` in-process,
//! except where a test needs the real binary (a protocol on stdio).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod cli;
mod man_and_completions;
mod protocol;
mod script;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// What `run` returned and wrote.
pub struct Outcome {
    pub code: i32,
    pub out: String,
    pub err: String,
}

pub fn invoke<I, T>(args: I) -> Outcome
where
    I: IntoIterator<Item = T>,
    T: Into<OsString>,
{
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = loopcraft_cli::run(args, &mut out, &mut err);
    Outcome { code, out: String::from_utf8_lossy(&out).into_owned(), err: String::from_utf8_lossy(&err).into_owned() }
}

/// A new, empty folder for one test.
pub fn workdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("loopcraft-cli-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A project file with a tempo of 90 in it.
pub fn project(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    let made = invoke([OsString::from("run"), "-c".into(), r#"transport.tempo {"bpm": 90}"#.into(), "--save".into(), path.clone().into()]);
    assert_eq!(made.code, 0, "{}", made.err);
    path
}

/// A 16-bit mono WAV file of a few samples.
pub fn wav(path: &Path) {
    let samples: Vec<u8> = (0..64i16).flat_map(|i| (i * 100).to_le_bytes()).collect();
    let mut bytes = Vec::new();
    bytes.extend(b"RIFF");
    bytes.extend((36 + samples.len() as u32).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(8000u32.to_le_bytes());
    bytes.extend(16000u32.to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend((samples.len() as u32).to_le_bytes());
    bytes.extend(samples);
    std::fs::write(path, bytes).unwrap();
}
