//! Drag files out of the file list into Finder, the Trash, other apps (macOS).
//!
//! winit has no API for starting a native drag, so this talks to AppKit through the Objective-C
//! runtime: it builds NSDraggingItems (file URL + the file's real Finder icon) and calls
//! -[NSView beginDraggingSessionWithItems:event:source:] on the window's content view. A tiny
//! NSObject subclass created at runtime acts as the dragging source (allowed operations + "drag ended").

use std::path::PathBuf;

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::{c_char, c_void, CString};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::OnceLock;

    type Id = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSPoint { x: f64, y: f64 }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSSize { w: f64, h: f64 }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSRect { origin: NSPoint, size: NSSize }

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Id;
        fn objc_allocateClassPair(superclass: Id, name: *const c_char, extra: usize) -> Id;
        fn objc_registerClassPair(cls: Id);
        fn class_addMethod(cls: Id, sel: Id, imp: Id, types: *const c_char) -> u8;
        fn objc_msgSend();
    }

    /// Reinterprets objc_msgSend as a function with the given signature.
    macro_rules! send {
        ($t:ty) => {
            std::mem::transmute::<unsafe extern "C" fn(), $t>(objc_msgSend as unsafe extern "C" fn())
        };
    }

    unsafe fn cls(n: &'static [u8]) -> Id { objc_getClass(n.as_ptr() as *const c_char) }
    unsafe fn sel(n: &'static [u8]) -> Id { sel_registerName(n.as_ptr() as *const c_char) }

    unsafe fn nsstr(s: &str) -> Id {
        let Ok(c) = CString::new(s) else { return std::ptr::null_mut() };
        let f: extern "C" fn(Id, Id, *const c_char) -> Id = send!(extern "C" fn(Id, Id, *const c_char) -> Id);
        f(cls(b"NSString\0"), sel(b"stringWithUTF8String:\0"), c.as_ptr())
    }

    static ENDED: AtomicBool = AtomicBool::new(false);
    static LAST_OP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    static DRAGGED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    /// names in the Trash when the drag started (fetched in the background)
    static TRASH_SNAPSHOT: std::sync::Mutex<Option<Vec<String>>> = std::sync::Mutex::new(None);
    static CTX: OnceLock<eframe::egui::Context> = OnceLock::new();
    static SOURCE: OnceLock<usize> = OnceLock::new();

    // Allowed drop operations: Copy, Move and Delete (what the Trash uses), like a drag out of a Finder window.
    // The destination picks one from the modifier keys (Option = copy, Command = move).
    extern "C" fn op_mask(_this: Id, _sel: Id, _session: Id, _context: isize) -> u64 { 1 | 16 | 32 }

    extern "C" fn session_ended(_this: Id, _sel: Id, _session: Id, _at: NSPoint, op: u64) {
        LAST_OP.store(op, Ordering::SeqCst);
        ENDED.store(true, Ordering::SeqCst);
        if let Some(c) = CTX.get() { c.request_repaint(); }
    }

    unsafe fn source() -> Id {
        *SOURCE.get_or_init(|| unsafe {
            let c = objc_allocateClassPair(cls(b"NSObject\0"), b"WinRARDragSource\0".as_ptr() as *const c_char, 0);
            if c.is_null() { return 0usize; }
            class_addMethod(c, sel(b"draggingSession:sourceOperationMaskForDraggingContext:\0"),
                op_mask as usize as Id, b"Q@:@q\0".as_ptr() as *const c_char);
            class_addMethod(c, sel(b"draggingSession:endedAtPoint:operation:\0"),
                session_ended as usize as Id, b"v@:@{CGPoint=dd}Q\0".as_ptr() as *const c_char);
            objc_registerClassPair(c);
            let alloc: extern "C" fn(Id, Id) -> Id = send!(extern "C" fn(Id, Id) -> Id);
            let obj = alloc(c, sel(b"alloc\0"));
            let init: extern "C" fn(Id, Id) -> Id = send!(extern "C" fn(Id, Id) -> Id);
            init(obj, sel(b"init\0")) as usize
        }) as Id
    }

    pub fn set_ctx(ctx: &eframe::egui::Context) { let _ = CTX.set(ctx.clone()); }

    /// After a drag: Some((drop operation, dragged paths)).
    pub fn take_ended() -> Option<(u64, Vec<PathBuf>)> {
        if ENDED.swap(false, Ordering::SeqCst) {
            Some((LAST_OP.load(Ordering::SeqCst), std::mem::take(&mut *DRAGGED.lock().unwrap())))
        } else {
            None
        }
    }

    /// Names of the items in the Trash (via Finder; macOS asks once for permission to control Finder).
    fn trash_names() -> Option<Vec<String>> {
        let out = std::process::Command::new("osascript")
            .args(["-e", "tell application \"Finder\"", "-e", "set out to \"\"",
                   "-e", "repeat with i in (get name of every item of trash)", "-e", "set out to out & i & linefeed",
                   "-e", "end repeat", "-e", "return out", "-e", "end tell"])
            .output().ok()?;
        if !out.status.success() { return None; }
        Some(String::from_utf8_lossy(&out.stdout).lines().map(|l| l.to_string()).filter(|l| !l.is_empty()).collect())
    }

    /// Dropping on the Trash makes the Dock put a COPY there and leave the original. When a new item with the
    /// dragged file's name appears in the Trash, the original is removed, so the drop behaves like a move.
    pub fn trash_cleanup(paths: Vec<PathBuf>) {
        if paths.is_empty() { return; }
        std::thread::spawn(move || {
            let Some(before) = TRASH_SNAPSHOT.lock().unwrap().take() else { return };
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            let mut pending = paths;
            let mut removed_any = false;
            while !pending.is_empty() && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(700));
                let Some(now) = trash_names() else { break };
                let fresh: Vec<&String> = now.iter().filter(|n| !before.contains(n)).collect();
                if fresh.is_empty() { continue; }
                pending.retain(|p| {
                    if !p.exists() { return false; } // already moved by the system
                    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    let stem = p.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
                    let hit = fresh.iter().any(|n| **n == name || (n.starts_with(&format!("{stem} ")) && n.ends_with(&ext)));
                    if hit {
                        let _ = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
                        removed_any = true;
                        false
                    } else { true }
                });
            }
            if removed_any {
                ENDED.store(true, Ordering::SeqCst); // makes the file list refresh
                if let Some(c) = CTX.get() { c.request_repaint(); }
            }
        });
    }

    /// Puts the files on the general pasteboard as file URLs, so Finder can paste them (Cmd+V).
    pub fn copy_files(paths: &[PathBuf]) -> bool {
        if paths.is_empty() { return false; }
        unsafe {
            let get: extern "C" fn(Id, Id) -> Id = send!(extern "C" fn(Id, Id) -> Id);
            let pb = get(cls(b"NSPasteboard\0"), sel(b"generalPasteboard\0"));
            if pb.is_null() { return false; }
            let url_f: extern "C" fn(Id, Id, Id) -> Id = send!(extern "C" fn(Id, Id, Id) -> Id);
            let mut urls: Vec<Id> = vec![];
            for p in paths {
                let Some(s) = p.to_str() else { continue };
                let ns = nsstr(s);
                if ns.is_null() { continue; }
                urls.push(url_f(cls(b"NSURL\0"), sel(b"fileURLWithPath:\0"), ns));
            }
            if urls.is_empty() { return false; }
            let arr_f: extern "C" fn(Id, Id, *const Id, usize) -> Id = send!(extern "C" fn(Id, Id, *const Id, usize) -> Id);
            let arr = arr_f(cls(b"NSArray\0"), sel(b"arrayWithObjects:count:\0"), urls.as_ptr(), urls.len());
            let clear: extern "C" fn(Id, Id) -> isize = send!(extern "C" fn(Id, Id) -> isize);
            clear(pb, sel(b"clearContents\0"));
            let write: extern "C" fn(Id, Id, Id) -> u8 = send!(extern "C" fn(Id, Id, Id) -> u8);
            write(pb, sel(b"writeObjects:\0"), arr) != 0
        }
    }

    /// Starts a drag of `paths`. (x, y_from_top) = pointer position in the window, `view_h` = window content height (points).
    pub fn begin(paths: &[PathBuf], x: f64, y_from_top: f64, view_h: f64) -> bool {
        if paths.is_empty() { return false; }
        unsafe {
            let src = source();
            if src.is_null() { return false; }
            let get: extern "C" fn(Id, Id) -> Id = send!(extern "C" fn(Id, Id) -> Id);
            let app = get(cls(b"NSApplication\0"), sel(b"sharedApplication\0"));
            let mut win = get(app, sel(b"keyWindow\0"));
            if win.is_null() { win = get(app, sel(b"mainWindow\0")); }
            if win.is_null() { return false; }
            let view = get(win, sel(b"contentView\0"));
            if view.is_null() { return false; }

            let win_num_f: extern "C" fn(Id, Id) -> isize = send!(extern "C" fn(Id, Id) -> isize);
            let win_num = win_num_f(win, sel(b"windowNumber\0"));
            let pinfo = get(cls(b"NSProcessInfo\0"), sel(b"processInfo\0"));
            let uptime: extern "C" fn(Id, Id) -> f64 = send!(extern "C" fn(Id, Id) -> f64);
            let ts = uptime(pinfo, sel(b"systemUptime\0"));

            // A real drag needs a mouse event: build a "left mouse dragged" event at the pointer position.
            let loc = NSPoint { x, y: view_h - y_from_top };
            let mk_event: extern "C" fn(Id, Id, u64, NSPoint, u64, f64, isize, Id, isize, isize, f32) -> Id =
                send!(extern "C" fn(Id, Id, u64, NSPoint, u64, f64, isize, Id, isize, isize, f32) -> Id);
            let ev = mk_event(
                cls(b"NSEvent\0"),
                sel(b"mouseEventWithType:location:modifierFlags:timestamp:windowNumber:context:eventNumber:clickCount:pressure:\0"),
                6, loc, 0, ts, win_num, std::ptr::null_mut(), 0, 1, 1.0,
            );
            if ev.is_null() { return false; }

            let ws = get(cls(b"NSWorkspace\0"), sel(b"sharedWorkspace\0"));
            let url_f: extern "C" fn(Id, Id, Id) -> Id = send!(extern "C" fn(Id, Id, Id) -> Id);
            let init_item: extern "C" fn(Id, Id, Id) -> Id = send!(extern "C" fn(Id, Id, Id) -> Id);
            let icon_f: extern "C" fn(Id, Id, Id) -> Id = send!(extern "C" fn(Id, Id, Id) -> Id);
            let set_frame: extern "C" fn(Id, Id, NSRect, Id) = send!(extern "C" fn(Id, Id, NSRect, Id));

            let mut items: Vec<Id> = vec![];
            for (n, p) in paths.iter().enumerate() {
                let Some(s) = p.to_str() else { continue };
                let ns = nsstr(s);
                if ns.is_null() { continue; }
                let url = url_f(cls(b"NSURL\0"), sel(b"fileURLWithPath:\0"), ns);
                let item = get(cls(b"NSDraggingItem\0"), sel(b"alloc\0"));
                let item = init_item(item, sel(b"initWithPasteboardWriter:\0"), url);
                if item.is_null() { continue; }
                let icon = icon_f(ws, sel(b"iconForFile:\0"), ns); // the file's own Finder icon
                let off = (n.min(5) as f64) * 6.0;
                let frame = NSRect {
                    origin: NSPoint { x: loc.x - 16.0 + off, y: loc.y - 16.0 - off },
                    size: NSSize { w: 32.0, h: 32.0 },
                };
                set_frame(item, sel(b"setDraggingFrame:contents:\0"), frame, icon);
                items.push(item);
            }
            if items.is_empty() { return false; }

            let arr_f: extern "C" fn(Id, Id, *const Id, usize) -> Id = send!(extern "C" fn(Id, Id, *const Id, usize) -> Id);
            let arr = arr_f(cls(b"NSArray\0"), sel(b"arrayWithObjects:count:\0"), items.as_ptr(), items.len());
            let begin_f: extern "C" fn(Id, Id, Id, Id, Id) -> Id = send!(extern "C" fn(Id, Id, Id, Id, Id) -> Id);
            let session = begin_f(view, sel(b"beginDraggingSessionWithItems:event:source:\0"), arr, ev, src);
            if session.is_null() { return false; }
            *DRAGGED.lock().unwrap() = paths.to_vec();
            *TRASH_SNAPSHOT.lock().unwrap() = None;
            std::thread::spawn(|| { *TRASH_SNAPSHOT.lock().unwrap() = trash_names(); });
            true
        }
    }
}

#[cfg(target_os = "macos")]
pub use imp::{begin, copy_files, set_ctx, take_ended, trash_cleanup};

#[cfg(not(target_os = "macos"))]
pub fn begin(_: &[PathBuf], _: f64, _: f64, _: f64) -> bool { false }
#[cfg(not(target_os = "macos"))]
pub fn copy_files(_: &[PathBuf]) -> bool { false }
#[cfg(not(target_os = "macos"))]
pub fn set_ctx(_: &eframe::egui::Context) {}
#[cfg(not(target_os = "macos"))]
pub fn take_ended() -> Option<(u64, Vec<PathBuf>)> { None }
#[cfg(not(target_os = "macos"))]
pub fn trash_cleanup(_: Vec<PathBuf>) {}
