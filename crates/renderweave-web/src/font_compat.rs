//! Deterministic font faces used by the `HyperFrames` project compatibility mode.
//!
//! `HyperFrames` rewrites its mapped CSS families to bundled OFL fonts before
//! handing a composition to Chromium. Rendering the unmodified HTML through a
//! normal browser instead resolves names such as Helvetica and Arial from the
//! host operating system, which makes the result depend on the machine and
//! differs from a `HyperFrames` render. Add the same family mappings only for a
//! composition document; ordinary HTML keeps normal browser font resolution.

use std::borrow::Cow;
use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;

use base64::Engine as _;
use regex::Regex;
use scraper::{Html, Selector};

const INTER_400: &[u8] = include_bytes!("../../../assets/fonts/Inter-400.woff2");
const INTER_600: &[u8] = include_bytes!("../../../assets/fonts/Inter-600.woff2");
const INTER_700: &[u8] = include_bytes!("../../../assets/fonts/Inter-700.woff2");
const INTER_900: &[u8] = include_bytes!("../../../assets/fonts/Inter-900.woff2");
const OUTFIT_400: &[u8] = include_bytes!("../../../assets/fonts/Outfit-400.woff2");
const OUTFIT_700: &[u8] = include_bytes!("../../../assets/fonts/Outfit-700.woff2");
const OUTFIT_900: &[u8] = include_bytes!("../../../assets/fonts/Outfit-900.woff2");
const NUNITO_400: &[u8] = include_bytes!("../../../assets/fonts/Nunito-400.woff2");
const NUNITO_700: &[u8] = include_bytes!("../../../assets/fonts/Nunito-700.woff2");
const NUNITO_900: &[u8] = include_bytes!("../../../assets/fonts/Nunito-900.woff2");

const INTER_FAMILIES: [&str; 4] = ["Inter", "Helvetica", "Helvetica Neue", "Arial"];
const OUTFIT_FAMILIES: [&str; 1] = ["Outfit"];
const NUNITO_FAMILIES: [&str; 1] = ["Nunito"];

/// Returns `source` with the deterministic `HyperFrames` font aliases when it is
/// a composition document. Authored `@font-face` declarations for a family win
/// over the compatibility alias, matching `HyperFrames`' existing-face rule.
pub(crate) fn with_hyperframes_aliases<'a>(
    source: &'a str,
    base_dir: Option<&Path>,
) -> Cow<'a, str> {
    if !source.contains("data-composition-id") {
        return Cow::Borrowed(source);
    }

    let authored = authored_font_face_families(source, base_dir);
    let mut css = String::new();
    append_font_faces(
        &mut css,
        &authored,
        &INTER_FAMILIES,
        &[
            (400, INTER_400),
            (600, INTER_600),
            (700, INTER_700),
            (900, INTER_900),
        ],
    );
    append_font_faces(
        &mut css,
        &authored,
        &OUTFIT_FAMILIES,
        &[(400, OUTFIT_400), (700, OUTFIT_700), (900, OUTFIT_900)],
    );
    append_font_faces(
        &mut css,
        &authored,
        &NUNITO_FAMILIES,
        &[(400, NUNITO_400), (700, NUNITO_700), (900, NUNITO_900)],
    );
    if css.is_empty() {
        return Cow::Borrowed(source);
    }

    let style = format!("<style data-renderweave-font-compat>{css}</style>");
    let Some(index) = insertion_index(source) else {
        // A composition fragment without a head cannot acquire a standards
        // mode through a prepended style, so let the parser treat it normally.
        return Cow::Borrowed(source);
    };
    let mut expanded = String::with_capacity(style.len() + source.len());
    expanded.push_str(&source[..index]);
    expanded.push_str(&style);
    expanded.push_str(&source[index..]);
    Cow::Owned(expanded)
}

