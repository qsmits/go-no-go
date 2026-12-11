//! 3D printing knowledge: what a body's mesh says about printing it in a given direction
//! (overhang, bed contact, footprint), and what a material says about warping.
//!
//! The thresholds are rules of thumb for FDM printing, stated as such in every message.

use crate::model::{Mesh, cross, dot, norm, scale, sub};

/// Faces within this height of the bed are the first layer, not an overhang.
pub const BASE_EXCLUSION_MM: f64 = 0.5;
/// Overhang area (mm²) up to which a part still counts as support-free: small chamfer ends,
/// short bridges, the roof of a small horizontal hole.
pub const DEFAULT_MAX_OVERHANG_MM2: f64 = 25.0;
/// Overhang angle from vertical that prints without support.
pub const DEFAULT_OVERHANG_DEG: f64 = 45.0;
/// The nozzle assumed when none is stated.
pub const DEFAULT_NOZZLE_MM: f64 = 0.4;

/// The thinnest wall that prints reliably: two perimeters, and never under 1 mm.
pub fn min_printable_wall(nozzle: f64) -> f64 {
    (2.0 * nozzle).max(1.0)
}

/// `+Z`, `-x`, `Y` … as a unit vector and its canonical label.
pub fn parse_up(s: &str) -> Option<([f64; 3], String)> {
    let l = s.trim().to_ascii_lowercase();
    let (sign, ax) = match l.strip_prefix('-') {
        Some(r) => (-1.0, r),
        None => (1.0, l.trim_start_matches('+')),
    };
    let i = match ax {
        "x" => 0,
        "y" => 1,
        "z" => 2,
        _ => return None,
    };
    let mut v = [0.0; 3];
    v[i] = sign;
    Some((v, format!("{}{}", if sign < 0.0 { "-" } else { "+" }, ax.to_ascii_uppercase())))
}

/// What printing a body with `up` pointing away from the bed looks like.
#[derive(Clone, Debug, PartialEq)]
pub struct Metrics {
    /// Area of downward faces steeper than the overhang angle, above the first layer (mm²).
    pub overhang_mm2: f64,
    /// Area-weighted centre of that overhang, and the box it spans (world mm).
    pub overhang_at: Option<[f64; 3]>,
    pub overhang_min: Option<[f64; 3]>,
    pub overhang_max: Option<[f64; 3]>,
    /// Area of faces lying flat on the bed (mm²).
    pub bed_contact_mm2: f64,
    /// The bed contact's extent in the bed plane (longer side first, mm); zero without contact.
    pub footprint: [f64; 2],
    /// The whole body's extent in the bed plane (longer side first) and its height (mm).
    pub plan: [f64; 2],
    pub height: f64,
    /// Height of the bed plane along `up` (world mm).
    pub base: f64,
}

/// The two in-plane axes for a cardinal `up`.
fn plane_axes(up: [f64; 3]) -> (usize, usize) {
    let i = (0..3).max_by(|&a, &b| up[a].abs().total_cmp(&up[b].abs())).unwrap_or(2);
    match i {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    }
}

fn extent(points: impl Iterator<Item = [f64; 3]>, (a, b): (usize, usize)) -> [f64; 2] {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for p in points {
        for (k, i) in [a, b].into_iter().enumerate() {
            lo[k] = lo[k].min(p[i]);
            hi[k] = hi[k].max(p[i]);
        }
    }
    if lo[0] > hi[0] {
        return [0.0, 0.0];
    }
    let (x, y) = (hi[0] - lo[0], hi[1] - lo[1]);
    [x.max(y), x.min(y)]
}

