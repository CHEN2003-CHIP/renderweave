//! Headless Rust Web Runtime probe used for correctness and resource measurements.

use std::env;
use std::fs;

use renderweave_web::{WebRenderOptions, render_static_html};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = env::args().collect();
    if arguments.len() != 5 {
        return Err("usage: rw-web-probe <input.html> <output.ppm> <width> <height>".into());
    }
    let width: u32 = arguments[3].parse()?;
    let height: u32 = arguments[4].parse()?;
    let source = fs::read_to_string(&arguments[1])?;
    let frame = render_static_html(&source, WebRenderOptions { width, height })?;
    let mut ppm = Vec::with_capacity(32 + width as usize * height as usize * 3);
    ppm.extend_from_slice(format!("P6\n{width} {height}\n255\n").as_bytes());
    for pixel in frame.pixels().chunks_exact(4) {
        ppm.extend_from_slice(&pixel[..3]);
    }
    fs::write(&arguments[2], ppm)?;
    println!(
        "{{\"width\":{},\"height\":{},\"bytes\":{},\"backend\":\"blitz-vello-cpu\"}}",
        frame.width(),
        frame.height(),
        frame.pixels().len()
    );
    Ok(())
}
