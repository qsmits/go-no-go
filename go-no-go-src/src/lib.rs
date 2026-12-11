//! Go/No-Go: requirements kept in the design, checked against what SolidCraft measures.
//!
//! Requirements are kept in the design (the plugin's own data); `check` measures the design
//! through SolidCraft's read commands and judges it. The core (`assertions`, `model`, `eval`)
//! knows nothing about WebAssembly: it talks to SolidCraft through the `Host` trait, so it
//! also runs, and is tested, natively.

pub mod assertions;
pub mod eval;
pub mod iso;
pub mod model;
pub mod print;
pub mod tables;

use serde_json::{Value, json};

/// The requirement lines from an entry's `lines` field: an array, or one string with a
/// requirement per line (`;` also separates).
pub fn split_lines(v: &Value) -> Vec<String> {
    match v {
        Value::Array(a) => a.iter().filter_map(|x| x.as_str()).flat_map(|s| s.split(['\n', ';'])).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
        Value::String(s) => s.split(['\n', ';']).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
        _ => Vec::new(),
    }
}

/// Split the lines into sections: a line `[Name]` starts the requirements for body `Name` (or
/// `[design]`), so one call can set several bodies; lines before the first header belong to
/// `default`. Sections for the same body are merged in order.
pub fn sections(default: &str, lines: Vec<String>) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    let mut current = default.to_string();
    let mut saw_header = false;
    for l in lines {
        let t = l.trim();
        if let Some(name) = t.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
            current = name.trim().to_string();
            saw_header = true;
            if !out.iter().any(|(n, _)| *n == current) {
                out.push((current.clone(), Vec::new()));
            }
            continue;
        }
        match out.iter_mut().find(|(n, _)| *n == current) {
            Some((_, v)) => v.push(l),
            None => out.push((current.clone(), vec![l])),
        }
    }
    if !saw_header && out.is_empty() {
        out.push((default.to_string(), Vec::new()));
    }
    out
}

/// The document after removing requirements: `target` `*` (or `all`) clears every body; with
/// `lines`, only those lines (compared without comments and spaces) go. Returns how many lines went.
pub fn without(doc: &Value, target: &str, lines: Option<Vec<String>>) -> (Value, usize) {
    let mut doc = if doc.is_object() { doc.clone() } else { json!({}) };
    let Some(map) = doc["targets"].as_object_mut() else { return (doc, 0) };
    let norm = |l: &str| assertions::clean(l).map(|c| c.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase());
    let names: Vec<String> = if target == "*" || target.eq_ignore_ascii_case("all") { map.keys().cloned().collect() } else { vec![target.to_string()] };
    let mut removed = 0;
    for name in names {
        let Some(t) = map.get_mut(&name) else { continue };
        let count = t["lines"].as_array().map_or(0, |a| a.len());
        match &lines {
            None => {
                removed += count;
                if has_intent(t) {
                    t["lines"] = json!([]);
                } else {
                    map.remove(&name);
                }
            }
            Some(drop) => {
                let drop: Vec<Option<String>> = drop.iter().map(|l| norm(l)).collect();
                if let Some(arr) = t["lines"].as_array_mut() {
                    arr.retain(|l| !drop.contains(&l.as_str().and_then(norm)));
                    removed += count - arr.len();
                    if arr.is_empty() && !has_intent(t) {
                        map.remove(&name);
                    }
                }
            }
        }
    }
    (doc, removed)
}

/// The intent fields a target can carry besides its lines.
pub const INTENT_KEYS: [&str; 4] = ["process", "material", "up", "nozzle"];

fn has_intent(t: &Value) -> bool {
    INTENT_KEYS.iter().any(|k| !t[*k].is_null())
}

