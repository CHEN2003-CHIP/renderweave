//! Explicit-subset HTML and inline CSS importer.

mod css;

use std::collections::HashMap;

use css::{Keyframes, apply_animations, parse_stylesheets};
use renderweave_ir::{Canvas, FrameRate, Node, Rect, Scene, SceneError, Text, TextAlign, TimeUs};
use scraper::Html;
use scraper::node::Node as HtmlNode;
use thiserror::Error;

/// Parameters that cannot be inferred safely from the supported HTML subset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImportOptions {
    /// Output canvas width in pixels.
    pub width: u32,
    /// Output canvas height in pixels.
    pub height: u32,
    /// Straight-alpha sRGB background.
    pub background: [u8; 4],
    /// Exact frame-rate numerator.
    pub fps_numerator: u32,
    /// Exact frame-rate denominator.
    pub fps_denominator: u32,
    /// Program duration in microseconds.
    pub duration_us: u64,
}

/// Typed failure from parsing or compiling the supported subset.
#[derive(Clone, Debug, Error, PartialEq)]
pub enum HtmlImportError {
    /// A document feature outside the explicit native subset was encountered.
    #[error("unsupported {feature} in {context}")]
    Unsupported {
        /// Human-readable feature name.
        feature: String,
        /// Element or document location.
        context: String,
    },
    /// A supported CSS property had an invalid or unsupported value.
    #[error("invalid style {property} on {id}: {reason}")]
    InvalidStyle {
        /// Stable node identifier or element description.
        id: String,
        /// CSS property name.
        property: String,
        /// Why the declaration was rejected.
        reason: String,
    },
    /// A stylesheet contained syntax or at-rules outside the native keyframe subset.
    #[error("invalid stylesheet: {message}")]
    InvalidStylesheet {
        /// Parser explanation.
        message: String,
    },
    /// Import options or the resulting scene failed native validation.
    #[error(transparent)]
    Scene(#[from] SceneError),
}

/// Compiles supported HTML into an immutable native scene.
///
/// Only absolutely positioned boxes using the documented inline CSS subset are
/// accepted. Stylesheets, scripts, visible text and implicit flow layout return typed
/// errors so a fallback engine can be selected without silently changing the picture.
pub fn import_html(source: &str, options: &ImportOptions) -> Result<Scene, HtmlImportError> {
    let document = Html::parse_document(source);
    let mut keyframes = HashMap::new();

    for node in document.tree.nodes() {
        match node.value() {
            HtmlNode::Element(element) if element.name() == "style" => {
                let source: String = node
                    .descendants()
                    .filter_map(|child| child.value().as_text())
                    .map(|text| text.text.as_ref())
                    .collect();
                parse_stylesheets(&source, &mut keyframes)?;
            }
            HtmlNode::Element(element) if element.name() == "script" => {
                return Err(HtmlImportError::Unsupported {
                    feature: "script".to_owned(),
                    context: "<script>".to_owned(),
                });
            }
            HtmlNode::Text(text) if !text.trim().is_empty() => {
                let ignored = node.ancestors().any(|ancestor| {
                    matches!(ancestor.value(), HtmlNode::Element(element)
                        if matches!(element.name(), "style" | "script" | "title"))
                });
                let owned_by_node = node.ancestors().any(|ancestor| {
                    matches!(ancestor.value(), HtmlNode::Element(element)
                        if element.attr("data-rw-id").is_some())
                });
                if !ignored && !owned_by_node {
                    return Err(HtmlImportError::Unsupported {
                        feature: format!("text content {:?}", text.trim()),
                        context: "visible document text".to_owned(),
                    });
                }
            }
            _ => {}
        }
    }

    let mut nodes = Vec::new();
    for node in document.tree.nodes() {
        let HtmlNode::Element(element) = node.value() else {
            continue;
        };
        let tag = element.name();
        if matches!(
            tag,
            "html" | "head" | "body" | "title" | "meta" | "link" | "style"
        ) {
            continue;
        }
        if node.ancestors().skip(1).any(|ancestor| {
            matches!(ancestor.value(), HtmlNode::Element(element) if element.name() == "head")
        }) {
            continue;
        }
        let Some(id) = element.attr("data-rw-id") else {
            return Err(HtmlImportError::Unsupported {
                feature: format!("<{tag}> without data-rw-id"),
                context: "body element".to_owned(),
            });
        };
        let style = element
            .attr("style")
            .ok_or_else(|| HtmlImportError::Unsupported {
                feature: "element without inline style".to_owned(),
                context: format!("element {id}"),
            })?;
        let content: String = node
            .descendants()
            .skip(1)
            .filter_map(|child| child.value().as_text())
            .map(|text| text.text.as_ref())
            .collect();
        let content = (!content.trim().is_empty()).then(|| content.trim().to_owned());
        if let Some(node) = compile_box(
            id,
            style,
            content.as_deref(),
            &keyframes,
            options.duration_us,
        )? {
            nodes.push(node);
        }
    }

    let scene = Scene {
        schema_version: 1,
        canvas: Canvas {
            width: options.width,
            height: options.height,
            background: options.background,
        },
        rate: FrameRate::new(options.fps_numerator, options.fps_denominator)?,
        duration: TimeUs(options.duration_us),
        nodes,
    };
    scene.validate()?;
    Ok(scene)
}

fn compile_box(
    id: &str,
    style: &str,
    content: Option<&str>,
    keyframes: &HashMap<String, Keyframes>,
    duration_us: u64,
) -> Result<Option<Node>, HtmlImportError> {
    let declarations = parse_declarations(id, style)?;
    if declarations
        .get("display")
        .is_some_and(|value| value == "none")
    {
        return Ok(None);
    }
    if declarations.contains_key("display") {
        return Err(style_error(id, "display", "only display:none is supported"));
    }
    let position = declarations
        .get("position")
        .ok_or_else(|| style_error(id, "position", "position:absolute is required"))?;
    if position != "absolute" {
        return Err(style_error(
            id,
            "position",
            "only absolute positioning is supported",
        ));
    }
    let x = length(&declarations, id, "left", true)?;
    let y = length(&declarations, id, "top", true)?;
    let width = length(&declarations, id, "width", false)?;
    let height = length(&declarations, id, "height", false)?;
    let background = declarations
        .get("background-color")
        .or_else(|| declarations.get("background"));
    let fill = match background {
        Some(background) => {
            parse_color(background).map_err(|reason| style_error(id, "background", reason))?
        }
        None if content.is_some() => [0, 0, 0, 0],
        None => return Err(style_error(id, "background", "a solid colour is required")),
    };
    let opacity = match declarations.get("opacity") {
        Some(value) => value
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite() && (0.0..=1.0).contains(value))
            .ok_or_else(|| style_error(id, "opacity", "expected a number from 0 to 1"))?,
        None => 1.0,
    };
    let text = if let Some(content) = content {
        let size = length(&declarations, id, "font-size", false)?;
        let color = declarations
            .get("color")
            .ok_or_else(|| style_error(id, "color", "an explicit solid colour is required"))?;
        let color = parse_color(color).map_err(|reason| style_error(id, "color", reason))?;
        Some(Text {
            content: content.to_owned(),
            size,
            color,
            align: match declarations.get("text-align").map(String::as_str) {
                None | Some("left") => TextAlign::Left,
                Some("center") => TextAlign::Center,
                Some("right") => TextAlign::Right,
                Some(_) => {
                    return Err(style_error(
                        id,
                        "text-align",
                        "expected left, center or right",
                    ));
                }
            },
            line_height: match declarations.get("line-height") {
                None => 1.2,
                Some(value) => value
                    .parse::<f64>()
                    .ok()
                    .filter(|value| value.is_finite() && (0.25..=16.0).contains(value))
                    .ok_or_else(|| {
                        style_error(
                            id,
                            "line-height",
                            "expected unitless number within 0.25..=16",
                        )
                    })?,
            },
        })
    } else {
        None
    };
    let mut node = Node {
        id: id.to_owned(),
        rect: Rect {
            x,
            y,
            width,
            height,
        },
        fill,
        opacity,
        translate: None,
        opacity_track: None,
        text,
    };
    if let Some(animation) = declarations.get("animation") {
        apply_animations(&mut node, animation, keyframes, duration_us)?;
    }
    Ok(Some(node))
}

