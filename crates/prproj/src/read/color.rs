//! Bounded scalar Lumetri controls observed in contributor-owned project XML.
//! storytold/filmcraft#1694 informed matching effects to controls, but its optional
//! control-type/name matching cannot read these files. Stable IDs avoid duplicate labels and work
//! when ParameterControlType is omitted. Original work.
use super::xml::{child, child_text};
use super::{ColorComponent, DecodedText, Keyframe, Param, Value, error, referred, spend, static_parameter_value, utf16_text, value, warning};
use crate::Result;
use craft_timeline::report::Report;
use craft_timeline::time::Tick;
use roxmltree::Node;
use std::collections::{BTreeMap, BTreeSet};

/// The control a Lumetri `ParameterID` stores, when the reader reads it. Names ending `_on` are
/// section switches; the rest are numbers.
fn mapped(id: &str) -> Option<&'static str> {
    Some(match id {
        "3" => "basic_on",
        "7" => "temperature",
        "8" => "tint",
        "11" => "exposure",
        "12" => "contrast",
        "13" => "highlights",
        "14" => "shadows",
        "15" => "whites",
        "16" => "blacks",
        "20" => "saturation",
        "23" => "creative_on",
        "26" => "look_intensity",
        "28" => "faded_film",
        "29" => "sharpen",
        "30" => "vibrance",
        "31" => "creative_sat",
        "37" => "curves_on",
        "46" => "wheels_on",
        "50" => "vignette_on",
        "51" => "vignette_amount",
        "52" => "vignette_midpoint",
        "53" => "vignette_roundness",
        "54" => "vignette_feather",
        _ => return None,
    })
}

/// Premiere Exposure units per shared-model Exposure unit.
const EXPOSURE_SCALE: f64 = 0.5;

/// A stored value of control `key`: a switch for a section switch, else a finite number.
fn convert(raw: &str, key: &str) -> Result<Value> {
    if key.ends_with("_on") {
        return match raw.trim() {
            "true" | "1" => Ok(Value::Bool(true)),
            "false" | "0" => Ok(Value::Bool(false)),
            _ => Err(error("invalid color switch")),
        };
    }
    let v: f64 = raw.trim().parse().map_err(|_| error("invalid color scalar"))?;
    if !v.is_finite() {
        return Err(error("non-finite color scalar"));
    }
    Ok(Value::Float(v))
}

/// A base64 blob of at most 64 KiB.
fn blob(encoded: &str) -> Result<Vec<u8>> {
    use base64::Engine as _;
    if encoded.len() > 96 * 1024 {
        return Err(error("Lumetri blob too large"));
    }
    base64::engine::general_purpose::STANDARD
        .decode(encoded.chars().filter(|c| !c.is_whitespace()).collect::<String>())
        .map_err(|_| error("invalid Lumetri blob"))
}

/// Little-endian doubles of `bytes`.
fn doubles(bytes: &[u8]) -> Vec<f64> {
    bytes.as_chunks::<8>().0.iter().map(|&d| f64::from_le_bytes(d)).collect()
}

/// The RGB curves blob: four 520-byte curves (luma, red, green, blue), each a u32 kind, a u32
/// point count and 32 `(x, y)` doubles. Layout read from contributor-owned project XML.
fn curves(bytes: &[u8]) -> Result<Vec<Vec<[f64; 2]>>> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    if bytes.len() != 4 * 520 {
        return Err(error("unexpected Lumetri curves size"));
    }
    bytes
        .chunks(520)
        .map(|c| {
            let count = u32::from_le_bytes([c[4], c[5], c[6], c[7]]) as usize;
            if count > 32 {
                return Err(error("too many Lumetri curve points"));
            }
            let d = doubles(&c[8..8 + 16 * count]);
            let points: Vec<[f64; 2]> = d.as_chunks::<2>().0.to_vec();
            if points.iter().flatten().any(|v| !v.is_finite() || !(-0.001..=1.001).contains(v)) {
                return Err(error("Lumetri curve point outside 0..1"));
            }
            Ok(points)
        })
        .collect()
}

/// The color wheels blob: `(hue degrees, lightness with 0.5 neutral, strength 0..1)` for the
/// shadows, midtones and highlights wheels, then one more. A wheel becomes a point at its hue
/// (red at 0 degrees) and strength, and lightness becomes -100..=100.
fn wheels(bytes: &[u8]) -> Result<Vec<(Value, Value)>> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    if bytes.len() != 96 {
        return Err(error("unexpected Lumetri wheels size"));
    }
    let d = doubles(bytes);
    if d.iter().any(|v| !v.is_finite()) {
        return Err(error("non-finite Lumetri wheel"));
    }
    Ok(d.as_chunks::<3>()
        .0
        .iter()
        .take(3)
        .map(|&[hue, lightness, strength]| {
            let (sin, cos) = hue.to_radians().sin_cos();
            let r = strength.clamp(0.0, 1.0);
            (Value::Point { x: r * cos, y: r * sin }, Value::Float(((lightness - 0.5) * 200.0).clamp(-100.0, 100.0)))
        })
        .collect())
}

