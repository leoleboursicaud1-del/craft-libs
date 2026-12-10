//! The Transform (`AE.ADBE Geometry2`) and Mirror (`AE.ADBE Mirror`) video effects, read by
//! `ParameterID` because the parameter `Name` is localised. Points are stored normalised to the frame (`x:y`); keyframes are source
//! times, as for Motion, with spatial/temporal easing approximated by linear or hold segments.
use super::xml::child_text;
use super::{Keyframe, Param, Value, error, referred, spend, static_parameter_value, warning};
use crate::Result;
use craft_timeline::report::Report;
use craft_timeline::time::Tick;
use roxmltree::Node;
use std::collections::BTreeMap;

/// The shared-catalog effect a component maps to, when this module reads it.
pub(super) fn effect_of(match_name: Option<&str>) -> Option<&'static str> {
    match match_name? {
        "AE.ADBE Geometry2" | "ADBE Geometry2" => Some("transform"),
        "AE.ADBE Mirror" | "ADBE Mirror" => Some("mirror"),
        _ => None,
    }
}

/// The kind of value a Transform control holds.
#[derive(Clone, Copy)]
enum Kind {
    Point,
    Number,
    Switch,
    /// Stored as "use the sequence's shutter angle"; read as its inverse, "use the effect's".
    InvertedSwitch,
}

/// The control a `ParameterID` of `effect` stores, by the id the shared effect catalog uses.
fn control(effect: &str, parameter_id: &str) -> Option<(&'static str, Kind)> {
    if effect == "mirror" {
        return match parameter_id {
            "1" => Some(("center", Kind::Point)),
            "2" => Some(("angle", Kind::Number)),
            _ => None,
        };
    }
    Some(match parameter_id {
        "1" => ("anchor", Kind::Point),
        "2" => ("position", Kind::Point),
        "11" => ("uniform_scale", Kind::Switch),
        "3" => ("scale_height", Kind::Number),
        "4" => ("scale_width", Kind::Number),
        "5" => ("skew", Kind::Number),
        "6" => ("skew_axis", Kind::Number),
        "7" => ("rotation", Kind::Number),
        "8" => ("opacity", Kind::Number),
        "9" => ("shutter_override", Kind::InvertedSwitch),
        "10" => ("shutter_angle", Kind::Number),
        _ => return None,
    })
}

/// A finite number within ±1,000,000.
fn number(raw: &str) -> Result<f64> {
    let n: f64 = raw.trim().parse().map_err(|_| error("invalid Transform number"))?;
    if !n.is_finite() || n.abs() > 1_000_000.0 {
        return Err(error("Transform number outside bounds"));
    }
    Ok(n)
}

fn value(raw: &str, kind: Kind) -> Result<Value> {
    let switch = |raw: &str| match raw.trim() {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => Err(error("invalid Transform switch")),
    };
    Ok(match kind {
        Kind::Point => {
            let (x, y) = raw.split_once(':').ok_or_else(|| error("Transform point requires two coordinates"))?;
            Value::Point { x: number(x)?, y: number(y)? }
        }
        Kind::Number => Value::Float(number(raw)?),
        Kind::Switch => Value::Bool(switch(raw)?),
        Kind::InvertedSwitch => Value::Bool(!switch(raw)?),
    })
}

/// A Transform component's controls by catalog id, each with its value and source-time keyframes.
pub(super) fn read<'a, 'i>(
    c: Node<'a, 'i>,
    effect: &str,
    ids: &BTreeMap<&str, Node<'a, 'i>>,
    work: &mut usize,
    report: &mut Report,
) -> Result<BTreeMap<String, Param>> {
    let mut controls = BTreeMap::new();
    for ptr in c.descendants().filter(|n| n.has_tag_name("Param")) {
        let Some(p) = referred(Some(ptr), ids, "ObjectRef") else { continue };
        spend(work, p)?;
        let Some((id, kind)) = child_text(p, "ParameterID").and_then(|id| control(effect, id)) else { continue };
        let Some(raw) = static_parameter_value(p) else { continue };
        let mut param = Param::new(value(raw, kind)?);
        if child_text(p, "IsTimeVarying").is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true")) {
            let hold = child_text(p, "DiscontinuousInterpolate").is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
            for entry in child_text(p, "Keyframes").unwrap_or("").split(';').filter(|s| !s.trim().is_empty()) {
                if param.keyframes.len() >= 10000 {
                    return Err(error("too many Transform keyframes"));
                }
                let mut fields = entry.split(',');
                let time: i64 = fields
                    .next()
                    .ok_or_else(|| error("Transform keyframe missing time"))?
                    .trim()
                    .parse()
                    .map_err(|_| error("invalid Transform keyframe time"))?;
                if !(0..=Tick::MAX.0).contains(&time) {
                    return Err(error("Transform keyframe outside tick bounds"));
                }
                let value = value(fields.next().ok_or_else(|| error("Transform keyframe missing value"))?, kind)?;
                param.keyframes.push(Keyframe { time: Tick(time), value, hold });
            }
            param.keyframes.sort_by_key(|k| k.time);
            if param.keyframes.windows(2).any(|k| k[0].time == k[1].time) {
                return Err(error("duplicate Transform keyframe time"));
            }
            if !param.keyframes.is_empty() {
                warning(
                    report,
                    "animated Transform keyframe values and source times imported; spatial/temporal easing approximated by linear or hold segments",
                );
            }
        }
        controls.insert(id.to_string(), param);
    }
    Ok(controls)
}
