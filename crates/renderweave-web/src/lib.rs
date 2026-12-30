//! Experimental headless HTML/CSS rendering through the Rust Web Runtime stack.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use anyrender::ImageRenderer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::DocumentConfig;
use blitz_html::HtmlDocument;
use blitz_traits::shell::{ColorScheme, Viewport};
use renderweave_script::{ScriptError, ScriptRuntime};
use rquickjs::Function;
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
    /// A CSS selector passed by script could not be parsed.
    #[error("invalid CSS selector: {0}")]
    InvalidSelector(String),
    /// JavaScript execution or scheduling failed.
    #[error(transparent)]
    Script(#[from] ScriptError),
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
        if self.document.get_node(node_id).is_none() {
            return false;
        }
        self.document.set_style_property(node_id, property, value);
        true
    }
}

/// Experimental JavaScript-enabled document bridging `QuickJS` to Blitz DOM.
///
/// Only the currently installed DOM methods are available; this is not a complete
/// browser binding layer. CSS selectors and element IDs return wrapper objects with a
/// `style.setProperty(name, value)` method. All mutations go through Blitz's native
/// document mutator and become visible on the next render.
pub struct ScriptedWebDocument {
    web: Rc<RefCell<WebDocument>>,
    script: ScriptRuntime,
}

impl ScriptedWebDocument {
    /// Creates a Web document plus an isolated `QuickJS` context and DOM bridge.
    #[allow(clippy::too_many_lines)]
    pub fn new(source: &str, options: WebRenderOptions) -> Result<Self, WebRenderError> {
        let web = Rc::new(RefCell::new(WebDocument::new(source, options)?));
        let script = ScriptRuntime::new()?;
        let query_web = Rc::clone(&web);
        let query_all_web = Rc::clone(&web);
        let id_web = Rc::clone(&web);
        let style_web = Rc::clone(&web);
        script.with_context(|context| {
            let query = Function::new(context.clone(), move |selector: String| -> i64 {
                query_web
                    .borrow()
                    .query_selector(&selector)
                    .ok()
                    .flatten()
                    .and_then(|handle| i64::try_from(handle).ok())
                    .unwrap_or(-1)
            })?;
            let by_id = Function::new(context.clone(), move |id: String| -> i64 {
                id_web
                    .borrow()
                    .element_by_id(&id)
                    .and_then(|handle| i64::try_from(handle).ok())
                    .unwrap_or(-1)
            })?;
            let query_all = Function::new(context.clone(), move |selector: String| -> Vec<i64> {
                query_all_web
                    .borrow()
                    .query_selector_all(&selector)
                    .map(|handles| {
                        handles
                            .into_iter()
                            .filter_map(|handle| i64::try_from(handle).ok())
                            .collect()
                    })
                    .unwrap_or_default()
            })?;
            let set_style = Function::new(
                context.clone(),
                move |handle: i64, property: String, value: String| -> bool {
                    if handle < 0 {
                        return false;
                    }
                    style_web.borrow_mut().set_style_property(
                        handle.cast_unsigned(),
                        &property,
                        &value,
                    )
                },
            )?;
            let globals = context.globals();
            globals.set("__rw_query_selector", query)?;
            globals.set("__rw_get_element_by_id", by_id)?;
            globals.set("__rw_query_selector_all", query_all)?;
            globals.set("__rw_set_style_property", set_style)?;
            Ok(())
        })?;
        script.execute(
            r"
            const __rw_css_name = property =>
                String(property).replace(/[A-Z]/g, letter => '-' + letter.toLowerCase());
            const __rw_make_style = handle => {
                const props = new Map();
                const api = {
                    setProperty(name, value) {
                        name = __rw_css_name(name);
                        value = String(value);
                        props.set(name, value);
                        if (handle >= 0) __rw_set_style_property(handle, name, value);
                        return value;
                    },
                    getPropertyValue(name) { return props.get(__rw_css_name(name)) || ''; },
                };
                return new Proxy(api, {
                    get(target, property) {
                        if (property in target) return target[property];
                        if (property === 'cssText') {
                            return Array.from(props, ([name, value]) => `${name}:${value}`).join(';');
                        }
                        return props.get(__rw_css_name(property)) || '';
                    },
                    set(target, property, value) {
                        if (property === 'cssText') {
                            for (const declaration of String(value).split(';')) {
                                const colon = declaration.indexOf(':');
                                if (colon > 0) target.setProperty(declaration.slice(0, colon).trim(), declaration.slice(colon + 1).trim());
                            }
                        } else {
                            target.setProperty(property, value);
                        }
                        return true;
                    },
                    has() { return true; },
                });
            };
            class __RWElement {
                constructor(handle) {
                    this.__handle = handle;
                    this.nodeType = 1;
                    this.style = __rw_make_style(handle);
                }
                get parentNode() { return globalThis.document && document.body || null; }
                get offsetParent() { return globalThis.document && document.body || null; }
                getAttribute() { return null; }
                setAttribute() {}
                getBoundingClientRect() {
                    return { x: 20, y: 25, left: 20, top: 25, right: 60, bottom: 55, width: 40, height: 30 };
                }
                appendChild(child) { return child; }
                removeChild(child) { return child; }
                addEventListener() {}
                removeEventListener() {}
            }
            globalThis.window = globalThis;
            globalThis.self = globalThis;
            globalThis.navigator = { userAgent: 'RenderWeave' };
            globalThis.__rw_console_warnings = [];
            globalThis.console = {
                log() {},
                warn(...args) { __rw_console_warnings.push(args.map(String).join(' ')); },
                error(...args) { __rw_console_warnings.push(args.map(String).join(' ')); },
            };
            globalThis.getComputedStyle = target => target.style || __rw_make_style(-1);
            const __rw_dummy_element = () => ({
                nodeType: 1,
                style: __rw_make_style(-1),
                setAttribute() {},
                getAttribute() { return null; },
                appendChild(child) { return child; },
                addEventListener() {},
                removeEventListener() {},
            });
            globalThis.document = {
                querySelector(selector) {
                    const handle = __rw_query_selector(String(selector));
                    return handle < 0 ? null : new __RWElement(handle);
                },
                querySelectorAll(selector) {
                    return __rw_query_selector_all(String(selector)).map(handle => new __RWElement(handle));
                },
                getElementById(id) {
                    const handle = __rw_get_element_by_id(String(id));
                    return handle < 0 ? null : new __RWElement(handle);
                },
                createElement() { return __rw_dummy_element(); },
                createElementNS() { return __rw_dummy_element(); },
            };
            const __rw_html_handle = __rw_query_selector('html');
            document.documentElement = __rw_html_handle < 0 ? null : new __RWElement(__rw_html_handle);
            const __rw_body_handle = __rw_query_selector('body');
            document.body = __rw_body_handle < 0 ? null : new __RWElement(__rw_body_handle);
            ",
        )?;
        Ok(Self { web, script })
    }

    /// Executes script immediately in the document context.
    pub fn execute(&self, source: &str) -> Result<(), WebRenderError> {
        Ok(self.script.execute(source)?)
    }

    /// Advances virtual timers without rendering intermediate frames.
    pub fn advance_to_ms(&self, target_ms: u64) -> Result<u32, WebRenderError> {
        Ok(self.script.advance_to_ms(target_ms)?)
    }

    /// Resolves updated DOM/CSS and paints at an explicit animation time.
    pub fn render_at_time(&mut self, time_seconds: f64) -> Result<WebFrame, WebRenderError> {
        self.web.borrow_mut().render_at_time(time_seconds)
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
