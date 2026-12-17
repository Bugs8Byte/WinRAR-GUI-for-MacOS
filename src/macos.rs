//! macOS-only helpers: default-app association (LaunchServices), Finder Quick Actions,
//! Dock progress badge and the Recent Items list. All of them are no-ops on other systems.

use std::path::{Path, PathBuf};

pub const BUNDLE_ID: &str = "com.example.winrar-rs";

/// True when the running binary lives inside a `.app` bundle (only then macOS can register it as a handler).
pub fn is_bundled() -> bool {
    bundle_path().is_some()
}

pub fn bundle_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let app = exe.parent()?.parent()?.parent()?.to_path_buf(); // X.app/Contents/MacOS/exe -> X.app
    if app.extension().map_or(false, |e| e == "app") && app.join("Contents/Info.plist").is_file() { Some(app) } else { None }
}

/// Apps that own a type when nothing else was recorded (used when the user unchecks an association).
pub fn fallback_handler(uti: &str) -> Option<&'static str> {
    match uti {
        "public.zip-archive" | "public.tar-archive" | "org.gnu.gnu-zip-archive" | "public.bzip2-archive" | "org.tukaani.xz-archive" => Some("com.apple.archiveutility"),
        "public.iso-image" => Some("com.apple.DiskImageMounter"),
        _ => None,
    }
}

/// (extension, UTI) pairs offered in Settings > Integration (all are declared in the app's Info.plist).
pub const ASSOCIATIONS: &[(&str, &str)] = &[
    ("RAR", "com.rarlab.rar-archive"),
    ("ZIP", "public.zip-archive"),
    ("7Z", "org.7-zip.7-zip-archive"),
    ("TAR", "public.tar-archive"),
    ("GZ", "org.gnu.gnu-zip-archive"),
    ("BZ2", "public.bzip2-archive"),
    ("XZ", "org.tukaani.xz-archive"),
    ("ISO", "public.iso-image"),
];

/// Finder Quick Actions: (menu title, app flag, only for archives)
pub const QUICK_ACTIONS: &[(&str, &str, bool)] = &[
    ("WinRAR - Add to archive...", "--add", false),
    ("WinRAR - Add to archive.rar", "--add-named", false),
    ("WinRAR - Extract files...", "--extract", true),
    ("WinRAR - Extract Here", "--extract-here", true),
    ("WinRAR - Extract to folder", "--extract-to", true),
];

fn services_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join("Library/Services")
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn uuid() -> String {
    std::process::Command::new("/usr/bin/uuidgen").output().ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "00000000-0000-0000-0000-000000000000".into())
}