/// The document after `set-intent`: each given field replaces the stored one; `none` (or an
/// empty text) leaves it as it is, `clear` removes it. Returns the target's new record, or what's wrong.
pub fn with_intent(doc: &Value, target: &str, params: &Value) -> Result<Value, String> {
    let mut doc = if doc.is_object() { doc.clone() } else { json!({}) };
    doc["format"] = json!(1);
    if !doc["targets"].is_object() {
        doc["targets"] = json!({});
    }
    let mut t = doc["targets"][target].clone();
    if !t.is_object() {
        t = json!({"process": null, "lines": []});
    }
    let given = |k: &str| params[k].as_str().map(str::trim).filter(|v| !v.is_empty() && *v != "none");
    if let Some(p) = given("process") {
        match p {
            "clear" => t["process"] = Value::Null,
            "machined" | "printed" | "purchased" => t["process"] = json!(p),
            _ => return Err(format!("process `{p}`: machined, printed, purchased, or clear")),
        }
    }
    if let Some(m) = given("material") {
        t["material"] = if m == "clear" { Value::Null } else { json!(m) };
    }
    if let Some(u) = given("up") {
        t["up"] = if u == "clear" {
            Value::Null
        } else {
            json!(print::parse_up(u).ok_or_else(|| format!("up `{u}`: one of +X, -X, +Y, -Y, +Z, -Z (the side facing away from the bed)"))?.1)
        };
    }
    match &params["nozzle"] {
        Value::Number(n) => {
            let n = n.as_f64().unwrap_or(0.0);
            if n == 0.0 {
                // The form's default: leave it.
            } else if (0.1..=2.0).contains(&n) {
                t["nozzle"] = json!(n);
            } else {
                return Err(format!("nozzle {n} mm: give the nozzle diameter, 0.1 to 2 mm"));
            }
        }
        Value::String(v) if v.trim() == "clear" => t["nozzle"] = Value::Null,
        _ => {}
    }
    for k in ["material", "up", "nozzle"] {
        if t[k].is_null() {
            if let Some(o) = t.as_object_mut() {
                o.remove(k);
            }
        }
    }
    doc["targets"][target] = t;
    Ok(doc)
}

/// The new requirements document after `set_requirements`.
pub fn with_target(doc: &Value, target: &str, lines: Vec<String>, process: Option<&str>, append: bool) -> Value {
    let mut doc = if doc.is_object() { doc.clone() } else { json!({}) };
    doc["format"] = json!(1);
    if !doc["targets"].is_object() {
        doc["targets"] = json!({});
    }
    let old = &doc["targets"][target];
    let mut all: Vec<String> = if append { eval::targets_from(&json!({"targets": {target: old.clone()}})).pop().map(|t| t.lines).unwrap_or_default() } else { Vec::new() };
    for l in lines {
        if !all.contains(&l) {
            all.push(l);
        }
    }
    let process = match process {
        Some("none") | Some("") => Value::Null,
        Some(p) => json!(p),
        None => old.get("process").cloned().unwrap_or(Value::Null),
    };
    // Keep the rest of the target's intent (material, print direction, nozzle).
    let mut rec = if old.is_object() { old.clone() } else { json!({}) };
    rec["process"] = process;
    rec["lines"] = json!(all);
    doc["targets"][target] = rec;
    doc
}

/// The panel's summary fields, each short enough for a docked panel (the full headline is in
/// the report): status in words, then requirements, problems, advisories, fits and coverage.
pub fn panel_summary(r: &eval::Report) -> Vec<(&'static str, String)> {
    let status = match r.status() {
        "checks_failed" => "Failed",
        "passed" => "Passed",
        _ => "Needs review",
    };
    let (p, f, u, s, x) = r.counts();
    let total = p + f + u + s;
    let mut req = if total + x == 0 { "none declared".to_string() } else { format!("{p}/{total} passed") };
    for (n, w) in [(f, "failed"), (u, "unsupported"), (s, "skipped"), (x, "unparsed")] {
        if n > 0 {
            req.push_str(&format!(", {n} {w}"));
        }
    }
    let count = |n: usize| if n == 0 { "none".to_string() } else { n.to_string() };
    let open = r.advisories.iter().filter(|a| a.open).count();
    let noted = r.advisories.len() - open;
    let adv = match (open, noted) {
        (0, 0) => "none".to_string(),
        (o, 0) => format!("{o} open"),
        (0, n) => format!("{n} noted"),
        (o, n) => format!("{o} open, {n} noted"),
    };
    let mut cov = format!("not run: {}", r.not_run.join(", "));
    let n = r.unchecked_pairs.len();
    if n > 0 {
        cov = format!("{n} pair{} unchecked; {cov}", if n == 1 { "" } else { "s" });
    }
    vec![
        ("status", status.into()),
        ("requirements", req),
        ("problems", count(r.problems.len())),
        ("advisories", adv),
        ("fits", count(r.fits.len())),
        ("coverage", cov),
    ]
}

