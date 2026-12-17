//! The desktop app talks to the system clipboard: eframe's `clipboard` feature (off with the
//! workspace's `default-features = false` since eframe 0.37) is on, so egui-winit copies to and
//! pastes from other apps instead of keeping a clipboard of its own.

use std::process::Command;

#[test]
fn the_window_uses_the_system_clipboard() {
    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let host = String::from_utf8(Command::new("rustc").arg("-vV").output().unwrap().stdout).unwrap();
    let host = host.lines().find_map(|line| line.strip_prefix("host: ")).unwrap().to_string();
    let out =
        Command::new(cargo).args(["metadata", "--format-version", "1", "--locked", "--filter-platform", &host, "--manifest-path", manifest]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let metadata: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let packages = metadata["packages"].as_array().unwrap();
    let name_of = |id: &serde_json::Value| packages.iter().find(|p| p["id"] == *id).and_then(|p| p["name"].as_str()).unwrap_or_default().to_string();
    let nodes = metadata["resolve"]["nodes"].as_array().unwrap();
    let winit = nodes.iter().find(|node| name_of(&node["id"]) == "egui-winit").expect("egui-winit is in the desktop build");
    let features: Vec<&str> = winit["features"].as_array().unwrap().iter().filter_map(|f| f.as_str()).collect();
    assert!(features.contains(&"clipboard"), "egui-winit is built without the system clipboard: {features:?}");
}
