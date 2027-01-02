use std::collections::HashSet;
use std::fmt::Write as _;

use crate::ShaderStage;

/// Lifts the WebGL GLSL ES 1.00 surface syntax used by Three.js into the dialect accepted
/// by Naga's modern GLSL frontend. Preprocessor conditionals are deliberately left intact
/// for Naga to evaluate against the caller's `#define`s.
pub(crate) fn legacy_glsl_to_vulkan(stage: ShaderStage, source: &str) -> String {
    let trimmed = source.trim_start();
    let (modern_es, body) = trimmed
        .strip_prefix("#version 300 es")
        .map_or((false, source), |body| (true, body));
    let mut translated = format!("#version 450 core\n{body}")
        // Naga's GLSL parser does not accept the redundant `in` direction on const
        // parameters emitted by Three.js; `const` alone has identical value semantics.
        .replace("const in ", "const ")
        .replace("gl_FragDepthEXT", "gl_FragDepth");
    if !modern_es {
        translated = translated.replace("attribute ", "in ");
    }
    if modern_es {
        // Desktop GLSL has no default-precision statements, and Naga rejects
        // ES sampler precision declarations such as `precision highp sampler2D;`.
        // RenderWeave uses f32 arithmetic for every stage, so they are redundant.
        translated = translated
            .lines()
            .filter(|line| {
                let line = line.trim_start();
                !line.starts_with("precision ")
                    && !line.starts_with("#define attribute ")
                    && !line.starts_with("#define varying ")
                    && !line.starts_with("#define gl_FragColor ")
                    && !line.starts_with("#define gl_FragDepth ")
                    && !line.starts_with("#define texture2D ")
                    && !line.starts_with("#define textureCube ")
                    && !line.starts_with("#define texture2DProj ")
                    && !line.starts_with("#define texture2DLodEXT ")
                    && !line.starts_with("#define texture2DProjLodEXT ")
                    && !line.starts_with("#define textureCubeLodEXT ")
                    && !line.starts_with("#define texture2DGradEXT ")
                    && !line.starts_with("#define texture2DProjGradEXT ")
                    && !line.starts_with("#define textureCubeGradEXT ")
            })
            .collect::<Vec<_>>()
            .join("\n");
        translated = translated.replace("attribute ", "in ");
        translated = match stage {
            ShaderStage::Vertex => translated.replace("varying ", "out "),
            ShaderStage::Fragment => translated
                .replace("varying ", "in ")
                .replace("gl_FragColor", "pc_fragColor"),
        };
    }
    translated = strip_precision_qualifiers(&translated);
    translated = lower_boolean_uniforms(&translated);
    translated = negate_d_fdy_calls(&translated);
    if !modern_es {
        translated = match stage {
            ShaderStage::Vertex => translated.replace("varying ", "out "),
            ShaderStage::Fragment => translated
                .replace("varying ", "in ")
                .replace("gl_FragColor", "__rw_fragColor"),
        };
    }
    if stage == ShaderStage::Fragment && !modern_es {
        translated = translated.replace(
            "#version 450 core\n",
            "#version 450 core\nout vec4 __rw_fragColor;\n",
        );
    }
    if modern_es {
        translated = normalize_texture_call_names(&translated);
    }
    translated = rewrite_samplers(&translated, modern_es);
    if !modern_es {
        translated = normalize_texture_call_names(&translated);
    }
    // Vulkan-style GLSL requires explicit bindings on every global uniform. Binding numbers
    // are local to this module; Program::link joins stages by uniform name and type.
    translated = add_uniform_bindings(&translated);
    lower_modf_calls(&translated)
}

fn normalize_texture_call_names(source: &str) -> String {
    let mut source = source.to_owned();
    for (legacy, modern) in [
        ("texture2DProjLodEXT", "textureProjLod"),
        ("texture2DProjGradEXT", "textureProjGrad"),
        ("textureCubeLodEXT", "textureLod"),
        ("textureCubeGradEXT", "textureGrad"),
        ("texture2DLodEXT", "textureLod"),
        ("texture2DGradEXT", "textureGrad"),
        ("texture2DProj", "textureProj"),
        ("textureCube", "texture"),
        ("texture2D", "texture"),
    ] {
        source = rename_function_calls(&source, legacy, modern);
    }
    source
}

