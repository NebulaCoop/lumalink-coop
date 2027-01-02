// SPDX-FileCopyrightText: 2026 keepvaibin
// SPDX-License-Identifier: GPL-3.0-only
//! Runs a program on a desktop of its own, where nobody sees its windows, and reads the message box it shows.

use std::path::Path;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows_sys::Win32::System::StationsAndDesktops::{CreateDesktopW, EnumDesktopWindows, HDESK};
use windows_sys::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, TerminateProcess, WaitForSingleObject, CREATE_UNICODE_ENVIRONMENT, PROCESS_INFORMATION, STARTUPINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetDlgItem, GetWindowThreadProcessId, PostMessageW, SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_COMMAND, WM_GETTEXT};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The control of a message box that holds its text.
const TEXT: i32 = 0xFFFF;

struct Look {
    process: u32,
    text: Option<(HWND, String)>,
}

unsafe extern "system" fn look(window: HWND, about: LPARAM) -> i32 {
    let about = &mut *(about as *mut Look);
    let mut process = 0;
    GetWindowThreadProcessId(window, &mut process);
    let control = GetDlgItem(window, TEXT);
    if process == about.process && !control.is_null() {
        let mut text = vec![0u16; 4096];
        let mut size = 0usize;
        SendMessageTimeoutW(control, WM_GETTEXT, text.len(), text.as_mut_ptr() as LPARAM, SMTO_ABORTIFHUNG, 5000, &mut size);
        about.text = Some((window, String::from_utf16_lossy(&text[..size.min(text.len())])));
        return 0;
    }
    1
}

/// Starts `program` with `args` and `temp` as its temporary folder, waits for its message box, answers it with the
/// button `answer`, and gives the box's text and the program's exit code.
pub fn message_box(program: &str, args: &[&str], temp: &Path, answer: i32) -> (String, u32) {
    let name = format!("LumaLinkTest{}", std::process::id());
    let desktop: HDESK = unsafe { CreateDesktopW(wide(&name).as_ptr(), std::ptr::null(), std::ptr::null(), 0, 0x1000_0000, std::ptr::null()) };
    assert!(!desktop.is_null(), "{}", std::io::Error::last_os_error());
    let mut line = wide(&format!("\"{program}\" {}", args.iter().map(|a| format!("\"{a}\"")).collect::<Vec<_>>().join(" ")));
    let mut environment = Vec::new();
    for (key, value) in std::env::vars().filter(|(key, _)| !["TEMP", "TMP"].iter().any(|t| key.eq_ignore_ascii_case(t))) {
        environment.extend(wide(&format!("{key}={value}")));
    }
    for key in ["TEMP", "TMP"] {
        environment.extend(wide(&format!("{key}={}", temp.display())));
    }
    environment.push(0);
    let mut on = wide(&name);
    let start = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, lpDesktop: on.as_mut_ptr(), ..Default::default() };
    let mut made = PROCESS_INFORMATION::default();
    let started = unsafe {
        CreateProcessW(std::ptr::null(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, CREATE_UNICODE_ENVIRONMENT, environment.as_ptr().cast(), std::ptr::null(), &start, &mut made)
    };
    assert!(started != 0, "{}", std::io::Error::last_os_error());
    let since = Instant::now();
    let mut about = Look { process: made.dwProcessId, text: None };
    let mut code = 0;
    unsafe {
        while about.text.is_none() && since.elapsed() < Duration::from_secs(60) && WaitForSingleObject(made.hProcess, 50) != 0 {
            EnumDesktopWindows(desktop, Some(look), &mut about as *mut Look as LPARAM);
        }
        if let Some((window, _)) = &about.text {
            PostMessageW(*window, WM_COMMAND, answer as usize, 0);
        }
        if WaitForSingleObject(made.hProcess, 30_000) != 0 {
            TerminateProcess(made.hProcess, 1);
            panic!("the program did not end");
        }
        GetExitCodeProcess(made.hProcess, &mut code);
        CloseHandle(made.hThread);
        CloseHandle(made.hProcess);
    }
    let (_, text) = about.text.unwrap_or_else(|| panic!("no message box; the program ended with {code}"));
    (text, code)
}
