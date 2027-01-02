//! `QuickJS` host bindings for the headless Blitz document.
//!
//! The JavaScript bootstrap owns browser-shaped wrappers (`Node`, `Element`,
//! `CSSStyleDeclaration`). Rust owns every actual tree, style and layout operation, so
//! wrappers cannot drift into a second DOM implementation.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use base64::Engine as _;
use renderweave_script::{ModuleImportMap, ScriptRuntime};
use rquickjs::Function;

use crate::{
    DocumentScript, WebDiagnostic, WebDiagnosticSummary, WebDocument, WebFrame, WebRenderError,
    WebRenderOptions, webaudio::WebAudioGraph,
};

/// Experimental JavaScript-enabled document bridging `QuickJS` to Blitz DOM.
///
/// Selectors, tree mutation, attributes, CSSOM styles and geometry are forwarded to
/// Blitz. This remains an incremental browser binding rather than full Web IDL: layout,
/// events, Canvas/WebGL and a complete standards test suite are separate gates.
pub struct ScriptedWebDocument {
    web: Rc<RefCell<WebDocument>>,
    script: ScriptRuntime,
    diagnostics: Rc<RefCell<Vec<WebDiagnostic>>>,
    pending_scripts: Rc<RefCell<VecDeque<u64>>>,
    import_map: RefCell<ModuleImportMap>,
    base_dir: Option<PathBuf>,
    webaudio: Rc<RefCell<WebAudioGraph>>,
}

impl ScriptedWebDocument {
    /// Creates a Web document plus an isolated `QuickJS` context and DOM bridge.
    #[allow(clippy::too_many_lines)]
    pub fn new(source: &str, options: WebRenderOptions) -> Result<Self, WebRenderError> {
        let ffmpeg = default_ffmpeg();
        Self::new_with_base(source, options, None, &ffmpeg)
    }

    /// Creates a document from in-memory HTML while resolving relative local scripts and
    /// images against `base_dir`.
    pub fn new_with_base_dir(
        source: &str,
        options: WebRenderOptions,
        base_dir: Option<&Path>,
    ) -> Result<Self, WebRenderError> {
        let ffmpeg = default_ffmpeg();
        Self::new_with_base(source, options, base_dir, &ffmpeg)
    }

    pub(crate) fn new_with_base_dir_and_ffmpeg(
        source: &str,
        options: WebRenderOptions,
        base_dir: Option<&Path>,
        ffmpeg: &Path,
    ) -> Result<Self, WebRenderError> {
        Self::new_with_base(source, options, base_dir, ffmpeg)
    }

    /// Reads an HTML file, runs its classic scripts and resolves relative `<script src>`
    /// paths from the file's directory.
    pub fn from_file(
        path: impl AsRef<Path>,
        options: WebRenderOptions,
    ) -> Result<Self, WebRenderError> {
        let path = path.as_ref();
        let source = fs::read_to_string(path).map_err(|source| WebRenderError::ReadFile {
            path: path.to_owned(),
            source,
        })?;
        // Module URLs resolve against an absolute directory. Keeping `..`
        // segments in the file-relative base leaks them into virtual inline
        // module names and makes their later relative imports disappear.
        let base_dir = path
            .parent()
            .map(|directory| fs::canonicalize(directory).unwrap_or_else(|_| directory.to_owned()));
        let ffmpeg = default_ffmpeg();
        Self::new_with_base(&source, options, base_dir.as_deref(), &ffmpeg)
    }

