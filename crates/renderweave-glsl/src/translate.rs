use std::collections::HashSet;
use std::fmt::Write as _;

use crate::ShaderStage;

/// Lifts the WebGL GLSL ES 1.00 surface syntax used by Three.js into the dialect accepted
/// by Naga's modern GLSL frontend. Preprocessor conditionals are deliberately left intact
/// for Naga to evaluate against the caller's `#define`s.
pub(crate) fn legacy_glsl_to_vulkan(stage: ShaderStage, source: &str) -> String {
    let mut translated = format!("#version 450 core\n{source}")
        .replace("attribute ", "in ")
        // Naga's GLSL parser does not accept the redundant `in` direction on const
        // parameters emitted by Three.js; `const` alone has identical value semantics.
        .replace("const in ", "const ")
        .replace("gl_FragDepthEXT", "gl_FragDepth");
    translated = strip_precision_qualifiers(&translated);
    translated = lower_boolean_uniforms(&translated);
    translated = negate_d_fdy_calls(&translated);
    translated = match stage {
        ShaderStage::Vertex => translated.replace("varying ", "out "),
        ShaderStage::Fragment => translated
            .replace("varying ", "in ")
            .replace("gl_FragColor", "__rw_fragColor"),
    };
    if stage == ShaderStage::Fragment {
        translated = translated.replace(
            "#version 450 core\n",
            "#version 450 core\nout vec4 __rw_fragColor;\n",
        );
    }
    translated = rewrite_samplers(&translated)
        .replace("texture2D(", "texture(")
        .replace("textureCube(", "texture(");
    // Vulkan-style GLSL requires explicit bindings on every global uniform. Binding numbers
    // are local to this module; Program::link joins stages by uniform name and type.
    add_uniform_bindings(&translated)
}

fn negate_d_fdy_calls(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut output = String::with_capacity(source.len() + 16);
    let mut cursor = 0_usize;
    let mut block_comment = false;
    while cursor < bytes.len() {
        if block_comment {
            if bytes.get(cursor..cursor + 2) == Some(b"*/") {
                output.push_str("*/");
                block_comment = false;
                cursor += 2;
            } else {
                let character = source[cursor..].chars().next().expect("valid UTF-8");
                output.push(character);
                cursor += character.len_utf8();
            }
            continue;
        }
        if bytes.get(cursor..cursor + 2) == Some(b"//") {
            let end = source[cursor..]
                .find('\n')
                .map_or(bytes.len(), |offset| cursor + offset);
            output.push_str(&source[cursor..end]);
            cursor = end;
            continue;
        }
        if bytes.get(cursor..cursor + 2) == Some(b"/*") {
            output.push_str("/*");
            block_comment = true;
            cursor += 2;
            continue;
        }
        if bytes[cursor].is_ascii_alphabetic() || bytes[cursor] == b'_' {
            let start = cursor;
            cursor += 1;
            while cursor < bytes.len()
                && (bytes[cursor].is_ascii_alphanumeric() || bytes[cursor] == b'_')
            {
                cursor += 1;
            }
            if &source[start..cursor] == "dFdy" {
                let mut probe = cursor;
                while bytes.get(probe).is_some_and(u8::is_ascii_whitespace) {
                    probe += 1;
                }
                if bytes.get(probe) == Some(&b'(') {
                    if output.ends_with('-') {
                        // Keep an existing unary minus separate so `-dFdy(x)` does not
                        // become the decrement token `--dFdy(x)`.
                        output.push(' ');
                    }
                    output.push('-');
                }
            }
            output.push_str(&source[start..cursor]);
            continue;
        }
        let character = source[cursor..].chars().next().expect("valid UTF-8");
        output.push(character);
        cursor += character.len_utf8();
    }
    output
}