/// A Lumetri component: its scalar controls and their keyframes, by stable `ParameterID`. Curves,
/// wheels, LUTs and HSL data are reported, not read.
pub(super) fn read<'a, 'i>(
    component: Node<'a, 'i>,
    ids: &BTreeMap<&str, Node<'a, 'i>>,
    work: &mut usize,
    report: &mut Report,
    decoded: &mut DecodedText<'a, 'i>,
) -> Result<ColorComponent> {
    let mut effect = ColorComponent {
        enabled: !matches!(value(component, "Bypass"), Some("true" | "1")),
        params: BTreeMap::new(),
        luts: BTreeMap::new(),
        curves: BTreeMap::new(),
    };
    let mut seen = BTreeSet::new();
    for pointer in component.descendants().filter(|n| n.has_tag_name("Param")) {
        let Some(p) = referred(Some(pointer), ids, "ObjectRef") else { continue };
        spend(work, p)?;
        // The Basic Correction input LUT and the Creative look are stored as file paths.
        let lut = match child_text(p, "ParameterID") {
            Some("4") => Some("input_lut"),
            Some("24") => Some("look_lut"),
            _ => None,
        };
        if let Some(lut) = lut {
            // Premiere writes a value once and leaves later copies empty, naming it by `BinaryHash`.
            let stored = match child(p, "StartKeyframeValue") {
                Some(v) => Some(super::xml::text(decoded.holder(v, work)?)),
                None => None,
            };
            if let Some(path) = stored.and_then(utf16_text).filter(|p| p.contains(['/', '\\'])) {
                effect.luts.insert(lut.into(), path);
            }
            continue;
        }
        // The RGB curves and the three color wheels are stored as binary blobs.
        if let Some(id @ ("39" | "47")) = child_text(p, "ParameterID") {
            let Some(v) = child(p, "StartKeyframeValue") else { continue };
            let bytes = blob(super::xml::text(decoded.holder(v, work)?))?;
            if id == "39" {
                for (name, points) in ["curve_luma", "curve_red", "curve_green", "curve_blue"].into_iter().zip(curves(&bytes)?) {
                    effect.curves.insert(name.into(), points);
                }
            } else {
                for (name, (wheel, lightness)) in ["wheel_shadows", "wheel_midtones", "wheel_highlights"].into_iter().zip(wheels(&bytes)?) {
                    effect.params.insert(name.into(), Param::new(wheel));
                    effect.params.insert(format!("{name}_l"), Param::new(lightness));
                }
            }
            continue;
        }
        let Some(key) = child_text(p, "ParameterID").and_then(mapped) else { continue };
        if !seen.insert(key) {
            return Err(error("duplicate mapped color parameter"));
        }
        let Some(raw) = static_parameter_value(p) else { continue };
        let mut param = Param::new(convert(raw, key)?);
        // Premiere's Exposure brightens about half as much per unit as the shared Lumetri model's
        // (measured on contributor-owned footage: 0.8 in Premiere matched 0.4 here).
        let scale = |v: Value| match (key, v) {
            ("exposure", Value::Float(f)) => Value::Float(f * EXPOSURE_SCALE),
            (_, v) => v,
        };
        param.value = scale(param.value);
        if let Some(keys) = child_text(p, "Keyframes") {
            if key.ends_with("_on") {
                warning(report, "animated Lumetri section switches unsupported; static value used");
            } else {
                for entry in keys.split(';').filter(|e| !e.trim().is_empty()) {
                    if param.keyframes.len() >= 10000 {
                        return Err(error("too many color keyframes"));
                    }
                    let mut fields = entry.split(',');
                    let tick: i64 = fields
                        .next()
                        .ok_or_else(|| error("color keyframe missing time"))?
                        .trim()
                        .parse()
                        .map_err(|_| error("invalid color keyframe time"))?;
                    if !(0..=Tick::MAX.0).contains(&tick) {
                        return Err(error("color keyframe outside tick bounds"));
                    }
                    let value = scale(convert(fields.next().ok_or_else(|| error("color keyframe missing value"))?, key)?);
                    param.keyframes.push(Keyframe { time: Tick(tick), value, hold: false });
                }
                param.keyframes.sort_by_key(|k| k.time);
                if param.keyframes.windows(2).any(|k| k[0].time == k[1].time) {
                    return Err(error("duplicate color keyframe time"));
                }
                if !param.keyframes.is_empty() {
                    warning(report, "Lumetri keyframe values/times imported; interpolation approximated with linear segments");
                }
            }
        }
        effect.params.insert(key.into(), param);
    }
    warning(
        report,
        "Lumetri scalar controls imported; LUT files, RGB curves and color wheels; hue curves and HSL data not imported; renderer parity is not guaranteed",
    );
    Ok(effect)
}
