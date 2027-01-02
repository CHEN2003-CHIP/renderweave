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

type Variables = BTreeMap<String, serde_json::Value>;

#[allow(clippy::too_many_lines)]
pub(crate) fn expand(source: &str, base_dir: Option<&Path>) -> Result<String, String> {
    if !source.contains("data-composition-src") {
        if source.contains("data-composition-id") {
            return inject_after_body_open(
                source,
                "<script>globalThis.__rw_scene_timelines=globalThis.__rw_scene_timelines||{};window.__timelines=window.__timelines||{};</script>",
            );
        }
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
    let root_defaults = variable_declarations(source)?;
    let mut mounts = Vec::new();
    let mut next_index = 0_usize;
    let mut stack = Vec::new();
    let mut replacements = Vec::new();
    for captures in host_pattern.captures_iter(source) {
        let whole = captures.get(0).expect("whole host match");
        let attributes = captures.get(1).expect("host attributes").as_str();
        let scene_source = captures.get(2).expect("scene source").as_str();
        let index = next_index;
        next_index += 1;
        let host = attribute(attributes, "id")
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| "composition host requires an id".to_owned())?;
        let start = number_attribute(attributes, "data-start", 0.0, true)?;
        let duration = number_attribute(attributes, "data-duration", 0.0, false)?;
        if duration <= 0.0 {
            return Err(format!(
                "composition host '{host}' requires a positive data-duration"
            ));
        }
        let mut values = root_defaults.clone();
        values.extend(parse_variables_attribute(
            attributes,
            "data-variable-values",
        )?);
        let expanded = expand_scene(
            scene_source,
            &host,
            &base,
            scene_source,
            start,
            duration,
            &values,
            index,
            &mut next_index,
            &mut stack,
            &mut mounts,
        )?;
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
        "<script>globalThis.__rw_scene_timelines=globalThis.__rw_scene_timelines||{};window.__timelines=window.__timelines||{};</script>",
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
        r"<style>{host_ids}{{position:absolute;left:0;top:0;width:100%;height:100%;display:none;}}</style>
        <script>(function(){{
        const mounts={mount_json};
        const main=window.__timelines&&window.__timelines.main;
        const compositionNodes=Array.from(document.querySelectorAll('[data-composition-id]'));
        const standalone=Object.entries(window.__timelines||{{}}).filter(function(entry){{
          const id=entry[0],timeline=entry[1];
          return id!=='main'&&timeline&&typeof timeline.seek==='function';
        }}).map(function(entry){{
            const id=entry[0],timeline=entry[1];
            const element=compositionNodes.find(node=>node.getAttribute('data-composition-id')===id&&!node.hasAttribute('data-composition-src'));
            if(!element)return {{timeline,element:null,start:0,duration:Infinity}};
            const number=(name,fallback)=>{{const value=Number(element.getAttribute(name));return Number.isFinite(value)?value:fallback;}};
            return {{timeline,element,start:number('data-start',0),duration:number('data-duration',Infinity)}};
          }});
        globalThis.__rw_set_time=function(seconds){{
          if(main)main.seek(seconds,false);
          for(const item of standalone){{
            const active=seconds>=item.start&&seconds<item.start+item.duration;
            if(item.element)item.element.style.display=active?'block':'none';
            if(active)item.timeline.seek(Math.max(0,Math.min(item.duration,seconds-item.start)),false);
          }}
          for(const mount of mounts){{
            const host=document.getElementById(mount.host);if(!host)continue;
            const active=seconds>=mount.start&&seconds<mount.start+mount.duration;
            host.style.display=active?'block':'none';
            const timeline=globalThis.__rw_scene_timelines[mount.host];
            if(active&&timeline)timeline.seek(Math.max(0,Math.min(mount.duration,seconds-mount.start)),false);
          }}
        }};
        globalThis.__rw_set_time(0);}})();</script>"
    );
    match output.rfind("</body>") {
        Some(index) => output.insert_str(index, &runtime),
        None => output.push_str(&runtime),
    }
    Ok(output)
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn expand_scene(
    scene_source: &str,
    host: &str,
    base: &Path,
    relative_scene: &str,
    absolute_start: f64,
    parent_duration: f64,
    inherited_values: &Variables,
    index: usize,
    next_index: &mut usize,
    stack: &mut Vec<PathBuf>,
    mounts: &mut Vec<Mount>,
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
    let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    if stack.contains(&canonical) {
        return Err(format!(
            "cyclic composition reference detected at {relative_scene}"
        ));
    }
    if stack.len() >= 8 {
        return Err("composition nesting exceeds eight levels".to_owned());
    }
    stack.push(canonical);
    let content = fs::read_to_string(&path)
        .map_err(|error| format!("cannot read composition scene {}: {error}", path.display()))?;
    let scene_directory = path.parent().unwrap_or(base);
    let template = Regex::new(r"(?is)<template\b[^>]*>(.*?)</template>")
        .map_err(|error| format!("template pattern failed: {error}"))?;
    let fragment = template
        .captures(&content)
        .and_then(|captures| captures.get(1))
        .map(|capture| capture.as_str())
        .ok_or_else(|| format!("composition scene {scene_source} has no <template>"))?;
    let fragment = apply_composition_dimensions(fragment)?;
    let mut values = inherited_values.clone();
    for (key, value) in variable_declarations(&content)? {
        values.entry(key).or_insert(value);
    }
    let asset_prefix = Path::new(relative_scene)
        .parent()
        .map(normalize_relative_path)
        .unwrap_or_default();
    let fragment = rewrite_markup_assets(&fragment, &asset_prefix);
    let fragment = apply_variables(&fragment, &values);
    let ids = collect_ids(&fragment);
    let classes = collect_classes(&fragment);
    let keyframes = collect_keyframes(&fragment);
    let prefix = format!("__rw_{index}_{}", sanitize_identifier(host));
    let mut mapping = BTreeMap::new();
    for id in ids {
        mapping.insert(id.clone(), format!("{prefix}_{}", sanitize_identifier(&id)));
    }
    let class_mapping = classes
        .into_iter()
        .map(|class| {
            let scoped = format!("{prefix}_c_{}", sanitize_identifier(&class));
            (class, scoped)
        })
        .collect::<BTreeMap<_, _>>();
    let keyframe_mapping = keyframes
        .into_iter()
        .map(|name| {
            let scoped = format!("{prefix}_kf_{}", sanitize_identifier(&name));
            (name, scoped)
        })
        .collect::<BTreeMap<_, _>>();
    let mut output = fragment;
    let style = Regex::new(r"(?is)(<style\b[^>]*>)(.*?)(</style>)")
        .map_err(|error| format!("style pattern failed: {error}"))?;
    output = style
        .replace_all(&output, |captures: &Captures<'_>| {
            let open = captures.get(1).map_or("", |capture| capture.as_str());
            let css = captures.get(2).map_or("", |capture| capture.as_str());
            let close = captures.get(3).map_or("", |capture| capture.as_str());
            format!(
                "{open}{}{close}",
                rewrite_css_keyframes(
                    &rewrite_selector_classes(
                        &rewrite_selector_ids(
                            &apply_css_variables(&rewrite_css_assets(css, &asset_prefix), &values,),
                            &mapping,
                        ),
                        &class_mapping,
                    ),
                    &keyframe_mapping,
                )
            )
        })
        .into_owned();
    let script =
        Regex::new(r"(?is)<script\b([^>]*)>(.*?)</script>").expect("constant script pattern");
    let mut script_error = None;
    output = script
        .replace_all(&output, |captures: &Captures<'_>| {
            let attributes = captures.get(1).map_or("", |capture| capture.as_str());
            let external_code = if let Some(source) = attribute(attributes, "src") {
                let lower = source.to_ascii_lowercase();
                if lower.starts_with("http://")
                    || lower.starts_with("https://")
                    || lower.starts_with("//")
                    || lower.starts_with("data:")
                {
                    script_error = Some(format!(
                        "scene external script must be local and classic: {source}"
                    ));
                    return captures.get(0).map_or("", |capture| capture.as_str()).to_owned();
                } else if attribute(attributes, "type").is_some_and(|kind| {
                    !kind.eq_ignore_ascii_case("text/javascript")
                        && !kind.eq_ignore_ascii_case("application/javascript")
                }) {
                    script_error = Some(format!(
                        "scene external script type is unsupported: {source}"
                    ));
                    return captures.get(0).map_or("", |capture| capture.as_str()).to_owned();
                }
                match fs::read_to_string(scene_directory.join(&source)) {
                    Ok(source) => Some(source),
                    Err(error) => {
                        script_error = Some(format!(
                            "cannot read scene external script {source}: {error}"
                        ));
                        return captures
                            .get(0)
                            .map_or("", |capture| capture.as_str())
                            .to_owned();
                    }
                }
            } else {
                None
            };
            let code = external_code
                .as_deref()
                .unwrap_or_else(|| captures.get(2).map_or("", |capture| capture.as_str()));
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
            let scoped = rewrite_selector_classes(&scoped, &class_mapping);
            let variables = serde_json::to_string(&values).unwrap_or_else(|_| "{}".to_owned());
            format!(
                "<script>(function(){{const __rw_variables={variables};const __rw_previous=globalThis.__hyperframes;\
                 globalThis.__hyperframes={{getVariables:()=>__rw_variables}};try{{{scoped}\n}}\
                 finally{{if(__rw_previous===undefined)delete globalThis.__hyperframes;else globalThis.__hyperframes=__rw_previous;}}}})();</script>"
            )
        })
        .into_owned();
    if let Some(error) = script_error {
        return Err(error);
    }
    let output = rewrite_markup_classes(&rewrite_markup_ids(&output, &mapping), &class_mapping);
    let output = expand_nested_hosts(
        &output,
        scene_directory,
        relative_scene,
        absolute_start,
        parent_duration,
        &values,
        next_index,
        stack,
        mounts,
    )?;
    stack.pop();
    Ok(output)
}

