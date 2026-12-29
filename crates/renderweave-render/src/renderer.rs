use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use fontdue::{Font, FontSettings};
use renderweave_ir::{SampledNode, Scene, SceneError};

/// Failures produced while materializing a frame.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum RenderError {
    /// Scene validation or frame scheduling failed.
    #[error(transparent)]
    Scene(#[from] SceneError),
    /// A frame buffer size overflowed platform indices.
    #[error("frame dimensions overflow the address space")]
    AllocationOverflow,
    /// A constructor was given pixels that do not match its dimensions.
    #[error("expected {expected} RGBA bytes, got {actual}")]
    InvalidPixelLength {
        /// Number of bytes implied by the dimensions.
        expected: usize,
        /// Number of bytes actually supplied.
        actual: usize,
    },
    /// A reusable output frame does not match the scene canvas.
    #[error(
        "output is {actual_width}x{actual_height}, scene requires {expected_width}x{expected_height}"
    )]
    OutputDimensions {
        /// Scene canvas width.
        expected_width: u32,
        /// Scene canvas height.
        expected_height: u32,
        /// Supplied frame width.
        actual_width: u32,
        /// Supplied frame height.
        actual_height: u32,
    },
}

/// Tightly packed, straight-alpha sRGB pixels in row-major order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RgbaFrame {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl RgbaFrame {
    /// Builds a frame after checking that its byte length exactly matches its dimensions.
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, RenderError> {
        let expected = pixel_bytes(width, height)?;
        let actual = pixels.len();
        if actual != expected {
            return Err(RenderError::InvalidPixelLength { expected, actual });
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// Frame width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Frame height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Tight RGBA bytes, four per pixel in row-major order.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Returns one pixel, or `None` when either coordinate is outside the frame.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let offset = (usize::try_from(y).ok()? * usize::try_from(self.width).ok()?
            + usize::try_from(x).ok()?)
            * 4;
        Some([
            self.pixels[offset],
            self.pixels[offset + 1],
            self.pixels[offset + 2],
            self.pixels[offset + 3],
        ])
    }

    fn set_pixel(&mut self, x: usize, y: usize, pixel: [u8; 4]) {
        let offset = (y * self.width as usize + x) * 4;
        self.pixels[offset..offset + 4].copy_from_slice(&pixel);
    }
}

/// Rasterizes a scheduled frame on the deterministic CPU reference path.
pub fn render_frame(scene: &Scene, frame: u32) -> Result<RgbaFrame, RenderError> {
    let width = scene.canvas.width;
    let height = scene.canvas.height;
    let byte_count = pixel_bytes(width, height)?;
    let mut output = RgbaFrame {
        width,
        height,
        pixels: vec![0; byte_count],
    };
    render_into(scene, frame, &mut output)?;
    Ok(output)
}

/// Renders a scheduled frame into an existing allocation of matching dimensions.
///
/// Every output pixel is overwritten, so the buffer may safely be reused across frames
/// and revisions without clearing it first.
pub fn render_into(scene: &Scene, frame: u32, output: &mut RgbaFrame) -> Result<(), RenderError> {
    if output.width != scene.canvas.width || output.height != scene.canvas.height {
        return Err(RenderError::OutputDimensions {
            expected_width: scene.canvas.width,
            expected_height: scene.canvas.height,
            actual_width: output.width,
            actual_height: output.height,
        });
    }
    let sampled = scene.sample_frame(frame)?;
    for pixel in output.pixels.as_chunks_mut::<4>().0 {
        pixel.copy_from_slice(&scene.canvas.background);
    }
    for node in &sampled.nodes {
        paint_rectangle(output, node);
        paint_text(output, node);
    }
    Ok(())
}

