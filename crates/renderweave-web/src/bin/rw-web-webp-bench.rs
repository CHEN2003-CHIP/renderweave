//! Reproducible release benchmark for Canvas WebP quality, size and distortion.

use std::{
    env, fs,
    time::{Duration, Instant},
};

use image::{
    ExtendedColorType, ImageEncoder, ImageFormat,
    codecs::{jpeg::JpegEncoder, png::PngEncoder},
};
use renderweave_web::encode_webp_rgba;
use serde_json::{Value, json};

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;
const RUNS: usize = 7;

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn source_pixels() -> Vec<u8> {
    let mut pixels = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let fx = x as f32;
            let fy = y as f32;
            let mut red = 22.0 + fx * 34.0 / WIDTH as f32 + (fy * 0.061).sin() * 22.0;
            let mut green = 28.0 + fy * 40.0 / HEIGHT as f32 + (fx * 0.047).cos() * 20.0;
            let mut blue = 56.0 + (fx * 0.029 + fy * 0.037).sin() * 48.0;

            for (cx, cy, radius, color) in [
                (128.0_f32, 104.0_f32, 84.0_f32, [248.0, 250.0, 252.0]),
                (420.0, 228.0, 112.0, [56.0, 189.0, 248.0]),
                (550.0, 72.0, 58.0, [249.0, 115.0, 22.0]),
            ] {
                let distance = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
                if distance < radius {
                    let opacity = (1.0 - distance / radius).powi(2);
                    for (channel, target) in
                        [&mut red, &mut green, &mut blue].into_iter().zip(color)
                    {
                        *channel = *channel * (1.0 - opacity) + target * opacity;
                    }
                }
            }
            if (x / 16 + y / 16) % 2 == 0 && x > 20 && x < 220 && y > 280 && y < 340 {
                red = 15.0;
                green = 23.0;
                blue = 42.0;
            }
            pixels.extend_from_slice(&[
                red.clamp(0.0, 255.0).round() as u8,
                green.clamp(0.0, 255.0).round() as u8,
                blue.clamp(0.0, 255.0).round() as u8,
                255,
            ]);
        }
    }
    pixels
}

fn median_ms(mut samples: Vec<Duration>) -> f64 {
    samples.sort_unstable();
    samples[samples.len() / 2].as_secs_f64() * 1000.0
}

fn psnr(rgba: &[u8]) -> Option<f64> {
    let decoded = image::load_from_memory_with_format(rgba, ImageFormat::WebP)
        .ok()?
        .to_rgba8();
    let source = source_pixels();
    let squared_error: f64 = source
        .as_chunks::<4>()
        .0
        .iter()
        .zip(decoded.as_raw().as_chunks::<4>().0.iter())
        .flat_map(|(left, right)| {
            (0..3).map(move |c| (f64::from(left[c]) - f64::from(right[c])).powi(2))
        })
        .sum();
    let channels = f64::from(WIDTH * HEIGHT * 3);
    let mse = squared_error / channels;
    (mse > 0.0).then(|| 10.0 * (255.0_f64.powi(2) / mse).log10())
}

fn timed(label: &str, bytes: usize, samples: Vec<Duration>, extra: &Value) -> Value {
    let mut result = json!({
        "name": label,
        "bytes": bytes,
        "median_ms": median_ms(samples),
    });
    if let (Some(result), Some(extra)) = (result.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            result.insert(key.clone(), value.clone());
        }
    }
    result
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = source_pixels();
    let mut variants = Vec::new();

    for (quality, fraction) in [
        (20_u32, 0.20_f32),
        (50, 0.50),
        (80, 0.80),
        (92, 0.92),
        (100, 1.00),
    ] {
        let encoded =
            encode_webp_rgba(WIDTH, HEIGHT, &source, fraction).ok_or("WebP encoding failed")?;
        let mut timings = Vec::with_capacity(RUNS);
        for _ in 0..RUNS {
            let started = Instant::now();
            let candidate =
                encode_webp_rgba(WIDTH, HEIGHT, &source, fraction).ok_or("WebP encoding failed")?;
            std::hint::black_box(candidate);
            timings.push(started.elapsed());
        }
        let psnr_db = psnr(&encoded);
        variants.push(timed(
            &format!("webp-q{quality}"),
            encoded.len(),
            timings,
            &json!({"format":"webp-lossy","quality":quality,"psnr_db":psnr_db}),
        ));
    }

    let mut lossless_timings = Vec::with_capacity(RUNS);
    let mut lossless_bytes = 0;
    for run in 0..=RUNS {
        let started = Instant::now();
        let encoded = webp::Encoder::from_rgba(&source, WIDTH, HEIGHT).encode_lossless();
        let copied = encoded.to_vec();
        let elapsed = started.elapsed();
        std::hint::black_box(copied);
        lossless_bytes = encoded.len();
        if run > 0 {
            lossless_timings.push(elapsed);
        }
    }
    variants.push(timed(
        "webp-lossless",
        lossless_bytes,
        lossless_timings,
        &json!({"format":"webp-lossless","quality":null,"psnr_db":null}),
    ));

    let mut png = Vec::new();
    PngEncoder::new(&mut png).write_image(&source, WIDTH, HEIGHT, ExtendedColorType::Rgba8)?;
    let mut jpeg = Vec::new();
    let rgb: Vec<u8> = source
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
        .collect();
    JpegEncoder::new_with_quality(&mut jpeg, 92).write_image(
        &rgb,
        WIDTH,
        HEIGHT,
        ExtendedColorType::Rgb8,
    )?;
    variants.push(json!({"name":"png","bytes":png.len(),"format":"png"}));
    variants.push(json!({"name":"jpeg-q92","bytes":jpeg.len(),"format":"jpeg-lossy","quality":92}));

    let report = json!({
        "width": WIDTH,
        "height": HEIGHT,
        "raw_rgba_bytes": source.len(),
        "profile": if cfg!(debug_assertions) { "debug" } else { "release" },
        "runs": RUNS,
        "variants": variants,
    });
    let rendered = serde_json::to_string_pretty(&report)? + "\n";
    if let Some(path) = env::args().nth(1) {
        fs::write(path, &rendered)?;
    }
    print!("{rendered}");
    Ok(())
}