/// Table rows for the panel, worst first: failures and problems, then what needs a look
/// (unparsed, unsupported, skipped, open advisories), then noted items, intended fits and passes.
pub fn panel_rows(r: &eval::Report) -> Vec<[String; 4]> {
    let mut rows: Vec<(u8, [String; 4])> = Vec::new();
    for l in r.lines.iter().chain(r.unparsed.iter()) {
        let (rank, status) = match l.outcome {
            eval::Outcome::Pass => (6, "passed"),
            eval::Outcome::Fail => (0, "FAILED"),
            eval::Outcome::Skip => (2, "skipped"),
            eval::Outcome::Unsupported => (2, "unsupported"),
        };
        let (rank, status) = if r.unparsed.iter().any(|u| std::ptr::eq(u, l)) { (1, "unparsed") } else { (rank, status) };
        rows.push((rank, [l.target.clone(), l.src.clone(), status.into(), l.msg.clone()]));
    }
    for p in &r.problems {
        rows.push((0, ["(automatic)".into(), p.kind.clone(), "PROBLEM".into(), p.text.clone()]));
    }
    for a in &r.advisories {
        rows.push(if a.open { (3, ["(automatic)".into(), a.kind.clone(), "advisory".into(), a.text.clone()]) } else { (4, ["(automatic)".into(), a.kind.clone(), "noted".into(), a.text.clone()]) });
    }
    for f in &r.fits {
        rows.push((5, [format!("{} / {}", f.a, f.b), "fit".into(), "intended".into(), format!("overlap {:.2} mm³: {}", f.volume, f.source)]));
    }
    rows.sort_by_key(|(rank, _)| *rank); // stable: keeps the declared order within a rank
    rows.into_iter().map(|(_, row)| row).collect()
}

pub fn spec(thread: &str) -> Result<Value, String> {
    let (d, p) = iso::parse_metric(thread).ok_or_else(|| format!("`{thread}` is not a metric thread I can read (M6, M8x1, M30x0.75)"))?;
    let i = iso::info(d, p);
    let standing = match i.standing {
        iso::Standing::Stock => "stock",
        iso::Standing::Iso261 => "iso261",
        iso::Standing::NonStandard => "non_standard",
    };
    let mut notes = Vec::new();
    match i.standing {
        iso::Standing::Stock => {}
        iso::Standing::Iso261 => notes.push("ISO 261 size, not an everyday stock item: check tap and die availability".to_string()),
        iso::Standing::NonStandard => notes.push(format!("not an ISO 261 thread: taps and dies are special order; nearest standard: {}", iso::nearest_stock(d, p).join(", "))),
    }
    let size = format!("M{}", if d == d.round() { format!("{}", d as i64) } else { format!("{d}") });
    let clearance = tables::CLEARANCE.iter().find(|(k, ..)| *k == size).map(|(_, c, n, l)| json!({"close": c, "normal": n, "loose": l}));
    Ok(json!({
        "spec": i.canon, "nominal_d_mm": d, "pitch_mm": p, "coarse": i.coarse, "standing": standing,
        "tap_drill_mm": i.tap_drill, "minor_d_mm": ((d - 1.0825 * p) * 1000.0).round() / 1000.0,
        "clearance_hole_mm": clearance, "notes": notes,
    }))
}

