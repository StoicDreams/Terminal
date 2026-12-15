//! What the computer itself is asked, through the operating systems' own calls (no crates): the clock and the local
//! time's offset, processes (listing, stopping, starting), the TCP ports listened on, and the network addresses.
//! `RealSystem` answers with these; tests play a computer instead.

use std::io;

/// A running process.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProcessInfo {
    pub id: u32,
    pub parent: u32,
    /// Its program's name, without `.exe`, as PowerShell's ProcessName
    pub name: String,
    /// Its program's whole path, when it can be read
    pub path: String,
    /// The command it was started with, when it can be read
    pub command_line: String,
}

/// A TCP port listened on.
#[derive(Clone, Debug, PartialEq)]
pub struct Listener {
    pub address: String,
    pub port: u16,
    pub pid: u32,
}

/// One of the computer's network addresses.
#[derive(Clone, Debug, PartialEq)]
pub struct NetAddress {
    pub address: String,
    pub v6: bool,
    pub interface: String,
    pub loopback: bool,
    pub up: bool,
}

pub fn now_ms() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// The program's name as PowerShell's ProcessName gives it: its file name without `.exe`.
fn process_name(exe: &str) -> String {
    let base = exe.rsplit(['/', '\\']).next().unwrap_or(exe);
    base.strip_suffix(".exe").or_else(|| base.strip_suffix(".EXE")).unwrap_or(base).to_string()
}

/// A process id as the computer's calls take one. 0 (on Linux and macOS the caller's own group) and ids too large
/// for them (-1 there is every process) are no process.
#[cfg(any(test, unix))]
fn process_id(pid: u32) -> io::Result<i32> {
    i32::try_from(pid).ok().filter(|p| *p > 0).ok_or_else(|| io::Error::other(format!("no process {pid}")))
}

/// A process's name and parent from its /proc stat: "pid (name) state ppid ...", the name in brackets may itself
/// hold brackets or spaces.
#[cfg(any(test, target_os = "linux"))]
fn stat_parts(stat: &str) -> Option<(&str, u32)> {
    let (open, close) = (stat.find('(')?, stat.rfind(')')?);
    let comm = stat.get(open + 1..close)?;
    let parent = stat[close + 1..].split_whitespace().nth(1).and_then(|p| p.parse().ok()).unwrap_or(0);
    Some((comm, parent))
}

/// The sockets listened on in /proc/net/tcp (or tcp6): each one's inode, address and port.
#[cfg(any(test, target_os = "linux"))]
fn proc_tcp(text: &str, v6: bool) -> Vec<(String, String, u16)> {
    let mut sockets = Vec::new();
    for line in text.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 10 || fields[3] != "0A" {
            continue;
        }
        let Some((addr, port)) = fields[1].split_once(':') else { continue };
        let Ok(port) = u16::from_str_radix(port, 16) else { continue };
        let address = proc_address(addr, v6).unwrap_or_default();
        sockets.push((fields[9].to_string(), address, port));
    }
    sockets
}

/// An address as /proc/net/tcp writes it: hexadecimal, each 32-bit word in the computer's byte order.
#[cfg(any(test, target_os = "linux"))]
fn proc_address(hex: &str, v6: bool) -> Option<String> {
    if hex.len() != if v6 { 32 } else { 8 } {
        return None;
    }
    let words: Option<Vec<u32>> = (0..hex.len() / 8).map(|i| hex.get(i * 8..i * 8 + 8).and_then(|w| u32::from_str_radix(w, 16).ok())).collect();
    let bytes: Vec<u8> = words?.into_iter().flat_map(u32::to_ne_bytes).collect();
    Some(if v6 {
        let mut b = [0u8; 16];
        b.copy_from_slice(&bytes);
        std::net::Ipv6Addr::from(b).to_string()
    } else {
        std::net::Ipv4Addr::new(bytes[0], bytes[1], bytes[2], bytes[3]).to_string()
    })
}

/// A line's first word and the rest, its spaces kept.
#[cfg(any(test, all(unix, not(target_os = "linux"))))]
fn first_word(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_start();
    let end = line.find(char::is_whitespace).unwrap_or(line.len());
    (end > 0).then(|| (&line[..end], line[end..].trim_start()))
}

