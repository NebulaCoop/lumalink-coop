// SPDX-FileCopyrightText: 2026 keepvaibin
// SPDX-License-Identifier: GPL-3.0-only
//! LumaLink's two windows, opened so that one that cannot open says why. Both draw with OpenGL 2, and a PC may have
//! none: no driver from the graphics card's maker, a virtual PC, a remote session, a driver that stops the program. A
//! windowed program has no terminal, so each of these ended it without a word (LumaLink 1.0.1).
//!
//! Every windowed program runs in [`whole`]: a panic anywhere in it is said. [`begin`] starts a log in the temporary
//! folder: the window's libraries' own lines, a panic's words, and what Windows stops the program for; and it knows a
//! last start that ended without any of these. [`window`] runs the window and gives the reason when it did not open or
//! did not last. [`tell`] and [`ask`] are the system's own message boxes (on Windows MessageBoxW, drawn by the system
//! without OpenGL), which the caller says it with.

use eframe::egui;
use lumalink_core::say;
use std::fs::File;
use std::io::Write;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How a program that Windows stopped starts again to say so (a program that has just been stopped can do nothing else
/// safely): this option, then what it was stopped for.
pub const STOPPED: &str = "--window-stopped";

/// The most the log grows to.
const LOG_MOST: usize = 1 << 20;

/// The log's lines that say how a start went on. A log with none of them is of a start that ended without a word.
const OPEN: &str = "the window is open";
const CLOSED: &str = "the window is closed";
const ENDED: &str = "the window ended";
const AGAIN: &str = "started again";

/// How long after a start that ended without a word the next one says so and goes the way without a window.
const RECENT: Duration = Duration::from_secs(600);

struct Log {
    path: PathBuf,
    /// The file, and how much is written.
    file: Mutex<(File, usize)>,
    start: Instant,
}

static LOG: OnceLock<Log> = OnceLock::new();

impl Log {
    fn line(&self, text: &str) {
        let mut file = self.file.lock().unwrap_or_else(|e| e.into_inner());
        if file.1 < LOG_MOST {
            let line = format!("{:8.3} {text}\n", self.start.elapsed().as_secs_f64());
            file.1 += line.len();
            let _ = file.0.write_all(line.as_bytes());
        }
    }
}

/// The window's libraries write their own lines into the log: what a driver offered and what it refused.
struct Libraries;

impl log::Log for Libraries {
    fn enabled(&self, about: &log::Metadata) -> bool {
        let windows = ["eframe", "egui", "glutin", "winit"].iter().any(|name| about.target().starts_with(name));
        about.level() <= if windows { log::Level::Debug } else { log::Level::Warn }
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            note(&format!("{} {}: {}", record.level(), record.target(), record.args()));
        }
    }
    fn flush(&self) {}
}

/// A line in the log, once it has begun.
pub fn note(text: &str) {
    if let Some(log) = LOG.get() {
        log.line(text);
    }
}

/// What the program was stopped for, when this start is the one that says so ([`STOPPED`]).
fn stopped() -> Option<String> {
    let mut args = std::env::args();
    args.find(|a| a == STOPPED)?;
    Some(args.next().unwrap_or_default())
}

/// A whole windowed program, `title`: a panic anywhere in it is said in a message box, and not with `quiet` (a silent
/// install, which only a script reads).
pub fn whole(title: &str, quiet: bool, program: impl FnOnce() -> ExitCode) -> ExitCode {
    catch_unwind(AssertUnwindSafe(program)).unwrap_or_else(|panic| {
        let why = words(panic);
        note(&format!("{ENDED}: {why}"));
        if !quiet {
            tell(title, &format!("{}\n\n{}", say!("LumaLink.Opening.Failed", why = why), details()), false);
        }
        ExitCode::FAILURE
    })
}

/// A panic's words.
fn words(panic: Box<dyn std::any::Any + Send>) -> String {
    match (panic.downcast_ref::<String>(), panic.downcast_ref::<&str>()) {
        (Some(text), _) => text.clone(),
        (_, Some(text)) => text.to_string(),
        _ => "panic".to_string(),
    }
}

