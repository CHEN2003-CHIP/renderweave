use std::collections::HashMap;

use renderweave_ir::{Easing, Node, OpacityTrack, TimeUs, TranslateTrack};

use crate::HtmlImportError;

#[derive(Clone, Debug, Default)]
pub(crate) struct Keyframes {
    translate_from: Option<[f64; 2]>,
    translate_to: Option<[f64; 2]>,
    opacity_from: Option<f64>,
    opacity_to: Option<f64>,
}

fn stylesheet_error(message: impl Into<String>) -> HtmlImportError {
    HtmlImportError::InvalidStylesheet {
        message: message.into(),
    }
}

pub(crate) fn parse_stylesheets(
    source: &str,
    output: &mut HashMap<String, Keyframes>,
) -> Result<(), HtmlImportError> {
    let source = strip_comments(source)?;
    let mut rest = source.trim();
    while !rest.is_empty() {
        rest = rest.trim_start();
        let Some(after_keyword) = rest.strip_prefix("@keyframes") else {
            return Err(stylesheet_error(format!(
                "only @keyframes rules are supported in <style>, found {rest:?}"
            )));
        };
        if !after_keyword.starts_with(char::is_whitespace) {
            return Err(stylesheet_error("expected whitespace after @keyframes"));
        }
        rest = after_keyword.trim_start();
        let name_end = rest
            .find(|character: char| character.is_whitespace() || character == '{')
            .ok_or_else(|| stylesheet_error("unterminated @keyframes name"))?;
        let name = &rest[..name_end];
        if name.is_empty() {
            return Err(stylesheet_error("empty @keyframes name"));
        }
        rest = rest[name_end..].trim_start();
        rest = rest
            .strip_prefix('{')
            .ok_or_else(|| stylesheet_error("expected { after @keyframes name"))?;
        let mut frames = Keyframes::default();
        loop {
            rest = rest.trim_start();
            if let Some(after) = rest.strip_prefix('}') {
                rest = after;
                break;
            }
            let selector_end = rest
                .find('{')
                .ok_or_else(|| stylesheet_error("unterminated keyframe block"))?;
            let selector = rest[..selector_end].trim();
            rest = &rest[selector_end + 1..];
            let block_end = rest
                .find('}')
                .ok_or_else(|| stylesheet_error("unterminated keyframe declarations"))?;
            let declarations = &rest[..block_end];
            rest = &rest[block_end + 1..];
            let is_from = matches!(selector, "from" | "0%");
            let is_to = matches!(selector, "to" | "100%");
            if !is_from && !is_to {
                return Err(stylesheet_error(format!(
                    "only from and to keyframes are supported, got {selector}"
                )));
            }
            for declaration in declarations
                .split(';')
                .map(str::trim)
                .filter(|item| !item.is_empty())
            {
                let (property, value) = declaration.split_once(':').ok_or_else(|| {
                    stylesheet_error(format!("invalid keyframe declaration: {declaration}"))
                })?;
                match property.trim().to_ascii_lowercase().as_str() {
                    "opacity" => {
                        let opacity = value
                            .trim()
                            .parse::<f64>()
                            .ok()
                            .filter(|value| value.is_finite() && (0.0..=1.0).contains(value))
                            .ok_or_else(|| {
                                stylesheet_error("keyframe opacity must be within 0..=1")
                            })?;
                        if is_from {
                            frames.opacity_from = Some(opacity);
                        } else {
                            frames.opacity_to = Some(opacity);
                        }
                    }
                    "transform" => {
                        let translation = parse_translate(value.trim())?;
                        if is_from {
                            frames.translate_from = Some(translation);
                        } else {
                            frames.translate_to = Some(translation);
                        }
                    }
                    other => {
                        return Err(stylesheet_error(format!(
                            "unsupported keyframe property {other}"
                        )));
                    }
                }
            }
        }
        if frames.translate_from.is_some() != frames.translate_to.is_some()
            || frames.opacity_from.is_some() != frames.opacity_to.is_some()
        {
            return Err(stylesheet_error(format!(
                "keyframes {name} must define both endpoints"
            )));
        }
        if output.insert(name.to_owned(), frames).is_some() {
            return Err(stylesheet_error(format!("duplicate keyframes name {name}")));
        }
    }
    Ok(())
}

fn strip_comments(source: &str) -> Result<String, HtmlImportError> {
    let mut output = String::with_capacity(source.len());
    let mut rest = source;
    loop {
        let Some(start) = rest.find("/*") else {
            output.push_str(rest);
            return Ok(output);
        };
        output.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("*/") else {
            return Err(stylesheet_error("unterminated CSS comment"));
        };
        output.push(' ');
        rest = &after[end + 2..];
    }
}