fn write_quick_action(app_exe: &Path, title: &str, flag: &str, archives_only: bool) -> std::io::Result<()> {
    let dir = services_dir().join(format!("{title}.workflow")).join("Contents");
    std::fs::create_dir_all(&dir)?;
    let types = if archives_only {
        "<string>com.rarlab.rar-archive</string><string>public.zip-archive</string><string>org.7-zip.7-zip-archive</string><string>public.tar-archive</string><string>org.gnu.gnu-zip-archive</string><string>org.gnu.gnu-zip-tar-archive</string><string>public.bzip2-archive</string><string>org.tukaani.xz-archive</string>"
    } else {
        "<string>public.item</string>"
    };
    let info = format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>NSServices</key>
  <array>
    <dict>
      <key>NSMenuItem</key><dict><key>default</key><string>{title}</string></dict>
      <key>NSMessage</key><string>runWorkflowAsService</string>
      <key>NSRequiredContext</key><dict><key>NSApplicationIdentifier</key><string>com.apple.finder</string></dict>
      <key>NSSendFileTypes</key><array>{types}</array>
    </dict>
  </array>
</dict>
</plist>
"#);
    std::fs::write(dir.join("Info.plist"), info)?;
    let cmd = xml_escape(&format!("\"{}\" {flag} \"$@\" >/dev/null 2>&1 &", app_exe.display()));
    let wflow = format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>AMApplicationBuild</key><string>523</string>
  <key>AMApplicationVersion</key><string>2.10</string>
  <key>AMDocumentVersion</key><string>2</string>
  <key>actions</key>
  <array>
    <dict>
      <key>action</key>
      <dict>
        <key>AMAccepts</key>
        <dict>
          <key>Container</key><string>List</string>
          <key>Optional</key><true/>
          <key>Types</key><array><string>com.apple.cocoa.string</string></array>
        </dict>
        <key>AMActionVersion</key><string>2.0.3</string>
        <key>AMApplication</key><array><string>Automator</string></array>
        <key>AMParameterProperties</key>
        <dict>
          <key>COMMAND_STRING</key><dict/>
          <key>CheckedForUserDefaultShell</key><dict/>
          <key>inputMethod</key><dict/>
          <key>shell</key><dict/>
          <key>source</key><dict/>
        </dict>
        <key>AMProvides</key>
        <dict>
          <key>Container</key><string>List</string>
          <key>Types</key><array><string>com.apple.cocoa.string</string></array>
        </dict>
        <key>ActionBundlePath</key><string>/System/Library/Automator/Run Shell Script.action</string>
        <key>ActionName</key><string>Run Shell Script</string>
        <key>ActionParameters</key>
        <dict>
          <key>COMMAND_STRING</key><string>{cmd}</string>
          <key>CheckedForUserDefaultShell</key><true/>
          <key>inputMethod</key><integer>1</integer>
          <key>shell</key><string>/bin/zsh</string>
          <key>source</key><string></string>
        </dict>
        <key>BundleIdentifier</key><string>com.apple.RunShellScript</string>
        <key>CFBundleVersion</key><string>2.0.3</string>
        <key>CanShowSelectedItemsWhenRun</key><false/>
        <key>CanShowWhenRun</key><true/>
        <key>Category</key><array><string>AMCategoryUtilities</string></array>
        <key>Class Name</key><string>RunShellScriptAction</string>
        <key>InputUUID</key><string>{u1}</string>
        <key>OutputUUID</key><string>{u2}</string>
        <key>UUID</key><string>{u3}</string>
        <key>UnlocalizedApplications</key><array><string>Automator</string></array>
        <key>arguments</key><dict/>
        <key>isViewVisible</key><integer>1</integer>
        <key>location</key><string>309.000000:305.000000</string>
        <key>nibPath</key><string>/System/Library/Automator/Run Shell Script.action/Contents/Resources/Base.lproj/main.nib</string>
      </dict>
      <key>isViewVisible</key><integer>1</integer>
    </dict>
  </array>
  <key>connectors</key><dict/>
  <key>workflowMetaData</key>
  <dict>
    <key>applicationBundleIDsByPath</key><dict/>
    <key>applicationPaths</key><array/>
    <key>inputTypeIdentifier</key><string>com.apple.Automator.fileSystemObject</string>
    <key>outputTypeIdentifier</key><string>com.apple.Automator.nothing</string>
    <key>presentationMode</key><integer>15</integer>
    <key>processesInput</key><integer>0</integer>
    <key>serviceApplicationBundleID</key><string>com.apple.finder</string>
    <key>serviceInputTypeIdentifier</key><string>com.apple.Automator.fileSystemObject</string>
    <key>serviceOutputTypeIdentifier</key><string>com.apple.Automator.nothing</string>
    <key>serviceProcessesInput</key><integer>0</integer>
    <key>systemImageName</key><string>NSActionTemplate</string>
    <key>useAutomaticInputType</key><integer>0</integer>
    <key>workflowTypeIdentifier</key><string>com.apple.Automator.servicesMenu</string>
  </dict>
</dict>
</plist>
"#, u1 = uuid(), u2 = uuid(), u3 = uuid());
    std::fs::write(dir.join("document.wflow"), wflow)
}