#[allow(clippy::too_many_arguments)]
fn expand_nested_hosts(
    fragment: &str,
    base: &Path,
    relative_scene: &str,
    parent_start: f64,
    parent_duration: f64,
    inherited_values: &Variables,
    next_index: &mut usize,
    stack: &mut Vec<PathBuf>,
    mounts: &mut Vec<Mount>,
) -> Result<String, String> {
    if !fragment.contains("data-composition-src") {
        return Ok(fragment.to_owned());
    }
    let host_pattern = Regex::new(
        r#"(?is)<div\b([^>]*?\bdata-composition-src\s*=\s*["']([^"']+)["'][^>]*)>\s*</div>"#,
    )
    .expect("constant nested host pattern");
    let mut replacements = Vec::new();
    for captures in host_pattern.captures_iter(fragment) {
        let whole = captures.get(0).expect("whole nested host");
        let attributes = captures.get(1).expect("nested attributes").as_str();
        let source = captures.get(2).expect("nested source").as_str();
        let host = attribute(attributes, "id")
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| format!("nested composition in {relative_scene} requires an id"))?;
        let local_start = number_attribute(attributes, "data-start", 0.0, true)?;
        let local_duration = number_attribute(attributes, "data-duration", 0.0, false)?;
        if local_duration <= 0.0 {
            return Err(format!(
                "nested composition host '{host}' requires a positive data-duration"
            ));
        }
        let absolute_start = parent_start + local_start;
        let parent_end = parent_start + parent_duration;
        let visible_end = parent_end.min(absolute_start + local_duration);
        if visible_end <= absolute_start {
            return Err(format!(
                "nested composition host '{host}' lies outside its parent slot"
            ));
        }
        let visible_duration = visible_end - absolute_start;
        let index = *next_index;
        *next_index += 1;
        let mut values = inherited_values.clone();
        values.extend(parse_variables_attribute(
            attributes,
            "data-variable-values",
        )?);
        let nested_relative = Path::new(relative_scene)
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .join(source);
        let nested_relative = normalize_relative_path(&nested_relative);
        let expanded = expand_scene(
            source,
            &host,
            base,
            &nested_relative,
            absolute_start,
            visible_duration,
            &values,
            index,
            next_index,
            stack,
            mounts,
        )?;
        let tag_end = whole.as_str().find('>').unwrap_or(0);
        let open = fragment[whole.start()..=whole.start() + tag_end].to_owned();
        replacements.push((
            whole.start(),
            whole.end(),
            format!("{open}{expanded}</div>"),
        ));
        mounts.push(Mount {
            host,
            start: absolute_start,
            duration: visible_duration,
        });
    }
    let mut output = fragment.to_owned();
    for (start, end, replacement) in replacements.into_iter().rev() {
        output.replace_range(start..end, &replacement);
    }
    Ok(output)
}

