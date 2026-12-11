//! The terminal, through the operating systems' own calls (no crates): raw mode while a line is typed, its width,
//! and Ctrl+C, which stops what the shell runs rather than the shell.

use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

static INTERRUPTED: OnceLock<Arc<AtomicBool>> = OnceLock::new();

/// Whether the process's input is a terminal someone types at.
pub fn is_terminal() -> bool {
    use std::io::IsTerminal;
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

#[cfg(unix)]
mod imp {
    use super::*;
    use std::os::raw::{c_int, c_ulong};

    #[cfg(target_os = "macos")]
    mod sys {
        pub type Flag = std::os::raw::c_ulong;
        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct Termios {
            pub iflag: Flag,
            pub oflag: Flag,
            pub cflag: Flag,
            pub lflag: Flag,
            pub cc: [u8; 20],
            pub ispeed: Flag,
            pub ospeed: Flag,
        }
        pub const ICANON: Flag = 0x100;
        pub const ECHO: Flag = 0x8;
        pub const ISIG: Flag = 0x80;
        pub const IEXTEN: Flag = 0x400;
        pub const IXON: Flag = 0x200;
        pub const ICRNL: Flag = 0x100;
        pub const VMIN: usize = 16;
        pub const VTIME: usize = 17;
        pub const TIOCGWINSZ: std::os::raw::c_ulong = 0x4008_7468;
    }

    #[cfg(not(target_os = "macos"))]
    mod sys {
        pub type Flag = std::os::raw::c_uint;
        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct Termios {
            pub iflag: Flag,
            pub oflag: Flag,
            pub cflag: Flag,
            pub lflag: Flag,
            pub line: u8,
            pub cc: [u8; 32],
            pub ispeed: Flag,
            pub ospeed: Flag,
        }
        pub const ICANON: Flag = 0o2;
        pub const ECHO: Flag = 0o10;
        pub const ISIG: Flag = 0o1;
        pub const IEXTEN: Flag = 0o100000;
        pub const IXON: Flag = 0o2000;
        pub const ICRNL: Flag = 0o400;
        pub const VMIN: usize = 6;
        pub const VTIME: usize = 5;
        pub const TIOCGWINSZ: std::os::raw::c_ulong = 0x5413;
    }

    #[repr(C)]
    struct WinSize {
        rows: u16,
        cols: u16,
        x: u16,
        y: u16,
    }

    unsafe extern "C" {
        fn tcgetattr(fd: c_int, termios: *mut sys::Termios) -> c_int;
        fn tcsetattr(fd: c_int, when: c_int, termios: *const sys::Termios) -> c_int;
        fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
        fn signal(signum: c_int, handler: usize) -> usize;
    }

    /// The terminal as it was before raw mode, put back when dropped.
    pub struct RawMode(sys::Termios);

    pub fn raw() -> Option<RawMode> {
        // SAFETY: tcgetattr fills the struct, laid out as the C library's for this platform, for file 0.
        let mut saved: sys::Termios = unsafe { std::mem::zeroed() };
        if unsafe { tcgetattr(0, &mut saved) } != 0 {
            return None;
        }
        let mut raw = saved;
        raw.lflag &= !(sys::ICANON | sys::ECHO | sys::ISIG | sys::IEXTEN);
        raw.iflag &= !(sys::IXON | sys::ICRNL);
        raw.cc[sys::VMIN] = 1;
        raw.cc[sys::VTIME] = 0;
        // SAFETY: as above, with a struct tcgetattr filled.
        if unsafe { tcsetattr(0, 0, &raw) } != 0 {
            return None;
        }
        Some(RawMode(saved))
    }

    /// Typing not shown (for a secret), until dropped.
    pub fn no_echo() -> Option<RawMode> {
        // SAFETY: as raw(), changing only ECHO.
        let mut saved: sys::Termios = unsafe { std::mem::zeroed() };
        if unsafe { tcgetattr(0, &mut saved) } != 0 {
            return None;
        }
        let mut quiet = saved;
        quiet.lflag &= !sys::ECHO;
        if unsafe { tcsetattr(0, 0, &quiet) } != 0 {
            return None;
        }
        Some(RawMode(saved))
    }

    impl Drop for RawMode {
        fn drop(&mut self) {
            // SAFETY: puts back the struct tcgetattr gave.
            unsafe {
                tcsetattr(0, 0, &self.0);
            }
        }
    }

    pub fn width() -> usize {
        let mut size = WinSize { rows: 0, cols: 0, x: 0, y: 0 };
        // SAFETY: TIOCGWINSZ fills a winsize struct for file 1.
        let ok = unsafe { ioctl(1, sys::TIOCGWINSZ, &mut size as *mut WinSize) } == 0;
        if ok && size.cols > 0 { size.cols as usize } else { 80 }
    }

    extern "C" fn on_interrupt(_: c_int) {
        if let Some(flag) = INTERRUPTED.get() {
            flag.store(true, Ordering::SeqCst);
        }
    }

    pub fn catch_interrupts() {
        // SAFETY: the handler only sets an atomic. A program started afterwards has SIGINT as it should (handlers
        // go back to the default when a program starts), so Ctrl+C stops it and leaves the shell.
        unsafe {
            signal(2, on_interrupt as *const () as usize);
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;

    type Handle = isize;
    const STD_INPUT: u32 = -10i32 as u32;
    const STD_OUTPUT: u32 = -11i32 as u32;
    const PROCESSED_INPUT: u32 = 0x1;
    const LINE_INPUT: u32 = 0x2;
    const ECHO_INPUT: u32 = 0x4;
    const VIRTUAL_TERMINAL_INPUT: u32 = 0x200;
    const VIRTUAL_TERMINAL_PROCESSING: u32 = 0x4;

    #[repr(C)]
    #[derive(Default)]
    struct Coord {
        x: i16,
        y: i16,
    }

    #[repr(C)]
    #[derive(Default)]
    struct ScreenInfo {
        size: Coord,
        cursor: Coord,
        attributes: u16,
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
        most: Coord,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(which: u32) -> Handle;
        fn GetConsoleMode(handle: Handle, mode: *mut u32) -> i32;
        fn SetConsoleMode(handle: Handle, mode: u32) -> i32;
        fn GetConsoleScreenBufferInfo(handle: Handle, info: *mut ScreenInfo) -> i32;
        fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
    }

    pub struct RawMode(u32, u32);

    pub fn raw() -> Option<RawMode> {
        // SAFETY: console calls on the process's own standard handles.
        unsafe {
            let (input, output) = (GetStdHandle(STD_INPUT), GetStdHandle(STD_OUTPUT));
            let (mut in_mode, mut out_mode) = (0, 0);
            if GetConsoleMode(input, &mut in_mode) == 0 || GetConsoleMode(output, &mut out_mode) == 0 {
                return None;
            }
            let raw_in = (in_mode & !(LINE_INPUT | ECHO_INPUT | PROCESSED_INPUT)) | VIRTUAL_TERMINAL_INPUT;
            if SetConsoleMode(input, raw_in) == 0 {
                return None;
            }
            SetConsoleMode(output, out_mode | VIRTUAL_TERMINAL_PROCESSING);
            Some(RawMode(in_mode, out_mode))
        }
    }

    /// Typing not shown (for a secret), until dropped.
    pub fn no_echo() -> Option<RawMode> {
        // SAFETY: console calls on the process's own standard handles.
        unsafe {
            let (input, output) = (GetStdHandle(STD_INPUT), GetStdHandle(STD_OUTPUT));
            let (mut in_mode, mut out_mode) = (0, 0);
            if GetConsoleMode(input, &mut in_mode) == 0 {
                return None;
            }
            GetConsoleMode(output, &mut out_mode);
            if SetConsoleMode(input, in_mode & !ECHO_INPUT) == 0 {
                return None;
            }
            Some(RawMode(in_mode, out_mode))
        }
    }

    impl Drop for RawMode {
        fn drop(&mut self) {
            // SAFETY: puts back the modes the console had.
            unsafe {
                SetConsoleMode(GetStdHandle(STD_INPUT), self.0);
                SetConsoleMode(GetStdHandle(STD_OUTPUT), self.1);
            }
        }
    }

    pub fn width() -> usize {
        let mut info = ScreenInfo::default();
        // SAFETY: fills the struct for the process's output.
        let ok = unsafe { GetConsoleScreenBufferInfo(GetStdHandle(STD_OUTPUT), &mut info) } != 0;
        let cols = (info.right - info.left + 1) as i32;
        if ok && cols > 0 { cols as usize } else { 80 }
    }

    unsafe extern "system" fn on_interrupt(_: u32) -> i32 {
        if let Some(flag) = INTERRUPTED.get() {
            flag.store(true, Ordering::SeqCst);
        }
        1
    }

    pub fn catch_interrupts() {
        // SAFETY: the handler only sets an atomic.
        unsafe {
            SetConsoleCtrlHandler(Some(on_interrupt), 1);
        }
    }
}

pub use imp::{no_echo, raw, width};

/// Ctrl+C sets `flag` (which the shell checks) instead of ending the shell; programs it runs get Ctrl+C as usual.
pub fn catch_interrupts(flag: Arc<AtomicBool>) {
    if INTERRUPTED.set(flag).is_ok() {
        imp::catch_interrupts();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_width_is_always_given() {
        // (In a test there's no terminal: the usual width)
        assert!(width() > 0);
    }
}