/// Of a start whose log is `log` and that ended before its window opened, with nothing to say so: its process. A
/// graphics driver can end the program so that neither it nor Windows gets a word in (__fastfail; a signal).
fn lost(log: &str) -> Option<u32> {
    let process = log.lines().next()?.rsplit_once(", process ")?.1.parse().ok()?;
    (![OPEN, CLOSED, ENDED, AGAIN].iter().any(|told| log.contains(told))).then_some(process)
}

/// Whether the last start, whose log is at `path`, was [`lost`] a moment ago. One that is still opening is not.
fn last_was_lost(path: &Path) -> bool {
    let recent = path.metadata().and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|ago| ago < RECENT));
    recent && std::fs::read(path).is_ok_and(|log| lost(&String::from_utf8_lossy(&log)).is_some_and(|process| !runs(process)))
}

/// Whether the process still runs.
fn runs(process: u32) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, process);
        if handle.is_null() {
            return false;
        }
        let runs = WaitForSingleObject(handle, 0) == WAIT_TIMEOUT;
        CloseHandle(handle);
        runs
    }
    #[cfg(unix)]
    unsafe {
        libc::kill(process as libc::pid_t, 0) == 0
    }
}

/// Starts the log of the program `name` (`<temporary folder>/<name>.log`, a new one each start) and, from here on, has
/// a panic and a stop by Windows leave their words in it. Gives why no window is to be opened now: what the program
/// was stopped for a moment ago.
pub fn begin(name: &str, version: &str) -> Option<String> {
    let path = std::env::temp_dir().join(format!("{name}.log"));
    let again = stopped().or_else(|| last_was_lost(&path).then(|| say!("LumaLink.Opening.Lost")));
    let file = if again.is_some() { File::options().append(true).create(true).open(&path) } else { File::create(&path) };
    if let Ok(file) = file {
        let _ = LOG.set(Log { path, file: Mutex::new((file, 0)), start: Instant::now() });
    }
    note(&format!("{name} {version}, {} {}, {}, process {}", std::env::consts::OS, system_version(), std::env::consts::ARCH, std::process::id()));
    if let Some(why) = &again {
        note(&format!("{AGAIN}: {why}"));
    }
    if log::set_logger(&Libraries).is_ok() {
        log::set_max_level(log::LevelFilter::Debug);
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        note(&format!("{panic}"));
        before(panic);
    }));
    #[cfg(windows)]
    if again.is_none() {
        stop::watch();
    }
    again
}

/// The version of Windows as it is, whatever it tells older programs.
fn system_version() -> String {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
        let mut about = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
        unsafe { windows_sys::Wdk::System::SystemServices::RtlGetVersion(&mut about) };
        format!("{}.{}.{}", about.dwMajorVersion, about.dwMinorVersion, about.dwBuildNumber)
    }
    #[cfg(not(windows))]
    String::new()
}

/// Runs a window until it closes. An error is why it did not open, or what ended it: eframe's reason, or a panic's
/// words. What `create` gives is only made once the window has its OpenGL.
pub fn window(name: &str, options: eframe::NativeOptions, create: impl FnOnce(&egui::Context) -> Box<dyn eframe::App>) -> Result<(), String> {
    let create: eframe::AppCreator = Box::new(|creation| {
        if let Some(gl) = &creation.gl {
            use eframe::glow::{self, HasContext};
            let of = |what| unsafe { gl.get_parameter_string(what) };
            note(&format!("{OPEN}: OpenGL {}, {}", of(glow::VERSION), of(glow::RENDERER)));
        }
        Ok(create(&creation.egui_ctx))
    });
    let ended = match catch_unwind(AssertUnwindSafe(|| eframe::run_native(name, options, create))) {
        Ok(ended) => ended.map_err(|why| why.to_string()),
        Err(panic) => Err(words(panic)),
    };
    note(&match &ended {
        Ok(()) => CLOSED.to_string(),
        Err(why) => format!("{ENDED}: {why}"),
    });
    ended
}

