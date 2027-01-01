//! Local multi-file composition expansion with per-instance DOM and timeline scope.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use regex::{Captures, Regex};

struct Mount {
    host: String,
    start: f64,
    duration: f64,
}

pub(crate) fn expand(source: &str, base_dir: Option<&Path>) -> Result<String, String> {
    if !source.contains("data-composition-src") {
        return Ok(source.to_owned());
    }
    let host_pattern = Regex::new(
        r#"(?is)<div\b([^>]*?\bdata-composition-src\s*=\s*["']([^"']+)["'][^>]*)>\s*</div>"#,
    )
    .map_err(|error| format!("composition host pattern failed: {error}"))?;
    let base = base_dir
        .map(Path::to_owned)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    let mut mounts = Vec::new();
    let mut replacements = Vec::new();
    for (index, captures) in host_pattern.captures_iter(source).enumerate() {
        let whole = captures.get(0).expect("whole host match");
        let attributes = captures.get(1).expect("host attributes").as_str();
        let scene_source = captures.get(2).expect("scene source").as_str();
        let host = attribute(attributes, "id").unwrap_or_else(|| format!("rw-scene-{index}"));
        let start = number_attribute(attributes, "data-start", 0.0, true)?;
        let duration = number_attribute(attributes, "data-duration", 0.0, false)?;
        if duration <= 0.0 {
            return Err(format!(
                "composition host '{host}' requires a positive data-duration"
            ));
        }
        let expanded = expand_scene(scene_source, &host, &base, index)?;
        let tag_end = whole.as_str().find('>').unwrap_or(0);
        let open = source[whole.start()..=whole.start() + tag_end].to_owned();
        replacements.push((
            whole.start(),
            whole.end(),
            format!("{open}{expanded}</div>"),
        ));
        mounts.push(Mount {
            host,
            start,
            duration,
        });
    }
    let mut output = source.to_owned();
    for (start, end, replacement) in replacements.into_iter().rev() {
        output.replace_range(start..end, &replacement);
    }
    output = inject_after_body_open(
        &output,
        "<script>globalThis.__rw_scene_timelines=globalThis.__rw_scene_timelines||{};</script>",
    )?;
    let host_ids = mounts
        .iter()
        .map(|mount| format!("#{}", css_escape_identifier(&mount.host)))
        .collect::<Vec<_>>()
        .join(",");
    let mount_json = serde_json::to_string(
        &mounts
            .iter()
            .map(|mount| {
                serde_json::json!({
                    "host": mount.host,
                    "start": mount.start,
                    "duration": mount.duration,
                })
            })
            .collect::<Vec<_>>(),
    )
    .map_err(|error| format!("cannot serialize composition mounts: {error}"))?;
    let runtime = format!(
        "<style>{host_ids}{{position:absolute;left:0;top:0;width:100%;height:100%;display:none;}}</style>\
         <script>(function(){{const mounts={mount_json};const main=window.__timelines&&window.__timelines.main;\
         globalThis.__rw_set_time=function(seconds){{if(main)main.seek(seconds);\
         for(const mount of mounts){{const host=document.getElementById(mount.host);if(!host)continue;\
         const active=seconds>=mount.start&&seconds<mount.start+mount.duration;host.style.display=active?'block':'none';\
         const timeline=globalThis.__rw_scene_timelines[mount.host];\
         if(active&&timeline)timeline.seek(Math.max(0,Math.min(mount.duration,seconds-mount.start)));}}}};\
         globalThis.__rw_set_time(0);}})();</script>"
    );
    match output.rfind("</body>") {
        Some(index) => output.insert_str(index, &runtime),
        None => output.push_str(&runtime),
    }
    Ok(output)
}