fn parse_declarations(id: &str, style: &str) -> Result<HashMap<String, String>, HtmlImportError> {
    let mut declarations = HashMap::new();
    for declaration in style.split(';') {
        let declaration = declaration.trim();
        if declaration.is_empty() {
            continue;
        }
        let Some((property, value)) = declaration.split_once(':') else {
            return Err(style_error(
                id,
                "style",
                "expected property:value declaration",
            ));
        };
        let property = property.trim().to_ascii_lowercase();
        let value = value.trim().to_ascii_lowercase();
        if !matches!(
            property.as_str(),
            "display"
                | "position"
                | "left"
                | "top"
                | "width"
                | "height"
                | "background"
                | "background-color"
                | "opacity"
                | "animation"
                | "font-size"
                | "color"
                | "text-align"
                | "line-height"
        ) {
            return Err(style_error(
                id,
                &property,
                "property is outside the native subset",
            ));
        }
        if value.is_empty() || value.contains("!important") {
            return Err(style_error(
                id,
                &property,
                "empty values and !important are unsupported",
            ));
        }
        declarations.insert(property, value);
    }
    Ok(declarations)
}

fn length(
    declarations: &HashMap<String, String>,
    id: &str,
    property: &str,
    allow_negative: bool,
) -> Result<f64, HtmlImportError> {
    let value = declarations
        .get(property)
        .ok_or_else(|| style_error(id, property, "property is required"))?;
    let number = value
        .strip_suffix("px")
        .or_else(|| (*value == "0").then_some("0"))
        .ok_or_else(|| style_error(id, property, "only px lengths and zero are supported"))?;
    let parsed = number
        .parse::<f64>()
        .map_err(|_| style_error(id, property, "invalid pixel length"))?;
    if !parsed.is_finite() || (!allow_negative && parsed < 0.0) {
        return Err(style_error(
            id,
            property,
            "length is outside the supported range",
        ));
    }
    Ok(parsed)
}

