//! The windows plugin editors show in. On Windows each editor is embedded in a window of ours,
//! owned by the app's window so that it stays in front of it; on macOS it is embedded in the
//! content view of a window of ours; elsewhere an editor shows in a window of its own when the
//! plugin can make one.
//!
//! shortcut: editors are embedded on Windows and macOS only. A plugin on Linux that can only be
//! embedded (in an X11 window) says it has no editor here; add that window when a user reports one.

use std::ffi::{CStr, c_void};

pub const API: &CStr = if cfg!(windows) {
    clap_sys::ext::gui::CLAP_WINDOW_API_WIN32
} else if cfg!(target_os = "macos") {
    clap_sys::ext::gui::CLAP_WINDOW_API_COCOA
} else {
    clap_sys::ext::gui::CLAP_WINDOW_API_X11
};

/// Whether editors are embedded in windows of ours here.
pub const EMBEDS: bool = cfg!(any(windows, target_os = "macos"));

#[cfg(windows)]
mod win32 {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{COLOR_WINDOW, HBRUSH};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AdjustWindowRectEx, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW, IDC_ARROW, LoadCursorW,
        RegisterClassW, SW_HIDE, SW_SHOWNORMAL, SWP_NOMOVE, SWP_NOZORDER, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_CLOSE,
        WNDCLASSW, WS_CAPTION, WS_EX_TOOLWINDOW, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_THICKFRAME,
    };

    /// The app's own window, which editor windows belong to.
    pub static OWNER: AtomicIsize = AtomicIsize::new(0);

    const CLASS: &[u16] = &[b'L' as u16, b'C' as u16, b'P' as u16, b'l' as u16, b'u' as u16, b'g' as u16, 0];

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe extern "system" fn proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if message == WM_CLOSE {
            // Hidden now and taken down on the next idle, after the plugin's editor in it.
            // SAFETY: the window's user data is its `closed` flag, alive as long as the window.
            unsafe {
                let closed = GetWindowLongPtrW(window, GWLP_USERDATA) as *const AtomicBool;
                if let Some(closed) = closed.as_ref() {
                    closed.store(true, Ordering::Release);
                }
                ShowWindow(window, SW_HIDE);
            }
            crate::wake();
            return 0;
        }
        // SAFETY: what Windows hands every window procedure.
        unsafe { DefWindowProcW(window, message, w, l) }
    }

    pub struct Window {
        hwnd: HWND,
        closed: Box<AtomicBool>,
        style: u32,
    }

    impl Window {
        pub fn open(title: &str, width: u32, height: u32, resizable: bool) -> Result<Window, String> {
            let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | if resizable { WS_THICKFRAME } else { 0 };
            let closed = Box::new(AtomicBool::new(false));
            // SAFETY: plain Win32 calls with arguments that outlive them; the class is registered
            // once (a second registration fails harmlessly).
            unsafe {
                let instance = GetModuleHandleW(std::ptr::null());
                let class = WNDCLASSW {
                    lpfnWndProc: Some(proc),
                    hInstance: instance,
                    lpszClassName: CLASS.as_ptr(),
                    hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                    hbrBackground: (COLOR_WINDOW + 1) as usize as HBRUSH,
                    ..std::mem::zeroed()
                };
                RegisterClassW(&class);
                let (w, h) = outer(style, width, height);
                let title = wide(title);
                let owner = OWNER.load(Ordering::Acquire) as HWND;
                let hwnd = CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    CLASS.as_ptr(),
                    title.as_ptr(),
                    style,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    w,
                    h,
                    owner,
                    std::ptr::null_mut(),
                    instance,
                    std::ptr::null(),
                );
                if hwnd.is_null() {
                    return Err("Windows would not make a window for the editor".into());
                }
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&raw const *closed) as isize);
                Ok(Window { hwnd, closed, style })
            }
        }

        pub fn handle(&self) -> *mut c_void {
            self.hwnd
        }

        pub fn show(&self) {
            // SAFETY: our own window.
            unsafe {
                ShowWindow(self.hwnd, SW_SHOWNORMAL);
                SetForegroundWindow(self.hwnd);
            }
        }

        pub fn raise(&self) {
            self.show();
        }

        /// The editor in it is now `width` × `height`.
        pub fn resize(&mut self, width: u32, height: u32) {
            let (w, h) = outer(self.style, width, height);
            // SAFETY: our own window.
            unsafe { SetWindowPos(self.hwnd, std::ptr::null_mut(), 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER) };
        }

        pub fn closed(&self) -> bool {
            self.closed.load(Ordering::Acquire)
        }

        /// shortcut: a drag of this window's edges is not passed on to the editor yet.
        pub fn user_size(&self) -> Option<(u32, u32)> {
            None
        }

        pub fn revert(&mut self) {}
    }

    impl Drop for Window {
        fn drop(&mut self) {
            // SAFETY: our own window, taken down once; its user data goes with `closed` after it.
            unsafe {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                DestroyWindow(self.hwnd);
            }
        }
    }

    /// The window's size for an editor of `width` × `height` in it.
    fn outer(style: u32, width: u32, height: u32) -> (i32, i32) {
        let mut rect = RECT { left: 0, top: 0, right: width.min(16384) as i32, bottom: height.min(16384) as i32 };
        // SAFETY: a plain calculation on our own rectangle.
        unsafe { AdjustWindowRectEx(&mut rect, style, 0, WS_EX_TOOLWINDOW) };
        (rect.right - rect.left, rect.bottom - rect.top)
    }

    /// Makes the window `handle` the size that holds an editor of `width` × `height`.
    pub fn resize_handle(handle: *mut c_void, width: u32, height: u32) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GWL_STYLE, GetWindowLongW};
        // SAFETY: a query and a resize of one of our own windows.
        unsafe {
            let style = GetWindowLongW(handle, GWL_STYLE) as u32;
            let (w, h) = outer(style, width, height);
            SetWindowPos(handle, std::ptr::null_mut(), 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER);
        }
    }

    /// The scale the app's window is shown at (1 at 96 DPI).
    pub fn scale() -> f64 {
        let owner = OWNER.load(Ordering::Acquire) as HWND;
        // SAFETY: a query on the app's window, or 0 for none.
        let dpi = if owner.is_null() { 0 } else { unsafe { GetDpiForWindow(owner) } };
        if dpi == 0 { 1.0 } else { f64::from(dpi) / 96.0 }
    }
}