fn expand_scene(
    scene_source: &str,
    host: &str,
    base: &Path,
    index: usize,
) -> Result<String, String> {
    if scene_source.starts_with("http://")
        || scene_source.starts_with("https://")
        || scene_source.starts_with("//")
    {
        return Err(format!(
            "composition source must be a local relative file: {scene_source}"
        ));
    }
    let relative = Path::new(scene_source);
    if relative.is_absolute() {
        return Err(format!(
            "composition source must be relative to the host directory: {scene_source}"
        ));
    }
    let path = base.join(relative);
    let content = fs::read_to_string(&path)
        .map_err(|error| format!("cannot read composition scene {}: {error}", path.display()))?;
    if content.contains("data-composition-src") {
        return Err(format!(
            "nested compositions are not supported yet: {scene_source}"
        ));
    }
    let template = Regex::new(r"(?is)<template\b[^>]*>(.*?)</template>")
        .map_err(|error| format!("template pattern failed: {error}"))?;
    let fragment = template
        .captures(&content)
        .and_then(|captures| captures.get(1))
        .map(|capture| capture.as_str())
        .ok_or_else(|| format!("composition scene {scene_source} has no <template>"))?;
    let asset_prefix = relative
        .parent()
        .map(normalize_relative_path)
        .unwrap_or_default();
    let ids = collect_ids(fragment);
    let prefix = format!("__rw_{index}_{}", sanitize_identifier(host));
    let mut mapping = BTreeMap::new();
    for id in ids {
        mapping.insert(id.clone(), format!("{prefix}_{}", sanitize_identifier(&id)));
    }
    let mut output = rewrite_markup_assets(fragment, &asset_prefix);
    let style = Regex::new(r"(?is)(<style\b[^>]*>)(.*?)(</style>)")
        .map_err(|error| format!("style pattern failed: {error}"))?;
    output = style
        .replace_all(&output, |captures: &Captures<'_>| {
            let open = captures.get(1).map_or("", |capture| capture.as_str());
            let css = captures.get(2).map_or("", |capture| capture.as_str());
            let close = captures.get(3).map_or("", |capture| capture.as_str());
            format!(
                "{open}{}{close}",
                rewrite_selector_ids(&rewrite_css_assets(css, &asset_prefix), &mapping)
            )
        })
        .into_owned();
    let script =
        Regex::new(r"(?is)<script\b([^>]*)>(.*?)</script>").expect("constant script pattern");
    let mut script_error = None;
    output = script
        .replace_all(&output, |captures: &Captures<'_>| {
            let attributes = captures.get(1).map_or("", |capture| capture.as_str());
            if attribute(attributes, "src").is_some() {
                script_error = Some(format!(
                    "external scripts inside composition scene {scene_source} are not supported"
                ));
                return captures
                    .get(0)
                    .map_or("", |capture| capture.as_str())
                    .to_owned();
            }
            let code = captures.get(2).map_or("", |capture| capture.as_str());
            let timeline = Regex::new(r#"window\.__timelines\s*\[\s*["'][^"']+["']\s*\]\s*="#)
                .expect("constant timeline assignment pattern");
            let scoped = timeline
                .replace_all(
                    code,
                    format!(
                        "globalThis.__rw_scene_timelines[{}] =",
                        serde_json::to_string(host).unwrap_or_default()
                    ),
                )
                .into_owned();
            let scoped = rewrite_selector_ids(&scoped, &mapping);
            format!("<script{attributes}>(function(){{{scoped}\n}})();</script>")
        })
        .into_owned();
    if let Some(error) = script_error {
        return Err(error);
    }
    Ok(rewrite_markup_ids(&output, &mapping))
}

fn attribute(attributes: &str, name: &str) -> Option<String> {
    let pattern = Regex::new(&format!(
        r#"(?is)\b{}\s*=\s*["']([^"']*)["']"#,
        regex::escape(name)
    ))
    .ok()?;
    pattern
        .captures(attributes)
        .and_then(|captures| captures.get(1))
        .map(|capture| capture.as_str().to_owned())
}

fn number_attribute(
    attributes: &str,
    name: &str,
    default: f64,
    allow_zero: bool,
) -> Result<f64, String> {
    let Some(value) = attribute(attributes, name) else {
        return Ok(default);
    };
    let parsed = value
        .parse::<f64>()
        .map_err(|_| format!("invalid {name} value on composition host: {value}"))?;
    if !parsed.is_finite() || parsed < 0.0 || (!allow_zero && parsed == 0.0) {
        return Err(format!("invalid {name} value on composition host: {value}"));
    }
    Ok(parsed)
}