fn dialog(title: &str, text: &str, level: rfd::MessageLevel) -> rfd::MessageDialog {
    note(&format!("message box: {title}\n{text}"));
    eprintln!("{text}");
    rfd::MessageDialog::new().set_title(title).set_description(text).set_level(level)
}

/// Says `text` in the system's message box, and waits until it is read.
pub fn tell(title: &str, text: &str, good: bool) {
    dialog(title, text, if good { rfd::MessageLevel::Info } else { rfd::MessageLevel::Error }).show();
}

/// Asks `text` in the system's message box: whether the answer is Yes.
pub fn ask(title: &str, text: &str) -> bool {
    let yes = dialog(title, text, rfd::MessageLevel::Warning).set_buttons(rfd::MessageButtons::YesNo).show() == rfd::MessageDialogResult::Yes;
    note(if yes { "answer: yes" } else { "answer: no" });
    yes
}

/// What helps a PC whose window did not open: its driver, the command line, and where the log is.
pub fn help() -> String {
    let driver = if cfg!(windows) { say!("LumaLink.Opening.Driver") } else { say!("LumaLink.Opening.DriverOther") };
    format!("{driver}\n\n{}\n\n{}", say!("LumaLink.Opening.CommandLine"), details())
}

/// Where the log is; nothing when it could not be made.
pub fn details() -> String {
    LOG.get().map(|log| say!("LumaLink.Opening.Details", log = log.path.display())).unwrap_or_default()
}

