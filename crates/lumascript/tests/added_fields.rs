// SPDX-FileCopyrightText: 2026 keepvaibin
// SPDX-License-Identifier: GPL-3.0-only
//! A service struct that grew at a later minor: a script's literal written for the older struct (without the fields
//! under a `/* 1.N... */` comment) still compiles and those are 0; a field of 1.0 left out is still S0075.

use luma_validate::names::Types;
use lumascript::check::{self, ModFacts, Source};
use lumascript::diag::code;
use lumascript::emit;
use lumascript::game::Game;
use std::collections::HashMap;

const HEADER: &str = r#"#include "luma_services.h"
#define LUMA_TOY_NAME "toy"
#define LUMA_TOY_MAJOR 1u
#define LUMA_TOY_MINOR 2u
typedef struct LumaToyThing {
    uint32_t size;      /* sizeof(LumaToyThing) as the mod was built */
    uint32_t first;     /* 1.0 */
    /* 1.1, read when `size` covers it. */
    uint32_t second;    /* a second number */
    /* 1.2. */
    float third[3];     /* a third */
} LumaToyThing;
typedef struct LumaToyService {
    LumaServiceTable base;
    /* 1.0. Game thread. Puts the thing. LUMA_OK. */
    int32_t (*put)(const LumaMod* mod, const LumaToyThing* thing);
} LumaToyService;
"#;

const GAME: &str = r#"{"types": [], "globals": [], "left_out": []}"#;

fn build(body: &str) -> (Vec<u16>, String) {
    let dir = format!("{}/tests/data/svc", env!("CARGO_MANIFEST_DIR"));
    let mut headers = std::collections::BTreeMap::new();
    headers.insert("luma_services.h".to_string(), std::fs::read_to_string(format!("{dir}/luma_services.h")).unwrap());
    headers.insert("luma_toy.h".to_string(), HEADER.to_string());
    let (services, errors) = lumascript::svc::Services::of_sdk(&headers);
    assert!(errors.is_empty(), "{errors:?}");
    let text = format!("use svc.toy\n\non start {{\n    {body}\n}}\n");
    let (module, d) = lumascript::parse_module(&text);
    assert!(d.is_empty(), "{d:?}");
    let sources = [Source { path: "main".into(), module }];
    let mut game = Game::new(HashMap::new(), Some(Types::from_json(GAME.as_bytes()).unwrap()));
    game.services = services;
    lumascript::on_compiler_stack(|| {
        let checked = check::check(&sources, &[], ModFacts::of_game(&game));
        let errors: Vec<u16> = checked.diags.iter().filter(|(_, d)| !lumascript::diag::is_note(d.code)).map(|(_, d)| d.code).collect();
        if !errors.is_empty() {
            return (errors, String::new());
        }
        let out = emit::emit("small", &sources, &checked, &game).unwrap_or_else(|d| panic!("{d:?}"));
        (errors, out.files.iter().find(|(p, _)| p == "lum/main.c").map(|(_, c)| c.clone()).unwrap())
    })
    .unwrap()
}

#[test]
fn a_literal_may_leave_out_the_fields_a_later_minor_added() {
    let (e, main) = build("toy.put(toy.Thing { first: 7 })");
    assert!(e.is_empty(), "{e:?}");
    // The literal starts zeroed, so what it leaves out is 0.
    assert!(main.contains("= (LumaToyThing){0};"), "{main}");
    let (e, _) = build("toy.put(toy.Thing { first: 7, second: 1, third: vec3(0.0, 0.0, 1.0) })");
    assert!(e.is_empty(), "{e:?}");
    let (e, _) = build("toy.put(toy.Thing { second: 1 })");
    assert_eq!(e, vec![code::FIELD_MISSING]);
}
