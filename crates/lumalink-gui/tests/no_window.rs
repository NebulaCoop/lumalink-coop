// SPDX-FileCopyrightText: 2026 keepvaibin
// SPDX-License-Identifier: GPL-3.0-only
//! The LumaLink window on a PC where it cannot stay open: it says why and what helps. 1.0.1 ended without a word.
#![cfg(windows)]

mod desktop;

#[test]
fn a_window_that_was_stopped_says_why_and_what_helps() {
    let temp = tempfile::tempdir().unwrap();
    let (text, code) = desktop::message_box(env!("CARGO_BIN_EXE_lumalink-gui"), &["--window-stopped", "0xC0000005, driver.dll"], temp.path(), 2);
    assert_eq!(code, 1, "{text}");
    let log = temp.path().join("LumaLink.log");
    for part in ["0xC0000005, driver.dll", "OpenGL", "lumalink --help", &log.display().to_string()] {
        assert!(text.contains(part), "{part:?} is not in: {text}");
    }
    assert!(std::fs::read_to_string(log).unwrap().contains("0xC0000005, driver.dll"));
}