fn lower_boolean_uniforms(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut tokens = Vec::<(usize, usize)>::new();
    let mut cursor = 0_usize;
    let mut block_comment = false;
    while cursor < bytes.len() {
        if block_comment {
            if bytes.get(cursor..cursor + 2) == Some(b"*/") {
                block_comment = false;
                cursor += 2;
            } else {
                cursor += 1;
            }
            continue;
        }
        if bytes.get(cursor..cursor + 2) == Some(b"//") {
            cursor += 2;
            while cursor < bytes.len() && bytes[cursor] != b'\n' {
                cursor += 1;
            }
            continue;
        }
        if bytes.get(cursor..cursor + 2) == Some(b"/*") {
            block_comment = true;
            cursor += 2;
            continue;
        }
        if bytes[cursor].is_ascii_alphabetic() || bytes[cursor] == b'_' {
            let start = cursor;
            cursor += 1;
            while cursor < bytes.len()
                && (bytes[cursor].is_ascii_alphanumeric() || bytes[cursor] == b'_')
            {
                cursor += 1;
            }
            tokens.push((start, cursor));
        } else {
            cursor += 1;
        }
    }

    let mut declarations = Vec::new();
    let mut names = HashSet::new();
    for window in tokens.windows(3) {
        let [uniform, boolean, name] = window else {
            continue;
        };
        if &source[uniform.0..uniform.1] == "uniform"
            && &source[boolean.0..boolean.1] == "bool"
            && source[name.1..].trim_start().starts_with(';')
        {
            let identifier = &source[name.0..name.1];
            names.insert(identifier.to_owned());
            declarations.push((*boolean, *name));
        }
    }
    if names.is_empty() {
        return source.to_owned();
    }

    let mut replacements = declarations
        .iter()
        .map(|(boolean, _)| (*boolean, "uint".to_owned()))
        .collect::<Vec<_>>();
    for (start, end) in &tokens {
        let name = &source[*start..*end];
        if !names.contains(name)
            || declarations
                .iter()
                .any(|(_, declared)| declared.0 == *start && declared.1 == *end)
        {
            continue;
        }
        replacements.push(((*start, *end), format!("({name} != 0u)")));
    }
    replacements.sort_by_key(|(range, _)| std::cmp::Reverse(range.0));
    let mut output = source.to_owned();
    for ((start, end), replacement) in replacements {
        output.replace_range(start..end, &replacement);
    }
    output
}

// Naga's desktop GLSL frontend rejects precision qualifiers on function parameters such
// as Three.js's `in highp float`. This runtime evaluates both CPU and GPU arithmetic as
// f32, so qualifiers on declarations do not change execution. Keep the standalone
// `precision highp float;` statements required by GLSL ES; remove only use-site tokens.
fn strip_precision_qualifiers(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0_usize;
    let mut preserve_next_qualifier = false;
    while cursor < bytes.len() {
        let byte = bytes[cursor];
        if byte.is_ascii_alphabetic() || byte == b'_' {
            let start = cursor;
            cursor += 1;
            while cursor < bytes.len()
                && (bytes[cursor].is_ascii_alphanumeric() || bytes[cursor] == b'_')
            {
                cursor += 1;
            }
            let word = &source[start..cursor];
            let qualifier = matches!(word, "highp" | "mediump" | "lowp");
            if !qualifier || preserve_next_qualifier {
                output.push_str(word);
            } else {
                while cursor < bytes.len() && matches!(bytes[cursor], b' ' | b'\t') {
                    cursor += 1;
                }
            }
            preserve_next_qualifier = word == "precision";
            continue;
        }
        let character = source[cursor..]
            .chars()
            .next()
            .expect("cursor is within UTF-8 source");
        output.push(character);
        cursor += character.len_utf8();
        if !character.is_whitespace() {
            preserve_next_qualifier = false;
        }
    }
    output
}

fn rewrite_samplers(source: &str) -> String {
    let mut samplers = Vec::new();
    let mut declarations = Vec::with_capacity(source.lines().count());
    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("uniform ") && trimmed.contains("sampler2D") {
            let tokens = trimmed.split_whitespace().collect::<Vec<_>>();
            if let Some(position) = tokens.iter().position(|token| *token == "sampler2D")
                && let Some(name) = tokens.get(position + 1)
            {
                let name = name.trim_end_matches(';');
                if !name.is_empty()
                    && name
                        .chars()
                        .all(|character| character.is_alphanumeric() || character == '_')
                {
                    samplers.push(name.to_owned());
                    declarations.push(format!(
                        "uniform texture2D {name}; uniform sampler {name}__rw_sampler;"
                    ));
                    continue;
                }
            }
        }
        declarations.push(line.to_owned());
    }
    let mut translated = declarations.join("\n");
    for sampler in samplers {
        translated = rewrite_texture2d_calls(&translated, &sampler);
    }
    translated
}

fn rewrite_texture2d_calls(source: &str, sampler: &str) -> String {
    let mut output = String::with_capacity(source.len() + 32);
    let mut cursor = 0_usize;
    for (index, _) in source.match_indices("texture2D") {
        if index < cursor {
            continue;
        }
        let bytes = source.as_bytes();
        let mut probe = index + "texture2D".len();
        while bytes.get(probe).is_some_and(u8::is_ascii_whitespace) {
            probe += 1;
        }
        if bytes.get(probe) != Some(&b'(') {
            continue;
        }
        probe += 1;
        while bytes.get(probe).is_some_and(u8::is_ascii_whitespace) {
            probe += 1;
        }
        let name_start = probe;
        while bytes
            .get(probe)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        {
            probe += 1;
        }
        if &source[name_start..probe] == sampler {
            output.push_str(&source[cursor..index]);
            let _ = write!(
                output,
                "texture(sampler2D({sampler}, {sampler}__rw_sampler)"
            );
            cursor = probe;
        }
    }
    output.push_str(&source[cursor..]);
    output
}

