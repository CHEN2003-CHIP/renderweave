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
        .replace("texture2D(", "texture(")
        .replace("textureCube(", "texture(")
        .replace("gl_FragDepthEXT", "gl_FragDepth");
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
    // Vulkan-style GLSL requires explicit bindings on every global uniform. Binding numbers
    // are local to this module; Program::link joins stages by uniform name and type.
    add_uniform_bindings(&translated)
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
}