/// Measure a closed mesh (outward-wound triangles) for printing with `up` away from the bed.
pub fn measure(mesh: &Mesh, up: [f64; 3], overhang_deg: f64) -> Metrics {
    let heights: Vec<f64> = mesh.positions.iter().map(|p| dot(*p, up)).collect();
    let base = heights.iter().cloned().fold(f64::INFINITY, f64::min);
    let top = heights.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let steep = overhang_deg.to_radians().sin();
    let flat = 5f64.to_radians().cos();
    let (mut over, mut contact) = (0.0, 0.0);
    let mut centre = [0.0; 3];
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut on_bed: Vec<[f64; 3]> = Vec::new();
    for t in &mesh.triangles {
        let [a, b, c] = t.map(|i| mesh.positions[i]);
        let n = cross(sub(b, a), sub(c, a));
        let len = norm(n);
        if len < 1e-12 {
            continue;
        }
        let area = len / 2.0;
        let down = -dot(n, up) / len; // 1 for a face looking straight at the bed
        let h = t.map(|i| heights[i] - base);
        if down >= flat && h.iter().all(|&z| z < 0.05) {
            contact += area;
            on_bed.extend([a, b, c]);
            continue;
        }
        let mid = scale(crate::model::add(crate::model::add(a, b), c), 1.0 / 3.0);
        if down > steep && dot(mid, up) - base > BASE_EXCLUSION_MM {
            over += area;
            centre = crate::model::add(centre, scale(mid, area));
            for p in [a, b, c] {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
        }
    }
    let axes = plane_axes(up);
    Metrics {
        overhang_mm2: over,
        overhang_at: (over > 0.0).then(|| scale(centre, 1.0 / over)),
        overhang_min: (over > 0.0).then_some(lo),
        overhang_max: (over > 0.0).then_some(hi),
        bed_contact_mm2: contact,
        footprint: extent(on_bed.into_iter(), axes),
        plan: extent(mesh.positions.iter().copied(), axes),
        height: if top >= base { top - base } else { 0.0 },
        base,
    }
}

/// Bed contact from the body's exact faces (`model.faces`): the planar faces looking straight
/// down at the bed and lying on it. A mesh would count the flat strip it puts under a cylinder.
pub fn exact_bed_contact(faces: &serde_json::Value, up: [f64; 3], base: f64) -> f64 {
    let flat = 5f64.to_radians().cos();
    faces["faces"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let n = f["plane_normal"].as_array()?;
            let n = [n.first()?.as_f64()?, n.get(1)?.as_f64()?, n.get(2)?.as_f64()?];
            let c = f["centroid"].as_array()?;
            let c = [c.first()?.as_f64()?, c.get(1)?.as_f64()?, c.get(2)?.as_f64()?];
            (-dot(n, up) >= flat && (dot(c, up) - base).abs() < 0.05).then(|| f["area"].as_f64()).flatten()
        })
        .sum()
}

/// How much a material shrinks and lifts off the bed as it cools.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Warp {
    Low,
    Moderate,
    High,
}

pub struct Material {
    pub name: &'static str,
    pub warp: Warp,
    /// Longest bed footprint (mm) that usually prints flat on an open printer.
    pub open_mm: f64,
    /// The same in an enclosed, heated chamber.
    pub enclosed_mm: f64,
    pub note: &'static str,
}

/// Rules of thumb for common FDM filaments. Fibre-filled grades warp less: see [`material`].
const MATERIALS: &[(&[&str], Material)] = &[
    (&["pla"], Material { name: "PLA", warp: Warp::Low, open_mm: 250.0, enclosed_mm: 250.0, note: "" }),
    (&["petg", "pet", "pctg"], Material { name: "PETG", warp: Warp::Low, open_mm: 200.0, enclosed_mm: 250.0, note: "" }),
    (&["tpu", "tpe", "flex"], Material { name: "TPU", warp: Warp::Low, open_mm: 300.0, enclosed_mm: 300.0, note: "" }),
    (&["asa"], Material { name: "ASA", warp: Warp::Moderate, open_mm: 120.0, enclosed_mm: 220.0, note: "" }),
    (&["abs"], Material { name: "ABS", warp: Warp::High, open_mm: 80.0, enclosed_mm: 200.0, note: "" }),
    (&["pa", "nylon", "pa6", "pa12"], Material { name: "PA (nylon)", warp: Warp::High, open_mm: 60.0, enclosed_mm: 150.0, note: "dry the filament first" }),
    (&["pc", "polycarbonate"], Material { name: "PC", warp: Warp::High, open_mm: 60.0, enclosed_mm: 150.0, note: "" }),
    (&["pp", "polypropylene"], Material { name: "PP", warp: Warp::High, open_mm: 60.0, enclosed_mm: 120.0, note: "needs a PP-friendly bed surface" }),
];

pub fn known_materials() -> Vec<&'static str> {
    MATERIALS.iter().map(|(_, m)| m.name).collect()
}

