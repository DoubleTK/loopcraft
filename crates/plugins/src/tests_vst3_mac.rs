//! How a macOS VST3 bundle is found, started and let go, with stand-in bundles built from
//! `fixtures/vst3_bundle.c` by the system's C compiler.

use crate::vst3::Module;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A bundle at `<dir>/<name>.vst3` whose executable is `Contents/MacOS/<executable>`, built with
/// the C `defines`, noting its calls in `<dir>/log`.
fn bundle(dir: &Path, name: &str, executable: &str, defines: &[&str]) -> std::io::Result<PathBuf> {
    let bundle = dir.join(format!("{name}.vst3"));
    let macos = bundle.join("Contents").join("MacOS");
    std::fs::create_dir_all(&macos)?;
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\
         <key>CFBundleExecutable</key><string>{executable}</string>\
         <key>CFBundlePackageType</key><string>BNDL</string></dict></plist>\n"
    );
    std::fs::write(bundle.join("Contents").join("Info.plist"), plist)?;
    let source = dir.join("vst3_bundle.c");
    std::fs::write(&source, include_str!("fixtures/vst3_bundle.c"))?;
    let log = format!("-DLOG=\"{}\"", dir.join("log").display());
    let built = Command::new("cc")
        .args(["-dynamiclib", "-o"])
        .arg(macos.join(executable))
        .arg(&source)
        .arg(log)
        .args(defines.iter().map(|d| format!("-D{d}")))
        .status()?;
    if !built.success() {
        return Err(std::io::Error::other("the stand-in bundle did not build"));
    }
    Ok(bundle)
}

/// A new empty folder for one test.
fn folder(test: &str) -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir().join(format!("loopcraft-vst3-mac-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn log(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("log")).unwrap_or_default()
}

#[test]
fn a_bundle_whose_executable_has_another_name_is_found_started_and_let_go_in_order() {
    let dir = folder("renamed").unwrap();
    let path = bundle(&dir, "Outer", "Inner", &[]).unwrap();
    let module = Module::open(&path).unwrap();
    assert_eq!(module.plugins.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Stand-in"]);
    drop(module);
    assert_eq!(log(&dir), "entry\nfactory released\nexit\n");
    // The scanner lists it too: it finds a bundle's binary the same way.
    let listed = crate::scan::look_inside(&path).unwrap();
    assert_eq!(listed.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Stand-in"]);
}

#[test]
fn a_bundle_without_a_factory_function_is_refused_before_it_starts() {
    let dir = folder("no-export").unwrap();
    let path = bundle(&dir, "Missing", "Missing", &["NO_FACTORY_EXPORT"]).unwrap();
    assert!(Module::open(&path).is_err());
    assert_eq!(log(&dir), "", "nothing of it ran");
}

#[test]
fn a_bundle_that_hands_out_no_factory_is_told_it_goes_once() {
    let dir = folder("null-factory").unwrap();
    let path = bundle(&dir, "Empty", "Empty", &["NULL_FACTORY"]).unwrap();
    let refused = Module::open(&path).err().unwrap_or_default();
    assert!(refused.contains("offers no plugins"), "{refused}");
    assert_eq!(log(&dir), "entry\nexit\n");
}

#[test]
fn a_folder_core_foundation_cannot_make_a_bundle_of_is_refused_without_a_crash() {
    let dir = folder("no-bundle").unwrap();
    // Not there at all: Core Foundation makes no bundle of it, and none is released.
    assert_eq!(crate::vst3::mac::executable(&dir.join("Gone.vst3")), None);
}
