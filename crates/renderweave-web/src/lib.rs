//! Experimental headless HTML/CSS rendering through the Rust Web Runtime stack.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyrender::ImageRenderer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::{BoundingRect, DocumentConfig, NodeId, QualName, ns};
use blitz_html::HtmlDocument;
use blitz_traits::shell::{ColorScheme, Viewport};
use kurbo::{BezPath, Ellipse, ParamCurveArclen, Shape};
use regex::Regex;
use renderweave_script::ScriptError;
use serde::Serialize;
use thiserror::Error;

mod assets;
mod audio;
mod canvas;
mod composition;
mod css_fonts;
mod dom;
mod font_compat;
mod image_export;
mod image_sources;
mod video;
mod video_layers;
mod webaudio;

pub use dom::ScriptedWebDocument;
pub use image_export::encode_webp_rgba;
pub use video::{WebVideoRequest, encode_scripted_web};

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

/// One structured, non-fatal compatibility or runtime diagnostic.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct WebDiagnostic {
    /// Stable machine-readable finding code.
    pub code: &'static str,
    /// Broad subsystem that produced the finding.
    pub category: &'static str,
    /// Informational, warning or error severity.
    pub severity: &'static str,
    /// Human-readable detail retained for logs and existing callers.
    pub message: String,
    /// Whether an explicit browser backend is required to cover the missing behavior.
    pub requires_browser_fallback: bool,
}

impl WebDiagnostic {
    pub(crate) fn new(
        code: &'static str,
        category: &'static str,
        severity: &'static str,
        message: impl Into<String>,
        requires_browser_fallback: bool,
    ) -> Self {
        Self {
            code,
            category,
            severity,
            message: message.into(),
            requires_browser_fallback,
        }
    }
}

/// Counters for the native WebGL adapter's bounded GPU paths and CPU reference fallback.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct WebGlAdapterDiagnostics {
    /// Linked GLSL draws that reached the adapter after empty draws were removed.
    pub attempted_glsl_draws: u64,
    /// Draws completed by the native GPU interpreter or deferred compositor path.
    pub gpu_path_draws: u64,
    /// GPU draws deferred to the resident compositor.
    pub deferred_gpu_draws: u64,
    /// Draws completed by the CPU reference fragment interpreter.
    pub cpu_fallback_draws: u64,
    /// Attempted draws without a completed GPU or CPU outcome, including reported draw errors.
    pub unclassified_glsl_draws: u64,
    /// CPU reference fallback counts keyed by stable admission or execution reason.
    pub cpu_fallback_reasons: BTreeMap<&'static str, u64>,
}

impl WebGlAdapterDiagnostics {
    pub(crate) fn record_gpu_path(&mut self, deferred: bool) {
        self.gpu_path_draws = self.gpu_path_draws.saturating_add(1);
        if deferred {
            self.deferred_gpu_draws = self.deferred_gpu_draws.saturating_add(1);
        }
    }

    pub(crate) fn record_cpu_fallback(&mut self, reason: &'static str) {
        self.cpu_fallback_draws = self.cpu_fallback_draws.saturating_add(1);
        *self.cpu_fallback_reasons.entry(reason).or_default() += 1;
    }

    pub(crate) fn merge(&mut self, other: &Self) {
        self.attempted_glsl_draws = self
            .attempted_glsl_draws
            .saturating_add(other.attempted_glsl_draws);
        self.gpu_path_draws = self.gpu_path_draws.saturating_add(other.gpu_path_draws);
        self.deferred_gpu_draws = self
            .deferred_gpu_draws
            .saturating_add(other.deferred_gpu_draws);
        self.cpu_fallback_draws = self
            .cpu_fallback_draws
            .saturating_add(other.cpu_fallback_draws);
        for (reason, count) in &other.cpu_fallback_reasons {
            *self.cpu_fallback_reasons.entry(reason).or_default() += count;
        }
    }

    pub(crate) fn finalize(mut self) -> Self {
        self.unclassified_glsl_draws = self
            .attempted_glsl_draws
            .saturating_sub(self.gpu_path_draws.saturating_add(self.cpu_fallback_draws));
        self
    }
}

/// Versioned summary safe for CLI, MCP and progress receipts.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct WebDiagnosticSummary {
    /// Summary contract version.
    pub schema: &'static str,
    /// Whether a document was initialized and its runtime diagnostics were collected.
    pub evaluated: bool,
    /// Whether any finding requires the browser backend for complete behavior.
    pub requires_browser_fallback: bool,
    /// Number of structured findings before output bounding.
    pub total_events: usize,
    /// Number of findings omitted from `events` by the output bound.
    pub omitted_events: usize,
    /// Event counts by stable code, including events omitted from the detailed list.
    pub counts: BTreeMap<String, usize>,
    /// At most 256 findings in encounter order.
    pub events: Vec<WebDiagnostic>,
    /// Native WebGL adapter path accounting.
    pub webgl_adapter: WebGlAdapterDiagnostics,
}

impl WebDiagnosticSummary {
    /// Builds a bounded receipt from collected findings and adapter counters.
    pub fn new(
        evaluated: bool,
        diagnostics: &[WebDiagnostic],
        webgl_adapter: WebGlAdapterDiagnostics,
    ) -> Self {
        const EVENT_LIMIT: usize = 256;
        let mut counts = BTreeMap::new();
        for diagnostic in diagnostics {
            *counts.entry(diagnostic.code.to_owned()).or_default() += 1;
        }
        let events = diagnostics
            .iter()
            .take(EVENT_LIMIT)
            .cloned()
            .collect::<Vec<_>>();
        Self {
            schema: "renderweave.web-diagnostics.v1",
            evaluated,
            requires_browser_fallback: diagnostics
                .iter()
                .any(|diagnostic| diagnostic.requires_browser_fallback),
            total_events: diagnostics.len(),
            omitted_events: diagnostics.len().saturating_sub(events.len()),
            counts,
            events,
            webgl_adapter: webgl_adapter.finalize(),
        }
    }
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

