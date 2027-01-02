// SPDX-FileCopyrightText: 2026 keepvaibin
// SPDX-License-Identifier: GPL-3.0-only
//! LumaLink Setup on a PC where its window cannot stay open: it says why and offers the install without it. 1.0.1
//! ended without a word. The answer here is No: nothing is installed.
#![cfg(windows)]

#[path = "../../lumalink-gui/tests/desktop/mod.rs"]
mod desktop;

#[test]
fn a_setup_that_was_stopped_says_why_and_offers_the_install_without_its_window() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("LumaLink").display().to_string();
    let args = ["--folder", &folder, "--window-stopped", "0xC0000005, driver.dll"];
    let (text, code) = desktop::message_box(env!("CARGO_BIN_EXE_LumaLink-Setup"), &args, temp.path(), 7);
    assert_eq!(code, 0, "{text}");
    let log = temp.path().join("LumaLink-Setup.log");
    for part in ["0xC0000005, driver.dll", env!("CARGO_PKG_VERSION"), &folder, &log.display().to_string()] {
        assert!(text.contains(part), "{part:?} is not in: {text}");
    }
    assert!(std::fs::read_to_string(log).unwrap().contains("answer: no"));
    assert!(!std::path::Path::new(&folder).exists());
}
