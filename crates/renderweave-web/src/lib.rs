//! Experimental headless HTML/CSS rendering through the Rust Web Runtime stack.

use std::fmt;

use anyrender::ImageRenderer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::DocumentConfig;
use blitz_html::HtmlDocument;
use blitz_traits::shell::{ColorScheme, Viewport};
use thiserror::Error;

/// Requested offscreen surface dimensions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WebRenderOptions {
    /// Surface width in pixels.
    pub width: u32,
    /// Surface height in pixels.
    pub height: u32,
}

/// Tight straight-alpha RGBA pixels produced by the Rust web renderer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WebFrame {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl WebFrame {
    /// Frame width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Frame height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Tight RGBA pixels in row-major order.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Returns one straight-alpha RGBA pixel.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let offset = (usize::try_from(y).ok()? * usize::try_from(self.width).ok()?
            + usize::try_from(x).ok()?)
            * 4;
        self.pixels[offset..offset + 4].try_into().ok()
    }
}

/// Web Runtime rendering failure.
#[derive(Debug, Error)]
pub enum WebRenderError {
    /// Canvas dimensions must be non-empty and fit the Vello CPU API.
    #[error("invalid web render dimensions: {width}x{height}")]
    InvalidDimensions {
        /// Requested width.
        width: u32,
        /// Requested height.
        height: u32,
    },
    /// The output buffer had an unexpected size after rendering.
    #[error("renderer returned {actual} bytes, expected {expected}")]
    InvalidPixelLength {
        /// Byte count implied by the surface.
        expected: usize,
        /// Byte count returned by the renderer.
        actual: usize,
    },
}

/// Renders a static HTML document with browser-style CSS cascade and layout.
///
/// This experimental backend accepts ordinary classes, selectors, CSS variables,
/// Flex and Grid. It is a headless Rust document renderer, not a complete JavaScript
/// browser and not yet an admitted `RenderWeave` production backend.
pub fn render_static_html(
    source: &str,
    options: WebRenderOptions,
) -> Result<WebFrame, WebRenderError> {
    if options.width == 0
        || options.height == 0
        || options.width > u32::from(u16::MAX)
        || options.height > u32::from(u16::MAX)
    {
        return Err(WebRenderError::InvalidDimensions {
            width: options.width,
            height: options.height,
        });
    }
    let viewport = Viewport::new(options.width, options.height, 1.0, ColorScheme::Light);
    let mut document = HtmlDocument::from_html(
        source,
        DocumentConfig {
            viewport: Some(viewport),
            ..DocumentConfig::default()
        },
    );
    document.resolve(0.0);

    let mut renderer = VelloCpuImageRenderer::new(options.width, options.height);
    let mut pixels = Vec::new();
    renderer.render_to_vec(
        |scene| {
            blitz_paint::paint_scene(
                scene,
                &mut document,
                1.0,
                options.width,
                options.height,
                0,
                0,
            );
        },
        &mut pixels,
    );
    let expected = options.width as usize * options.height as usize * 4;
    if pixels.len() != expected {
        return Err(WebRenderError::InvalidPixelLength {
            expected,
            actual: pixels.len(),
        });
    }
    Ok(WebFrame {
        width: options.width,
        height: options.height,
        pixels,
    })
}

impl fmt::Display for WebRenderOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}x{}", self.width, self.height)
    }
}