/// The processes `ps -axww -o pid=,ppid=,comm=` and `ps -axww -o pid=,args=` list (macOS): asked apart, as a
/// program's path (comm) may hold spaces (/Applications/Google Chrome.app/...), which would run into its arguments.
#[cfg(any(test, all(unix, not(target_os = "linux"))))]
fn ps_processes(programs: &str, commands: &str) -> Vec<ProcessInfo> {
    let lines: std::collections::HashMap<u32, String> = commands
        .lines()
        .filter_map(first_word)
        .filter_map(|(id, rest)| Some((id.parse().ok()?, rest.trim_end().to_string())))
        .collect();
    let mut found = Vec::new();
    for line in programs.lines() {
        let Some((id, rest)) = first_word(line) else { continue };
        let Some((parent, path)) = first_word(rest) else { continue };
        let (Ok(id), Ok(parent)) = (id.parse(), parent.parse()) else { continue };
        let path = path.trim_end();
        if path.is_empty() {
            continue;
        }
        found.push(ProcessInfo { id, parent, name: process_name(path), path: path.to_string(), command_line: lines.get(&id).cloned().unwrap_or_default() });
    }
    found
}

/// The ports `lsof -nP -iTCP -sTCP:LISTEN -F pn` lists (macOS): a `p` line names the process, `n` lines its addresses.
#[cfg(any(test, all(unix, not(target_os = "linux"))))]
fn lsof_listeners(text: &str) -> Vec<Listener> {
    let mut found = Vec::new();
    let mut pid = 0;
    for line in text.lines() {
        if let Some(p) = line.strip_prefix('p') {
            pid = p.parse().unwrap_or(0);
        } else if let Some(name) = line.strip_prefix('n')
            && let Some((address, port)) = name.rsplit_once(':')
            && let Ok(port) = port.parse()
        {
            found.push(Listener { address: address.trim_matches(['[', ']']).replace('*', "0.0.0.0"), port, pid });
        }
    }
    found
}

#[cfg(unix)]
mod imp {
    use super::*;
    use std::os::raw::{c_char, c_int, c_long, c_uint, c_void};

    #[repr(C)]
    struct Tm {
        sec: c_int,
        min: c_int,
        hour: c_int,
        mday: c_int,
        mon: c_int,
        year: c_int,
        wday: c_int,
        yday: c_int,
        isdst: c_int,
        gmtoff: c_long,
        zone: *const c_char,
    }

    #[repr(C)]
    struct IfAddrs {
        next: *mut IfAddrs,
        name: *const c_char,
        flags: c_uint,
        addr: *const u8,
        netmask: *const u8,
        ifu: *const u8,
        data: *mut c_void,
    }

    unsafe extern "C" {
        fn localtime_r(time: *const i64, tm: *mut Tm) -> *mut Tm;
        fn kill(pid: c_int, sig: c_int) -> c_int;
        fn getifaddrs(out: *mut *mut IfAddrs) -> c_int;
        fn freeifaddrs(addrs: *mut IfAddrs);
    }

    pub fn local_offset(secs: i64) -> i32 {
        let mut tm = std::mem::MaybeUninit::<Tm>::zeroed();
        // SAFETY: localtime_r writes the struct it's given and reads only `secs`.
        let done = unsafe { localtime_r(&secs, tm.as_mut_ptr()) };
        if done.is_null() {
            return 0;
        }
        // SAFETY: localtime_r succeeded, so it filled the struct.
        (unsafe { tm.assume_init() }.gmtoff / 60) as i32
    }