fn variable_declarations(source: &str) -> Result<Variables, String> {
    let Some(html) = Regex::new(r"(?is)<html\b([^>]*)>")
        .expect("html declaration pattern")
        .captures(source)
    else {
        return Ok(Variables::new());
    };
    let Some(raw) = attribute(
        html.get(1).map_or("", |capture| capture.as_str()),
        "data-composition-variables",
    ) else {
        return Ok(Variables::new());
    };
    let declarations: Vec<serde_json::Value> = serde_json::from_str(&raw)
        .map_err(|error| format!("invalid data-composition-variables: {error}"))?;
    let mut values = Variables::new();
    for declaration in declarations {
        let Some(object) = declaration.as_object() else {
            return Err("composition variable declaration must be an object".to_owned());
        };
        let Some(id) = object.get("id").and_then(serde_json::Value::as_str) else {
            return Err("composition variable declaration requires string id".to_owned());
        };
        if let Some(default) = object.get("default") {
            values.insert(id.to_owned(), default.clone());
        }
    }
    Ok(values)
}

fn parse_variables_attribute(attributes: &str, name: &str) -> Result<Variables, String> {
    let Some(raw) = attribute(attributes, name) else {
        return Ok(Variables::new());
    };
    let object: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&raw).map_err(|error| format!("invalid {name}: {error}"))?;
    Ok(object.into_iter().collect())
}

