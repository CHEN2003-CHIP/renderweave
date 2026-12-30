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