    pub fn stop(pid: u32) -> io::Result<()> {
        let pid = process_id(pid)?;
        // SAFETY: kill takes plain numbers, and the id is one process's. (SIGKILL, as .NET's Process.Kill sends)
        if unsafe { kill(pid, 9) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    /// Sends a process, or a process group, a signal by its number.
    pub fn signal(id: u32, group: bool, signal: i32) -> io::Result<()> {
        let id = process_id(id)?;
        // SAFETY: kill takes plain numbers; the id is over 0, so it is one process's, or its group's when negative.
        if unsafe { kill(if group { -id } else { id }, signal) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    /// A program run in a process group of its own, which ending it ends whole: it and the programs it started.
    pub struct Group;

    impl Group {
        pub fn prepare(command: &mut std::process::Command) {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }

        pub fn join(_child: &std::process::Child) -> Self {
            Group
        }

        pub fn end(&self, child: &mut std::process::Child) {
            // (The group's id is its first program's; -id signals every program in it)
            if let Ok(pid) = process_id(child.id()) {
                // SAFETY: kill takes plain numbers, and -pid is the group this program leads.
                unsafe { kill(-pid, 9) };
            }
            let _ = child.kill();
        }
    }

    pub fn addresses() -> io::Result<Vec<NetAddress>> {
        let mut list: *mut IfAddrs = std::ptr::null_mut();
        // SAFETY: getifaddrs fills the pointer with a list freed below.
        if unsafe { getifaddrs(&mut list) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let (inet, inet6) = if cfg!(target_os = "macos") { (2u16, 30u16) } else { (2u16, 10u16) };
        let mut found = Vec::new();
        let mut at = list;
        while !at.is_null() {
            // SAFETY: each entry of the list getifaddrs gave is valid until freeifaddrs.
            let entry = unsafe { &*at };
            at = entry.next;
            if entry.addr.is_null() {
                continue;
            }
            // SAFETY: a sockaddr starts with its family (after a length byte on macOS).
            let family = unsafe {
                if cfg!(target_os = "macos") { u16::from(*entry.addr.add(1)) } else { u16::from_ne_bytes([*entry.addr, *entry.addr.add(1)]) }
            };
            let address = if family == inet {
                // SAFETY: an AF_INET sockaddr has its 4 bytes of address at 4.
                let b = unsafe { std::slice::from_raw_parts(entry.addr.add(4), 4) };
                std::net::Ipv4Addr::new(b[0], b[1], b[2], b[3]).to_string()
            } else if family == inet6 {
                // SAFETY: an AF_INET6 sockaddr has its 16 bytes of address at 8.
                let b = unsafe { std::slice::from_raw_parts(entry.addr.add(8), 16) };
                let mut bytes = [0u8; 16];
                bytes.copy_from_slice(b);
                std::net::Ipv6Addr::from(bytes).to_string()
            } else {
                continue;
            };
            // SAFETY: the name is a C string for the list's life.
            let interface = unsafe { std::ffi::CStr::from_ptr(entry.name) }.to_string_lossy().into_owned();
            found.push(NetAddress { address, v6: family == inet6, interface, loopback: entry.flags & 0x8 != 0, up: entry.flags & 0x1 != 0 });
        }
        // SAFETY: the list came from getifaddrs and isn't used after.
        unsafe { freeifaddrs(list) };
        Ok(found)
    }

    #[cfg(target_os = "linux")]
    unsafe extern "C" {
        fn sched_getaffinity(pid: c_int, size: usize, mask: *mut u8) -> c_int;
        fn sched_setaffinity(pid: c_int, size: usize, mask: *const u8) -> c_int;
    }

    #[cfg(target_os = "linux")]
    pub fn affinity(pid: u32) -> io::Result<u64> {
        let mut mask = [0u8; 128];
        // (0 would be this thread's own, and ids past an int every process: neither is the process asked about)
        let pid = process_id(pid)?;
        // SAFETY: the mask holds 128 bytes, as the size says.
        if unsafe { sched_getaffinity(pid, mask.len(), mask.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut first = [0u8; 8];
        first.copy_from_slice(&mask[..8]);
        Ok(u64::from_ne_bytes(first))
    }

    #[cfg(target_os = "linux")]
    pub fn set_affinity(pid: u32, mask: u64) -> io::Result<()> {
        let mut bytes = [0u8; 128];
        bytes[..8].copy_from_slice(&mask.to_ne_bytes());
        let pid = process_id(pid)?;
        // SAFETY: as above.
        if unsafe { sched_setaffinity(pid, bytes.len(), bytes.as_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// (macOS keeps no process to a processor)
    #[cfg(not(target_os = "linux"))]
    pub fn affinity(_pid: u32) -> io::Result<u64> {
        Err(io::Error::other("macOS doesn't keep a process to processors"))
    }

    #[cfg(not(target_os = "linux"))]
    pub fn set_affinity(_pid: u32, _mask: u64) -> io::Result<()> {
        Err(io::Error::other("macOS doesn't keep a process to processors"))
    }

    #[cfg(target_os = "linux")]
    pub fn processes() -> io::Result<Vec<ProcessInfo>> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir("/proc")?.flatten() {
            let Some(id) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
            let dir = entry.path();
            let Ok(stat) = std::fs::read_to_string(dir.join("stat")) else { continue };
            let Some((comm, parent)) = stat_parts(&stat) else { continue };
            let path = std::fs::read_link(dir.join("exe")).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            let command_line = std::fs::read(dir.join("cmdline"))
                .map(|b| b.split(|c| *c == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect::<Vec<_>>().join(" "))
                .unwrap_or_default();
            // (ProcessName is the program's file name, as .NET reads it, which comm cuts at 15 characters)
            let name = if path.is_empty() { comm.to_string() } else { process_name(&path) };
            found.push(ProcessInfo { id, parent, name, path, command_line });
        }
        Ok(found)
    }

    #[cfg(target_os = "linux")]
    pub fn listeners() -> io::Result<Vec<Listener>> {
        // (Sockets listened on, by inode, from /proc/net/tcp and tcp6, then which process has each open)
        let mut sockets = Vec::new();
        for (file, v6) in [("/proc/net/tcp", false), ("/proc/net/tcp6", true)] {
            let Ok(text) = std::fs::read_to_string(file) else { continue };
            sockets.extend(proc_tcp(&text, v6));
        }
        let mut owners = std::collections::HashMap::new();
        for entry in std::fs::read_dir("/proc")?.flatten() {
            let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
            let Ok(fds) = std::fs::read_dir(entry.path().join("fd")) else { continue };
            for fd in fds.flatten() {
                if let Ok(target) = std::fs::read_link(fd.path()) {
                    let target = target.to_string_lossy();
                    if let Some(inode) = target.strip_prefix("socket:[").and_then(|t| t.strip_suffix(']')) {
                        owners.insert(inode.to_string(), pid);
                    }
                }
            }
        }
        Ok(sockets
            .into_iter()
            .map(|(inode, address, port)| Listener { address, port, pid: owners.get(&inode).copied().unwrap_or(0) })
            .collect())
    }

    /// macOS: `ps` and `lsof`, which every Mac has.
    #[cfg(not(target_os = "linux"))]
    pub fn processes() -> io::Result<Vec<ProcessInfo>> {
        let ps = |columns: &str| std::process::Command::new("/bin/ps").args(["-axww", "-o", columns]).output().map(|out| String::from_utf8_lossy(&out.stdout).into_owned());
        Ok(ps_processes(&ps("pid=,ppid=,comm=")?, &ps("pid=,args=")?))
    }

    #[cfg(not(target_os = "linux"))]
    pub fn listeners() -> io::Result<Vec<Listener>> {
        let out = std::process::Command::new("/usr/sbin/lsof").args(["-nP", "-iTCP", "-sTCP:LISTEN", "-F", "pn"]).output()?;
        Ok(lsof_listeners(&String::from_utf8_lossy(&out.stdout)))
    }

}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::c_void;

    type Handle = *mut c_void;

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct SystemTime {
        year: u16,
        month: u16,
        weekday: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        ms: u16,
    }

    #[repr(C)]
    struct ProcessEntry {
        size: u32,
        usage: u32,
        id: u32,
        heap: usize,
        module: u32,
        threads: u32,
        parent: u32,
        priority: i32,
        flags: u32,
        exe: [u16; 260],
    }

    #[repr(C)]
    struct AddrInfo {
        flags: i32,
        family: i32,
        socktype: i32,
        protocol: i32,
        addrlen: usize,
        canonname: *mut i8,
        addr: *const u8,
        next: *mut AddrInfo,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SystemTimeToTzSpecificLocalTime(zone: *const c_void, utc: *const SystemTime, local: *mut SystemTime) -> i32;
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
        fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
        fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        fn TerminateProcess(process: Handle, code: u32) -> i32;
        fn QueryFullProcessImageNameW(process: Handle, flags: u32, name: *mut u16, size: *mut u32) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
        fn GetProcessAffinityMask(process: Handle, mask: *mut usize, system: *mut usize) -> i32;
        fn SetProcessAffinityMask(process: Handle, mask: usize) -> i32;
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> Handle;
        fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        fn TerminateJobObject(job: Handle, code: u32) -> i32;
    }

    /// A program run in a job object of its own, which ending it ends whole: it and the programs it started after
    /// it joined (one started in the moment before can't be reached).
    pub struct Group {
        job: Handle,
    }

    impl Group {
        pub fn prepare(_command: &mut std::process::Command) {}

        pub fn join(child: &std::process::Child) -> Self {
            use std::os::windows::io::AsRawHandle;
            // SAFETY: a new unnamed job, closed when the group is dropped; the child's handle is open while it's held.
            let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if !job.is_null() && unsafe { AssignProcessToJobObject(job, child.as_raw_handle().cast()) } == 0 {
                // SAFETY: created above, and not used after.
                unsafe { CloseHandle(job) };
                return Self { job: std::ptr::null_mut() };
            }
            Self { job }
        }

        pub fn end(&self, child: &mut std::process::Child) {
            if !self.job.is_null() {
                // SAFETY: the job is open until the group is dropped.
                unsafe { TerminateJobObject(self.job, 1) };
            }
            let _ = child.kill();
        }
    }

    impl Drop for Group {
        fn drop(&mut self) {
            if !self.job.is_null() {
                // SAFETY: created in `join`, and not used after.
                unsafe { CloseHandle(self.job) };
            }
        }
    }

    #[link(name = "iphlpapi")]
    unsafe extern "system" {
        fn GetExtendedTcpTable(table: *mut c_void, size: *mut u32, order: i32, family: u32, class: u32, reserved: u32) -> u32;
    }

    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn WSAStartup(version: u16, data: *mut u8) -> i32;
        fn gethostname(name: *mut i8, len: i32) -> i32;
        fn getaddrinfo(node: *const i8, service: *const i8, hints: *const AddrInfo, result: *mut *mut AddrInfo) -> i32;
        fn freeaddrinfo(info: *mut AddrInfo);
    }

    pub fn local_offset(secs: i64) -> i32 {
        let days = secs.div_euclid(86_400);
        let rest = secs.rem_euclid(86_400);
        let (y, m, d) = crate::value::civil_from_days(days);
        let utc = SystemTime { year: y as u16, month: m as u16, weekday: 0, day: d as u16, hour: (rest / 3600) as u16, minute: (rest / 60 % 60) as u16, second: (rest % 60) as u16, ms: 0 };
        let mut local = SystemTime::default();
        // SAFETY: both structs are valid; a null zone is the computer's own.
        if unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) } == 0 {
            return 0;
        }
        let local_secs = crate::clock::days_from_civil(i64::from(local.year), u32::from(local.month), u32::from(local.day)) * 86_400
            + i64::from(local.hour) * 3600
            + i64::from(local.minute) * 60
            + i64::from(local.second);
        ((local_secs - secs) / 60) as i32
    }

    fn wide(text: &[u16]) -> String {
        let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
        String::from_utf16_lossy(&text[..end])
    }

    pub fn processes() -> io::Result<Vec<ProcessInfo>> {
        // SAFETY: a snapshot of the processes (TH32CS_SNAPPROCESS), walked and closed here.
        let snapshot = unsafe { CreateToolhelp32Snapshot(0x2, 0) };
        if snapshot as isize == -1 {
            return Err(io::Error::last_os_error());
        }
        let mut found = Vec::new();
        // SAFETY: zeroed is a valid ProcessEntry; size is set as the call asks.
        let mut entry: ProcessEntry = unsafe { std::mem::zeroed() };
        entry.size = std::mem::size_of::<ProcessEntry>() as u32;
        // SAFETY: the snapshot and entry are valid.
        let mut more = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
        while more {
            let exe = wide(&entry.exe);
            let mut path = String::new();
            // SAFETY: PROCESS_QUERY_LIMITED_INFORMATION; the handle is closed after.
            let process = unsafe { OpenProcess(0x1000, 0, entry.id) };
            if !process.is_null() {
                let mut buffer = [0u16; 1024];
                let mut size = buffer.len() as u32;
                // SAFETY: the buffer holds `size` characters.
                if unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size) } != 0 {
                    path = String::from_utf16_lossy(&buffer[..size as usize]);
                }
                // SAFETY: opened above.
                unsafe { CloseHandle(process) };
            }
            found.push(ProcessInfo { id: entry.id, parent: entry.parent, name: process_name(&exe), path, command_line: String::new() });
            // SAFETY: as above.
            more = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
        }
        // SAFETY: opened above.
        unsafe { CloseHandle(snapshot) };
        Ok(found)
    }

    pub fn stop(pid: u32) -> io::Result<()> {
        // SAFETY: PROCESS_TERMINATE; the handle is closed after.
        let process = unsafe { OpenProcess(0x1, 0, pid) };
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle is open.
        let done = unsafe { TerminateProcess(process, 1) } != 0;
        let error = io::Error::last_os_error();
        // SAFETY: opened above.
        unsafe { CloseHandle(process) };
        if done { Ok(()) } else { Err(error) }
    }

    pub fn affinity(pid: u32) -> io::Result<u64> {
        // SAFETY: PROCESS_QUERY_LIMITED_INFORMATION; closed after.
        let process = unsafe { OpenProcess(0x1000, 0, pid) };
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        let (mut mask, mut system) = (0usize, 0usize);
        // SAFETY: the handle is open and the masks are valid.
        let done = unsafe { GetProcessAffinityMask(process, &mut mask, &mut system) } != 0;
        let error = io::Error::last_os_error();
        // SAFETY: opened above.
        unsafe { CloseHandle(process) };
        if done { Ok(mask as u64) } else { Err(error) }
    }

    pub fn set_affinity(pid: u32, mask: u64) -> io::Result<()> {
        // SAFETY: PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION; closed after.
        let process = unsafe { OpenProcess(0x0200 | 0x1000, 0, pid) };
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle is open.
        let done = unsafe { SetProcessAffinityMask(process, mask as usize) } != 0;
        let error = io::Error::last_os_error();
        // SAFETY: opened above.
        unsafe { CloseHandle(process) };
        if done { Ok(()) } else { Err(error) }
    }

    pub fn listeners() -> io::Result<Vec<Listener>> {
        let mut found = Vec::new();
        // (TCP_TABLE_OWNER_PID_LISTENER, for IPv4 then IPv6)
        for (family, row) in [(2u32, 24usize), (23u32, 56usize)] {
            // (The table may grow between asking its size and reading it: asked again with the size it then needs)
            let mut size = 0u32;
            let mut buffer = Vec::new();
            let mut read = false;
            for _ in 0..8 {
                buffer = vec![0u8; size as usize + 1024];
                size = buffer.len() as u32;
                // SAFETY: the buffer holds `size` bytes.
                match unsafe { GetExtendedTcpTable(buffer.as_mut_ptr().cast(), &mut size, 0, family, 3, 0) } {
                    0 => {
                        read = true;
                        break;
                    }
                    // (ERROR_INSUFFICIENT_BUFFER: `size` is now what it needs)
                    122 => continue,
                    code => return Err(io::Error::from_raw_os_error(code as i32)),
                }
            }
            if !read {
                return Err(io::Error::other("the computer's table of ports kept growing as it was read"));
            }
            let word = |at: usize| u32::from_ne_bytes([buffer[at], buffer[at + 1], buffer[at + 2], buffer[at + 3]]);
            let count = word(0) as usize;
            for i in 0..count {
                let at = 4 + i * row;
                if at + row > buffer.len() {
                    break;
                }
                let (address, port, pid) = if family == 2 {
                    let b = &buffer[at + 4..at + 8];
                    (std::net::Ipv4Addr::new(b[0], b[1], b[2], b[3]).to_string(), word(at + 8), word(at + 20))
                } else {
                    let mut b = [0u8; 16];
                    b.copy_from_slice(&buffer[at..at + 16]);
                    (std::net::Ipv6Addr::from(b).to_string(), word(at + 20), word(at + 52))
                };
                found.push(Listener { address, port: u16::from_be(port as u16), pid });
            }
        }
        Ok(found)
    }

    pub fn addresses() -> io::Result<Vec<NetAddress>> {
        let mut data = [0u8; 512];
        // SAFETY: Winsock 2.2, its data written to the buffer.
        unsafe { WSAStartup(0x0202, data.as_mut_ptr()) };
        let mut name = [0i8; 256];
        // SAFETY: the buffer holds 256 bytes.
        if unsafe { gethostname(name.as_mut_ptr(), 256) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut result: *mut AddrInfo = std::ptr::null_mut();
        // SAFETY: the host name is a C string; the result is freed below.
        if unsafe { getaddrinfo(name.as_ptr(), std::ptr::null(), std::ptr::null(), &mut result) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut found = Vec::new();
        let mut at = result;
        while !at.is_null() {
            // SAFETY: each entry is valid until freeaddrinfo.
            let entry = unsafe { &*at };
            at = entry.next;
            if entry.addr.is_null() {
                continue;
            }
            let address = match entry.family {
                // SAFETY: sockaddr_in's address is at 4, sockaddr_in6's at 8.
                2 => {
                    let b = unsafe { std::slice::from_raw_parts(entry.addr.add(4), 4) };
                    std::net::Ipv4Addr::new(b[0], b[1], b[2], b[3]).to_string()
                }
                23 => {
                    let b = unsafe { std::slice::from_raw_parts(entry.addr.add(8), 16) };
                    let mut bytes = [0u8; 16];
                    bytes.copy_from_slice(b);
                    std::net::Ipv6Addr::from(bytes).to_string()
                }
                _ => continue,
            };
            found.push(NetAddress { address, v6: entry.family == 23, interface: String::new(), loopback: false, up: true });
        }
        // SAFETY: from getaddrinfo, not used after.
        unsafe { freeaddrinfo(result) };
        Ok(found)
    }

}

pub use imp::{addresses, listeners, local_offset, processes, stop};
#[cfg(unix)]
pub use imp::signal;
pub(crate) use imp::Group;

/// A program started without waiting for it: its id, whether it has ended, and (when kept) its output and errors.
pub trait Running: Send {
    fn id(&self) -> u32;

    /// Waits for it to end, giving its exit code.
    fn wait(&mut self) -> io::Result<i32>;

    /// Its exit code when it has ended.
    fn try_wait(&mut self) -> io::Result<Option<i32>>;

    /// What it wrote to its output, or with `errors` its errors, once it has ended (nothing unless kept).
    fn output(&mut self, errors: bool) -> String;
}

struct Child {
    child: std::process::Child,
    out: Option<std::thread::JoinHandle<Vec<u8>>>,
    err: Option<std::thread::JoinHandle<Vec<u8>>>,
    kept: [Option<Vec<u8>>; 2],
    code: Option<i32>,
}

/// A program's exit code: its own, or 128 and the signal that ended it (Linux and macOS), as shells give it.
pub(crate) fn exit_code(status: std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return 128 + signal;
        }
    }
    status.code().unwrap_or(1)
}

impl Running for Child {
    fn id(&self) -> u32 {
        self.child.id()
    }

    fn wait(&mut self) -> io::Result<i32> {
        if let Some(code) = self.code {
            return Ok(code);
        }
        let code = exit_code(self.child.wait()?);
        self.code = Some(code);
        Ok(code)
    }

    fn try_wait(&mut self) -> io::Result<Option<i32>> {
        if self.code.is_none()
            && let Some(status) = self.child.try_wait()?
        {
            self.code = Some(exit_code(status));
        }
        Ok(self.code)
    }

    fn output(&mut self, errors: bool) -> String {
        let at = usize::from(errors);
        if self.kept[at].is_none() {
            let reader = if errors { self.err.take() } else { self.out.take() };
            self.kept[at] = Some(reader.and_then(|r| r.join().ok()).unwrap_or_default());
        }
        String::from_utf8_lossy(self.kept[at].as_deref().unwrap_or_default()).into_owned()
    }
}

/// Where a started program's input, output and errors go: files, kept (read as it writes them, so it never waits on
/// a full pipe), or the shell's own.
#[derive(Default)]
pub struct StartIo {
    pub capture: bool,
    pub input: Option<std::fs::File>,
    pub out: Option<std::fs::File>,
    pub err: Option<std::fs::File>,
}

/// Starts a program without waiting for it, in a window of its own with `window` (Windows).
pub fn start(spawn: &crate::system::Spawn, window: bool, io: StartIo) -> io::Result<Box<dyn Running>> {
    use std::process::Stdio;
    let mut command = std::process::Command::new(&spawn.program);
    command.args(&spawn.args).current_dir(&spawn.cwd).env_clear().envs(spawn.env.iter().cloned());
    command.stdin(io.input.map(Stdio::from).unwrap_or_else(Stdio::null));
    if io.capture {
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
    }
    if let Some(file) = io.out {
        command.stdout(Stdio::from(file));
    }
    if let Some(file) = io.err {
        command.stderr(Stdio::from(file));
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // (CREATE_NEW_CONSOLE, as Start-Process opens a program in a window of its own; CREATE_NO_WINDOW hidden)
        command.creation_flags(if window { 0x10 } else { 0x0800_0000 });
    }
    #[cfg(not(windows))]
    let _ = window;
    let mut child = command.spawn()?;
    let read = |pipe: Option<Box<dyn io::Read + Send>>| {
        pipe.map(|mut p| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                let _ = p.read_to_end(&mut bytes);
                bytes
            })
        })
    };
    let out = read(child.stdout.take().map(|p| Box::new(p) as Box<dyn io::Read + Send>));
    let err = read(child.stderr.take().map(|p| Box::new(p) as Box<dyn io::Read + Send>));
    Ok(Box::new(Child { child, out, err, kept: [None, None], code: None }))
}

/// A process's processor mask (which processors it may run on), as .NET's ProcessorAffinity.
pub fn affinity(pid: u32) -> io::Result<u64> {
    imp::affinity(pid)
}

/// Keeps a process to the processors in a mask.
pub fn set_affinity(pid: u32, mask: u64) -> io::Result<()> {
    imp::set_affinity(pid, mask)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_is_named_by_its_program_without_exe() {
        assert_eq!(process_name("/usr/bin/node"), "node");
        assert_eq!(process_name("C:\\Program Files\\nodejs\\node.exe"), "node");
        assert_eq!(process_name("trunk"), "trunk");
        assert_eq!(process_name("C:\\X\\TOOL.EXE"), "TOOL");
    }

    #[test]
    fn only_one_real_process_is_an_id_to_signal() {
        // (0 is the caller's own group and -1, as u32::MAX reads, every process: signalling either stops far more)
        assert_eq!(process_id(42).unwrap(), 42);
        assert_eq!(process_id(0).unwrap_err().to_string(), "no process 0");
        assert_eq!(process_id(u32::MAX).unwrap_err().to_string(), "no process 4294967295");
        assert_eq!(process_id(1 << 31).unwrap_err().to_string(), "no process 2147483648");
    }

    #[test]
    fn proc_files_are_read_for_processes_and_ports() {
        assert_eq!(stat_parts("123 (my (odd) name) S 45 123 0"), Some(("my (odd) name", 45)));
        assert_eq!(stat_parts("123 (x) S"), Some(("x", 0)));
        assert_eq!(stat_parts("no brackets"), None);
        assert_eq!(stat_parts("1 )x( S 2"), None);
        assert_eq!(stat_parts("1 (x S 2"), None);
        let word = |b: [u8; 4]| format!("{:08X}", u32::from_ne_bytes(b));
        let tcp = format!(
            "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: {}:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 5555 1\n   1: {}:0016 00000000:0000 01 00000000:00000000 00:00000000 00000000  1000        0 6666 1\n   2: short\n   4: nocolon 00000000:0000 0A 0 0 0 0 0 8888\n   3: {}:ZZZZ 00000000:0000 0A 0 0 0 0 0 7777\n",
            word([127, 0, 0, 1]),
            word([10, 0, 0, 2]),
            word([0, 0, 0, 0])
        );
        assert_eq!(proc_tcp(&tcp, false), [("5555".to_string(), "127.0.0.1".to_string(), 8080)]);
        let v6 = format!("{}{}{}{}", word([0, 0, 0, 0]), word([0, 0, 0, 0]), word([0, 0, 0, 0]), word([0, 0, 0, 1]));
        assert_eq!(proc_address(&v6, true).unwrap(), "::1");
        assert_eq!(proc_address("0100007F00", false), None);
        assert_eq!(proc_address("XYZ0007F", false), None);
    }

    #[test]
    fn macos_ps_and_lsof_are_read_for_processes_and_ports() {
        let programs = "    1     0 /sbin/launchd\n  412     1 /usr/bin/node\nheader line\n  x 1 y\n  7 1\n";
        let commands = "    1 /sbin/launchd\n  412 node server.js --port 3000\n";
        let found = ps_processes(programs, commands);
        assert_eq!(found.len(), 2);
        assert_eq!(found[1], ProcessInfo { id: 412, parent: 1, name: "node".into(), path: "/usr/bin/node".into(), command_line: "node server.js --port 3000".into() });
        let lsof = "p412\nn*:3000\nn127.0.0.1:8080\nn[::1]:9000\nnbad\np77\nn10.0.0.1:x\nn10.0.0.1:22\n";
        assert_eq!(
            lsof_listeners(lsof),
            [
                Listener { address: "0.0.0.0".into(), port: 3000, pid: 412 },
                Listener { address: "127.0.0.1".into(), port: 8080, pid: 412 },
                Listener { address: "::1".into(), port: 9000, pid: 412 },
                Listener { address: "10.0.0.1".into(), port: 22, pid: 77 },
            ]
        );
    }

    /// (Stopping no process, and asking about one past an int, fail before the computer is asked)
    #[cfg(unix)]
    #[test]
    fn stopping_no_process_fails() {
        assert_eq!(stop(0).unwrap_err().to_string(), "no process 0");
        assert_eq!(stop(u32::MAX).unwrap_err().to_string(), "no process 4294967295");
    }

    #[cfg(unix)]
    #[test]
    fn a_program_ended_by_a_signal_exits_with_128_and_the_signal() {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(exit_code(std::process::ExitStatus::from_raw(9)), 137);
        assert_eq!(exit_code(std::process::ExitStatus::from_raw(3 << 8)), 3);
    }
}

#[cfg(test)]
mod more_tests {
    use super::*;

    /// A Mac program whose path has a space (/Applications/Google Chrome.app/...) was read as a path cut at the space
    /// and the rest run into its command line, as ps wrote both on one line.
    #[test]
    fn a_macos_programs_path_with_spaces_is_read_whole() {
        let programs = "  501     1 /Applications/Google Chrome.app/Contents/MacOS/Google Chrome\n";
        let commands = "  501 /Applications/Google Chrome.app/Contents/MacOS/Google Chrome --type=gpu\n";
        let found = ps_processes(programs, commands);
        assert_eq!(found[0].path, "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
        assert_eq!(found[0].name, "Google Chrome");
        assert_eq!(found[0].command_line, "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome --type=gpu");
    }

    /// Process 0 asked about on Linux was this shell's own thread, so `proc-affinity --set` with it changed the shell.
    #[cfg(target_os = "linux")]
    #[test]
    fn process_zero_is_no_process_to_keep_to_processors() {
        assert_eq!(affinity(0).unwrap_err().to_string(), "no process 0");
        assert_eq!(set_affinity(0, 1).unwrap_err().to_string(), "no process 0");
        assert!(set_affinity(u32::MAX, 1).is_err() && affinity(u32::MAX).is_err());
    }
}
