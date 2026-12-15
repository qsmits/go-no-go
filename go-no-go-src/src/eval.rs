//! Evaluating requirements and the automatic checks, and writing the report:
//! per-target results, problems, advisories, and one headline.

use crate::assertions::{self, Assertion, FitKind, HoleSpec, PrintSpec, Tol};
use crate::print;
use crate::iso::{self, Standing};
use crate::model::{self, Host, Model, cross, dist_to_line, dot, norm, scale, sub};
use serde_json::{Value, json};
use std::f64::consts::PI;

pub const DESIGN: &str = "design";

/// How much a print finding matters: `Fail` fails `printable`; `Caution` is an open advisory but
/// doesn't fail it; `Info` is worth noting; `Fine` is the measurement behind a pass.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Level {
    Fine,
    Info,
    Caution,
    Fail,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Pass,
    Fail,
    Skip,
    Unsupported,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub target: String,
    pub src: String,
    pub outcome: Outcome,
    pub msg: String,
    /// Restates a size (bbox, volume, solid count) rather than a relation or a feature.
    pub size: bool,
}

#[derive(Clone, Debug)]
pub struct Finding {
    pub kind: String,
    pub text: String,
    /// Advisories only: a noted advisory is shown but not counted as open.
    pub open: bool,
}

#[derive(Clone, Debug)]
pub struct Fit {
    pub a: String,
    pub b: String,
    pub volume: f64,
    pub allowed: f64,
    pub source: String,
}

#[derive(Default)]
pub struct Report {
    pub lines: Vec<Line>,
    pub unparsed: Vec<Line>,
    pub problems: Vec<Finding>,
    pub advisories: Vec<Finding>,
    pub fits: Vec<Fit>,
    pub not_run: Vec<&'static str>,
    pub unchecked_pairs: Vec<String>,
    /// Body pairs the collision check covered (all pairs less the unchecked ones).
    pub pairs_checked: usize,
    /// Print measurements per body (`printable`, or a body declared printed).
    pub print: Vec<(String, Value)>,
}

/// One requirement set: the lines declared for one body, or for the whole design.
#[derive(Clone, Debug)]
pub struct Target {
    pub name: String,
    pub process: Option<String>,
    /// The material, e.g. `PETG` or `6082 aluminium`: printing judges warping by it.
    pub material: Option<String>,
    /// For printing: the direction pointing away from the bed (`+Z`, `-Y` …).
    pub up: Option<String>,
    /// For printing: the nozzle diameter (mm).
    pub nozzle: Option<f64>,
    pub lines: Vec<String>,
}

pub fn targets_from(doc: &Value) -> Vec<Target> {
    let mut out = Vec::new();
    if let Some(map) = doc["targets"].as_object() {
        for (name, t) in map {
            let lines = t["lines"].as_array().into_iter().flatten().filter_map(|l| l.as_str().map(String::from)).collect();
            let text = |k: &str| t[k].as_str().filter(|s| !s.trim().is_empty()).map(String::from);
            out.push(Target { name: name.clone(), process: text("process"), material: text("material"), up: text("up"), nozzle: t["nozzle"].as_f64().filter(|n| *n > 0.0), lines });
        }
    }
    // The design's own lines first, then bodies by name.
    out.sort_by_key(|t| (t.name != DESIGN, t.name.clone()));
    out
}

fn fmt(x: f64) -> String {
    if x.abs() >= 100.0 {
        format!("{x:.1}")
    } else if x.abs() >= 1.0 {
        format!("{x:.2}")
    } else {
        format!("{x:.3}")
    }
}

fn axis_name(a: [f64; 3]) -> String {
    for (i, n) in ['X', 'Y', 'Z'].iter().enumerate() {
        if a[i].abs() >= (5.0f64).to_radians().cos() {
            return n.to_string();
        }
    }
    format!("({:.3},{:.3},{:.3})", a[0], a[1], a[2])
}

fn tol_for(declared: f64, t: Tol, default_pct: f64, floor: f64) -> f64 {
    match t {
        Tol::Default => (default_pct / 100.0 * declared.abs()).max(floor),
        Tol::Pct(p) => (p / 100.0 * declared.abs()).max(floor),
        Tol::Abs(a) => a,
    }
}

/// Whether two bodies are named in either order.
fn same_pair(a: &str, b: &str, x: &str, y: &str) -> bool {
    (a == x && b == y) || (a == y && b == x)
}

pub fn check(host: &mut dyn Host, targets: &[Target], only: Option<&str>) -> Report {
    let mut rep = Report::default();
    let model = model::read(host, true);

    // Parse every line first: `fit` declarations change how collisions are judged.
    let mut parsed: Vec<(String, String, Assertion)> = Vec::new();
    for t in targets {
        if only.is_some_and(|o| o != t.name) {
            continue;
        }
        for raw in &t.lines {
            let Some(src) = assertions::clean(raw) else { continue };
            match assertions::parse(&src) {
                Ok(a) => parsed.push((t.name.clone(), src, a)),
                Err(why) => rep.unparsed.push(Line {
                    target: t.name.clone(),
                    src: src.clone(),
                    outcome: Outcome::Unsupported,
                    msg: format!("declared requirement was not parsed: {why}"),
                    size: false,
                }),
            }
        }
    }
    let declared_fits: Vec<(String, String, FitKind, Option<f64>)> = parsed
        .iter()
        .filter_map(|(_, _, a)| match a {
            Assertion::Fit { a, b, kind, max, .. } => Some((a.clone(), b.clone(), *kind, *max)),
            _ => None,
        })
        .collect();

    let mut ctx = Ctx {
        host,
        model: &model,
        targets,
        declared_fits: &declared_fits,
        nearest_cache: Vec::new(),
        wall_cache: Vec::new(),
        mesh_cache: Vec::new(),
        print_log: Vec::new(),
    };
    for (target, src, a) in &parsed {
        let (outcome, msg) = ctx.eval(target, a);
        rep.lines.push(Line { target: target.clone(), src: src.clone(), outcome, msg, size: a.is_size() });
    }
    automatic(&mut ctx, &mut rep);
    let with_printable: Vec<&str> = parsed.iter().filter(|(_, _, a)| matches!(a, Assertion::Printable(_))).map(|(t, _, _)| t.as_str()).collect();
    print_advisories(&mut ctx, &mut rep, &with_printable, only);
    rep.print = std::mem::take(&mut ctx.print_log);
    let walls = parsed.iter().any(|(_, _, a)| matches!(a, Assertion::MinWall(_) | Assertion::Printable(_)))
        || targets.iter().any(|t| t.process.as_deref() == Some("printed"));
    rep.not_run = if walls { vec!["section area", "snap fits"] } else { vec!["wall thickness", "section area", "snap fits"] };
    rep
}

/// For every body declared printed (and not already judged by a `printable` requirement): the
/// same print checks, as advisories. Machined bodies are left to a machining check.
fn print_advisories(ctx: &mut Ctx, rep: &mut Report, judged: &[&str], only: Option<&str>) {
    let printed: Vec<String> = ctx
        .targets
        .iter()
        .filter(|t| t.name != DESIGN && t.process.as_deref() == Some("printed") && !judged.contains(&t.name.as_str()))
        .filter(|t| only.is_none_or(|o| o == t.name))
        .map(|t| t.name.clone())
        .collect();
    for body in printed {
        if ctx.body(&body).is_none() {
            continue;
        }
        let spec = PrintSpec {
            supports: false,
            enclosed: false,
            overhang_deg: print::DEFAULT_OVERHANG_DEG,
            max_overhang_mm2: print::DEFAULT_MAX_OVERHANG_MM2,
            bed: None,
        };
        for (kind, level, text) in ctx.print_findings(&body, &spec) {
            if level != Level::Fine {
                rep.advisories.push(Finding { kind: kind.into(), text: format!("{body} (printed): {text}"), open: matches!(level, Level::Caution | Level::Fail) });
            }
        }
    }
}

