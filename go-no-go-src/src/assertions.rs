//! The assertion language. Besides sizes, holes, threads and pairs, it has
//! `fit` (an intended overlap), `moves` (a joint sweep), `room` (travel room along a direction),
//! `runs` (a body follows a straight line, e.g. a wire), `slot`, `min_wall` (measured here) and
//! `printable` (3D printing in the body's stated direction and material).
//!
//! One assertion per line; `#` starts a comment; commas are spaces; keywords ignore case.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tol {
    Default,
    Abs(f64),
    Pct(f64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct HoleSpec {
    pub d: f64,
    pub dtol: Tol,
    pub through: Option<bool>,
    /// Unit axis, compared without sign.
    pub axis: Option<[f64; 3]>,
    pub axis_label: Option<char>,
    pub atol_deg: f64,
    pub depth: Option<f64>,
    pub count: u64,
    pub at: Option<Vec<f64>>,
    pub at_tol: f64,
    /// For `slot`: the slot's length (the hole's `d` is its width).
    pub len: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PrintSpec {
    /// Supports are acceptable: overhang is reported, not failed.
    pub supports: bool,
    /// Printed in an enclosed, heated chamber (larger parts in warping materials).
    pub enclosed: bool,
    /// Overhang angle from vertical that prints without support.
    pub overhang_deg: f64,
    /// Overhang area (mm²) still counted as support-free.
    pub max_overhang_mm2: f64,
    pub bed: Option<[f64; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FitKind {
    Thread,
    Press,
    Any,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Assertion {
    SingleSolid,
    Solids(u64),
    Bbox { dims: [f64; 3], tol: Tol },
    Volume { v: f64, tol: Tol },
    Holes(u64),
    Hole(HoleSpec),
    Thread { d: f64, p: Option<f64>, female: Option<bool>, depth_min: Option<f64>, count: Option<u64> },
    NoOverlap { a: String, b: String },
    Contact { a: String, b: String, min_volume: f64 },
    Clearance { a: String, b: String, min: f64 },
    Seated { a: String, b: String, gap: f64 },
    Fit { a: String, b: String, kind: FitKind, max: Option<f64>, reason: Option<String> },
    Moves { joint: String, from: f64, to: f64 },
    /// `room A B along=+X min=60`: A can move this far along the direction before touching B.
    Room { a: String, b: String, dir: [f64; 3], dir_label: String, min: f64 },
    /// `runs axis=Z at=(x,y) from=z0 to=z1` on a body: the line lies inside the body.
    Runs { axis: usize, at: [f64; 2], from: f64, to: f64 },
    /// `slot w=3 l=20 ...` on a body, matched like `hole`.
    Slot(HoleSpec),
    /// `min_wall 1.2` on a body: the thinnest wall, measured with rays from the body's surface.
    MinWall(f64),
    /// `printable [supports] [enclosed] [overhang=45] [max=25] [bed=(x,y,z)]` on a body: it prints
    /// in its stated direction and material: no overhang needing support (unless `supports`), a
    /// face on the bed, walls thick enough for the nozzle, a warp risk that isn't high, and, with
    /// `bed=`, it fits the build volume.
    Printable(PrintSpec),
    /// A kind the language knows that this version cannot evaluate in SolidCraft yet.
    Unsupported { kind: String, why: &'static str },
}

impl Assertion {
    /// Whether the assertion belongs to the whole design rather than one body.
    pub fn is_design_level(&self) -> bool {
        matches!(
            self,
            Assertion::Solids(_)
                | Assertion::NoOverlap { .. }
                | Assertion::Contact { .. }
                | Assertion::Clearance { .. }
                | Assertion::Seated { .. }
                | Assertion::Fit { .. }
                | Assertion::Moves { .. }
                | Assertion::Room { .. }
        )
    }

    /// Requirements that restate a size (bounding box, volume, solid count). They pass for any
    /// model built to the same numbers, so the report counts them apart from the rest.
    pub fn is_size(&self) -> bool {
        matches!(self, Assertion::SingleSolid | Assertion::Solids(_) | Assertion::Bbox { .. } | Assertion::Volume { .. })
    }
}

/// Strip the comment; `None` for a blank line.
pub fn clean(line: &str) -> Option<String> {
    let s = line.split('#').next().unwrap_or("").trim();
    (!s.is_empty()).then(|| s.to_string())
}

fn num(s: &str) -> Option<f64> {
    let s = s.trim().trim_end_matches("mm").trim_end_matches("mm3").trim_end_matches("mm³");
    s.parse::<f64>().ok().filter(|x| x.is_finite())
}

fn tol(s: &str) -> Option<Tol> {
    if let Some(p) = s.strip_suffix('%') {
        num(p).map(Tol::Pct)
    } else {
        num(s).map(Tol::Abs)
    }
}

/// Pull `name=(a,b,c)` vectors out of a line before the commas become spaces.
fn take_vectors(line: &str) -> (String, Vec<(String, Vec<f64>)>, Option<String>) {
    let mut rest = String::new();
    let mut found = Vec::new();
    let mut err = None;
    let mut s = line;
    while let Some(open) = s.find('(') {
        let before = &s[..open];
        let key_start = before.rfind(|c: char| c.is_whitespace()).map(|i| i + 1).unwrap_or(0);
        let key = before[key_start..].trim_end().trim_end_matches('=').trim().to_ascii_lowercase();
        let Some(close) = s[open..].find(')') else {
            err = Some("unclosed `(`".to_string());
            rest.push_str(s);
            s = "";
            break;
        };
        let inner = &s[open + 1..open + close];
        let vals: Option<Vec<f64>> = inner.split(',').map(num).collect();
        match vals {
            Some(v) if !key.is_empty() => found.push((key, v)),
            _ => err = Some(format!("cannot read the vector `({inner})`")),
        }
        rest.push_str(&before[..key_start]);
        rest.push(' ');
        s = &s[open + close + 1..];
    }
    rest.push_str(s);
    (rest, found, err)
}

fn unit(v: &[f64]) -> Option<[f64; 3]> {
    if v.len() != 3 {
        return None;
    }
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (n > 1e-12).then(|| [v[0] / n, v[1] / n, v[2] / n])
}

/// Parse one line. `Err` is the reason it lands in `unparsed`.
pub fn parse(line: &str) -> Result<Assertion, String> {
    // `reason=` takes the rest of the line, so it may hold spaces (and quotes, which are dropped).
    let (line, reason_text) = match line.to_ascii_lowercase().find("reason=") {
        Some(i) => {
            let r = line[i + 7..].trim().trim_matches(|c| c == '"' || c == '\'').replace('_', " ");
            (line[..i].to_string(), Some(r))
        }
        None => (line.to_string(), None),
    };
    let line = line.as_str();
    let (rest, vectors, verr) = take_vectors(line);
    if let Some(e) = verr {
        return Err(e);
    }
    // Body names may contain spaces inside double quotes: `seated "Base Plate" Bracket`.
    let mut quoted = String::new();
    let mut inside = false;
    for c in rest.chars() {
        match c {
            '"' => inside = !inside,
            ' ' | ',' if inside => quoted.push('\u{1}'),
            c => quoted.push(c),
        }
    }
    if inside {
        return Err("unclosed `\"`".into());
    }
    let text = quoted.replace(',', " ");
    let owned: Vec<String> = text.split_whitespace().map(|t| t.replace('\u{1}', " ")).collect();
    let toks: Vec<&str> = owned.iter().map(|t| t.as_str()).collect();
    let Some(head) = toks.first() else { return Err("empty".into()) };
    let head = head.to_ascii_lowercase();
    let args = &toks[1..];
    let kv = |t: &str| -> Option<(String, String)> {
        let (k, v) = t.split_once('=')?;
        Some((k.to_ascii_lowercase(), v.to_string()))
    };
    let two_names = |what: &str| -> Result<(String, String), String> {
        let names: Vec<&str> = args.iter().copied().filter(|t| !t.contains('=')).collect();
        if names.len() < 2 {
            return Err(format!("`{what}` needs two body names: `{what} A B`"));
        }
        Ok((names[0].to_string(), names[1].to_string()))
    };
    match head.as_str() {
        "single_solid" => Ok(Assertion::SingleSolid),
        "solids" => {
            let n = args.first().and_then(|t| t.parse::<u64>().ok()).ok_or("`solids` needs a whole number: `solids 3`")?;
            Ok(Assertion::Solids(n))
        }
        "bbox" => {
            let nums: Vec<f64> = args.iter().filter(|t| !t.contains('=')).filter_map(|t| num(t)).collect();
            if nums.len() != 3 {
                return Err("`bbox` needs three sizes: `bbox 60 40 12 [tol=0.5|tol=3%]`".into());
            }
            let mut t = Tol::Default;
            for a in args {
                if let Some((k, v)) = kv(a) {
                    if k == "tol" {
                        t = tol(&v).ok_or("bad `tol`")?;
                    } else {
                        return Err(format!("unknown key `{k}` for bbox"));
                    }
                }
            }
            Ok(Assertion::Bbox { dims: [nums[0], nums[1], nums[2]], tol: t })
        }
        "volume" => {
            let v = args.first().and_then(|t| num(t)).ok_or("`volume` needs a number in mm³: `volume 12000 [tol=5%]`")?;
            let mut t = Tol::Default;
            for a in &args[1..] {
                match kv(a) {
                    Some((k, val)) if k == "tol" => t = tol(&val).ok_or("bad `tol`")?,
                    _ => return Err(format!("unknown token `{a}` for volume")),
                }
            }
            Ok(Assertion::Volume { v, tol: t })
        }
        "holes" => {
            let n = args.first().and_then(|t| t.parse::<u64>().ok()).ok_or("`holes` needs a whole number: `holes 4`")?;
            Ok(Assertion::Holes(n))
        }
        "hole" => parse_hole(args, &vectors, false),
        "thread" => parse_thread(args),
        "no_overlap" => two_names("no_overlap").map(|(a, b)| Assertion::NoOverlap { a, b }),
        "contact" => {
            let (a, b) = two_names("contact")?;
            let mut min_volume = 1.0;
            for t in args {
                if let Some((k, v)) = kv(t) {
                    if k == "min_volume" {
                        min_volume = num(&v).ok_or("bad `min_volume`")?;
                    } else {
                        return Err(format!("unknown key `{k}` for contact"));
                    }
                }
            }
            Ok(Assertion::Contact { a, b, min_volume })
        }
        "clearance" => {
            if args.iter().any(|t| t.eq_ignore_ascii_case("over")) {
                return Ok(Assertion::Unsupported {
                    kind: "swept clearance".into(),
                    why: "sweeps along a world axis are not in this version; declare a joint and use `moves JOINT from=a to=b`",
                });
            }
            let (a, b) = two_names("clearance")?;
            let mut min = 0.0;
            for t in args {
                if let Some((k, v)) = kv(t) {
                    if k == "min" {
                        min = num(&v).ok_or("bad `min`")?;
                    } else {
                        return Err(format!("unknown key `{k}` for clearance"));
                    }
                }
            }
            Ok(Assertion::Clearance { a, b, min })
        }
        "seated" => {
            let (a, b) = two_names("seated")?;
            let mut gap = 0.05;
            for t in args {
                if let Some((k, v)) = kv(t) {
                    if k == "gap" {
                        gap = num(&v).ok_or("bad `gap`")?;
                    } else {
                        return Err(format!("unknown key `{k}` for seated"));
                    }
                }
            }
            Ok(Assertion::Seated { a, b, gap })
        }
        "fit" => {
            let names: Vec<&str> = args.iter().copied().filter(|t| !t.contains('=')).collect();
            let reason_text = reason_text.clone();
            if names.len() < 2 {
                return Err("`fit` needs two body names: `fit A B [thread|press|any] [max=mm3] [reason=...]`".into());
            }
            let mut kind = FitKind::Any;
            if let Some(k) = names.get(2) {
                kind = match k.to_ascii_lowercase().as_str() {
                    "thread" => FitKind::Thread,
                    "press" => FitKind::Press,
                    "any" => FitKind::Any,
                    other => return Err(format!("unknown fit kind `{other}`: thread, press or any")),
                };
            }
            if names.len() > 3 {
                return Err(format!("unexpected `{}` in fit: write `fit A B [thread|press|any] [max=mm3] [reason=any text]` (reason= last)", names[3]));
            }
            let (mut max, reason) = (None, reason_text);
            for t in args {
                if let Some((k, v)) = kv(t) {
                    match k.as_str() {
                        "max" => max = Some(num(&v).ok_or("bad `max`")?),
                        _ => return Err(format!("unknown key `{k}` for fit")),
                    }
                }
            }
            Ok(Assertion::Fit { a: names[0].into(), b: names[1].into(), kind, max, reason })
        }
        "moves" => {
            let joint = args.iter().find(|t| !t.contains('=')).ok_or("`moves` needs a joint name: `moves JOINT from=0 to=60`")?;
            let (mut from, mut to) = (None, None);
            for t in args {
                if let Some((k, v)) = kv(t) {
                    match k.as_str() {
                        "from" => from = num(&v),
                        "to" => to = num(&v),
                        _ => return Err(format!("unknown key `{k}` for moves")),
                    }
                }
            }
            match (from, to) {
                (Some(from), Some(to)) => Ok(Assertion::Moves { joint: joint.to_string(), from, to }),
                _ => Err("`moves` needs from= and to=".into()),
            }
        }
        "min_wall" => {
            let t = args.first().and_then(|t| num(t)).ok_or("`min_wall` needs a thickness: `min_wall 1.2`")?;
            Ok(Assertion::MinWall(t))
        }
        "room" => {
            let (a, b) = two_names("room")?;
            let (mut dir, mut label, mut min) = (None, String::new(), None);
            for t in args {
                if let Some((k, v)) = kv(t) {
                    match k.as_str() {
                        "along" | "dir" => {
                            let lv = v.to_ascii_lowercase();
                            let (sign, ax) = match lv.strip_prefix('-') {
                                Some(r) => (-1.0, r.to_string()),
                                None => (1.0, lv.trim_start_matches('+').to_string()),
                            };
                            let i = match ax.as_str() {
                                "x" => 0,
                                "y" => 1,
                                "z" => 2,
                                _ => return Err(format!("unknown direction `{v}`: +X, -X, +Y, -Y, +Z, -Z or along=(x,y,z)")),
                            };
                            let mut d = [0.0; 3];
                            d[i] = sign;
                            dir = Some(d);
                            label = format!("{}{}", if sign < 0.0 { "-" } else { "+" }, ax.to_ascii_uppercase());
                        }
                        "min" => min = Some(num(&v).ok_or("bad `min`")?),
                        _ => return Err(format!("unknown key `{k}` for room")),
                    }
                }
            }
            for (k, v) in &vectors {
                if k == "along" || k == "dir" {
                    dir = Some(unit(v).ok_or("`along=(x,y,z)` needs three numbers, not all zero")?);
                    label = format!("({})", v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(", "));
                }
            }
            let dir = dir.ok_or("`room` needs a direction: `room A B along=+X min=60`")?;
            let min = min.ok_or("`room` needs `min=`: `room A B along=+X min=60`")?;
            Ok(Assertion::Room { a, b, dir, dir_label: label, min })
        }
        "runs" => {
            let (mut axis, mut from, mut to) = (None, None, None);
            for t in args {
                if let Some((k, v)) = kv(t) {
                    match k.as_str() {
                        "axis" => {
                            axis = Some(match v.to_ascii_lowercase().as_str() {
                                "x" => 0,
                                "y" => 1,
                                "z" => 2,
                                _ => return Err(format!("unknown axis `{v}` for runs: X, Y or Z")),
                            })
                        }
                        "from" => from = Some(num(&v).ok_or("bad `from`")?),
                        "to" => to = Some(num(&v).ok_or("bad `to`")?),
                        _ => return Err(format!("unknown key `{k}` for runs")),
                    }
                }
            }
            let at = vectors.iter().find(|(k, _)| k == "at").map(|(_, v)| v.clone());
            let usage = "`runs axis=Z at=(x,y) from=z0 to=z1`: the body covers that straight line (at= gives the other two coordinates, in X, Y, Z order)";
            match (axis, at, from, to) {
                (Some(axis), Some(at), Some(from), Some(to)) if at.len() == 2 => Ok(Assertion::Runs { axis, at: [at[0], at[1]], from, to }),
                _ => Err(usage.into()),
            }
        }
        "slot" => parse_hole(args, &vectors, true),
        "printable" => {
            let mut p = PrintSpec {
                supports: false,
                enclosed: false,
                overhang_deg: crate::print::DEFAULT_OVERHANG_DEG,
                max_overhang_mm2: crate::print::DEFAULT_MAX_OVERHANG_MM2,
                bed: None,
            };
            let usage = "`printable [supports] [enclosed] [overhang=45] [max=25] [bed=(x,y,z)]`";
            for t in args {
                match kv(t) {
                    Some((k, v)) => match k.as_str() {
                        "overhang" => {
                            p.overhang_deg = num(v.trim_end_matches('°').trim_end_matches("deg")).filter(|a| *a > 0.0 && *a < 90.0).ok_or("`overhang=` takes an angle from vertical between 0 and 90, e.g. 45")?
                        }
                        "max" => p.max_overhang_mm2 = num(&v).filter(|a| *a >= 0.0).ok_or("`max=` takes an overhang area in mm², e.g. 25")?,
                        "supports" => p.supports = !matches!(v.to_ascii_lowercase().as_str(), "no" | "none" | "false" | "0"),
                        _ => return Err(format!("unknown key `{k}` for printable: {usage}")),
                    },
                    None => match t.to_ascii_lowercase().as_str() {
                        "supports" | "supported" => p.supports = true,
                        "enclosed" | "enclosure" => p.enclosed = true,
                        other => return Err(format!("unknown word `{other}` for printable: {usage}")),
                    },
                }
            }
            for (k, v) in &vectors {
                match k.as_str() {
                    "bed" if v.len() == 3 && v.iter().all(|x| *x > 0.0) => p.bed = Some([v[0], v[1], v[2]]),
                    "bed" => return Err("`bed=(x,y,z)` takes the build volume in mm, e.g. bed=(256,256,256)".into()),
                    _ => return Err(format!("unknown key `{k}` for printable: {usage}")),
                }
            }
            Ok(Assertion::Printable(p))
        }
        "min_section" => Ok(Assertion::Unsupported { kind: head, why: "section-area analysis is not in this version" }),
        "assembles" | "engages" | "retained" => {
            Ok(Assertion::Unsupported { kind: head, why: "snap-fit checks are not in this version" })
        }
        "dist" => Ok(Assertion::Unsupported { kind: head, why: "feature-to-feature distances are not in this version" }),
        _ => Err(format!("unknown check `{head}`")),
    }
}

fn parse_hole(args: &[&str], vectors: &[(String, Vec<f64>)], slot: bool) -> Result<Assertion, String> {
    let mut h = HoleSpec {
        d: f64::NAN,
        dtol: Tol::Default,
        through: None,
        axis: None,
        axis_label: None,
        atol_deg: 5.0,
        depth: None,
        count: 1,
        at: None,
        at_tol: 0.5,
        len: None,
    };
    for (k, v) in vectors {
        match k.as_str() {
            "axis" => h.axis = Some(unit(v).ok_or("`axis=(x,y,z)` needs three numbers, not all zero")?),
            "at" => {
                if v.len() != 2 && v.len() != 3 {
                    return Err("`at=` takes two or three numbers".into());
                }
                h.at = Some(v.clone());
            }
            other => return Err(format!("unknown vector key `{other}` for hole")),
        }
    }
    let mut pending_tol: Option<String> = None;
    for t in args {
        let lower = t.to_ascii_lowercase();
        if let Some((k, v)) = lower.split_once('=') {
            match k {
                "d" | "dia" | "diameter" | "w" | "width" => h.d = num(v).ok_or("bad diameter")?,
                "l" | "len" | "length" if slot => h.len = Some(num(v).ok_or("bad slot length")?),
                "depth" => h.depth = Some(num(v).ok_or("bad depth")?),
                "count" => h.count = v.parse().map_err(|_| "bad count")?,
                "atol" => h.atol_deg = num(v).ok_or("bad atol")?,
                "tol" => pending_tol = Some(v.to_string()),
                "axis" => {
                    h.axis_label = Some(match v {
                        "x" => 'X',
                        "y" => 'Y',
                        "z" => 'Z',
                        _ => return Err(format!("unknown axis `{v}`: X, Y, Z or (x,y,z)")),
                    })
                }
                _ => {} // unknown keys on `hole` are ignored
            }
        } else if lower == "through" {
            h.through = Some(true);
        } else if lower == "blind" {
            h.through = Some(false);
        } else if let Some(v) = lower.strip_prefix('ø').or_else(|| lower.strip_prefix("Ø")) {
            h.d = num(v).ok_or("bad diameter")?;
        } else if lower.ends_with("mm") && h.d.is_nan() {
            h.d = num(&lower).ok_or("bad diameter")?;
        }
    }
    if let Some(t) = pending_tol {
        if h.at.is_some() && !t.ends_with('%') {
            h.at_tol = num(&t).ok_or("bad tol")?;
        } else {
            h.dtol = tol(&t).ok_or("bad tol")?;
        }
    }
    if slot && (h.d.is_nan() || h.len.is_none()) {
        return Err("`slot` needs a width and length: `slot w=6 l=20 [through|blind] [axis=Z] [depth=8] [count=2]`".into());
    }
    if h.d.is_nan() {
        return Err("`hole` needs a diameter: `hole d=3 [through|blind] [axis=Z] [depth=8] [count=4]`".into());
    }
    if let Some(l) = h.axis_label {
        h.axis = Some(match l {
            'X' => [1.0, 0.0, 0.0],
            'Y' => [0.0, 1.0, 0.0],
            _ => [0.0, 0.0, 1.0],
        });
    }
    Ok(if slot { Assertion::Slot(h) } else { Assertion::Hole(h) })
}

fn parse_thread(args: &[&str]) -> Result<Assertion, String> {
    let spec = args.first().ok_or("`thread` needs a size: `thread M6 [female|male] [depth>=8] [count=2]`")?;
    let s = spec.to_ascii_uppercase();
    if s.starts_with('G') || s.starts_with("NPT") {
        return Ok(Assertion::Unsupported { kind: "thread (pipe)".into(), why: "pipe threads are not in this version" });
    }
    let rest = s.strip_prefix('M').ok_or_else(|| format!("unknown thread `{spec}`: M6, M8x1, ..."))?;
    let (d, p) = match rest.split_once('X') {
        Some((d, p)) => (num(d).ok_or("bad thread size")?, Some(num(p).ok_or("bad thread pitch")?)),
        None => (num(rest).ok_or("bad thread size")?, None),
    };
    let (mut female, mut depth_min, mut count) = (None, None, None);
    for t in &args[1..] {
        let lower = t.to_ascii_lowercase();
        match lower.as_str() {
            "female" | "internal" => female = Some(true),
            "male" | "external" => female = Some(false),
            _ => {
                if let Some(v) = lower.strip_prefix("depth>=") {
                    depth_min = Some(num(v).ok_or("bad depth")?);
                } else if let Some(v) = lower.strip_prefix("count=") {
                    count = Some(v.parse().map_err(|_| "bad count")?);
                } else if lower.starts_with("mode=") || lower.starts_with("construction=") {
                    // How the thread is modelled: irrelevant to a SolidCraft thread feature.
                } else if lower.starts_with("length=") {
                    return Err("`length=` is not a thread key: write `depth>=N` for the engaged length".into());
                } else {
                    return Err(format!("unknown token `{t}` for thread"));
                }
            }
        }
    }
    Ok(Assertion::Thread { d, p, female, depth_min, count })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_common_lines() {
        assert_eq!(parse("single_solid"), Ok(Assertion::SingleSolid));
        assert_eq!(parse("bbox 60, 40, 12"), Ok(Assertion::Bbox { dims: [60.0, 40.0, 12.0], tol: Tol::Default }));
        assert_eq!(parse("bbox 60 40 12 tol=3%"), Ok(Assertion::Bbox { dims: [60.0, 40.0, 12.0], tol: Tol::Pct(3.0) }));
        let Ok(Assertion::Hole(h)) = parse("hole d=3 blind count=4") else { panic!() };
        assert_eq!((h.d, h.through, h.count), (3.0, Some(false), 4));
        let Ok(Assertion::Hole(h)) = parse("hole d=5 axis=(0, 0.7071, 0.7071) atol=5") else { panic!() };
        assert!((h.axis.unwrap()[1] - 0.70710678).abs() < 1e-6);
        let Ok(Assertion::Hole(h)) = parse("hole d=5 axis=Z at=(10,20) tol=0.3") else { panic!() };
        assert_eq!((h.at.clone().unwrap(), h.at_tol, h.axis_label), (vec![10.0, 20.0], 0.3, Some('Z')));
        assert_eq!(
            parse("thread M30x1 male depth>=80"),
            Ok(Assertion::Thread { d: 30.0, p: Some(1.0), female: Some(false), depth_min: Some(80.0), count: None })
        );
        assert!(parse("thread M30x1 external length=80").is_err());
        assert_eq!(parse("min_wall 1.2"), Ok(Assertion::MinWall(1.2)));
        let Ok(Assertion::Printable(p)) = parse("printable enclosed overhang=50 bed=(256, 256, 250)") else { panic!() };
        assert!(p.enclosed && !p.supports && p.overhang_deg == 50.0 && p.bed == Some([256.0, 256.0, 250.0]));
        assert_eq!(parse("printable").map(|a| matches!(a, Assertion::Printable(PrintSpec { supports: false, .. }))), Ok(true));
        assert!(parse("printable sideways").is_err());
        assert!(parse("printable overhang=95").is_err());
        assert!(matches!(parse("fit Stud Plate thread reason=tapped_hole"), Ok(Assertion::Fit { kind: FitKind::Thread, .. })));
        let Ok(Assertion::Fit { reason, .. }) = parse("fit Drum Shaft any reason=drum turns and screws along") else { panic!() };
        assert_eq!(reason.as_deref(), Some("drum turns and screws along"));
        let Ok(Assertion::Room { dir, min, dir_label, .. }) = parse("room Drum Frame along=-X min=60") else { panic!() };
        assert_eq!((dir, min, dir_label.as_str()), ([-1.0, 0.0, 0.0], 60.0, "-X"));
        assert_eq!(parse("runs axis=Z at=(0,0) from=100 to=400"), Ok(Assertion::Runs { axis: 2, at: [0.0, 0.0], from: 100.0, to: 400.0 }));
        let Ok(Assertion::Slot(h)) = parse("slot w=6 l=20 through count=2") else { panic!() };
        assert_eq!((h.d, h.len, h.count), (6.0, Some(20.0), 2));
        assert!(parse("slot w=6").is_err());
        assert_eq!(parse("seated \"Base Plate\" \"L Bracket\" gap=0.1"), Ok(Assertion::Seated { a: "Base Plate".into(), b: "L Bracket".into(), gap: 0.1 }));
        assert!(parse("seated \"Base Plate Bracket").is_err());
        assert!(parse("frobnicate 3").is_err());
        assert_eq!(clean("  # just a comment"), None);
    }
}