    /// Consumes the frame and returns its owned RGBA pixel buffer without copying.
    pub fn into_pixels(self) -> Vec<u8> {
        self.pixels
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
    /// A CSS selector passed by script could not be parsed.
    #[error("invalid CSS selector: {0}")]
    InvalidSelector(String),
    /// JavaScript execution or scheduling failed.
    #[error(transparent)]
    Script(#[from] ScriptError),
    /// A local HTML or script resource could not be read.
    #[error("failed to read {path}: {source}")]
    ReadFile {
        /// Path that was requested.
        path: PathBuf,
        /// Underlying filesystem error.
        #[source]
        source: std::io::Error,
    },
    /// A pinned or local script resource could not be loaded or validated.
    #[error("script resource failed: {0}")]
    Resource(String),
    /// A local multi-file composition could not be expanded safely.
    #[error("composition expansion failed: {0}")]
    Composition(String),
    /// A local video or poster could not be probed, decoded or sampled.
    #[error("video layer failed: {0}")]
    Video(String),
    /// A script kept inserting more dynamic scripts without reaching quiescence.
    #[error("dynamic script execution exceeded {0} scripts")]
    DynamicScriptOverrun(u32),
}

/// One classic script element in document tree order.
#[derive(Clone, Debug)]
pub(crate) struct DocumentScript {
    pub(crate) handle: u64,
    pub(crate) source: String,
    pub(crate) src: Option<String>,
    pub(crate) script_type: String,
    pub(crate) nomodule: bool,
}

fn document_script_element(node_id: NodeId, node: &blitz_dom::Node) -> Option<DocumentScript> {
    let element = node.element_data()?;
    if &*element.name.local != "script" {
        return None;
    }
    let attribute = |name: &str| {
        element
            .attrs()
            .iter()
            .find(|attribute| &*attribute.name.local == name)
            .map(|attribute| attribute.value.clone())
    };
    Some(DocumentScript {
        handle: node_id.as_u64(),
        source: node.text_content(),
        src: attribute("src"),
        script_type: attribute("type").unwrap_or_default(),
        nomodule: attribute("nomodule").is_some(),
    })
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
    animation_time: f64,
    needs_resolve: bool,
    canvases: HashMap<u64, Arc<canvas::CanvasSurface>>,
    canvas_fonts: Arc<canvas::CanvasFontRegistry>,
    markup_image_sources: Vec<Option<String>>,
    images: HashMap<u32, DecodedImage>,
    next_image_id: u32,
    element_images: HashMap<u64, u32>,
    element_current_sources: HashMap<u64, String>,
    videos: Vec<video_layers::VideoLayer>,
    video_base_dir: Option<PathBuf>,
    video_ffmpeg: Option<PathBuf>,
    suppress_canvas_paint: bool,
}

struct DecodedImage {
    width: u32,
    height: u32,
    premultiplied_rgba: Arc<Vec<u8>>,
}

impl WebDocument {
    /// Parses and initializes an ordinary HTML/CSS document without opening a window.
    pub fn new(source: &str, options: WebRenderOptions) -> Result<Self, WebRenderError> {
        Self::new_with_base_dir(source, options, None)
    }

    pub(crate) fn new_with_base_dir(
        source: &str,
        options: WebRenderOptions,
        base_dir: Option<&Path>,
    ) -> Result<Self, WebRenderError> {
        validate_options(options)?;
        let viewport = Viewport::new(options.width, options.height, 1.0, ColorScheme::Light);
        let net_provider = Arc::new(assets::LocalAssetProvider::new(base_dir));
        let compat_source = font_compat::with_hyperframes_aliases(source, base_dir);
        let bridged_source = bridge_svg_css_properties(&compat_source);
        let mut document = HtmlDocument::from_html(
            &bridged_source,
            DocumentConfig {
                viewport: Some(viewport),
                base_url: assets::base_url(base_dir),
                net_provider: Some(net_provider),
                html_parser_provider: Some(Arc::new(blitz_html::HtmlProvider)),
                ..DocumentConfig::default()
            },
        );
        document.resolve(0.0);
        let renderer = VelloCpuImageRenderer::new(options.width, options.height);
        let canvas_fonts = Arc::new(canvas::CanvasFontRegistry::default());
        css_fonts::register_canvas_fonts(&compat_source, base_dir, &canvas_fonts);
        let markup_image_sources = image_sources::select_markup_sources(source, options.width);
        Ok(Self {
            document,
            renderer,
            options,
            animation_time: 0.0,
            needs_resolve: false,
            canvases: HashMap::new(),
            canvas_fonts,
            markup_image_sources,
            images: HashMap::new(),
            next_image_id: 1,
            element_images: HashMap::new(),
            element_current_sources: HashMap::new(),
            videos: Vec::new(),
            video_base_dir: None,
            video_ffmpeg: None,
            suppress_canvas_paint: false,
        })
    }

    /// Samples the document at an absolute animation timestamp in seconds.
    pub fn render_at_time(&mut self, time_seconds: f64) -> Result<WebFrame, WebRenderError> {
        validate_time(time_seconds)?;
        self.refresh_video_layers(time_seconds)?;
        self.document.resolve(time_seconds);
        self.animation_time = time_seconds;
        self.needs_resolve = false;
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

    /// Resolves the first DOM element matching a CSS selector to an opaque handle.
    pub fn query_selector(&self, selector: &str) -> Result<Option<u64>, WebRenderError> {
        self.document
            .query_selector(selector)
            .map(|node| node.map(blitz_dom::NodeId::as_u64))
            .map_err(|_| WebRenderError::InvalidSelector(selector.to_owned()))
    }

    /// Resolves every DOM element matching a CSS selector to opaque handles.
    pub fn query_selector_all(&self, selector: &str) -> Result<Vec<u64>, WebRenderError> {
        self.document
            .query_selector_all(selector)
            .map(|nodes| nodes.into_iter().map(blitz_dom::NodeId::as_u64).collect())
            .map_err(|_| WebRenderError::InvalidSelector(selector.to_owned()))
    }

    /// Resolves an element ID to an opaque handle.
    pub fn element_by_id(&self, id: &str) -> Option<u64> {
        self.document
            .get_element_by_id(id)
            .map(blitz_dom::NodeId::as_u64)
    }

    /// Sets an inline CSS property on a handle returned by this document.
    pub fn set_style_property(&mut self, handle: u64, property: &str, value: &str) -> bool {
        let node_id = blitz_dom::NodeId::from_u64(handle);
        let Some(node) = self.document.get_node(node_id) else {
            return false;
        };
        let existing = node
            .attr(blitz_dom::local_name!("style"))
            .unwrap_or_default()
            .to_owned();
        let Some(updated) = self
            .document
            .style_attr_set_property(&existing, property, value, false)
        else {
            return false;
        };
        let style_name = QualName::new(None, ns!(), blitz_dom::local_name!("style"));
        let mut mutator = self.document.mutate();
        mutator.set_attribute(node_id, style_name, &updated);
        drop(mutator);
        self.needs_resolve = true;
        true
    }

    pub(crate) fn canvas_surface(&self, handle: i64) -> Option<Arc<canvas::CanvasSurface>> {
        u64::try_from(handle)
            .ok()
            .and_then(|handle| self.canvases.get(&handle).cloned())
    }

    pub(crate) fn canvas_font_registry(&self) -> Arc<canvas::CanvasFontRegistry> {
        Arc::clone(&self.canvas_fonts)
    }

    pub(crate) fn set_canvas_paint_suppressed(&mut self, suppressed: bool) {
        self.suppress_canvas_paint = suppressed;
        for surface in self.canvases.values() {
            surface.set_paint_suppressed(suppressed);
        }
    }

    pub(crate) fn canvas_paint_was_observed(&self) -> bool {
        self.canvases
            .values()
            .any(|surface| surface.paint_was_observed())
    }

    pub(crate) fn webgl_adapter_diagnostics(&self) -> WebGlAdapterDiagnostics {
        let mut diagnostics = WebGlAdapterDiagnostics::default();
        for surface in self.canvases.values() {
            diagnostics.merge(&surface.adapter_diagnostics());
        }
        diagnostics
    }

    pub(crate) fn create_canvas_context(&mut self, handle: i64, width: u32, height: u32) -> bool {
        let Ok(handle) = u64::try_from(handle) else {
            return false;
        };
        if self.canvases.contains_key(&handle) {
            return true;
        }
        let id = NodeId::from_u64(handle);
        let is_canvas = self
            .document
            .get_node(id)
            .and_then(blitz_dom::Node::element_data)
            .is_some_and(|element| &*element.name.local == "canvas");
        if !is_canvas {
            return false;
        }
        let Some(surface) =
            canvas::CanvasSurface::new(width, height, Arc::clone(&self.canvas_fonts)).map(Arc::new)
        else {
            return false;
        };
        surface.set_paint_suppressed(self.suppress_canvas_paint);
        self.document
            .set_custom_widget(id, canvas::widget(Arc::clone(&surface)));
        self.canvases.insert(handle, surface);
        self.needs_resolve = true;
        true
    }

    pub(crate) fn resize_canvas(&mut self, handle: i64, width: u32, height: u32) -> bool {
        self.canvas_surface(handle)
            .is_some_and(|surface| surface.resize(width, height))
    }

    pub(crate) fn register_rgba_image(
        &mut self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Option<u32> {
        if width == 0 || height == 0 || width > 16_384 || height > 16_384 {
            return None;
        }
        let expected = usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?
            .checked_mul(4)?;
        if rgba.len() != expected {
            return None;
        }
        let mut premultiplied = Vec::with_capacity(expected);
        for pixel in rgba.as_chunks::<4>().0 {
            let alpha = u16::from(pixel[3]);
            for channel in &pixel[..3] {
                let value = (u16::from(*channel) * alpha + 127) / 255;
                premultiplied.push(u8::try_from(value).unwrap_or(255));
            }
            premultiplied.push(pixel[3]);
        }
        let id = self.next_image_id;
        self.next_image_id = self.next_image_id.wrapping_add(1).max(1);
        self.images.insert(
            id,
            DecodedImage {
                width,
                height,
                premultiplied_rgba: Arc::new(premultiplied),
            },
        );
        Some(id)
    }

    pub(crate) fn decoded_image(&self, id: u32) -> Option<(u32, u32, Arc<Vec<u8>>)> {
        let image = self.images.get(&id)?;
        Some((
            image.width,
            image.height,
            Arc::clone(&image.premultiplied_rgba),
        ))
    }

    pub(crate) fn attach_image_widget(&mut self, handle: i64, image_id: u32) -> bool {
        let Ok(handle) = u64::try_from(handle) else {
            return false;
        };
        let id = NodeId::from_u64(handle);
        let is_media = self
            .document
            .get_node(id)
            .and_then(blitz_dom::Node::element_data)
            .is_some_and(|element| {
                &*element.name.local == "img" || &*element.name.local == "video"
            });
        if !is_media {
            return false;
        }
        let Some((width, height, pixels)) = self.decoded_image(image_id) else {
            return false;
        };
        self.document
            .set_custom_widget(id, canvas::decoded_image_widget(width, height, pixels));
        self.element_images.insert(handle, image_id);
        self.needs_resolve = true;
        true
    }

    pub(crate) fn configure_video_layers(
        &mut self,
        source: &str,
        base_dir: Option<&Path>,
        ffmpeg: &Path,
    ) -> Result<(), WebRenderError> {
        self.video_base_dir = base_dir.map(Path::to_owned);
        self.video_ffmpeg = Some(ffmpeg.to_owned());
        let handles = self.video_elements();
        if handles.is_empty() {
            return Ok(());
        }
        let mut layers = video_layers::open_layers(source, &handles, base_dir, ffmpeg)
            .map_err(WebRenderError::Video)?;
        for layer in &mut layers {
            let Some(frame) = layer.next_frame(0.0).map_err(WebRenderError::Video)? else {
                continue;
            };
            let Some(image_id) = self.register_rgba_image(frame.width, frame.height, &frame.rgba)
            else {
                return Err(WebRenderError::Video(
                    "decoded video dimensions or bytes are invalid".to_owned(),
                ));
            };
            if !self.attach_image_widget(layer.handle, image_id) {
                return Err(WebRenderError::Video(
                    "cannot attach decoded video frame to DOM element".to_owned(),
                ));
            }
        }
        self.videos = layers;
        Ok(())
    }

    fn refresh_video_layers(&mut self, time_seconds: f64) -> Result<(), WebRenderError> {
        for index in 0..self.videos.len() {
            let frame = self.videos[index]
                .next_frame(time_seconds)
                .map_err(WebRenderError::Video)?;
            let Some(frame) = frame else {
                continue;
            };
            let handle = self.videos[index].handle;
            let previous = self.element_images.get(&handle.cast_unsigned()).copied();
            let Some(image_id) = self.register_rgba_image(frame.width, frame.height, &frame.rgba)
            else {
                return Err(WebRenderError::Video(
                    "decoded video dimensions or bytes are invalid".to_owned(),
                ));
            };
            if !self.attach_image_widget(handle, image_id) {
                return Err(WebRenderError::Video(
                    "cannot update decoded video frame in DOM element".to_owned(),
                ));
            }
            if let Some(previous) = previous
                && previous != image_id
            {
                self.images.remove(&previous);
            }
        }
        Ok(())
    }

    pub(crate) fn prepare_media_time(&mut self, time_seconds: f64) -> Result<(), WebRenderError> {
        validate_time(time_seconds)?;
        self.refresh_video_layers(time_seconds)?;
        self.animation_time = time_seconds;
        Ok(())
    }

    pub(crate) fn prepare_audio_probe_time(
        &mut self,
        time_seconds: f64,
    ) -> Result<(), WebRenderError> {
        validate_time(time_seconds)?;
        for video in &mut self.videos {
            video.set_audio_probe_time(time_seconds);
        }
        self.animation_time = time_seconds;
        Ok(())
    }

    pub(crate) fn video_timeline_state(&self, handle: i64) -> Option<(f64, f64, bool)> {
        self.videos
            .iter()
            .find(|layer| layer.handle == handle)
            .map(video_layers::VideoLayer::timeline_state)
    }

    pub(crate) fn set_video_current_time(&mut self, handle: i64, seconds: f64) -> bool {
        self.videos
            .iter_mut()
            .find(|layer| layer.handle == handle)
            .is_some_and(|layer| layer.set_current_time(seconds))
    }

    pub(crate) fn replace_video_source(
        &mut self,
        handle: i64,
        source: &str,
    ) -> Option<(u32, u32, u32)> {
        let base_dir = self.video_base_dir.clone();
        let mut index = self.videos.iter().position(|layer| layer.handle == handle);
        if index.is_none() {
            let is_video = u64::try_from(handle)
                .ok()
                .and_then(|handle| self.document.get_node(NodeId::from_u64(handle)))
                .and_then(blitz_dom::Node::element_data)
                .is_some_and(|element| &*element.name.local == "video");
            if !is_video {
                return None;
            }
            let layer = video_layers::VideoLayer::dynamic(
                handle,
                source,
                base_dir.as_deref(),
                self.video_ffmpeg.as_deref()?,
            )
            .ok()?;
            self.videos.push(layer);
            index = Some(self.videos.len() - 1);
        }
        let index = index?;
        self.videos[index]
            .replace_source(source, base_dir.as_deref())
            .ok()?;
        let frame = self.videos[index].next_frame(self.animation_time).ok()??;
        let previous = self.element_images.get(&handle.cast_unsigned()).copied();
        let image_id = self.register_rgba_image(frame.width, frame.height, &frame.rgba)?;
        if !self.attach_image_widget(handle, image_id) {
            return None;
        }
        if let Some(previous) = previous
            && previous != image_id
        {
            self.images.remove(&previous);
        }
        let (width, height) = self.videos[index].dimensions();
        Some((image_id, width, height))
    }

    fn video_elements(&self) -> Vec<i64> {
        fn visit(document: &blitz_dom::BaseDocument, node_id: NodeId, videos: &mut Vec<i64>) {
            let Some(node) = document.get_node(node_id) else {
                return;
            };
            if let Some(element) = node.element_data()
                && &*element.name.local == "video"
                && (element.attr(blitz_dom::local_name!("src")).is_some()
                    || node.children.iter().any(|child| {
                        document
                            .get_node(*child)
                            .and_then(blitz_dom::Node::element_data)
                            .is_some_and(|element| {
                                &*element.name.local == "source"
                                    && element.attr(blitz_dom::local_name!("src")).is_some()
                            })
                    }))
                && let Ok(handle) = i64::try_from(node_id.as_u64())
            {
                videos.push(handle);
            }
            for child in &node.children {
                visit(document, *child, videos);
            }
        }
        let mut videos = Vec::new();
        visit(&self.document, self.document.root_node().id, &mut videos);
        videos
    }

    /// Serializes connected audio/video elements with stable handles for timeline sampling.
    pub(crate) fn runtime_audio_nodes(&self) -> Vec<(i64, String)> {
        fn visit(
            document: &blitz_dom::BaseDocument,
            node_id: NodeId,
            nodes: &mut Vec<(i64, String)>,
        ) {
            let Some(node) = document.get_node(node_id) else {
                return;
            };
            if node
                .element_data()
                .is_some_and(|element| matches!(&*element.name.local, "audio" | "video"))
                && let Ok(handle) = i64::try_from(node_id.as_u64())
            {
                nodes.push((handle, node.outer_html()));
            }
            for child in &node.children {
                visit(document, *child, nodes);
            }
        }

        let mut nodes = Vec::new();
        visit(&self.document, self.document.root_node().id, &mut nodes);
        nodes
    }

    pub(crate) fn detach_image_widget(&mut self, handle: i64) {
        let Ok(handle) = u64::try_from(handle) else {
            return;
        };
        if self.element_images.remove(&handle).is_some() {
            self.document.remove_custom_widget(NodeId::from_u64(handle));
            self.needs_resolve = true;
        }
    }

    pub(crate) fn image_elements(&self) -> Vec<(i64, String)> {
        fn visit(
            document: &blitz_dom::BaseDocument,
            node_id: NodeId,
            images: &mut Vec<(i64, String)>,
            selected: &[Option<String>],
            index: &mut usize,
        ) {
            let Some(node) = document.get_node(node_id) else {
                return;
            };
            if let Some(element) = node.element_data()
                && &*element.name.local == "img"
            {
                let source = selected.get(*index).cloned().flatten().or_else(|| {
                    element
                        .attr(blitz_dom::local_name!("src"))
                        .map(str::to_owned)
                });
                *index += 1;
                if let Some(source) = source
                    && let Ok(handle) = i64::try_from(node_id.as_u64())
                {
                    images.push((handle, source));
                }
            }
            for child in &node.children {
                visit(document, *child, images, selected, index);
            }
        }
        let mut images = Vec::new();
        let mut index = 0;
        visit(
            &self.document,
            self.document.root_node().id,
            &mut images,
            &self.markup_image_sources,
            &mut index,
        );
        images
    }

    pub(crate) fn element_image_info(&self, handle: i64) -> Option<(u32, u32, u32)> {
        let handle = u64::try_from(handle).ok()?;
        let image_id = *self.element_images.get(&handle)?;
        let (width, height, _) = self.decoded_image(image_id)?;
        Some((image_id, width, height))
    }

    pub(crate) fn set_element_current_source(&mut self, handle: i64, source: &str) {
        if let Ok(handle) = u64::try_from(handle) {
            self.element_current_sources
                .insert(handle, source.to_owned());
        }
    }

    pub(crate) fn element_current_source(&self, handle: i64) -> Option<&str> {
        self.element_current_sources
            .get(&u64::try_from(handle).ok()?)
            .map(String::as_str)
    }

    pub(crate) fn document_scripts(&self) -> Vec<DocumentScript> {
        fn visit(
            document: &blitz_dom::BaseDocument,
            node_id: NodeId,
            scripts: &mut Vec<DocumentScript>,
        ) {
            let Some(node) = document.get_node(node_id) else {
                return;
            };
            if let Some(script) = document_script_element(node_id, node) {
                scripts.push(script);
            }
            for child in &node.children {
                visit(document, *child, scripts);
            }
        }

        let mut scripts = Vec::new();
        visit(&self.document, self.document.root_node().id, &mut scripts);
        scripts
    }

    pub(crate) fn document_script(&self, handle: u64) -> Option<DocumentScript> {
        let node_id = NodeId::from_u64(handle);
        document_script_element(node_id, self.document.get_node(node_id)?)
    }

    pub(crate) fn update_style_property(
        &mut self,
        handle: i64,
        property: &str,
        value: &str,
    ) -> bool {
        if value.trim().is_empty() {
            self.remove_style_property(handle, property);
            true
        } else {
            handle >= 0 && self.set_style_property(handle.cast_unsigned(), property, value)
        }
    }

    fn ensure_layout_current(&mut self) {
        if self.needs_resolve {
            self.document.resolve(self.animation_time);
            self.needs_resolve = false;
        }
    }

    fn node_id(handle: i64) -> Option<NodeId> {
        u64::try_from(handle).ok().map(NodeId::from_u64)
    }

    fn resolve_for_read(&mut self, handle: i64) -> Option<NodeId> {
        let id = Self::node_id(handle)?;
        self.document.get_node(id)?;
        self.ensure_layout_current();
        self.document.get_node(id)?;
        Some(id)
    }

    pub(crate) fn computed_style_value(&mut self, handle: i64, property: &str) -> String {
        let Some(id) = self.resolve_for_read(handle) else {
            return String::new();
        };
        self.document.resolved_style_value(id, property)
    }

    pub(crate) fn inline_style_value(&mut self, handle: i64, property: &str) -> String {
        let Some(id) = self.resolve_for_read(handle) else {
            return String::new();
        };
        self.document
            .get_node(id)
            .and_then(|node| node.attr(blitz_dom::local_name!("style")))
            .map_or_else(String::new, |style| {
                self.document.style_attr_get_property(style, property)
            })
    }

    pub(crate) fn inline_style_text(&mut self, handle: i64) -> String {
        let Some(id) = self.resolve_for_read(handle) else {
            return String::new();
        };
        self.document
            .get_node(id)
            .and_then(|node| node.attr(blitz_dom::local_name!("style")))
            .map_or_else(String::new, |style| {
                self.document.style_attr_serialize(style)
            })
    }

    pub(crate) fn remove_style_property(&mut self, handle: i64, property: &str) -> String {
        let Some(id) = self.resolve_for_read(handle) else {
            return String::new();
        };
        let Some(existing) = self
            .document
            .get_node(id)
            .and_then(|node| node.attr(blitz_dom::local_name!("style")))
            .map(str::to_owned)
        else {
            return String::new();
        };
        let Some((updated, previous)) = self
            .document
            .style_attr_remove_property(&existing, property)
        else {
            return String::new();
        };
        let style_name = QualName::new(None, ns!(), blitz_dom::local_name!("style"));
        let mut mutator = self.document.mutate();
        if updated.is_empty() {
            mutator.clear_attribute(id, style_name);
        } else {
            mutator.set_attribute(id, style_name, &updated);
        }
        drop(mutator);
        self.needs_resolve = true;
        previous
    }

    /// CSSOM `getBoundingClientRect`, including ancestor and local 2D CSS transforms.
    pub(crate) fn bounding_client_rect(&mut self, handle: i64) -> Vec<f64> {
        let Some(id) = self.resolve_for_read(handle) else {
            return Vec::new();
        };
        let Some(base) = self.document.get_client_bounding_rect(id) else {
            return Vec::new();
        };
        let rect = self.transformed_client_rect(id, base).unwrap_or(base);
        vec![rect.x, rect.y, rect.width, rect.height]
    }

    /// Applies the same accumulated 2D transform chain that Blitz Paint uses. Boxes with
    /// untransformed geometry keep Blitz's CSSOM result verbatim (including inline fragments).
    fn transformed_client_rect(&self, id: NodeId, base: BoundingRect) -> Option<BoundingRect> {
        let target = self.document.get_node(id)?;
        if target.inline_fragment_boxes().is_some() {
            return None;
        }

        let mut chain = Vec::new();
        let mut current = Some(id);
        while let Some(node_id) = current {
            let node = self.document.get_node(node_id)?;
            chain.push(node);
            current = node.containing_block();
        }
        chain.reverse();

        let has_transform = chain.iter().any(|node| node.transform().is_some());
        let has_inner_scroll = chain[..chain.len().saturating_sub(1)]
            .iter()
            .any(|node| node.scroll_offset().x != 0.0 || node.scroll_offset().y != 0.0);
        if !has_transform && !has_inner_scroll {
            return None;
        }

        let mut world = kurbo::Affine::IDENTITY;
        for (index, node) in chain.iter().enumerate() {
            let layout = node.final_layout();
            world *= kurbo::Affine::translate((
                f64::from(layout.location.x),
                f64::from(layout.location.y),
            ));
            if let Some(transform) = node.transform().as_deref() {
                world *= *transform;
            }
            if index + 1 != chain.len() {
                let scroll = node.scroll_offset();
                world *= kurbo::Affine::translate((-scroll.x, -scroll.y));
            }
        }

        let layout = target.final_layout();
        let local = kurbo::Rect::new(
            0.0,
            0.0,
            f64::from(layout.size.width),
            f64::from(layout.size.height),
        );
        let transformed = world.transform_rect_bbox(local);
        let viewport = self.document.viewport_scroll();
        let rect = BoundingRect {
            x: snap_layout_unit(transformed.x0 - viewport.x),
            y: snap_layout_unit(transformed.y0 - viewport.y),
            width: snap_layout_unit(transformed.width()),
            height: snap_layout_unit(transformed.height()),
        };
        // Avoid tiny discrepancies for the common untransformed case.
        if (rect.x - base.x).abs() < 1.0 / 128.0
            && (rect.y - base.y).abs() < 1.0 / 128.0
            && (rect.width - base.width).abs() < 1.0 / 128.0
            && (rect.height - base.height).abs() < 1.0 / 128.0
        {
            return None;
        }
        Some(rect)
    }

    pub(crate) fn offset_rect(&mut self, handle: i64) -> Vec<f64> {
        let Some(id) = self.resolve_for_read(handle) else {
            return Vec::new();
        };
        self.document.offset_rect(id).map_or_else(Vec::new, |rect| {
            vec![rect.x, rect.y, rect.width, rect.height]
        })
    }

    pub(crate) fn client_rects(&mut self, handle: i64) -> Vec<f64> {
        let Some(id) = self.resolve_for_read(handle) else {
            return Vec::new();
        };
        if self
            .document
            .get_node(id)
            .is_some_and(|node| node.inline_fragment_boxes().is_some())
        {
            return self
                .document
                .node_client_rects(id)
                .into_iter()
                .flat_map(|rect| [rect.x, rect.y, rect.width, rect.height])
                .collect();
        }
        self.bounding_client_rect(handle)
    }

    pub(crate) fn viewport_metrics(&mut self, handle: i64) -> Vec<f64> {
        let Some(id) = self.resolve_for_read(handle) else {
            return Vec::new();
        };
        let Some(node) = self.document.get_node(id) else {
            return Vec::new();
        };
        vec![
            f64::from(node.client_width()),
            f64::from(node.client_height()),
            f64::from(node.scroll_width()),
            f64::from(node.scroll_height()),
        ]
    }

    pub(crate) fn parent_handle(&mut self, handle: i64) -> i64 {
        let Some(id) = self.resolve_for_read(handle) else {
            return -1;
        };
        self.document
            .get_node(id)
            .and_then(|node| node.parent)
            .and_then(|parent| i64::try_from(parent.as_u64()).ok())
            .unwrap_or(-1)
    }

    pub(crate) fn offset_parent_handle(&mut self, handle: i64) -> i64 {
        let Some(id) = self.resolve_for_read(handle) else {
            return -1;
        };
        self.document
            .get_node(id)
            .and_then(|node| node.offset_parent())
            .and_then(|parent| i64::try_from(parent.id.as_u64()).ok())
            .unwrap_or(-1)
    }

    pub(crate) fn child_handles(&mut self, handle: i64) -> Vec<i64> {
        let Some(id) = self.resolve_for_read(handle) else {
            return Vec::new();
        };
        self.document
            .get_node(id)
            .map(|node| {
                node.children
                    .iter()
                    .filter_map(|child| i64::try_from(child.as_u64()).ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn node_type(&mut self, handle: i64) -> u8 {
        let Some(id) = self.resolve_for_read(handle) else {
            return 0;
        };
        match self.document.get_node(id).map(|node| &node.data) {
            Some(blitz_dom::NodeData::Element(..) | blitz_dom::NodeData::AnonymousBlock(..)) => 1,
            Some(blitz_dom::NodeData::Text(..)) => 3,
            Some(blitz_dom::NodeData::Comment { .. }) => 8,
            Some(blitz_dom::NodeData::Document(..)) => 9,
            _ => 0,
        }
    }

    pub(crate) fn tag_name(&mut self, handle: i64) -> String {
        let Some(id) = self.resolve_for_read(handle) else {
            return String::new();
        };
        self.document
            .get_node(id)
            .and_then(blitz_dom::Node::element_data)
            .map_or_else(String::new, |element| element.name.local.to_string())
    }

    pub(crate) fn text_content(&mut self, handle: i64) -> String {
        let Some(id) = self.resolve_for_read(handle) else {
            return String::new();
        };
        self.document
            .get_node(id)
            .map(blitz_dom::Node::text_content)
            .unwrap_or_default()
    }

    pub(crate) fn outer_html(&mut self, handle: i64) -> String {
        let Some(id) = self.resolve_for_read(handle) else {
            return String::new();
        };
        self.document
            .get_node(id)
            .map(blitz_dom::Node::outer_html)
            .unwrap_or_default()
    }

    pub(crate) fn inner_html(&mut self, handle: i64) -> String {
        let Some(id) = self.resolve_for_read(handle) else {
            return String::new();
        };
        self.document
            .get_node(id)
            .map(|node| {
                node.children
                    .iter()
                    .filter_map(|child| self.document.get_node(*child))
                    .map(blitz_dom::Node::outer_html)
                    .collect::<String>()
            })
            .unwrap_or_default()
    }

    pub(crate) fn set_text_content(&mut self, handle: i64, value: &str) -> bool {
        let Some(id) = Self::node_id(handle) else {
            return false;
        };
        let Some(node) = self.document.get_node(id) else {
            return false;
        };
        if node.is_text_node() {
            let mut mutator = self.document.mutate();
            mutator.set_node_text(id, value);
        } else if node.element_data().is_some() {
            let mut mutator = self.document.mutate();
            mutator.remove_and_drop_all_children(id);
            if !value.is_empty() {
                let text = mutator.create_text_node(value);
                mutator.append_children(id, &[text]);
            }
        } else {
            return false;
        }
        self.needs_resolve = true;
        true
    }

    pub(crate) fn set_inner_html(&mut self, handle: i64, value: &str) -> bool {
        let Some(id) = Self::node_id(handle) else {
            return false;
        };
        if self
            .document
            .get_node(id)
            .and_then(blitz_dom::Node::element_data)
            .is_none()
        {
            return false;
        }
        let mut mutator = self.document.mutate();
        mutator.set_inner_html(id, value);
        drop(mutator);
        self.needs_resolve = true;
        true
    }

    pub(crate) fn attribute(&mut self, handle: i64, name: &str) -> Vec<String> {
        let Some(id) = self.resolve_for_read(handle) else {
            return Vec::new();
        };
        let local = name.to_ascii_lowercase();
        self.document
            .get_node(id)
            .and_then(blitz_dom::Node::element_data)
            .and_then(|element| {
                element
                    .attrs()
                    .iter()
                    .find(|attribute| &*attribute.name.local == local.as_str())
                    .map(|attribute| attribute.value.clone())
            })
            .into_iter()
            .collect()
    }

    pub(crate) fn svg_total_length(&mut self, handle: i64) -> Option<f64> {
        let tag = self.tag_name(handle);
        let number = |values: &mut Vec<String>, default: f64| {
            values
                .pop()
                .and_then(|value| value.trim().parse::<f64>().ok())
                .filter(|value| value.is_finite())
                .unwrap_or(default)
        };
        match tag.as_str() {
            "path" => {
                let data = self.attribute(handle, "d").pop().unwrap_or_default();
                Some(BezPath::from_svg(&data).map_or(0.0, |path| {
                    path.segments().map(|segment| segment.arclen(1e-6)).sum()
                }))
            }
            "line" => {
                let mut x1 = self.attribute(handle, "x1");
                let mut y1 = self.attribute(handle, "y1");
                let mut x2 = self.attribute(handle, "x2");
                let mut y2 = self.attribute(handle, "y2");
                let (x1, y1) = (number(&mut x1, 0.0), number(&mut y1, 0.0));
                let (x2, y2) = (number(&mut x2, 0.0), number(&mut y2, 0.0));
                Some((x2 - x1).hypot(y2 - y1))
            }
            "circle" => {
                let mut radius = self.attribute(handle, "r");
                Some(2.0 * std::f64::consts::PI * number(&mut radius, 0.0).max(0.0))
            }
            "ellipse" => {
                let mut rx = self.attribute(handle, "rx");
                let mut ry = self.attribute(handle, "ry");
                let rx = number(&mut rx, 0.0).max(0.0);
                let ry = number(&mut ry, 0.0).max(0.0);
                Some(if rx == 0.0 || ry == 0.0 {
                    0.0
                } else {
                    Ellipse::new((0.0, 0.0), (rx, ry), 0.0).perimeter(1e-6)
                })
            }
            "rect" => {
                let mut width = self.attribute(handle, "width");
                let mut height = self.attribute(handle, "height");
                let width = number(&mut width, 0.0).max(0.0);
                let height = number(&mut height, 0.0).max(0.0);
                if width == 0.0 || height == 0.0 {
                    return Some(0.0);
                }
                let horizontal_radius = self.attribute(handle, "rx").pop();
                let vertical_radius = self.attribute(handle, "ry").pop();
                let parse = |raw: Option<String>| {
                    raw.and_then(|value| value.trim().parse::<f64>().ok())
                        .filter(|value| value.is_finite() && *value >= 0.0)
                };
                let (rx, ry) = match (parse(horizontal_radius), parse(vertical_radius)) {
                    (Some(rx), Some(ry)) => (rx.min(width / 2.0), ry.min(height / 2.0)),
                    (Some(rx), None) => {
                        let radius = rx.min(width / 2.0).min(height / 2.0);
                        (radius, radius)
                    }
                    (None, Some(ry)) => {
                        let radius = ry.min(width / 2.0).min(height / 2.0);
                        (radius, radius)
                    }
                    (None, None) => (0.0, 0.0),
                };
                Some(
                    2.0 * (width - 2.0 * rx)
                        + 2.0 * (height - 2.0 * ry)
                        + if rx == 0.0 || ry == 0.0 {
                            0.0
                        } else {
                            Ellipse::new((0.0, 0.0), (rx, ry), 0.0).perimeter(1e-6)
                        },
                )
            }
            "polyline" | "polygon" => {
                let raw = self.attribute(handle, "points").pop().unwrap_or_default();
                let points = raw
                    .split(|character: char| character.is_ascii_whitespace() || character == ',')
                    .filter(|value| !value.is_empty())
                    .filter_map(|value| value.parse::<f64>().ok())
                    .collect::<Vec<_>>();
                let mut length = 0.0;
                for pair in points.as_chunks::<2>().0.windows(2) {
                    length += (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]);
                }
                if tag == "polygon" && points.len() >= 6 {
                    let first = (points[0], points[1]);
                    let last_index = (points.len() / 2 - 1) * 2;
                    length +=
                        (first.0 - points[last_index]).hypot(first.1 - points[last_index + 1]);
                }
                Some(length)
            }
            _ => None,
        }
    }

    pub(crate) fn set_attribute(&mut self, handle: i64, name: &str, value: &str) -> bool {
        let Some(id) = Self::node_id(handle) else {
            return false;
        };
        if self
            .document
            .get_node(id)
            .and_then(blitz_dom::Node::element_data)
            .is_none()
        {
            return false;
        }
        let name = QualName::new(None, ns!(), name.to_ascii_lowercase().into());
        let mut mutator = self.document.mutate();
        mutator.set_attribute(id, name, value);
        drop(mutator);
        self.needs_resolve = true;
        true
    }

    pub(crate) fn remove_attribute(&mut self, handle: i64, name: &str) -> bool {
        let Some(id) = Self::node_id(handle) else {
            return false;
        };
        if self
            .document
            .get_node(id)
            .and_then(blitz_dom::Node::element_data)
            .is_none()
        {
            return false;
        }
        let name = QualName::new(None, ns!(), name.to_ascii_lowercase().into());
        let mut mutator = self.document.mutate();
        mutator.clear_attribute(id, name);
        drop(mutator);
        self.needs_resolve = true;
        true
    }

    pub(crate) fn create_element(&mut self, namespace: &str, tag: &str) -> i64 {
        let (namespace_uri, local) = if namespace == "svg" {
            (ns!(svg), tag.to_owned())
        } else if namespace == "mathml" {
            (ns!(mathml), tag.to_owned())
        } else {
            (ns!(html), tag.to_ascii_lowercase())
        };
        let name = QualName::new(None, namespace_uri, local.into());
        let mut mutator = self.document.mutate();
        let id = mutator.create_element(name, Vec::new());
        drop(mutator);
        i64::try_from(id.as_u64()).unwrap_or(-1)
    }

    pub(crate) fn create_text_node(&mut self, value: &str) -> i64 {
        let mut mutator = self.document.mutate();
        let id = mutator.create_text_node(value);
        drop(mutator);
        i64::try_from(id.as_u64()).unwrap_or(-1)
    }

    pub(crate) fn append_child(&mut self, parent: i64, child: i64) -> bool {
        let (Some(parent), Some(child)) = (Self::node_id(parent), Self::node_id(child)) else {
            return false;
        };
        if self.document.get_node(parent).is_none() || self.document.get_node(child).is_none() {
            return false;
        }
        let mut mutator = self.document.mutate();
        mutator.append_children(parent, &[child]);
        drop(mutator);
        self.needs_resolve = true;
        true
    }

    pub(crate) fn insert_before(&mut self, anchor: i64, new_node: i64) -> bool {
        let (Some(anchor), Some(new_node)) = (Self::node_id(anchor), Self::node_id(new_node))
        else {
            return false;
        };
        if self
            .document
            .get_node(anchor)
            .and_then(|node| node.parent)
            .is_none()
            || self.document.get_node(new_node).is_none()
        {
            return false;
        }
        let mut mutator = self.document.mutate();
        mutator.insert_nodes_before(anchor, &[new_node]);
        drop(mutator);
        self.needs_resolve = true;
        true
    }

    pub(crate) fn remove_node(&mut self, handle: i64) -> bool {
        let Some(id) = Self::node_id(handle) else {
            return false;
        };
        if self.document.get_node(id).is_none() {
            return false;
        }
        let mut mutator = self.document.mutate();
        mutator.remove_node(id);
        drop(mutator);
        self.needs_resolve = true;
        true
    }
}

fn snap_layout_unit(value: f64) -> f64 {
    (value * 64.0).round() / 64.0
}

/// Stylo 0.24 in this Blitz release does not parse SVG's `text-anchor` property.
/// Preserve the authored value in a custom property so normal selector/cascade rules
/// still decide it; the vendored SVG serializer restores the standard property before
/// handing the subtree to usvg.
pub(crate) fn bridge_svg_text_anchor_css(css: &str) -> String {
    static TEXT_ANCHOR: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    TEXT_ANCHOR
        .get_or_init(|| {
            Regex::new(r"(?i)text-anchor\s*:\s*(start|middle|end)(\s*!important)?")
                .expect("constant SVG text-anchor declaration regex")
        })
        .replace_all(css, |captures: &regex::Captures<'_>| {
            let whole = captures.get(0).map_or("", |capture| capture.as_str());
            let value = captures.get(1).map_or("", |capture| capture.as_str());
            let important = captures.get(2).map_or("", |capture| capture.as_str());
            format!("{whole};--rw-text-anchor:{value}{important};")
        })
        .into_owned()
}

fn bridge_svg_css_properties(source: &str) -> String {
    static STYLE_BLOCK: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    static DOUBLE_STYLE_ATTRIBUTE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    static SINGLE_STYLE_ATTRIBUTE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let blocks = STYLE_BLOCK.get_or_init(|| {
        Regex::new(r"(?is)(<style\b[^>]*>)(.*?)(</style\s*>)")
            .expect("constant HTML style block regex")
    });
    let source = blocks.replace_all(source, |captures: &regex::Captures<'_>| {
        format!(
            "{}{}{}",
            captures.get(1).map_or("", |capture| capture.as_str()),
            bridge_svg_text_anchor_css(captures.get(2).map_or("", |capture| capture.as_str())),
            captures.get(3).map_or("", |capture| capture.as_str())
        )
    });
    let double = DOUBLE_STYLE_ATTRIBUTE.get_or_init(|| {
        Regex::new(r#"(?is)(\bstyle\s*=\s*")([^"]*)(")"#)
            .expect("constant double-quoted style attribute regex")
    });
    let source = double.replace_all(&source, |captures: &regex::Captures<'_>| {
        format!(
            "{}{}{}",
            captures.get(1).map_or("", |capture| capture.as_str()),
            bridge_svg_text_anchor_css(captures.get(2).map_or("", |capture| capture.as_str())),
            captures.get(3).map_or("", |capture| capture.as_str())
        )
    });
    let single = SINGLE_STYLE_ATTRIBUTE.get_or_init(|| {
        Regex::new(r"(?is)(\bstyle\s*=\s*')([^']*)(')")
            .expect("constant single-quoted style attribute regex")
    });
    single
        .replace_all(&source, |captures: &regex::Captures<'_>| {
            format!(
                "{}{}{}",
                captures.get(1).map_or("", |capture| capture.as_str()),
                bridge_svg_text_anchor_css(captures.get(2).map_or("", |capture| capture.as_str())),
                captures.get(3).map_or("", |capture| capture.as_str())
            )
        })
        .into_owned()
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

#[cfg(test)]
mod diagnostic_tests {
    use super::*;

    #[test]
    fn diagnostic_summary_bounds_events_but_preserves_full_counts() {
        let events = (0..300)
            .map(|index| {
                WebDiagnostic::new(
                    "test_finding",
                    "script_compatibility",
                    "warning",
                    format!("finding {index}"),
                    true,
                )
            })
            .collect::<Vec<_>>();
        let summary = WebDiagnosticSummary::new(true, &events, WebGlAdapterDiagnostics::default());
        assert_eq!(summary.total_events, 300);
        assert_eq!(summary.events.len(), 256);
        assert_eq!(summary.omitted_events, 44);
        assert_eq!(summary.counts["test_finding"], 300);
        assert!(summary.requires_browser_fallback);
        assert_eq!(summary.events[0].message, "finding 0");
        assert_eq!(summary.events[255].message, "finding 255");
    }

    #[test]
    fn adapter_summary_distinguishes_completed_paths_from_unclassified_draws() {
        let mut adapter = WebGlAdapterDiagnostics {
            attempted_glsl_draws: 4,
            ..WebGlAdapterDiagnostics::default()
        };
        adapter.record_gpu_path(false);
        adapter.record_gpu_path(true);
        adapter.record_cpu_fallback("gpu_path_opt_in_disabled");
        let adapter = adapter.finalize();
        assert_eq!(adapter.gpu_path_draws, 2);
        assert_eq!(adapter.deferred_gpu_draws, 1);
        assert_eq!(adapter.cpu_fallback_draws, 1);
        assert_eq!(adapter.unclassified_glsl_draws, 1);
        assert_eq!(adapter.cpu_fallback_reasons["gpu_path_opt_in_disabled"], 1);
    }
}