/// Windows stopping the program, as a graphics driver at fault makes it do: nothing of the program can be trusted then,
/// so it is started again with [`STOPPED`] and the reason, and that start says it.
#[cfg(windows)]
mod stop {
    use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Diagnostics::Debug::{SetUnhandledExceptionFilter, EXCEPTION_POINTERS};
    use windows_sys::Win32::System::Environment::GetCommandLineW;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT};
    use windows_sys::Win32::System::Threading::{CreateProcessW, PROCESS_INFORMATION, STARTUPINFOW};

    /// The longest reason: a code and a module's name.
    const REASON: usize = 300;

    /// The command line of the start that says it, made now, as no memory is asked for once the program is stopped: this
    /// one's, [`super::STOPPED`] and room for the reason.
    static AGAIN: AtomicPtr<u16> = AtomicPtr::new(std::ptr::null_mut());
    static SAID: AtomicBool = AtomicBool::new(false);

    pub fn watch() {
        let mut line = Vec::new();
        unsafe {
            let mine = GetCommandLineW();
            let mut at = 0;
            while *mine.add(at) != 0 {
                line.push(*mine.add(at));
                at += 1;
            }
        }
        line.extend(format!(" {} \"", super::STOPPED).encode_utf16());
        line.push(0);
        line.resize(line.len() + REASON, 0);
        AGAIN.store(Box::leak(line.into_boxed_slice()).as_mut_ptr(), Ordering::Release);
        unsafe { SetUnhandledExceptionFilter(Some(stopped)) };
    }

    unsafe extern "system" fn stopped(about: *const EXCEPTION_POINTERS) -> i32 {
        const END_THE_PROGRAM: i32 = 1;
        let again = AGAIN.load(Ordering::Acquire);
        if again.is_null() || SAID.swap(true, Ordering::SeqCst) {
            return END_THE_PROGRAM;
        }
        let record = (*about).ExceptionRecord;
        let mut at = 0;
        while *again.add(at) != 0 {
            at += 1;
        }
        let end = at + REASON - 2;
        let mut put = |unit: u16| {
            if at < end {
                *again.add(at) = unit;
                at += 1;
            }
        };
        "0x".encode_utf16().for_each(&mut put);
        for digit in (0..8).rev() {
            put(b"0123456789ABCDEF"[((*record).ExceptionCode as u32 >> (digit * 4) & 15) as usize].into());
        }
        // The file the fault was in, by its name alone.
        let mut module = std::ptr::null_mut();
        let mut path = [0u16; 260];
        if GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, (*record).ExceptionAddress.cast(), &mut module) != 0 {
            let size = GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) as usize;
            let path = &path[..size.min(path.len())];
            let leaf = path.iter().rposition(|u| *u == u16::from(b'\\')).map_or(0, |slash| slash + 1);
            ", ".encode_utf16().chain(path[leaf..].iter().copied()).for_each(&mut put);
        }
        *again.add(at) = b'"'.into();
        *again.add(at + 1) = 0;
        let start = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..std::mem::zeroed() };
        let mut made: PROCESS_INFORMATION = std::mem::zeroed();
        if CreateProcessW(std::ptr::null(), again, std::ptr::null(), std::ptr::null(), 0, 0, std::ptr::null(), std::ptr::null(), &start, &mut made) != 0 {
            CloseHandle(made.hThread);
            CloseHandle(made.hProcess);
        }
        END_THE_PROGRAM
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each start of a window ends one of two ways: closed, or with its reason. The window's library refuses any thread
    /// but the main one, with a panic, on every system: so a window here cannot open, as on a PC without OpenGL. Setup
    /// makes its App, which begins an update, in `create`: with no window there is none.
    #[test]
    fn a_window_that_cannot_open_gives_its_reason_and_makes_nothing() {
        let made = std::cell::Cell::new(false);
        let why = window("LumaLink test", Default::default(), |_| {
            made.set(true);
            unreachable!()
        });
        assert!(why.as_ref().is_err_and(|why| why.contains("main thread")), "{why:?}");
        assert!(!made.get());
    }

    /// A start's log says how it went on; one that says nothing is of a start that ended without a word, and the next
    /// start says so instead of ending the same way again.
    #[test]
    fn a_start_that_ended_without_a_word_is_known_by_its_log() {
        let first = "   0.000 LumaLink-Setup 1.0.2, windows 10.0.26200, x86_64, process 4321\n";
        assert_eq!(lost(&format!("{first}   0.004 DEBUG eframe: trying to create glutin Display\n")), Some(4321));
        for told in [OPEN, CLOSED, ENDED, AGAIN] {
            assert_eq!(lost(&format!("{first}   0.119 {told}: x\n")), None, "{told}");
        }
        assert_eq!(lost(""), None);
        assert_eq!(lost("another program's log\n"), None);
        // This process runs, so its start may still be opening its window; and one of long ago says nothing of now.
        let log = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(log.path(), format!("x, process {}\n", std::process::id())).unwrap();
        assert!(!last_was_lost(log.path()));
        std::fs::write(log.path(), "x, process 2147483646\n").unwrap();
        assert!(last_was_lost(log.path()));
        log.as_file().set_modified(std::time::SystemTime::now() - RECENT).unwrap();
        assert!(!last_was_lost(log.path()));
    }

    /// Every program of LumaLink that has no terminal says why it ends: it runs in [`whole`], and its window in
    /// [`window`]. A new one, or one that opens its window by itself again, is refused here.
    #[test]
    fn every_windowed_program_ends_with_a_word() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut windowed = 0;
        for file in rust_files(crates).into_iter().filter(|file| !file.ends_with("lumalink-gui/src/opening.rs")) {
            let source = std::fs::read_to_string(&file).unwrap();
            if source.contains("#![cfg_attr(not(debug_assertions), windows_subsystem") {
                windowed += 1;
                assert!(source.contains("opening::whole(") && source.contains("opening::window("), "{}", file.display());
            }
            assert!(!source.contains("eframe::run_native("), "{} opens a window by itself", file.display());
        }
        assert_eq!(windowed, 2, "LumaLink's window and its Setup");
    }

    /// The Rust files under `folder`.
    fn rust_files(folder: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(folder).unwrap().map(Result::unwrap) {
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                out.extend(rust_files(&path));
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
        out
    }
}