fn append_font_faces(
    css: &mut String,
    authored: &HashSet<String>,
    families: &[&str],
    faces: &[(u16, &'static [u8])],
) {
    for &family in families {
        if authored.contains(&normalize_family(family)) {
            continue;
        }
        for &(weight, bytes) in faces {
            css.push_str("@font-face{font-family:\"");
            css.push_str(family);
            css.push_str("\";src:url(\"data:font/woff2;base64,");
            css.push_str(&base64::engine::general_purpose::STANDARD.encode(bytes));
            css.push_str("\") format(\"woff2\");font-weight:");
            css.push_str(&weight.to_string());
            css.push_str(";font-style:normal;font-display:block}");
        }
    }
}

fn normalized_lowercase(source: &str) -> String {
    source.to_ascii_lowercase()
}

fn insertion_index(source: &str) -> Option<usize> {
    let lower = normalized_lowercase(source);
    let head = lower.find("<head")?;
    let after_name = head + "<head".len();
    let boundary = lower.as_bytes().get(after_name).copied()?;
    if !boundary.is_ascii_whitespace() && boundary != b'>' {
        return None;
    }
    lower[after_name..]
        .find('>')
        .map(|offset| after_name + offset + 1)
}

fn authored_font_face_families(source: &str, base_dir: Option<&Path>) -> HashSet<String> {
    let mut families = HashSet::new();
    collect_font_face_families(source, &mut families);

    let document = Html::parse_document(source);
    let links = Selector::parse("link[rel][href]").expect("constant stylesheet selector");
    for link in document.select(&links) {
        let is_stylesheet = link.value().attr("rel").is_some_and(|value| {
            value
                .split_ascii_whitespace()
                .any(|token| token.eq_ignore_ascii_case("stylesheet"))
        });
        let Some(href) = link.value().attr("href") else {
            continue;
        };
        if !is_stylesheet {
            continue;
        }
        let lower = href.trim_start().to_ascii_lowercase();
        if lower.starts_with("http:") || lower.starts_with("https:") {
            continue;
        }
        if let Ok(bytes) = crate::assets::load_reference(href, base_dir) {
            collect_font_face_families(&String::from_utf8_lossy(&bytes), &mut families);
        }
    }
    families
}

fn collect_font_face_families(source: &str, families: &mut HashSet<String>) {
    static FACE: OnceLock<Regex> = OnceLock::new();
    static FAMILY: OnceLock<Regex> = OnceLock::new();
    let face = FACE.get_or_init(|| {
        Regex::new(r"(?is)@font-face\s*\{([^}]*)\}").expect("constant font-face regex")
    });
    let family = FAMILY.get_or_init(|| {
        Regex::new(r#"(?i)font-family\s*:\s*['\"]?([^;'\"}]+)"#)
            .expect("constant font-family descriptor regex")
    });
    families.extend(
        face.captures_iter(source)
            .filter_map(|capture| capture.get(1))
            .filter_map(|body| family.captures(body.as_str()))
            .filter_map(|capture| capture.get(1))
            .map(|value| normalize_family(value.as_str())),
    );
}

fn normalize_family(value: &str) -> String {
    value
        .trim()
        .trim_matches(['\'', '"'])
        .trim()
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_html_keeps_system_font_resolution() {
        let source = "<html><head></head><body style=\"font-family: Arial\">x</body></html>";
        assert!(matches!(
            with_hyperframes_aliases(source, None),
            Cow::Borrowed(value) if value == source
        ));
    }

    #[test]
    fn composition_gets_fonts_inside_head() {
        let source = "<!doctype html><html><HEAD data-x=\"1\"><style>p{font-family:Helvetica}</style></HEAD><body><main data-composition-id=\"main\"></main></body></html>";
        let expanded = with_hyperframes_aliases(source, None);
        let expanded = expanded.as_ref();
        let injected = expanded
            .find("<style data-renderweave-font-compat>")
            .expect("compatibility style");
        let original = expanded.find("<style>p{").expect("authored style");
        let body = expanded.find("<body>").expect("body");
        assert!(injected < original && original < body);
        for family in INTER_FAMILIES
            .into_iter()
            .chain(OUTFIT_FAMILIES)
            .chain(NUNITO_FAMILIES)
        {
            assert!(expanded.contains(&format!("font-family:\"{family}\"")));
        }
        assert!(expanded.contains("data:font/woff2;base64,"));
    }

    #[test]
    fn authored_face_is_not_shadowed() {
        let source = "<html><head><style>@font-face{font-family:'Inter';src:url(x.ttf)}</style></head><body data-composition-id=\"x\"></body></html>";
        let expanded = with_hyperframes_aliases(source, None);
        assert!(!expanded.contains("font-family:\"Inter\""));
        assert!(expanded.contains("font-family:\"Helvetica\""));
    }

    #[test]
    fn authored_linked_stylesheet_is_not_shadowed() {
        let directory =
            std::env::temp_dir().join(format!("renderweave-font-compat-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temporary font directory");
        let stylesheet = directory.join("authored.css");
        std::fs::write(
            &stylesheet,
            "@font-face{font-family:'Inter';src:url(author.ttf)}",
        )
        .expect("temporary stylesheet");
        let source = "<html><head><link rel=\"stylesheet\" href=\"authored.css\"></head><body data-composition-id=\"x\"></body></html>";
        let expanded = with_hyperframes_aliases(source, Some(&directory));
        assert!(!expanded.contains("font-family:\"Inter\""));
        assert!(expanded.contains("font-family:\"Helvetica\""));
        drop(expanded);
        std::fs::remove_file(stylesheet).expect("remove temporary stylesheet");
        std::fs::remove_dir(directory).expect("remove temporary font directory");
    }
}
