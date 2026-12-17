//! Thin, GUI-independent wrapper around the official RARLAB `rar` / `unrar` binaries.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub packed: u64,
    pub modified: String,
    pub crc: String,
    pub encrypted: bool,
}

#[derive(Clone, Default)]
pub struct Tools {
    pub rar: Option<PathBuf>,
    pub unrar: Option<PathBuf>,
    /// macOS' built-in bsdtar (libarchive): reads ZIP, 7z, tar, gz, bz2, xz, iso, cab ...
    pub tar: Option<PathBuf>,
}

impl Tools {
    pub fn locate() -> Self {
        Tools { rar: find("rar"), unrar: find("unrar"), tar: find("bsdtar") }
    }

    /// Pick the best binary for reading `archive`.
    pub fn reader_for(&self, archive: &Path) -> Option<&PathBuf> {
        let ext = archive.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        let is_rar = ext == "rar" || ext == "rev" || (ext.len() == 3 && ext.starts_with('r') && ext[1..].chars().all(|c| c.is_ascii_digit()));
        if is_rar {
            self.unrar.as_ref().or(self.rar.as_ref())
        } else {
            // ZIP, 7z, tar ... : macOS' bsdtar reads them; the rar tools are only a fallback
            self.tar.as_ref().or(self.rar.as_ref()).or(self.unrar.as_ref())
        }
    }
}

/// True when `bin` is bsdtar (different command line and exit codes than rar/unrar).
pub fn is_tar(bin: &Path) -> bool {
    bin.file_name().map_or(false, |n| n == "bsdtar")
}

// ---- switches set from Settings
pub static LOW_PRIORITY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub static THREADS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub static SHOW_SECONDS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// File name patterns that are never extracted (Settings > Security).
pub static EXCLUDES: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

fn thread_switch() -> Option<String> {
    let n = THREADS.load(std::sync::atomic::Ordering::Relaxed);
    if n > 0 { Some(format!("-mt{}", n.min(64))) } else { None }
}

/// Builds the process command; with "low priority" the tool is started through `nice -n 10`.
fn make_command(cmd: &Cmd) -> Command {
    let nice = Path::new("/usr/bin/nice");
    let mut c = if LOW_PRIORITY.load(std::sync::atomic::Ordering::Relaxed) && nice.exists() {
        let mut c = Command::new(nice);
        c.arg("-n").arg("10").arg(&cmd.bin);
        c
    } else {
        Command::new(&cmd.bin)
    };
    c.args(&cmd.args);
    if let Some(d) = &cmd.cwd { c.current_dir(d); }
    c
}

