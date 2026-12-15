//! What the shell asks of the computer to run programs: finding one on the PATH, and running it with its input and
//! output. `RealSystem` starts real processes; a program that builds the shell in (or a test) can give it another.

use std::io::{PipeReader, PipeWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A program to run.
#[derive(Clone, Debug, PartialEq)]
pub struct Spawn {
    /// The program's path, as `find` gave it
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Its whole environment
    pub env: Vec<(String, String)>,
    /// When set, `run` ends the program (and the programs it started, where the computer allows) once it's
    /// cancelled: a job's programs, when the job is stopped or its shell let go. Without it the program runs to its
    /// own end, as one in the foreground does, Ctrl+C reaching it from the terminal.
    pub cancel: Option<Cancel>,
}

/// What ends a program `run` is waiting for, set from another thread.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<std::sync::atomic::AtomicBool>);

impl Cancel {
    /// One set when `flag` is.
    pub fn from_flag(flag: Arc<std::sync::atomic::AtomicBool>) -> Self {
        Self(flag)
    }

    pub fn cancel(&self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl PartialEq for Cancel {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Where a program's output goes, or where the shell writes its own.
pub enum Output {
    /// The shell's own output (its terminal), as it is
    Inherit,
    Null,
    File(std::fs::File),
    Pipe(PipeWriter),
    Shared(SharedWriter),
}

/// Where a program's input comes from.
pub enum Input {
    Inherit,
    Null,
    File(std::fs::File),
    Pipe(PipeReader),
    Bytes(Vec<u8>),
}

/// A writer several places write to: the shell's output when it isn't the process's own (a test's, or a terminal
/// a program building the shell in keeps).
#[derive(Clone)]
pub struct SharedWriter(pub Arc<Mutex<Box<dyn Write + Send>>>);

impl SharedWriter {
    pub fn new(writer: impl Write + Send + 'static) -> Self {
        Self(Arc::new(Mutex::new(Box::new(writer))))
    }
}

impl Write for SharedWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().map_err(|_| std::io::Error::other("output lock poisoned"))?.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.lock().map_err(|_| std::io::Error::other("output lock poisoned"))?.flush()
    }
}

/// Text written to memory, which a test reads back.
#[derive(Clone, Default)]
pub struct Captured(pub Arc<Mutex<Vec<u8>>>);

impl Captured {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().map(|b| b.clone()).unwrap_or_default()).into_owned()
    }
}

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().map_err(|_| std::io::Error::other("lock poisoned"))?.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub trait System: Send + Sync {
    /// The program `name` names: a path (relative to `cwd`) when it has a separator, else found on `path` (the
    /// PATH's text). On Windows a name without an extension is found with each of `PATHEXT`'s.
    fn find(&self, name: &str, path: &str, cwd: &Path) -> Option<String>;

    /// Runs a program to its end and gives its exit code. Once `spawn.cancel` is cancelled, the program is ended
    /// (with its own programs, where the computer allows) and the code it ended with given.
    fn run(&self, spawn: &Spawn, stdin: Input, stdout: Output, stderr: Output) -> std::io::Result<i32>;

    /// Starts a program without waiting for it (in a window of its own with `window`, on Windows), its input, output
    /// and errors from and to files or kept as `io` says.
    fn start(&self, spawn: &Spawn, window: bool, io: StartIo) -> std::io::Result<Box<dyn Running>>;

    /// A process's processor mask, as .NET's ProcessorAffinity.
    fn affinity(&self, pid: u32) -> std::io::Result<u64>;

    /// Keeps a process to the processors in a mask.
    fn set_affinity(&self, pid: u32, mask: u64) -> std::io::Result<()>;

    /// The time now, in milliseconds since 1970 UTC.
    fn now_ms(&self) -> i64;

    /// The local time's offset from UTC, in minutes, at a moment (seconds since 1970).
    fn local_offset(&self, secs: i64) -> i32;

    /// This process's id.
    fn pid(&self) -> u32;

    fn processes(&self) -> std::io::Result<Vec<ProcessInfo>>;

    /// Stops a process at once, as .NET's Process.Kill does.
    fn stop(&self, pid: u32) -> std::io::Result<()>;

    /// Sends a process, or a process group, a signal by its number. A computer without signals (Windows) stops a
    /// process given one that ends it.
    fn signal(&self, id: u32, group: bool, signal: i32) -> std::io::Result<()> {
        if !group && matches!(signal, 1 | 2 | 3 | 6 | 9 | 15) {
            return self.stop(id);
        }
        Err(std::io::Error::other("this computer has no such signal"))
    }

    /// The TCP ports listened on, with the processes listening.
    fn listeners(&self) -> std::io::Result<Vec<Listener>>;

    fn addresses(&self) -> std::io::Result<Vec<NetAddress>>;

    /// Which operating system this is (`linux`, `macos` or `windows`), for the commands that ask a program of its own
    /// there (the clipboard's, the registry's) or name its folders.
    fn os(&self) -> &'static str {
        crate::shell::os_name()
    }

    /// How this operating system writes paths (its separator, roots, drives and case), for the commands that only
    /// work with a path's text: the played computer's, whichever computer the tests run on.
    fn path_style(&self) -> crate::paths::PathStyle {
        crate::paths::PathStyle::of(self.os())
    }

    /// The computer's own temporary folder, for when no TMPDIR, TEMP or TMP names one.
    fn temp_folder(&self) -> String {
        temp_folder_of(self.os()).into()
    }

    /// The computer's name when it's kept in a file (`/etc/hostname`), without asking a program.
    fn host_name(&self) -> Option<String> {
        std::fs::read_to_string("/etc/hostname").ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
    }

    /// How long the computer has been on, in milliseconds, as Get-Uptime says.
    fn uptime_ms(&self) -> std::io::Result<i64> {
        native::uptime_ms()
    }

    /// The computer's time zone, as the operating system names it: the IANA name on Linux and macOS (from
    /// /etc/localtime's link), Windows' own name on Windows.
    fn time_zone(&self) -> Option<String> {
        native::time_zone()
    }

    /// A disk's space where a path is: (bytes used, bytes free to this user), as Get-PSDrive says.
    fn disk_space(&self, path: &Path) -> std::io::Result<(u64, u64)> {
        native::disk_space(path)
    }

    /// The drives Windows has (`C:\`, `D:\` ...); none elsewhere.
    fn drives(&self) -> Vec<String> {
        native::drives()
    }

    /// Sets the computer's clock (milliseconds since 1970 UTC), as Set-Date does: only an administrator may.
    fn set_time(&self, ms: i64) -> std::io::Result<()> {
        native::set_time(ms)
    }

    /// Whether a TCP connection to a host's port is taken within the time, as Test-Connection -TcpPort asks.
    fn tcp_connect(&self, host: &str, port: u16, timeout: std::time::Duration) -> std::io::Result<()> {
        use std::net::ToSocketAddrs;
        let mut last = std::io::Error::other(format!("{host} has no address"));
        for address in (host, port).to_socket_addrs()? {
            match std::net::TcpStream::connect_timeout(&address, timeout) {
                Ok(_) => return Ok(()),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// Waits a while, as `sleep` and the commands that look again and again (`wait-pid`, `ping-host`) wait between
    /// looks, reading `now_ms` for how long they have waited.
    fn sleep(&self, time: std::time::Duration) {
        std::thread::sleep(time);
    }

    /// A TCP port nothing here listens on, as a listener on port 0 is given one.
    fn free_port(&self) -> std::io::Result<u16> {
        std::net::TcpListener::bind(("127.0.0.1", 0))?.local_addr().map(|a| a.port())
    }
}

/// The operating systems' own calls the System makes beyond running programs.
mod native {
    use std::io;

    #[cfg(target_os = "linux")]
    pub fn uptime_ms() -> io::Result<i64> {
        let text = std::fs::read_to_string("/proc/uptime")?;
        let secs: f64 = text.split_whitespace().next().and_then(|s| s.parse().ok()).ok_or_else(|| io::Error::other("/proc/uptime can't be read"))?;
        Ok((secs * 1000.0) as i64)
    }

    #[cfg(target_os = "macos")]
    pub fn uptime_ms() -> io::Result<i64> {
        use std::os::raw::{c_char, c_int, c_void};
        #[repr(C)]
        struct TimeVal {
            sec: i64,
            usec: i32,
        }
        unsafe extern "C" {
            fn sysctlbyname(name: *const c_char, old: *mut c_void, old_len: *mut usize, new: *const c_void, new_len: usize) -> c_int;
        }
        let mut boot = TimeVal { sec: 0, usec: 0 };
        let mut len = std::mem::size_of::<TimeVal>();
        // SAFETY: the name is a C string, and the buffer is as long as the length says.
        let done = unsafe { sysctlbyname(c"kern.boottime".as_ptr(), (&mut boot as *mut TimeVal).cast(), &mut len, std::ptr::null(), 0) };
        if done != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(crate::computer::now_ms() - (boot.sec * 1000 + i64::from(boot.usec) / 1000))
    }

    #[cfg(windows)]
    pub fn uptime_ms() -> io::Result<i64> {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetTickCount64() -> u64;
        }
        // SAFETY: GetTickCount64 takes nothing and only reads the clock.
        Ok(unsafe { GetTickCount64() } as i64)
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    pub fn uptime_ms() -> io::Result<i64> {
        Err(io::Error::other("this computer doesn't say how long it has been on"))
    }

    #[cfg(unix)]
    pub fn time_zone() -> Option<String> {
        if let Ok(text) = std::fs::read_to_string("/etc/timezone")
            && !text.trim().is_empty()
        {
            return Some(text.trim().to_string());
        }
        let target = std::fs::read_link("/etc/localtime").ok()?;
        let text = target.to_string_lossy().into_owned();
        text.split_once("zoneinfo/").map(|(_, name)| name.to_string())
    }

    #[cfg(windows)]
    pub fn time_zone() -> Option<String> {
        #[repr(C)]
        struct SystemTime([u16; 8]);
        #[repr(C)]
        struct Dynamic {
            bias: i32,
            standard_name: [u16; 32],
            standard_date: SystemTime,
            standard_bias: i32,
            daylight_name: [u16; 32],
            daylight_date: SystemTime,
            daylight_bias: i32,
            key_name: [u16; 128],
            dynamic_disabled: u8,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetDynamicTimeZoneInformation(info: *mut Dynamic) -> u32;
        }
        let mut info = std::mem::MaybeUninit::<Dynamic>::zeroed();
        // SAFETY: the call fills the struct it's given.
        if unsafe { GetDynamicTimeZoneInformation(info.as_mut_ptr()) } == u32::MAX {
            return None;
        }
        // SAFETY: the call succeeded, so the struct is filled.
        let info = unsafe { info.assume_init() };
        let end = info.key_name.iter().position(|c| *c == 0).unwrap_or(info.key_name.len());
        Some(String::from_utf16_lossy(&info.key_name[..end])).filter(|n| !n.is_empty())
    }

    #[cfg(not(any(unix, windows)))]
    pub fn time_zone() -> Option<String> {
        None
    }

    #[cfg(target_os = "linux")]
    #[repr(C)]
    struct StatVfs {
        block_size: std::os::raw::c_ulong,
        fragment_size: std::os::raw::c_ulong,
        blocks: u64,
        free: u64,
        available: u64,
        files: u64,
        files_free: u64,
        files_available: u64,
        fsid: std::os::raw::c_ulong,
        flag: std::os::raw::c_ulong,
        name_max: std::os::raw::c_ulong,
        spare: [std::os::raw::c_int; 6],
    }

    #[cfg(target_os = "macos")]
    #[repr(C)]
    struct StatVfs {
        block_size: std::os::raw::c_ulong,
        fragment_size: std::os::raw::c_ulong,
        blocks: u32,
        free: u32,
        available: u32,
        files: u32,
        files_free: u32,
        files_available: u32,
        fsid: std::os::raw::c_ulong,
        flag: std::os::raw::c_ulong,
        name_max: std::os::raw::c_ulong,
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    // (The struct's numbers are of other sizes on other systems, so the conversions are needed there)
    #[allow(clippy::unnecessary_cast, clippy::useless_conversion)]
    pub fn disk_space(path: &std::path::Path) -> io::Result<(u64, u64)> {
        use std::os::unix::ffi::OsStrExt;
        unsafe extern "C" {
            fn statvfs(path: *const std::os::raw::c_char, buf: *mut StatVfs) -> std::os::raw::c_int;
        }
        let path = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other)?;
        let mut stat = std::mem::MaybeUninit::<StatVfs>::zeroed();
        // SAFETY: the path is a C string and the struct is as statvfs fills it on this system.
        if unsafe { statvfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: statvfs succeeded, so it filled the struct.
        let stat = unsafe { stat.assume_init() };
        let unit = stat.fragment_size as u64;
        let (blocks, free, available) = (u64::from(stat.blocks), u64::from(stat.free), u64::from(stat.available));
        Ok(((blocks - free) * unit, available * unit))
    }

    #[cfg(windows)]
    pub fn disk_space(path: &std::path::Path) -> io::Result<(u64, u64)> {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetDiskFreeSpaceExW(path: *const u16, available: *mut u64, total: *mut u64, free: *mut u64) -> i32;
        }
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let (mut available, mut total, mut free) = (0u64, 0u64, 0u64);
        // SAFETY: the path is a NUL-ended wide string and the numbers are written by the call.
        if unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut available, &mut total, &mut free) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((total - free, available))
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    pub fn disk_space(_path: &std::path::Path) -> io::Result<(u64, u64)> {
        Err(io::Error::other("this computer doesn't say how full its disks are"))
    }

    #[cfg(unix)]
    pub fn set_time(ms: i64) -> io::Result<()> {
        #[repr(C)]
        struct TimeSpec {
            secs: i64,
            nanos: std::os::raw::c_long,
        }
        unsafe extern "C" {
            fn clock_settime(clock: std::os::raw::c_int, time: *const TimeSpec) -> std::os::raw::c_int;
        }
        let time = TimeSpec { secs: ms.div_euclid(1000), nanos: (ms.rem_euclid(1000) * 1_000_000) as std::os::raw::c_long };
        // SAFETY: CLOCK_REALTIME is 0 on Linux and macOS, and the time is a timespec.
        if unsafe { clock_settime(0, &time) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    #[cfg(windows)]
    pub fn set_time(ms: i64) -> io::Result<()> {
        #[repr(C)]
        struct SystemTime([u16; 8]);
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn FileTimeToSystemTime(file_time: *const u64, system_time: *mut SystemTime) -> i32;
            fn SetSystemTime(system_time: *const SystemTime) -> i32;
        }
        // (A FILETIME counts 100 ns from 1601)
        let file_time = ((ms + 11_644_473_600_000) * 10_000) as u64;
        let mut time = SystemTime([0; 8]);
        // SAFETY: both take and fill the structs given.
        if unsafe { FileTimeToSystemTime(&file_time, &mut time) } == 0 || unsafe { SetSystemTime(&time) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    #[cfg(not(any(unix, windows)))]
    pub fn set_time(_ms: i64) -> io::Result<()> {
        Err(io::Error::other("this computer's clock can't be set here"))
    }

    #[cfg(windows)]
    pub fn drives() -> Vec<String> {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetLogicalDrives() -> u32;
        }
        // SAFETY: GetLogicalDrives takes nothing.
        let mask = unsafe { GetLogicalDrives() };
        (0..26u8).filter(|i| mask & (1 << i) != 0).map(|i| format!("{}:\\", (b'A' + i) as char)).collect()
    }

    #[cfg(not(windows))]
    pub fn drives() -> Vec<String> {
        Vec::new()
    }
}

pub use crate::computer::{Listener, NetAddress, ProcessInfo, Running, StartIo};

/// An operating system's own temporary folder: Windows' `C:\Windows\Temp`, `/tmp` elsewhere.
pub fn temp_folder_of(os: &str) -> &'static str {
    if os == "windows" { "C:\\Windows\\Temp" } else { "/tmp" }
}

/// The computer's own processes.
#[derive(Default)]
pub struct RealSystem;

/// The extensions a program may have on Windows, from `PATHEXT`.
fn program_extensions() -> Vec<String> {
    if !cfg!(windows) {
        return vec![String::new()];
    }
    let pathext = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    let mut exts = vec![String::new()];
    exts.extend(pathext.split(';').filter(|e| !e.is_empty()).map(|e| e.to_lowercase()));
    exts.push(".ps1".into());
    exts
}

fn is_program(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // (A script Proxy Terminal runs itself needn't be executable)
        let own_script = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ps1") || e.eq_ignore_ascii_case("proxsh"));
        meta.permissions().mode() & 0o111 != 0 || own_script
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Finds a program as `System::find` describes, with `exists` saying whether a path is a program.
pub fn find_program(name: &str, path: &str, cwd: &Path, exists: impl Fn(&Path) -> bool) -> Option<String> {
    find_with(name, path, cwd, &exists, &program_extensions(), if cfg!(windows) { ';' } else { ':' })
}

/// As `find_program`, with the extensions a program may have (Windows' PATHEXT, or none) and the PATH's separator.
fn find_with(name: &str, path: &str, cwd: &Path, exists: &dyn Fn(&Path) -> bool, exts: &[String], separator: char) -> Option<String> {
    // (A name already with one of them is tried as it is; any other, as `python3.12`, with each, as Windows finds
    // python3.12.exe)
    let ext = Path::new(name).extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase()));
    let has_ext = ext.is_some_and(|e| exts.contains(&e)) || exts.iter().all(String::is_empty);
    let candidates = |base: PathBuf| -> Option<String> {
        let tries: Vec<PathBuf> = if has_ext {
            vec![base]
        } else {
            exts.iter().map(|e| PathBuf::from(format!("{}{}", base.to_string_lossy(), e))).collect()
        };
        tries.into_iter().find(|p| exists(p)).map(|p| p.to_string_lossy().into_owned())
    };
    if name.contains('/') || name.contains('\\') {
        let base = crate::shell::normalize(&if Path::new(name).is_absolute() { PathBuf::from(name) } else { cwd.join(name) });
        return candidates(base);
    }
    path.split(separator).filter(|d| !d.is_empty()).find_map(|dir| candidates(Path::new(dir).join(name)))
}

impl System for RealSystem {
    fn find(&self, name: &str, path: &str, cwd: &Path) -> Option<String> {
        find_program(name, path, cwd, is_program)
    }

    fn start(&self, spawn: &Spawn, window: bool, io: StartIo) -> std::io::Result<Box<dyn Running>> {
        crate::computer::start(spawn, window, io)
    }

    fn affinity(&self, pid: u32) -> std::io::Result<u64> {
        crate::computer::affinity(pid)
    }

    fn set_affinity(&self, pid: u32, mask: u64) -> std::io::Result<()> {
        crate::computer::set_affinity(pid, mask)
    }

    fn now_ms(&self) -> i64 {
        crate::computer::now_ms()
    }

    fn local_offset(&self, secs: i64) -> i32 {
        crate::computer::local_offset(secs)
    }

    fn pid(&self) -> u32 {
        std::process::id()
    }

    fn processes(&self) -> std::io::Result<Vec<ProcessInfo>> {
        crate::computer::processes()
    }

    fn stop(&self, pid: u32) -> std::io::Result<()> {
        crate::computer::stop(pid)
    }

    #[cfg(unix)]
    fn signal(&self, id: u32, group: bool, signal: i32) -> std::io::Result<()> {
        crate::computer::signal(id, group, signal)
    }

    fn listeners(&self) -> std::io::Result<Vec<Listener>> {
        crate::computer::listeners()
    }

    fn addresses(&self) -> std::io::Result<Vec<NetAddress>> {
        crate::computer::addresses()
    }

    fn run(&self, spawn: &Spawn, stdin: Input, stdout: Output, stderr: Output) -> std::io::Result<i32> {
        use std::process::{Command, Stdio};
        let mut command = Command::new(&spawn.program);
        command.args(&spawn.args).current_dir(&spawn.cwd).env_clear().envs(spawn.env.iter().cloned());
        let mut feed = None;
        command.stdin(match stdin {
            Input::Inherit => Stdio::inherit(),
            Input::Null => Stdio::null(),
            Input::File(f) => Stdio::from(f),
            Input::Pipe(p) => Stdio::from(p),
            Input::Bytes(bytes) => {
                feed = Some(bytes);
                Stdio::piped()
            }
        });
        let mut copies: Vec<(bool, SharedWriter)> = Vec::new();
        let mut stdio = |output: Output, is_err: bool| match output {
            Output::Inherit => Stdio::inherit(),
            Output::Null => Stdio::null(),
            Output::File(f) => Stdio::from(f),
            Output::Pipe(p) => Stdio::from(p),
            Output::Shared(writer) => {
                copies.push((is_err, writer));
                Stdio::piped()
            }
        };
        let out = stdio(stdout, false);
        let err = stdio(stderr, true);
        command.stdout(out).stderr(err);
        if spawn.cancel.is_some() {
            crate::computer::Group::prepare(&mut command);
        }
        let mut child = command.spawn()?;
        let group = spawn.cancel.as_ref().map(|_| crate::computer::Group::join(&child));
        std::thread::scope(|scope| {
            if let (Some(bytes), Some(mut input)) = (feed, child.stdin.take()) {
                scope.spawn(move || {
                    let _ = input.write_all(&bytes);
                });
            }
            for (is_err, mut writer) in copies {
                let reader: Option<Box<dyn Read + Send>> = if is_err {
                    child.stderr.take().map(|r| Box::new(r) as Box<dyn Read + Send>)
                } else {
                    child.stdout.take().map(|r| Box::new(r) as Box<dyn Read + Send>)
                };
                if let Some(mut reader) = reader {
                    scope.spawn(move || {
                        let mut buffer = [0u8; 8192];
                        while let Ok(n) = reader.read(&mut buffer) {
                            if n == 0 || writer.write_all(&buffer[..n]).is_err() {
                                break;
                            }
                            let _ = writer.flush();
                        }
                    });
                }
            }
            let status = match (&spawn.cancel, &group) {
                (Some(cancel), Some(group)) => wait_or_cancel(&mut child, cancel, group)?,
                _ => child.wait()?,
            };
            Ok(crate::computer::exit_code(status))
        })
    }
}

/// Waits for a program, ending it and its own programs once `cancel` is set. (Looked at often at first, so a short
/// program isn't kept waiting, then every 20 ms)
fn wait_or_cancel(child: &mut std::process::Child, cancel: &Cancel, group: &crate::computer::Group) -> std::io::Result<std::process::ExitStatus> {
    let mut pause = std::time::Duration::from_micros(250);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if cancel.is_cancelled() {
            group.end(child);
            return child.wait();
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(std::time::Duration::from_millis(20));
    }
}

#[cfg(test)]
pub mod played {
    //! A computer played for the tests: programs are closures, found by name only.

    use super::*;
    use std::collections::HashMap;

    pub type Program = Box<dyn Fn(&Spawn, &mut dyn Read, &mut dyn Write, &mut dyn Write) -> i32 + Send + Sync>;

    /// The played computer: its programs, and what it says of its clock, processes, ports and addresses. Its clock
    /// is 2026-03-05 14:07:09.250 UTC unless set, in a zone an hour behind UTC.
    pub struct Played {
        pub programs: HashMap<String, Program>,
        pub calls: Mutex<Vec<Spawn>>,
        pub started: Mutex<Vec<(Spawn, bool)>>,
        pub stopped: Mutex<Vec<u32>>,
        /// The signals sent: to which process or group, and which signal
        pub signals: Mutex<Vec<(u32, bool, i32)>>,
        pub processes: Mutex<Vec<ProcessInfo>>,
        pub listeners: Vec<Listener>,
        pub addresses: Vec<NetAddress>,
        pub now_ms: std::sync::atomic::AtomicI64,
        pub offset: i32,
        pub pid: u32,
        pub affinities: Mutex<Vec<(u32, u64)>>,
        pub os: &'static str,
        pub host: Option<String>,
        /// Programs found that can't be started, as one whose file isn't a program the computer runs
        pub broken: Vec<String>,
        /// Why the computer won't list its processes, ports or addresses, or say which processors one runs on
        pub refusing: Option<&'static str>,
        /// How long it has been on: a day, 2 hours, 3 minutes and 4.5 seconds unless set
        pub uptime_ms: i64,
        /// The hosts and ports that take a TCP connection, as `host:port`
        pub open_ports: Vec<String>,
        /// Its time zone's name
        pub time_zone: Option<String>,
        /// Its disks' bytes used and free, and its drives (Windows')
        pub disk: (u64, u64),
        pub drive_list: Vec<String>,
        /// Whether this runs as an administrator, who may set the clock
        pub admin: bool,
        /// Its own temporary folder, when not its operating system's usual one (a test's folder, so a file made
        /// there is made on any computer)
        pub temp: Option<String>,
        /// Called each time a command waits (its clock moves on by the wait, at once), as a test presses Ctrl+C
        pub on_sleep: Option<Box<dyn Fn(std::time::Duration) + Send + Sync>>,
        /// The port `free_port` gives
        pub free: u16,
        /// The programs `run` ended because they were cancelled
        pub ended: Mutex<Vec<String>>,
    }

    struct PlayedRun {
        id: u32,
        code: i32,
        out: Vec<u8>,
        err: Vec<u8>,
    }

    impl Running for PlayedRun {
        fn id(&self) -> u32 {
            self.id
        }

        fn wait(&mut self) -> std::io::Result<i32> {
            Ok(self.code)
        }

        fn try_wait(&mut self) -> std::io::Result<Option<i32>> {
            Ok(Some(self.code))
        }

        fn output(&mut self, errors: bool) -> String {
            String::from_utf8_lossy(if errors { &self.err } else { &self.out }).into_owned()
        }
    }

    impl Default for Played {
        fn default() -> Self {
            Self {
                programs: HashMap::new(),
                calls: Mutex::default(),
                started: Mutex::default(),
                stopped: Mutex::default(),
                signals: Mutex::default(),
                processes: Mutex::default(),
                listeners: Vec::new(),
                addresses: Vec::new(),
                now_ms: std::sync::atomic::AtomicI64::new(1_772_719_629_250),
                offset: -60,
                pid: 4000,
                affinities: Mutex::default(),
                // (Linux whichever computer runs the tests, so a test that doesn't say which computer it plays gives
                // the same result on each: 2026-12-10, it was the computer running the tests, so the clipboard and
                // opener tests asked for Linux's programs failed on macOS and Windows)
                os: "linux",
                host: Some(String::from("played-host")),
                broken: Vec::new(),
                refusing: None,
                uptime_ms: 93_784_500,
                open_ports: Vec::new(),
                time_zone: Some(String::from("America/Chicago")),
                disk: (3 << 30, 5 << 30),
                drive_list: Vec::new(),
                admin: false,
                temp: None,
                on_sleep: None,
                free: 49_152,
                ended: Mutex::default(),
            }
        }
    }

    impl Played {
        pub fn with(mut self, name: &str, program: impl Fn(&Spawn, &mut dyn Read, &mut dyn Write, &mut dyn Write) -> i32 + Send + Sync + 'static) -> Self {
            self.programs.insert(name.to_string(), Box::new(program));
            self
        }

        fn refused(&self) -> std::io::Result<()> {
            self.refusing.map_or(Ok(()), |why| Err(std::io::Error::other(why)))
        }

        pub fn calls(&self) -> Vec<Spawn> {
            self.calls.lock().unwrap().clone()
        }

        /// A program found on the PATH that fails to start.
        pub fn broken(mut self, name: &str) -> Self {
            self.broken.push(name.to_string());
            self
        }

        pub fn with_processes(self, processes: Vec<ProcessInfo>) -> Self {
            *self.processes.lock().unwrap() = processes;
            self
        }
    }

    impl System for Played {
        fn find(&self, name: &str, path: &str, cwd: &Path) -> Option<String> {
            if self.programs.contains_key(name) || self.broken.iter().any(|b| b == name) {
                return Some(name.to_string());
            }
            // (A PowerShell script is a file a test put in a folder on its PATH, divided as the played computer does)
            if !name.ends_with(".ps1") || name.contains(['/', '\\']) {
                return None;
            }
            let folders = path.split(if self.os == "windows" { ';' } else { ':' });
            folders.filter(|f| !f.is_empty()).map(|f| cwd.join(f).join(name)).find(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned())
        }

        fn start(&self, spawn: &Spawn, window: bool, io: StartIo) -> std::io::Result<Box<dyn Running>> {
            use std::io::Write as _;
            if self.broken.contains(&spawn.program) {
                return Err(std::io::Error::other("it can't be started"));
            }
            let id = {
                let mut started = self.started.lock().unwrap();
                started.push((spawn.clone(), window));
                5000 + started.len() as u32
            };
            // (A played program runs at once; its output is kept when asked for)
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = match self.programs.get(&spawn.program) {
                Some(program) => program(spawn, &mut std::io::empty(), &mut out, &mut err),
                None => 0,
            };
            if let Some(mut file) = io.out {
                file.write_all(&out)?;
            }
            if let Some(mut file) = io.err {
                file.write_all(&err)?;
            }
            if !io.capture {
                out.clear();
                err.clear();
            }
            Ok(Box::new(PlayedRun { id, code, out, err }))
        }

        fn affinity(&self, _pid: u32) -> std::io::Result<u64> {
            self.refused()?;
            Ok(0b10)
        }

        fn set_affinity(&self, pid: u32, mask: u64) -> std::io::Result<()> {
            self.refused()?;
            self.affinities.lock().unwrap().push((pid, mask));
            Ok(())
        }

        fn now_ms(&self) -> i64 {
            // (Each look at the clock is a millisecond on, so a wait for a time ends)
            self.now_ms.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        }

        fn local_offset(&self, _secs: i64) -> i32 {
            self.offset
        }

        fn pid(&self) -> u32 {
            self.pid
        }

        fn processes(&self) -> std::io::Result<Vec<ProcessInfo>> {
            self.refused()?;
            Ok(self.processes.lock().unwrap().clone())
        }

        fn stop(&self, pid: u32) -> std::io::Result<()> {
            let mut processes = self.processes.lock().unwrap();
            let Some(at) = processes.iter().position(|p| p.id == pid) else {
                return Err(std::io::Error::other(format!("no process {pid}")));
            };
            processes.remove(at);
            self.stopped.lock().unwrap().push(pid);
            Ok(())
        }

        fn signal(&self, id: u32, group: bool, signal: i32) -> std::io::Result<()> {
            if !group && !self.processes.lock().unwrap().iter().any(|p| p.id == id) {
                return Err(std::io::Error::other(format!("no process {id}")));
            }
            self.signals.lock().unwrap().push((id, group, signal));
            Ok(())
        }

        fn listeners(&self) -> std::io::Result<Vec<Listener>> {
            self.refused()?;
            let alive = self.processes.lock().unwrap().iter().map(|p| p.id).collect::<Vec<_>>();
            Ok(self.listeners.iter().filter(|l| alive.contains(&l.pid)).cloned().collect())
        }

        fn addresses(&self) -> std::io::Result<Vec<NetAddress>> {
            self.refused()?;
            Ok(self.addresses.clone())
        }

        fn os(&self) -> &'static str {
            self.os
        }

        fn host_name(&self) -> Option<String> {
            self.host.clone()
        }

        fn temp_folder(&self) -> String {
            self.temp.clone().unwrap_or_else(|| temp_folder_of(self.os).into())
        }

        fn uptime_ms(&self) -> std::io::Result<i64> {
            self.refused()?;
            Ok(self.uptime_ms)
        }

        fn time_zone(&self) -> Option<String> {
            self.time_zone.clone()
        }

        fn disk_space(&self, _path: &Path) -> std::io::Result<(u64, u64)> {
            self.refused()?;
            Ok(self.disk)
        }

        fn drives(&self) -> Vec<String> {
            self.drive_list.clone()
        }

        fn set_time(&self, ms: i64) -> std::io::Result<()> {
            if !self.admin {
                return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "Operation not permitted"));
            }
            self.now_ms.store(ms, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }

        fn tcp_connect(&self, host: &str, port: u16, _timeout: std::time::Duration) -> std::io::Result<()> {
            if self.open_ports.contains(&format!("{host}:{port}")) { Ok(()) } else { Err(std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "refused")) }
        }

        fn sleep(&self, time: std::time::Duration) {
            let ms = i64::try_from(time.as_millis()).unwrap_or(i64::MAX);
            self.now_ms.fetch_add(ms, std::sync::atomic::Ordering::SeqCst);
            if let Some(hook) = &self.on_sleep {
                hook(time);
            }
        }

        fn free_port(&self) -> std::io::Result<u16> {
            self.refused()?;
            Ok(self.free)
        }

        fn run(&self, spawn: &Spawn, stdin: Input, stdout: Output, stderr: Output) -> std::io::Result<i32> {
            self.calls.lock().unwrap().push(spawn.clone());
            if self.broken.contains(&spawn.program) {
                return Err(std::io::Error::other("it can't be started"));
            }
            let program = self.programs.get(&spawn.program).ok_or_else(|| std::io::Error::other("not played"))?;
            let mut input: Box<dyn Read> = match stdin {
                Input::Bytes(bytes) => Box::new(std::io::Cursor::new(bytes)),
                Input::Pipe(p) => Box::new(p),
                Input::File(f) => Box::new(f),
                Input::Inherit | Input::Null => Box::new(std::io::empty()),
            };
            let writer = |output: Output| -> Box<dyn Write> {
                match output {
                    Output::Shared(w) => Box::new(w),
                    Output::Pipe(p) => Box::new(p),
                    Output::File(f) => Box::new(f),
                    Output::Inherit | Output::Null => Box::new(std::io::sink()),
                }
            };
            let (mut out, mut err) = (writer(stdout), writer(stderr));
            let code = program(spawn, &mut input, &mut out, &mut err);
            out.flush()?;
            err.flush()?;
            // (A played program that runs until it's cancelled sees `spawn.cancel` itself: ended so, it's noted, and
            // gives the code a program killed gives)
            if spawn.cancel.as_ref().is_some_and(Cancel::is_cancelled) {
                self.ended.lock().unwrap().push(spawn.program.clone());
                return Ok(137);
            }
            Ok(code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_found_on_the_path_or_by_its_path() {
        // (Found as on Linux, with no extensions and `:` between the PATH's folders, whichever computer runs the
        // tests: 2026-12-10, it asked find_program, which reads this computer's, so on Windows it found /usr/bin/git
        // where the test looked for git.exe)
        let exists = |p: &Path| matches!(p.to_string_lossy().replace('\\', "/").as_str(), "/usr/bin/git" | "/work/tools/run.sh");
        let found = |name: &str| find_with(name, "/none:/usr/bin", Path::new("/work"), &exists, &[String::new()], ':').map(|p| p.replace('\\', "/"));
        assert_eq!(found("git").as_deref(), Some("/usr/bin/git"));
        assert_eq!(found("./tools/run.sh").as_deref(), Some("/work/tools/run.sh"));
        assert_eq!(found("nothing"), None);
    }

    /// On Windows a name with a dot that isn't a program's extension (python3.12) was tried only as it was, so
    /// python3.12.exe on the PATH wasn't found, as Windows and PowerShell find it.
    #[test]
    fn a_windows_name_with_a_dot_is_tried_with_each_extension() {
        let exts: Vec<String> = ["", ".exe", ".cmd"].iter().map(|e| e.to_string()).collect();
        let exists = |p: &Path| matches!(p.to_string_lossy().replace('\\', "/").as_str(), "C:/py/python3.12.exe" | "C:/py/run.cmd" | "C:/py/tool.exe");
        let found = |name: &str| find_with(name, "C:/none;C:/py", Path::new("C:/work"), &exists, &exts, ';').map(|p| p.replace('\\', "/"));
        assert_eq!(found("python3.12").as_deref(), Some("C:/py/python3.12.exe"));
        assert_eq!(found("run").as_deref(), Some("C:/py/run.cmd"));
        assert_eq!(found("tool.exe").as_deref(), Some("C:/py/tool.exe"));
        // (Elsewhere a name is tried only as it is)
        // (Each folder is joined to the name as this computer joins its own paths, so the found path is read with
        // either separator)
        let unix = |p: &Path| p.to_string_lossy().replace('\\', "/") == "/bin/python3.12";
        let found = find_with("python3.12", "/bin", Path::new("/"), &unix, &[String::new()], ':').map(|p| p.replace('\\', "/"));
        assert_eq!(found.as_deref(), Some("/bin/python3.12"));
    }

    #[cfg(unix)]
    #[test]
    fn a_script_needs_no_execute_bit_whatever_its_extension_case() {
        // (Before, only lower case .ps1 and .proxsh were the shell's own scripts here, though running one by name
        // reads its extension in any case, so Tool.PS1 on the PATH wasn't found unless it was executable)
        let dir = crate::testing::temp_dir("own-script-case");
        for name in ["tool.ps1", "Tool.PS1", "build.proxsh", "Build.PROXSH"] {
            std::fs::write(dir.join(name), "echo hi\n").unwrap();
            assert!(is_program(&dir.join(name)), "{name}");
        }
        std::fs::write(dir.join("notes.txt"), "hi\n").unwrap();
        assert!(!is_program(&dir.join("notes.txt")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn captured_output_reads_back_as_text() {
        let captured = Captured::default();
        let mut writer = SharedWriter::new(captured.clone());
        writer.write_all("héllo".as_bytes()).unwrap();
        assert_eq!(captured.text(), "héllo");
    }
}
