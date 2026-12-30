//! `QuickJS` host bindings for the headless Blitz document.
//!
//! The JavaScript bootstrap owns browser-shaped wrappers (`Node`, `Element`,
//! `CSSStyleDeclaration`). Rust owns every actual tree, style and layout operation, so
//! wrappers cannot drift into a second DOM implementation.

use std::cell::RefCell;
use std::rc::Rc;

use renderweave_script::ScriptRuntime;
use rquickjs::Function;

use crate::{WebDocument, WebFrame, WebRenderError, WebRenderOptions};

/// Experimental JavaScript-enabled document bridging `QuickJS` to Blitz DOM.
///
/// Selectors, tree mutation, attributes, CSSOM styles and geometry are forwarded to
/// Blitz. This remains an incremental browser binding rather than full Web IDL: layout,
/// events, Canvas/WebGL and a complete standards test suite are separate gates.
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

        script.with_context(|context| {
            let globals = context.globals();

            macro_rules! host {
                ($name:literal, $body:expr) => {{
                    let state = Rc::clone(&web);
                    let function = Function::new(context.clone(), move |handle: i64| {
                        ($body)(&mut state.borrow_mut(), handle)
                    })?;
                    globals.set($name, function)?;
                }};
            }

            let state = Rc::clone(&web);
            globals.set(
                "__rw_query_selector",
                Function::new(context.clone(), move |selector: String| -> i64 {
                    state
                        .borrow()
                        .query_selector(&selector)
                        .ok()
                        .flatten()
                        .and_then(|handle| i64::try_from(handle).ok())
                        .unwrap_or(-1)
                })?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_get_element_by_id",
                Function::new(context.clone(), move |id: String| -> i64 {
                    state
                        .borrow()
                        .element_by_id(&id)
                        .and_then(|handle| i64::try_from(handle).ok())
                        .unwrap_or(-1)
                })?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_query_selector_all",
                Function::new(context.clone(), move |selector: String| -> Vec<i64> {
                    state
                        .borrow()
                        .query_selector_all(&selector)
                        .map(|handles| {
                            handles
                                .into_iter()
                                .filter_map(|handle| i64::try_from(handle).ok())
                                .collect()
                        })
                        .unwrap_or_default()
                })?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_set_style_property",
                Function::new(
                    context.clone(),
                    move |handle: i64, property: String, value: String| -> bool {
                        handle >= 0
                            && state
                                .borrow_mut()
                                .update_style_property(handle, &property, &value)
                    },
                )?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_remove_style_property",
                Function::new(
                    context.clone(),
                    move |handle: i64, property: String| -> String {
                        state.borrow_mut().remove_style_property(handle, &property)
                    },
                )?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_inline_style_value",
                Function::new(
                    context.clone(),
                    move |handle: i64, property: String| -> String {
                        state.borrow_mut().inline_style_value(handle, &property)
                    },
                )?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_inline_style_text",
                Function::new(context.clone(), move |handle: i64| -> String {
                    state.borrow_mut().inline_style_text(handle)
                })?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_computed_style_value",
                Function::new(
                    context.clone(),
                    move |handle: i64, property: String| -> String {
                        state.borrow_mut().computed_style_value(handle, &property)
                    },
                )?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_bounding_rect",
                Function::new(context.clone(), move |handle: i64| -> Vec<f64> {
                    state.borrow_mut().bounding_client_rect(handle)
                })?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_client_rects",
                Function::new(context.clone(), move |handle: i64| -> Vec<f64> {
                    state.borrow_mut().client_rects(handle)
                })?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_offset_rect",
                Function::new(context.clone(), move |handle: i64| -> Vec<f64> {
                    state.borrow_mut().offset_rect(handle)
                })?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_viewport_metrics",
                Function::new(context.clone(), move |handle: i64| -> Vec<f64> {
                    state.borrow_mut().viewport_metrics(handle)
                })?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_parent",
                Function::new(context.clone(), move |handle: i64| -> i64 {
                    state.borrow_mut().parent_handle(handle)
                })?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_offset_parent",
                Function::new(context.clone(), move |handle: i64| -> i64 {
                    state.borrow_mut().offset_parent_handle(handle)
                })?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_child_handles",
                Function::new(context.clone(), move |handle: i64| -> Vec<i64> {
                    state.borrow_mut().child_handles(handle)
                })?,
            )?;

            host!("__rw_node_type", |doc: &mut WebDocument, handle| {
                doc.node_type(handle)
            });
            host!("__rw_tag_name", |doc: &mut WebDocument, handle| {
                doc.tag_name(handle)
            });
            host!("__rw_text_content", |doc: &mut WebDocument, handle| {
                doc.text_content(handle)
            });
            host!("__rw_outer_html", |doc: &mut WebDocument, handle| {
                doc.outer_html(handle)
            });
            host!("__rw_inner_html", |doc: &mut WebDocument, handle| {
                doc.inner_html(handle)
            });

            let state = Rc::clone(&web);
            globals.set(
                "__rw_set_text_content",
                Function::new(context.clone(), move |handle: i64, value: String| -> bool {
                    state.borrow_mut().set_text_content(handle, &value)
                })?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_set_inner_html",
                Function::new(context.clone(), move |handle: i64, value: String| -> bool {
                    state.borrow_mut().set_inner_html(handle, &value)
                })?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_get_attribute",
                Function::new(
                    context.clone(),
                    move |handle: i64, name: String| -> Vec<String> {
                        state.borrow_mut().attribute(handle, &name)
                    },
                )?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_set_attribute",
                Function::new(
                    context.clone(),
                    move |handle: i64, name: String, value: String| -> bool {
                        state.borrow_mut().set_attribute(handle, &name, &value)
                    },
                )?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_remove_attribute",
                Function::new(context.clone(), move |handle: i64, name: String| -> bool {
                    state.borrow_mut().remove_attribute(handle, &name)
                })?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_create_element",
                Function::new(context.clone(), move |tag: String| -> i64 {
                    state.borrow_mut().create_element("html", &tag)
                })?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_create_element_ns",
                Function::new(
                    context.clone(),
                    move |namespace: String, tag: String| -> i64 {
                        let namespace = if namespace.contains("svg") {
                            "svg"
                        } else if namespace.contains("MathML") {
                            "mathml"
                        } else {
                            "html"
                        };
                        state.borrow_mut().create_element(namespace, &tag)
                    },
                )?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_create_text_node",
                Function::new(context.clone(), move |value: String| -> i64 {
                    state.borrow_mut().create_text_node(&value)
                })?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_append_child",
                Function::new(context.clone(), move |parent: i64, child: i64| -> bool {
                    state.borrow_mut().append_child(parent, child)
                })?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_insert_before",
                Function::new(context.clone(), move |anchor: i64, new_node: i64| -> bool {
                    state.borrow_mut().insert_before(anchor, new_node)
                })?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_remove_node",
                Function::new(context.clone(), move |handle: i64| -> bool {
                    state.borrow_mut().remove_node(handle)
                })?,
            )?;

            // Canvas 2D host operations. The context object in JavaScript is a thin
            // forwarding layer; pixels, paths, transforms and clips live in Rust.
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_create",
                Function::new(
                    context.clone(),
                    move |handle: i64, width: u32, height: u32| -> bool {
                        state
                            .borrow_mut()
                            .create_canvas_context(handle, width, height)
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_resize",
                Function::new(
                    context.clone(),
                    move |handle: i64, width: u32, height: u32| -> bool {
                        state.borrow_mut().resize_canvas(handle, width, height)
                    },
                )?,
            )?;

            macro_rules! canvas_string {
                ($getter:literal, $setter:literal, $get:ident, $set:ident) => {{
                    let state = Rc::clone(&web);
                    globals.set(
                        $getter,
                        Function::new(context.clone(), move |handle: i64| -> String {
                            state
                                .borrow()
                                .canvas_surface(handle)
                                .map_or_else(String::new, |surface| surface.$get())
                        })?,
                    )?;
                    let state = Rc::clone(&web);
                    globals.set(
                        $setter,
                        Function::new(
                            context.clone(),
                            move |handle: i64, value: String| -> bool {
                                state
                                    .borrow()
                                    .canvas_surface(handle)
                                    .is_some_and(|surface| surface.$set(&value))
                            },
                        )?,
                    )?;
                }};
            }
            canvas_string!(
                "__rw_canvas_fill_style",
                "__rw_canvas_set_fill_style",
                fill_style,
                set_fill_style
            );
            canvas_string!(
                "__rw_canvas_stroke_style",
                "__rw_canvas_set_stroke_style",
                stroke_style,
                set_stroke_style
            );
            canvas_string!(
                "__rw_canvas_composite",
                "__rw_canvas_set_composite",
                composite,
                set_composite
            );
            canvas_string!("__rw_canvas_font", "__rw_canvas_set_font", font, set_font);
            canvas_string!(
                "__rw_canvas_text_align",
                "__rw_canvas_set_text_align",
                text_align,
                set_text_align
            );
            canvas_string!(
                "__rw_canvas_text_baseline",
                "__rw_canvas_set_text_baseline",
                text_baseline,
                set_text_baseline
            );

            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_line_width",
                Function::new(context.clone(), move |handle: i64| -> f32 {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or(0.0, |surface| surface.line_width())
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_set_line_width",
                Function::new(context.clone(), move |handle: i64, value: f32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.set_line_width(value))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_global_alpha",
                Function::new(context.clone(), move |handle: i64| -> f32 {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or(1.0, |surface| surface.global_alpha())
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_set_global_alpha",
                Function::new(context.clone(), move |handle: i64, value: f32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.set_global_alpha(value))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_set_line_cap",
                Function::new(context.clone(), move |handle: i64, value: String| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.set_line_cap(&value))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_set_line_join",
                Function::new(context.clone(), move |handle: i64, value: String| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.set_line_join(&value))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_set_miter_limit",
                Function::new(context.clone(), move |handle: i64, value: f32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.set_miter_limit(value))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_set_image_smoothing",
                Function::new(context.clone(), move |handle: i64, value: bool| {
                    if let Some(surface) = state.borrow().canvas_surface(handle) {
                        surface.set_image_smoothing(value);
                    }
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_image_smoothing",
                Function::new(context.clone(), move |handle: i64| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.image_smoothing())
                })?,
            )?;

            macro_rules! canvas_void {
                ($name:literal, |$surface:ident| $body:expr) => {{
                    let state = Rc::clone(&web);
                    globals.set(
                        $name,
                        Function::new(context.clone(), move |handle: i64| {
                            if let Some(surface) = state.borrow().canvas_surface(handle) {
                                let $surface = surface.as_ref();
                                $body;
                            }
                        })?,
                    )?;
                }};
            }
            canvas_void!("__rw_canvas_save", |surface| surface.save());
            canvas_void!("__rw_canvas_restore", |surface| surface.restore());
            canvas_void!("__rw_canvas_reset_transform", |surface| surface
                .reset_transform());
            canvas_void!("__rw_canvas_begin_path", |surface| surface.begin_path());
            canvas_void!("__rw_canvas_close_path", |surface| surface.close_path());
            canvas_void!("__rw_canvas_fill_default", |surface| surface.fill(false));
            canvas_void!("__rw_canvas_fill_evenodd", |surface| surface.fill(true));
            canvas_void!("__rw_canvas_stroke", |surface| surface.stroke());
            canvas_void!("__rw_canvas_clip_default", |surface| surface.clip(false));
            canvas_void!("__rw_canvas_clip_evenodd", |surface| surface.clip(true));

            macro_rules! canvas_f32 {
                ($name:literal, |$surface:ident, $($arg:ident),+| $body:expr) => {{
                    let state = Rc::clone(&web);
                    globals.set(
                        $name,
                        Function::new(
                            context.clone(),
                            move |handle: i64, $($arg: f32),+| {
                                if let Some(surface) = state.borrow().canvas_surface(handle) {
                                    let $surface = surface.as_ref();
                                    $body;
                                }
                            },
                        )?,
                    )?;
                }};
            }
            canvas_f32!("__rw_canvas_translate", |s, x, y| s.translate(x, y));
            canvas_f32!("__rw_canvas_scale", |s, x, y| s.scale(x, y));
            canvas_f32!("__rw_canvas_rotate", |s, radians| s.rotate(radians));
            canvas_f32!("__rw_canvas_set_transform", |s, a, b, c, d, e, f| s
                .set_transform([a, b, c, d, e, f]));
            canvas_f32!("__rw_canvas_transform", |s, a, b, c, d, e, f| s
                .transform([a, b, c, d, e, f]));
            canvas_f32!("__rw_canvas_fill_rect", |s, x, y, width, height| s
                .fill_rect(x, y, width, height));
            canvas_f32!("__rw_canvas_clear_rect", |s, x, y, width, height| s
                .clear_rect(x, y, width, height));
            canvas_f32!("__rw_canvas_stroke_rect", |s, x, y, width, height| s
                .stroke_rect(x, y, width, height));
            canvas_f32!("__rw_canvas_move_to", |s, x, y| s.move_to(x, y));
            canvas_f32!("__rw_canvas_line_to", |s, x, y| s.line_to(x, y));
            canvas_f32!("__rw_canvas_quad_to", |s, cx, cy, x, y| s
                .quad_to(cx, cy, x, y));
            canvas_f32!("__rw_canvas_bezier_curve_to", |s, x1, y1, x2, y2, x, y| s
                .bezier_curve_to(x1, y1, x2, y2, x, y));
            canvas_f32!("__rw_canvas_rect", |s, x, y, width, height| s
                .rect(x, y, width, height));
            canvas_f32!(
                "__rw_canvas_arc",
                |s, x, y, radius, start, end, anticlockwise| s.arc(
                    x,
                    y,
                    radius,
                    start,
                    end,
                    anticlockwise != 0.0
                )
            );
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_ellipse",
                Function::new(context.clone(), move |handle: i64, values: Vec<f32>| {
                    if values.len() == 8
                        && let Some(surface) = state.borrow().canvas_surface(handle)
                    {
                        surface.ellipse(
                            values[0],
                            values[1],
                            values[2],
                            values[3],
                            values[4],
                            values[5],
                            values[6],
                            values[7] != 0.0,
                        );
                    }
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_get_image_data",
                Function::new(
                    context.clone(),
                    move |handle: i64, sx: i32, sy: i32, width: i32, height: i32| -> Vec<u8> {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .map_or_else(Vec::new, |surface| {
                                surface.get_image_data(sx, sy, width, height)
                            })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_put_image_data",
                Function::new(
                    context.clone(),
                    move |handle: i64,
                          dx: i32,
                          dy: i32,
                          width: i32,
                          height: i32,
                          rgba: Vec<u8>|
                          -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.put_image_data(dx, dy, width, height, &rgba)
                            })
                    },
                )?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_viewport_width",
                Function::new(context.clone(), move || -> u32 {
                    state.borrow().options().width
                })?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_viewport_height",
                Function::new(context.clone(), move || -> u32 {
                    state.borrow().options().height
                })?,
            )?;

            Ok(())
        })?;

        script.execute(include_str!("dom_bootstrap.js"))?;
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
