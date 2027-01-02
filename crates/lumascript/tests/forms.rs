// SPDX-FileCopyrightText: 2026 keepvaibin
// SPDX-License-Identifier: GPL-3.0-only
//! The services' forms as `lumalink services --forms` prints them for the services' pages: each one, written as a
//! function that takes its parameters and gives its result, is a program the checker takes with nothing to say. So a
//! page that prints a form prints what a script can write (`LUMA_SDK`, the SDK's headers).

mod common;

use luma_validate::names::Types;
use lumascript::check::{self, ModFacts, Source};
use lumascript::game::Game;
use lumascript::svc::Services;
use std::collections::HashMap;

const GAME: &str = r#"{
  "types": [
    {"kind": "class", "name": "NameObj", "size": 16, "align": 8, "polymorphic": true, "abstract": false, "trivial_copy": false, "trivial_destroy": false, "no_copy": false, "bases": [], "reachable": [], "fields": []},
    {"kind": "class", "name": "LiveActor", "size": 200, "align": 8, "polymorphic": true, "abstract": false, "trivial_copy": false, "trivial_destroy": false, "no_copy": false, "bases": [{"name": "NameObj", "offset": 0, "virtual": false}], "reachable": [], "fields": []}
  ],
  "globals": [],
  "left_out": []
}"#;

fn services() -> Option<Services> {
    let Some(sdk) = common::sdk() else {
        eprintln!("skipped: LUMA_SDK is not set (the SDK's headers)");
        return None;
    };
    let mut headers = std::collections::BTreeMap::new();
    for e in std::fs::read_dir(&sdk).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("luma") && name.ends_with(".h") {
            headers.insert(name, std::fs::read_to_string(e.path()).unwrap());
        }
    }
    let (services, errors) = Services::of_sdk(&headers);
    assert!(errors.is_empty(), "{errors:?}");
    Some(services)
}