fn rename_function_calls(source: &str, from: &str, to: &str) -> String {
    let bytes = source.as_bytes();
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0_usize;
    while cursor < bytes.len() {
        if !(bytes[cursor].is_ascii_alphabetic() || bytes[cursor] == b'_') {
            let character = source[cursor..]
                .chars()
                .next()
                .expect("cursor is within UTF-8 source");
            output.push(character);
            cursor += character.len_utf8();
            continue;
        }
        let start = cursor;
        cursor += 1;
        while bytes
            .get(cursor)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        {
            cursor += 1;
        }
        let identifier = &source[start..cursor];
        let mut probe = cursor;
        while bytes.get(probe).is_some_and(u8::is_ascii_whitespace) {
            probe += 1;
        }
        if identifier == from && bytes.get(probe) == Some(&b'(') {
            output.push_str(to);
        } else {
            output.push_str(identifier);
        }
    }
    output
}

fn lower_modf_calls(source: &str) -> String {
    let renamed = rename_function_calls(source, "modf", "__rw_modf");
    if renamed == source {
        return renamed;
    }
    let helpers = r#"
float __rw_modf(float value, out float integral) { integral = trunc(value); return value - integral; }
vec2 __rw_modf(vec2 value, out vec2 integral) { integral = trunc(value); return value - integral; }
vec3 __rw_modf(vec3 value, out vec3 integral) { integral = trunc(value); return value - integral; }
vec4 __rw_modf(vec4 value, out vec4 integral) { integral = trunc(value); return value - integral; }
"#;
    renamed.replacen(
        "#version 450 core\n",
        &format!("#version 450 core\n{helpers}"),
        1,
    )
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

struct SamplerRewrite {
    source_name: String,
    bindings: Vec<String>,
}

fn parse_sampler_declaration(line: &str) -> Option<(String, Option<usize>)> {
    let trimmed = line.trim();
    if !trimmed.starts_with("uniform") {
        return None;
    }
    let bytes = trimmed.as_bytes();
    let mut cursor = 0_usize;
    let mut sampler_position = None;
    while cursor < bytes.len() {
        if bytes[cursor].is_ascii_alphabetic() || bytes[cursor] == b'_' {
            let start = cursor;
            cursor += 1;
            while bytes
                .get(cursor)
                .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
            {
                cursor += 1;
            }
            if &trimmed[start..cursor] == "sampler2D" {
                sampler_position = Some(cursor);
                break;
            }
        } else {
            cursor += 1;
        }
    }
    let mut cursor = sampler_position?;
    while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
        cursor += 1;
    }
    let name_start = cursor;
    if !bytes
        .get(cursor)
        .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_')
    {
        return None;
    }
    cursor += 1;
    while bytes
        .get(cursor)
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
    {
        cursor += 1;
    }
    let name = trimmed[name_start..cursor].to_owned();
    while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
        cursor += 1;
    }
    let length = if bytes.get(cursor) == Some(&b'[') {
        cursor += 1;
        while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            cursor += 1;
        }
        let start = cursor;
        while bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
            cursor += 1;
        }
        let length = trimmed[start..cursor].parse::<usize>().ok()?;
        while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            cursor += 1;
        }
        if bytes.get(cursor) != Some(&b']') {
            return None;
        }
        cursor += 1;
        Some(length)
    } else {
        None
    };
    while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
        cursor += 1;
    }
    (bytes.get(cursor) == Some(&b';')).then_some((name, length))
}

