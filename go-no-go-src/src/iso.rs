//! Thread knowledge: which metric threads are stock, which are standard but less common, and
//! which are not standard at all. The engineering-knowledge layer of `cad.spec`.

use crate::tables::THREADS;

/// ISO 261 fine pitches per nominal diameter (general-purpose metric series, all three choices).
/// Cross-checked entry by entry in 0.3.3 (not against a printed copy of the standard).
const ISO261_FINE: &[(f64, &[f64])] = &[
    (1.0, &[0.2]), (1.2, &[0.2]), (1.4, &[0.2]), (1.6, &[0.2]), (1.8, &[0.2]),
    (2.0, &[0.25]), (2.2, &[0.25]), (2.5, &[0.35]), (3.0, &[0.35]), (3.5, &[0.35]),
    (4.0, &[0.5]), (4.5, &[0.5]), (5.0, &[0.5]), (5.5, &[0.5]), (6.0, &[0.75]), (7.0, &[0.75]),
    (8.0, &[1.0, 0.75]), (9.0, &[1.0, 0.75]), (10.0, &[1.25, 1.0, 0.75]), (11.0, &[1.0, 0.75]),
    (12.0, &[1.5, 1.25, 1.0]), (14.0, &[1.5, 1.25, 1.0]), (15.0, &[1.5, 1.0]), (16.0, &[1.5, 1.0]),
    (17.0, &[1.5, 1.0]), (18.0, &[2.0, 1.5, 1.0]), (20.0, &[2.0, 1.5, 1.0]), (22.0, &[2.0, 1.5, 1.0]),
    (24.0, &[2.0, 1.5, 1.0]), (25.0, &[2.0, 1.5, 1.0]), (26.0, &[1.5]), (27.0, &[2.0, 1.5, 1.0]),
    (28.0, &[2.0, 1.5, 1.0]), (30.0, &[3.0, 2.0, 1.5, 1.0]), (32.0, &[2.0, 1.5]),
    (33.0, &[3.0, 2.0, 1.5]), (35.0, &[1.5]), (36.0, &[3.0, 2.0, 1.5]), (38.0, &[1.5]),
    (39.0, &[3.0, 2.0, 1.5]), (40.0, &[3.0, 2.0, 1.5]), (42.0, &[4.0, 3.0, 2.0, 1.5]),
    (45.0, &[4.0, 3.0, 2.0, 1.5]), (48.0, &[4.0, 3.0, 2.0, 1.5]), (50.0, &[3.0, 2.0, 1.5]),
    (52.0, &[4.0, 3.0, 2.0, 1.5]), (55.0, &[4.0, 3.0, 2.0, 1.5]), (56.0, &[4.0, 3.0, 2.0, 1.5]),
    (58.0, &[4.0, 3.0, 2.0, 1.5]), (60.0, &[4.0, 3.0, 2.0, 1.5]), (62.0, &[4.0, 3.0, 2.0, 1.5]),
    (64.0, &[4.0, 3.0, 2.0, 1.5]),
];