struct Ctx<'a> {
    host: &'a mut dyn Host,
    model: &'a Model,
    targets: &'a [Target],
    mesh_cache: Vec<(String, Result<model::Mesh, String>)>,
    print_log: Vec<(String, Value)>,
    declared_fits: &'a [(String, String, FitKind, Option<f64>)],
    nearest_cache: Vec<(String, String, Option<f64>)>,
    wall_cache: Vec<(String, Result<Option<(f64, [f64; 3], usize)>, String>)>,
}

impl Ctx<'_> {
    fn body(&self, name: &str) -> Option<&model::Body> {
        self.model.bodies.iter().find(|b| b.name == name)
    }

    fn overlap(&self, a: &str, b: &str) -> f64 {
        self.model.overlaps.iter().filter(|o| same_pair(&o.a, &o.b, a, b)).map(|o| o.volume).sum()
    }

    /// A requirement naming a body that does not exist is not failed: it is pending (written
    /// before the body is built), or left over from a body since renamed or deleted.
    fn missing(&self, names: &[&str]) -> Option<String> {
        let missing: Vec<&str> = names.iter().copied().filter(|n| self.body(n).is_none()).collect();
        (!missing.is_empty()).then(|| {
            let known: Vec<&str> = self.model.bodies.iter().map(|b| b.name.as_str()).collect();
            let spaced = missing.iter().any(|m| known.iter().any(|k| k.contains(' ') && k.starts_with(m)));
            let known = if known.is_empty() { "none yet".to_string() } else { known.join(", ") };
            let known = if spaced { format!("{known}. Names with spaces go in double quotes: \"Base Plate\"") } else { known };
            format!(
                "pending: no body named {} yet. If it was renamed or deleted, update or remove this requirement (remove-requirements). Bodies: {}",
                missing.join(", "),
                known
            )
        })
    }

    /// Nearest distance between two bodies, from SolidCraft's clearance command.
    fn distance(&mut self, a: &str, b: &str) -> Result<f64, String> {
        if let Some((_, _, d)) = self.nearest_cache.iter().find(|(x, y, _)| same_pair(x, y, a, b)) {
            return d.ok_or_else(|| "distance unavailable".to_string());
        }
        let r = self.host.run("inspect.clearance", &json!({"bodies": [a], "against": [b], "nearest": 1}))?;
        let mut d = r["nearest"][a].as_array().and_then(|v| v.first()).and_then(|x| x["distance_mm"].as_f64());
        if r["overlaps"].as_array().is_some_and(|v| !v.is_empty()) {
            d = Some(0.0);
        }
        self.nearest_cache.push((a.into(), b.into(), d));
        d.ok_or_else(|| {
            let why = r["unchecked"].as_array().and_then(|v| v.first()).map(|u| u["reason"].to_string()).unwrap_or_default();
            format!("SolidCraft could not measure the distance {why}")
        })
    }

    fn eval(&mut self, target: &str, a: &Assertion) -> (Outcome, String) {
        use Outcome::*;
        let design = target == DESIGN;
        if !design {
            if let Some(m) = self.missing(&[target]) {
                return (Skip, m);
            }
        }
        match a {
            Assertion::Unsupported { kind, why } => (Unsupported, format!("`{kind}` not checked here: {why}")),
            Assertion::SingleSolid => {
                if design {
                    let n = self.model.bodies.len();
                    if n == 1 { (Pass, "1 body".into()) } else { (Fail, format!("{n} bodies, expected 1")) }
                } else {
                    let b = self.body(target).unwrap();
                    let shells = b.shells.unwrap_or(1);
                    if b.closed && shells == 1 {
                        (Pass, "one closed solid".into())
                    } else if !b.closed {
                        (Fail, "the body is not closed (not watertight)".into())
                    } else {
                        (Fail, format!("{shells} shells in one body"))
                    }
                }
            }
            Assertion::Solids(n) => {
                let got = if design { self.model.bodies.len() as u64 } else { self.body(target).unwrap().shells.unwrap_or(1) };
                if got == *n { (Pass, format!("{got}")) } else { (Fail, format!("measured {got}, expected {n}")) }
            }
            Assertion::Bbox { dims, tol } => {
                let size = if design {
                    if self.model.bodies.is_empty() {
                        return (Fail, "the design has no bodies".into());
                    }
                    let mut lo = [f64::INFINITY; 3];
                    let mut hi = [f64::NEG_INFINITY; 3];
                    for b in &self.model.bodies {
                        for i in 0..3 {
                            lo[i] = lo[i].min(b.min[i]);
                            hi[i] = hi[i].max(b.max[i]);
                        }
                    }
                    [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]]
                } else {
                    self.body(target).unwrap().size()
                };
                let mut bad = Vec::new();
                for i in 0..3 {
                    let t = tol_for(dims[i], *tol, 5.0, 0.5);
                    if (size[i] - dims[i]).abs() > t {
                        bad.push(format!("{} {} (expected {} ± {})", ['X', 'Y', 'Z'][i], fmt(size[i]), fmt(dims[i]), fmt(t)));
                    }
                }
                let measured = format!("{} × {} × {}", fmt(size[0]), fmt(size[1]), fmt(size[2]));
                if bad.is_empty() { (Pass, format!("measured {measured}")) } else { (Fail, format!("measured {measured}: {}", bad.join(", "))) }
            }
            Assertion::Volume { v, tol } => {
                let got = if design {
                    if self.model.bodies.iter().any(|b| b.volume.is_none()) {
                        return (Fail, "volume unavailable: a body is not closed".into());
                    }
                    self.model.bodies.iter().filter_map(|b| b.volume).sum()
                } else {
                    match self.body(target).unwrap().volume {
                        Some(x) => x,
                        None => return (Fail, "volume unavailable: the body is not closed".into()),
                    }
                };
                let t = tol_for(*v, *tol, 10.0, 0.0);
                let pct = (got - v) / v * 100.0;
                let msg = format!("measured {} mm³, expected {} ± {} ({:+.1} %)", fmt(got), fmt(*v), fmt(t), pct);
                if (got - v).abs() <= t { (Pass, msg) } else { (Fail, msg) }
            }
            Assertion::Holes(n) => {
                if !self.model.holes_ok {
                    return (Skip, "hole list unavailable".into());
                }
                let got = self.model.holes.iter().filter(|h| h.body == target && h.slot_len.is_none()).count() as u64;
                if got == *n { (Pass, format!("{got} holes")) } else { (Fail, format!("{got} holes, expected {n}: {}", self.hole_list(target))) }
            }
            Assertion::Hole(spec) => self.hole(target, spec),
            Assertion::Thread { d, p, female, depth_min, count } => self.thread(target, *d, *p, *female, *depth_min, *count),
            Assertion::NoOverlap { a, b } => {
                if let Some(m) = self.missing(&[a, b]) {
                    return (Skip, m);
                }
                if !self.model.interference_ok {
                    return (Skip, "interference check unavailable".into());
                }
                let v = self.overlap(a, b);
                if v <= 0.01 { (Pass, "no overlap".into()) } else { (Fail, format!("overlap {} mm³", fmt(v))) }
            }
            Assertion::Contact { a, b, min_volume } => {
                if let Some(m) = self.missing(&[a, b]) {
                    return (Skip, m);
                }
                if !self.model.interference_ok {
                    return (Skip, "interference check unavailable".into());
                }
                let v = self.overlap(a, b);
                let msg = format!("overlap {} mm³, need ≥ {}", fmt(v.max(0.0)), fmt(*min_volume));
                if v >= *min_volume {
                    (Pass, msg)
                } else {
                    (Fail, format!("{msg}. `contact` means the parts overlap (share material); for parts that only touch, write `seated {a} {b}`"))
                }
            }
            Assertion::Clearance { a, b, min } => {
                if let Some(m) = self.missing(&[a, b]) {
                    return (Skip, m);
                }
                match self.distance(a, b) {
                    Ok(d) => {
                        let msg = format!("nearest gap {} mm, need ≥ {}", fmt(d), fmt(*min));
                        if d + 1e-9 >= *min { (Pass, msg) } else { (Fail, msg) }
                    }
                    Err(e) => (Skip, e),
                }
            }
            Assertion::Seated { a, b, gap } => {
                if let Some(m) = self.missing(&[a, b]) {
                    return (Skip, m);
                }
                let v = self.overlap(a, b);
                if v > 0.01 {
                    return (Fail, format!("overlap {} mm³: the parts pass into each other", fmt(v)));
                }
                match self.distance(a, b) {
                    Ok(d) => {
                        let msg = format!("gap {} mm, seated within {}", fmt(d), fmt(*gap));
                        if d <= *gap { (Pass, msg) } else { (Fail, msg) }
                    }
                    Err(e) => (Skip, e),
                }
            }
            Assertion::Fit { a, b, kind, max, reason } => {
                if let Some(m) = self.missing(&[a, b]) {
                    return (Skip, m);
                }
                let v = self.overlap(a, b);
                let mut why = reason.as_ref().map(|r| format!(" ({r})")).unwrap_or_default();
                if *kind == FitKind::Thread && !self.model.threads.iter().any(|t| t.body == *a || t.body == *b) {
                    why.push_str(" [the thread is not modelled: add a thread feature so its size and fit are checked too]");
                }
                match max {
                    Some(m) if v > *m => (Fail, format!("intended fit{why}, but the overlap {} mm³ exceeds max {}", fmt(v), fmt(*m))),
                    _ if v <= 0.01 => (Pass, format!("intended fit{why}; the bodies do not overlap, so this declaration is not needed (yet)")),
                    _ => (Pass, format!("intended fit{why}: overlap {} mm³", fmt(v))),
                }
            }
            Assertion::Moves { joint, from, to } => self.moves(joint, *from, *to),
            Assertion::Slot(_) | Assertion::Runs { .. } if design => (Fail, "this is a per-body check: declare it on the body, not on `design`".into()),
            Assertion::Slot(spec) => self.slot(target, spec),
            Assertion::MinWall(t) => self.min_wall(target, *t),
            Assertion::Printable(p) => self.printable(target, p),
            Assertion::Runs { axis, at, from, to } => self.runs(target, *axis, *at, *from, *to),
            Assertion::Room { a, b, dir, dir_label, min } => {
                if let Some(m) = self.missing(&[a, b]) {
                    return (Skip, m);
                }
                self.room(a, b, *dir, dir_label, *min)
            }
        }
    }

    fn hidden(&self, names: &[&str]) -> Option<(Outcome, String)> {
        let hidden: Vec<&str> = names.iter().copied().filter(|n| self.body(n).is_some_and(|b| !b.visible)).collect();
        (!hidden.is_empty()).then(|| (Outcome::Skip, format!("{} hidden: this check casts rays and sees only shown bodies; show it and check again", hidden.join(", "))))
    }

    fn slot(&self, target: &str, s: &HoleSpec) -> (Outcome, String) {
        if !self.model.holes_ok {
            return (Outcome::Skip, "hole list unavailable".into());
        }
        let len = s.len.unwrap_or(0.0);
        let wtol = tol_for(s.d, s.dtol, 2.0, 0.2);
        let ltol = tol_for(len, s.dtol, 2.0, 0.2);
        let cos = s.atol_deg.to_radians().cos();
        let matches = self
            .model
            .holes
            .iter()
            .filter(|h| h.body == target)
            .filter(|h| h.slot_len.is_some_and(|l| (l - len).abs() <= ltol))
            .filter(|h| (h.d - s.d).abs() <= wtol)
            .filter(|h| s.through.is_none() || h.through == s.through)
            .filter(|h| s.axis.is_none_or(|a| dot(a, h.axis).abs() >= cos))
            .filter(|h| s.depth.is_none_or(|d| (h.depth - d).abs() <= (0.02 * d).max(0.2)))
            .filter(|h| s.at.as_ref().is_none_or(|at| at_error(s, at, h) <= s.at_tol))
            .count() as u64;
        let msg = format!("{matches} matching, need ≥ {}", s.count);
        if matches >= s.count { (Outcome::Pass, msg) } else { (Outcome::Fail, format!("{msg}; {}", self.hole_list(target))) }
    }

    /// Thinnest wall: from each surface triangle a ray goes straight into the material; where it
    /// leaves the body again is the wall's thickness there. On `design`, every shown body.
    fn min_wall(&mut self, target: &str, t: f64) -> (Outcome, String) {
        let bodies: Vec<String> = if target == DESIGN {
            self.model.bodies.iter().filter(|b| b.visible).map(|b| b.name.clone()).collect()
        } else {
            if let Some(h) = self.hidden(&[target]) {
                return h;
            }
            vec![target.to_string()]
        };
        let mut worst: Option<(f64, [f64; 3], String)> = None;
        let mut points = 0;
        let mut skipped = Vec::new();
        for b in &bodies {
            match self.wall(b) {
                Ok(Some((w, p, n))) => {
                    points += n;
                    if worst.as_ref().is_none_or(|(x, _, _)| w < *x) {
                        worst = Some((w, p, b.clone()));
                    }
                }
                Ok(None) => {}
                Err(e) => skipped.push(format!("{b}: {e}")),
            }
        }
        let note = if skipped.is_empty() { String::new() } else { format!("; not measured: {}", skipped.join("; ")) };
        match worst {
            None => (Outcome::Skip, format!("no wall measured{note}")),
            Some((w, p, b)) => {
                let on = if target == DESIGN { format!(" on {b}") } else { String::new() };
                let msg = format!("thinnest wall {} mm{on} at ({}, {}, {}), need ≥ {} ({points} points; curved walls read up to 0.02 mm thin){note}", fmt(w), fmt(p[0]), fmt(p[1]), fmt(p[2]), fmt(t));
                if w + 0.02 >= t { (Outcome::Pass, msg) } else { (Outcome::Fail, msg) }
            }
        }
    }

    /// One body's thinnest wall, its place and the number of rays cast.
    fn wall(&mut self, body: &str) -> Result<Option<(f64, [f64; 3], usize)>, String> {
        if let Some((_, r)) = self.wall_cache.iter().find(|(b, _)| b == body) {
            return r.clone();
        }
        let r = self.wall_uncached(body);
        self.wall_cache.push((body.to_string(), r.clone()));
        r
    }

    /// A body's mesh, fetched once per check (the wall and print checks share it).
    fn mesh(&mut self, body: &str) -> Result<model::Mesh, String> {
        if let Some((_, m)) = self.mesh_cache.iter().find(|(b, _)| b == body) {
            return m.clone();
        }
        let m = model::mesh(self.host, body);
        self.mesh_cache.push((body.to_string(), m.clone()));
        m
    }

    fn intent(&self, body: &str) -> Option<&Target> {
        self.targets.iter().find(|t| t.name == body)
    }

    /// `printable` on a body: every print finding that isn't a note fails it.
    fn printable(&mut self, target: &str, spec: &PrintSpec) -> (Outcome, String) {
        if target == DESIGN {
            return (Outcome::Skip, "`printable` goes on a body: write it under the body's name".into());
        }
        let findings = self.print_findings(target, spec);
        if let Some((_, _, why)) = findings.iter().find(|(k, _, _)| *k == "print_unmeasured") {
            return (Outcome::Skip, why.clone());
        }
        let failed: Vec<&str> = findings.iter().filter(|(_, l, _)| *l == Level::Fail).map(|(_, _, t)| t.as_str()).collect();
        let notes: Vec<&str> = findings.iter().filter(|(_, l, _)| *l != Level::Fail).map(|(_, _, t)| t.as_str()).collect();
        if failed.is_empty() {
            (Outcome::Pass, notes.join("; "))
        } else {
            let mut msg = failed.join("; ");
            if !notes.is_empty() {
                msg.push_str(&format!(". Also: {}", notes.join("; ")));
            }
            (Outcome::Fail, msg)
        }
    }

    /// The print checks for one body, each `(kind, open, text)`: an open finding is a failure
    /// for `printable` and an open advisory otherwise; the rest are notes.
    fn print_findings(&mut self, body: &str, spec: &PrintSpec) -> Vec<(&'static str, Level, String)> {
        let intent = self.intent(body).cloned();
        let mut out: Vec<(&'static str, Level, String)> = Vec::new();
        let stated_up = intent.as_ref().and_then(|t| t.up.as_deref()).and_then(print::parse_up);
        let (up, label) = stated_up.clone().unwrap_or(([0.0, 0.0, 1.0], "+Z".into()));
        let mesh = match self.mesh(body) {
            Ok(m) => m,
            Err(e) => return vec![("print_unmeasured", Level::Info, format!("not measured: {e}"))],
        };
        let mut m = print::measure(&mesh, up, spec.overhang_deg);
        if let Ok(faces) = self.host.run("model.faces", &json!({"body": body})) {
            m.bed_contact_mm2 = print::exact_bed_contact(&faces, up, m.base);
            if m.bed_contact_mm2 < 1.0 {
                m.footprint = [0.0, 0.0];
            }
        }
        let nozzle = intent.as_ref().and_then(|t| t.nozzle).unwrap_or(print::DEFAULT_NOZZLE_MM);
        let min_wall = print::min_printable_wall(nozzle);
        let p3 = |p: [f64; 3]| format!("({}, {}, {})", print::fmt(p[0]), print::fmt(p[1]), print::fmt(p[2]));
        let side = format!("with {label} up{}", if stated_up.is_none() { " (assumed: state it with set-intent)" } else { "" });

        // Overhang.
        let over = m.overhang_mm2;
        if over > spec.max_overhang_mm2 {
            let (lo, hi) = (m.overhang_min.unwrap_or_default(), m.overhang_max.unwrap_or_default());
            let what = format!(
                "{} mm² of overhang steeper than {}° from vertical {side}, around {} (spanning {} to {})",
                print::fmt(over),
                print::fmt(spec.overhang_deg),
                p3(m.overhang_at.unwrap_or_default()),
                p3(lo),
                p3(hi)
            );
            if spec.supports {
                out.push(("overhang", Level::Info, format!("{what}: printed with supports")));
            } else {
                out.push(("overhang", Level::Fail, format!("{what}: needs supports. Chamfer it to {}° or less, print another side up, or allow supports (`printable supports`)", print::fmt(spec.overhang_deg))));
            }
        } else {
            out.push(("overhang", Level::Fine, format!("support-free {side} ({} mm² of overhang, up to {} allowed)", print::fmt(over), print::fmt(spec.max_overhang_mm2))));
        }

        // Bed contact.
        if m.bed_contact_mm2 < 1.0 {
            out.push(("bed_contact", Level::Fail, format!("no flat face on the bed {side}: it would stand on an edge or a curve. Print another side up or add a flat")));
        } else {
            out.push(("bed_contact", Level::Fine, format!("{} mm² on the bed", print::fmt(m.bed_contact_mm2))));
        }

        // Walls: rays see only shown bodies.
        if self.body(body).is_some_and(|b| !b.visible) {
            out.push(("print_wall", Level::Info, "walls not measured: the body is hidden (the wall check casts rays)".into()));
        } else {
            match self.wall(body) {
                Ok(Some((w, p, _))) if w + 0.02 < min_wall => out.push((
                    "print_wall",
                    Level::Fail,
                    format!("thinnest wall {} mm at {}, under the {} mm that prints reliably with a {} mm nozzle (two perimeters)", print::fmt(w), p3(p), print::fmt(min_wall), print::fmt(nozzle)),
                )),
                Ok(Some((w, _, _))) => out.push(("print_wall", Level::Fine, format!("thinnest wall {} mm (≥ {} for a {} mm nozzle)", print::fmt(w), print::fmt(min_wall), print::fmt(nozzle)))),
                Ok(None) => out.push(("print_wall", Level::Info, "no wall measured".into())),
                Err(e) => out.push(("print_wall", Level::Info, format!("walls not measured: {e}"))),
            }
        }

        // Warping, by material.
        match intent.as_ref().and_then(|t| t.material.clone()) {
            None => out.push(("warp", Level::Info, "material not stated (set-intent): warping not judged".into())),
            Some(_) if m.footprint[0] <= 0.0 => out.push(("warp", Level::Info, "warping not judged: nothing lies flat on the bed".into())),
            Some(name) => match print::warp_risk(&name, m.footprint[0], spec.enclosed) {
                None => out.push(("warp", Level::Info, format!("warping not judged for `{name}`: known materials are {}", print::known_materials().join(", ")))),
                Some((risk, text)) => out.push((
                    "warp",
                    match risk {
                        print::Warp::High => Level::Fail,
                        print::Warp::Moderate => Level::Caution,
                        print::Warp::Low => Level::Fine,
                    },
                    text,
                )),
            },
        }

        // Build volume.
        if let Some(bed) = spec.bed {
            let size = format!("{} × {} × {} mm", print::fmt(m.plan[0]), print::fmt(m.plan[1]), print::fmt(m.height));
            let vol = format!("{} × {} × {}", print::fmt(bed[0]), print::fmt(bed[1]), print::fmt(bed[2]));
            if print::fits_bed(&m, bed) {
                out.push(("bed_size", Level::Fine, format!("{size} fits the {vol} build volume")));
            } else {
                out.push(("bed_size", Level::Fail, format!("{size} {side} does not fit the {vol} build volume")));
            }
        }

        if intent.as_ref().and_then(|t| t.process.as_deref()) == Some("machined") {
            out.push(("print_intent", Level::Info, "the body is declared machined".into()));
        }
        self.print_log.retain(|(b, _)| b != body);
        self.print_log.push((
            body.to_string(),
            json!({
                "up": label, "up_stated": stated_up.is_some(), "overhang_mm2": over, "overhang_deg": spec.overhang_deg,
                "support_free": over <= spec.max_overhang_mm2, "bed_contact_mm2": m.bed_contact_mm2,
                "footprint_mm": m.footprint, "plan_mm": m.plan, "height_mm": m.height,
                "material": intent.as_ref().and_then(|t| t.material.clone()), "nozzle_mm": nozzle, "min_printable_wall_mm": min_wall,
            }),
        ));
        out
    }

    fn wall_uncached(&mut self, body: &str) -> Result<Option<(f64, [f64; 3], usize)>, String> {
        let mesh = self.mesh(body)?;
        let eps = 1e-3;
        let mut rays = Vec::new();
        let mut at = Vec::new();
        // About 1500 rays per body: one per triangle on simple bodies, a spread sample on finer ones.
        let step = mesh.triangles.len().div_ceil(1500).max(1);
        for tri in mesh.triangles.iter().step_by(step) {
            let [a, b, c] = tri.map(|i| mesh.positions[i]);
            let n = cross(sub(b, a), sub(c, a));
            let len = norm(n);
            if len < 1e-12 {
                continue;
            }
            let n = scale(n, 1.0 / len);
            let mid = scale(model::add(model::add(a, b), c), 1.0 / 3.0);
            rays.push((sub(mid, scale(n, eps)), scale(n, -1.0)));
            at.push(mid);
        }
        // A hit whose outward normal faces along the ray is where the ray leaves the material:
        // the wall's thickness. One facing against it is an entry (a chord of a curved wall starts
        // just outside the material): cast again from just past it.
        let hits = model::ray_hits(self.host, &rays, body).map_err(|e| format!("ray cast failed: {e}"))?;
        let mut thick: Vec<Option<f64>> = vec![None; rays.len()];
        let mut again = Vec::new();
        for (k, h) in hits.iter().enumerate() {
            let Some((d, n)) = h else { continue };
            if dot(*n, rays[k].1) > 0.0 {
                thick[k] = Some(d + eps);
            } else {
                let p = model::add(rays[k].0, scale(rays[k].1, d + eps));
                again.push((k, (p, rays[k].1)));
            }
        }
        if !again.is_empty() {
            let second: Vec<([f64; 3], [f64; 3])> = again.iter().map(|(_, r)| *r).collect();
            let hits2 = model::ray_hits(self.host, &second, body).map_err(|e| format!("ray cast failed: {e}"))?;
            for ((k, _), h) in again.iter().zip(hits2) {
                if let Some((d, n)) = h.filter(|(_, n)| dot(*n, rays[*k].1) > 0.0) {
                    let _ = n;
                    thick[*k] = Some(d + eps);
                }
            }
        }
        let mut best: Option<(f64, [f64; 3])> = None;
        for (t, p) in thick.iter().zip(at) {
            if let Some(t) = t.filter(|t| *t > 2e-3) {
                if best.is_none_or(|(b, _)| t < b) {
                    best = Some((t, p));
                }
            }
        }
        Ok(best.map(|(w, p)| (w, p, rays.len())))
    }

    /// Travel room: rays from every mesh corner of A along `dir` (and of B against it); the
    /// shortest distance to the other body is how far A can move before it touches B.
    fn room(&mut self, a: &str, b: &str, dir: [f64; 3], label: &str, min: f64) -> (Outcome, String) {
        if let Some(h) = self.hidden(&[a, b]) {
            return h;
        }
        if self.overlap(a, b) > 0.01 {
            return (Outcome::Fail, format!("{a} and {b} already overlap: no room"));
        }
        let mut best: Option<f64> = None;
        let mut points = 0;
        for (from, to, d) in [(a, b, dir), (b, a, scale(dir, -1.0))] {
            let mesh = match model::mesh(self.host, from) {
                Ok(m) => m,
                Err(e) => return (Outcome::Skip, e),
            };
            let step = (mesh.positions.len() / 2048).max(1);
            // Start each ray 0.01 mm inside its own body, across the direction of travel: a corner
            // on a face that slides on the other body would otherwise run exactly in the shared
            // plane and strike that body's edges, reading less room than there is.
            let centre = self.body(from).map(|b| scale(model::add(b.min, b.max), 0.5)).unwrap_or([0.0; 3]);
            let rays: Vec<([f64; 3], [f64; 3])> = mesh
                .positions
                .iter()
                .step_by(step)
                .map(|p| {
                    let mut q = *p;
                    for i in 0..3 {
                        if d[i].abs() < 0.9 {
                            q[i] += 0.01 * (centre[i] - p[i]).signum();
                        }
                    }
                    (q, d)
                })
                .collect();
            points += rays.len();
            match model::ray_hits(self.host, &rays, to) {
                Ok(hs) => {
                    for (x, _) in hs.into_iter().flatten() {
                        best = Some(best.map_or(x, |b: f64| b.min(x)));
                    }
                }
                Err(e) => return (Outcome::Skip, format!("ray cast failed: {e}")),
            }
        }
        match best {
            None => (Outcome::Pass, format!("{a} never meets {b} moving along {label} ({points} points)")),
            Some(r) => {
                let msg = format!("{a} can move {} mm along {label} before touching {b}, need ≥ {} (from {points} mesh points)", fmt(r), fmt(min));
                if r + 1e-6 >= min { (Outcome::Pass, msg) } else { (Outcome::Fail, msg) }
            }
        }
    }

    /// The body covers a straight line: points along it are inside or on the body.
    fn runs(&mut self, target: &str, axis: usize, at: [f64; 2], from: f64, to: f64) -> (Outcome, String) {
        let n = 41;
        let pts: Vec<[f64; 3]> = (0..n)
            .map(|k| {
                let t = from + (to - from) * k as f64 / (n - 1) as f64;
                let mut p = [0.0; 3];
                let others: Vec<usize> = (0..3).filter(|&i| i != axis).collect();
                p[axis] = t;
                p[others[0]] = at[0];
                p[others[1]] = at[1];
                p
            })
            .collect();
        let list: Vec<Value> = pts.iter().map(|p| json!([p[0], p[1], p[2]])).collect();
        let ax = ['X', 'Y', 'Z'][axis];
        match self.host.run("inspect.classify_points", &json!({"body": target, "points": list})) {
            Err(e) => (Outcome::Skip, format!("point test failed: {e}")),
            Ok(r) => {
                let outside: Vec<f64> = pts
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| r["results"][*k]["class"].as_str() == Some("outside"))
                    .map(|(_, p)| p[axis])
                    .collect();
                if outside.is_empty() {
                    (Outcome::Pass, format!("runs along {ax} at ({}, {}) from {} to {}", fmt(at[0]), fmt(at[1]), fmt(from), fmt(to)))
                } else {
                    let lo = outside.iter().cloned().fold(f64::INFINITY, f64::min);
                    let hi = outside.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
                    (Outcome::Fail, format!("leaves the line {ax} at ({}, {}) between {ax}={} and {ax}={} ({} of {n} points outside)", fmt(at[0]), fmt(at[1]), fmt(lo), fmt(hi), outside.len()))
                }
            }
        }
    }

    fn hole_list(&self, body: &str) -> String {
        let hs: Vec<String> = self
            .model
            .holes
            .iter()
            .filter(|h| h.body == body)
            .take(8)
            .map(|h| {
                let kind = match h.through {
                    Some(true) => "through",
                    Some(false) => "blind",
                    None => "?",
                };
                match h.slot_len {
                    Some(l) => format!("slot {}×{} {} {} depth {}", fmt(h.d), fmt(l), axis_name(h.axis), kind, fmt(h.depth)),
                    None => format!("Ø{} {} {} depth {}", fmt(h.d), axis_name(h.axis), kind, fmt(h.depth)),
                }
            })
            .collect();
        let cut = self.model.cut_threads.iter().filter(|t| t.body == body).count();
        let note = if cut > 0 {
            format!(" ({cut} cut thread{} on this body: SolidCraft's hole finder does not see a hole once its thread is cut, so tapped holes are missing here)", if cut == 1 { "" } else { "s" })
        } else {
            String::new()
        };
        if hs.is_empty() {
            format!("no holes or slots found (a hole opened to an edge by a cut is neither){note}")
        } else {
            format!("found {}{note}", hs.join("; "))
        }
    }

    fn hole(&self, target: &str, s: &HoleSpec) -> (Outcome, String) {
        if !self.model.holes_ok {
            return (Outcome::Skip, "hole list unavailable".into());
        }
        let dtol = tol_for(s.d, s.dtol, 2.0, 0.2);
        let cos = s.atol_deg.to_radians().cos();
        let mut best: Option<(f64, String)> = None;
        let matches = self
            .model
            .holes
            .iter()
            .filter(|h| h.body == target && h.slot_len.is_none())
            .filter(|h| (h.d - s.d).abs() <= dtol)
            .filter(|h| s.through.is_none() || h.through == s.through)
            .filter(|h| s.axis.is_none_or(|a| dot(a, h.axis).abs() >= cos))
            .filter(|h| s.depth.is_none_or(|d| (h.depth - d).abs() <= (0.02 * d).max(0.2)))
            .filter(|h| s.at.as_ref().is_none_or(|at| at_error(s, at, h) <= s.at_tol))
            .count() as u64;
        if let Some(at) = s.at.as_ref().filter(|_| matches < s.count) {
            for h in self.model.holes.iter().filter(|h| h.body == target && h.slot_len.is_none() && (h.d - s.d).abs() <= dtol) {
                let err = at_error(s, at, h);
                if best.as_ref().is_none_or(|(e, _)| err < *e) {
                    best = Some((err, format!("nearest Ø{} hole is {} mm from at=", fmt(h.d), fmt(err))));
                }
            }
        }
        let msg = format!("{matches} matching, need ≥ {}", s.count);
        if matches >= s.count {
            (Outcome::Pass, msg)
        } else {
            let near = best.map(|b| format!("; {}", b.1)).unwrap_or_default();
            (Outcome::Fail, format!("{msg}; {}{near}", self.hole_list(target)))
        }
    }

    fn thread(&self, target: &str, d: f64, p: Option<f64>, female: Option<bool>, depth_min: Option<f64>, count: Option<u64>) -> (Outcome, String) {
        let on_body: Vec<&model::Thread> = self.model.threads.iter().filter(|t| t.body == target).collect();
        let m: Vec<&&model::Thread> = on_body
            .iter()
            .filter(|t| (t.major - d).abs() <= 0.05)
            .filter(|t| p.is_none_or(|p| (t.pitch - p).abs() <= 1e-3))
            .filter(|t| female.is_none_or(|f| t.internal == f))
            .collect();
        let describe = |t: &model::Thread| {
            format!("{} {} length {}", iso::info(t.major, t.pitch).canon, if t.internal { "female" } else { "male" }, fmt(t.length()))
        };
        if m.is_empty() {
            // Cut (modelled) threads that `model.threads` doesn't list (SolidCraft before 0.56):
            // size and body are known from their feature, but not internal/external or length.
            let cut: Vec<&model::CutThread> = self
                .model
                .cut_threads
                .iter()
                .filter(|t| t.body == target && (t.major - d).abs() <= 0.05 && p.is_none_or(|p| (t.pitch - p).abs() <= 1e-3))
                .filter(|t| !self.model.is_listed(t))
                .collect();
            if !cut.is_empty() {
                if count.is_some_and(|n| cut.len() as u64 != n) {
                    return (Outcome::Fail, format!("{} matching cut threads, expected exactly {}", cut.len(), count.unwrap_or(0)));
                }
                let names: Vec<String> = cut.iter().map(|t| format!("{} ({})", t.designation, t.feature)).collect();
                let unmeasured = if depth_min.is_some() || female.is_some() { "length and inside/outside cannot be read from a cut thread" } else { "length not measured" };
                if depth_min.is_some() || female.is_some() {
                    return (Outcome::Skip, format!("cut thread {} found, but its {unmeasured}; SolidCraft 0.56 and later can check it, or use a cosmetic thread (modeled: false)", names.join("; ")));
                }
                return (Outcome::Pass, format!("cut thread {} ({unmeasured})", names.join("; ")));
            }
            let found: Vec<String> = on_body.iter().map(|t| describe(t)).collect();
            let found = if found.is_empty() { "no thread features on this body".into() } else { format!("found {}", found.join("; ")) };
            return (Outcome::Fail, format!("no matching thread; {found}"));
        }
        if let Some(n) = count {
            if m.len() as u64 != n {
                return (Outcome::Fail, format!("{} matching threads, expected exactly {n}", m.len()));
            }
        }
        if let Some(min) = depth_min {
            let short: Vec<String> = m.iter().filter(|t| t.length() + 1e-6 < min).map(|t| describe(t)).collect();
            if !short.is_empty() {
                return (Outcome::Fail, format!("engagement below {}: {}", fmt(min), short.join("; ")));
            }
        }
        (Outcome::Pass, m.iter().map(|t| describe(t)).collect::<Vec<_>>().join("; "))
    }

    fn fit_pairs(&self) -> Vec<Value> {
        let mut pairs: Vec<Value> = self.declared_fits.iter().map(|(a, b, _, _)| json!([a, b])).collect();
        for o in &self.model.overlaps {
            if thread_allowance(self.model, &o.a, &o.b).is_some_and(|(allowed, _)| o.volume <= allowed) {
                pairs.push(json!([o.a, o.b]));
            }
        }
        pairs
    }

    fn moves(&mut self, joint: &str, from: f64, to: f64) -> (Outcome, String) {
        let args = json!({"joint": joint, "from": from, "to": to, "exclude_pairs": self.fit_pairs(), "budget_s": 20});
        match self.host.run("joint.sweep", &args) {
            Err(e) => (Outcome::Fail, format!("joint sweep failed: {e}")),
            Ok(r) => {
                if r["stopped_at"].is_null() {
                    (Outcome::Pass, format!("{joint} moves from {} to {} with no collision", fmt(from), fmt(to)))
                } else {
                    let at = r["stopped_at"].as_f64().map(fmt).unwrap_or_else(|| r["stopped_at"].to_string());
                    let by = &r["stopped_by"];
                    let why = if by.is_object() {
                        format!("{} touches {}", by["a"].as_str().unwrap_or("?"), by["b"].as_str().unwrap_or("?"))
                    } else {
                        by.as_str().unwrap_or("stopped").to_string()
                    };
                    (Outcome::Fail, format!("{joint} stops at {at}: {why}"))
                }
            }
        }
    }
}