    #[allow(clippy::too_many_lines)]
    fn new_with_base(
        source: &str,
        options: WebRenderOptions,
        base_dir: Option<&Path>,
        ffmpeg: &Path,
    ) -> Result<Self, WebRenderError> {
        let expanded =
            crate::composition::expand(source, base_dir).map_err(WebRenderError::Composition)?;
        let source = expanded.as_str();
        let web = Rc::new(RefCell::new(WebDocument::new_with_base_dir(
            source, options, base_dir,
        )?));
        web.borrow_mut()
            .configure_video_layers(source, base_dir, ffmpeg)?;
        let script = ScriptRuntime::new()?;
        let diagnostics = Rc::new(RefCell::new(Vec::new()));
        let diagnostic_state = Rc::clone(&diagnostics);
        let pending_scripts = Rc::new(RefCell::new(VecDeque::new()));
        let pending_script_state = Rc::clone(&pending_scripts);
        let webaudio = Rc::new(RefCell::new(WebAudioGraph::default()));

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

            let diagnostic_state = Rc::clone(&diagnostic_state);
            globals.set(
                "__rw_report_diagnostic",
                Function::new(context.clone(), move |message: String| {
                    let code =
                        if message == "scripts inserted through innerHTML are not executed yet" {
                            "script_inner_html_not_executed"
                        } else {
                            "script_runtime_fallback"
                        };
                    diagnostic_state.borrow_mut().push(WebDiagnostic::new(
                        code,
                        "script_compatibility",
                        "warning",
                        message,
                        true,
                    ));
                })?,
            )?;

            let pending_script_state = Rc::clone(&pending_script_state);
            globals.set(
                "__rw_queue_dynamic_script",
                Function::new(context.clone(), move |handle: i64| {
                    if handle >= 0 {
                        pending_script_state
                            .borrow_mut()
                            .push_back(handle.cast_unsigned());
                    }
                })?,
            )?;

            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_create_context",
                Function::new(context.clone(), move || -> bool {
                    audio_state.borrow_mut().create_context()
                })?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_current_time",
                Function::new(context.clone(), move || -> f64 {
                    audio_state.borrow().current_time()
                })?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_create_node",
                Function::new(context.clone(), move |kind: u8| -> i64 {
                    audio_state
                        .borrow_mut()
                        .create_node(kind)
                        .and_then(|id| i64::try_from(id).ok())
                        .unwrap_or(-1)
                })?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_set_wave",
                Function::new(context.clone(), move |id: i64, wave: String| -> bool {
                    id >= 0 && audio_state.borrow_mut().set_wave(id.cast_unsigned(), &wave)
                })?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_start",
                Function::new(context.clone(), move |id: i64, when: f64| -> bool {
                    id >= 0
                        && audio_state
                            .borrow_mut()
                            .start_node(id.cast_unsigned(), Some(when))
                })?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_stop",
                Function::new(context.clone(), move |id: i64, when: f64| -> bool {
                    id >= 0
                        && audio_state
                            .borrow_mut()
                            .stop_node(id.cast_unsigned(), Some(when))
                })?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_connect",
                Function::new(
                    context.clone(),
                    move |source: i64, destination: i64, output: i64, input: i64| -> bool {
                        if source < 0 || destination < 0 || output < 0 || input < 0 {
                            return false;
                        }
                        let (Ok(output), Ok(input)) = (u8::try_from(output), u8::try_from(input))
                        else {
                            return false;
                        };
                        audio_state.borrow_mut().connect_ports(
                            source.cast_unsigned(),
                            destination.cast_unsigned(),
                            output,
                            input,
                        )
                    },
                )?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_connect_param",
                Function::new(
                    context.clone(),
                    move |source: i64, target: i64, output: i64, parameter: i64| -> bool {
                        if source < 0 || target < 0 || output < 0 || parameter < 0 {
                            return false;
                        }
                        let (Ok(output), Ok(parameter)) =
                            (u8::try_from(output), u8::try_from(parameter))
                        else {
                            return false;
                        };
                        audio_state.borrow_mut().connect_param(
                            source.cast_unsigned(),
                            target.cast_unsigned(),
                            output,
                            parameter,
                        )
                    },
                )?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_disconnect_param",
                Function::new(
                    context.clone(),
                    move |source: i64, target: i64, parameter: i64, output: i64| -> bool {
                        if source < 0 || target < 0 || parameter < 0 || output < -1 {
                            return false;
                        }
                        let Ok(parameter) = u8::try_from(parameter) else {
                            return false;
                        };
                        let output = if output < 0 {
                            None
                        } else {
                            let Ok(output) = u8::try_from(output) else {
                                return false;
                            };
                            Some(output)
                        };
                        audio_state.borrow_mut().disconnect_param(
                            source.cast_unsigned(),
                            target.cast_unsigned(),
                            parameter,
                            output,
                        )
                    },
                )?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_disconnect",
                Function::new(
                    context.clone(),
                    move |source: i64, destination: i64, output: i64, input: i64| -> bool {
                        if source < 0 || output < -1 || input < -1 {
                            return false;
                        }
                        let output = if output < 0 {
                            None
                        } else {
                            let Ok(output) = u8::try_from(output) else {
                                return false;
                            };
                            Some(output)
                        };
                        let input = if input < 0 {
                            None
                        } else {
                            let Ok(input) = u8::try_from(input) else {
                                return false;
                            };
                            Some(input)
                        };
                        audio_state.borrow_mut().disconnect(
                            source.cast_unsigned(),
                            (destination >= 0).then_some(destination.cast_unsigned()),
                            output,
                            input,
                        )
                    },
                )?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_channel_count",
                Function::new(context.clone(), move |id: i64| -> i64 {
                    if id < 0 {
                        return 0;
                    }
                    i64::from(audio_state.borrow().channel_count(id.cast_unsigned()))
                })?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_channel_count_set",
                Function::new(context.clone(), move |id: i64, count: i64| -> bool {
                    if id < 0 {
                        return false;
                    }
                    let Ok(count) = u8::try_from(count) else {
                        return false;
                    };
                    audio_state
                        .borrow_mut()
                        .set_channel_count(id.cast_unsigned(), count)
                })?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_channel_count_mode",
                Function::new(context.clone(), move |id: i64| -> String {
                    if id < 0 {
                        return String::new();
                    }
                    audio_state
                        .borrow()
                        .channel_count_mode(id.cast_unsigned())
                        .to_owned()
                })?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_channel_count_mode_set",
                Function::new(context.clone(), move |id: i64, mode: String| -> bool {
                    id >= 0
                        && audio_state
                            .borrow_mut()
                            .set_channel_count_mode(id.cast_unsigned(), &mode)
                })?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_channel_interpretation",
                Function::new(context.clone(), move |id: i64| -> String {
                    if id < 0 {
                        return String::new();
                    }
                    audio_state
                        .borrow()
                        .channel_interpretation(id.cast_unsigned())
                        .to_owned()
                })?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_channel_interpretation_set",
                Function::new(
                    context.clone(),
                    move |id: i64, interpretation: String| -> bool {
                        id >= 0
                            && audio_state
                                .borrow_mut()
                                .set_channel_interpretation(id.cast_unsigned(), &interpretation)
                    },
                )?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_reduction",
                Function::new(context.clone(), move |id: i64| -> f64 {
                    if id < 0 {
                        return 0.0;
                    }
                    audio_state.borrow().reduction(id.cast_unsigned())
                })?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_param_value",
                Function::new(context.clone(), move |id: i64, which: u8| -> f64 {
                    if id < 0 {
                        return f64::NAN;
                    }
                    audio_state
                        .borrow()
                        .param_value(id.cast_unsigned(), which)
                        .unwrap_or(f64::NAN)
                })?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_param_set",
                Function::new(
                    context.clone(),
                    move |id: i64, which: u8, value: f64| -> bool {
                        id >= 0
                            && audio_state.borrow_mut().set_param_value(
                                id.cast_unsigned(),
                                which,
                                value,
                            )
                    },
                )?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_param_schedule",
                Function::new(
                    context.clone(),
                    move |id: i64,
                          which: u8,
                          kind: u8,
                          time: f64,
                          value: f64,
                          time_constant: f64|
                          -> bool {
                        id >= 0
                            && audio_state.borrow_mut().schedule_param(
                                id.cast_unsigned(),
                                which,
                                kind,
                                time,
                                value,
                                time_constant,
                            )
                    },
                )?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_param_cancel",
                Function::new(
                    context.clone(),
                    move |id: i64, which: u8, time: f64| -> bool {
                        id >= 0
                            && audio_state.borrow_mut().cancel_scheduled(
                                id.cast_unsigned(),
                                which,
                                time,
                            )
                    },
                )?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_param_hold",
                Function::new(
                    context.clone(),
                    move |id: i64, which: u8, time: f64| -> bool {
                        id >= 0
                            && audio_state.borrow_mut().cancel_and_hold(
                                id.cast_unsigned(),
                                which,
                                time,
                            )
                    },
                )?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_buffer_configure",
                Function::new(
                    context.clone(),
                    move |id: i64, channels: u8, length: u32, sample_rate: f64| -> bool {
                        id >= 0
                            && audio_state.borrow_mut().configure_buffer(
                                id.cast_unsigned(),
                                channels,
                                length,
                                sample_rate,
                            )
                    },
                )?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_buffer_channel",
                Function::new(
                    context.clone(),
                    move |id: i64, channel: u32, samples: Vec<f64>| -> bool {
                        id >= 0
                            && audio_state.borrow_mut().set_buffer_channel(
                                id.cast_unsigned(),
                                channel,
                                &samples,
                            )
                    },
                )?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_start_buffer",
                Function::new(
                    context.clone(),
                    move |id: i64,
                          when: f64,
                          offset: f64,
                          duration: f64,
                          looped: bool,
                          loop_start: f64,
                          loop_end: f64|
                          -> bool {
                        id >= 0
                            && audio_state.borrow_mut().start_buffer(
                                id.cast_unsigned(),
                                Some(when),
                                offset,
                                (duration >= 0.0).then_some(duration),
                                looped,
                                loop_start,
                                loop_end,
                            )
                    },
                )?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_convolver_configure",
                Function::new(
                    context.clone(),
                    move |id: i64,
                          channels: i64,
                          length: i64,
                          sample_rate: f64,
                          normalize: bool|
                          -> bool {
                        if id < 0 || channels < 0 || length < 0 {
                            return false;
                        }
                        let (Ok(channels), Ok(length)) =
                            (u8::try_from(channels), u32::try_from(length))
                        else {
                            return false;
                        };
                        audio_state.borrow_mut().configure_convolver(
                            id.cast_unsigned(),
                            channels,
                            length,
                            sample_rate,
                            normalize,
                        )
                    },
                )?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_convolver_channel",
                Function::new(
                    context.clone(),
                    move |id: i64, channel: u32, samples: Vec<f64>| -> bool {
                        id >= 0
                            && audio_state.borrow_mut().set_convolver_channel(
                                id.cast_unsigned(),
                                channel,
                                &samples,
                            )
                    },
                )?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_convolver_clear",
                Function::new(context.clone(), move |id: i64| -> bool {
                    id >= 0 && audio_state.borrow_mut().clear_convolver(id.cast_unsigned())
                })?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_waveshaper_curve",
                Function::new(context.clone(), move |id: i64, curve: Vec<f64>| -> bool {
                    id >= 0
                        && audio_state
                            .borrow_mut()
                            .set_waveshaper_curve(id.cast_unsigned(), &curve)
                })?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_waveshaper_oversample",
                Function::new(
                    context.clone(),
                    move |id: i64, oversample: String| -> bool {
                        id >= 0
                            && audio_state
                                .borrow_mut()
                                .set_waveshaper_oversample(id.cast_unsigned(), &oversample)
                    },
                )?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_create_delay",
                Function::new(context.clone(), move |max_delay: f64| -> i64 {
                    audio_state
                        .borrow_mut()
                        .create_delay(max_delay)
                        .and_then(|id| i64::try_from(id).ok())
                        .unwrap_or(-1)
                })?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_create_channel_splitter",
                Function::new(context.clone(), move |outputs: i64| -> i64 {
                    let Ok(outputs) = u8::try_from(outputs) else {
                        return -1;
                    };
                    audio_state
                        .borrow_mut()
                        .create_channel_splitter(outputs)
                        .and_then(|id| i64::try_from(id).ok())
                        .unwrap_or(-1)
                })?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_create_channel_merger",
                Function::new(context.clone(), move |inputs: i64| -> i64 {
                    let Ok(inputs) = u8::try_from(inputs) else {
                        return -1;
                    };
                    audio_state
                        .borrow_mut()
                        .create_channel_merger(inputs)
                        .and_then(|id| i64::try_from(id).ok())
                        .unwrap_or(-1)
                })?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_set_biquad_type",
                Function::new(
                    context.clone(),
                    move |id: i64, filter_type: String| -> bool {
                        id >= 0
                            && audio_state
                                .borrow_mut()
                                .set_biquad_type(id.cast_unsigned(), &filter_type)
                    },
                )?,
            )?;
            let audio_state = Rc::clone(&webaudio);
            globals.set(
                "__rw_webaudio_create_media_source",
                Function::new(context.clone(), move |element: i64| -> i64 {
                    audio_state
                        .borrow_mut()
                        .create_media_source(element)
                        .and_then(|id| i64::try_from(id).ok())
                        .unwrap_or(-1)
                })?,
            )?;