/// ISO 261 coarse pitches, all three choices (the LLMCAD table stops at M20 and skips the
/// second and third choices).
const ISO261_COARSE: &[(f64, f64)] = &[
    (1.0, 0.25), (1.2, 0.25), (1.4, 0.3), (1.6, 0.35), (1.8, 0.35), (2.0, 0.4), (2.2, 0.45),
    (2.5, 0.45), (3.0, 0.5), (3.5, 0.6), (4.0, 0.7), (4.5, 0.75), (5.0, 0.8), (6.0, 1.0),
    (7.0, 1.0), (8.0, 1.25), (9.0, 1.25), (10.0, 1.5), (11.0, 1.5), (12.0, 1.75), (14.0, 2.0), (16.0, 2.0), (18.0, 2.5),
    (20.0, 2.5), (22.0, 2.5), (24.0, 3.0), (27.0, 3.0), (30.0, 3.5), (33.0, 3.5), (36.0, 4.0),
    (39.0, 4.0), (42.0, 4.5), (45.0, 4.5), (48.0, 5.0), (52.0, 5.0), (56.0, 5.5), (60.0, 5.5), (64.0, 6.0),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Standing {
    /// In the stock table: taps, dies and fasteners are everyday items.
    Stock,
    /// An ISO 261 size and pitch, but not an everyday stock item.
    Iso261,
    /// Not an ISO 261 combination (a synthesized thread in LLMCAD's terms).
    NonStandard,
}

pub struct ThreadInfo {
    pub canon: String,
    pub d: f64,
    pub p: f64,
    pub coarse: bool,
    pub tap_drill: f64,
    pub standing: Standing,
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

fn fmt_num(x: f64) -> String {
    if close(x, x.round()) { format!("{}", x.round() as i64) } else { format!("{x}") }
}

pub fn coarse_pitch(d: f64) -> Option<f64> {
    ISO261_COARSE.iter().find(|(dd, _)| close(*dd, d)).map(|(_, p)| *p)
}

/// Parse `M10`, `m8x1`, `M30x0.75`, `M30 x 1`. A bare size takes the coarse pitch.
pub fn parse_metric(spec: &str) -> Option<(f64, f64)> {
    let s = spec.trim().to_ascii_uppercase().replace(' ', "");
    let rest = s.strip_prefix('M')?;
    let (d, p) = match rest.split_once('X') {
        Some((d, p)) => (d.parse::<f64>().ok()?, Some(p.parse::<f64>().ok()?)),
        None => (rest.parse::<f64>().ok()?, None),
    };
    let p = match p {
        Some(p) => p,
        None => coarse_pitch(d)?,
    };
    (d > 0.0 && p > 0.0).then_some((d, p))
}

pub fn info(d: f64, p: f64) -> ThreadInfo {
    let canon = format!("M{}x{}", fmt_num(d), fmt_num(p));
    if let Some((_, _, _, coarse, tap)) = THREADS.iter().find(|(_, td, tp, _, _)| close(*td, d) && close(*tp, p)) {
        return ThreadInfo { canon, d, p, coarse: *coarse, tap_drill: *tap, standing: Standing::Stock };
    }
    let coarse = coarse_pitch(d).is_some_and(|c| close(c, p));
    let fine = ISO261_FINE.iter().any(|(dd, ps)| close(*dd, d) && ps.iter().any(|x| close(*x, p)));
    let standing = if coarse || fine { Standing::Iso261 } else { Standing::NonStandard };
    // ISO 2306 rule of thumb for a tap drill: major diameter minus pitch.
    let tap_drill = ((d - p) * 100.0).round() / 100.0;
    ThreadInfo { canon, d, p, coarse, tap_drill, standing }
}

/// Nearest standard alternatives for a thread that is not standard: the same size at its ISO
/// pitches, closest pitch first, then the nearest stock sizes.
pub fn nearest_stock(d: f64, p: f64) -> Vec<String> {
    let mut same: Vec<f64> = ISO261_FINE.iter().filter(|(dd, _)| close(*dd, d)).flat_map(|(_, ps)| ps.iter().copied()).collect();
    if let Some(c) = coarse_pitch(d) {
        same.push(c);
    }
    same.sort_by(|a, b| (a - p).abs().total_cmp(&(b - p).abs()));
    let mut out: Vec<String> = same.into_iter().map(|q| format!("M{}x{}", fmt_num(d), fmt_num(q))).collect();
    let mut stock: Vec<(f64, String)> = THREADS.iter().map(|(_, td, tp, _, _)| ((td - d).abs(), format!("M{}x{}", fmt_num(*td), fmt_num(*tp)))).collect();
    stock.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, k) in stock.into_iter().take(2) {
        if !out.contains(&k) {
            out.push(k);
        }
    }
    out.truncate(4);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn standings() {
        assert_eq!(info(6.0, 1.0).standing, Standing::Stock);
        assert_eq!(info(30.0, 1.0).standing, Standing::Iso261);
        assert_eq!(info(30.0, 0.75).standing, Standing::NonStandard);
        assert_eq!(parse_metric("M10"), Some((10.0, 1.5)));
        assert_eq!(parse_metric("m30x0.75"), Some((30.0, 0.75)));
        assert_eq!(info(30.0, 0.75).canon, "M30x0.75");
        assert!((info(30.0, 0.75).tap_drill - 29.25).abs() < 1e-9);
        assert_eq!(nearest_stock(30.0, 0.75)[0], "M30x1");
        // Second- and third-choice coarse sizes parse as bare sizes.
        assert_eq!(parse_metric("M3.5"), Some((3.5, 0.6)));
        assert_eq!(parse_metric("M7"), Some((7.0, 1.0)));
        assert_eq!(info(4.5, 0.75).standing, Standing::Iso261);
    }
}