fn style_error(id: &str, property: &str, reason: &str) -> HtmlImportError {
    HtmlImportError::InvalidStyle {
        id: id.to_owned(),
        property: property.to_owned(),
        reason: reason.to_owned(),
    }
}

/// Parses one of the native subset's solid CSS colour forms into straight-alpha RGBA.
pub fn parse_color(value: &str) -> Result<[u8; 4], &'static str> {
    let named = match value {
        "transparent" => Some([0, 0, 0, 0]),
        "black" => Some([0, 0, 0, 255]),
        "white" => Some([255, 255, 255, 255]),
        "red" => Some([255, 0, 0, 255]),
        "green" => Some([0, 128, 0, 255]),
        "blue" => Some([0, 0, 255, 255]),
        _ => None,
    };
    if let Some(color) = named {
        return Ok(color);
    }
    if let Some(hex) = value.strip_prefix('#') {
        return parse_hex(hex);
    }
    if let Some(arguments) = value
        .strip_prefix("rgb(")
        .or_else(|| value.strip_prefix("rgba("))
        .and_then(|value| value.strip_suffix(')'))
    {
        let parts: Vec<_> = arguments.split(',').map(str::trim).collect();
        let expected = if value.starts_with("rgba(") { 4 } else { 3 };
        if parts.len() != expected {
            return Err("rgb/rgba requires three channels and optional alpha");
        }
        let channel = |part: &str| {
            part.parse::<u8>()
                .map_err(|_| "colour channels must be integers from 0 to 255")
        };
        let alpha = if expected == 4 {
            let alpha = parts[3]
                .parse::<f64>()
                .map_err(|_| "rgba alpha must be a number from 0 to 1")?;
            if !alpha.is_finite() || !(0.0..=1.0).contains(&alpha) {
                return Err("rgba alpha must be a number from 0 to 1");
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let alpha = (alpha * 255.0).round() as u8;
            alpha
        } else {
            255
        };
        return Ok([
            channel(parts[0])?,
            channel(parts[1])?,
            channel(parts[2])?,
            alpha,
        ]);
    }
    Err("only named colours, hex and rgb/rgba are supported")
}

fn parse_hex(hex: &str) -> Result<[u8; 4], &'static str> {
    if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("hex colour contains a non-hex digit");
    }
    let nibble = |byte: u8| -> u8 {
        match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
            _ => unreachable!("validated hex digit"),
        }
    };
    let expanded: Vec<u8> = match hex.len() {
        3 | 4 => hex
            .bytes()
            .flat_map(|byte| [nibble(byte) * 16 + nibble(byte); 2])
            .collect(),
        6 | 8 => hex
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| nibble(pair[0]) * 16 + nibble(pair[1]))
            .collect(),
        _ => return Err("hex colour must contain 3, 4, 6 or 8 digits"),
    };
    Ok([
        expanded[0],
        expanded[1],
        expanded[2],
        *expanded.get(3).unwrap_or(&255),
    ])
}