fn rewrite_samplers(source: &str, modern_es: bool) -> String {
    let mut samplers = Vec::new();
    let mut declarations = Vec::with_capacity(source.lines().count());
    for line in source.lines() {
        if let Some((name, length)) = parse_sampler_declaration(line) {
            match length {
                None => {
                    samplers.push(SamplerRewrite {
                        source_name: name.clone(),
                        bindings: vec![name.clone()],
                    });
                    declarations.push(format!(
                        "uniform texture2D {name}; uniform sampler {name}__rw_sampler;"
                    ));
                    continue;
                }
                Some(0) => {
                    // Three.js keeps zero-length sampler arrays in inactive #if branches.
                    declarations.push(line.to_owned());
                    continue;
                }
                Some(length) if length <= 8 => {
                    let bindings = (0..length)
                        .map(|index| format!("__rw_sa_{name}_{index}"))
                        .collect::<Vec<_>>();
                    declarations.push(
                        bindings
                            .iter()
                            .map(|binding| {
                                format!(
                                    "uniform texture2D {binding}; uniform sampler {binding}__rw_sampler;"
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(" "),
                    );
                    samplers.push(SamplerRewrite {
                        source_name: name,
                        bindings,
                    });
                    continue;
                }
                Some(_) => {}
            }
        }
        declarations.push(line.to_owned());
    }
    let mut translated = declarations.join("\n");
    let sampler_functions = discover_sampler_functions(&translated);
    let local_samplers = sampler_functions
        .iter()
        .map(|(_, _, parameter)| parameter.clone())
        .collect::<HashSet<_>>();
    translated =
        rewrite_sampler_function_calls(&translated, &sampler_functions, &samplers, &local_samplers);
    translated = rewrite_sampler_parameters(&translated);
    translated = rewrite_texture2d_arguments(&translated, &samplers, &local_samplers);
    if modern_es {
        // GLSL ES 3.00 already calls the modern `texture*` entry points. Naga's
        // desktop frontend still requires combined sampler uniforms to be split,
        // so attach the separately declared sampler state at each call site.
        for function in [
            "texture",
            "textureLod",
            "textureGrad",
            "textureProj",
            "textureProjLod",
            "textureProjGrad",
        ] {
            translated =
                rewrite_texture_arguments(&translated, function, &samplers, &local_samplers);
        }
    }
    translated
}

fn discover_sampler_functions(source: &str) -> Vec<(String, usize, String)> {
    let mut functions = Vec::new();
    for (index, _) in source.match_indices("sampler2D") {
        let bytes = source.as_bytes();
        let previously_nonspace = source[..index]
            .bytes()
            .rev()
            .find(|byte| !byte.is_ascii_whitespace());
        if !matches!(previously_nonspace, Some(b'(' | b',')) {
            continue;
        }
        let Some(open) = source[..index].rfind('(') else {
            continue;
        };
        let before_open = source[..open].trim_end();
        let name_start = before_open
            .rfind(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
            .map_or(0, |position| position + 1);
        let function = &before_open[name_start..];
        if function.is_empty() {
            continue;
        }
        let mut cursor = index + "sampler2D".len();
        while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            cursor += 1;
        }
        let parameter_start = cursor;
        while bytes
            .get(cursor)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        {
            cursor += 1;
        }
        if cursor == parameter_start {
            continue;
        }
        let position = source[open + 1..index]
            .bytes()
            .filter(|byte| *byte == b',')
            .count();
        functions.push((
            function.to_owned(),
            position,
            source[parameter_start..cursor].to_owned(),
        ));
    }
    functions
}

fn sampler_reference_binding(source: &str, samplers: &[SamplerRewrite]) -> Option<(String, usize)> {
    let trimmed_start = source.len() - source.trim_start().len();
    let bytes = source.as_bytes();
    let mut cursor = trimmed_start;
    if !bytes
        .get(cursor)
        .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_')
    {
        return None;
    }
    let name_start = cursor;
    cursor += 1;
    while bytes
        .get(cursor)
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
    {
        cursor += 1;
    }
    let sampler = samplers
        .iter()
        .find(|sampler| sampler.source_name == source[name_start..cursor])?;
    while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
        cursor += 1;
    }
    if bytes.get(cursor) == Some(&b'[') {
        cursor += 1;
        while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            cursor += 1;
        }
        let index_start = cursor;
        while bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
            cursor += 1;
        }
        let index = source[index_start..cursor].parse::<usize>().ok()?;
        while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            cursor += 1;
        }
        if bytes.get(cursor) != Some(&b']') {
            return None;
        }
        cursor += 1;
        Some((sampler.bindings.get(index)?.clone(), cursor))
    } else if sampler.bindings.len() == 1 {
        Some((sampler.bindings[0].clone(), cursor))
    } else {
        None
    }
}