/// How far a hole is from a declared `at=`: two numbers are the position across the axis
/// (axis Z compares x and y), three are the distance to the hole's mid point.
fn at_error(s: &HoleSpec, at: &[f64], h: &model::Hole) -> f64 {
    if at.len() == 3 {
        return norm(sub([at[0], at[1], at[2]], h.mid()));
    }
    let ax = s.axis.unwrap_or(h.axis);
    let k = (0..3).max_by(|&i, &j| ax[i].abs().total_cmp(&ax[j].abs())).unwrap_or(2);
    let (i, j) = match k {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };
    ((h.at[i] - at[0]).powi(2) + (h.at[j] - at[1]).powi(2)).sqrt()
}

/// Two bodies that both carry cut threads of the same size: their overlap is the thread pair out of
/// phase (cut threads with no running clearance overlap unless their helices line up). Allowed up
/// to the ring between the major diameter and the tap drill over the overlap's length, plus 10 %.
fn cut_thread_allowance(m: &Model, o: &model::Overlap) -> Option<(f64, String)> {
    for ta in m.cut_threads.iter().filter(|t| t.body == o.a) {
        for tb in m.cut_threads.iter().filter(|t| t.body == o.b) {
            if (ta.major - tb.major).abs() > 0.05 || (ta.pitch - tb.pitch).abs() > 1e-3 || ta.major <= 0.0 {
                continue;
            }
            let len = o.extent.map(|e| e.iter().cloned().fold(0.0, f64::max)).unwrap_or(ta.major * 3.0);
            let tap = iso::info(ta.major, ta.pitch).tap_drill;
            let allowed = PI / 4.0 * (ta.major * ta.major - tap * tap).max(0.0) * len * 1.1 + 0.5;
            let text = format!(
                "cut {} threads on {} and {}: cut threads overlap unless their helices line up (a real pair has clearance), so this is read as the thread pair",
                iso::info(ta.major, ta.pitch).canon,
                o.a,
                o.b
            );
            return Some((allowed, text));
        }
    }
    None
}

