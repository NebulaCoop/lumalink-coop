// SPDX-FileCopyrightText: 2026 keepvaibin
// SPDX-License-Identifier: GPL-3.0-only
//! The Setup's own check of the mod SDK it is given (installer/payload.py stage-target): the SDK of the release the
//! Nebula tree is at is taken, in both forms of target.json, and an SDK of another release is refused. The first form of
//! the check compared the target's first release (`min_nebula`, 2.0.0 for every 2.0.x) with the tree's, so no Setup could
//! be made for 2.0.1.
//!
//! Needs Python, as the Setup's build does; without it the test says so and checks nothing.

use std::path::{Path, PathBuf};
use std::process::Command;

fn python() -> Option<&'static str> {
    ["python", "python3"].into_iter().find(|p| Command::new(p).arg("--version").output().is_ok_and(|o| o.status.success()))
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The release of the Nebula tree beside this workspace, as its CMakeLists.txt gives it.
fn release() -> (u32, u32, u32) {
    let text = std::fs::read_to_string(repository().join("nebula/CMakeLists.txt")).unwrap();
    let at = text.find("project(Nebula VERSION ").expect("the tree says its release") + "project(Nebula VERSION ".len();
    let said: String = text[at..].chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let n: Vec<u32> = said.split('.').map(|x| x.parse().unwrap()).collect();
    (n[0], n[1], n[2])
}

/// Stages an SDK that holds `manifest`: whether it is taken, and what the script said.
fn stage(python: &str, manifest: &serde_json::Value) -> (bool, String) {
    let dir = tempfile::tempdir().unwrap();
    let sdk = dir.path().join("sdk");
    std::fs::create_dir_all(sdk.join("luma/sdk")).unwrap();
    std::fs::write(sdk.join("luma/sdk/luma.h"), "/* luma.h */\n").unwrap();
    std::fs::write(sdk.join("luma/game.rows"), "").unwrap();
    std::fs::write(sdk.join("target.json"), manifest.to_string()).unwrap();
    let out = Command::new(python)
        .args(["-X", "utf8"])
        .arg(repository().join("installer/payload.py"))
        .arg("stage-target")
        .arg(&sdk)
        .arg(dir.path().join("payload"))
        .output()
        .unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let id = manifest["id"].as_str().unwrap();
    assert_eq!(out.status.success(), dir.path().join("payload/targets").join(id).join("target.json").is_file(), "{said}");
    (out.status.success(), said)
}

/// The second form of target.json, as installer/export-target-sdk.py writes it for a Nebula of `bundled`.
fn second(first: &str, bundled: &str, store: u32) -> serde_json::Value {
    serde_json::json!({
        "schema": 2, "id": "nebula-test", "display_name": "Nebula test", "nebula_range": format!(">={first} <99.0.0"),
        "min_nebula": first, "bundled_nebula": bundled, "store_schema": { "major": store, "minor": 0 }, "lumacore_api": "1.0",
        "lumakit_version": null, "sdk_dir": "luma/sdk", "names_dir": "luma", "capabilities_file": null
    })
}

#[test]
fn the_setup_takes_the_sdk_of_the_trees_release_and_no_other() {
    let Some(python) = python() else {
        eprintln!("skipped: no Python on the PATH");
        return;
    };
    let store = nebula_import::cook::store::VERSION;
    let (major, minor, patch) = release();
    let (first, own) = (format!("{major}.0.0"), format!("{major}.{minor}.{patch}"));

    let (taken, said) = stage(python, &second(&first, &own, store));
    assert!(taken, "the SDK of {own}, the tree's release: {said}");
    // A later or an earlier release of the same target, and another store version.
    for (bundled, store) in [(format!("{major}.{minor}.{}", patch + 1), store), (format!("{major}.{}.{patch}", minor + 1), store), (own.clone(), store + 1)] {
        let (taken, said) = stage(python, &second(&first, &bundled, store));
        assert!(!taken && said.contains("export the SDK of that release"), "an SDK of {bundled}, store {store}: {said}");
    }
    // The first form has no `bundled_nebula`: its `min_nebula` is its release.
    let form_1 = |release: &str| {
        serde_json::json!({ "id": "nebula-test", "name": "Nebula test", "nebula": format!(">={release} <99.0.0"), "min_nebula": release,
            "store_version": store, "luma_api": 1 })
    };
    let (taken, said) = stage(python, &form_1(&own));
    assert!(taken, "the first form for {own}: {said}");
    assert!(!stage(python, &form_1(&format!("{major}.{minor}.{}", patch + 1))).0);
}