#[allow(clippy::too_many_lines)]
fn rewrite_sampler_function_calls(
    source: &str,
    functions: &[(String, usize, String)],
    samplers: &[SamplerRewrite],
    local_samplers: &HashSet<String>,
) -> String {
    let mut output = String::with_capacity(source.len() + 128);
    let mut copied = 0_usize;
    let bytes = source.as_bytes();
    let mut cursor = 0_usize;
    while cursor < bytes.len() {
        if !(bytes[cursor].is_ascii_alphabetic() || bytes[cursor] == b'_') {
            cursor += 1;
            continue;
        }
        let name_start = cursor;
        cursor += 1;
        while bytes
            .get(cursor)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        {
            cursor += 1;
        }
        let name = &source[name_start..cursor];
        if !functions.iter().any(|(function, _, _)| function == name) {
            continue;
        }
        let mut open = cursor;
        while bytes.get(open).is_some_and(u8::is_ascii_whitespace) {
            open += 1;
        }
        if bytes.get(open) != Some(&b'(') {
            continue;
        }
        let mut depth = 0_i32;
        let mut close = None;
        for (offset, byte) in bytes[open..].iter().enumerate() {
            match byte {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(open + offset);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(close) = close else {
            continue;
        };
        let mut arguments = Vec::new();
        let mut argument_start = open + 1;
        let mut nested = 0_i32;
        for (offset, byte) in bytes[open + 1..close].iter().enumerate() {
            match byte {
                b'(' => nested += 1,
                b')' => nested -= 1,
                b',' if nested == 0 => {
                    arguments.push(source[argument_start..open + 1 + offset].trim().to_owned());
                    argument_start = open + 1 + offset + 1;
                }
                _ => {}
            }
        }
        arguments.push(source[argument_start..close].trim().to_owned());
        let positions = functions
            .iter()
            .filter(|(function, _, _)| function == name)
            .map(|(_, position, _)| *position)
            .collect::<Vec<_>>();
        let mut replacements = Vec::with_capacity(positions.len());
        let mut valid = true;
        for position in positions {
            let Some(argument) = arguments.get(position) else {
                valid = false;
                break;
            };
            let replacement = if let Some((binding, end)) =
                sampler_reference_binding(argument, samplers)
                && argument[end..].trim().is_empty()
            {
                (binding.clone(), format!("{binding}__rw_sampler"))
            } else if argument
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '_')
                && local_samplers.contains(argument)
            {
                (argument.clone(), format!("{argument}__rw_sampler"))
            } else {
                valid = false;
                break;
            };
            replacements.push((position, replacement));
        }
        if !valid {
            continue;
        }
        let mut rewritten = Vec::new();
        for (index, argument) in arguments.into_iter().enumerate() {
            if let Some((_, (texture, sampler))) =
                replacements.iter().find(|(position, _)| *position == index)
            {
                rewritten.push(texture.clone());
                rewritten.push(sampler.clone());
            } else {
                rewritten.push(argument);
            }
        }
        output.push_str(&source[copied..name_start]);
        output.push_str(name);
        output.push('(');
        output.push_str(&rewritten.join(", "));
        output.push(')');
        copied = close + 1;
        cursor = close + 1;
    }
    output.push_str(&source[copied..]);
    output
}

fn rewrite_sampler_parameters(source: &str) -> String {
    let mut output = String::with_capacity(source.len() + 64);
    let mut copied = 0_usize;
    let bytes = source.as_bytes();
    for (index, _) in source.match_indices("sampler2D") {
        if index < copied {
            continue;
        }
        let previous = source[..index]
            .bytes()
            .rev()
            .find(|byte| !byte.is_ascii_whitespace());
        if !matches!(previous, Some(b'(' | b',')) {
            continue;
        }
        let mut cursor = index + "sampler2D".len();
        while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            cursor += 1;
        }
        let name_start = cursor;
        while bytes
            .get(cursor)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        {
            cursor += 1;
        }
        if cursor == name_start {
            continue;
        }
        let name = &source[name_start..cursor];
        output.push_str(&source[copied..index]);
        let _ = write!(output, "texture2D {name}, sampler {name}__rw_sampler");
        copied = cursor;
    }
    output.push_str(&source[copied..]);
    output
}

fn rewrite_texture2d_arguments(
    source: &str,
    samplers: &[SamplerRewrite],
    local_samplers: &HashSet<String>,
) -> String {
    rewrite_texture_arguments(source, "texture2D", samplers, local_samplers)
}