/// Look a material up by name (`PETG`, `abs`, `PA-CF`, `PETG GF` …). The second value is the
/// factor fibre fill gives the usable size (carbon or glass fibre roughly halves shrinkage).
pub fn material(name: &str) -> Option<(&'static Material, f64)> {
    let l = name.trim().to_ascii_lowercase().replace(['-', '_', '+'], " ");
    let words: Vec<&str> = l.split_whitespace().collect();
    let filled = words.iter().any(|w| matches!(*w, "cf" | "gf" | "carbon" | "glass"));
    let base: Vec<&str> = words.iter().copied().filter(|w| !matches!(*w, "cf" | "gf" | "carbon" | "glass" | "fibre" | "fiber" | "filled")).collect();
    let key = base.join("");
    let key = key.trim_end_matches("cf").trim_end_matches("gf");
    MATERIALS.iter().find(|(names, _)| names.contains(&key)).map(|(_, m)| (m, if filled { 1.5 } else { 1.0 }))
}

/// Warping risk for a footprint (longest side, mm), with the reasoning in words.
pub fn warp_risk(name: &str, footprint: f64, enclosed: bool) -> Option<(Warp, String)> {
    let (m, fill) = material(name)?;
    let limit = if enclosed { m.enclosed_mm } else { m.open_mm } * fill;
    let ratio = footprint / limit;
    let risk = if ratio >= 1.0 {
        Warp::High
    } else if ratio >= 0.7 && m.warp != Warp::Low {
        Warp::Moderate
    } else {
        Warp::Low
    };
    let word = match risk {
        Warp::Low => "low",
        Warp::Moderate => "moderate",
        Warp::High => "high",
    };
    let filled = if fill > 1.0 { " (fibre-filled)" } else { "" };
    let room = if enclosed { "enclosed" } else { "open printer" };
    let mut text = format!(
        "warp risk {word}: {} mm footprint in {}{filled}, which usually prints flat up to about {} mm ({room}; rule of thumb)",
        crate::print::fmt(footprint),
        m.name,
        crate::print::fmt(limit)
    );
    if risk != Warp::Low {
        let mut tips = vec!["a brim", "rounded footprint corners"];
        if !enclosed && m.enclosed_mm > m.open_mm {
            tips.insert(0, "an enclosure");
        }
        tips.push("a smaller footprint (split the part, or turn it on its side)");
        if m.warp != Warp::Low {
            tips.push("PETG or a fibre-filled grade, if the part allows");
        }
        text.push_str(&format!("; consider {}", tips.join(", ")));
    }
    if !m.note.is_empty() && risk != Warp::Low {
        text.push_str(&format!("; {}", m.note));
    }
    Some((risk, text))
}

pub fn fmt(x: f64) -> String {
    let r = (x * 100.0).round() / 100.0;
    if (r - r.round()).abs() < 1e-9 { format!("{}", r.round() as i64) } else { format!("{r}") }
}