            let font_state = Rc::clone(&web);
            let font_base = base_dir.map(Path::to_owned);
            globals.set(
                "__rw_fontface_load",
                Function::new(
                    context.clone(),
                    move |family: String, source: String, weight: String, style: String| -> bool {
                        let registry = font_state.borrow().canvas_font_registry();
                        crate::css_fonts::register_font_face(
                            &family,
                            &source,
                            &weight,
                            &style,
                            font_base.as_deref(),
                            &registry,
                        )
                    },
                )?,
            )?;
            let image_state = Rc::clone(&web);
            let image_diagnostics = Rc::clone(&diagnostics);
            let image_base = base_dir.map(Path::to_owned);
            globals.set(
                "__rw_load_image",
                Function::new(context.clone(), move |source: String| -> Vec<i64> {
                    load_image_for_web(
                        &image_state,
                        &image_diagnostics,
                        &source,
                        image_base.as_deref(),
                    )
                })?,
            )?;
            let image_state = Rc::clone(&web);
            let image_diagnostics = Rc::clone(&diagnostics);
            let image_base = base_dir.map(Path::to_owned);
            globals.set(
                "__rw_element_load_image",
                Function::new(
                    context.clone(),
                    move |handle: i64, source: String| -> Vec<i64> {
                        let result = load_image_for_web(
                            &image_state,
                            &image_diagnostics,
                            &source,
                            image_base.as_deref(),
                        );
                        if result.first() == Some(&0) {
                            if let Ok(image_id) = u32::try_from(result[1]) {
                                let mut state = image_state.borrow_mut();
                                if state.attach_image_widget(handle, image_id) {
                                    state.set_element_current_source(handle, &source);
                                    return result;
                                }
                            }
                            image_state.borrow_mut().detach_image_widget(handle);
                            return vec![-5];
                        }
                        image_state.borrow_mut().detach_image_widget(handle);
                        result
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_element_image_info",
                Function::new(context.clone(), move |handle: i64| -> Vec<i64> {
                    state.borrow().element_image_info(handle).map_or_else(
                        Vec::new,
                        |(id, width, height)| {
                            vec![i64::from(id), i64::from(width), i64::from(height)]
                        },
                    )
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_element_current_src",
                Function::new(context.clone(), move |handle: i64| -> String {
                    state
                        .borrow()
                        .element_current_source(handle)
                        .unwrap_or_default()
                        .to_owned()
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_element_video_state",
                Function::new(context.clone(), move |handle: i64| -> Vec<f64> {
                    state.borrow().video_timeline_state(handle).map_or_else(
                        Vec::new,
                        |(current, duration, ended)| {
                            vec![current, duration, if ended { 1.0 } else { 0.0 }]
                        },
                    )
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_element_set_video_time",
                Function::new(context.clone(), move |handle: i64, seconds: f64| -> bool {
                    state.borrow_mut().set_video_current_time(handle, seconds)
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_element_load_video",
                Function::new(
                    context.clone(),
                    move |handle: i64, source: String| -> Vec<i64> {
                        state
                            .borrow_mut()
                            .replace_video_source(handle, &source)
                            .map_or_else(Vec::new, |(id, width, height)| {
                                vec![0, i64::from(id), i64::from(width), i64::from(height)]
                            })
                    },
                )?,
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
            host!("__rw_svg_total_length", |doc: &mut WebDocument, handle| {
                doc.svg_total_length(handle).into_iter().collect::<Vec<_>>()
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
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_clear_backing",
                Function::new(context.clone(), move |handle: i64| {
                    if let Some(surface) = state.borrow().canvas_surface(handle) {
                        surface.clear_backing_store();
                    }
                })?,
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
            canvas_string!(
                "__rw_canvas_filter",
                "__rw_canvas_set_filter",
                filter,
                set_filter
            );

            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_create_linear_gradient",
                Function::new(
                    context.clone(),
                    move |handle: i64, x0: f32, y0: f32, x1: f32, y1: f32| -> i64 {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .map_or(-1, |surface| surface.create_linear_gradient(x0, y0, x1, y1))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_create_radial_gradient",
                Function::new(
                    context.clone(),
                    move |handle: i64,
                          x0: f32,
                          y0: f32,
                          r0: f32,
                          x1: f32,
                          y1: f32,
                          r1: f32|
                          -> i64 {
                        state.borrow().canvas_surface(handle).map_or(-1, |surface| {
                            surface.create_radial_gradient(x0, y0, r0, x1, y1, r1)
                        })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_create_conic_gradient",
                Function::new(
                    context.clone(),
                    move |handle: i64, start_angle: f32, x: f32, y: f32| -> i64 {
                        state.borrow().canvas_surface(handle).map_or(-1, |surface| {
                            surface.create_conic_gradient(start_angle, x, y)
                        })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_gradient_add_stop",
                Function::new(
                    context.clone(),
                    move |handle: i64, gradient: u32, offset: f32, color: String| -> u8 {
                        state.borrow().canvas_surface(handle).map_or(3, |surface| {
                            surface.add_gradient_stop(gradient, offset, &color)
                        })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_set_fill_gradient",
                Function::new(context.clone(), move |handle: i64, gradient: u32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.set_fill_gradient(gradient))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_set_stroke_gradient",
                Function::new(context.clone(), move |handle: i64, gradient: u32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.set_stroke_gradient(gradient))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_fill_gradient_id",
                Function::new(context.clone(), move |handle: i64| -> i64 {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or(-1, |surface| surface.fill_gradient_id())
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_stroke_gradient_id",
                Function::new(context.clone(), move |handle: i64| -> i64 {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or(-1, |surface| surface.stroke_gradient_id())
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_create_pattern_canvas",
                Function::new(
                    context.clone(),
                    move |handle: i64, source: i64, repetition: String| -> i64 {
                        let web = state.borrow();
                        let (Some(destination), Some(source)) =
                            (web.canvas_surface(handle), web.canvas_surface(source))
                        else {
                            return -1;
                        };
                        destination.create_pattern_from_canvas(&source, &repetition)
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_create_pattern_image",
                Function::new(
                    context.clone(),
                    move |handle: i64, image_id: u32, repetition: String| -> i64 {
                        let web = state.borrow();
                        let Some(surface) = web.canvas_surface(handle) else {
                            return -1;
                        };
                        let Some((width, height, pixels)) = web.decoded_image(image_id) else {
                            return -1;
                        };
                        surface.create_pattern_from_premultiplied(
                            width,
                            height,
                            pixels.as_ref().clone(),
                            &repetition,
                        )
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_pattern_set_transform",
                Function::new(
                    context.clone(),
                    move |handle: i64, pattern: u32, values: Vec<f32>| -> bool {
                        let Ok(matrix): Result<[f32; 6], _> = values.try_into() else {
                            return false;
                        };
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| surface.set_pattern_transform(pattern, matrix))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_set_fill_pattern",
                Function::new(context.clone(), move |handle: i64, pattern: u32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.set_fill_pattern(pattern))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_set_stroke_pattern",
                Function::new(context.clone(), move |handle: i64, pattern: u32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.set_stroke_pattern(pattern))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_fill_pattern_id",
                Function::new(context.clone(), move |handle: i64| -> i64 {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or(-1, |surface| surface.fill_pattern_id())
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_stroke_pattern_id",
                Function::new(context.clone(), move |handle: i64| -> i64 {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or(-1, |surface| surface.stroke_pattern_id())
                })?,
            )?;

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
                "__rw_canvas_set_line_dash",
                Function::new(
                    context.clone(),
                    move |handle: i64, values: Vec<f32>| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| surface.set_line_dash(values))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_line_dashes",
                Function::new(context.clone(), move |handle: i64| -> Vec<f32> {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or_else(Vec::new, |surface| surface.line_dashes())
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_set_line_dash_offset",
                Function::new(context.clone(), move |handle: i64, value: f32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.set_line_dash_offset(value))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_line_dash_offset",
                Function::new(context.clone(), move |handle: i64| -> f32 {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or(0.0, |surface| surface.line_dash_offset())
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
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_set_shadow_color",
                Function::new(context.clone(), move |handle: i64, value: String| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.set_shadow_color(&value))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_shadow_color",
                Function::new(context.clone(), move |handle: i64| -> String {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or_else(String::new, |surface| surface.shadow_color())
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_set_shadow_blur",
                Function::new(context.clone(), move |handle: i64, value: f32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.set_shadow_blur(value))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_shadow_blur",
                Function::new(context.clone(), move |handle: i64| -> f32 {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or(0.0, |surface| surface.shadow_blur())
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_set_shadow_offset_x",
                Function::new(context.clone(), move |handle: i64, value: f32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.set_shadow_offset_x(value))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_shadow_offset_x",
                Function::new(context.clone(), move |handle: i64| -> f32 {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or(0.0, |surface| surface.shadow_offset_x())
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_set_shadow_offset_y",
                Function::new(context.clone(), move |handle: i64, value: f32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.set_shadow_offset_y(value))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_shadow_offset_y",
                Function::new(context.clone(), move |handle: i64| -> f32 {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or(0.0, |surface| surface.shadow_offset_y())
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_set_letter_spacing",
                Function::new(context.clone(), move |handle: i64, value: f32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.set_letter_spacing(value))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_letter_spacing",
                Function::new(context.clone(), move |handle: i64| -> f32 {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or(0.0, |surface| surface.letter_spacing())
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_set_word_spacing",
                Function::new(context.clone(), move |handle: i64, value: f32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.set_word_spacing(value))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_word_spacing",
                Function::new(context.clone(), move |handle: i64| -> f32 {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or(0.0, |surface| surface.word_spacing())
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
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_fill_path_data",
                Function::new(
                    context.clone(),
                    move |handle: i64, values: Vec<f32>, even_odd: bool| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| surface.fill_encoded_path(&values, even_odd))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_stroke_path_data",
                Function::new(
                    context.clone(),
                    move |handle: i64, values: Vec<f32>| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| surface.stroke_encoded_path(&values))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_clip_path_data",
                Function::new(
                    context.clone(),
                    move |handle: i64, values: Vec<f32>, even_odd: bool| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| surface.clip_encoded_path(&values, even_odd))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_point_in_path_data",
                Function::new(
                    context.clone(),
                    move |handle: i64, values: Vec<f32>, x: f32, y: f32, even_odd: bool| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.point_in_encoded_path(&values, x, y, even_odd)
                            })
                    },
                )?,
            )?;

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
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_transform_values",
                Function::new(context.clone(), move |handle: i64| -> Vec<f32> {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or_else(Vec::new, |surface| surface.transform_values().to_vec())
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_point_in_stroke_path_data",
                Function::new(
                    context.clone(),
                    move |handle: i64, values: Vec<f32>, x: f32, y: f32| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| surface.point_in_encoded_stroke(&values, x, y))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_reset_context",
                Function::new(context.clone(), move |handle: i64| {
                    if let Some(surface) = state.borrow().canvas_surface(handle) {
                        surface.reset();
                    }
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_is_point_in_path",
                Function::new(
                    context.clone(),
                    move |handle: i64, x: f32, y: f32, even_odd: bool| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| surface.is_point_in_path(x, y, even_odd))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_is_point_in_stroke",
                Function::new(
                    context.clone(),
                    move |handle: i64, x: f32, y: f32| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| surface.is_point_in_stroke(x, y))
                    },
                )?,
            )?;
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
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_round_rect",
                Function::new(
                    context.clone(),
                    move |handle: i64, x: f32, y: f32, width: f32, height: f32, radii: Vec<f32>| {
                        if radii.len() == 4
                            && let Some(surface) = state.borrow().canvas_surface(handle)
                        {
                            surface.round_rect(
                                x,
                                y,
                                width,
                                height,
                                [radii[0], radii[1], radii[2], radii[3]],
                            );
                        }
                    },
                )?,
            )?;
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
            canvas_f32!("__rw_canvas_arc_to", |s, x1, y1, x2, y2, radius| s
                .arc_to(x1, y1, x2, y2, radius));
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
                "__rw_canvas_export_bytes",
                Function::new(
                    context.clone(),
                    move |handle: i64, mime: String, quality: f32| -> Vec<u8> {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .and_then(|surface| surface.encode_export(&mime, quality))
                            .unwrap_or_default()
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_export_data_url",
                Function::new(
                    context.clone(),
                    move |handle: i64, mime: String, quality: f32| -> String {
                        state.borrow().canvas_surface(handle).map_or_else(
                            || "data:,".to_owned(),
                            |surface| surface.export_data_url(&mime, quality),
                        )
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
                "__rw_canvas_fill_text",
                Function::new(
                    context.clone(),
                    move |handle: i64, text: String, x: f32, y: f32| -> u8 {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .map_or(1, |surface| surface.fill_text(&text, x, y))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_stroke_text",
                Function::new(
                    context.clone(),
                    move |handle: i64, text: String, x: f32, y: f32| -> u8 {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .map_or(1, |surface| surface.stroke_text(&text, x, y))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_measure_text",
                Function::new(
                    context.clone(),
                    move |handle: i64, text: String| -> Vec<f32> {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .map_or_else(Vec::new, |surface| surface.measure_text(&text))
                    },
                )?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_viewport_height",
                Function::new(context.clone(), move || -> u32 {
                    state.borrow().options().height
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_draw_canvas",
                Function::new(
                    context.clone(),
                    move |destination: i64, source: i64, args: Vec<f32>| -> u8 {
                        let web = state.borrow();
                        let (Some(destination), Some(source)) =
                            (web.canvas_surface(destination), web.canvas_surface(source))
                        else {
                            return 1;
                        };
                        destination.draw_canvas_from(&source, &args)
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_decoded_image_rgba",
                Function::new(context.clone(), move |image_id: u32| -> Vec<u8> {
                    let web = state.borrow();
                    let Some((_, _, pixels)) = web.decoded_image(image_id) else {
                        return Vec::new();
                    };
                    let mut output = Vec::with_capacity(pixels.len());
                    for pixel in pixels.as_chunks::<4>().0 {
                        let alpha = pixel[3];
                        let unpremultiply = |channel: u8| -> u8 {
                            if alpha == 0 {
                                0
                            } else {
                                u8::try_from(
                                    ((u16::from(channel) * 255 + u16::from(alpha) / 2)
                                        / u16::from(alpha))
                                    .min(255),
                                )
                                .unwrap_or(255)
                            }
                        };
                        output.extend_from_slice(&[
                            unpremultiply(pixel[0]),
                            unpremultiply(pixel[1]),
                            unpremultiply(pixel[2]),
                            alpha,
                        ]);
                    }
                    output
                })?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_canvas_draw_decoded_image",
                Function::new(
                    context.clone(),
                    move |destination: i64, image_id: u32, args: Vec<f32>| -> u8 {
                        let web = state.borrow();
                        let Some(surface) = web.canvas_surface(destination) else {
                            return 1;
                        };
                        let Some((width, height, pixels)) = web.decoded_image(image_id) else {
                            return 1;
                        };
                        surface.draw_premultiplied_from(
                            width,
                            height,
                            pixels.as_ref().clone(),
                            &args,
                        )
                    },
                )?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_clear_color",
                Function::new(
                    context.clone(),
                    move |handle: i64, red: f32, green: f32, blue: f32, alpha: f32| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.webgl_clear_color(red, green, blue, alpha)
                            })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_color_mask",
                Function::new(
                    context.clone(),
                    move |handle: i64, red: bool, green: bool, blue: bool, alpha: bool| {
                        if let Some(surface) = state.borrow().canvas_surface(handle) {
                            surface.webgl_color_mask([red, green, blue, alpha]);
                        }
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_scissor",
                Function::new(
                    context.clone(),
                    move |handle: i64, x: i32, y: i32, width: i32, height: i32| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| surface.webgl_scissor(x, y, width, height))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_enable_scissor",
                Function::new(context.clone(), move |handle: i64, enabled: bool| {
                    if let Some(surface) = state.borrow().canvas_surface(handle) {
                        surface.webgl_enable_scissor(enabled);
                    }
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_enable_blend",
                Function::new(context.clone(), move |handle: i64, enabled: bool| {
                    if let Some(surface) = state.borrow().canvas_surface(handle) {
                        surface.webgl_enable_blend(enabled);
                    }
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_enable_depth",
                Function::new(context.clone(), move |handle: i64, enabled: bool| {
                    if let Some(surface) = state.borrow().canvas_surface(handle) {
                        surface.webgl_enable_depth(enabled);
                    }
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_depth_func",
                Function::new(context.clone(), move |handle: i64, function: u32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.webgl_depth_func(function))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_depth_mask",
                Function::new(context.clone(), move |handle: i64, enabled: bool| {
                    if let Some(surface) = state.borrow().canvas_surface(handle) {
                        surface.webgl_depth_mask(enabled);
                    }
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_clear_depth",
                Function::new(context.clone(), move |handle: i64, depth: f32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.webgl_clear_depth(depth))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_enable_cull",
                Function::new(context.clone(), move |handle: i64, enabled: bool| {
                    if let Some(surface) = state.borrow().canvas_surface(handle) {
                        surface.webgl_enable_cull(enabled);
                    }
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_cull_face",
                Function::new(context.clone(), move |handle: i64, mode: u32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.webgl_cull_face(mode))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_front_face",
                Function::new(context.clone(), move |handle: i64, mode: u32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.webgl_front_face(mode))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_enable_stencil",
                Function::new(context.clone(), move |handle: i64, enabled: bool| {
                    if let Some(surface) = state.borrow().canvas_surface(handle) {
                        surface.webgl_enable_stencil(enabled);
                    }
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_stencil_func",
                Function::new(
                    context.clone(),
                    move |handle: i64,
                          face: u32,
                          function: u32,
                          reference: i32,
                          mask: u32|
                          -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.webgl_stencil_func(face, function, reference, mask)
                            })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_stencil_mask",
                Function::new(
                    context.clone(),
                    move |handle: i64, face: u32, mask: u32| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| surface.webgl_stencil_mask(face, mask))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_stencil_op",
                Function::new(
                    context.clone(),
                    move |handle: i64, face: u32, fail: u32, depth_fail: u32, pass: u32| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.webgl_stencil_op(face, fail, depth_fail, pass)
                            })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_clear_stencil",
                Function::new(context.clone(), move |handle: i64, value: i32| {
                    if let Some(surface) = state.borrow().canvas_surface(handle) {
                        surface.webgl_clear_stencil(value);
                    }
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_blend_func",
                Function::new(
                    context.clone(),
                    move |handle: i64, source: u32, destination: u32| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| surface.webgl_blend_func(source, destination))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_blend_func_separate",
                Function::new(
                    context.clone(),
                    move |handle: i64,
                          source_rgb: u32,
                          destination_rgb: u32,
                          source_alpha: u32,
                          destination_alpha: u32|
                          -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.webgl_blend_func_separate(
                                    source_rgb,
                                    destination_rgb,
                                    source_alpha,
                                    destination_alpha,
                                )
                            })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_viewport",
                Function::new(
                    context.clone(),
                    move |handle: i64, x: i32, y: i32, width: i32, height: i32| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| surface.webgl_viewport(x, y, width, height))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_clear",
                Function::new(context.clone(), move |handle: i64, mask: u32| {
                    if let Some(surface) = state.borrow().canvas_surface(handle) {
                        surface.webgl_clear(mask);
                    }
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_blend_equation",
                Function::new(context.clone(), move |handle: i64, equation: u32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.webgl_blend_equation(equation))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_blend_equation_separate",
                Function::new(
                    context.clone(),
                    move |handle: i64, color: u32, alpha: u32| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.webgl_blend_equation_separate(color, alpha)
                            })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_blend_color",
                Function::new(context.clone(), move |handle: i64, values: Vec<f32>| {
                    if values.len() == 4
                        && let Some(surface) = state.borrow().canvas_surface(handle)
                    {
                        surface.webgl_blend_color([values[0], values[1], values[2], values[3]]);
                    }
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_read_pixels",
                Function::new(
                    context.clone(),
                    move |handle: i64, x: i32, y: i32, width: i32, height: i32| -> Vec<u8> {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .map_or_else(Vec::new, |surface| {
                                surface.webgl_read_pixels(x, y, width, height)
                            })
                    },
                )?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_glsl_compile",
                Function::new(
                    context.clone(),
                    move |handle: i64,
                          existing_id: u32,
                          shader_type: u32,
                          source: String|
                          -> Vec<String> {
                        let Some(surface) = state.borrow().canvas_surface(handle) else {
                            return vec![
                                "0".to_owned(),
                                existing_id.to_string(),
                                "missing surface".to_owned(),
                            ];
                        };
                        let (id, compiled, log) =
                            surface.webgl_glsl_compile(existing_id, shader_type, &source);
                        vec![u8::from(compiled).to_string(), id.to_string(), log]
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_glsl_delete_shader",
                Function::new(context.clone(), move |handle: i64, id: u32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.webgl_glsl_delete_shader(id))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_glsl_link",
                Function::new(
                    context.clone(),
                    move |handle: i64,
                          vertex_id: u32,
                          fragment_id: u32,
                          names: Vec<String>,
                          locations: Vec<u32>|
                          -> Vec<String> {
                        let Some(surface) = state.borrow().canvas_surface(handle) else {
                            return vec![
                                "0".to_owned(),
                                "0".to_owned(),
                                "missing surface".to_owned(),
                                String::new(),
                            ];
                        };
                        let (linked, id, log, reflection) =
                            surface.webgl_glsl_link(vertex_id, fragment_id, &names, &locations);
                        vec![
                            u8::from(linked).to_string(),
                            id.to_string(),
                            log,
                            reflection,
                        ]
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_glsl_delete_program",
                Function::new(context.clone(), move |handle: i64, id: u32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.webgl_glsl_delete_program(id))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_glsl_uniform",
                Function::new(
                    context.clone(),
                    move |handle: i64,
                          program_id: u32,
                          location: i32,
                          kind: u32,
                          values: Vec<f32>|
                          -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.webgl_glsl_uniform(program_id, location, kind, &values)
                            })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_glsl_draw",
                Function::new(
                    context.clone(),
                    move |handle: i64, program_id: u32, arguments: Vec<i64>| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| surface.webgl_glsl_draw(program_id, &arguments))
                    },
                )?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_create_buffer",
                Function::new(context.clone(), move |handle: i64| -> u32 {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or(0, |surface| surface.webgl_create_buffer())
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_delete_buffer",
                Function::new(context.clone(), move |handle: i64, id: u32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.webgl_delete_buffer(id))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_buffer_data",
                Function::new(
                    context.clone(),
                    move |handle: i64, id: u32, data: Vec<u8>| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| surface.webgl_buffer_data(id, data))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_buffer_sub_data",
                Function::new(
                    context.clone(),
                    move |handle: i64, id: u32, offset: u32, data: Vec<u8>| -> bool {
                        let Ok(offset) = usize::try_from(offset) else {
                            return false;
                        };
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| surface.webgl_buffer_sub_data(id, offset, &data))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_buffer_size",
                Function::new(context.clone(), move |handle: i64, id: u32| -> Vec<i64> {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .and_then(|surface| surface.webgl_buffer_size(id))
                        .and_then(|size| i64::try_from(size).ok())
                        .map_or_else(Vec::new, |size| vec![size])
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_create_framebuffer",
                Function::new(context.clone(), move |handle: i64| -> u32 {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or(0, |surface| surface.webgl_create_framebuffer())
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_delete_framebuffer",
                Function::new(context.clone(), move |handle: i64, id: u32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.webgl_delete_framebuffer(id))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_bind_framebuffer",
                Function::new(context.clone(), move |handle: i64, id: u32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.webgl_bind_framebuffer(id))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_create_renderbuffer",
                Function::new(context.clone(), move |handle: i64| -> u32 {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or(0, |surface| surface.webgl_create_renderbuffer())
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_delete_renderbuffer",
                Function::new(context.clone(), move |handle: i64, id: u32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.webgl_delete_renderbuffer(id))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_bind_renderbuffer",
                Function::new(context.clone(), move |handle: i64, id: u32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.webgl_bind_renderbuffer(id))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_renderbuffer_storage",
                Function::new(
                    context.clone(),
                    move |handle: i64, width: i32, height: i32, internal_format: u32| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.webgl_renderbuffer_storage(width, height, internal_format)
                            })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_framebuffer_texture_2d",
                Function::new(
                    context.clone(),
                    move |handle: i64, attachment: u32, texture: u32, level: i32| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.webgl_framebuffer_texture_2d(attachment, texture, level)
                            })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_framebuffer_renderbuffer",
                Function::new(
                    context.clone(),
                    move |handle: i64, attachment: u32, renderbuffer: u32| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.webgl_framebuffer_renderbuffer(attachment, renderbuffer)
                            })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_check_framebuffer_status",
                Function::new(context.clone(), move |handle: i64| -> u32 {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or(0, |surface| surface.webgl_check_framebuffer_status())
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_create_texture",
                Function::new(context.clone(), move |handle: i64| -> u32 {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .map_or(0, |surface| surface.webgl_create_texture())
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_delete_texture",
                Function::new(context.clone(), move |handle: i64, id: u32| -> bool {
                    state
                        .borrow()
                        .canvas_surface(handle)
                        .is_some_and(|surface| surface.webgl_delete_texture(id))
                })?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_generate_mipmap",
                Function::new(
                    context.clone(),
                    move |handle: i64, id: u32, target: u32| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| surface.webgl_generate_mipmap(id, target))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_bind_texture",
                Function::new(
                    context.clone(),
                    move |handle: i64, unit: u32, target: u32, id: u32| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| surface.webgl_bind_texture(unit, target, id))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_tex_parameter",
                Function::new(
                    context.clone(),
                    move |handle: i64, id: u32, name: u32, value: i32| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| surface.webgl_tex_parameter(id, name, value))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_tex_image_2d",
                Function::new(
                    context.clone(),
                    move |handle: i64, id: u32, values: Vec<i64>, pixels: Vec<u8>| -> bool {
                        if values.len() != 8 {
                            return false;
                        }
                        let Ok(target) = u32::try_from(values[0]) else {
                            return false;
                        };
                        let Ok(internal_format) = u32::try_from(values[2]) else {
                            return false;
                        };
                        let Ok(format) = u32::try_from(values[6]) else {
                            return false;
                        };
                        let Ok(kind) = u32::try_from(values[7]) else {
                            return false;
                        };
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.webgl_tex_image_2d(
                                    id,
                                    target,
                                    i32::try_from(values[1]).unwrap_or(-1),
                                    internal_format,
                                    i32::try_from(values[3]).unwrap_or(-1),
                                    i32::try_from(values[4]).unwrap_or(-1),
                                    i32::try_from(values[5]).unwrap_or(-1),
                                    format,
                                    kind,
                                    pixels,
                                )
                            })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_tex_storage_2d",
                Function::new(
                    context.clone(),
                    move |handle: i64,
                          id: u32,
                          target: u32,
                          levels: i32,
                          internal_format: u32,
                          width: i32,
                          height: i32|
                          -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.webgl_tex_storage_2d(
                                    id,
                                    target,
                                    levels,
                                    internal_format,
                                    width,
                                    height,
                                )
                            })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_tex_sub_image_2d",
                Function::new(
                    context.clone(),
                    move |handle: i64, id: u32, values: Vec<i64>, pixels: Vec<u8>| -> bool {
                        if values.len() != 8 {
                            return false;
                        }
                        let (Ok(target), Ok(format), Ok(kind)) = (
                            u32::try_from(values[0]),
                            u32::try_from(values[6]),
                            u32::try_from(values[7]),
                        ) else {
                            return false;
                        };
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.webgl_tex_sub_image_2d(
                                    id,
                                    target,
                                    i32::try_from(values[1]).unwrap_or(-1),
                                    i32::try_from(values[2]).unwrap_or(-1),
                                    i32::try_from(values[3]).unwrap_or(-1),
                                    i32::try_from(values[4]).unwrap_or(-1),
                                    i32::try_from(values[5]).unwrap_or(-1),
                                    format,
                                    kind,
                                    &pixels,
                                )
                            })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_texture_level_info",
                Function::new(
                    context.clone(),
                    move |handle: i64, id: u32, target: u32, level: i32| -> Vec<i64> {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .and_then(|surface| surface.webgl_texture_level_info(id, target, level))
                            .unwrap_or_default()
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_texture_level_pixels",
                Function::new(
                    context.clone(),
                    move |handle: i64, id: u32, target: u32, level: i32| -> Vec<u8> {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .map_or_else(Vec::new, |surface| {
                                surface.webgl_texture_level_pixels(id, target, level)
                            })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_vertex_attrib_pointer",
                Function::new(
                    context.clone(),
                    move |handle: i64, values: Vec<i64>| -> bool {
                        if values.len() != 7 {
                            return false;
                        }
                        let Ok(kind) = u32::try_from(values[2]) else {
                            return false;
                        };
                        let buffer = if values[6] > 0 {
                            u32::try_from(values[6].cast_unsigned()).ok()
                        } else {
                            None
                        };
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.webgl_vertex_attrib_pointer(
                                    i32::try_from(values[0]).unwrap_or(-1),
                                    i32::try_from(values[1]).unwrap_or(-1),
                                    kind,
                                    values[3] != 0,
                                    i32::try_from(values[4]).unwrap_or(-1),
                                    i32::try_from(values[5]).unwrap_or(-1),
                                    buffer,
                                )
                            })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_enable_vertex_attrib",
                Function::new(
                    context.clone(),
                    move |handle: i64, index: i32, enabled: bool| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.webgl_enable_vertex_attrib(index, enabled)
                            })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_vertex_attrib_constant",
                Function::new(
                    context.clone(),
                    move |handle: i64, index: i32, x: f32, y: f32, z: f32, w: f32| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.webgl_vertex_attrib_constant(index, [x, y, z, w])
                            })
                    },
                )?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_uniform4f",
                Function::new(
                    context.clone(),
                    move |handle: i64, location: i32, x: f32, y: f32, z: f32, w: f32| -> bool {
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| surface.webgl_uniform4f(location, [x, y, z, w]))
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_uniform_matrix4fv",
                Function::new(
                    context.clone(),
                    move |handle: i64, location: i32, values: Vec<f32>| -> bool {
                        if values.len() != 16 {
                            return false;
                        }
                        let mut matrix = [0.0_f32; 16];
                        matrix.copy_from_slice(&values);
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.webgl_uniform_matrix4fv(location, &matrix)
                            })
                    },
                )?,
            )?;
            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_draw_simple_triangles",
                Function::new(
                    context.clone(),
                    move |handle: i64, values: Vec<i64>, color: Vec<f32>| -> bool {
                        if values.len() != 6 || color.len() != 4 {
                            return false;
                        }
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.webgl_draw_simple_triangles(
                                    i32::try_from(values[0]).unwrap_or(-1),
                                    i32::try_from(values[1]).unwrap_or(-1),
                                    i32::try_from(values[2]).unwrap_or(-1),
                                    [color[0], color[1], color[2], color[3]],
                                    i32::try_from(values[5]).unwrap_or(-1),
                                    i32::try_from(values[3]).unwrap_or(-1),
                                    i32::try_from(values[4]).unwrap_or(-1),
                                )
                            })
                    },
                )?,
            )?;

            let state = Rc::clone(&web);
            globals.set(
                "__rw_webgl_draw_simple_elements",
                Function::new(
                    context.clone(),
                    move |handle: i64, values: Vec<i64>, color: Vec<f32>| -> bool {
                        if values.len() != 8 || color.len() != 4 {
                            return false;
                        }
                        let Ok(index_kind) = u32::try_from(values[3]) else {
                            return false;
                        };
                        let Ok(index_buffer) = u32::try_from(values[6]) else {
                            return false;
                        };
                        state
                            .borrow()
                            .canvas_surface(handle)
                            .is_some_and(|surface| {
                                surface.webgl_draw_simple_elements(
                                    i32::try_from(values[0]).unwrap_or(-1),
                                    i32::try_from(values[1]).unwrap_or(-1),
                                    i32::try_from(values[2]).unwrap_or(-1),
                                    [color[0], color[1], color[2], color[3]],
                                    i32::try_from(values[7]).unwrap_or(-1),
                                    index_kind,
                                    i32::try_from(values[4]).unwrap_or(-1),
                                    i32::try_from(values[5]).unwrap_or(-1),
                                    index_buffer,
                                )
                            })
                    },
                )?,
            )?;

            Ok(())
        })?;

        script.execute(include_str!("dom_bootstrap.js"))?;
        let document = Self {
            web,
            script,
            diagnostics,
            pending_scripts,
            import_map: RefCell::new(ModuleImportMap::default()),
            base_dir: base_dir.map(Path::to_owned),
            webaudio,
        };
        document.preload_markup_images();
        document.run_document_scripts()?;
        Ok(document)
    }

    fn preload_markup_images(&self) {
        let images = self.web.borrow().image_elements();
        for (handle, source) in images {
            let result = load_image_for_web(
                &self.web,
                &self.diagnostics,
                &source,
                self.base_dir.as_deref(),
            );
            if result.first() == Some(&0)
                && let Ok(image_id) = u32::try_from(result[1])
            {
                let mut web = self.web.borrow_mut();
                if web.attach_image_widget(handle, image_id) {
                    web.set_element_current_source(handle, &source);
                }
            }
        }
    }

    fn run_document_scripts(&self) -> Result<(), WebRenderError> {
        let scripts = self.web.borrow().document_scripts();
        *self.import_map.borrow_mut() = self.document_import_map(&scripts)?;
        let mut deferred_modules = Vec::new();
        for (index, script) in scripts.into_iter().enumerate() {
            let label = format!("script[{index}]");
            if is_module_script(&script) {
                deferred_modules.push((label, script));
                continue;
            }
            self.execute_script_element(&script, &label)?;
            self.run_pending_dynamic_scripts()?;
        }
        for (label, script) in deferred_modules {
            self.execute_script_element(&script, &label)?;
            self.run_pending_dynamic_scripts()?;
        }
        self.script.execute(
            "document.readyState = 'interactive'; document.dispatchEvent(new Event('DOMContentLoaded', { bubbles: true }));",
        )?;
        self.run_pending_dynamic_scripts()?;
        self.script.execute(
            "document.readyState = 'complete'; window.dispatchEvent(new Event('load'));",
        )?;
        self.run_pending_dynamic_scripts()?;
        Ok(())
    }

    fn document_import_map(
        &self,
        scripts: &[DocumentScript],
    ) -> Result<ModuleImportMap, WebRenderError> {
        let mut resolved = ModuleImportMap::default();
        for (index, script) in scripts.iter().enumerate() {
            if !script
                .script_type
                .split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .eq_ignore_ascii_case("importmap")
            {
                continue;
            }
            let label = format!("script[{index}] import map");
            parse_import_map_element(
                self.base_dir.as_deref(),
                &label,
                &script.source,
                script.src.as_deref(),
                &mut resolved,
            )?;
        }
        Ok(resolved)
    }

    fn execute_script_element(
        &self,
        script: &DocumentScript,
        label: &str,
    ) -> Result<bool, WebRenderError> {
        if script.nomodule {
            return Ok(false);
        }
        if is_module_script(script) {
            return self.execute_module_script(script, label);
        }
        let script_type = script
            .script_type
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let is_classic = script_type.is_empty()
            || script_type.contains("javascript")
            || script_type.contains("ecmascript");
        if !is_classic {
            // Data blocks such as application/json are intentionally inert.
            return Ok(false);
        }

        let external = script.src.is_some();
        let code = if let Some(source) = script.src.as_deref() {
            let lower = source.trim().to_ascii_lowercase();
            if lower.starts_with("http://") || lower.starts_with("https://") {
                match crate::assets::load_reference(source, None) {
                    Ok(bytes) => String::from_utf8(bytes).map_err(|_| {
                        WebRenderError::Resource(format!(
                            "remote classic script is not UTF-8: {source}"
                        ))
                    })?,
                    Err(error) if error.starts_with("network resource fetching is disabled:") => {
                        self.diagnostics.borrow_mut().push(WebDiagnostic::new(
                            "remote_classic_script_skipped",
                            "script_compatibility",
                            "warning",
                            format!(
                                "{label} external source '{source}' was skipped: only local file scripts are supported"
                            ),
                            true,
                        ));
                        return Ok(false);
                    }
                    Err(error) => return Err(WebRenderError::Resource(error)),
                }
            } else {
                let Some(path) = resolve_local_script(self.base_dir.as_deref(), source) else {
                    self.diagnostics.borrow_mut().push(WebDiagnostic::new(
                        "classic_script_source_skipped",
                        "script_compatibility",
                        "warning",
                        format!(
                            "{label} external source '{source}' was skipped: only local file scripts are supported"
                        ),
                        true,
                    ));
                    return Ok(false);
                };
                fs::read_to_string(&path)
                    .map_err(|source| WebRenderError::ReadFile { path, source })?
            }
        } else {
            script.source.clone()
        };
        if code.trim().is_empty() {
            return Ok(false);
        }

        self.script.execute(&format!(
            "document.currentScript = __rw_node({});",
            script.handle
        ))?;
        let execution = self.script.execute(&code);
        let _ = self.script.execute("document.currentScript = null;");
        execution?;
        if external {
            self.script.execute(&format!(
                "var __rw_loaded_script = __rw_node({}); if (__rw_loaded_script) __rw_loaded_script.dispatchEvent(new Event('load'));",
                script.handle
            ))?;
        }
        Ok(true)
    }

    fn execute_module_script(
        &self,
        script: &DocumentScript,
        label: &str,
    ) -> Result<bool, WebRenderError> {
        let external = script.src.is_some();
        if let Some(source) = script.src.as_deref()
            && (source.trim().starts_with("http://") || source.trim().starts_with("https://"))
        {
            let graph = match crate::assets::remote_module_graph(source.trim()) {
                Ok(graph) => graph,
                Err(error) if error.starts_with("network resource fetching is disabled:") => {
                    self.diagnostics.borrow_mut().push(WebDiagnostic::new(
                        "remote_module_skipped",
                        "module_compatibility",
                        "warning",
                        format!(
                            "{label} module source '{source}' was skipped: only local file modules are supported"
                        ),
                        true,
                    ));
                    return Ok(false);
                }
                Err(error) => return Err(WebRenderError::Resource(error)),
            };
            let canonical = blitz_traits::net::Url::parse(source.trim())
                .map_err(|error| {
                    WebRenderError::Resource(format!("invalid remote module URL: {error}"))
                })?
                .to_string();
            self.script.evaluate_remote_module(&canonical, &graph)?;
            self.script.execute(&format!(
                "var __rw_loaded_module = __rw_node({}); if (__rw_loaded_module) __rw_loaded_module.dispatchEvent(new Event('load'));",
                script.handle
            ))?;
            return Ok(true);
        }
        let (entry_name, base_dir, source) = if let Some(source) = script.src.as_deref() {
            let Some(path) = resolve_local_script(self.base_dir.as_deref(), source) else {
                self.diagnostics.borrow_mut().push(WebDiagnostic::new(
                    "module_source_skipped",
                    "module_compatibility",
                    "warning",
                    format!(
                        "{label} module source '{source}' was skipped: only local file modules are supported"
                    ),
                    true,
                ));
                return Ok(false);
            };
            let source = fs::read_to_string(&path).map_err(|source| WebRenderError::ReadFile {
                path: path.clone(),
                source,
            })?;
            // External module URLs resolve from the real importing file. A
            // relative CLI input otherwise leaves both the entry name and its
            // base directory relative, so the entry gets joined to its own
            // parent a second time.
            let path = fs::canonicalize(&path).unwrap_or(path);
            let base = path.parent().unwrap_or_else(|| Path::new(".")).to_owned();
            (path.to_string_lossy().into_owned(), base, source)
        } else {
            let base = if let Some(base) = &self.base_dir {
                base.clone()
            } else {
                std::env::current_dir().map_err(|source| WebRenderError::ReadFile {
                    path: PathBuf::from("."),
                    source,
                })?
            };
            (
                format!("__rw_inline_module_{}.mjs", script.handle),
                base,
                script.source.clone(),
            )
        };
        if source.trim().is_empty() {
            return Ok(false);
        }
        self.script.evaluate_module_with_import_map(
            &entry_name,
            &source,
            &base_dir,
            &self.import_map.borrow(),
        )?;
        if external {
            self.script.execute(&format!(
                "var __rw_loaded_module = __rw_node({}); if (__rw_loaded_module) __rw_loaded_module.dispatchEvent(new Event('load'));",
                script.handle
            ))?;
        }
        Ok(true)
    }

    fn run_pending_dynamic_scripts(&self) -> Result<(), WebRenderError> {
        let mut executed = 0_u32;
        loop {
            let next = self.pending_scripts.borrow_mut().pop_front();
            let Some(handle) = next else {
                break;
            };
            executed = executed.saturating_add(1);
            if executed > 10_000 {
                return Err(WebRenderError::DynamicScriptOverrun(executed));
            }
            let Some(script) = self.web.borrow().document_script(handle) else {
                self.diagnostics.borrow_mut().push(WebDiagnostic::new(
                    "dynamic_script_removed",
                    "script_compatibility",
                    "warning",
                    format!("dynamic script handle {handle} was removed before execution"),
                    true,
                ));
                continue;
            };
            self.execute_script_element(&script, &format!("dynamic script[{executed}]"))?;
        }
        Ok(())
    }

    /// Structured non-fatal compatibility findings collected from this document.
    pub fn structured_diagnostics(&self) -> Vec<WebDiagnostic> {
        let mut diagnostics = self.diagnostics.borrow().clone();
        if let Ok(serde_json::Value::Array(messages)) =
            self.script.eval_json("__rw_console_messages")
        {
            diagnostics.extend(messages.into_iter().map(|message| {
                WebDiagnostic::new(
                    "console_message",
                    "console",
                    "info",
                    format!(
                        "console: {}",
                        message.as_str().unwrap_or("unknown console message")
                    ),
                    false,
                )
            }));
        }
        if let Ok(serde_json::Value::Array(messages)) = self
            .script
            .eval_json("globalThis.__rw_webgl_failures || []")
        {
            diagnostics.extend(messages.into_iter().map(|message| {
                WebDiagnostic::new(
                    "webgl_api_failure",
                    "webgl_runtime",
                    "error",
                    format!(
                        "webgl: {}",
                        message.as_str().unwrap_or("unknown WebGL failure")
                    ),
                    false,
                )
            }));
        }
        diagnostics
    }

    /// Non-fatal compatibility gaps encountered while executing document scripts.
    pub fn diagnostics(&self) -> Vec<String> {
        self.structured_diagnostics()
            .into_iter()
            .map(|diagnostic| diagnostic.message)
            .collect()
    }

    /// Versioned bounded compatibility and WebGL adapter diagnostics.
    pub fn diagnostic_summary(&self) -> WebDiagnosticSummary {
        WebDiagnosticSummary::new(
            true,
            &self.structured_diagnostics(),
            self.web.borrow().webgl_adapter_diagnostics(),
        )
    }

    /// Native WebGL adapter path counters collected across all canvas contexts.
    pub fn webgl_adapter_diagnostics(&self) -> crate::WebGlAdapterDiagnostics {
        self.web.borrow().webgl_adapter_diagnostics()
    }

    pub(crate) fn runtime_audio_nodes(&self) -> Vec<(i64, String)> {
        self.web.borrow().runtime_audio_nodes()
    }

    pub(crate) fn web_audio_graph(&self) -> WebAudioGraph {
        self.webaudio.borrow().clone()
    }

    pub(crate) fn set_canvas_paint_suppressed(&mut self, suppressed: bool) {
        self.web
            .borrow_mut()
            .set_canvas_paint_suppressed(suppressed);
    }

    pub(crate) fn canvas_paint_was_observed(&self) -> bool {
        self.web.borrow().canvas_paint_was_observed()
    }

    /// Samples script-visible audio/DOM state at one explicit timeline time without painting.
    pub(crate) fn sample_audio_state_at_time(
        &mut self,
        time_seconds: f64,
    ) -> Result<Vec<(i64, String)>, WebRenderError> {
        self.webaudio.borrow_mut().set_current_time(time_seconds);
        self.web
            .borrow_mut()
            .prepare_audio_probe_time(time_seconds)?;
        self.execute(&format!(
            "if (typeof globalThis.__rw_set_time === 'function') globalThis.__rw_set_time({time_seconds:.9})"
        ))?;
        Ok(self.web.borrow().runtime_audio_nodes())
    }

    /// Executes script immediately in the document context.
    pub fn execute(&self, source: &str) -> Result<(), WebRenderError> {
        self.script.execute(source)?;
        self.run_pending_dynamic_scripts()
    }

    /// Advances virtual timers without rendering intermediate frames.
    pub fn advance_to_ms(&self, target_ms: u64) -> Result<u32, WebRenderError> {
        Ok(self.script.advance_to_ms(target_ms)?)
    }

    /// Resolves updated DOM/CSS and paints at an explicit animation time.
    pub fn render_at_time(&mut self, time_seconds: f64) -> Result<WebFrame, WebRenderError> {
        self.web.borrow_mut().render_at_time(time_seconds)
    }

    /// Samples media, invokes the page's explicit-time hook, then renders one frame.
    pub fn sample_at_time(&mut self, time_seconds: f64) -> Result<WebFrame, WebRenderError> {
        self.webaudio.borrow_mut().set_current_time(time_seconds);
        self.web.borrow_mut().prepare_media_time(time_seconds)?;
        self.execute(&format!(
            "if (typeof globalThis.__rw_set_time === 'function') globalThis.__rw_set_time({time_seconds:.9})"
        ))?;
        self.dispatch_seek_and_settle(time_seconds)?;
        self.render_at_time(time_seconds)
    }

    fn dispatch_seek_and_settle(&self, time_seconds: f64) -> Result<(), WebRenderError> {
        // HyperFrames compositions use `hf-seek` for explicit-time drawing of
        // WebGL and other asynchronous content. The listener registers its
        // frame work with `waitUntil`, which may settle through Promise jobs or
        // the virtual timer queue (Three.js compileAsync uses setTimeout).
        self.execute(&format!(
            r#"
            globalThis.__rw_seek_state = {{ pending: 0, rejected: null }};
            globalThis.dispatchEvent(new CustomEvent("hf-seek", {{
                detail: {{
                    time: {time_seconds:.9},
                    waitUntil(value) {{
                        if (!value || typeof value.then !== "function") return;
                        const state = globalThis.__rw_seek_state;
                        state.pending += 1;
                        Promise.resolve(value).then(
                            () => {{ state.pending -= 1; }},
                            error => {{
                                state.pending -= 1;
                                if (state.rejected === null) state.rejected = String((error && error.stack) || error);
                            }},
                        );
                    }},
                }},
            }}));
            "#
        ))?;
        for _ in 0..4096 {
            let state = self.script.eval_json(
                "({pending: __rw_seek_state.pending, rejected: __rw_seek_state.rejected})",
            )?;
            if state.get("rejected").is_some_and(|value| !value.is_null()) {
                self.execute(
                    "if (__rw_seek_state.rejected !== null) throw new Error('hf-seek waitUntil rejected: ' + __rw_seek_state.rejected)",
                )?;
                unreachable!("the rejected seek promise must throw");
            }
            if state.get("pending").and_then(serde_json::Value::as_u64) == Some(0) {
                return Ok(());
            }
            let now = self
                .script
                .eval_json("performance.now()")?
                .as_f64()
                .unwrap_or(0.0);
            // Virtual timer time is non-negative and bounded by the renderer's step cap.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let target = now.max(0.0).ceil() as u64;
            let target = target.saturating_add(17);
            self.advance_to_ms(target)?;
        }
        self.execute(
            "throw new Error('hf-seek waitUntil did not settle within 4096 virtual timer turns')",
        )?;
        unreachable!("an unsettled seek promise must throw")
    }
}

fn default_ffmpeg() -> PathBuf {
    std::env::var_os("RW_FFMPEG").map_or_else(|| PathBuf::from("ffmpeg"), PathBuf::from)
}

pub(crate) fn parse_import_map_element(
    base_dir: Option<&Path>,
    label: &str,
    inline_source: &str,
    external_source: Option<&str>,
    resolved: &mut ModuleImportMap,
) -> Result<(), WebRenderError> {
    let (mapping_base, source) = if let Some(source) = external_source {
        let Some(path) = resolve_local_script(base_dir, source) else {
            return Err(WebRenderError::Resource(format!(
                "{label}: external map '{source}' is not a local file"
            )));
        };
        let serialized = fs::read_to_string(&path).map_err(|source| WebRenderError::ReadFile {
            path: path.clone(),
            source,
        })?;
        (path.parent().map(Path::to_owned), serialized)
    } else {
        (base_dir.map(Path::to_owned), inline_source.to_owned())
    };
    let mapping_base = mapping_base.as_deref();
    let value: serde_json::Value = serde_json::from_str(&source)
        .map_err(|error| WebRenderError::Resource(format!("{label}: {error}")))?;
    let object = value
        .as_object()
        .ok_or_else(|| WebRenderError::Resource(format!("{label}: expected a JSON object")))?;
    if let Some(imports) = object.get("imports").and_then(serde_json::Value::as_object) {
        resolved
            .imports
            .extend(parse_import_entries(mapping_base, label, imports)?);
    }
    if let Some(scopes) = object.get("scopes").and_then(serde_json::Value::as_object) {
        for (scope, mappings) in scopes {
            let mappings = mappings.as_object().ok_or_else(|| {
                WebRenderError::Resource(format!("{label}: scope '{scope}' must be an object"))
            })?;
            let scope = resolve_import_address(mapping_base, label, scope)?;
            let parsed = parse_import_entries(mapping_base, label, mappings)?;
            if let Some((_, existing)) = resolved
                .scopes
                .iter_mut()
                .find(|(existing_scope, _)| existing_scope == &scope)
            {
                existing.extend(parsed);
            } else {
                resolved.scopes.push((scope, parsed));
            }
        }
    }
    if let Some(integrity) = object.get("integrity") {
        let integrity = integrity.as_object().ok_or_else(|| {
            WebRenderError::Resource(format!("{label}: integrity must be an object"))
        })?;
        for (address, metadata) in integrity {
            let metadata = metadata.as_str().ok_or_else(|| {
                WebRenderError::Resource(format!(
                    "{label}: integrity metadata for '{address}' must be a string"
                ))
            })?;
            let address = resolve_import_address(mapping_base, label, address)?;
            resolved.integrity.insert(address, metadata.to_owned());
        }
    }
    Ok(())
}

fn resolve_import_address(
    base_dir: Option<&Path>,
    label: &str,
    address: &str,
) -> Result<String, WebRenderError> {
    let Some(path) = resolve_local_script(base_dir, address) else {
        return Err(WebRenderError::Resource(format!(
            "{label}: import map address '{address}' is not a local file"
        )));
    };
    let canonical = fs::canonicalize(&path).map_err(|source| WebRenderError::ReadFile {
        path: path.clone(),
        source,
    })?;
    Ok(canonical.to_string_lossy().into_owned())
}

fn parse_import_entries(
    base_dir: Option<&Path>,
    label: &str,
    entries: &serde_json::Map<String, serde_json::Value>,
) -> Result<HashMap<String, String>, WebRenderError> {
    let mut resolved = HashMap::new();
    for (specifier, address) in entries {
        let address = address.as_str().ok_or_else(|| {
            WebRenderError::Resource(format!(
                "{label}: address for '{specifier}' must be a string"
            ))
        })?;
        if specifier.is_empty() || address.is_empty() {
            return Err(WebRenderError::Resource(format!(
                "{label}: empty module specifier or address"
            )));
        }
        resolved.insert(
            specifier.clone(),
            resolve_import_address(base_dir, label, address)?,
        );
    }
    Ok(resolved)
}

fn resolve_local_script(base_dir: Option<&Path>, source: &str) -> Option<PathBuf> {
    let source = source.trim();
    let lower = source.to_ascii_lowercase();
    if lower.starts_with("http:")
        || lower.starts_with("https:")
        || lower.starts_with("//")
        || lower.starts_with("data:")
        || lower.starts_with("blob:")
    {
        return None;
    }
    let path = source
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .replace("%20", " ");
    if let Some(file_path) = path.strip_prefix("file://") {
        let file_path = file_path.strip_prefix('/').unwrap_or(file_path);
        return Some(PathBuf::from(file_path));
    }
    base_dir.map(|directory| directory.join(path))
}

fn is_module_script(script: &DocumentScript) -> bool {
    script
        .script_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .eq_ignore_ascii_case("module")
}

fn decode_image_source(
    source: &str,
    base_dir: Option<&Path>,
) -> Result<(u32, u32, Vec<u8>), (i64, String)> {
    let source = source.trim();
    let lower = source.to_ascii_lowercase();
    let label = if lower.starts_with("data:") {
        "data URL".to_owned()
    } else {
        format!("'{source}'")
    };
    let bytes = if lower.starts_with("data:") {
        let Some((metadata, payload)) = source[5..].split_once(',') else {
            return Err((
                -4,
                "image data URL is missing its comma separator".to_owned(),
            ));
        };
        if metadata.to_ascii_lowercase().ends_with(";base64") {
            base64::engine::general_purpose::STANDARD
                .decode(payload.trim())
                .map_err(|error| (-4, format!("invalid image data URL base64: {error}")))?
        } else {
            return Err((
                -4,
                "non-base64 image data URLs are not decoded yet".to_owned(),
            ));
        }
    } else if lower.starts_with("http:") || lower.starts_with("https:") {
        match crate::assets::load_reference(source, base_dir) {
            Ok(bytes) => bytes,
            Err(error) if error.starts_with("network resource fetching is disabled:") => {
                return Err((
                    -1,
                    format!(
                        "image source '{source}' requires network/blob fetching, which is unsupported"
                    ),
                ));
            }
            Err(error) => return Err((-1, error)),
        }
    } else if lower.starts_with("//") || lower.starts_with("blob:") {
        return Err((
            -1,
            format!("image source '{source}' requires network/blob fetching, which is unsupported"),
        ));
    } else {
        let Some(path) = resolve_local_script(base_dir, source) else {
            return Err((
                -2,
                format!(
                    "image source {label} was skipped: no local document directory is available"
                ),
            ));
        };
        fs::read(&path).map_err(|error| {
            (
                -2,
                format!("failed to read image {}: {error}", path.display()),
            )
        })?
    };
    if bytes.starts_with(&[0x1f, 0x8b])
        || String::from_utf8_lossy(&bytes[..bytes.len().min(1024)])
            .to_ascii_lowercase()
            .contains("<svg")
    {
        return decode_svg_image(&bytes, base_dir, &label)
            .map_err(|error| (-3, format!("failed to decode SVG {label}: {error}")));
    }
    let image = image::load_from_memory(&bytes)
        .map_err(|error| (-3, format!("failed to decode image {label}: {error}")))?;
    let rgba = image.to_rgba8();
    Ok((rgba.width(), rgba.height(), rgba.into_raw()))
}

fn decode_svg_image(
    bytes: &[u8],
    base_dir: Option<&Path>,
    label: &str,
) -> Result<(u32, u32, Vec<u8>), String> {
    static FONTDB: std::sync::OnceLock<std::sync::Arc<resvg::usvg::fontdb::Database>> =
        std::sync::OnceLock::new();
    let fontdb = FONTDB.get_or_init(|| {
        let mut database = resvg::usvg::fontdb::Database::new();
        database.load_system_fonts();
        std::sync::Arc::new(database)
    });
    let mut options = resvg::usvg::Options {
        resources_dir: base_dir.map(Path::to_owned),
        ..resvg::usvg::Options::default()
    };
    options.fontdb = std::sync::Arc::clone(fontdb);
    let tree = resvg::usvg::Tree::from_data(bytes, &options)
        .map_err(|error| format!("invalid SVG {label}: {error}"))?;
    let size = tree.size().to_int_size();
    let width = size.width();
    let height = size.height();
    if width == 0 || height == 0 {
        return Err(format!("SVG {label} has empty intrinsic dimensions"));
    }
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| format!("cannot allocate SVG raster {width}x{height}"))?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    let mut straight = Vec::with_capacity(pixmap.data().len());
    for pixel in pixmap.pixels() {
        let alpha = pixel.alpha();
        if alpha == 0 {
            straight.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            let channel = |value: u8| -> u8 {
                u8::try_from((u16::from(value) * 255 + u16::from(alpha) / 2) / u16::from(alpha))
                    .unwrap_or(255)
            };
            straight.extend_from_slice(&[
                channel(pixel.red()),
                channel(pixel.green()),
                channel(pixel.blue()),
                alpha,
            ]);
        }
    }
    Ok((width, height, straight))
}

fn load_image_for_web(
    web: &Rc<RefCell<WebDocument>>,
    diagnostics: &Rc<RefCell<Vec<WebDiagnostic>>>,
    source: &str,
    base_dir: Option<&Path>,
) -> Vec<i64> {
    match decode_image_source(source, base_dir) {
        Ok((width, height, rgba)) => {
            let Some(id) = web.borrow_mut().register_rgba_image(width, height, &rgba) else {
                diagnostics.borrow_mut().push(WebDiagnostic::new(
                    "image_registration_failed",
                    "media_compatibility",
                    "warning",
                    "decoded image dimensions/bytes were invalid",
                    false,
                ));
                return vec![-5];
            };
            vec![0, i64::from(id), i64::from(width), i64::from(height)]
        }
        Err((status, message)) => {
            let (code, requires_browser_fallback) = match status {
                -1 => ("remote_image_source_unavailable", true),
                -2 => ("local_image_source_unavailable", false),
                -3 => ("image_decode_failed", false),
                -4 => ("image_data_url_unsupported", true),
                _ => ("image_source_unavailable", false),
            };
            diagnostics.borrow_mut().push(WebDiagnostic::new(
                code,
                "media_compatibility",
                "warning",
                message,
                requires_browser_fallback,
            ));
            vec![status]
        }
    }
}
