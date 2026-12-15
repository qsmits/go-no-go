//! What the checks need to know about the design, read through SolidCraft's own commands.
//! The geometry is measured by SolidCraft; this module only collects and reshapes it.

use serde_json::{Value, json};

/// The one thing the checker needs from its host: run a SolidCraft command.
pub trait Host {
    fn run(&mut self, command: &str, args: &Value) -> Result<Value, String>;
}

#[derive(Clone, Debug)]
pub struct Body {
    pub name: String,
    pub closed: bool,
    pub volume: Option<f64>,
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub shells: Option<u64>,
    /// Shown in the viewport; ray-based checks (`min_wall`, `room`) only see shown bodies.
    pub visible: bool,
}

impl Body {
    pub fn size(&self) -> [f64; 3] {
        [self.max[0] - self.min[0], self.max[1] - self.min[1], self.max[2] - self.min[2]]
    }
}

#[derive(Clone, Debug)]
pub struct Hole {
    pub body: String,
    pub d: f64,
    /// Entry point on the body's surface.
    pub at: [f64; 3],
    /// Unit axis pointing into the material.
    pub axis: [f64; 3],
    pub depth: f64,
    /// `None` when the point test could not tell.
    pub through: Option<bool>,
    /// An obround slot: its length (`d` is then its width).
    pub slot_len: Option<f64>,
}

impl Hole {
    pub fn mid(&self) -> [f64; 3] {
        add(self.at, scale(self.axis, self.depth / 2.0))
    }
}

#[derive(Clone, Debug)]
pub struct Thread {
    pub body: String,
    pub feature: Option<i64>,
    pub designation: String,
    pub internal: bool,
    pub pitch: f64,
    pub major: f64,
    pub radius: f64,
    pub axis: [f64; 3],
    pub axis_point: [f64; 3],
    pub start: f64,
    pub end: f64,
    /// Cut into the body (modelled), not a cosmetic marking. SolidCraft lists these too since 0.56.
    pub cut: bool,
}

impl Thread {
    pub fn length(&self) -> f64 {
        (self.end - self.start).abs()
    }
}

#[derive(Clone, Debug)]
pub struct Overlap {
    pub a: String,
    pub b: String,
    pub volume: f64,
    pub center: Option<[f64; 3]>,
    /// The overlap's bounding-box size.
    pub extent: Option<[f64; 3]>,
}

/// A modelled (cut) thread, read from the thread features in the timeline: size and body are
/// known, not the axis or length. Before 0.56, SolidCraft listed only cosmetic threads in
/// `model.threads`, so this is all there is; since then the thread is in `Model::threads` as well.
#[derive(Clone, Debug)]
pub struct CutThread {
    pub body: String,
    pub feature: String,
    pub feature_id: i64,
    pub designation: String,
    pub major: f64,
    pub pitch: f64,
    /// The face the thread was put on (a point on the original cylinder).
    pub point: Option<[f64; 3]>,
}

#[derive(Clone, Debug, Default)]
pub struct FeatureIssue {
    pub name: String,
    pub text: String,
    pub error: bool,
}

#[derive(Default)]
pub struct Model {
    pub bodies: Vec<Body>,
    pub holes: Vec<Hole>,
    pub holes_ok: bool,
    pub threads: Vec<Thread>,
    pub cut_threads: Vec<CutThread>,
    pub overlaps: Vec<Overlap>,
    /// Pairs SolidCraft could not check, with its reason.
    pub unchecked: Vec<String>,
    pub interference_ok: bool,
    pub feature_issues: Vec<FeatureIssue>,
    /// Commands that failed while reading the design, with why.
    pub read_errors: Vec<String>,
    /// The bodies of the design's own root component, when they could be read. A body outside
    /// it belongs to an inserted component (library hardware such as a nut or a screw).
    pub root_bodies: Option<Vec<String>>,
}

impl Model {
    /// `model.threads` lists this cut thread on its body, so its gender and length are known there.
    pub fn is_listed(&self, c: &CutThread) -> bool {
        self.threads.iter().any(|t| t.cut && t.feature == Some(c.feature_id) && t.body == c.body)
    }

    /// The thread was made inside an inserted library part (a nut, a screw), not by this design.
    pub fn is_library_thread(&self, t: &Thread) -> bool {
        self.root_bodies.as_ref().is_some_and(|own| !own.contains(&t.body))
    }
}