fn flush_services() {
    let _ = std::process::Command::new("/System/Library/CoreServices/pbs").arg("-flush").status();
}

/// Installs the Quick Actions selected in `mask` (bit i = QUICK_ACTIONS[i]) and removes the others.
pub fn install_quick_actions(mask: u32) -> Result<usize, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut n = 0;
    for (i, (title, flag, archives)) in QUICK_ACTIONS.iter().enumerate() {
        if mask & (1 << i) != 0 {
            write_quick_action(&exe, title, flag, *archives).map_err(|e| format!("{title}: {e}"))?;
            n += 1;
        } else {
            let _ = std::fs::remove_dir_all(services_dir().join(format!("{title}.workflow")));
        }
    }
    flush_services();
    Ok(n)
}

pub fn remove_quick_actions() {
    for (title, _, _) in QUICK_ACTIONS {
        let _ = std::fs::remove_dir_all(services_dir().join(format!("{title}.workflow")));
    }
    flush_services();
}

pub fn quick_actions_installed() -> u32 {
    let mut m = 0;
    for (i, (title, _, _)) in QUICK_ACTIONS.iter().enumerate() {
        if services_dir().join(format!("{title}.workflow")).exists() { m |= 1 << i; }
    }
    m
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::{c_char, c_void, CStr, CString};
    use std::path::Path;

    type Id = *mut c_void;

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Id;
        fn objc_msgSend();
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithCString(alloc: *const c_void, c: *const c_char, encoding: u32) -> *const c_void;
        fn CFStringGetCString(s: *const c_void, buf: *mut c_char, size: isize, encoding: u32) -> u8;
        fn CFRelease(cf: *const c_void);
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFURLCreateFromFileSystemRepresentation(alloc: *const c_void, buf: *const u8, len: isize, is_dir: u8) -> *const c_void;
    }
    #[link(name = "CoreServices", kind = "framework")]
    extern "C" {
        fn LSRegisterURL(url: *const c_void, update: u8) -> i32;
        fn LSSetDefaultRoleHandlerForContentType(content_type: *const c_void, role: u32, handler: *const c_void) -> i32;
        fn LSCopyDefaultRoleHandlerForContentType(content_type: *const c_void, role: u32) -> *const c_void;
    }

    const UTF8: u32 = 0x0800_0100;
    const ROLES_ALL: u32 = 0xFFFF_FFFF;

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
    unsafe fn cfstr(s: &str) -> *const c_void {
        let Ok(c) = CString::new(s) else { return std::ptr::null() };
        CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8)
    }

    pub fn is_default(uti: &str, bundle_id: &str) -> bool {
        unsafe {
            let u = cfstr(uti);
            if u.is_null() { return false; }
            let h = LSCopyDefaultRoleHandlerForContentType(u, ROLES_ALL);
            CFRelease(u);
            if h.is_null() { return false; }
            let mut buf = vec![0 as c_char; 256];
            let ok = CFStringGetCString(h, buf.as_mut_ptr(), 256, UTF8) != 0;
            CFRelease(h);
            ok && CStr::from_ptr(buf.as_ptr()).to_string_lossy().eq_ignore_ascii_case(bundle_id)
        }
    }

    pub fn set_default(uti: &str, bundle_id: &str) -> bool {
        unsafe {
            let (u, b) = (cfstr(uti), cfstr(bundle_id));
            if u.is_null() || b.is_null() { return false; }
            let r = LSSetDefaultRoleHandlerForContentType(u, ROLES_ALL, b);
            CFRelease(u);
            CFRelease(b);
            r == 0
        }
    }

    /// Bundle id of the app that currently opens `uti`.
    pub fn current_handler(uti: &str) -> Option<String> {
        unsafe {
            let u = cfstr(uti);
            if u.is_null() { return None; }
            let h = LSCopyDefaultRoleHandlerForContentType(u, ROLES_ALL);
            CFRelease(u);
            if h.is_null() { return None; }
            let mut buf = vec![0 as c_char; 256];
            let ok = CFStringGetCString(h, buf.as_mut_ptr(), 256, UTF8) != 0;
            CFRelease(h);
            if ok { Some(CStr::from_ptr(buf.as_ptr()).to_string_lossy().to_string()) } else { None }
        }
    }

    /// Registers the running .app bundle with LaunchServices, so its file types can be chosen as defaults
    /// wherever the app lives (not only after `bundle.sh install`).
    pub fn register_bundle() -> bool {
        let Some(app) = super::bundle_path() else { return false };
        let Some(s) = app.to_str() else { return false };
        unsafe {
            let url = CFURLCreateFromFileSystemRepresentation(std::ptr::null(), s.as_ptr(), s.len() as isize, 1);
            if url.is_null() { return false; }
            let r = LSRegisterURL(url, 1);
            CFRelease(url);
            r == 0
        }
    }

    pub fn set_dock_badge(text: Option<&str>) {
        unsafe {
            let get: extern "C" fn(Id, Id) -> Id = send!(extern "C" fn(Id, Id) -> Id);
            let app = get(cls(b"NSApplication\0"), sel(b"sharedApplication\0"));
            if app.is_null() { return; }
            let tile = get(app, sel(b"dockTile\0"));
            if tile.is_null() { return; }
            let label = match text { Some(t) => nsstr(t), None => std::ptr::null_mut() };
            let set: extern "C" fn(Id, Id, Id) = send!(extern "C" fn(Id, Id, Id));
            set(tile, sel(b"setBadgeLabel:\0"), label);
        }
    }

    pub fn note_recent(path: &Path) {
        unsafe {
            let Some(s) = path.to_str() else { return };
            let get: extern "C" fn(Id, Id) -> Id = send!(extern "C" fn(Id, Id) -> Id);
            let dc = get(cls(b"NSDocumentController\0"), sel(b"sharedDocumentController\0"));
            if dc.is_null() { return; }
            let url_f: extern "C" fn(Id, Id, Id) -> Id = send!(extern "C" fn(Id, Id, Id) -> Id);
            let url = url_f(cls(b"NSURL\0"), sel(b"fileURLWithPath:\0"), nsstr(s));
            let note: extern "C" fn(Id, Id, Id) = send!(extern "C" fn(Id, Id, Id));
            note(dc, sel(b"noteNewRecentDocumentURL:\0"), url);
        }
    }

    pub fn clear_recent() {
        unsafe {
            let get: extern "C" fn(Id, Id) -> Id = send!(extern "C" fn(Id, Id) -> Id);
            let dc = get(cls(b"NSDocumentController\0"), sel(b"sharedDocumentController\0"));
            if dc.is_null() { return; }
            let clear: extern "C" fn(Id, Id, Id) = send!(extern "C" fn(Id, Id, Id));
            clear(dc, sel(b"clearRecentDocuments:\0"), std::ptr::null_mut());
        }
    }
}

#[cfg(target_os = "macos")]
pub use imp::{clear_recent, current_handler, is_default, note_recent, register_bundle, set_default, set_dock_badge};

#[cfg(not(target_os = "macos"))]
pub fn current_handler(_: &str) -> Option<String> { None }
#[cfg(not(target_os = "macos"))]
pub fn register_bundle() -> bool { false }
#[cfg(not(target_os = "macos"))]
pub fn is_default(_: &str, _: &str) -> bool { false }
#[cfg(not(target_os = "macos"))]
pub fn set_default(_: &str, _: &str) -> bool { false }
#[cfg(not(target_os = "macos"))]
pub fn set_dock_badge(_: Option<&str>) {}
#[cfg(not(target_os = "macos"))]
pub fn note_recent(_: &Path) {}
#[cfg(not(target_os = "macos"))]
pub fn clear_recent() {}