fn variable_text(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(value) => Some(value.clone()),
        serde_json::Value::Number(value) => Some(value.to_string()),
        serde_json::Value::Bool(value) => Some(value.to_string()),
        _ => None,
    }
}

fn html_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn apply_variables(fragment: &str, variables: &Variables) -> String {
    let text_pattern = Regex::new(
        r#"(?is)(<[A-Za-z][A-Za-z0-9:-]*\b[^>]*\bdata-var-text\s*=\s*["']([^"']+)["'][^>]*>)(.*?)(</[A-Za-z][A-Za-z0-9:-]*\s*>)"#,
    )
    .expect("data-var-text pattern");
    let mut output = text_pattern
        .replace_all(fragment, |captures: &Captures<'_>| {
            let id = captures.get(2).map_or("", |capture| capture.as_str());
            let Some(value) = variables.get(id).and_then(variable_text) else {
                return captures
                    .get(0)
                    .map_or("", |capture| capture.as_str())
                    .to_owned();
            };
            format!(
                "{}{}{}",
                captures.get(1).map_or("", |capture| capture.as_str()),
                html_escape(&value),
                captures.get(4).map_or("", |capture| capture.as_str())
            )
        })
        .into_owned();
    let tag_pattern =
        Regex::new(r"(?is)<[A-Za-z][A-Za-z0-9:-]*\b[^>]*>").expect("variable tag pattern");
    output = tag_pattern
        .replace_all(&output, |captures: &Captures<'_>| {
            let tag = captures.get(0).map_or("", |capture| capture.as_str());
            let Some(id) = attribute(tag, "data-var-src") else {
                return tag.to_owned();
            };
            let Some(value) = variables.get(&id).and_then(variable_text) else {
                return tag.to_owned();
            };
            let value = html_escape(&value);
            let existing = Regex::new(r#"(?is)(\ssrc\s*=\s*)(["'])([^"']*)(["'])"#)
                .expect("src variable pattern");
            if existing.is_match(tag) {
                existing
                    .replace(tag, |captures: &Captures<'_>| {
                        format!(
                            "{}{}{}{}",
                            captures.get(1).map_or("", |capture| capture.as_str()),
                            captures.get(2).map_or("\"", |capture| capture.as_str()),
                            value,
                            captures.get(4).map_or("\"", |capture| capture.as_str())
                        )
                    })
                    .into_owned()
            } else if let Some(position) = tag.rfind('>') {
                format!("{} src=\"{}\"{}", &tag[..position], value, &tag[position..])
            } else {
                tag.to_owned()
            }
        })
        .into_owned();
    output
}