/// Whether a body's plan and height fit a build volume, turning it on the bed if needed.
pub fn fits_bed(m: &Metrics, bed: [f64; 3]) -> bool {
    let (bx, by) = (bed[0].max(bed[1]), bed[0].min(bed[1]));
    m.plan[0] <= bx + 1e-6 && m.plan[1] <= by + 1e-6 && m.height <= bed[2] + 1e-6
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An axis-aligned box as an outward-wound triangle mesh.
    pub fn boxm(lo: [f64; 3], hi: [f64; 3]) -> Mesh {
        let p = |x: usize, y: usize, z: usize| [if x == 0 { lo[0] } else { hi[0] }, if y == 0 { lo[1] } else { hi[1] }, if z == 0 { lo[2] } else { hi[2] }];
        let positions: Vec<[f64; 3]> = (0..8).map(|i| p(i & 1, (i >> 1) & 1, (i >> 2) & 1)).collect();
        // Corner index: x + 2y + 4z.
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let triangles = quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect();
        Mesh { positions, triangles }
    }

    fn join(a: Mesh, b: Mesh) -> Mesh {
        let off = a.positions.len();
        let mut positions = a.positions;
        positions.extend(b.positions);
        let mut triangles = a.triangles;
        triangles.extend(b.triangles.into_iter().map(|t| t.map(|i| i + off)));
        Mesh { positions, triangles }
    }

    #[test]
    fn box_mesh_is_outward() {
        let m = boxm([0.0; 3], [2.0, 3.0, 4.0]);
        // Divergence theorem: the signed volume of an outward mesh is positive.
        let v: f64 = m.triangles.iter().map(|t| {
            let [a, b, c] = t.map(|i| m.positions[i]);
            dot(a, cross(b, c)) / 6.0
        }).sum();
        assert!((v - 24.0).abs() < 1e-9, "{v}");
    }

    #[test]
    fn a_plate_flat_on_the_bed_has_no_overhang() {
        let m = measure(&boxm([0.0; 3], [100.0, 40.0, 5.0]), [0.0, 0.0, 1.0], 45.0);
        assert_eq!(m.overhang_mm2, 0.0);
        assert!((m.bed_contact_mm2 - 4000.0).abs() < 1e-6);
        assert_eq!(m.footprint, [100.0, 40.0]);
        assert_eq!(m.height, 5.0);
    }

    #[test]
    fn a_shelf_sticking_out_is_an_overhang() {
        // A 10×10×20 post with a 20×10×2 shelf against its side at the top, sticking out on +X.
        let m = join(boxm([0.0; 3], [10.0, 10.0, 20.0]), boxm([10.0, 0.0, 18.0], [30.0, 10.0, 20.0]));
        let r = measure(&m, [0.0, 0.0, 1.0], 45.0);
        assert!((r.overhang_mm2 - 200.0).abs() < 1e-6, "{}", r.overhang_mm2);
        assert!((r.bed_contact_mm2 - 100.0).abs() < 1e-6);
        let at = r.overhang_at.unwrap();
        assert!((at[0] - 20.0).abs() < 1e-6 && (at[2] - 18.0).abs() < 1e-6, "{at:?}");
        // Printed upside down, the shelf is the base and nothing overhangs.
        let r = measure(&m, [0.0, 0.0, -1.0], 45.0);
        assert!((r.bed_contact_mm2 - 300.0).abs() < 1e-6, "{}", r.bed_contact_mm2);
        assert_eq!(r.footprint, [30.0, 10.0]);
        assert!(r.overhang_mm2 < 1e-6);
        // On its side (+Y up), every face is vertical or on the bed.
        let r = measure(&m, [0.0, 1.0, 0.0], 45.0);
        assert!(r.overhang_mm2 < 1e-6);
    }

    #[test]
    fn exact_contact_counts_flat_faces_on_the_bed_only() {
        let faces = serde_json::json!({"faces": [
            {"area": 2513.0, "centroid": [20.0, 0.0, 10.0], "plane_normal": null},
            {"area": 314.0, "centroid": [0.0, 0.0, 10.0], "plane_normal": [-1.0, 0.0, 0.0]},
            {"area": 400.0, "centroid": [5.0, 5.0, 0.0], "plane_normal": [0.0, 0.0, -1.0]},
            {"area": 50.0, "centroid": [5.0, 5.0, 8.0], "plane_normal": [0.0, 0.0, -1.0]},
        ]});
        assert_eq!(exact_bed_contact(&faces, [0.0, 0.0, 1.0], 0.0), 400.0);
        assert_eq!(exact_bed_contact(&faces, [1.0, 0.0, 0.0], 0.0), 314.0);
    }

    #[test]
    fn up_labels() {
        assert_eq!(parse_up("-x").unwrap().1, "-X");
        assert_eq!(parse_up("Z").unwrap().0, [0.0, 0.0, 1.0]);
        assert!(parse_up("diagonal").is_none());
    }

    #[test]
    fn materials_and_warp() {
        assert_eq!(material("PETG").unwrap().0.name, "PETG");
        assert_eq!(material("pa-cf").unwrap().1, 1.5);
        assert_eq!(material("PETG GF").unwrap().0.name, "PETG");
        assert_eq!(material("Nylon").unwrap().0.name, "PA (nylon)");
        assert!(material("aluminium").is_none());
        assert_eq!(warp_risk("ABS", 150.0, false).unwrap().0, Warp::High);
        assert_eq!(warp_risk("ABS", 150.0, true).unwrap().0, Warp::Moderate);
        assert_eq!(warp_risk("PLA", 150.0, false).unwrap().0, Warp::Low);
        assert_eq!(warp_risk("PLA", 180.0, false).unwrap().0, Warp::Low); // PLA is never "moderate"
        assert_eq!(warp_risk("PLA", 260.0, false).unwrap().0, Warp::High);
        assert!(warp_risk("ABS", 150.0, false).unwrap().1.contains("an enclosure"));
        assert_eq!(min_printable_wall(0.4), 1.0);
        assert_eq!(min_printable_wall(0.6), 1.2);
    }

    #[test]
    fn bed_fit_turns_the_part() {
        let m = measure(&boxm([0.0; 3], [200.0, 100.0, 50.0]), [0.0, 0.0, 1.0], 45.0);
        assert!(fits_bed(&m, [120.0, 220.0, 250.0]));
        assert!(!fits_bed(&m, [180.0, 180.0, 250.0]));
        assert!(!fits_bed(&m, [220.0, 220.0, 40.0]));
    }
}
