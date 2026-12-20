//! Crash containment: every call into a plugin's code goes through [`call`]. A fault inside it
//! comes back as `Err(code)`, and the copy it happened in is stopped: it plays silence (an
//! instrument) or passes its sound through (an effect) from then on, and is never called again.
//! On Windows MSVC builds a fault is an access violation or an exception the plugin raised and did
//! not handle (structured exception handling, `guard.c`); on macOS, Linux and FreeBSD it is one of
//! the signals a fault raises (`guard_unix.c`), and the code is the signal's number. Elsewhere the
//! calls are made directly.
//! What no guard contains: faults the system ends a process for at once (heap corruption, a stack
//! overflow, `abort`) and crashes on threads a plugin started itself.
//!
//! On macOS, Linux and FreeBSD a fault jumps straight back to [`call`] (`siglongjmp`), past
//! whatever was running inside it, without anything there being cleaned up. Rust allows that only
//! over frames with nothing to clean up, so a closure handed to [`call`] holds nothing that needs
//! dropping while plugin code runs: it borrows what it needs (references, raw pointers, plain
//! values), makes the call and hands back plain values, and anything owned (a `String`, a `Vec`, a
//! `ComPtr`) is made only once the plugin has returned, or outside the closure. A loop over a
//! plugin's answers makes each answer its own guarded call. [`load`] loads a library that way.

#[cfg(guarded)]
unsafe extern "C" {
    fn loopcraft_guarded(body: unsafe extern "C-unwind" fn(*mut std::ffi::c_void), context: *mut std::ffi::c_void) -> u32;
}

/// Runs `f`, which calls into a plugin, under the guard: the fault's exception code when it crashed.
pub fn call<R, F: FnOnce() -> R>(f: F) -> Result<R, u32> {
    #[cfg(guarded)]
    {
        struct Frame<F, R> {
            f: Option<F>,
            out: Option<R>,
        }
        unsafe extern "C-unwind" fn body<F: FnOnce() -> R, R>(context: *mut std::ffi::c_void) {
            // SAFETY: `context` is the `Frame` below, alive for the whole guarded call.
            let frame = unsafe { &mut *context.cast::<Frame<F, R>>() };
            if let Some(f) = frame.f.take() {
                frame.out = Some(f());
            }
        }
        let mut frame = Frame { f: Some(f), out: None };
        // SAFETY: `body` only touches `frame`, which outlives the call.
        let code = unsafe { loopcraft_guarded(body::<F, R>, (&mut frame as *mut Frame<F, R>).cast()) };
        match frame.out {
            Some(out) if code == 0 => Ok(out),
            _ => Err(code.max(1)),
        }
    }
    #[cfg(not(guarded))]
    Ok(f())
}

/// Loads the library at `path`, which runs its initialisers, under the guard: the crash code when
/// it crashed, else whether it loaded. A library that crashed loading stays loaded, as the crash
/// left it.
pub fn load(path: &std::path::Path) -> Result<Result<libloading::Library, String>, u32> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        // Made before the guarded call, which only borrows it.
        let Ok(name) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
            return Ok(Err(format!("{}: a path with a nul in it", path.display())));
        };
        // SAFETY: loading the library runs its initialisers, which is what loading it means; the
        // flags are libloading's own for `Library::new`.
        let handle = call(|| unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) })?;
        if handle.is_null() {
            // SAFETY: the system's text for the failure just now, when it has one.
            let why = unsafe {
                let why = libc::dlerror();
                if why.is_null() { String::from("it did not load") } else { std::ffi::CStr::from_ptr(why).to_string_lossy().into_owned() }
            };
            return Ok(Err(why));
        }
        // SAFETY: a handle `dlopen` just handed us, closed once as the library drops.
        Ok(Ok(unsafe { libloading::os::unix::Library::from_raw(handle) }.into()))
    }
    #[cfg(not(unix))]
    {
        // SAFETY: as above. Elsewhere libloading loads it under the guard, as before: the jump this
        // module's rule is for is the Unix guard's.
        call(|| unsafe { libloading::Library::new(path) }.map_err(|e| e.to_string()))
    }
}

/// What a crash code means, for the message that says a plugin was stopped.
pub fn describe(code: u32) -> String {
    #[cfg(unix)]
    {
        let what = match i32::try_from(code) {
            Ok(libc::SIGSEGV | libc::SIGBUS) => Some("an access violation"),
            Ok(libc::SIGFPE) => Some("a division by zero"),
            Ok(libc::SIGILL) => Some("an illegal instruction"),
            _ => None,
        };
        if let Some(what) = what {
            return format!("{what} (signal {code})");
        }
    }
    let what = match code {
        0xC000_0005 => "an access violation",
        0xC000_0094 | 0xC000_008E => "a division by zero",
        0xC000_001D => "an illegal instruction",
        0xC000_00FD => "a stack overflow",
        0xE06D_7363 => "a C++ exception it did not catch",
        _ => "a crash",
    };
    format!("{what} (code {code:#010X})")
}