/// If `a` and `b` are a threaded stud in a threaded or tapped hole, the overlap SolidCraft will
/// report for cosmetic threads: the ring between the major diameter and the bore, over the
/// engaged length, plus 10 %. Returns the allowance and a description.
pub fn thread_allowance(m: &Model, a: &str, b: &str) -> Option<(f64, String)> {
    let cos = (5.0f64).to_radians().cos();
    let mut best: Option<(f64, String)> = None;
    for (male_body, female_body) in [(a, b), (b, a)] {
        for t in m.threads.iter().filter(|t| t.body == male_body && !t.internal) {
            let lo_t = t.start.min(t.end);
            let hi_t = t.start.max(t.end);
            let along = |p: [f64; 3]| dot(sub(p, t.axis_point), t.axis);
            let mut bores: Vec<(f64, f64, f64, String)> = Vec::new();
            for f in m.threads.iter().filter(|f| f.body == female_body && f.internal) {
                if dot(f.axis, t.axis).abs() >= cos && dist_to_line(f.axis_point, t.axis_point, t.axis) <= 0.5 {
                    let p0 = along(f.axis_point) + f.start * dot(f.axis, t.axis);
                    let p1 = along(f.axis_point) + f.end * dot(f.axis, t.axis);
                    bores.push((2.0 * f.radius, p0.min(p1), p0.max(p1), format!("{} thread in {}", f.designation, f.body)));
                }
            }
            for h in m.holes.iter().filter(|h| h.body == female_body && h.slot_len.is_none()) {
                let fits_size = h.d >= t.major - 1.3 * t.pitch - 0.1 && h.d <= t.major + 0.1;
                if fits_size && dot(h.axis, t.axis).abs() >= cos && dist_to_line(h.mid(), t.axis_point, t.axis) <= 0.5 {
                    let p0 = along(h.at);
                    let p1 = along(model::add(h.at, model::scale(h.axis, h.depth)));
                    bores.push((h.d, p0.min(p1), p0.max(p1), format!("Ø{} hole in {}", fmt(h.d), h.body)));
                }
            }
            for (bore, lo, hi, what) in bores {
                let engaged = (hi.min(hi_t) - lo.max(lo_t)).max(0.0);
                if engaged <= 0.0 {
                    continue;
                }
                let ring = PI / 4.0 * (t.major * t.major - bore * bore).max(0.0) * engaged;
                let allowed = ring * 1.1 + 0.5;
                let text = format!("{} thread on {} in {} over {} mm", t.designation, t.body, what, fmt(engaged));
                if best.as_ref().is_none_or(|(x, _)| allowed > *x) {
                    best = Some((allowed, text));
                }
            }
        }
    }
    best
}

