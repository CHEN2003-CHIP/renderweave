//! Warm-document CSS animation series probe used for throughput measurements.

use std::env;
use std::fs;
use std::time::{Duration, Instant};

use renderweave_web::{WebDocument, WebRenderOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = env::args().collect();
    if arguments.len() != 7 {
        return Err(
            "usage: rw-web-anim-probe <input.html> <output-prefix> <width> <height> <frames> <fps>"
                .into(),
        );
    }
    let width: u32 = arguments[3].parse()?;
    let height: u32 = arguments[4].parse()?;
    let frames: u32 = arguments[5].parse()?;
    let fps: f64 = arguments[6].parse()?;
    if frames == 0 || !fps.is_finite() || fps <= 0.0 {
        return Err("frames and fps must be positive and finite".into());
    }
    let source = fs::read_to_string(&arguments[1])?;
    let initialize_started = Instant::now();
    let mut document = WebDocument::new(&source, WebRenderOptions { width, height })?;
    let initialize = initialize_started.elapsed();
    let mut render_total = Duration::ZERO;
    for frame in 0..frames {
        let time = f64::from(frame) / fps;
        let started = Instant::now();
        let rendered = document.render_at_time(time)?;
        render_total += started.elapsed();
        let mut ppm = Vec::with_capacity(32 + rendered.pixels().len() / 4 * 3);
        ppm.extend_from_slice(format!("P6\n{width} {height}\n255\n").as_bytes());
        for pixel in rendered.pixels().as_chunks::<4>().0 {
            ppm.extend_from_slice(&pixel[..3]);
        }
        fs::write(format!("{}-{frame:04}.ppm", arguments[2]), ppm)?;
    }
    println!(
        "{{\"width\":{},\"height\":{},\"frames\":{},\"fps\":{},\"initialize_ms\":{:.3},\"render_total_ms\":{:.3},\"render_ms_per_frame\":{:.3},\"backend\":\"blitz-vello-cpu-warm-document\"}}",
        width,
        height,
        frames,
        fps,
        initialize.as_secs_f64() * 1000.0,
        render_total.as_secs_f64() * 1000.0,
        render_total.as_secs_f64() * 1000.0 / f64::from(frames),
    );
    Ok(())
}
