//! Measures pipeline reuse across fresh documents constructed in one process.

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::time::Instant;

use renderweave_glsl::gpu::gpu_pipeline_cache_stats;
use renderweave_web::{ScriptedWebDocument, WebFrame, WebRenderOptions};

const VALIDATE_INITIALIZATION: &str = r"
const allowed = [
  'THREE.WebGLRenderer: WebGL 1 support was deprecated in r153 and will be removed in r163.',
  'THREE.WebGLRenderer: EXT_blend_minmax extension not supported.',
  'THREE.WebGLRenderer: OES_vertex_array_object extension not supported.'
];
const unexpected = __rw_console_messages.filter(message => !allowed.includes(message));
if (unexpected.length) throw new Error(unexpected.join(' | '));
if (typeof __rw_set_time !== 'function') throw new Error('Three repeat benchmark did not initialize');
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = env::args().collect();
    if arguments.len() != 6 {
        return Err("usage: rw-web-three-repeat-bench <three.module.js> <fixture.js> <width> <height> <documents>".into());
    }
    let module = fs::canonicalize(&arguments[1])?
        .to_string_lossy()
        .replace('\\', "/");
    let fixture = fs::read_to_string(&arguments[2])?;
    let width: u32 = arguments[3].parse()?;
    let height: u32 = arguments[4].parse()?;
    let documents: u32 = arguments[5].parse()?;
    if width == 0 || height == 0 || documents == 0 {
        return Err("dimensions and document count must be positive".into());
    }
    let html = format!(
        r#"<!doctype html><html><head><style>
        html, body {{ margin: 0; width: 100%; height: 100%; overflow: hidden; background: #08121c; }}
        canvas {{ display: block; width: 100%; height: 100%; }}
        </style></head><body><canvas id="stage"></canvas><script>{fixture}</script>
        <script type="module">
import * as THREE from "{module}";
globalThis.__rw_set_time = setupThreeBench(THREE, document.querySelector('#stage'), {width}, {height});
</script></body></html>"#
    );
    let mut init_ms = Vec::with_capacity(documents as usize);
    let mut render_ms = Vec::with_capacity(documents as usize);
    let mut hashes = Vec::with_capacity(documents as usize);
    let mut entries = Vec::with_capacity(documents as usize);
    let mut hits = Vec::with_capacity(documents as usize);
    let mut misses = Vec::with_capacity(documents as usize);
    let mut evictions = Vec::with_capacity(documents as usize);
    for _ in 0..documents {
        let initialization = Instant::now();
        let mut document = ScriptedWebDocument::new(&html, WebRenderOptions { width, height })?;
        document.execute(VALIDATE_INITIALIZATION)?;
        init_ms.push(initialization.elapsed().as_secs_f64() * 1000.0);
        let rendering = Instant::now();
        document.execute("__rw_set_time(0.0)")?;
        let frame = document.render_at_time(0.0)?;
        render_ms.push(rendering.elapsed().as_secs_f64() * 1000.0);
        hashes.push(format!("{:016x}", frame_hash(&frame)));
        let stats = gpu_pipeline_cache_stats();
        entries.push(stats.entries);
        hits.push(stats.hits);
        misses.push(stats.misses);
        evictions.push(stats.evictions);
        drop(frame);
        drop(document);
    }
    let mut json = String::new();
    write!(
        json,
        "{{\"width\":{width},\"height\":{height},\"documents\":{documents},"
    )?;
    write_number_array(&mut json, "init_ms", &init_ms)?;
    json.push(',');
    write_number_array(&mut json, "first_frame_ms", &render_ms)?;
    json.push(',');
    write!(json, "\"cache_entries\":[")?;
    for (index, value) in entries.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        write!(json, "{value}")?;
    }
    write!(json, "],\"cache_hits\":[")?;
    for (index, value) in hits.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        write!(json, "{value}")?;
    }
    write!(json, "],\"cache_misses\":[")?;
    for (index, value) in misses.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        write!(json, "{value}")?;
    }
    write!(json, "],\"cache_evictions\":[")?;
    for (index, value) in evictions.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        write!(json, "{value}")?;
    }
    write!(json, "],\"pixel_hashes\":[")?;
    for (index, value) in hashes.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        write!(json, "\"{value}\"")?;
    }
    json.push_str("]}");
    println!("{json}");
    Ok(())
}

fn write_number_array(output: &mut String, name: &str, values: &[f64]) -> std::fmt::Result {
    write!(output, "\"{name}\":[")?;
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            output.push(',');
        }
        write!(output, "{value:.3}")?;
    }
    output.push(']');
    Ok(())
}

fn frame_hash(frame: &WebFrame) -> u64 {
    frame
        .pixels()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
        })
}