pub fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
pub fn unit(a: [f64; 3]) -> [f64; 3] {
    let n = norm(a);
    if n > 0.0 { scale(a, 1.0 / n) } else { a }
}
/// Distance from point `p` to the infinite line through `o` along unit `u`.
pub fn dist_to_line(p: [f64; 3], o: [f64; 3], u: [f64; 3]) -> f64 {
    let v = sub(p, o);
    norm(sub(v, scale(u, dot(v, u))))
}

fn v3(v: &Value) -> Option<[f64; 3]> {
    let a = v.as_array()?;
    Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?])
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

/// Read everything the checks use. `interference` is skipped when no check needs it.
pub fn read(host: &mut dyn Host, interference: bool) -> Model {
    let mut m = Model::default();

    match host.run("inspect.measure", &json!({})) {
        Ok(r) => {
            for b in r["bodies"].as_array().into_iter().flatten() {
                m.bodies.push(Body {
                    name: s(&b["name"]),
                    closed: b["closed"].as_bool().unwrap_or(false),
                    volume: b["volume_mm3"].as_f64(),
                    min: v3(&b["bbox"]["min"]).unwrap_or_default(),
                    max: v3(&b["bbox"]["max"]).unwrap_or_default(),
                    shells: b["kernel"]["shells"].as_u64(),
                    visible: true,
                });
            }
        }
        Err(e) => m.read_errors.push(format!("inspect.measure: {e}")),
    }

    match host.run("model.threads", &json!({})) {
        Ok(r) => {
            for t in r["threads"].as_array().into_iter().flatten() {
                m.threads.push(Thread {
                    body: s(&t["body"]),
                    feature: t["feature"].as_i64(),
                    designation: s(&t["designation"]),
                    internal: t["internal"].as_bool().unwrap_or(false),
                    pitch: t["pitch"].as_f64().unwrap_or(0.0),
                    major: t["major_diameter"].as_f64().unwrap_or(0.0),
                    radius: t["radius"].as_f64().unwrap_or(0.0),
                    axis: unit(v3(&t["axis"]).unwrap_or([0.0, 0.0, 1.0])),
                    axis_point: v3(&t["axis_point"]).unwrap_or_default(),
                    start: t["start"].as_f64().unwrap_or(0.0),
                    end: t["end"].as_f64().unwrap_or(0.0),
                    cut: false,
                });
            }
        }
        Err(e) => m.read_errors.push(format!("model.threads: {e}")),
    }

    match host.run("inspect.hole_stacks", &json!({})) {
        Ok(r) => {
            m.holes_ok = true;
            for h in r["lone"].as_array().into_iter().flatten() {
                let (Some(at), Some(axis)) = (v3(&h["at"]), v3(&h["axis"])) else { continue };
                m.holes.push(Hole {
                    body: s(&h["body"]),
                    d: h["d_mm"].as_f64().unwrap_or(0.0),
                    at,
                    axis: unit(axis),
                    depth: h["depth_mm"].as_f64().unwrap_or(0.0),
                    through: None,
                    slot_len: h["slot"]["length_mm"].as_f64(),
                });
            }
            for st in r["stacks"].as_array().into_iter().flatten() {
                let (Some(start), Some(axis)) = (v3(&st["start"]), v3(&st["axis"])) else { continue };
                let axis = unit(axis);
                for l in st["layers"].as_array().into_iter().flatten() {
                    let t0 = l["t"][0].as_f64().unwrap_or(0.0);
                    let t1 = l["t"][1].as_f64().unwrap_or(0.0);
                    m.holes.push(Hole {
                        body: s(&l["body"]),
                        d: l["d_mm"].as_f64().unwrap_or(0.0),
                        at: add(start, scale(axis, t0)),
                        axis,
                        depth: t1 - t0,
                        through: None,
                        slot_len: l["slot"]["length_mm"].as_f64(),
                    });
                }
            }
        }
        Err(e) => m.read_errors.push(format!("inspect.hole_stacks: {e}")),
    }
    classify_through(host, &mut m);

    // Only worth asking when a thread could be on inserted hardware.
    if m.threads.iter().any(|t| t.internal) {
        if let Ok(r) = host.run("component.list", &json!({"compact": true, "bodies": true})) {
            m.root_bodies = r["components"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|c| c["id"].as_i64() == Some(0))
                .map(|c| c["bodies"].as_array().into_iter().flatten().filter_map(|b| b.as_str().map(String::from)).collect());
        }
    }

    match host.run("document.inspect", &json!({"timeline": "summary", "measure": false})) {
        Ok(r) => {
            for b in r["bodies"].as_array().into_iter().flatten() {
                if b["visible"].as_bool() == Some(false) {
                    let name = s(&b["name"]);
                    if let Some(body) = m.bodies.iter_mut().find(|x| x.name == name) {
                        body.visible = false;
                    }
                }
            }
            let thread_features: Vec<(i64, String)> = r["timeline"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|f| f["suppressed"].as_bool() != Some(true) && f["rolled_back"].as_bool() != Some(true))
                .filter(|f| matches!(f["type"].as_str(), Some("ThreadFeature") | Some("HoleFeature")))
                .filter_map(|f| Some((f["id"].as_i64()?, s(&f["name"]))))
                .collect();
            read_cut_threads(host, &mut m, &thread_features);
            for f in r["timeline"].as_array().into_iter().flatten() {
                if f["suppressed"].as_bool() == Some(true) {
                    continue;
                }
                for (key, error) in [("error", true), ("warning", false)] {
                    if let Some(t) = f[key].as_str().filter(|t| !t.is_empty()) {
                        m.feature_issues.push(FeatureIssue { name: s(&f["name"]), text: t.to_string(), error });
                    }
                }
            }
        }
        Err(e) => m.read_errors.push(format!("document.inspect: {e}")),
    }

    if interference && m.bodies.len() > 1 {
        match host.run("inspect.interference", &json!({})) {
            Ok(r) => {
                m.interference_ok = true;
                for i in r["interferences"].as_array().into_iter().flatten() {
                    m.overlaps.push(Overlap {
                        a: s(&i["a"]),
                        b: s(&i["b"]),
                        volume: i["volume_mm3"].as_f64().unwrap_or(0.0),
                        center: v3(&i["center"]),
                        extent: match (v3(&i["bbox"]["min"]), v3(&i["bbox"]["max"])) {
                            (Some(lo), Some(hi)) => Some(sub(hi, lo)),
                            _ => None,
                        },
                    });
                }
                for u in r["unchecked"].as_array().into_iter().flatten() {
                    let b = if u["b"].is_null() { String::new() } else { format!("/{}", s(&u["b"])) };
                    m.unchecked.push(format!("{}{}: {}", s(&u["a"]), b, s(&u["reason"])));
                }
            }
            Err(e) => m.read_errors.push(format!("inspect.interference: {e}")),
        }
    } else if m.bodies.len() <= 1 {
        m.interference_ok = true;
    }
    m
}