fn parse_translate(value: &str) -> Result<[f64; 2], HtmlImportError> {
    let lower = value.to_ascii_lowercase();
    if lower.starts_with("translatex(") && lower.ends_with(')') {
        return Ok([parse_px(&value[11..value.len() - 1])?, 0.0]);
    }
    if lower.starts_with("translatey(") && lower.ends_with(')') {
        return Ok([0.0, parse_px(&value[11..value.len() - 1])?]);
    }
    if lower.starts_with("translate(") && lower.ends_with(')') {
        let inner = &value[10..value.len() - 1];
        let parts: Vec<_> = inner.split(',').map(str::trim).collect();
        if parts.len() == 2 {
            return Ok([parse_px(parts[0])?, parse_px(parts[1])?]);
        }
    }
    Err(stylesheet_error(
        "keyframes support transform translateX(), translateY() or translate()",
    ))
}

fn parse_px(value: &str) -> Result<f64, HtmlImportError> {
    let pixels = value
        .trim()
        .strip_suffix("px")
        .ok_or_else(|| stylesheet_error("keyframe translate requires px lengths"))?;
    pixels
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| stylesheet_error("invalid translate length"))
}

pub(crate) fn apply_animations(
    node: &mut Node,
    value: &str,
    keyframes: &HashMap<String, Keyframes>,
    duration_us: u64,
) -> Result<(), HtmlImportError> {
    for animation in value
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
    {
        let tokens: Vec<_> = animation.split_whitespace().collect();
        if tokens.len() != 5 || tokens[4] != "both" {
            return Err(animation_error(
                node,
                "expected: name duration linear delay both",
            ));
        }
        let frames = keyframes
            .get(tokens[0])
            .ok_or_else(|| animation_error(node, "unknown keyframes name"))?;
        let easing = parse_easing(tokens[2])
            .ok_or_else(|| animation_error(node, "unsupported animation timing function"))?;
        let duration = parse_time(tokens[1])
            .ok_or_else(|| animation_error(node, "duration requires s or ms units"))?;
        let delay = parse_time(tokens[3])
            .ok_or_else(|| animation_error(node, "delay requires s or ms units"))?;
        if duration == 0 {
            return Err(animation_error(node, "duration must be positive"));
        }
        let end = delay
            .checked_add(duration)
            .filter(|end| *end <= duration_us)
            .ok_or_else(|| animation_error(node, "animation exceeds the program duration"))?;
        if let (Some(from), Some(to)) = (frames.translate_from, frames.translate_to)
            && node
                .translate
                .replace(TranslateTrack {
                    from,
                    to,
                    start: TimeUs(delay),
                    end: TimeUs(end),
                    easing,
                })
                .is_some()
        {
            {
                return Err(animation_error(
                    node,
                    "multiple translate animations target one node",
                ));
            }
        }
        if let (Some(from), Some(to)) = (frames.opacity_from, frames.opacity_to)
            && node
                .opacity_track
                .replace(OpacityTrack {
                    from,
                    to,
                    start: TimeUs(delay),
                    end: TimeUs(end),
                    easing,
                })
                .is_some()
        {
            {
                return Err(animation_error(
                    node,
                    "multiple opacity animations target one node",
                ));
            }
        }
    }
    Ok(())
}

fn animation_error(node: &Node, reason: &str) -> HtmlImportError {
    HtmlImportError::InvalidStyle {
        id: node.id.clone(),
        property: "animation".to_owned(),
        reason: reason.to_owned(),
    }
}

fn parse_easing(value: &str) -> Option<Easing> {
    let standard = match value {
        "linear" => return Some(Easing::Linear),
        "ease" => [0.25, 0.1, 0.25, 1.0],
        "ease-in" => [0.42, 0.0, 1.0, 1.0],
        "ease-out" => [0.0, 0.0, 0.58, 1.0],
        "ease-in-out" => [0.42, 0.0, 0.58, 1.0],
        _ => {
            let inner = value.strip_prefix("cubic-bezier(")?.strip_suffix(')')?;
            let parts: Vec<_> = inner.split(',').map(str::trim).collect();
            if parts.len() != 4 {
                return None;
            }
            let mut points = [0.0; 4];
            for (slot, part) in points.iter_mut().zip(parts) {
                *slot = part.parse::<f64>().ok()?;
            }
            let easing = Easing::CubicBezier(points);
            return easing.is_valid().then_some(easing);
        }
    };
    Some(Easing::CubicBezier(standard))
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn parse_time(value: &str) -> Option<u64> {
    let (number, multiplier) = value.strip_suffix("ms").map_or_else(
        || value.strip_suffix('s').map(|number| (number, 1_000_000.0)),
        |number| Some((number, 1_000.0)),
    )?;
    let seconds = number.parse::<f64>().ok()?;
    let micros = seconds * multiplier;
    (seconds.is_finite() && seconds >= 0.0 && micros <= 9_007_199_254_740_992.0)
        .then_some(micros.round() as u64)
}