fn find(name: &str) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(format!("WINRAR_RS_{}", name.to_uppercase())) {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let mut dirs: Vec<PathBuf> = vec![];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(p) = exe.parent() {
            dirs.push(p.to_path_buf());
            dirs.push(p.join("../Resources"));
        }
    }
    for d in ["/usr/local/bin", "/opt/homebrew/bin", "/opt/local/bin", "/usr/bin", "/Applications/rar"] {
        dirs.push(d.into());
    }
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(&home).join("rar"));
        dirs.push(PathBuf::from(&home).join(".local/bin"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}

#[derive(Clone)]
pub struct Cmd {
    pub bin: PathBuf,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
}

/// Runs a command to completion. Exit codes 0 (ok) and 1 (non-fatal warning) count as success.
pub fn run(cmd: &Cmd) -> (bool, String) {
    let mut c = make_command(cmd);
    c.stdin(Stdio::null());
    match c.output() {
        Ok(o) => {
            let mut text = String::from_utf8_lossy(&o.stdout).to_string();
            let err = String::from_utf8_lossy(&o.stderr);
            if !err.trim().is_empty() {
                text.push_str("\n");
                text.push_str(&err);
            }
            let ok = if is_tar(&cmd.bin) { o.status.code() == Some(0) } else { matches!(o.status.code(), Some(0) | Some(1)) };
            (ok, text)
        }
        Err(e) => (false, format!("Cannot run {}: {e}", cmd.bin.display())),
    }
}

pub fn pw_flag(pw: &Option<String>) -> String {
    match pw {
        Some(p) if !p.is_empty() => format!("-p{p}"),
        _ => "-p-".into(),
    }
}

/// `unrar lt` technical listing -> entries.
pub fn list(bin: &Path, archive: &Path, pw: &Option<String>) -> Result<Vec<Entry>, String> {
    if is_tar(bin) {
        let mut args: Vec<String> = vec!["-tvf".into(), archive.to_string_lossy().into()];
        if let Some(p) = pw.as_ref().filter(|p| !p.is_empty()) {
            args.push("--passphrase".into());
            args.push(p.clone());
        }
        let (ok, out) = run(&Cmd { bin: bin.into(), args, cwd: None });
        if !ok { return Err(out.trim().to_string()); }
        return Ok(parse_tar_list(&out));
    }
    let cmd = Cmd {
        bin: bin.into(),
        args: vec!["lt".into(), pw_flag(pw), "-y".into(), "--".into(), archive.to_string_lossy().into()],
        cwd: None,
    };
    let (ok, out) = run(&cmd);
    let entries = parse_list(&out);
    if !ok || (entries.is_empty() && out.to_lowercase().contains("password")) {
        return Err(out.trim().to_string());
    }
    Ok(entries)
}

pub fn parse_list(out: &str) -> Vec<Entry> {
    let mut v = vec![];
    let mut cur: Option<Entry> = None;
    let mut skip = false;
    let mut flush = |cur: &mut Option<Entry>, skip: bool, v: &mut Vec<Entry>| {
        if let Some(e) = cur.take() {
            if !skip {
                v.push(e);
            }
        }
    };
    for line in out.lines() {
        let Some((k, val)) = line.split_once(':') else { continue };
        let (k, val) = (k.trim(), val.trim());
        match k {
            "Name" => {
                flush(&mut cur, skip, &mut v);
                skip = false;
                cur = Some(Entry { name: val.to_string(), ..Default::default() });
            }
            "Type" => {
                if let Some(e) = cur.as_mut() {
                    match val {
                        "Directory" => e.is_dir = true,
                        "File" | "Symbolic link" | "Hard link" | "File copy" => {}
                        _ => skip = true, // service headers (CMT, RR, QO ...)
                    }
                }
            }
            "Size" => {
                if let Some(e) = cur.as_mut() {
                    e.size = val.parse().unwrap_or(0)
                }
            }
            "Packed size" => {
                if let Some(e) = cur.as_mut() {
                    e.packed = val.parse().unwrap_or(0)
                }
            }
            "mtime" => {
                if let Some(e) = cur.as_mut() {
                    e.modified = fmt_mtime(val)
                }
            }
            "CRC32" => {
                if let Some(e) = cur.as_mut() {
                    e.crc = val.to_uppercase()
                }
            }
            "Flags" => {
                if let Some(e) = cur.as_mut() {
                    e.encrypted = val.contains("encrypted")
                }
            }
            _ => {}
        }
    }
    flush(&mut cur, skip, &mut v);
    v
}

/// `bsdtar -tv` lines: `-rw-r--r--  0 user group  1234 Oct 19 10:00 dir/name`
fn parse_tar_list(out: &str) -> Vec<Entry> {
    use chrono::Datelike;
    let mut v = vec![];
    for line in out.lines() {
        let mut rest = line;
        let mut toks: Vec<&str> = vec![];
        for _ in 0..8 {
            rest = rest.trim_start();
            if rest.is_empty() { break; }
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            toks.push(&rest[..end]);
            rest = &rest[end..];
        }
        if toks.len() < 8 { continue; }
        let mut name = rest.trim_start();
        if name.is_empty() { continue; }
        if toks[0].starts_with('l') { name = name.split(" -> ").next().unwrap_or(name); }
        let is_dir = toks[0].starts_with('d') || name.ends_with('/');
        let size: u64 = toks[4].parse().unwrap_or(0);
        const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let month = MONTHS.iter().position(|m| *m == toks[5]).map(|i| i + 1).unwrap_or(1);
        let day: u32 = toks[6].parse().unwrap_or(1);
        let modified = if toks[7].contains(':') {
            format!("{day:02}/{month:02}/{} {}", chrono::Local::now().year(), toks[7])
        } else {
            format!("{day:02}/{month:02}/{}", toks[7])
        };
        v.push(Entry {
            name: name.trim_end_matches('/').to_string(),
            is_dir, size, packed: 0, modified, crc: String::new(), encrypted: false,
        });
    }
    v
}

/// "2024-05-17 10:22:31,123" -> "17/05/2024 10:22"
fn fmt_mtime(s: &str) -> String {
    let mut it = s.split_whitespace();
    let (Some(d), Some(t)) = (it.next(), it.next()) else { return s.to_string() };
    let dp: Vec<&str> = d.split('-').collect();
    if dp.len() != 3 {
        return s.to_string();
    }
    format!("{}/{}/{} {}", dp[2], dp[1], dp[0], &t[..t.len().min(if SHOW_SECONDS.load(std::sync::atomic::Ordering::Relaxed) { 8 } else { 5 })])
}

// ---------------------------------------------------------------- extract

#[derive(Clone)]
pub struct ExtractOpts {
    pub dest: String,
    /// 0 = extract and replace, 1 = extract and update, 2 = fresh existing only
    pub update: usize,
    /// 0 = overwrite, 1 = skip existing, 2 = auto-rename
    pub overwrite: usize,
    pub full_paths: bool,
    pub keep_broken: bool,
    /// Archive-internal names; empty = everything.
    pub names: Vec<String>,
}

impl Default for ExtractOpts {
    fn default() -> Self {
        ExtractOpts { dest: String::new(), update: 0, overwrite: 0, full_paths: true, keep_broken: false, names: vec![] }
    }
}

pub fn extract_args(bin: &Path, o: &ExtractOpts, archive: &Path, pw: &Option<String>) -> Vec<String> {
    if is_tar(bin) {
        let mut a: Vec<String> = vec!["-xvf".into(), archive.to_string_lossy().into()];
        if let Some(p) = pw.as_ref().filter(|p| !p.is_empty()) {
            a.push("--passphrase".into());
            a.push(p.clone());
        }
        if o.overwrite == 1 { a.push("-k".into()); } // skip existing files
        for pat in EXCLUDES.read().unwrap().iter() { a.push("--exclude".into()); a.push(pat.clone()); }
        a.push("-C".into());
        a.push(o.dest.clone());
        a.extend(o.names.iter().cloned());
        return a;
    }
    let mut a: Vec<String> = vec![if o.full_paths { "x" } else { "e" }.into()];
    match o.update {
        1 => a.push("-u".into()),
        2 => a.push("-f".into()),
        _ => {}
    }
    a.push(match o.overwrite { 0 => "-o+", 1 => "-o-", _ => "-or" }.into());
    if o.keep_broken {
        a.push("-kb".into());
    }
    a.push(pw_flag(pw));
    if let Some(t) = thread_switch() { a.push(t); }
    for pat in EXCLUDES.read().unwrap().iter() { a.push(format!("-x{pat}")); }
    a.push("-y".into());
    a.push("--".into());
    a.push(archive.to_string_lossy().into());
    for n in &o.names {
        a.push(n.clone());
        a.push(format!("{}/*", n.trim_end_matches('/')));
    }
    let mut d = o.dest.clone();
    if !d.ends_with('/') {
        d.push('/');
    }
    a.push(d);
    a
}

// ---------------------------------------------------------------- add

pub const DICTS: &[(&str, &str)] = &[
    ("128 KB", "128k"), ("256 KB", "256k"), ("512 KB", "512k"), ("1 MB", "1m"), ("2 MB", "2m"),
    ("4 MB", "4m"), ("8 MB", "8m"), ("16 MB", "16m"), ("32 MB", "32m"), ("64 MB", "64m"),
    ("128 MB", "128m"), ("256 MB", "256m"), ("512 MB", "512m"), ("1 GB", "1g"),
];
pub const METHODS: &[&str] = &["Store", "Fastest", "Fast", "Normal", "Good", "Best"];
pub const UPDATE_MODES: &[&str] = &[
    "Add and replace files",
    "Add and update files",
    "Freshen existing files",
    "Synchronize archive contents",
];

#[derive(Clone)]
pub struct AddOptions {
    /// 0 = RAR, 1 = RAR4, 2 = ZIP
    pub format: usize,
    pub method: usize,
    pub dict: usize,
    pub mode: usize,
    pub split: String,
    pub solid: bool,
    pub delete_after: bool,
    pub sfx: bool,
    pub recovery: bool,
    pub recovery_pct: String,
    pub lock: bool,
    pub test: bool,
    pub password: String,
    pub encrypt_names: bool,
    pub sym_links: bool,
    pub owner: bool,
    pub keep_time: bool,
    pub latest_time: bool,
    pub comment_file: Option<PathBuf>,
    /// folder name inside the archive that the added items are placed under (-ap), "" = root
    pub prefix: String,
}

impl Default for AddOptions {
    fn default() -> Self {
        AddOptions {
            format: 0, method: 3, dict: 0, mode: 0, split: String::new(), solid: false,
            delete_after: false, sfx: false, recovery: false, recovery_pct: "3".into(), lock: false,
            test: false, password: String::new(), encrypt_names: false, sym_links: false,
            owner: false, keep_time: false, latest_time: false, comment_file: None, prefix: String::new(),
        }
    }
}

fn norm_size(s: &str) -> String {
    let t: String = s.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
    t.trim_end_matches('b').to_string()
}

impl AddOptions {
    pub fn args(&self, archive: &Path, files: &[String]) -> Vec<String> {
        let mut a: Vec<String> = vec![];
        match self.mode {
            1 => a.push("u".into()),
            2 => a.push("f".into()),
            3 => { a.push("u".into()); a.push("-as".into()); }
            _ => a.push("a".into()),
        }
        let zip = self.format == 2;
        a.push(match self.format { 1 => "-ma4", 2 => "-afzip", _ => "-ma5" }.into());
        a.push(format!("-m{}", self.method));
        if !zip && self.dict > 0 {
            a.push(format!("-md{}", DICTS[self.dict - 1].1));
        }
        if self.solid && !zip { a.push("-s".into()); }
        if !self.split.trim().is_empty() { a.push(format!("-v{}", norm_size(&self.split))); }
        if self.recovery && !zip {
            let pct = self.recovery_pct.trim().trim_end_matches('%');
            a.push(format!("-rr{}p", if pct.is_empty() { "3" } else { pct }));
        }
        if self.lock && !zip { a.push("-k".into()); }
        if self.test { a.push("-t".into()); }
        if self.delete_after { a.push("-df".into()); }
        if self.sfx && !zip {
            // pass the module by full path, so it works from the app bundle without touching /usr/local/etc
            a.push(sfx_switch());
        }
        if self.sym_links { a.push("-ol".into()); }
        if self.owner { a.push("-ow".into()); }
        if self.keep_time { a.push("-tk".into()); }
        if self.latest_time { a.push("-tl".into()); }
        if !self.password.is_empty() {
            a.push(format!("{}{}", if self.encrypt_names && !zip { "-hp" } else { "-p" }, self.password));
        }
        if let Some(t) = thread_switch() { a.push(t); }
        if !self.prefix.is_empty() {
            a.push(format!("-ap{}", self.prefix));
        }
        if let Some(c) = &self.comment_file {
            a.push(format!("-z{}", c.display()));
        }
        a.push("-y".into());
        a.push("--".into());
        a.push(archive.to_string_lossy().into());
        a.extend(files.iter().cloned());
        a
    }
}

// ---------------------------------------------------------------- streaming runner (progress)

use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

pub enum Msg {
    /// `pct` = percent of the current file, `done` = files completed so far.
    Progress { pct: u8, file: String, done: usize },
    Done { ok: bool, out: String, cancelled: bool },
}

pub struct Running {
    pub rx: Receiver<Msg>,
    pub pid: Arc<AtomicU32>,
    pub cancelled: Arc<AtomicBool>,
}

impl Running {
    pub fn pause(&self) { signal(self.pid.load(Ordering::SeqCst), "-STOP"); }
    pub fn resume(&self) { signal(self.pid.load(Ordering::SeqCst), "-CONT"); }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let pid = self.pid.load(Ordering::SeqCst);
        signal(pid, "-CONT"); // a stopped process cannot handle SIGTERM
        signal(pid, "-TERM");
    }
}