/// Cut threads from the timeline: each thread (or threaded hole) feature marked `modeled`, its
/// designation, and the bodies it shaped (from `model.body_features`). At most 64 features.
fn read_cut_threads(host: &mut dyn Host, m: &mut Model, features: &[(i64, String)]) {
    if features.is_empty() {
        return;
    }
    let mut found: Vec<(i64, String, String, Option<[f64; 3]>)> = Vec::new();
    for (id, name) in features.iter().take(64) {
        let Ok(r) = host.run("timeline.inspect", &json!({"feature": id})) else { continue };
        let d = &r["definition"];
        if d["modeled"].as_bool() != Some(true) {
            continue;
        }
        let des = d["designation"].as_str().or_else(|| d["thread"].as_str()).unwrap_or("").to_string();
        if des.is_empty() {
            continue;
        }
        found.push((*id, name.clone(), des, v3(&d["face"])));
    }
    if found.is_empty() {
        return;
    }
    for t in &mut m.threads {
        t.cut = t.feature.is_some_and(|f| found.iter().any(|(id, ..)| *id == f));
    }
    let Ok(r) = host.run("model.body_features", &json!({})) else {
        m.read_errors.push("model.body_features: could not tell which bodies the cut threads are on".into());
        return;
    };
    for b in r["bodies"].as_array().into_iter().flatten() {
        let body = s(&b["body"]);
        for f in b["features"].as_array().into_iter().flatten() {
            let Some(fid) = f["id"].as_i64() else { continue };
            for (id, name, des, point) in &found {
                if *id == fid {
                    let (major, pitch) = crate::iso::parse_metric(des).unwrap_or((0.0, 0.0));
                    m.cut_threads.push(CutThread { body: body.clone(), feature: name.clone(), feature_id: fid, designation: des.clone(), major, pitch, point: *point });
                }
            }
        }
    }
}