#[cfg(target_arch = "wasm32")]
mod plugin {
    wit_bindgen::generate!({ path: "wit", world: "panel-plugin" });

    use super::*;
    use craft::plugin::{commands, control};
    use craft::plugin::types::{Datum, FieldFailure, PluginError, Value as Cell};
    use craft::plugin::ui::{self, ButtonSpec, Column, Declarations, DockZone, Field, FieldKind, FormSpec, Layout, Node, PanelSpec, SelectionMode, TableSpec, UiEvent, Widget};

    struct Plugin;

    struct WasmHost {
        calls: u32,
    }

    impl model::Host for WasmHost {
        fn run(&mut self, command: &str, args: &Value) -> Result<Value, String> {
            // Progress for the operations row: the checks make about ten calls on a typical design.
            self.calls += 1;
            control::progress((self.calls as f32 / 12.0).min(0.95), &format!("reading {command}"));
            if control::cancelled() {
                return Err("cancelled".into());
            }
            let reply = commands::run(command, &args.to_string()).map_err(|e| describe(&e))?;
            serde_json::from_str(&reply).map_err(|e| format!("{command}: unreadable reply: {e}"))
        }
    }

    fn describe(e: &PluginError) -> String {
        match e {
            PluginError::CommandFailed(f) => format!("{}: {}", f.command, f.reason),
            PluginError::PermissionDenied(s) | PluginError::LimitExceeded(s) | PluginError::Trap(s) | PluginError::Unsupported(s) => s.clone(),
            PluginError::InvalidInput(f) | PluginError::InvalidManifest(f) => format!("{}: {}", f.field, f.reason),
            PluginError::Cancelled => "cancelled".into(),
        }
    }

    fn invalid(field: &str, reason: impl ToString) -> PluginError {
        PluginError::InvalidInput(FieldFailure { field: field.into(), reason: reason.to_string() })
    }

    fn stored() -> Result<Value, PluginError> {
        let reply: Value = serde_json::from_str(&commands::run("storage.get", "{}")?).map_err(|e| invalid("storage", e))?;
        Ok(reply["document"].clone())
    }

    fn show(report: &eval::Report) -> Result<(), PluginError> {
        let mut cells = vec![
        ];
        for (k, v) in panel_summary(report) {
            cells.push(Datum { path: format!("/summary/{k}"), value: Cell::Text(v) });
        }
        for (i, row) in panel_rows(report).into_iter().enumerate() {
            cells.push(Datum { path: format!("/rows/{i}/id"), value: Cell::Text(format!("r{i}")) });
            for (k, v) in ["target", "check", "status", "detail"].iter().zip(row) {
                cells.push(Datum { path: format!("/rows/{i}/{k}"), value: Cell::Text(v) });
            }
        }
        ui::clear_data("checks")?;
        ui::set_data("checks", &cells)?;
        ui::show_panel("checks", true)
    }