fn signal(pid: u32, sig: &str) {
    if pid != 0 {
        let _ = Command::new("kill").arg(sig).arg(pid.to_string()).status();
    }
}

/// File name from a progress line such as `Extracting  dir/file.txt     45%   OK`.
fn parse_file(line: &str) -> Option<String> {
    let line = line.trim_start();
    if let Some(rest) = line.strip_prefix("x ") {
        let name = rest.trim();
        if !name.is_empty() && !name.ends_with('/') { return Some(name.to_string()); }
        return None;
    }
    for verb in ["Extracting", "Adding", "Updating", "Testing", "Deleting", "Freshening"] {
        if let Some(rest) = line.strip_prefix(verb) {
            if !rest.starts_with(' ') { continue; }
            let rest = rest.trim_start();
            if rest.starts_with("from ") || rest.starts_with("archive ") { return None; }
            let name = rest.split("  ").next().unwrap_or("").trim();
            let name = name.strip_suffix(" OK").unwrap_or(name).trim();
            if !name.is_empty() { return Some(name.to_string()); }
        }
    }
    None
}

/// Removes "  45%" progress fragments (rar redraws them with backspaces) from a finished line.
fn clean_line(s: &str) -> String {
    let mut out: Vec<char> = vec![];
    for c in s.chars() {
        if c == '%' {
            while out.last().map_or(false, |l| l.is_ascii_digit()) { out.pop(); }
            while out.last() == Some(&' ') { out.pop(); }
            if !out.is_empty() { out.push(' '); }
        } else {
            out.push(c);
        }
    }
    out.into_iter().collect::<String>().trim_end().to_string()
}