/// Through or blind: a point just past the far end of the hole, on its axis, is outside the
/// body for a through hole and inside the material for a blind one.
fn classify_through(host: &mut dyn Host, m: &mut Model) {
    let mut bodies: Vec<String> = m.holes.iter().map(|h| h.body.clone()).collect();
    bodies.sort();
    bodies.dedup();
    for body in bodies {
        let idx: Vec<usize> = (0..m.holes.len()).filter(|&i| m.holes[i].body == body).collect();
        for chunk in idx.chunks(256) {
            let points: Vec<Value> = chunk
                .iter()
                .map(|&i| {
                    let h = &m.holes[i];
                    let p = add(h.at, scale(h.axis, h.depth + 0.05));
                    json!([p[0], p[1], p[2]])
                })
                .collect();
            let Ok(r) = host.run("inspect.classify_points", &json!({"body": body, "points": points})) else { continue };
            for (k, &i) in chunk.iter().enumerate() {
                m.holes[i].through = match r["results"][k]["class"].as_str() {
                    Some("outside") => Some(true),
                    Some("inside") => Some(false),
                    _ => None,
                };
            }
        }
    }
}

/// A body's triangle mesh in world millimetres (top-level bodies only: SolidCraft gives the mesh
/// in its component's frame).
#[derive(Clone)]
pub struct Mesh {
    pub positions: Vec<[f64; 3]>,
    pub triangles: Vec<[usize; 3]>,
}

pub fn mesh(host: &mut dyn Host, body: &str) -> Result<Mesh, String> {
    // The host ends the whole entry when a reply would exceed its transfer budget (16384
    // triangles), so never ask for a mesh that might. Start coarse and refine one step at a
    // time, predicting each step's size from how fast the last step grew (curved faces grow
    // anywhere from 1/sqrt to 1/tolerance); stop well short of the budget.
    const STEPS: [f64; 4] = [0.5, 0.2, 0.05, 0.02];
    const SAFE: f64 = 10000.0;
    let mut best = mesh_at(host, body, STEPS[0])?;
    let mut growth = 1.0; // exponent: triangles ~ (1/tolerance)^growth; 1 until measured
    for w in STEPS.windows(2) {
        let (from, to) = (w[0], w[1]);
        let n = best.triangles.len().max(1) as f64;
        if n * (from / to).powf(growth) > SAFE {
            break;
        }
        match mesh_at(host, body, to) {
            Ok(finer) => {
                let m = finer.triangles.len().max(1) as f64;
                growth = ((m / n).ln() / (from / to).ln()).max(0.5);
                best = finer;
            }
            Err(_) => break,
        }
    }
    Ok(best)
}

fn mesh_at(host: &mut dyn Host, body: &str, tol: f64) -> Result<Mesh, String> {
    let r = host.run("model.mesh", &json!({"body": body, "tolerance": tol})).map_err(|e| format!("model.mesh: {e}"))?;
    if r["component"].as_i64().is_some_and(|c| c != 0) {
        return Err(format!("{body} is inside a component; ray checks read top-level bodies only in this version"));
    }
    let positions = r["positions"].as_array().into_iter().flatten().filter_map(v3).collect::<Vec<_>>();
    let triangles = r["triangles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| {
            let a = t.as_array()?;
            Some([a.first()?.as_u64()? as usize, a.get(1)?.as_u64()? as usize, a.get(2)?.as_u64()? as usize])
        })
        .filter(|t| t.iter().all(|&i| i < positions.len()))
        .collect();
    Ok(Mesh { positions, triangles })
}

pub fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// Cast rays (`view.pick`, every body each ray meets) and return, per ray, where it first
/// meets `body`: the depth and the face's outward normal there. At most 512 rays per request.
pub fn ray_hits(host: &mut dyn Host, rays: &[([f64; 3], [f64; 3])], body: &str) -> Result<Vec<Option<(f64, [f64; 3])>>, String> {
    let mut out = Vec::with_capacity(rays.len());
    for chunk in rays.chunks(512) {
        let list: Vec<Value> = chunk.iter().map(|(o, d)| json!({"origin": [o[0], o[1], o[2]], "dir": [d[0], d[1], d[2]]})).collect();
        let r = host.run("view.pick", &json!({"rays": list, "all": true, "clouds": false}))?;
        let hits = r["hits"].as_array().cloned().unwrap_or_default();
        for k in 0..chunk.len() {
            let h = hits.get(k).and_then(|h| h.as_array()).and_then(|hs| hs.iter().find(|h| h["body"].as_str() == Some(body)).cloned());
            out.push(h.and_then(|h| Some((h["depth"].as_f64()?, v3(&h["normal"]).unwrap_or_default()))));
        }
    }
    Ok(out)
}