fn pixel_bytes(width: u32, height: u32) -> Result<usize, RenderError> {
    usize::try_from(width)
        .ok()
        .and_then(|width| {
            usize::try_from(height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .and_then(|count| count.checked_mul(4))
        .ok_or(RenderError::AllocationOverflow)
}

fn paint_rectangle(output: &mut RgbaFrame, node: &SampledNode) {
    let alpha = quantize_alpha(node.fill[3], node.opacity);
    if alpha == 0 || node.width <= 0.0 || node.height <= 0.0 {
        return;
    }
    let left = quantize(node.x).max(0).min(i64::from(output.width));
    let top = quantize(node.y).max(0).min(i64::from(output.height));
    let right = quantize(node.x + node.width)
        .max(0)
        .min(i64::from(output.width));
    let bottom = quantize(node.y + node.height)
        .max(0)
        .min(i64::from(output.height));
    if left >= right || top >= bottom {
        return;
    }
    let source = [node.fill[0], node.fill[1], node.fill[2], alpha];
    for y in top..bottom {
        for x in left..right {
            let x = usize::try_from(x).expect("clipped coordinate is non-negative");
            let y = usize::try_from(y).expect("clipped coordinate is non-negative");
            let destination = output
                .pixel(
                    u32::try_from(x).expect("clipped x fits canvas width"),
                    u32::try_from(y).expect("clipped y fits canvas height"),
                )
                .expect("clipped pixel exists");
            output.set_pixel(x, y, source_over(source, destination));
        }
    }
}

fn paint_text(output: &mut RgbaFrame, node: &SampledNode) {
    let Some(text) = &node.text else {
        return;
    };
    let base_alpha = quantize_alpha(text.color[3], node.opacity);
    if base_alpha == 0 {
        return;
    }
    let font = embedded_font();
    #[allow(clippy::cast_possible_truncation)]
    let size = text.size as f32;
    let origin_x = quantize(node.x);
    let origin_y = quantize(node.y);
    let ascent = font
        .horizontal_line_metrics(size)
        .map_or(size * 0.8, |metrics| metrics.ascent);
    #[allow(clippy::cast_possible_truncation)]
    let baseline = origin_y + i64::from(ascent.round() as i32);
    let mut cursor = 0.0_f32;
    for character in text.content.chars() {
        let glyph = rasterized_glyph(character, size);
        let metrics = glyph.0;
        let bitmap = &glyph.1;
        #[allow(clippy::cast_possible_truncation)]
        let left = origin_x + i64::from(cursor.round() as i32) + i64::from(metrics.xmin);
        let top =
            baseline - i64::try_from(metrics.height).unwrap_or(i64::MAX) - i64::from(metrics.ymin);
        cursor += metrics.advance_width;
        for row in 0..metrics.height {
            for column in 0..metrics.width {
                let coverage = bitmap[row * metrics.width + column];
                if coverage == 0 {
                    continue;
                }
                let x = left + i64::try_from(column).unwrap_or(i64::MAX);
                let y = top + i64::try_from(row).unwrap_or(i64::MAX);
                if x < 0 || y < 0 || x >= i64::from(output.width) || y >= i64::from(output.height) {
                    continue;
                }
                let x = usize::try_from(x).expect("canvas x is non-negative");
                let y = usize::try_from(y).expect("canvas y is non-negative");
                #[allow(clippy::cast_possible_truncation)]
                let alpha = ((u16::from(coverage) * u16::from(base_alpha) + 127) / 255) as u8;
                let destination = output
                    .pixel(
                        u32::try_from(x).expect("clipped x fits canvas"),
                        u32::try_from(y).expect("clipped y fits canvas"),
                    )
                    .expect("clipped pixel exists");
                output.set_pixel(
                    x,
                    y,
                    source_over(
                        [text.color[0], text.color[1], text.color[2], alpha],
                        destination,
                    ),
                );
            }
        }
    }
}

fn embedded_font() -> &'static Font {
    static FONT: OnceLock<Font> = OnceLock::new();
    FONT.get_or_init(|| {
        Font::from_bytes(
            include_bytes!("../../../assets/fonts/DejaVuSans.ttf").as_slice(),
            FontSettings::default(),
        )
        .expect("embedded DejaVu Sans font is valid")
    })
}

type CachedGlyph = Arc<(fontdue::Metrics, Vec<u8>)>;

fn rasterized_glyph(character: char, size: f32) -> CachedGlyph {
    static GLYPHS: OnceLock<Mutex<HashMap<(char, u32), CachedGlyph>>> = OnceLock::new();
    let cache = GLYPHS.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (character, size.to_bits());
    if let Some(glyph) = cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&key)
        .cloned()
    {
        return glyph;
    }
    let rendered = Arc::new(embedded_font().rasterize(character, size));
    let mut guard = cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.len() >= 4096 {
        guard.clear();
    }
    guard.entry(key).or_insert(rendered).clone()
}

fn quantize(value: f64) -> i64 {
    let value = value.round();
    if value <= -9_223_372_036_854_775_808.0 {
        i64::MIN
    } else if value >= 9_223_372_036_854_775_808.0 {
        i64::MAX
    } else {
        #[allow(clippy::cast_possible_truncation)]
        {
            value as i64
        }
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn quantize_alpha(alpha: u8, opacity: f64) -> u8 {
    (f64::from(alpha) * opacity.clamp(0.0, 1.0)).round() as u8
}

fn source_over(source: [u8; 4], destination: [u8; 4]) -> [u8; 4] {
    let source_alpha = u64::from(source[3]);
    if source_alpha == 0 {
        return destination;
    }
    if source_alpha == 255 {
        return [source[0], source[1], source[2], 255];
    }
    let destination_alpha = u64::from(destination[3]);
    let inverse = 255 - source_alpha;
    let output_alpha = (source_alpha * 255 + destination_alpha * inverse + 127) / 255;
    if output_alpha == 0 {
        return [0, 0, 0, 0];
    }
    let denominator = output_alpha * 255;
    let channel = |offset: usize| -> u8 {
        let numerator = u64::from(source[offset]) * source_alpha * 255
            + u64::from(destination[offset]) * destination_alpha * inverse;
        u8::try_from((numerator + denominator / 2) / denominator).unwrap_or(u8::MAX)
    };
    let alpha = u8::try_from(output_alpha).unwrap_or(u8::MAX);
    [channel(0), channel(1), channel(2), alpha]
}