    impl exports::craft::plugin::entry::Guest for Plugin {
        fn execute(entry: String, params: String) -> Result<String, PluginError> {
            let params: Value = serde_json::from_str(&params).map_err(|e| invalid("params", e))?;
            match entry.as_str() {
                "check" => {
                    let doc = stored()?;
                    let targets = eval::targets_from(&doc);
                    let only = params["body"].as_str().filter(|s| !s.is_empty());
                    let report = eval::check(&mut WasmHost { calls: 0 }, &targets, only);
                    show(&report)?;
                    Ok(report.to_json().to_string())
                }
                "set-requirements" => {
                    let target = params["body"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(eval::DESIGN).trim().to_string();
                    let lines = split_lines(&params["lines"]);
                    let parts = sections(&target, lines);
                    // Refuse lines that do not parse now, rather than storing a requirement that can never be checked.
                    let bad: Vec<String> = parts
                        .iter()
                        .flat_map(|(_, ls)| ls.iter())
                        .filter_map(|l| assertions::clean(l).and_then(|c| assertions::parse(&c).err().map(|e| format!("`{c}`: {e}"))))
                        .collect();
                    if !bad.is_empty() {
                        return Err(invalid("lines", bad.join("; ")));
                    }
                    let mut doc = stored()?;
                    let append = params["append"].as_bool().unwrap_or(false);
                    for (name, ls) in &parts {
                        doc = with_target(&doc, name, ls.clone(), params["process"].as_str(), append);
                    }
                    // One storage write: one undo step for every body set here.
                    commands::run("storage.set", &json!({"document": doc}).to_string())?;
                    if parts.len() == 1 {
                        Ok(json!({"target": parts[0].0, "requirements": doc["targets"][&parts[0].0]}).to_string())
                    } else {
                        let set: serde_json::Map<String, Value> = parts.iter().map(|(n, _)| (n.clone(), doc["targets"][n].clone())).collect();
                        Ok(json!({"targets": set}).to_string())
                    }
                }
                "set-intent" => {
                    let target = params["body"].as_str().filter(|s| !s.trim().is_empty()).ok_or_else(|| invalid("body", "name the body"))?.trim().to_string();
                    if target == eval::DESIGN {
                        return Err(invalid("body", "intent belongs to a body, not to `design`"));
                    }
                    let doc = with_intent(&stored()?, &target, &params).map_err(|e| invalid("params", e))?;
                    commands::run("storage.set", &json!({"document": doc}).to_string())?;
                    let rec = doc["targets"][&target].clone();
                    let mut notes = Vec::new();
                    if let Some(m) = rec["material"].as_str() {
                        if rec["process"].as_str() == Some("printed") && print::material(m).is_none() {
                            notes.push(format!("warping is not judged for `{m}`: known print materials are {}", print::known_materials().join(", ")));
                        }
                    }
                    if rec["process"].as_str() == Some("printed") && rec["up"].is_null() {
                        notes.push("no print direction: +Z up is assumed; give `up`".to_string());
                    }
                    Ok(json!({"target": target, "intent": rec, "notes": notes}).to_string())
                }
                "remove-requirements" => {
                    let target = params["body"].as_str().filter(|s| !s.trim().is_empty()).ok_or_else(|| invalid("body", "name the body, `design`, or `*` for all"))?.trim();
                    let only = params["lines"].as_str().filter(|s| !s.trim().is_empty()).map(|_| split_lines(&params["lines"]));
                    let (doc, removed) = without(&stored()?, target, only);
                    commands::run("storage.set", &json!({"document": doc}).to_string())?;
                    Ok(json!({"target": target, "removed_lines": removed, "removed": removed > 0}).to_string())
                }
                "requirements" => {
                    let doc = stored()?;
                    Ok(json!({"targets": if doc["targets"].is_object() { doc["targets"].clone() } else { json!({}) }}).to_string())
                }
                "spec" => {
                    let t = params["thread"].as_str().ok_or_else(|| invalid("thread", "give a thread such as M8x1"))?;
                    spec(t).map(|v| v.to_string()).map_err(|e| invalid("thread", e))
                }
                _ => Err(invalid("entry", format!("no entry `{entry}`"))),
            }
        }
    }