fn add_uniform_bindings(source: &str) -> String {
    let mut output = String::with_capacity(source.len() + 512);
    let mut cursor = 0_usize;
    let mut binding = 0_u32;
    for (index, _) in source.match_indices("uniform ") {
        let preceded_by_identifier = source[..index]
            .chars()
            .next_back()
            .is_some_and(|character| character.is_alphanumeric() || character == '_');
        let line_start = source[..index].rfind('\n').map_or(0, |newline| newline + 1);
        let line_prefix = source[line_start..index].trim_end();
        let declaration_boundary = line_prefix.is_empty()
            || line_prefix.ends_with(';')
            || line_prefix.ends_with('{')
            || line_prefix.ends_with('}');
        if preceded_by_identifier
            || !declaration_boundary
            || line_prefix.contains("layout(binding")
            || line_prefix.trim_start().starts_with('#')
        {
            continue;
        }
        output.push_str(&source[cursor..index]);
        let _ = write!(output, "layout(binding = {binding}) ");
        cursor = index;
        binding = binding.saturating_add(1);
    }
    output.push_str(&source[cursor..]);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifts_es100_io_and_gl_frag_color() {
        let source = "precision mediump float; varying vec2 vUv; uniform vec4 tint; void main(){ gl_FragColor = tint; }";
        let result = legacy_glsl_to_vulkan(ShaderStage::Fragment, source);
        assert!(result.starts_with("#version 450 core\nout vec4 __rw_fragColor;"));
        assert!(result.contains("in vec2 vUv;"));
        assert!(result.contains("layout(binding = 0) uniform vec4 tint;"));
        assert!(result.contains("__rw_fragColor = tint;"));
    }

    #[test]
    fn splits_combined_sampler_and_rewrites_texture_calls() {
        let source = "precision mediump float;\nuniform sampler2D map;\nvarying vec2 vUv;\nvoid main(){ gl_FragColor = texture2D( map, vUv ); }";
        let result = legacy_glsl_to_vulkan(ShaderStage::Fragment, source);
        assert!(result.contains("layout(binding = 0) uniform texture2D map; layout(binding = 1) uniform sampler map__rw_sampler;"));
        assert!(result.contains("texture(sampler2D(map, map__rw_sampler), vUv )"));
    }

    #[test]
    fn strips_parameter_precision_but_preserves_precision_statements() {
        let source = "precision highp float; vec2 pack(in highp float v){ return vec2(v); } float f(const in mediump vec2 v){ lowp float x = v.x; return x; }";
        let result = legacy_glsl_to_vulkan(ShaderStage::Fragment, source);
        assert!(result.contains("precision highp float;"));
        assert!(result.contains("vec2 pack(in float v)"));
        assert!(result.contains("float f(const vec2 v)"));
        assert!(result.contains("float x = v.x;"));
        assert!(!result.contains("in highp"));
        assert!(!result.contains("mediump vec2 v"));
        assert!(!result.contains("lowp float"));
    }

    #[test]
    fn lowers_boolean_uniform_declarations_and_uses() {
        let source = "precision highp float; uniform bool enabled; uniform bool inverted; void main(){ if (enabled && !inverted) gl_FragColor = vec4(1.0); }";
        let result = legacy_glsl_to_vulkan(ShaderStage::Fragment, source);
        assert!(result.contains("uniform uint enabled;"));
        assert!(result.contains("uniform uint inverted;"));
        assert!(result.contains("if ((enabled != 0u) && !(inverted != 0u))"));
        assert!(!result.contains("uniform bool"));
    }

    #[test]
    fn negates_d_fdy_calls_for_gl_window_y_direction() {
        let source = "void main(){ float a = dFdy(uv); float b = dFdy (uv); float c = -dFdy(uv); // dFdy(comment)\n }";
        let result = legacy_glsl_to_vulkan(ShaderStage::Fragment, source);
        assert!(result.contains("= -dFdy(uv)"));
        assert!(result.contains("= -dFdy (uv)"));
        assert!(result.contains("= - -dFdy(uv)"));
        assert!(result.contains("// dFdy(comment)"));
    }
}
