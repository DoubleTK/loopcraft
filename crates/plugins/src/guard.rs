//! Crash containment: every call into a plugin's code goes through [`call`]. A fault inside it
//! comes back as `Err(code)`, and the copy it happened in is stopped: it plays silence (an
//! instrument) or passes its sound through (an effect) from then on, and is never called again.
//! On Windows MSVC builds a fault is an access violation or an exception the plugin raised and did
//! not handle (structured exception handling, `guard.c`); on macOS, Linux and FreeBSD it is one of
//! the signals a fault raises (`guard_unix.c`), and the code is the signal's number. Elsewhere the
//! calls are made directly.
//! What no guard contains: faults the system ends a process for at once (heap corruption, a stack
//! overflow, `abort`) and crashes on threads a plugin started itself.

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