pub fn spawn(cmd: Cmd, wake: impl Fn() + Send + 'static) -> Running {
    let (tx, rx) = channel();
    let pid = Arc::new(AtomicU32::new(0));
    let cancelled = Arc::new(AtomicBool::new(false));
    let (pid2, cancelled2) = (pid.clone(), cancelled.clone());
    std::thread::spawn(move || {
        let mut c = make_command(&cmd);
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = match c.spawn() {
            Ok(ch) => ch,
            Err(e) => {
                let _ = tx.send(Msg::Done { ok: false, out: format!("Cannot run {}: {e}", cmd.bin.display()), cancelled: false });
                wake();
                return;
            }
        };
        pid2.store(child.id(), Ordering::SeqCst);
        let tar = is_tar(&cmd.bin);
        let out_pipe = child.stdout.take().unwrap();
        let err_pipe = child.stderr.take().unwrap();
        // rar prints progress on stdout, bsdtar (-v) on stderr
        let (mut stdout, mut other): (Box<dyn Read + Send>, Box<dyn Read + Send>) =
            if tar { (Box::new(err_pipe), Box::new(out_pipe)) } else { (Box::new(out_pipe), Box::new(err_pipe)) };
        let err_thread = std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = other.read_to_end(&mut b);
            String::from_utf8_lossy(&b).to_string()
        });
        let (mut full, mut cur) = (String::new(), Vec::<u8>::new());
        let (mut done, mut file, mut last_pct) = (0usize, String::new(), 255u8);
        let mut buf = [0u8; 4096];
        loop {
            let n = match stdout.read(&mut buf) { Ok(0) | Err(_) => break, Ok(n) => n };
            let mut changed = false;
            for &b in &buf[..n] {
                match b {
                    b'\n' => {
                        let line = String::from_utf8_lossy(&cur).to_string();
                        if let Some(f) = parse_file(&line) { done += 1; file = f; changed = true; last_pct = 255; }
                        let l = clean_line(&line);
                        if !l.is_empty() { full.push_str(&l); full.push('\n'); }
                        cur.clear();
                    }
                    8 | b'\r' => {}
                    b'%' => {
                        let digits: Vec<u8> = cur.iter().rev().take_while(|c| c.is_ascii_digit()).cloned().collect();
                        let pct: u8 = String::from_utf8_lossy(&digits.into_iter().rev().collect::<Vec<u8>>()).parse().unwrap_or(0).min(100);
                        cur.push(b);
                        if let Some(f) = parse_file(&String::from_utf8_lossy(&cur)) { file = f; }
                        if pct != last_pct { last_pct = pct; changed = true; }
                        let _ = tx.send(Msg::Progress { pct, file: file.clone(), done });
                    }
                    _ => cur.push(b),
                }
            }
            if changed {
                let _ = tx.send(Msg::Progress { pct: if last_pct == 255 { 0 } else { last_pct }, file: file.clone(), done });
            }
            wake();
        }
        let tail = clean_line(&String::from_utf8_lossy(&cur));
        if !tail.is_empty() { full.push_str(&tail); full.push('\n'); }
        let status = child.wait();
        let err = err_thread.join().unwrap_or_default();
        if !err.trim().is_empty() { full.push('\n'); full.push_str(&err); }
        let code = status.as_ref().ok().and_then(|s| s.code());
        let ok = if tar { code == Some(0) } else { matches!(code, Some(0) | Some(1)) };
        let _ = tx.send(Msg::Done { ok, out: full, cancelled: cancelled2.load(Ordering::SeqCst) });
        wake();
    });
    Running { rx, pid, cancelled }
}