fn collect_ids(fragment: &str) -> Vec<String> {
    let pattern =
        Regex::new(r#"(?is)\bid\s*=\s*["']([A-Za-z_][A-Za-z0-9_-]*)["']"#).expect("id pattern");
    let mut ids = pattern
        .captures_iter(fragment)
        .filter_map(|captures| captures.get(1).map(|capture| capture.as_str().to_owned()))
        .collect::<Vec<_>>();
    ids.sort();
    ids.dedup();
    ids
}

fn rewrite_markup_ids(source: &str, mapping: &BTreeMap<String, String>) -> String {
    let pattern = Regex::new(r#"(?is)(\bid\s*=\s*)(["'])([A-Za-z_][A-Za-z0-9_-]*)(["'])"#)
        .expect("markup id pattern");
    pattern
        .replace_all(source, |captures: &Captures<'_>| {
            let lead = captures.get(1).map_or("", |capture| capture.as_str());
            let quote = captures.get(2).map_or("\"", |capture| capture.as_str());
            let id = captures.get(3).map_or("", |capture| capture.as_str());
            let tail = captures.get(4).map_or("\"", |capture| capture.as_str());
            format!(
                "{lead}{quote}{}{tail}",
                mapping.get(id).map_or(id, String::as_str)
            )
        })
        .into_owned()
}

fn rewrite_selector_ids(source: &str, mapping: &BTreeMap<String, String>) -> String {
    let pattern = Regex::new(r"#([A-Za-z_][A-Za-z0-9_-]*)").expect("selector id pattern");
    pattern
        .replace_all(source, |captures: &Captures<'_>| {
            let id = captures.get(1).map_or("", |capture| capture.as_str());
            mapping.get(id).map_or_else(
                || {
                    captures
                        .get(0)
                        .map_or("", |capture| capture.as_str())
                        .to_owned()
                },
                |replacement| format!("#{replacement}"),
            )
        })
        .into_owned()
}

fn rewrite_markup_assets(fragment: &str, prefix: &str) -> String {
    if prefix.is_empty() {
        return fragment.to_owned();
    }
    let pattern = Regex::new(r#"(?is)\b(src|href|poster)\s*=\s*(["'])([^"']+)(["'])"#)
        .expect("asset attribute pattern");
    pattern
        .replace_all(fragment, |captures: &Captures<'_>| {
            let name = captures.get(1).map_or("", |capture| capture.as_str());
            let quote = captures.get(2).map_or("\"", |capture| capture.as_str());
            let value = captures.get(3).map_or("", |capture| capture.as_str());
            let tail = captures.get(4).map_or("\"", |capture| capture.as_str());
            format!(
                "{name}={quote}{}{tail}",
                rewrite_relative_asset(value, prefix)
            )
        })
        .into_owned()
}

fn rewrite_css_assets(css: &str, prefix: &str) -> String {
    if prefix.is_empty() {
        return css.to_owned();
    }
    let pattern = Regex::new(r#"(?is)url\(\s*(?:(["'])([^"']+)(["'])|([^'")\s]+))\s*\)"#)
        .expect("CSS asset pattern");
    pattern
        .replace_all(css, |captures: &Captures<'_>| {
            if let Some(value) = captures.get(2) {
                let quote = captures.get(1).map_or("\"", |capture| capture.as_str());
                let tail = captures.get(3).map_or("\"", |capture| capture.as_str());
                format!(
                    "url({quote}{}{tail})",
                    rewrite_relative_asset(value.as_str(), prefix)
                )
            } else if let Some(value) = captures.get(4) {
                format!("url({})", rewrite_relative_asset(value.as_str(), prefix))
            } else {
                captures
                    .get(0)
                    .map_or("", |capture| capture.as_str())
                    .to_owned()
            }
        })
        .into_owned()
}

fn rewrite_relative_asset(value: &str, prefix: &str) -> String {
    let lower = value.to_ascii_lowercase();
    if value.is_empty()
        || value.starts_with('/')
        || value.starts_with('#')
        || lower.starts_with("http:")
        || lower.starts_with("https:")
        || lower.starts_with("//")
        || lower.starts_with("data:")
        || lower.starts_with("blob:")
        || lower.starts_with("file:")
    {
        return value.to_owned();
    }
    let (path, suffix) = value
        .find(['?', '#'])
        .map_or((value, ""), |index| value.split_at(index));
    let mut parts = prefix
        .split('/')
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other.to_owned()),
        }
    }
    format!("{}{suffix}", parts.join("/"))
}

fn normalize_relative_path(path: &Path) -> String {
    path.components()
        .filter_map(|component| match component {
            std::path::Component::Normal(value) => Some(value.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn sanitize_identifier(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect()
}

fn css_escape_identifier(value: &str) -> String {
    value
        .chars()
        .flat_map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '_' | '-') {
                vec![character]
            } else {
                vec!['\\', character]
            }
        })
        .collect()
}

fn inject_after_body_open(source: &str, injection: &str) -> Result<String, String> {
    static BODY: OnceLock<Regex> = OnceLock::new();
    let body = BODY.get_or_init(|| Regex::new(r"(?is)<body\b[^>]*>").expect("body pattern"));
    let Some(found) = body.find(source) else {
        return Err("composition host page has no <body>".to_owned());
    };
    let mut output = source.to_owned();
    output.insert_str(found.end(), injection);
    Ok(output)
}
