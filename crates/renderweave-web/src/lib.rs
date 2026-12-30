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
    /// Animation sample time was negative or non-finite.
    #[error("invalid animation sample time: {0}")]
    InvalidTime(f64),
}

/// Reusable headless Web document with warm CSS, layout, fonts and CPU renderer state.
///
/// Parsing and initial style/layout happen once. Calling [`Self::render_at_time`] samples
/// CSS animations at absolute timestamps while retaining caches in the document and paint
/// backend. A long-lived worker should reuse this object across frames and edits where the
/// retained state is valid.
pub struct WebDocument {
    document: HtmlDocument,
    renderer: VelloCpuImageRenderer,
    options: WebRenderOptions,
}

impl WebDocument {
    /// Parses and initializes an ordinary HTML/CSS document without opening a window.
    pub fn new(source: &str, options: WebRenderOptions) -> Result<Self, WebRenderError> {
        validate_options(options)?;
        let viewport = Viewport::new(options.width, options.height, 1.0, ColorScheme::Light);
        let mut document = HtmlDocument::from_html(
            source,
            DocumentConfig {
                viewport: Some(viewport),
                ..DocumentConfig::default()
            },
        );
        document.resolve(0.0);
        let renderer = VelloCpuImageRenderer::new(options.width, options.height);
        Ok(Self {
            document,
            renderer,
            options,
        })
    }

    /// Samples the document at an absolute animation timestamp in seconds.
    pub fn render_at_time(&mut self, time_seconds: f64) -> Result<WebFrame, WebRenderError> {
        validate_time(time_seconds)?;
        self.document.resolve(time_seconds);
        let mut pixels = Vec::new();
        self.renderer.render_to_vec(
            |scene| {
                blitz_paint::paint_scene(
                    scene,
                    &mut self.document,
                    1.0,
                    self.options.width,
                    self.options.height,
                    0,
                    0,
                );
            },
            &mut pixels,
        );
        let expected = self.options.width as usize * self.options.height as usize * 4;
        if pixels.len() != expected {
            return Err(WebRenderError::InvalidPixelLength {
                expected,
                actual: pixels.len(),
            });
        }
        Ok(WebFrame {
            width: self.options.width,
            height: self.options.height,
            pixels,
        })
    }

    /// Surface dimensions used by this document.
    pub const fn options(&self) -> WebRenderOptions {
        self.options
    }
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
    render_html_at_time(source, options, 0.0)
}

/// Renders ordinary HTML/CSS at an explicit animation time in seconds.
///
/// The document is first resolved at time zero to establish CSS animations and then
/// sampled at `time_seconds`. No wall clock, sleep, browser frame callback or real-time
/// playback participates in this path.
pub fn render_html_at_time(
    source: &str,
    options: WebRenderOptions,
    time_seconds: f64,
) -> Result<WebFrame, WebRenderError> {
    WebDocument::new(source, options)?.render_at_time(time_seconds)
}

fn validate_options(options: WebRenderOptions) -> Result<(), WebRenderError> {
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
    Ok(())
}

fn validate_time(time_seconds: f64) -> Result<(), WebRenderError> {
    if !time_seconds.is_finite() || time_seconds < 0.0 {
        return Err(WebRenderError::InvalidTime(time_seconds));
    }
    Ok(())
}

impl fmt::Display for WebRenderOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}x{}", self.width, self.height)
    }
}