fn automatic(ctx: &mut Ctx, rep: &mut Report) {
    let m = ctx.model;
    for e in &m.read_errors {
        rep.problems.push(Finding { kind: "read".into(), text: format!("could not read the design: {e}"), open: true });
    }
    for f in &m.feature_issues {
        if f.error {
            rep.problems.push(Finding { kind: "feature".into(), text: format!("feature '{}' failed: {}", f.name, f.text), open: true });
        } else {
            rep.advisories.push(Finding { kind: "feature".into(), text: format!("feature '{}': {}", f.name, f.text), open: true });
        }
    }
    for b in &m.bodies {
        let size = b.size();
        let smallest = size.iter().cloned().fold(f64::INFINITY, f64::min);
        if !b.closed {
            rep.problems.push(Finding {
                kind: "watertight".into(),
                text: format!("{} is not a closed solid: its volume and interference are not reliable", b.name),
                open: true,
            });
        } else if b.volume.is_some_and(|v| v < 0.01) || smallest < 0.01 {
            rep.problems.push(Finding { kind: "degenerate".into(), text: format!("{} is degenerate (no volume or a flat box)", b.name), open: true });
        } else if smallest < 0.2 {
            rep.advisories.push(Finding { kind: "sliver".into(), text: format!("{} is {} mm thin", b.name, fmt(smallest)), open: true });
        }
    }

    // Cut threads that are not listed with the others below: only their size is known; still say
    // when it is not a standard one.
    let mut seen: Vec<String> = Vec::new();
    for t in &m.cut_threads {
        if t.major <= 0.0 || m.is_listed(t) || seen.contains(&t.designation) {
            continue;
        }
        seen.push(t.designation.clone());
        let info = iso::info(t.major, t.pitch);
        if info.standing == Standing::NonStandard {
            rep.advisories.push(Finding {
                kind: "thread_spec".into(),
                text: format!(
                    "{} on {} (cut thread) is not an ISO 261 thread: taps and dies are special order; nearest standard: {}",
                    info.canon,
                    t.body,
                    iso::nearest_stock(t.major, t.pitch).join(", ")
                ),
                open: true,
            });
        }
    }

    // Threads: are they stock, and is a cosmetic thread's bore the right size?
    for t in &m.threads {
        let info = iso::info(t.major, t.pitch);
        let place = format!("{} on {}", info.canon, t.body);
        match info.standing {
            Standing::Stock => {}
            Standing::Iso261 => rep.advisories.push(Finding {
                kind: "thread_spec".into(),
                text: format!("{place} is an ISO 261 {} thread but not an everyday stock size: check tap and die availability", if info.coarse { "coarse" } else { "fine" }),
                open: false,
            }),
            Standing::NonStandard => rep.advisories.push(Finding {
                kind: "thread_spec".into(),
                text: format!(
                    "{place} is not an ISO 261 thread: taps and dies are special order; nearest standard: {}",
                    iso::nearest_stock(t.major, t.pitch).join(", ")
                ),
                open: true,
            }),
        }
        let bore = 2.0 * t.radius;
        if m.is_library_thread(t) {
            // Inserted hardware: the library models a nut's bore at the nominal size and labels the
            // thread; there is nothing for this design to drill or tap.
            continue;
        }
        if t.cut {
            // SolidCraft sets the face to the thread's own size before it cuts the groove, so the
            // hole or shaft it was put on says nothing about a tap drill or a blank.
            continue;
        }
        if t.internal && bore >= t.major - 0.01 {
            // Nothing for the tap to cut: the thread exists only as a label.
            rep.problems.push(Finding {
                kind: "thread_bore".into(),
                text: format!(
                    "{place}: bore Ø{} is not smaller than the major diameter Ø{}, so there is no thread to cut; the tap drill for {} is Ø{}",
                    fmt(bore),
                    fmt(t.major),
                    info.canon,
                    fmt(info.tap_drill)
                ),
                open: true,
            });
        } else if t.internal && (bore - info.tap_drill).abs() > 0.1 {
            rep.advisories.push(Finding {
                kind: "tap_drill".into(),
                text: format!("{place}: bore Ø{}, the tap drill for {} is Ø{}", fmt(bore), info.canon, fmt(info.tap_drill)),
                open: true,
            });
        }
        if !t.internal && (bore - t.major).abs() > 0.1 {
            rep.advisories.push(Finding {
                kind: "thread_blank".into(),
                text: format!("{place}: blank Ø{}, expected the major diameter Ø{}", fmt(bore), fmt(t.major)),
                open: true,
            });
        }
    }

    // Interference: intended fits are reported as fits, everything else as a collision.
    if !m.interference_ok {
        rep.problems.push(Finding { kind: "interference".into(), text: "the interference check did not run".into(), open: true });
    }
    for o in &m.overlaps {
        if let Some((_, _, kind, max)) = ctx.declared_fits.iter().find(|(a, b, _, _)| same_pair(a, b, &o.a, &o.b)) {
            let allowed = max.unwrap_or(f64::INFINITY);
            if o.volume <= allowed {
                rep.fits.push(Fit { a: o.a.clone(), b: o.b.clone(), volume: o.volume, allowed, source: format!("declared {:?} fit", kind).to_lowercase() });
            }
            // Over `max`: the `fit` line itself fails, so no second problem here.
            continue;
        }
        if let Some((allowed, text)) = cut_thread_allowance(m, o) {
            if o.volume <= allowed {
                rep.fits.push(Fit { a: o.a.clone(), b: o.b.clone(), volume: o.volume, allowed, source: text });
                continue;
            }
        }
        if let Some((allowed, text)) = thread_allowance(m, &o.a, &o.b) {
            if o.volume <= allowed {
                rep.fits.push(Fit { a: o.a.clone(), b: o.b.clone(), volume: o.volume, allowed, source: text });
                continue;
            }
            rep.problems.push(Finding {
                kind: "collision".into(),
                text: format!("{}/{} overlap {} mm³, more than a thread fit allows ({}; up to {} mm³)", o.a, o.b, fmt(o.volume), text, fmt(allowed)),
                open: true,
            });
            continue;
        }
        let at = o.center.map(|c| format!(" at ({}, {}, {})", fmt(c[0]), fmt(c[1]), fmt(c[2]))).unwrap_or_default();
        rep.problems.push(Finding {
            kind: "collision".into(),
            text: format!("{}/{} overlap {} mm³{at}; if intended, declare `fit {} {}` on the design", o.a, o.b, fmt(o.volume), o.a, o.b),
            open: true,
        });
    }
    rep.unchecked_pairs = m.unchecked.clone();
    if m.interference_ok {
        let n = m.bodies.len();
        rep.pairs_checked = (n * n.saturating_sub(1) / 2).saturating_sub(m.unchecked.len());
    }
}

