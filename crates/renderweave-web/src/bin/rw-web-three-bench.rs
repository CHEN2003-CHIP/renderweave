//! Deterministic Three.js textured-material benchmark shared with the Chrome oracle.

use std::collections::BTreeSet;
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use renderweave_web::{ScriptedWebDocument, WebFrame, WebRenderOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = env::args().collect();
    if arguments.len() != 8 {
        return Err("usage: rw-web-three-bench <three.module.js> <fixture.js> <width> <height> <frames> <fps> <out-dir|->".into());
    }
    let module = fs::canonicalize(&arguments[1])?
        .to_string_lossy()
        .replace('\\', "/");
    let fixture = fs::read_to_string(&arguments[2])?;
    let width: u32 = arguments[3].parse()?;
    let height: u32 = arguments[4].parse()?;
    let frames: u32 = arguments[5].parse()?;
    let fps: f64 = arguments[6].parse()?;
    if width == 0 || height == 0 || frames == 0 || !fps.is_finite() || fps <= 0.0 {
        return Err("dimensions, frame count and fps must be positive".into());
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
    let initialization = Instant::now();
    let mut document = ScriptedWebDocument::new(&html, WebRenderOptions { width, height })?;
    document.execute(
        r"
        const allowed = [
          'THREE.WebGLRenderer: WebGL 1 support was deprecated in r153 and will be removed in r163.',
          'THREE.WebGLRenderer: EXT_blend_minmax extension not supported.',
          'THREE.WebGLRenderer: OES_vertex_array_object extension not supported.'
        ];
        const unexpected = __rw_console_messages.filter(message => !allowed.includes(message));
        if (unexpected.length) throw new Error(unexpected.join(' | '));
        if (typeof __rw_set_time !== 'function') throw new Error('Three benchmark did not initialize');
        ",
    )?;
    let initialization_ms = initialization.elapsed().as_secs_f64() * 1000.0;
    let output_dir = (arguments[7] != "-").then(|| Path::new(&arguments[7]));
    if let Some(directory) = output_dir {
        fs::create_dir_all(directory)?;
    }
    let mut rendered = Vec::with_capacity(frames as usize);
    let mut frame_ms = Vec::with_capacity(frames as usize);
    let render_start = Instant::now();
    for index in 0..frames {
        let seconds = f64::from(index) / fps;
        let frame_start = Instant::now();
        document.execute(&format!("__rw_set_time({seconds:.9})"))?;
        let frame = document.render_at_time(seconds)?;
        frame_ms.push(frame_start.elapsed().as_secs_f64() * 1000.0);
        rendered.push(frame);
    }
    let render_ms = render_start.elapsed().as_secs_f64() * 1000.0;
    let hashes: BTreeSet<u64> = rendered.iter().map(frame_hash).collect();
    if hashes.len() < 2 {
        return Err("Three benchmark did not change rendered pixels".into());
    }
    if let Some(directory) = output_dir {
        for (index, frame) in rendered.iter().enumerate() {
            write_ppm(&directory.join(format!("frame-{index:04}.ppm")), frame)?;
        }
    }
    let mut json = String::new();
    write!(
        json,
        "{{\"width\":{width},\"height\":{height},\"frames\":{frames},\"fps\":{fps},\"init_ms\":{initialization_ms:.3},\"render_ms\":{render_ms:.3},\"frame_ms\":["
    )?;
    for (index, value) in frame_ms.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        write!(json, "{value:.3}")?;
    }
    write!(
        json,
        "],\"distinct_frames\":{},\"pixel_hash_fnv64\":\"{:016x}\"}}",
        hashes.len(),
        frame_hash(&rendered[rendered.len() - 1])
    )?;
    println!("{json}");
    if let Ok(hold) = env::var("RW_BENCH_HOLD_MS")
        && let Ok(milliseconds) = hold.parse::<u64>()
    {
        std::thread::sleep(Duration::from_millis(milliseconds));
    }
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

fn write_ppm(path: &Path, frame: &WebFrame) -> std::io::Result<()> {
    let mut output = Vec::with_capacity(frame.pixels().len() / 4 * 3 + 32);
    output.extend_from_slice(format!("P6\n{} {}\n255\n", frame.width(), frame.height()).as_bytes());
    for pixel in frame.pixels().as_chunks::<4>().0 {
        output.extend_from_slice(&pixel[..3]);
    }
    fs::write(path, output)
}
