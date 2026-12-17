//! Finder double-click / "Open With" support on macOS.
//!
//! winit does not forward the macOS "open document" request, so AppKit shows the
//! "cannot open files in the ... format" alert. We fix that without extra crates:
//! `install()` hooks `-[NSApplication setDelegate:]` (called by winit while the event loop is
//! created, i.e. before launch finishes) and adds `application:openFiles:` to whatever delegate
//! class gets installed. Opened paths are queued and picked up by the UI via `take()`.

use std::path::PathBuf;

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::{c_char, c_void, CStr};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Mutex, OnceLock};

    type Id = *mut c_void;

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Id;
        fn object_getClass(obj: Id) -> Id;
        fn class_getInstanceMethod(cls: Id, sel: Id) -> Id;
        fn method_setImplementation(m: Id, imp: Id) -> Id;
        fn class_addMethod(cls: Id, sel: Id, imp: Id, types: *const c_char) -> u8;
        fn objc_msgSend();
    }

    static PENDING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    static CTX: OnceLock<eframe::egui::Context> = OnceLock::new();
    static ORIG_SET_DELEGATE: AtomicUsize = AtomicUsize::new(0);

    unsafe fn sel(name: &'static [u8]) -> Id {
        sel_registerName(name.as_ptr() as *const c_char)
    }

    extern "C" fn open_files_impl(_this: Id, _sel: Id, app: Id, files: Id) {
        unsafe {
            let msg = objc_msgSend as unsafe extern "C" fn();
            let count: extern "C" fn(Id, Id) -> usize = std::mem::transmute(msg);
            let at: extern "C" fn(Id, Id, usize) -> Id = std::mem::transmute(msg);
            let utf8: extern "C" fn(Id, Id) -> *const c_char = std::mem::transmute(msg);
            let reply: extern "C" fn(Id, Id, isize) = std::mem::transmute(msg);
            if !files.is_null() {
                let n = count(files, sel(b"count\0"));
                for i in 0..n {
                    let s = at(files, sel(b"objectAtIndex:\0"), i);
                    if s.is_null() { continue; }
                    let c = utf8(s, sel(b"UTF8String\0"));
                    if c.is_null() { continue; }
                    let p = PathBuf::from(CStr::from_ptr(c).to_string_lossy().into_owned());
                    PENDING.lock().unwrap().push(p);
                }
            }
            // NSApplicationDelegateReplySuccess = 0
            if !app.is_null() { reply(app, sel(b"replyToOpenOrPrint:\0"), 0); }
        }
        if let Some(c) = CTX.get() { c.request_repaint(); }
    }

    extern "C" fn set_delegate(this: Id, cmd: Id, delegate: Id) {
        unsafe {
            let orig = ORIG_SET_DELEGATE.load(Ordering::SeqCst);
            if orig != 0 {
                let f: extern "C" fn(Id, Id, Id) = std::mem::transmute(orig);
                f(this, cmd, delegate);
            }
            if !delegate.is_null() {
                let cls = object_getClass(delegate);
                class_addMethod(
                    cls,
                    sel(b"application:openFiles:\0"),
                    open_files_impl as usize as Id,
                    b"v@:@@\0".as_ptr() as *const c_char,
                );
            }
        }
    }

    pub fn install() {
        unsafe {
            let cls = objc_getClass(b"NSApplication\0".as_ptr() as *const c_char);
            if cls.is_null() { return; }
            let m = class_getInstanceMethod(cls, sel(b"setDelegate:\0"));
            if m.is_null() { return; }
            let orig = method_setImplementation(m, set_delegate as usize as Id);
            ORIG_SET_DELEGATE.store(orig as usize, Ordering::SeqCst);
        }
    }

    pub fn set_ctx(ctx: &eframe::egui::Context) {
        let _ = CTX.set(ctx.clone());
    }

    pub fn take() -> Vec<PathBuf> {
        std::mem::take(&mut *PENDING.lock().unwrap())
    }
}

#[cfg(target_os = "macos")]
pub use imp::{install, set_ctx, take};

#[cfg(not(target_os = "macos"))]
pub fn install() {}
#[cfg(not(target_os = "macos"))]
pub fn set_ctx(_: &eframe::egui::Context) {}
#[cfg(not(target_os = "macos"))]
pub fn take() -> Vec<PathBuf> { vec![] }