#[cfg(windows)]
pub use win32::{Window, resize_handle, scale};

/// Names the app's window, which editor windows belong to (a Win32 `HWND`; nothing elsewhere).
pub fn set_owner(window: *mut c_void) {
    #[cfg(windows)]
    win32::OWNER.store(window as isize, std::sync::atomic::Ordering::Release);
    #[cfg(not(windows))]
    let _ = window;
}

#[cfg(target_os = "macos")]
mod cocoa {
    use std::cell::Cell;
    use std::ffi::c_void;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
    use objc2_app_kit::{NSBackingStoreType, NSWindow, NSWindowDelegate, NSWindowStyleMask};
    use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};

    define_class!(
        // SAFETY: NSObject has no subclassing requirements; the delegate adds no `Drop`.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "LoopcraftPluginEditorDelegate"]
        #[ivars = Arc<AtomicBool>]
        struct Delegate;

        unsafe impl NSObjectProtocol for Delegate {}

        unsafe impl NSWindowDelegate for Delegate {
            // The close button hides the window; it is taken down on the next idle, after the
            // plugin's editor in it.
            #[unsafe(method(windowShouldClose:))]
            fn window_should_close(&self, sender: &NSWindow) -> bool {
                self.ivars().store(true, Ordering::Release);
                sender.orderOut(None);
                crate::wake();
                false
            }

            // A drag of its edges: the interface is woken to pass the new size on to the editor
            // (`Window::user_size`), which it would otherwise do only at its next frame.
            #[unsafe(method(windowDidResize:))]
            fn window_did_resize(&self, _notification: &NSNotification) {
                crate::wake();
            }
        }
    );

    impl Delegate {
        fn new(mtm: MainThreadMarker, closed: Arc<AtomicBool>) -> Retained<Delegate> {
            let this = Delegate::alloc(mtm).set_ivars(closed);
            // SAFETY: NSObject's plain initialiser.
            unsafe { msg_send![super(this), init] }
        }
    }

    pub struct Window {
        window: Retained<NSWindow>,
        _delegate: Retained<Delegate>,
        closed: Arc<AtomicBool>,
        /// The size the editor in it was last given, in points.
        size: Cell<(u32, u32)>,
    }

    impl Window {
        pub fn open(title: &str, width: u32, height: u32, resizable: bool) -> Result<Window, String> {
            let mtm = MainThreadMarker::new().ok_or("plugin editors are shown from the main thread")?;
            let mut style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable;
            if resizable {
                style |= NSWindowStyleMask::Resizable;
            }
            let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(f64::from(width.min(16384)), f64::from(height.min(16384))));
            // SAFETY: a plain window of ours, on the main thread; it is not released when closed,
            // so it lives as long as `window` holds it.
            let window = unsafe {
                let window = NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), rect, style, NSBackingStoreType::Buffered, false);
                window.setReleasedWhenClosed(false);
                // In front of the app's window while the app is in front, as the editor's owner.
                window.setLevel(objc2_app_kit::NSFloatingWindowLevel);
                window
            };
            window.setHidesOnDeactivate(true);
            window.setTitle(&NSString::from_str(title));
            window.center();
            let closed = Arc::new(AtomicBool::new(false));
            let delegate = Delegate::new(mtm, closed.clone());
            window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            if window.contentView().is_none() {
                return Err("macOS would not make a window for the editor".into());
            }
            Ok(Window { window, _delegate: delegate, closed, size: Cell::new((width.min(16384), height.min(16384))) })
        }

        /// The window's content view, an `NSView`, that the editor is embedded in.
        pub fn handle(&self) -> *mut c_void {
            self.window.contentView().map_or(std::ptr::null_mut(), |view| Retained::as_ptr(&view).cast_mut().cast())
        }

        pub fn show(&self) {
            self.window.makeKeyAndOrderFront(None);
        }

        pub fn raise(&self) {
            if self.window.isMiniaturized() {
                self.window.deminiaturize(None);
            }
            self.show();
        }

        /// The editor in it is now `width` × `height`.
        pub fn resize(&mut self, width: u32, height: u32) {
            resize_window(&self.window, width, height);
            self.size.set((width.clamp(1, 16384), height.clamp(1, 16384)));
        }

        pub fn closed(&self) -> bool {
            self.closed.load(Ordering::Acquire)
        }

        /// Puts the window back to the size the editor was last given.
        pub fn revert(&mut self) {
            let (width, height) = self.size.get();
            resize_window(&self.window, width, height);
        }

        /// The size the user dragged the window to, when it is not the one the editor was given.
        pub fn user_size(&self) -> Option<(u32, u32)> {
            let frame = self.window.contentView()?.frame();
            let now = (frame.size.width.round().clamp(1.0, 16384.0) as u32, frame.size.height.round().clamp(1.0, 16384.0) as u32);
            (now != self.size.get()).then_some(now)
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            self.window.setDelegate(None);
            self.window.close();
        }
    }

    fn resize_window(window: &NSWindow, width: u32, height: u32) {
        window.setContentSize(NSSize::new(f64::from(width.clamp(1, 16384)), f64::from(height.clamp(1, 16384))));
    }

    /// Makes the window whose content view is `handle` the size that holds an editor of `width` × `height`.
    pub fn resize_handle(handle: *mut c_void, width: u32, height: u32) {
        // SAFETY: `handle` is the content view of one of our windows, alive while its editor is.
        let view = unsafe { handle.cast::<objc2_app_kit::NSView>().as_ref() };
        if let Some(window) = view.and_then(|view| view.window()) {
            resize_window(&window, width, height);
        }
    }

    /// Cocoa sizes are in points, which editors are told in too.
    pub fn scale() -> f64 {
        1.0
    }
}

#[cfg(target_os = "macos")]
pub use cocoa::{Window, resize_handle, scale};

#[cfg(not(any(windows, target_os = "macos")))]
pub struct Window;

#[cfg(not(any(windows, target_os = "macos")))]
impl Window {
    pub fn open(_title: &str, _width: u32, _height: u32, _resizable: bool) -> Result<Window, String> {
        Err("plugin editors are shown in windows of their own on this system".into())
    }
    pub fn handle(&self) -> *mut c_void {
        std::ptr::null_mut()
    }
    pub fn show(&self) {}
    pub fn raise(&self) {}
    pub fn resize(&mut self, _width: u32, _height: u32) {}
    pub fn closed(&self) -> bool {
        true
    }
    pub fn user_size(&self) -> Option<(u32, u32)> {
        None
    }
    pub fn revert(&mut self) {}
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn resize_handle(_handle: *mut c_void, _width: u32, _height: u32) {}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn scale() -> f64 {
    1.0
}