/// The parameters of a form, split at its top-level commas.
fn split(params: &str) -> Vec<String> {
    let (mut out, mut depth, mut cur) = (Vec::new(), 0, String::new());
    for c in params.chars() {
        match c {
            '(' | '<' => depth += 1,
            ')' | '>' => depth -= 1,
            _ => {}
        }
        if c == ',' && depth == 0 {
            out.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// A form as a function of the program: `fn f<n>(<parameters>) -> <result> { return <call> }`, a closure
/// (`fn(e: R)`, `fn(e: R)?`) taken as a parameter of its type (`fn(R)`).
fn as_function(n: usize, form: &str) -> String {
    // `wait <call> -> <result>`: in a task, the waited result held as its type.
    if let Some(waited) = form.strip_prefix("wait ") {
        let (call, result) = waited.split_once(") -> ").unwrap_or_else(|| panic!("{form}"));
        let open = call.find('(').unwrap();
        let params = split(&call[open + 1..]);
        let declared: Vec<String> = params.iter().map(|p| format!("p_{p}")).collect();
        let passed: Vec<String> = params.iter().map(|p| format!("p_{}", p.split_once(": ").unwrap().0)).collect();
        return format!("task w{n}({}) {{\n    let r: {result} = wait {}({})\n}}\n", declared.join(", "), &call[..open], passed.join(", "));
    }
    let (call, result) = match form.split_once(") -> ") {
        Some((c, r)) => (format!("{c})"), Some(r)),
        None => (form.to_string(), None),
    };
    let open = call.find('(').unwrap();
    let callee = &call[..open];
    let params = split(&call[open + 1..call.len() - 1]);
    let (mut declared, mut passed) = (Vec::new(), Vec::new());
    for (i, p) in params.iter().enumerate() {
        if let Some(rest) = p.strip_prefix("fn(e: ") {
            let (record, optional) = match rest.strip_suffix(")?") {
                Some(r) => (r, true),
                None => (rest.strip_suffix(')').unwrap(), false),
            };
            declared.push(format!("c{i}: fn({record}){}", if optional { "?" } else { "" }));
            passed.push(format!("c{i}"));
        } else {
            let (name, ty) = p.split_once(": ").unwrap_or_else(|| panic!("{form}: parameter {p}"));
            declared.push(format!("p_{name}: {ty}"));
            passed.push(format!("p_{name}"));
        }
    }
    let call = format!("{callee}({})", passed.join(", "));
    match result {
        Some(r) => format!("fn f{n}({}) -> {r} {{\n    return {call}\n}}\n", declared.join(", ")),
        None => format!("fn f{n}({}) {{\n    {call}\n}}\n", declared.join(", ")),
    }
}

#[test]
fn every_form_is_what_a_script_can_write() {
    let Some(services) = services() else { return };
    let forms = check::service_forms(&services);
    let mut by_service: std::collections::BTreeMap<&str, Vec<&str>> = std::collections::BTreeMap::new();
    for (service, _, form, wait) in &forms {
        for f in form.iter().chain(wait) {
            by_service.entry(service).or_default().push(f);
        }
    }
    assert!(by_service.values().map(Vec::len).sum::<usize>() > 150, "{} forms", forms.len());
    let mut wrong = Vec::new();
    // A form names another service's type through that service's alias (`model.Model` in anim's): the program uses
    // that service too, as a script would.
    let mut by_alias: std::collections::BTreeMap<&str, Vec<&str>> = std::collections::BTreeMap::new();
    for (service, _, _, _) in &forms {
        let list = by_alias.entry(service.rsplit('.').next().unwrap()).or_default();
        if !list.contains(&service.as_str()) {
            list.push(service);
        }
    }
    for (service, list) in &by_service {
        let own = service.rsplit('.').next().unwrap();
        let mut text = format!("use svc.{service}\n");
        for (alias, owners) in &by_alias {
            if *alias != own && owners.len() == 1 && list.iter().any(|f| f.contains(&format!("{alias}."))) {
                text += &format!("use svc.{}\n", owners[0]);
            }
        }
        text += "\n";
        for (n, f) in list.iter().enumerate() {
            text += &as_function(n, f);
        }
        let (module, d) = lumascript::parse_module(&text);
        if !d.is_empty() {
            wrong.push(format!("{service}: {d:?}\n{text}"));
            continue;
        }
        let sources = [Source { path: "main".into(), module }];
        let mut game = Game::new(HashMap::new(), Some(Types::from_json(GAME.as_bytes()).unwrap()));
        game.services = services.clone();
        let said = lumascript::on_compiler_stack(|| {
            let checked = check::check(&sources, &[], ModFacts::of_game(&game));
            checked.diags.iter().filter(|(_, d)| !lumascript::diag::is_note(d.code)).map(|d| format!("{d:?}")).collect::<Vec<_>>()
        })
        .unwrap();
        if !said.is_empty() {
            wrong.push(format!("{service}: {said:?}\n{text}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

#[test]
fn a_form_names_its_closure_by_its_record_and_gives_the_handle() {
    let Some(services) = services() else { return };
    let forms = check::service_forms(&services);
    let form = |s: &str, f: &str| forms.iter().find(|(a, b, _, _)| a == s && b == f).and_then(|(_, _, x, _)| x.clone());
    assert_eq!(
        form("net.local", "tcp_connect").as_deref(),
        Some("local.tcp_connect(host: text, port: u16, fn(e: local.Event)) -> local.Request?")
    );
    assert_eq!(form("draw.view", "create").as_deref(), Some("view.create(w: u32, h: u32, clear: color) -> view.Region"));
    // draw.native is C's alone: no form.
    assert!(forms.iter().filter(|(s, _, _, _)| s == "draw.native").all(|(_, _, f, w)| f.is_none() && w.is_none()));
    // A request closed after its one event: waited in a task, its event's data the result.
    let wait = forms.iter().find(|(a, b, _, _)| a == "fs" && b == "read").and_then(|(_, _, _, w)| w.clone());
    assert_eq!(wait.as_deref(), Some("wait fs.read(path: text) -> bytes?"));
}

/// Every script function Nebula 2.0.0 had (`lumalink services --forms` of its headers) is still there, gives what it
/// gave and takes what it took: a parameter may be optional now, and one more at the end only when it may be left out.
/// A word in a header's comment can change a form, so a script of a mod that built then builds now.
#[test]
fn the_forms_of_2_0_0_still_hold() {
    let Some(services) = services() else { return };
    let forms = check::service_forms(&services);
    let parts = |form: &str| {
        let (head, result) = form.split_once(") -> ").unwrap_or((form.trim_end_matches(')'), ""));
        let (name, params) = head.split_once('(').unwrap();
        (name.to_string(), split(params), result.to_string())
    };
    let mut broken = Vec::new();
    let mut counted = 0;
    for line in include_str!("data/forms-2.0.0.tsv").lines() {
        let row: Vec<&str> = line.split('\t').collect();
        let (kind, service, function, was) = (row[0], row[1], row[2], row[3]);
        counted += 1;
        let now = forms.iter().find(|(s, f, _, _)| s == service && f == function).and_then(|(_, _, form, wait)| if kind == "form" { form.clone() } else { wait.clone() });
        let Some(now) = now else {
            broken.push(format!("gone: {was}"));
            continue;
        };
        let (a, b) = (parts(&was.replace("wait ", "")), parts(&now.replace("wait ", "")));
        let takes = b.1.len() >= a.1.len() && a.1.iter().zip(&b.1).all(|(x, y)| x == y || *y == format!("{x}?")) && b.1[a.1.len().min(b.1.len())..].iter().all(|x| x.ends_with('?') || x.contains('='));
        if a.0 != b.0 || a.2 != b.2 || !takes {
            broken.push(format!("{was}\n    now {now}"));
        }
    }
    assert!(counted == 271, "only {counted} forms read");
    assert!(broken.is_empty(), "{} of {counted} forms changed for scripts written before:\n{}", broken.len(), broken.join("\n"));
}

/// Every struct of a service in Nebula 2.0.0 (its fields as a script names them) still has those fields, and a field it
/// has gained since may be left out of a literal: a script that writes the struct as it was then builds now.
#[test]
fn the_structs_of_2_0_0_still_hold() {
    let Some(services) = services() else { return };
    let mut broken = Vec::new();
    let mut counted = 0;
    for line in include_str!("data/structs-2.0.0.tsv").lines() {
        let row: Vec<&str> = line.split('\t').collect();
        let (service, name, was) = (row[0], row[1], row[2].split(' ').collect::<Vec<_>>());
        counted += 1;
        let Some((face, now)) = services.faces.get(service).and_then(|f| f.structs.get(name).map(|s| (f, s))) else {
            broken.push(format!("gone: {service}.{name}"));
            continue;
        };
        for field in &was {
            if !now.iter().any(|(n, _)| n == field) {
                broken.push(format!("{service}.{name} lost {field}"));
            }
        }
        for (field, _) in now.iter().filter(|(n, _)| !was.contains(&n.as_str())) {
            let may_be_left_out = face.added_fields.get(name).is_some_and(|a| a.contains(field)) || face.field_ptrs.get(name).is_some_and(|p| p.contains_key(field));
            if !may_be_left_out {
                broken.push(format!("{service}.{name} gained {field}, which a literal must give (write it under a `/* 1.N. ... */` comment)"));
            }
        }
    }
    assert!(counted == 56, "only {counted} structs read");
    assert!(broken.is_empty(), "{} breaks in {counted} structs:\n{}", broken.len(), broken.join("\n"));
}