impl Report {
    pub fn counts(&self) -> (usize, usize, usize, usize, usize) {
        let c = |o: Outcome| self.lines.iter().filter(|l| l.outcome == o).count();
        (c(Outcome::Pass), c(Outcome::Fail), c(Outcome::Unsupported), c(Outcome::Skip), self.unparsed.len())
    }

    pub fn status(&self) -> &'static str {
        let (p, f, u, s, x) = self.counts();
        if f > 0 || !self.problems.is_empty() {
            "checks_failed"
        } else if p > 0 && u + s + x == 0 && self.unchecked_pairs.is_empty() {
            "passed"
        } else {
            "review"
        }
    }

    pub fn headline(&self) -> String {
        let (p, f, u, s, x) = self.counts();
        let total = p + f + u + s;
        let mut parts = Vec::new();
        if total + x == 0 {
            parts.push("No requirements declared".to_string());
        } else {
            let mut r = format!("Requirements {p}/{total} passed");
            for (n, w) in [(f, "failed"), (u, "unsupported"), (s, "skipped"), (x, "unparsed")] {
                if n > 0 {
                    r.push_str(&format!(", {n} {w}"));
                }
            }
            let sizes = self.lines.iter().filter(|l| l.size).count();
            if sizes > 0 {
                r.push_str(&format!(" ({sizes} of them restate sizes)"));
            }
            parts.push(r);
        }
        let short = |t: &str| if t.chars().count() > 70 { format!("{}...", t.chars().take(67).collect::<String>()) } else { t.to_string() };
        let list = |v: &[&Finding]| {
            let mut s: Vec<String> = v.iter().take(2).map(|f| short(&f.text)).collect();
            if v.len() > 2 {
                s.push(format!("and {} more", v.len() - 2));
            }
            s.join("; ")
        };
        if !self.problems.is_empty() {
            let v: Vec<&Finding> = self.problems.iter().collect();
            parts.push(format!("{} problem{} ({})", v.len(), if v.len() == 1 { "" } else { "s" }, list(&v)));
        }
        let open: Vec<&Finding> = self.advisories.iter().filter(|a| a.open).collect();
        let noted = self.advisories.len() - open.len();
        parts.push(if open.is_empty() && noted == 0 {
            "no advisories".into()
        } else if open.is_empty() {
            format!("no open advisories ({noted} noted)")
        } else {
            format!("{} advisor{} open ({})", open.len(), if open.len() == 1 { "y" } else { "ies" }, list(&open))
        });
        if !self.fits.is_empty() {
            parts.push(format!("{} intended fit{} allowed", self.fits.len(), if self.fits.len() == 1 { "" } else { "s" }));
        }
        let mut cov = format!("coverage assertions only (not run: {})", self.not_run.join(", "));
        if self.pairs_checked > 0 {
            cov.push_str(&format!("; collisions checked on {} body pair{}", self.pairs_checked, if self.pairs_checked == 1 { "" } else { "s" }));
        }
        if !self.unchecked_pairs.is_empty() {
            let n = self.unchecked_pairs.len(); cov.push_str(&format!("; {} pair{} unchecked", n, if n == 1 { "" } else { "s" }));
        }
        parts.push(cov + ".");
        parts.join("; ")
    }

    pub fn to_json(&self) -> Value {
        let line = |l: &Line| json!({"target": l.target, "src": l.src, "msg": l.msg});
        let mut by_target: Vec<(String, Value)> = Vec::new();
        for l in self.lines.iter().chain(self.unparsed.iter()) {
            if !by_target.iter().any(|(t, _)| *t == l.target) {
                by_target.push((l.target.clone(), json!({"target": l.target, "passed": [], "failed": [], "skipped": [], "unsupported": [], "unparsed": []})));
            }
        }
        for (t, v) in by_target.iter_mut() {
            for l in self.lines.iter().filter(|l| l.target == *t) {
                let key = match l.outcome {
                    Outcome::Pass => "passed",
                    Outcome::Fail => "failed",
                    Outcome::Skip => "skipped",
                    Outcome::Unsupported => "unsupported",
                };
                v[key].as_array_mut().unwrap().push(line(l));
            }
            for l in self.unparsed.iter().filter(|l| l.target == *t) {
                v["unparsed"].as_array_mut().unwrap().push(line(l));
            }
        }
        let (p, f, u, s, x) = self.counts();
        let finding = |f: &Finding| json!({"kind": f.kind, "text": f.text, "open": f.open});
        json!({
            "status": self.status(),
            "headline": self.headline(),
            "requirements": {"passed": p, "failed": f, "unsupported": u, "skipped": s, "unparsed": x, "restating_sizes": self.lines.iter().filter(|l| l.size).count()},
            "targets": by_target.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
            "problems": self.problems.iter().map(finding).collect::<Vec<_>>(),
            "advisories": self.advisories.iter().map(finding).collect::<Vec<_>>(),
            "intended_fits": self.fits.iter().map(|f| json!({"a": f.a, "b": f.b, "overlap_mm3": f.volume, "allowed_mm3": if f.allowed.is_finite() { json!(f.allowed) } else { Value::Null }, "why": f.source})).collect::<Vec<_>>(),
            "coverage": {"scope": "assertions", "not_run": self.not_run, "unchecked_pairs": self.unchecked_pairs, "pairs_checked": self.pairs_checked},
            "print": self.print.iter().cloned().collect::<serde_json::Map<String, Value>>(),
        })
    }
}
