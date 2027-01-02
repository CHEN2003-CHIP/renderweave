#![allow(missing_docs)]

use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

use renderweave_agent::{NodePatch, apply_patch, apply_patches};
use renderweave_encode::{EncodeOptions, Preset, encode_scene};
use renderweave_html::{ImportOptions, import_html, parse_color};
use renderweave_ir::Scene;
use renderweave_web::{
    ScriptedWebDocument, WebRenderOptions, WebVideoRequest, encode_scripted_web,
};
use serde_json::{Value, json};

fn main() -> io::Result<()> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    if let Some(position) = arguments.iter().position(|argument| argument == "--root") {
        let root = arguments
            .get(position + 1)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "--root requires a path"))?;
        let canonical = fs::canonicalize(root)?;
        let _ = WORKSPACE_ROOT.set(canonical);
    }
    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(error) => {
                writeln!(
                    stdout,
                    "{}",
                    error_response(&Value::Null, -32700, error.to_string())
                )?;
                stdout.flush()?;
                continue;
            }
        };
        if let Some(response) = handle(&request) {
            writeln!(
                stdout,
                "{}",
                serde_json::to_string(&response).expect("JSON serializes")
            )?;
            stdout.flush()?;
        }
    }
    Ok(())
}

static WORKSPACE_ROOT: OnceLock<PathBuf> = OnceLock::new();

fn checked_input(path: &str) -> Result<PathBuf, String> {
    let canonical =
        fs::canonicalize(path).map_err(|error| format!("cannot resolve {path}: {error}"))?;
    if let Some(root) = WORKSPACE_ROOT.get()
        && !canonical.starts_with(root)
    {
        return Err(format!(
            "{path} is outside MCP workspace root {}",
            root.display()
        ));
    }
    Ok(canonical)
}