fn rewrite_texture_arguments(
    source: &str,
    function: &str,
    samplers: &[SamplerRewrite],
    local_samplers: &HashSet<String>,
) -> String {
    let mut output = String::with_capacity(source.len() + 64);
    let mut copied = 0_usize;
    let bytes = source.as_bytes();
    for (index, _) in source.match_indices(function) {
        if index < copied {
            continue;
        }
        if index > 0 && (bytes[index - 1].is_ascii_alphanumeric() || bytes[index - 1] == b'_') {
            continue;
        }
        let mut open = index + function.len();
        while bytes.get(open).is_some_and(u8::is_ascii_whitespace) {
            open += 1;
        }
        if bytes.get(open) != Some(&b'(') {
            continue;
        }
        let mut argument_start = open + 1;
        while bytes
            .get(argument_start)
            .is_some_and(u8::is_ascii_whitespace)
        {
            argument_start += 1;
        }
        let argument = &source[argument_start..];
        let (replacement, consumed) = if let Some((binding, end)) =
            sampler_reference_binding(argument, samplers)
            && matches!(
                argument[end..]
                    .bytes()
                    .find(|byte| !byte.is_ascii_whitespace()),
                Some(b',' | b')')
            ) {
            (format!("sampler2D({binding}, {binding}__rw_sampler)"), end)
        } else {
            let mut end = 0_usize;
            while argument
                .as_bytes()
                .get(end)
                .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
            {
                end += 1;
            }
            let name = &argument[..end];
            if local_samplers.contains(name)
                && matches!(
                    argument[end..]
                        .bytes()
                        .find(|byte| !byte.is_ascii_whitespace()),
                    Some(b',' | b')')
                )
            {
                (format!("sampler2D({name}, {name}__rw_sampler)"), end)
            } else {
                continue;
            }
        };
        output.push_str(&source[copied..argument_start]);
        output.push_str(&replacement);
        copied = argument_start + consumed;
    }
    output.push_str(&source[copied..]);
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
        assert!(result.contains("texture( sampler2D(map, map__rw_sampler), vUv )"));
    }

    #[test]
    fn lifts_es300_combined_samplers_at_modern_texture_call_sites() {
        let source = "#version 300 es\nprecision highp float;\nprecision highp sampler2D;\nuniform highp sampler2D envMap;\nin highp vec2 vUv;\nout highp vec4 color;\nvec4 sampleMap(sampler2D map, vec2 uv) { return textureLod(map, uv, 0.0); }\nvoid main(){ color = texture(envMap, vUv) + textureGrad(envMap, vUv, dFdx(vUv), dFdy(vUv)) + sampleMap(envMap, vUv); }";
        let result = legacy_glsl_to_vulkan(ShaderStage::Fragment, source);
        assert_eq!(result.matches("#version").count(), 1);
        assert!(result.starts_with("#version 450 core\n"));
        assert!(!result.contains("precision highp"));
        assert!(result.contains(
            "layout(binding = 0) uniform texture2D envMap; layout(binding = 1) uniform sampler envMap__rw_sampler;"
        ));
        assert!(result.contains("texture(sampler2D(envMap, envMap__rw_sampler), vUv)"));
        assert!(result.contains("textureGrad(sampler2D(envMap, envMap__rw_sampler), vUv"));
        assert!(result.contains("sampleMap(envMap, envMap__rw_sampler, vUv)"));
        assert!(result.contains("textureLod(sampler2D(map, map__rw_sampler), uv, 0.0)"));
    }

    #[test]
    fn normalizes_spaced_legacy_texture_calls_and_lowers_modf() {
        let source = "#version 300 es\nprecision highp float;\nuniform sampler2D envMap;\nin vec2 vUv;\nout vec4 color;\nfloat split(float value, out float integral){ return modf(value, integral); }\nvoid main(){ float integral; float fraction = modf(3.5, integral); color = vec4(fraction, integral, texture2D ( envMap, vUv ).r, 1.0); }";
        let result = legacy_glsl_to_vulkan(ShaderStage::Fragment, source);
        assert!(result.contains("texture ( sampler2D(envMap, envMap__rw_sampler), vUv )"));
        assert!(result.contains("float __rw_modf(float value, out float integral)"));
        assert!(result.contains("return __rw_modf(value, integral);"));
        assert!(result.contains("float fraction = __rw_modf(3.5, integral);"));
        assert!(!result.contains("texture2D ("));
        assert!(!result.contains("= modf("));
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

    #[test]
    fn lowers_constant_sampler_arrays_and_all_references() {
        let source = "uniform sampler2D layers[2];\nfloat sampleLayer(sampler2D map, vec2 uv) { return texture2D(map, uv).r; }\nvoid main(){ float a = texture2D(layers[0], vUv).r; float b = sampleLayer(layers[ 1 ], vUv);}";
        let result = legacy_glsl_to_vulkan(ShaderStage::Fragment, source);
        assert!(result.contains("uniform texture2D __rw_sa_layers_0;"));
        assert!(result.contains("uniform texture2D __rw_sa_layers_1;"));
        assert!(
            result.contains(
                "texture(sampler2D(__rw_sa_layers_0, __rw_sa_layers_0__rw_sampler), vUv)"
            )
        );
        assert!(
            result.contains("sampleLayer(__rw_sa_layers_1, __rw_sa_layers_1__rw_sampler, vUv)")
        );
        assert!(result.contains("texture2D map, sampler map__rw_sampler, vec2 uv"));
        assert!(!result.contains("layers["));
    }
}
