//! Static responsive image candidate selection at the runtime's DPR=1 viewport.

use scraper::{Element as _, Html, Selector};

#[derive(Clone, Copy)]
enum Descriptor {
    Density(f32),
    Width(u32),
}

pub(crate) fn select_markup_sources(source: &str, viewport_width: u32) -> Vec<Option<String>> {
    let document = Html::parse_document(source);
    let selector = Selector::parse("img").expect("constant img selector");
    document
        .select(&selector)
        .map(|image| select_image(image, viewport_width))
        .collect()
}

fn select_image(image: scraper::ElementRef<'_>, viewport_width: u32) -> Option<String> {
    if let Some(parent) = image.parent_element()
        && &*parent.value().name.local == "picture"
    {
        for child in parent.children().filter_map(scraper::ElementRef::wrap) {
            if child.id() == image.id() {
                break;
            }
            if &*child.value().name.local != "source" {
                continue;
            }
            let attributes = child.value();
            if !media_matches(attributes.attr("media"), viewport_width)
                || !type_supported(attributes.attr("type"))
            {
                continue;
            }
            if let Some(srcset) = attributes.attr("srcset")
                && let Some(selected) =
                    select_srcset(srcset, attributes.attr("sizes"), viewport_width)
            {
                return Some(selected);
            }
        }
    }
    let attributes = image.value();
    attributes
        .attr("srcset")
        .and_then(|srcset| select_srcset(srcset, attributes.attr("sizes"), viewport_width))
        .or_else(|| attributes.attr("src").map(str::to_owned))
}

fn select_srcset(srcset: &str, sizes: Option<&str>, viewport_width: u32) -> Option<String> {
    let srcset = srcset.trim();
    if srcset.starts_with("data:") {
        return Some(srcset.split_ascii_whitespace().next()?.to_owned());
    }
    let mut density = Vec::new();
    let mut width = Vec::new();
    for candidate in srcset.split(',') {
        let mut parts = candidate.split_ascii_whitespace();
        let Some(url) = parts.next() else {
            continue;
        };
        let descriptor = match parts.next() {
            None => Descriptor::Density(1.0),
            Some(value) if value.ends_with('x') => value[..value.len() - 1]
                .parse::<f32>()
                .ok()
                .filter(|value| *value > 0.0)
                .map(Descriptor::Density)?,
            Some(value) if value.ends_with('w') => value[..value.len() - 1]
                .parse::<u32>()
                .ok()
                .filter(|value| *value > 0)
                .map(Descriptor::Width)?,
            Some(_) => continue,
        };
        if parts.next().is_some() {
            continue;
        }
        match descriptor {
            Descriptor::Density(value) => density.push((url, value)),
            Descriptor::Width(value) => width.push((url, value)),
        }
    }
    if !density.is_empty() {
        return density
            .into_iter()
            .min_by(|(_, left), (_, right)| {
                (left - 1.0)
                    .abs()
                    .partial_cmp(&(right - 1.0).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(url, _)| url.to_owned());
    }
    if width.is_empty() {
        return None;
    }
    let target = sizes
        .and_then(|sizes| sizes.split_ascii_whitespace().next())
        .and_then(|value| {
            value
                .strip_suffix("px")
                .and_then(|value| value.parse::<f64>().ok())
                .or_else(|| {
                    value
                        .strip_suffix("vw")
                        .and_then(|value| value.parse::<f64>().ok())
                        .map(|value| value * f64::from(viewport_width) / 100.0)
                })
        })
        .unwrap_or(f64::from(viewport_width));
    width
        .iter()
        .filter(|(_, candidate)| f64::from(*candidate) >= target)
        .min_by_key(|(_, candidate)| *candidate)
        .or_else(|| width.iter().max_by_key(|(_, candidate)| *candidate))
        .map(|(url, _)| (*url).to_owned())
}

fn type_supported(value: Option<&str>) -> bool {
    let Some(value) = value else {
        return true;
    };
    matches!(
        value
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str(),
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/svg+xml"
    )
}

fn media_matches(value: Option<&str>, viewport_width: u32) -> bool {
    let Some(value) = value else {
        return true;
    };
    let lower = value.trim().to_ascii_lowercase();
    if lower.is_empty() || lower == "all" || lower == "screen" {
        return true;
    }
    let Some((name, rest)) = lower.split_once(':') else {
        return false;
    };
    let Some(number) = rest
        .trim()
        .trim_end_matches(')')
        .trim()
        .strip_suffix("px")
        .and_then(|value| value.parse::<u32>().ok())
    else {
        return false;
    };
    match name.trim().trim_start_matches('(') {
        "min-width" => viewport_width >= number,
        "max-width" => viewport_width <= number,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{media_matches, select_markup_sources};

    #[test]
    fn selects_density_width_and_picture_candidates() {
        let html = r#"<img src="fallback.png" srcset="one.png 1x, two.png 2x"><img sizes="50px" srcset="small.png 32w, large.png 64w"><picture><source media="(min-width: 100px)" srcset="wide.png"><img src="narrow.png"></picture>"#;
        assert_eq!(
            select_markup_sources(html, 120),
            vec![
                Some("one.png".to_owned()),
                Some("large.png".to_owned()),
                Some("wide.png".to_owned())
            ]
        );
        assert!(!media_matches(Some("(min-width: 200px)"), 120));
    }
}