fn apply_css_variables(css: &str, variables: &Variables) -> String {
    let pattern = Regex::new(r"var\(\s*--([A-Za-z0-9_-]+)\s*(?:,\s*([^)]+))?\)")
        .expect("CSS variable pattern");
    pattern
        .replace_all(css, |captures: &Captures<'_>| {
            let id = captures.get(1).map_or("", |capture| capture.as_str());
            variables
                .get(id)
                .and_then(variable_text)
                .or_else(|| {
                    captures
                        .get(2)
                        .map(|capture| capture.as_str().trim().to_owned())
                })
                .unwrap_or_else(|| {
                    captures
                        .get(0)
                        .map_or("", |capture| capture.as_str())
                        .to_owned()
                })
        })
        .into_owned()
}

/// `HyperFrames` scene dimensions are declared on the template root and applied by its
/// runtime. Materialize them as inline size declarations so percentage-sized children
/// and `top:50%` positioning have the same containing block in the native expander.
fn apply_composition_dimensions(fragment: &str) -> Result<String, String> {
    let root = Regex::new(r"(?is)^(\s*<div\b)([^>]*)(>)")
        .expect("constant composition root pattern")
        .captures(fragment);
    let Some(root) = root else {
        return Ok(fragment.to_owned());
    };
    let attributes = root.get(2).map_or("", |capture| capture.as_str());
    let dimension = |attribute_name: &str, css_name: &str| -> Result<Option<String>, String> {
        let Some(raw) = attribute(attributes, attribute_name) else {
            return Ok(None);
        };
        let value = raw.trim().parse::<f64>().map_err(|_| {
            format!("invalid {attribute_name} value on composition template root: {raw}")
        })?;
        if !value.is_finite() || value <= 0.0 {
            return Err(format!(
                "invalid {attribute_name} value on composition template root: {raw}"
            ));
        }
        Ok(Some(format!("{css_name}:{value}px;")))
    };
    let width = dimension("data-width", "width")?;
    let height = dimension("data-height", "height")?;
    if width.is_none() && height.is_none() {
        return Ok(fragment.to_owned());
    }
    let declarations = format!(
        "{}{}",
        width.unwrap_or_default(),
        height.unwrap_or_default()
    );
    let style = Regex::new(r#"(?is)\bstyle\s*=\s*(?:"([^"]*)"|'([^']*)')"#)
        .expect("constant root style attribute pattern");
    let updated_attributes = if let Some(captures) = style.captures(attributes) {
        let whole = captures.get(0).expect("whole style attribute");
        let existing = captures
            .get(1)
            .or_else(|| captures.get(2))
            .map_or("", |capture| capture.as_str());
        let quote = if captures.get(1).is_some() { '"' } else { '\'' };
        format!(
            "{}style={quote}{declarations}{existing}{quote}{}",
            &attributes[..whole.start()],
            &attributes[whole.end()..]
        )
    } else {
        format!("{attributes} style=\"{declarations}\"")
    };
    Ok(format!(
        "{}{}{}{}",
        root.get(1).map_or("", |capture| capture.as_str()),
        updated_attributes,
        root.get(3).map_or("", |capture| capture.as_str()),
        &fragment[root.get(0).expect("whole root tag").end()..]
    ))
}

fn attribute(attributes: &str, name: &str) -> Option<String> {
    let pattern = Regex::new(&format!(r#"(?is)\b{}\s*=\s*(["'])"#, regex::escape(name))).ok()?;
    let captures = pattern.captures(attributes)?;
    let quote_match = captures.get(1)?;
    let quote = quote_match.as_str().chars().next()?;
    let remainder = &attributes[quote_match.end()..];
    let end = remainder.find(quote)?;
    Some(remainder[..end].to_owned())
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

fn collect_classes(fragment: &str) -> Vec<String> {
    let pattern =
        Regex::new(r#"(?is)\bclass\s*=\s*["']([^"']+)["']"#).expect("class attribute pattern");
    let mut classes = Vec::new();
    for captures in pattern.captures_iter(fragment) {
        let Some(value) = captures.get(1) else {
            continue;
        };
        for class in value.as_str().split_ascii_whitespace() {
            if class.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
            }) {
                classes.push(class.to_owned());
            }
        }
    }
    classes.sort();
    classes.dedup();
    classes
}

fn collect_keyframes(fragment: &str) -> Vec<String> {
    let pattern = Regex::new(r"(?is)@(?:-webkit-)?keyframes\s+([A-Za-z_][A-Za-z0-9_-]*)")
        .expect("keyframes declaration pattern");
    let mut names = pattern
        .captures_iter(fragment)
        .filter_map(|captures| captures.get(1).map(|capture| capture.as_str().to_owned()))
        .collect::<Vec<_>>();
    names.sort();
    names.dedup();
    names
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
    let source = pattern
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
        .into_owned();
    let get_element =
        Regex::new(r#"(getElementById\s*\(\s*)(["'])([A-Za-z_][A-Za-z0-9_-]*)(["'])"#)
            .expect("getElementById literal pattern");
    get_element
        .replace_all(&source, |captures: &Captures<'_>| {
            let id = captures.get(3).map_or("", |capture| capture.as_str());
            let quote = captures.get(2).map_or("\"", |capture| capture.as_str());
            let closing_quote = captures.get(4).map_or("\"", |capture| capture.as_str());
            format!(
                "{}{}{}{}",
                captures.get(1).map_or("", |capture| capture.as_str()),
                quote,
                mapping.get(id).map_or(id, String::as_str),
                closing_quote
            )
        })
        .into_owned()
}

fn rewrite_markup_classes(source: &str, mapping: &BTreeMap<String, String>) -> String {
    if mapping.is_empty() {
        return source.to_owned();
    }
    let pattern =
        Regex::new(r#"(?is)(\bclass\s*=\s*)(["'])([^"']*)(["'])"#).expect("class rewrite pattern");
    pattern
        .replace_all(source, |captures: &Captures<'_>| {
            let classes = captures
                .get(3)
                .map_or("", |capture| capture.as_str())
                .split_ascii_whitespace()
                .map(|class| mapping.get(class).map_or(class, String::as_str))
                .collect::<Vec<_>>()
                .join(" ");
            format!(
                "{}{}{}{}",
                captures.get(1).map_or("", |capture| capture.as_str()),
                captures.get(2).map_or("\"", |capture| capture.as_str()),
                classes,
                captures.get(4).map_or("\"", |capture| capture.as_str())
            )
        })
        .into_owned()
}

fn rewrite_selector_classes(source: &str, mapping: &BTreeMap<String, String>) -> String {
    if mapping.is_empty() {
        return source.to_owned();
    }
    let pattern = Regex::new(r"\.([A-Za-z_][A-Za-z0-9_-]*)").expect("class selector pattern");
    pattern
        .replace_all(source, |captures: &Captures<'_>| {
            let class = captures.get(1).map_or("", |capture| capture.as_str());
            mapping.get(class).map_or_else(
                || {
                    captures
                        .get(0)
                        .map_or("", |capture| capture.as_str())
                        .to_owned()
                },
                |replacement| format!(".{replacement}"),
            )
        })
        .into_owned()
}

fn rewrite_css_keyframes(css: &str, mapping: &BTreeMap<String, String>) -> String {
    if mapping.is_empty() {
        return css.to_owned();
    }
    let declaration = Regex::new(r"(?is)(@(?:-webkit-)?keyframes\s+)([A-Za-z_][A-Za-z0-9_-]*)")
        .expect("keyframes declaration rewrite pattern");
    let css = declaration
        .replace_all(css, |captures: &Captures<'_>| {
            let name = captures.get(2).map_or("", |capture| capture.as_str());
            format!(
                "{}{}",
                captures.get(1).map_or("", |capture| capture.as_str()),
                mapping.get(name).map_or(name, String::as_str)
            )
        })
        .into_owned();
    let animation = Regex::new(r"(?is)(animation(?:-name)?\s*:\s*)([^;{}]+)")
        .expect("animation property rewrite pattern");
    animation
        .replace_all(&css, |captures: &Captures<'_>| {
            let mut value = captures
                .get(2)
                .map_or("", |capture| capture.as_str())
                .to_owned();
            for (original, replacement) in mapping {
                let token = Regex::new(&format!(r"\b{}\b", regex::escape(original)))
                    .expect("escaped keyframe token regex");
                value = token.replace_all(&value, replacement).into_owned();
            }
            format!(
                "{}{}",
                captures.get(1).map_or("", |capture| capture.as_str()),
                value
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
            let whole = captures.get(0).map_or("", |capture| capture.as_str());
            let start = captures.get(0).map_or(0, |capture| capture.start());
            let preceding = &fragment[..start];
            if preceding.ends_with("data-composition-") || preceding.ends_with("data-var-") {
                return whole.to_owned();
            }
            let name = captures.get(1).map_or("", |capture| capture.as_str());
            let tag_start = preceding.rfind('<').unwrap_or(0);
            if name.eq_ignore_ascii_case("src")
                && preceding[tag_start..]
                    .to_ascii_lowercase()
                    .starts_with("<script")
            {
                return whole.to_owned();
            }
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

#[cfg(test)]
mod tests {
    use super::{
        Variables, apply_composition_dimensions, apply_variables, rewrite_markup_assets,
        rewrite_selector_ids,
    };
    use serde_json::Value;

    #[test]
    fn variable_src_rewrites_only_real_src_attribute() {
        let mut variables = Variables::new();
        variables.insert(
            "badge".to_owned(),
            Value::String("assets/badge.png".to_owned()),
        );
        let result = apply_variables(
            r#"<div><img id="badge" data-var-src="badge" src="fallback.png"><p>ok</p></div>"#,
            &variables,
        );
        assert_eq!(
            result,
            r#"<div><img id="badge" data-var-src="badge" src="assets/badge.png"><p>ok</p></div>"#
        );
    }

    #[test]
    fn asset_rewrite_skips_data_variable_attributes() {
        let result = rewrite_markup_assets(
            r#"<style>#root{background:url('a.png')}</style><img data-var-src="badge" src="fallback.png">"#,
            "compositions",
        );
        assert_eq!(
            result,
            r#"<style>#root{background:url('a.png')}</style><img data-var-src="badge" src="compositions/fallback.png">"#
        );
    }

    #[test]
    fn template_dimensions_materialize_without_overriding_authored_inline_style() {
        assert_eq!(
            apply_composition_dimensions(
                r#"<div data-width="1920" data-height="1080"><span></span></div>"#
            )
            .unwrap(),
            r#"<div data-width="1920" data-height="1080" style="width:1920px;height:1080px;"><span></span></div>"#
        );
        assert_eq!(
            apply_composition_dimensions(
                r#"<div data-width="640" data-height="360" style="opacity:.5;width:100%"></div>"#
            )
            .unwrap(),
            r#"<div data-width="640" data-height="360" style="width:640px;height:360px;opacity:.5;width:100%"></div>"#
        );
        assert!(apply_composition_dimensions(r#"<div data-width="zero"></div>"#).is_err());
    }

    #[test]
    fn scoped_scripts_rewrite_literal_get_element_by_id_lookups() {
        let mapping = std::collections::BTreeMap::from([(
            "caption-container".to_owned(),
            "__rw_caption-container".to_owned(),
        )]);
        assert_eq!(
            rewrite_selector_ids(
                r#"document.getElementById("caption-container").appendChild(node)"#,
                &mapping,
            ),
            r#"document.getElementById("__rw_caption-container").appendChild(node)"#
        );
    }
}
