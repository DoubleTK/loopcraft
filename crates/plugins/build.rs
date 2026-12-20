//! Compiles the crash guard around calls into plugins and sets `cfg(guarded)`: `src/guard.c`
//! (structured exception handling) for Windows MSVC builds, `src/guard_unix.c` (signal handlers)
//! on macOS, Linux and FreeBSD. Elsewhere, or without a C compiler, plugin calls are made directly.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(guarded)");
    println!("cargo:rerun-if-changed=src/guard.c");
    println!("cargo:rerun-if-changed=src/guard_unix.c");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let windows_msvc = os == "windows" && std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc");
    let source = if windows_msvc {
        "src/guard.c"
    } else if ["macos", "linux", "freebsd"].contains(&os.as_str()) {
        "src/guard_unix.c"
    } else {
        return;
    };
    match cc::Build::new().file(source).try_compile("loopcraft_plugin_guard") {
        Ok(()) => println!("cargo::rustc-cfg=guarded"),
        Err(e) => println!("cargo:warning=no C compiler for the plugin crash guard ({e}): a plugin that crashes takes the app with it"),
    }
}
