//! The built `loopcraft-cli`, run as a process of its own: what it leaves on disk and where it prints.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SHEET: &str = r#"{"bpm":240,"beats_per_bar":4,"shots":[{"name":"a","bars":1}]}"#;
const BEAT: &str = r#"{"id":"channel.add","params":{"kind":"drum-machine"}}"#;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("loopcraft-cli-it-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs the CLI in `dir`.
fn cli(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_loopcraft-cli")).current_dir(dir).args(args).output().unwrap()
}

fn succeeds(dir: &Path, args: &[&str]) -> Output {
    let out = cli(dir, args);
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    out
}

fn is_wav(path: &Path) -> bool {
    std::fs::read(path).unwrap().starts_with(b"RIFF")
}

/// (A new process stages its first render at `<out>.0.tmp`.)
#[test]
fn a_bounce_leaves_files_at_its_staging_names_alone() {
    let dir = folder("staging");
    // The input itself, with a link to another file at the name tried next.
    std::fs::write(dir.join("cue.wav.0.tmp"), SHEET).unwrap();
    std::fs::write(dir.join("named.json"), SHEET).unwrap();
    std::fs::hard_link(dir.join("named.json"), dir.join("cue.wav.1.tmp")).unwrap();
    succeeds(&dir, &["score", "cue.wav.0.tmp", "--bounce", "cue.wav"]);
    assert!(is_wav(&dir.join("cue.wav")));
    for kept in ["cue.wav.0.tmp", "cue.wav.1.tmp", "named.json"] {
        assert_eq!(std::fs::read_to_string(dir.join(kept)).unwrap(), SHEET, "{kept}");
    }
    assert!(!dir.join("cue.wav.2.tmp").exists(), "the staging file is gone");
    // A file that a step of the script makes, after everything was checked.
    let save = r#"{"id":"file.saveAs","params":{"path":"b.wav.0.tmp"}}"#;
    std::fs::write(dir.join("b.jsonl"), format!("{BEAT}\n{save}\n")).unwrap();
    succeeds(&dir, &["script", "b.jsonl", "--bounce", "b.wav"]);
    assert!(is_wav(&dir.join("b.wav")));
    assert!(!is_wav(&dir.join("b.wav.0.tmp")), "the project the script saved is still there");
    // Another output.
    succeeds(&dir, &["score", "named.json", "--emit", "c.wav.0.tmp", "--bounce", "c.wav"]);
    assert!(is_wav(&dir.join("c.wav")));
    assert!(std::fs::read_to_string(dir.join("c.wav.0.tmp")).unwrap().contains("transport.tempo"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_output_that_links_to_another_output_is_refused_before_either_exists() {
    let dir = folder("links");
    std::fs::write(dir.join("a.jsonl"), BEAT).unwrap();
    #[cfg(unix)]
    let link = |to: &str, at: &str| std::os::unix::fs::symlink(to, dir.join(at));
    #[cfg(windows)]
    let link = |to: &str, at: &str| std::os::windows::fs::symlink_file(to, dir.join(at));
    // (Windows lets only some accounts make symbolic links.)
    let made = link("song.wav", "song.loopproj");
    if cfg!(not(windows)) || made.is_ok() {
        made.unwrap();
        link("song.loopproj", "twice.loopproj").unwrap();
        link("round.loopproj", "round.loopproj").unwrap();
        for save in ["song.loopproj", "twice.loopproj"] {
            let out = cli(&dir, &["script", "a.jsonl", "--bounce", "song.wav", "--save", save]);
            assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("same file"), "{save}: {out:?}");
            assert!(!dir.join("song.wav").exists(), "{save}: nothing was written");
        }
        // A link to itself is an error, not a hang.
        assert!(!cli(&dir, &["script", "a.jsonl", "--save", "round.loopproj", "--bounce", "round.loopproj"]).status.success());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_save_without_a_usable_path_leaves_the_opened_project_alone() {
    let dir = folder("save-as");
    std::fs::write(dir.join("make.jsonl"), BEAT).unwrap();
    succeeds(&dir, &["script", "make.jsonl", "--save", "song.loopproj"]);
    let before = std::fs::read(dir.join("song.loopproj")).unwrap();
    for save in [
        r#"{"id":"file.saveAs"}"#,
        r#"{"id":"file.saveAs","params":{"path":null}}"#,
        r#"{"id":"file.saveAs","params":{"path":""}}"#,
        r#"{"id":"file.save","params":{"path":7}}"#,
    ] {
        std::fs::write(dir.join("edit.jsonl"), format!("{BEAT}\n{save}\n")).unwrap();
        let out = cli(&dir, &["script", "edit.jsonl", "--project", "song.loopproj"]);
        assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("'path' is required"), "{save}: {out:?}");
        assert!(std::fs::read(dir.join("song.loopproj")).unwrap() == before, "{save}: the project changed");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn script_reports_what_a_project_is_missing_on_stderr() {
    let dir = folder("warnings");
    let add = r#"{"id":"channel.add","params":{"kind":"sampler","sample":"gone.wav"}}"#;
    std::fs::write(dir.join("make.jsonl"), add).unwrap();
    std::fs::write(dir.join("beat.jsonl"), BEAT).unwrap();
    succeeds(&dir, &["script", "make.jsonl", "--save", "song.loopproj"]);
    let out = succeeds(&dir, &["script", "beat.jsonl", "--project", "song.loopproj", "--bounce", "song.wav"]);
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(stderr.lines().any(|line| line.starts_with("warning: ") && line.contains("gone.wav")), "stderr: {stderr}");
    assert!(!stdout.contains("warning: "), "stdout: {stdout}");
    std::fs::remove_dir_all(dir).unwrap();
}
