// SPDX-FileCopyrightText: 2026 keepvaibin
// SPDX-License-Identifier: GPL-3.0-only
//! A handle parameter whose comment says `` `name` (0: ...) `` may be left out by a script as `none`, the call passing 0;
//! `uint8_t* buf, uint32_t n` with `` the `n` asked for `` is a call that gives `n` bytes back.

use lumascript::svc::Services;
use std::collections::BTreeMap;

const HEADER: &str = r#"
#define LUMA_BOX_NAME "box"
#define LUMA_BOX_MAJOR 1u
#define LUMA_BOX_MINOR 0u
typedef LumaHandle LumaBoxPic;
typedef struct LumaBoxService {
    LumaServiceTable base;
    /* 1.0. Game thread. Shows `icon` (0: none), then `other`. LUMA_OK. */
    int32_t (*show)(const LumaMod* mod, LumaBoxPic icon, LumaBoxPic other);
    /* 1.0. Any thread. Fills `buf` with the `bytes` asked for. LUMA_OK. */
    int32_t (*noise)(const LumaMod* mod, uint8_t* buf, uint32_t bytes);
} LumaBoxService;
"#;

#[test]
fn an_optional_handle_and_asked_bytes() {
    let dir = format!("{}/tests/data/svc", env!("CARGO_MANIFEST_DIR"));
    let mut headers = BTreeMap::new();
    headers.insert("luma_services.h".to_string(), std::fs::read_to_string(format!("{dir}/luma_services.h")).unwrap());
    headers.insert("luma_box.h".to_string(), HEADER.to_string());
    let (services, errors) = Services::of_sdk(&headers);
    assert!(errors.is_empty(), "{errors:?}");
    let forms: Vec<String> = lumascript::check::service_forms(&services).into_iter().filter_map(|f| f.2).collect();
    assert!(forms.iter().any(|f| f.contains("icon: box.Pic?, other: box.Pic)")), "{forms:?}");
    assert!(forms.iter().any(|f| f.contains("box.noise(bytes: u32) -> bytes")), "{forms:?}");
}