    impl exports::craft::plugin::ui_provider::Guest for Plugin {
        /// Must equal `runtime.ui` in plugin.json.
        fn describe() -> Declarations {
            let text = |key: &str, label: &str| Field { key: key.into(), label: label.into(), kind: FieldKind::Text, choices: vec![], on_change: None };
            let col = |key: &str, label: &str| Column { key: key.into(), label: label.into(), unit: None };
            let nodes = vec![
                Node { widget: Widget::Group(vec![1, 2, 3]) },
                Node { widget: Widget::Toolbar(vec![ButtonSpec { label: "Check".into(), icon: None, entry: "check".into() }]) },
                Node { widget: Widget::Form(FormSpec { bind: "/summary".into(), fields: vec![text("status", "Status"), text("requirements", "Requirements"), text("problems", "Problems"), text("advisories", "Advisories"), text("fits", "Intended fits"), text("coverage", "Coverage")] }) },
                Node {
                    widget: Widget::Table(TableSpec {
                        bind: "/rows".into(),
                        row_id: "id".into(),
                        columns: vec![col("target", "Target"), col("check", "Check"), col("status", "Status"), col("detail", "Detail")],
                        select: SelectionMode::None,
                        on_select: None,
                        on_edit: None,
                    }),
                },
            ];
            let panel = PanelSpec { id: "checks".into(), title: "Checks".into(), zones: vec![DockZone::Right, DockZone::Bottom], layout: Layout { root: 0, nodes } };
            Declarations { ui_version: 1, panels: vec![panel], workspaces: vec![] }
        }

        fn on_event(_event: UiEvent) -> Result<(), PluginError> {
            Ok(())
        }

        fn on_enter(_workspace: String) -> Result<(), PluginError> {
            Ok(())
        }

        fn on_exit(_workspace: String) -> Result<(), PluginError> {
            Ok(())
        }
    }

    export!(Plugin);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_split_on_headers() {
        let l = split_lines(&json!("solids 3; [Plate]; bbox 60 40 12; [design]; no_overlap A B; [Plate]; holes 2"));
        let s = sections("design", l);
        assert_eq!(s[0], ("design".to_string(), vec!["solids 3".to_string(), "no_overlap A B".to_string()]));
        assert_eq!(s[1], ("Plate".to_string(), vec!["bbox 60 40 12".to_string(), "holes 2".to_string()]));
    }

    #[test]
    fn intent_lives_beside_the_lines() {
        let doc = with_target(&json!({}), "Bracket", vec!["single_solid".into()], Some("printed"), false);
        let doc = with_intent(&doc, "Bracket", &json!({"material": "PETG", "up": "-y", "nozzle": 0.6})).unwrap();
        assert_eq!(doc["targets"]["Bracket"], json!({"process": "printed", "material": "PETG", "up": "-Y", "nozzle": 0.6, "lines": ["single_solid"]}));
        // Setting requirements again keeps the intent; removing them keeps the body's record.
        let doc = with_target(&doc, "Bracket", vec!["printable".into()], None, false);
        assert_eq!(doc["targets"]["Bracket"]["material"], "PETG");
        let (doc, n) = without(&doc, "Bracket", None);
        assert_eq!(n, 1);
        assert_eq!(doc["targets"]["Bracket"]["up"], "-Y");
        // `clear` removes a field; a bad direction is refused.
        let doc = with_intent(&doc, "Bracket", &json!({"material": "clear", "process": "none"})).unwrap();
        assert!(doc["targets"]["Bracket"].get("material").is_none());
        assert_eq!(doc["targets"]["Bracket"]["process"], "printed");
        assert!(with_intent(&doc, "Bracket", &json!({"up": "sideways"})).is_err());
        let t = eval::targets_from(&doc).pop().unwrap();
        assert_eq!((t.up.as_deref(), t.nozzle), (Some("-Y"), Some(0.6)));
    }

    #[test]
    fn remove_all_or_some_lines() {
        let doc = json!({"targets": {"Plate": {"lines": ["bbox 60 40 12", "holes 2  # two"]}, "design": {"lines": ["solids 3"]}}});
        let (d, n) = without(&doc, "Plate", Some(vec!["holes   2".into()]));
        assert_eq!(n, 1);
        assert_eq!(d["targets"]["Plate"]["lines"], json!(["bbox 60 40 12"]));
        let (d, n) = without(&doc, "*", None);
        assert_eq!(n, 3);
        assert_eq!(d["targets"], json!({}));
    }
}