/// Arguments that test an archive.
pub fn test_args(bin: &Path, archive: &Path, pw: &Option<String>) -> Vec<String> {
    if is_tar(bin) {
        let mut a: Vec<String> = vec!["-tf".into(), archive.to_string_lossy().into()];
        if let Some(p) = pw.as_ref().filter(|p| !p.is_empty()) {
            a.push("--passphrase".into());
            a.push(p.clone());
        }
        return a;
    }
    let mut a: Vec<String> = vec!["t".into(), pw_flag(pw)];
    if let Some(t) = thread_switch() { a.push(t); }
    a.extend(["-y".to_string(), "--".into(), archive.to_string_lossy().into()]);
    a
}

/// Arguments that extract ONE item (`full` = path inside the archive) without its folders into `dest`.
pub fn extract_one_args(bin: &Path, archive: &Path, full: &str, dest: &Path, pw: &Option<String>) -> Vec<String> {
    if is_tar(bin) {
        let mut a: Vec<String> = vec!["-xf".into(), archive.to_string_lossy().into()];
        if let Some(p) = pw.as_ref().filter(|p| !p.is_empty()) {
            a.push("--passphrase".into());
            a.push(p.clone());
        }
        a.push("--strip-components".into());
        a.push(full.matches('/').count().to_string());
        a.push("-C".into());
        a.push(dest.to_string_lossy().into());
        a.push(full.into());
        return a;
    }
    vec![
        "e".into(), "-o+".into(), "-y".into(), pw_flag(pw), "--".into(),
        archive.to_string_lossy().into(), full.into(), format!("{}/", dest.display()),
    ]
}


/// Finds `default.sfx` (the self-extracting module that ships with RAR for macOS).
/// Order: inside the app bundle, next to the executable, next to `rar`, then rar's own search folders.
pub fn find_sfx() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = vec![];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(p) = exe.parent() {
            dirs.push(p.join("../Resources"));
            dirs.push(p.to_path_buf());
        }
    }
    if let Some(rar) = find("rar") {
        if let Some(p) = rar.parent() { dirs.push(p.to_path_buf()); }
    }
    for d in ["/usr/local/etc", "/usr/local/lib", "/usr/lib", "/etc", "/opt/homebrew/etc"] { dirs.push(d.into()); }
    if let Some(home) = std::env::var_os("HOME") { dirs.push(PathBuf::from(home)); }
    dirs.into_iter().map(|d| d.join("default.sfx")).find(|p| p.is_file())
}

/// `-sfx<full path>` when default.sfx was found, plain `-sfx` otherwise (rar then searches by itself).
pub fn sfx_switch() -> String {
    match find_sfx().and_then(|p| std::fs::canonicalize(p).ok()) {
        Some(p) => format!("-sfx{}", p.display()),
        None => "-sfx".into(),
    }
}