fn checked_output(path: &str) -> Result<PathBuf, String> {
    let candidate = Path::new(path);
    let resolved = if candidate.exists() {
        fs::canonicalize(candidate).map_err(|error| format!("cannot resolve {path}: {error}"))?
    } else {
        let parent = candidate
            .parent()
            .filter(|value| !value.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let parent = fs::canonicalize(parent)
            .map_err(|error| format!("cannot resolve output directory for {path}: {error}"))?;
        parent.join(
            candidate
                .file_name()
                .ok_or_else(|| format!("output has no file name: {path}"))?,
        )
    };
    if let Some(root) = WORKSPACE_ROOT.get()
        && !resolved.starts_with(root)
    {
        return Err(format!(
            "{path} is outside MCP workspace root {}",
            root.display()
        ));
    }
    Ok(resolved)
}

fn handle(request: &Value) -> Option<Value> {
    let id = request.get("id").cloned();
    let method = request
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
    let is_initialize = method == "initialize";
    let result: Result<Value, (i64, String)> = match method {
        "notifications/initialized" => return None,
        "initialize" | "ping" => Ok(json!({})),
        "tools/list" => Ok(tools_list()),
        "tools/call" => Ok(call_tool(&params)),
        _ => Err((-32601, format!("method not found: {method}"))),
    };
    let id = id?;
    Some(match result {
        Ok(_) if is_initialize => json!({
            "jsonrpc":"2.0","id":id,"result":{
                "protocolVersion":"2024-11-05",
                "capabilities":{"tools":{"listChanged":false}},
                "serverInfo":{"name":"renderweave","version":env!("CARGO_PKG_VERSION")}
            }
        }),
        Ok(value) => json!({"jsonrpc":"2.0","id":id,"result":value}),
        Err((code, message)) => error_response(&id, code, message),
    })
}

fn tools_list() -> Value {
    json!({
        "tools":[
            {
                "name":"inspect_scene",
                "description":"Validate a RenderWeave scene and return revision, program shape, capabilities and estimated raw bytes.",
                "inputSchema":{"type":"object","properties":{"scene_path":{"type":"string"}},"required":["scene_path"],"additionalProperties":false}
            },
            {
                "name":"patch_scene",
                "description":"Atomically change paint, geometry or animation tracks of one stable node ID, write the next scene, and return compact revision and dirty-frame evidence.",
                "inputSchema":{"type":"object","properties":{"scene_path":{"type":"string"},"output_path":{"type":"string"},"patch":{"type":"object","properties":{"id":{"type":"string"},"fill":{"type":"array","items":{"type":"integer","minimum":0,"maximum":255},"minItems":4,"maxItems":4},"opacity":{"type":"number","minimum":0,"maximum":1},"x":{"type":"number"},"y":{"type":"number"},"width":{"type":"number","minimum":0},"height":{"type":"number","minimum":0},"translate":{"type":"object"},"opacity_track":{"type":"object"},"text":{"type":"object"},"clear_text":{"type":"boolean"},"clear_translate":{"type":"boolean"},"clear_opacity_track":{"type":"boolean"}},"required":["id"],"additionalProperties":false}},"required":["scene_path","output_path","patch"],"additionalProperties":false}
            },
            {
                "name":"patch_nodes",
                "description":"Apply an atomic array of node patches. Any invalid patch discards the whole transaction.",
                "inputSchema":{"type":"object","properties":{"scene_path":{"type":"string"},"output_path":{"type":"string"},"patches":{"type":"array","items":{"type":"object"},"minItems":1}},"required":["scene_path","output_path","patches"],"additionalProperties":false}
            },
            {
                "name":"render_scene",
                "description":"Stream a validated scene into FFmpeg and publish an H.264 MP4. Returns frames, bytes and elapsed milliseconds.",
                "inputSchema":{"type":"object","properties":{"scene_path":{"type":"string"},"output_path":{"type":"string"},"ffmpeg":{"type":"string"},"preset":{"type":"string"},"crf":{"type":"integer","minimum":0,"maximum":51},"audio":{"type":"string"}},"required":["scene_path","output_path"],"additionalProperties":false}
            },
            {
                "name":"render_preview",
                "description":"Render one scheduled frame with the deterministic Rust rasterizer and write a PNG preview. Returns frame, dimensions, revision, bytes and elapsed milliseconds.",
                "inputSchema":{"type":"object","properties":{"scene_path":{"type":"string"},"output_path":{"type":"string"},"frame":{"type":"integer","minimum":0}},"required":["scene_path","output_path"],"additionalProperties":false}
            },
            {
                "name":"render_html",
                "description":"Compile supported HTML/CSS in memory and encode directly to H.264 MP4 without an intermediate scene file.",
                "inputSchema":{"type":"object","properties":{"input_path":{"type":"string"},"output_path":{"type":"string"},"width":{"type":"integer"},"height":{"type":"integer"},"fps":{"type":"integer"},"duration_us":{"type":"integer"},"background":{"type":"string"},"ffmpeg":{"type":"string"},"preset":{"type":"string"},"crf":{"type":"integer","minimum":0,"maximum":51},"audio":{"type":"string"}},"required":["input_path","output_path"],"additionalProperties":false}
            },
            {
                "name":"render_web_preview",
                "description":"Render one scripted Web/Three.js page at an explicit time to PNG using the Rust Web Runtime. Returns dimensions, time, bytes, elapsed milliseconds and a pixel hash.",
                "inputSchema":{"type":"object","properties":{"input_path":{"type":"string"},"output_path":{"type":"string"},"width":{"type":"integer","minimum":1},"height":{"type":"integer","minimum":1},"time":{"type":"number","minimum":0}},"required":["input_path","output_path"],"additionalProperties":false}
            },
            {
                "name":"render_web",
                "description":"Render a scripted Web/Three.js page to H.264 MP4. The page may expose __rw_set_time(seconds) to advance JavaScript state; CSS time is always sampled explicitly.",
                "inputSchema":{"type":"object","properties":{"input_path":{"type":"string"},"output_path":{"type":"string"},"width":{"type":"integer","minimum":2},"height":{"type":"integer","minimum":2},"fps":{"type":"integer","minimum":1},"frames":{"type":"integer","minimum":1},"workers":{"type":"integer","minimum":1},"ffmpeg":{"type":"string"},"preset":{"type":"string"},"crf":{"type":"integer","minimum":0,"maximum":51},"audio":{"type":"string"},"cache_dir":{"type":"string"},"chunk_frames":{"type":"integer","minimum":1}},"required":["input_path","output_path"],"additionalProperties":false}
            }
        ]
    })
}

fn call_tool(params: &Value) -> Value {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let result = match name {
        "inspect_scene" => inspect_scene(&arguments),
        "patch_scene" => patch_scene(&arguments),
        "patch_nodes" => patch_nodes(&arguments),
        "render_scene" => render_scene(&arguments),
        "render_preview" => render_preview(&arguments),
        "render_html" => render_html(&arguments),
        "render_web_preview" => render_web_preview(&arguments),
        "render_web" => render_web(&arguments),
        other => Err(format!("unknown tool: {other}")),
    };
    match result {
        Ok(text) => json!({"content":[{"type":"text","text":text}],"isError":false}),
        Err(error) => json!({"content":[{"type":"text","text":error}],"isError":true}),
    }
}

fn inspect_scene(arguments: &Value) -> Result<String, String> {
    let scene_path = required_string(arguments, "scene_path")?;
    let scene = load_scene(scene_path)?;
    let revision = scene.revision_id().map_err(|error| error.to_string())?;
    let mut capabilities = vec!["solid_fills"];
    if scene.nodes.iter().any(|node| node.translate.is_some()) {
        capabilities.push("translation_animations");
    }
    if scene.nodes.iter().any(|node| node.opacity_track.is_some()) {
        capabilities.push("opacity_animations");
    }
    Ok(json!({"schema_version":scene.schema_version,"revision":revision,"width":scene.canvas.width,"height":scene.canvas.height,"frame_count":scene.frame_count(),"node_count":scene.nodes.len(),"capabilities":capabilities}).to_string())
}

fn patch_scene(arguments: &Value) -> Result<String, String> {
    let scene_path = required_string(arguments, "scene_path")?;
    let output_path = required_string(arguments, "output_path")?;
    let scene = load_scene(scene_path)?;
    let patch_value = arguments
        .get("patch")
        .cloned()
        .ok_or_else(|| "missing patch".to_owned())?;
    let patch: NodePatch =
        serde_json::from_value(patch_value).map_err(|error| format!("invalid patch: {error}"))?;
    let receipt = apply_patch(&scene, &patch).map_err(|error| error.to_string())?;
    let next = serde_json::to_string_pretty(&receipt.scene).map_err(|error| error.to_string())?;
    let output = checked_output(output_path)?;
    fs::write(&output, format!("{next}\n"))
        .map_err(|error| format!("cannot write {}: {error}", output.display()))?;
    serde_json::to_string(&receipt).map_err(|error| error.to_string())
}

fn patch_nodes(arguments: &Value) -> Result<String, String> {
    let scene_path = required_string(arguments, "scene_path")?;
    let output_path = required_string(arguments, "output_path")?;
    let scene = load_scene(scene_path)?;
    let patches_value = arguments
        .get("patches")
        .cloned()
        .ok_or_else(|| "missing patches".to_owned())?;
    let patches: Vec<NodePatch> = serde_json::from_value(patches_value)
        .map_err(|error| format!("invalid patches: {error}"))?;
    let receipt = apply_patches(&scene, &patches).map_err(|error| error.to_string())?;
    let next = serde_json::to_string_pretty(&receipt.scene).map_err(|error| error.to_string())?;
    let output = checked_output(output_path)?;
    fs::write(&output, format!("{next}\n"))
        .map_err(|error| format!("cannot write {}: {error}", output.display()))?;
    serde_json::to_string(&receipt).map_err(|error| error.to_string())
}

fn render_preview(arguments: &Value) -> Result<String, String> {
    let scene = load_scene(required_string(arguments, "scene_path")?)?;
    let output = checked_output(required_string(arguments, "output_path")?)?;
    let frame = arguments.get("frame").and_then(Value::as_u64).unwrap_or(0);
    let frame_u32 = u32::try_from(frame).map_err(|_| "frame is too large".to_owned())?;
    if frame_u32 >= scene.frame_count() {
        return Err(format!(
            "frame {frame_u32} is outside 0..{}",
            scene.frame_count()
        ));
    }
    let revision = scene.revision_id().map_err(|error| error.to_string())?;
    let started = Instant::now();
    let rendered =
        renderweave_render::render_frame(&scene, frame_u32).map_err(|error| error.to_string())?;
    image::save_buffer_with_format(
        &output,
        rendered.pixels(),
        rendered.width(),
        rendered.height(),
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .map_err(|error| format!("cannot write {}: {error}", output.display()))?;
    let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let bytes = fs::metadata(&output)
        .map_err(|error| format!("cannot inspect {}: {error}", output.display()))?
        .len();
    Ok(json!({
        "frame":frame_u32,"frames":scene.frame_count(),"width":rendered.width(),
        "height":rendered.height(),"revision":revision,"bytes":bytes,"elapsed_ms":elapsed_ms
    })
    .to_string())
}

fn render_web_preview(arguments: &Value) -> Result<String, String> {
    let input = checked_input(required_string(arguments, "input_path")?)?;
    let output = checked_output(required_string(arguments, "output_path")?)?;
    let width = u32::try_from(
        arguments
            .get("width")
            .and_then(Value::as_u64)
            .unwrap_or(1280),
    )
    .map_err(|_| "width is too large".to_owned())?;
    let height = u32::try_from(
        arguments
            .get("height")
            .and_then(Value::as_u64)
            .unwrap_or(720),
    )
    .map_err(|_| "height is too large".to_owned())?;
    let time = arguments.get("time").and_then(Value::as_f64).unwrap_or(0.0);
    let source = fs::read_to_string(&input)
        .map_err(|error| format!("cannot read {}: {error}", input.display()))?;
    let started = Instant::now();
    let mut document = ScriptedWebDocument::new_with_base_dir(
        &source,
        WebRenderOptions { width, height },
        input.parent(),
    )
    .map_err(|error| error.to_string())?;
    let frame = document
        .sample_at_time(time)
        .map_err(|error| error.to_string())?;
    image::save_buffer_with_format(
        &output,
        frame.pixels(),
        frame.width(),
        frame.height(),
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .map_err(|error| format!("cannot write {}: {error}", output.display()))?;
    let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let bytes = fs::metadata(&output)
        .map_err(|error| format!("cannot inspect {}: {error}", output.display()))?
        .len();
    let adapter_diagnostics = document.diagnostic_summary();
    let mut receipt = json!({
        "width":frame.width(),"height":frame.height(),"time":time,
        "bytes":bytes,"elapsed_ms":elapsed_ms,
        "pixel_hash_fnv64":format!("{:016x}",frame_hash(&frame))
    });
    if adapter_diagnostics.total_events > 0
        || adapter_diagnostics.webgl_adapter.attempted_glsl_draws > 0
    {
        receipt["diagnostics"] = json!(document.diagnostics());
        receipt["adapter_diagnostics"] = json!(adapter_diagnostics);
    }
    Ok(receipt.to_string())
}

fn frame_hash(frame: &renderweave_web::WebFrame) -> u64 {
    frame
        .pixels()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
        })
}

fn render_web(arguments: &Value) -> Result<String, String> {
    let input = checked_input(required_string(arguments, "input_path")?)?;
    let output = checked_output(required_string(arguments, "output_path")?)?;
    let width = u32::try_from(
        arguments
            .get("width")
            .and_then(Value::as_u64)
            .unwrap_or(1280),
    )
    .map_err(|_| "width is too large".to_owned())?;
    let height = u32::try_from(
        arguments
            .get("height")
            .and_then(Value::as_u64)
            .unwrap_or(720),
    )
    .map_err(|_| "height is too large".to_owned())?;
    let fps = u32::try_from(arguments.get("fps").and_then(Value::as_u64).unwrap_or(30))
        .map_err(|_| "fps is too large".to_owned())?;
    let frames = u32::try_from(
        arguments
            .get("frames")
            .and_then(Value::as_u64)
            .unwrap_or(30),
    )
    .map_err(|_| "frames is too large".to_owned())?;
    let workers = u32::try_from(
        arguments
            .get("workers")
            .and_then(Value::as_u64)
            .unwrap_or(1),
    )
    .map_err(|_| "workers is too large".to_owned())?;
    let ffmpeg = arguments
        .get("ffmpeg")
        .and_then(Value::as_str)
        .unwrap_or("ffmpeg");
    let preset = encode_preset(arguments)?;
    let crf = u8::try_from(arguments.get("crf").and_then(Value::as_u64).unwrap_or(18))
        .map_err(|_| "CRF must be within 0..=51".to_owned())?;
    let audio = arguments
        .get("audio")
        .and_then(Value::as_str)
        .map(checked_input)
        .transpose()?;
    let cache_dir = arguments
        .get("cache_dir")
        .and_then(Value::as_str)
        .map(checked_output)
        .transpose()?;
    let chunk_frames = arguments
        .get("chunk_frames")
        .and_then(Value::as_u64)
        .map(u32::try_from)
        .transpose()
        .map_err(|_| "chunk_frames is too large".to_owned())?;
    let source = fs::read_to_string(&input)
        .map_err(|error| format!("cannot read {}: {error}", input.display()))?;
    let started = Instant::now();
    let report = encode_scripted_web(
        WebVideoRequest {
            source: &source,
            width,
            height,
            fps,
            frames,
            workers,
            cache_dir: cache_dir.as_deref(),
            base_dir: input.parent(),
            chunk_frames,
            progress_file: None,
            cancel_file: None,
        },
        &output,
        &EncodeOptions {
            ffmpeg: ffmpeg.into(),
            preset,
            crf,
            audio,
        },
    )
    .map_err(|error| error.to_string())?;
    let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let adapter_diagnostics = report.diagnostic_summary();
    let mut receipt = json!({
        "frames":report.encode.frames,"width":width,"height":height,"fps":fps,"workers":workers,
        "bytes":report.encode.bytes,"elapsed_ms":elapsed_ms,
        "cache_hits":report.cache_hits,"cache_misses":report.cache_misses,
        "artifact_cache_hit":report.artifact_cache_hit,
        "segments_reused":report.segments_reused,"segments_created":report.segments_created
    });
    if adapter_diagnostics.total_events > 0
        || adapter_diagnostics.webgl_adapter.attempted_glsl_draws > 0
    {
        receipt["diagnostics"] = json!(report.diagnostic_messages());
        receipt["adapter_diagnostics"] = json!(adapter_diagnostics);
    }
    Ok(receipt.to_string())
}

fn encode_preset(arguments: &Value) -> Result<Preset, String> {
    match arguments
        .get("preset")
        .and_then(Value::as_str)
        .unwrap_or("medium")
    {
        "ultrafast" => Ok(Preset::UltraFast),
        "superfast" => Ok(Preset::SuperFast),
        "veryfast" => Ok(Preset::VeryFast),
        "faster" => Ok(Preset::Faster),
        "fast" => Ok(Preset::Fast),
        "medium" => Ok(Preset::Medium),
        "slow" => Ok(Preset::Slow),
        "slower" => Ok(Preset::Slower),
        "veryslow" => Ok(Preset::VerySlow),
        other => Err(format!("unknown preset: {other}")),
    }
}

fn render_scene(arguments: &Value) -> Result<String, String> {
    let scene_path = required_string(arguments, "scene_path")?;
    let output_path = required_string(arguments, "output_path")?;
    let scene = load_scene(scene_path)?;
    let ffmpeg = arguments
        .get("ffmpeg")
        .and_then(Value::as_str)
        .unwrap_or("ffmpeg");
    let preset = encode_preset(arguments)?;
    let crf = arguments.get("crf").and_then(Value::as_u64).unwrap_or(18);
    let crf = u8::try_from(crf).map_err(|_| "CRF must be within 0..=51".to_owned())?;
    let audio = arguments
        .get("audio")
        .and_then(Value::as_str)
        .map(checked_input)
        .transpose()?;
    let report = encode_scene(
        &scene,
        &checked_output(output_path)?,
        &EncodeOptions {
            ffmpeg: ffmpeg.into(),
            preset,
            crf,
            audio,
        },
    )
    .map_err(|error| error.to_string())?;
    Ok(
        json!({"frames":report.frames,"bytes":report.bytes,"elapsed_ms":report.elapsed_ms})
            .to_string(),
    )
}

fn render_html(arguments: &Value) -> Result<String, String> {
    let input = checked_input(required_string(arguments, "input_path")?)?;
    let output = checked_output(required_string(arguments, "output_path")?)?;
    let source = fs::read_to_string(&input)
        .map_err(|error| format!("cannot read {}: {error}", input.display()))?;
    let width = arguments
        .get("width")
        .and_then(Value::as_u64)
        .unwrap_or(1920);
    let height = arguments
        .get("height")
        .and_then(Value::as_u64)
        .unwrap_or(1080);
    let fps = arguments.get("fps").and_then(Value::as_u64).unwrap_or(30);
    let duration_us = arguments
        .get("duration_us")
        .and_then(Value::as_u64)
        .unwrap_or(5_000_000);
    let background = parse_color(
        arguments
            .get("background")
            .and_then(Value::as_str)
            .unwrap_or("#080c18"),
    )
    .map_err(|error| format!("invalid background: {error}"))?;
    let scene = import_html(
        &source,
        &ImportOptions {
            width: u32::try_from(width).map_err(|_| "width is too large".to_owned())?,
            height: u32::try_from(height).map_err(|_| "height is too large".to_owned())?,
            background,
            fps_numerator: u32::try_from(fps).map_err(|_| "fps is too large".to_owned())?,
            fps_denominator: 1,
            duration_us,
        },
    )
    .map_err(|error| error.to_string())?;
    let preset = match arguments
        .get("preset")
        .and_then(Value::as_str)
        .unwrap_or("medium")
    {
        "ultrafast" => Preset::UltraFast,
        "superfast" => Preset::SuperFast,
        "veryfast" => Preset::VeryFast,
        "faster" => Preset::Faster,
        "fast" => Preset::Fast,
        "medium" => Preset::Medium,
        "slow" => Preset::Slow,
        "slower" => Preset::Slower,
        "veryslow" => Preset::VerySlow,
        other => return Err(format!("unknown preset: {other}")),
    };
    let crf = u8::try_from(arguments.get("crf").and_then(Value::as_u64).unwrap_or(18))
        .map_err(|_| "CRF must be within 0..=51".to_owned())?;
    let ffmpeg = arguments
        .get("ffmpeg")
        .and_then(Value::as_str)
        .unwrap_or("ffmpeg");
    let audio = arguments
        .get("audio")
        .and_then(Value::as_str)
        .map(checked_input)
        .transpose()?;
    let report = encode_scene(
        &scene,
        &output,
        &EncodeOptions {
            ffmpeg: ffmpeg.into(),
            preset,
            crf,
            audio,
        },
    )
    .map_err(|error| error.to_string())?;
    Ok(
        json!({"frames":report.frames,"bytes":report.bytes,"elapsed_ms":report.elapsed_ms})
            .to_string(),
    )
}

fn load_scene(path: &str) -> Result<Scene, String> {
    let path = checked_input(path)?;
    let source = fs::read_to_string(&path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let scene: Scene = serde_json::from_str(&source)
        .map_err(|error| format!("cannot parse {}: {error}", path.display()))?;
    scene.validate().map_err(|error| error.to_string())?;
    Ok(scene)
}

fn required_string<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing or invalid {key}"))
}

fn error_response(id: &Value, code: i64, message: impl Into<String>) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message.into()}})
}
