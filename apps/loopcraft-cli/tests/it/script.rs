//! `script` and `score`: what they refuse, what they leave on disk and where they print. They run
//! the real binary where the folder it runs in, or the first staging name of a process, matters.

use std::path::Path;
use std::process::{Command, Output};

use crate::cli::usage_error;
use crate::workdir;

const SHEET: &str = r#"{"bpm":240,"beats_per_bar":4,"shots":[{"name":"a","bars":1}]}"#;
const BEAT: &str = r#"{"id":"channel.add","params":{"kind":"drum-machine"}}"#;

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
    let dir = workdir("staging");
    // The input itself, with a link to another file at the name tried next.
    std::fs::write(dir.join("cue.wav.0.tmp"), SHEET).unwrap();
    std::fs::write(dir.join("named.json"), SHEET).unwrap();
    std::fs::hard_link(dir.join("named.json"), dir.join("cue.wav.1.tmp")).unwrap();
    succeeds(&dir, &["score", "--from-tempo", "cue.wav.0.tmp", "--bounce", "cue.wav"]);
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
    succeeds(&dir, &["score", "--from-tempo", "named.json", "--emit", "c.wav.0.tmp", "--bounce", "c.wav"]);
    assert!(is_wav(&dir.join("c.wav")));
    assert!(std::fs::read_to_string(dir.join("c.wav.0.tmp")).unwrap().contains("transport.tempo"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_output_that_links_to_another_output_is_refused_before_either_exists() {
    let dir = workdir("links");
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
            assert!(out.status.code() == Some(2) && String::from_utf8_lossy(&out.stderr).contains("would replace"), "{save}: {out:?}");
            assert!(!dir.join("song.wav").exists(), "{save}: nothing was written");
        }
        // A link to itself is an error, not a hang.
        assert!(!cli(&dir, &["script", "a.jsonl", "--save", "round.loopproj", "--bounce", "round.loopproj"]).status.success());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_save_without_a_usable_path_leaves_the_opened_project_alone() {
    let dir = workdir("save-as");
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
    let dir = workdir("warnings");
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

#[test]
fn outputs_never_replace_inputs_or_each_other() {
    let dir = workdir("outputs");
    let at = |name: &str| dir.join(name).to_str().unwrap().to_string();
    let (sheet, project) = (at("s.tempo.json"), at("song.loopproj"));
    std::fs::write(&sheet, SHEET).unwrap();
    std::fs::write(&project, "{}").unwrap();
    std::fs::hard_link(&sheet, at("link.jsonl")).unwrap();
    for args in [
        ["score", "--from-tempo", &sheet, "--emit", &sheet].to_vec(),
        // A hard link is another name of the same file.
        ["score", "--from-tempo", &sheet, "--emit", &at("link.jsonl")].to_vec(),
        ["score", "--from-tempo", &sheet, "--bounce", &at("o.wav"), "--save", &at("o.wav")].to_vec(),
        ["score", "--from-tempo", &sheet, "--bounce", &at("o.wav"), "--emit", &at("o.wav")].to_vec(),
        ["script", &at("x.jsonl"), "--save", &at("x.jsonl")].to_vec(),
        // `file.save` adds the extension.
        ["script", &at("x.jsonl"), "--project", &project, "--save", &at("song")].to_vec(),
    ] {
        let message = usage_error(&args);
        assert!(message.contains("would replace"), "{args:?}: {message}");
    }
    assert_eq!(std::fs::read_to_string(&sheet).unwrap(), SHEET);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3, "nothing was written");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn options_are_checked_before_running() {
    for (args, expect) in [
        (&["script", "x.jsonl", "--bounce", "--save"][..], "a value is required"),
        (&["script", "x.jsonl", "--save"], "a value is required"),
        (&["script", "x.jsonl", "--save", "folder/"], "--save needs"),
        (&["script", "x.jsonl", "--emit", "e.jsonl"], "--emit"),
        (&["script", "x.jsonl", "--bounce", "o.aiff"], ".flac"),
        (&["script", "x.jsonl", "--bounce", "o.wav", "--tail", "61"], "--tail"),
        (&["script", "x.jsonl", "--rate", "44100"], "--bounce"),
        (&["script", "a.jsonl", "b.jsonl"], "b.jsonl"),
        (&["score"], "--from-tempo"),
        (&["score", "--from-tempo", "s.json", "--root", "200"], "--root"),
    ] {
        let message = usage_error(args);
        assert!(message.contains(expect), "{args:?}: {message}");
    }
}
