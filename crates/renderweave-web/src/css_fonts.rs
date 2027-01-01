//! Per-document Canvas font registry populated from deterministic CSS `@font-face` rules.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use regex::Regex;
use scraper::{Html, Selector};

use crate::{assets, canvas::CanvasFontRegistry};

pub(crate) fn register_canvas_fonts(
    source: &str,
    base_dir: Option<&Path>,
    registry: &CanvasFontRegistry,
) {
    let document = Html::parse_document(source);
    let style_selector = Selector::parse("style").expect("constant style selector");
    for style in document.select(&style_selector) {
        register_css(
            &style.text().collect::<String>(),
            base_dir,
            registry,
            &mut HashSet::new(),
        );
    }
    let link_selector = Selector::parse("link[rel][href]").expect("constant stylesheet selector");
    for link in document.select(&link_selector) {
        let is_stylesheet = link.value().attr("rel").is_some_and(|value| {
            value
                .split_ascii_whitespace()
                .any(|token| token.eq_ignore_ascii_case("stylesheet"))
        });
        if is_stylesheet && let Some(href) = link.value().attr("href") {
            register_stylesheet(href, base_dir, registry, &mut HashSet::new());
        }
    }
}

pub(crate) fn register_font_face(
    family: &str,
    source: &str,
    weight: &str,
    style: &str,
    base_dir: Option<&Path>,
    registry: &CanvasFontRegistry,
) -> bool {
    let url = Regex::new(r#"(?is)url\(\s*(?:['"]([^'"]+)['"]|([^'")\s]+))\s*\)"#)
        .expect("constant FontFace URL regex");
    let Some(candidate) = url
        .captures(source)
        .and_then(|captures| captures.get(1).or_else(|| captures.get(2)))
    else {
        return false;
    };
    let Ok(bytes) = assets::load_reference(candidate.as_str(), base_dir) else {
        return false;
    };
    let Some(bytes) = decode_font(bytes) else {
        return false;
    };
    let italic = style.eq_ignore_ascii_case("italic") || style.eq_ignore_ascii_case("oblique");
    registry.register(family, parse_weight(weight), italic, bytes, 0)
}

fn register_stylesheet(
    reference: &str,
    base_dir: Option<&Path>,
    registry: &CanvasFontRegistry,
    visited: &mut HashSet<PathBuf>,
) {
    let Ok(parent) = local_parent(reference, base_dir) else {
        return;
    };
    if let Some(identity) = local_identity(reference, base_dir)
        && !visited.insert(identity)
    {
        return;
    }
    let Ok(bytes) = assets::load_reference(reference, base_dir) else {
        return;
    };
    register_css(
        &String::from_utf8_lossy(&bytes),
        parent.as_deref(),
        registry,
        visited,
    );
}

fn register_css(
    css: &str,
    base_dir: Option<&Path>,
    registry: &CanvasFontRegistry,
    visited: &mut HashSet<PathBuf>,
) {
    static FONT_FACE: OnceLock<Regex> = OnceLock::new();
    static IMPORT: OnceLock<Regex> = OnceLock::new();
    static URL: OnceLock<Regex> = OnceLock::new();
    let font_face = FONT_FACE.get_or_init(|| {
        Regex::new(r"(?is)@font-face\s*\{([^}]*)\}").expect("constant font-face regex")
    });
    let import = IMPORT.get_or_init(|| {
        Regex::new(r#"(?is)@import\s+(?:url\(\s*)?(?:['"]([^'"]+)['"]|([^'");\s]+))"#)
            .expect("constant CSS import regex")
    });
    let url = URL.get_or_init(|| {
        Regex::new(r#"(?is)url\(\s*(?:['"]([^'"]+)['"]|([^'")\s]+))\s*\)"#)
            .expect("constant CSS URL regex")
    });
    for capture in import.captures_iter(css) {
        if let Some(reference) = capture.get(1).or_else(|| capture.get(2)) {
            register_stylesheet(reference.as_str(), base_dir, registry, visited);
        }
    }
    for capture in font_face.captures_iter(css) {
        let Some(body) = capture.get(1).map(|value| value.as_str()) else {
            continue;
        };
        let declarations = parse_declarations(body);
        let Some(family) = declaration(&declarations, "font-family").map(clean_value) else {
            continue;
        };
        let Some(src) = declaration(&declarations, "src") else {
            continue;
        };
        let weight = declaration(&declarations, "font-weight").map_or(400, parse_weight);
        let italic = declaration(&declarations, "font-style").is_some_and(|value| {
            value.to_ascii_lowercase().contains("italic")
                || value.to_ascii_lowercase().contains("oblique")
        });
        for candidate in url.captures_iter(src) {
            let Some(reference) = candidate.get(1).or_else(|| candidate.get(2)) else {
                continue;
            };
            let Ok(bytes) = assets::load_reference(reference.as_str(), base_dir) else {
                continue;
            };
            let Some(bytes) = decode_font(bytes) else {
                continue;
            };
            if registry.register(&family, weight, italic, bytes, 0) {
                break;
            }
        }
    }
}

fn parse_declarations(body: &str) -> Vec<(String, String)> {
    let mut declarations = Vec::new();
    let mut start = 0;
    let mut quote = None;
    let mut parentheses = 0_u32;
    for (index, character) in body.char_indices() {
        if let Some(active) = quote {
            if character == active {
                quote = None;
            }
            continue;
        }
        match character {
            '\'' | '"' => quote = Some(character),
            '(' => parentheses = parentheses.saturating_add(1),
            ')' => parentheses = parentheses.saturating_sub(1),
            ';' if parentheses == 0 => {
                push_declaration(&mut declarations, &body[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    push_declaration(&mut declarations, &body[start..]);
    declarations
}

fn push_declaration(declarations: &mut Vec<(String, String)>, value: &str) {
    if let Some((name, value)) = value.split_once(':') {
        let name = name.trim().to_ascii_lowercase();
        if !name.is_empty() && !value.trim().is_empty() {
            declarations.push((name, value.trim().to_owned()));
        }
    }
}

fn declaration<'a>(declarations: &'a [(String, String)], name: &str) -> Option<&'a str> {
    declarations
        .iter()
        .find(|(property, _)| property == name)
        .map(|(_, value)| value.as_str())
}

fn clean_value(value: &str) -> String {
    value.trim().trim_matches(['\'', '"']).trim().to_owned()
}

fn parse_weight(value: &str) -> u16 {
    value
        .split_ascii_whitespace()
        .find_map(|token| token.parse::<u16>().ok())
        .filter(|weight| (1..=1000).contains(weight))
        .unwrap_or_else(|| {
            if value.eq_ignore_ascii_case("bold") {
                700
            } else {
                400
            }
        })
}

fn decode_font(bytes: Vec<u8>) -> Option<Vec<u8>> {
    if bytes.starts_with(b"wOFF") {
        wuff::decompress_woff1(&bytes).ok()
    } else if bytes.starts_with(b"wOF2") {
        wuff::decompress_woff2(&bytes).ok()
    } else {
        Some(bytes)
    }
}

fn local_identity(reference: &str, base_dir: Option<&Path>) -> Option<PathBuf> {
    let lower = reference.to_ascii_lowercase();
    if lower.starts_with("data:") || lower.starts_with("http:") || lower.starts_with("https:") {
        return None;
    }
    let clean = reference
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .replace("%20", " ");
    let path = Path::new(&clean);
    let path = if path.is_absolute() {
        path.to_owned()
    } else {
        base_dir.unwrap_or_else(|| Path::new(".")).join(path)
    };
    Some(fs::canonicalize(&path).unwrap_or(path))
}

fn local_parent(reference: &str, base_dir: Option<&Path>) -> Result<Option<PathBuf>, ()> {
    let lower = reference.to_ascii_lowercase();
    if lower.starts_with("http:") || lower.starts_with("https:") {
        return Err(());
    }
    if lower.starts_with("data:") {
        return Ok(base_dir.map(Path::to_owned));
    }
    let identity = local_identity(reference, base_dir).ok_or(())?;
    Ok(identity.parent().map(Path::to_owned))
}
