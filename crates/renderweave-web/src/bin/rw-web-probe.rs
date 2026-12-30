//! Headless Rust Web Runtime probe used for correctness and resource measurements.

use std::env;
use std::fs;

use renderweave_web::WebRenderOptions;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = env::args().collect();
    if !(5..=6).contains(&arguments.len()) {
        return Err(
            "usage: rw-web-probe <input.html> <output.ppm> <width> <height> [time-seconds]".into(),
        );
    }
    let width: u32 = arguments[3].parse()?;
    let height: u32 = arguments[4].parse()?;
    let source = fs::read_to_string(&arguments[1])?;
    let time_seconds = arguments
        .get(5)
        .map_or(Ok(0.0), |value| value.parse::<f64>())?;
    let frame = renderweave_web::render_html_at_time(
        &source,
        WebRenderOptions { width, height },
        time_seconds,
    )?;
    let mut ppm = Vec::with_capacity(32 + width as usize * height as usize * 3);
    ppm.extend_from_slice(format!("P6\n{width} {height}\n255\n").as_bytes());
    for pixel in frame.pixels().chunks_exact(4) {
        ppm.extend_from_slice(&pixel[..3]);
    }
    fs::write(&arguments[2], ppm)?;
    println!(
        "{{\"width\":{},\"height\":{},\"bytes\":{},\"time_seconds\":{},\"backend\":\"blitz-vello-cpu\"}}",
        frame.width(),
        frame.height(),
        frame.pixels().len(),
        time_seconds
    );
    if let Ok(hold_ms) = env::var("RW_WEB_PROBE_HOLD_MS") {
        if let Ok(hold_ms) = hold_ms.parse::<u64>() {
            std::thread::sleep(std::time::Duration::from_millis(hold_ms));
        }
    }
    Ok(())
}
