// SPDX-FileCopyrightText: 2026 keepvaibin
// SPDX-License-Identifier: GPL-3.0-only
//! LumaLink Setup without its window, for a PC that gives it none (lumalink_gui::opening): the same install, asked for
//! and answered in the system's own message boxes. Those need no OpenGL and no graphics driver, so this way works
//! wherever a program can show anything at all.

use crate::install::{self, Progress};
use crate::{open_lumalink, Args};
use lumalink_core::say;
use lumalink_core::update::VERSION;
use lumalink_gui::opening;
use std::process::ExitCode;

/// Installs, updates or removes as `args` say, once the window did not open or did not last (`why`). An update goes on
/// without a question, as its window does.
pub fn run(args: &Args, why: &str) -> ExitCode {
    let title = say!("LumaLink.Setup.Title");
    let stopped = say!("LumaLink.Setup.PlainFailed", why = why);
    let end = |result: anyhow::Result<()>, done: &str| match result {
        Ok(()) => {
            opening::tell(&title, done, true);
            ExitCode::SUCCESS
        }
        Err(error) => {
            opening::tell(&title, &format!("{}\n\n{error:#}\n\n{}", say!("LumaLink.Setup.FailedTitle"), opening::details()), false);
            ExitCode::from(1)
        }
    };
    if args.uninstall {
        let Some(found) = install::installed() else {
            opening::tell(&title, &say!("LumaLink.Setup.NotInstalled"), true);
            return ExitCode::SUCCESS;
        };
        let question = format!("{} {}", say!("LumaLink.Setup.RemoveTitle", version = found.version), say!("LumaLink.Setup.RemoveWhat", folder = found.folder.display()));
        if !opening::ask(&title, &format!("{stopped}\n\n{question}")) {
            return ExitCode::SUCCESS;
        }
        return end(install::uninstall(&found), &say!("LumaLink.Setup.RemovedTitle"));
    }
    let choices = args.choices();
    let update = args.updates();
    if !update && !opening::ask(&title, &format!("{stopped}\n\n{}\n\n{}", say!("LumaLink.Setup.PlainAsk", version = VERSION, folder = choices.folder.display()), opening::details())) {
        return ExitCode::SUCCESS;
    }
    let result = {
        let bar = Bar::new(&title, &say!("LumaLink.Setup.Installing", version = VERSION));
        install::install(&choices, &bar)
    };
    if update && result.is_ok() {
        if args.open {
            open_lumalink(&choices.folder);
        }
        return ExitCode::SUCCESS;
    }
    let done = format!("{} {}\n\n{}", say!("LumaLink.Setup.Done", version = VERSION), say!("LumaLink.Setup.DoneFolder", folder = choices.folder.display()), opening::help());
    end(result, &done)
}

/// The system's own progress window (Windows; elsewhere the install is only waited for). It draws itself in a thread of
/// its own.
struct Bar {
    #[cfg(windows)]
    window: Option<windows::Win32::UI::Shell::IProgressDialog>,
}

/// The install says its progress from the thread that made the bar, the only one that holds it.
unsafe impl Sync for Bar {}

impl Bar {
    #[cfg(windows)]
    fn new(title: &str, what: &str) -> Bar {
        use windows::core::{GUID, HSTRING};
        use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::{IProgressDialog, PROGDLG_NOCANCEL, PROGDLG_NORMAL};
        // CLSID_ProgressDialog, which the bindings do not name.
        const PROGRESS_DIALOG: GUID = GUID::from_u128(0xf8383852_fcd3_11d1_a6b9_006097df5bd4);
        let window = unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            CoCreateInstance::<_, IProgressDialog>(&PROGRESS_DIALOG, None, CLSCTX_INPROC_SERVER).and_then(|w| {
                w.SetTitle(&HSTRING::from(title))?;
                w.SetLine(1, &HSTRING::from(what), false, None)?;
                w.StartProgressDialog(None, None, PROGDLG_NORMAL | PROGDLG_NOCANCEL, None)?;
                Ok(w)
            })
        };
        Bar { window: window.ok() }
    }

    #[cfg(not(windows))]
    fn new(_title: &str, _what: &str) -> Bar {
        Bar {}
    }
}

impl Progress for Bar {
    fn step(&self, _done: u64, _whole: u64) {
        #[cfg(windows)]
        if let Some(window) = &self.window {
            let _ = unsafe { window.SetProgress64(_done, _whole) };
        }
    }
}

impl Drop for Bar {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(window) = &self.window {
            let _ = unsafe { window.StopProgressDialog() };
        }
    }
}
