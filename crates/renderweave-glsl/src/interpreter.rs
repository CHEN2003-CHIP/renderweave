#![allow(
    clippy::needless_pass_by_value,
    clippy::too_many_lines,
    clippy::unnecessary_wraps
)]

use std::collections::HashMap;

use naga::{
    AddressSpace, BinaryOperator, Block, DerivativeAxis, Expression, Function, Handle,
    MathFunction, Module, RelationalFunction, Scalar, ScalarKind, Statement, TypeInner,
    UnaryOperator,
};

use crate::program::{Program, Shader, ShaderError};
use crate::value::{Pointer, ScalarValue, Storage, Texture2D, Value, vector_len};

const MAX_LOOP_ITERATIONS: usize = 1_000_000;

pub(crate) struct Runtime<'a> {
    pub(crate) globals: Vec<Value>,
    pub(crate) global_defaults: Vec<Value>,
    global_derivatives: Vec<(Value, Value)>,
    locals: Vec<Vec<Value>>,
    local_derivatives: Vec<Vec<(Value, Value)>>,
    argument_derivatives: Vec<Vec<(Value, Value)>>,
    discarded: bool,
    pub(crate) textures: &'a HashMap<u32, Texture2D<'a>>,
    frame_pools: HashMap<FrameKey, Vec<Frame>>,
    track_derivatives: bool,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum FrameKey {
    Entry,
    Function(usize),
}

struct Frame {
    depth: usize,
    args: Vec<Value>,
    cache: Vec<Option<Value>>,
}

impl Frame {
    fn take(
        runtime: &mut Runtime<'_>,
        key: FrameKey,
        depth: usize,
        args: Vec<Value>,
        cache_len: usize,
    ) -> Self {
        if let Some(mut frame) = runtime.frame_pools.get_mut(&key).and_then(Vec::pop) {
            frame.depth = depth;
            frame.args.clear();
            frame.args.extend(args);
            frame.cache.clear();
            frame.cache.resize(cache_len, None);
            frame
        } else {
            Frame {
                depth,
                args,
                cache: vec![None; cache_len],
            }
        }
    }

    fn recycle(mut self, runtime: &mut Runtime<'_>, key: FrameKey) {
        self.args.clear();
        for value in &mut self.cache {
            *value = None;
        }
        runtime.frame_pools.entry(key).or_default().push(self);
    }
}

#[derive(Debug)]
enum Flow {
    Normal,
    Return(Option<Value>),
    Break,
    Continue,
    Kill,
}

pub(crate) fn execute_entry(
    program: &Program,
    shader: &Shader,
    args: Vec<Value>,
    textures: &HashMap<u32, Texture2D<'_>>,
) -> Result<Option<Value>, ShaderError> {
    let mut runtime = create_runtime(program, shader, textures)?;
    run_entry(&mut runtime, &shader.module, args)
}

pub(crate) fn create_runtime<'a>(
    program: &Program,
    shader: &Shader,
    textures: &'a HashMap<u32, Texture2D<'a>>,
) -> Result<Runtime<'a>, ShaderError> {
    let module = &shader.module;
    let globals = module
        .global_variables
        .iter()
        .map(|(_, global)| {
            if let Some(init) = global.init {
                eval_global_expr(module, init)
            } else {
                Ok(Value::zero(module, global.ty))
            }
        })
        .collect::<Result<Vec<_>, ShaderError>>()?;
    let mut runtime = Runtime {
        globals,
        global_defaults: Vec::new(),
        global_derivatives: Vec::new(),
        locals: Vec::new(),
        local_derivatives: Vec::new(),
        argument_derivatives: Vec::new(),
        discarded: false,
        textures,
        frame_pools: HashMap::new(),
        track_derivatives: false,
    };
    for (handle, global) in module.global_variables.iter() {
        let sampled_texture = global.space == AddressSpace::Handle
            && matches!(module.types[global.ty].inner, TypeInner::Image { .. });
        if global.space != AddressSpace::Uniform && !sampled_texture {
            continue;
        }
        let Some(name) = global.name.as_deref() else {
            continue;
        };
        let uniform_name = crate::program::reflected_uniform_name(name);
        let converted = if let Some(value) = program.uniform_value(&uniform_name) {
            Value::from_uniform(module, global.ty, value).ok_or_else(|| {
                ShaderError::Runtime(format!(
                    "uniform '{name}' does not match its reflected GLSL type"
                ))
            })?
        } else if let Some(value) = program.uniform_value_tree(module, global.ty, name) {
            value
        } else {
            continue;
        };
        if std::env::var_os("RW_GLSL_TRACE").is_some() {
            eprintln!("GLSL uniform {name} = {converted:?}");
        }
        runtime.globals[handle.index()] = converted;
    }
    runtime.global_defaults.clone_from(&runtime.globals);
    runtime.global_derivatives = runtime
        .globals
        .iter()
        .map(|value| (zero_like(value), zero_like(value)))
        .collect();
    Ok(runtime)
}

pub(crate) fn run_entry(
    runtime: &mut Runtime<'_>,
    module: &Module,
    args: Vec<Value>,
) -> Result<Option<Value>, ShaderError> {
    let derivatives = vec![
        (
            Value::Scalar(ScalarValue::Float(0.0)),
            Value::Scalar(ScalarValue::Float(0.0))
        );
        args.len()
    ];
    run_entry_internal(runtime, module, args, derivatives, false)
}

pub(crate) fn run_entry_with_derivatives(
    runtime: &mut Runtime<'_>,
    module: &Module,
    args: Vec<Value>,
    derivatives: Vec<(Value, Value)>,
) -> Result<Option<Value>, ShaderError> {
    run_entry_internal(runtime, module, args, derivatives, true)
}

fn run_entry_internal(
    runtime: &mut Runtime<'_>,
    module: &Module,
    args: Vec<Value>,
    derivatives: Vec<(Value, Value)>,
    track_derivatives: bool,
) -> Result<Option<Value>, ShaderError> {
    let entry = module
        .entry_points
        .first()
        .ok_or_else(|| ShaderError::Runtime("compiled shader has no entry point".to_owned()))?;
    runtime.globals.clone_from(&runtime.global_defaults);
    runtime.track_derivatives = track_derivatives;
    if track_derivatives {
        for (derivative, value) in runtime.global_derivatives.iter_mut().zip(&runtime.globals) {
            *derivative = (zero_like(value), zero_like(value));
        }
    }
    runtime.discarded = false;
    let output = call_function(
        runtime,
        module,
        &entry.function,
        args,
        derivatives,
        FrameKey::Entry,
    )?;
    if runtime.discarded {
        Ok(None)
    } else {
        Ok(output)
    }
}

fn call_function(
    runtime: &mut Runtime<'_>,
    module: &Module,
    function: &Function,
    args: Vec<Value>,
    derivatives: Vec<(Value, Value)>,
    key: FrameKey,
) -> Result<Option<Value>, ShaderError> {
    let depth = runtime.locals.len();
    runtime.argument_derivatives.push(derivatives);
    runtime.locals.push(
        function
            .local_variables
            .iter()
            .map(|(_, local)| Value::zero(module, local.ty))
            .collect(),
    );
    runtime
        .local_derivatives
        .push(if runtime.track_derivatives {
            function
                .local_variables
                .iter()
                .map(|(_, local)| {
                    let value = Value::zero(module, local.ty);
                    (zero_like(&value), zero_like(&value))
                })
                .collect()
        } else {
            Vec::new()
        });
    let mut frame = Frame::take(runtime, key, depth, args, function.expressions.len());
    for (index, (_, local)) in function.local_variables.iter().enumerate() {
        if let Some(init) = local.init {
            let value =
                eval_expr(module, runtime, function, &mut frame, init).map_err(|error| {
                    function_error(function.name.as_deref(), frame.args.len(), error)
                })?;
            let derivatives = if runtime.track_derivatives {
                Some((
                    eval_expr_derivative(
                        module,
                        runtime,
                        function,
                        &frame,
                        init,
                        DerivativeAxis::X,
                    )?
                    .unwrap_or_else(|| zero_like(&value)),
                    eval_expr_derivative(
                        module,
                        runtime,
                        function,
                        &frame,
                        init,
                        DerivativeAxis::Y,
                    )?
                    .unwrap_or_else(|| zero_like(&value)),
                ))
            } else {
                None
            };
            runtime.locals[depth][index] = value;
            if let Some(derivatives) = derivatives {
                runtime.local_derivatives[depth][index] = derivatives;
            }
        }
    }
    let flow = exec_block(module, runtime, function, &mut frame, &function.body)
        .map_err(|error| function_error(function.name.as_deref(), frame.args.len(), error))?;
    runtime.locals.pop();
    runtime.local_derivatives.pop();
    runtime.argument_derivatives.pop();
    frame.recycle(runtime, key);
    match flow {
        Flow::Return(value) => Ok(value),
        Flow::Kill | Flow::Normal | Flow::Break | Flow::Continue => Ok(None),
    }
}

fn function_error(name: Option<&str>, argument_count: usize, error: ShaderError) -> ShaderError {
    match error {
        ShaderError::Runtime(message) => ShaderError::Runtime(format!(
            "in function '{}' ({argument_count} args): {message}",
            name.unwrap_or("?")
        )),
        other => other,
    }
}

fn exec_block(
    module: &Module,
    runtime: &mut Runtime<'_>,
    function: &Function,
    frame: &mut Frame,
    block: &Block,
) -> Result<Flow, ShaderError> {
    for statement in block {
        let flow = exec_statement(module, runtime, function, frame, statement)?;
        if !matches!(flow, Flow::Normal) {
            return Ok(flow);
        }
    }
    Ok(Flow::Normal)
}

fn exec_statement(
    module: &Module,
    runtime: &mut Runtime<'_>,
    function: &Function,
    frame: &mut Frame,
    statement: &Statement,
) -> Result<Flow, ShaderError> {
    match statement {
        Statement::Emit(range) => {
            for handle in range.clone() {
                eval_expr(module, runtime, function, frame, handle)?;
            }
            Ok(Flow::Normal)
        }
        Statement::Block(block) => exec_block(module, runtime, function, frame, block),
        Statement::If {
            condition,
            accept,
            reject,
        } => {
            let condition = eval_expr(module, runtime, function, frame, *condition)?
                .as_bool()
                .ok_or_else(|| ShaderError::Runtime("if condition is not boolean".to_owned()))?;
            exec_block(
                module,
                runtime,
                function,
                frame,
                if condition { accept } else { reject },
            )
        }
        Statement::Switch { selector, cases } => {
            let selector = eval_expr(module, runtime, function, frame, *selector)?
                .as_scalar()
                .ok_or_else(|| ShaderError::Runtime("switch selector is not scalar".to_owned()))?;
            let mut selected = None;
            let mut default = None;
            for (index, case) in cases.iter().enumerate() {
                match case.value {
                    naga::SwitchValue::I32(value) if selector.as_i32() == value => {
                        selected = Some(index);
                    }
                    naga::SwitchValue::U32(value) if selector.as_u32() == value => {
                        selected = Some(index);
                    }
                    naga::SwitchValue::Default => default = Some(index),
                    _ => {}
                }
            }
            let Some(mut index) = selected.or(default) else {
                return Ok(Flow::Normal);
            };
            loop {
                let case = &cases[index];
                let flow = exec_block(module, runtime, function, frame, &case.body)?;
                match flow {
                    Flow::Break => return Ok(Flow::Normal),
                    Flow::Normal if case.fall_through && index + 1 < cases.len() => {
                        index += 1;
                    }
                    other => return Ok(other),
                }
            }
        }
        Statement::Loop {
            body,
            continuing,
            break_if,
        } => {
            for _ in 0..MAX_LOOP_ITERATIONS {
                // SSA expression handles are stable across loop iterations, but loads,
                // conditions and arithmetic in one iteration can change in the next.
                // Local-variable storage lives outside this cache and remains intact.
                frame.cache.fill(None);
                match exec_block(module, runtime, function, frame, body)? {
                    Flow::Normal | Flow::Continue => {}
                    Flow::Break => return Ok(Flow::Normal),
                    Flow::Return(value) => return Ok(Flow::Return(value)),
                    Flow::Kill => return Ok(Flow::Kill),
                }
                match exec_block(module, runtime, function, frame, continuing)? {
                    Flow::Normal | Flow::Continue => {}
                    Flow::Break => return Ok(Flow::Normal),
                    Flow::Return(value) => return Ok(Flow::Return(value)),
                    Flow::Kill => return Ok(Flow::Kill),
                }
                if let Some(condition) = break_if
                    && eval_expr(module, runtime, function, frame, *condition)?
                        .as_bool()
                        .unwrap_or(false)
                {
                    return Ok(Flow::Normal);
                }
            }
            Err(ShaderError::Runtime(format!(
                "shader loop exceeded {MAX_LOOP_ITERATIONS} iterations"
            )))
        }
        Statement::Break => Ok(Flow::Break),
        Statement::Continue => Ok(Flow::Continue),
        Statement::Return { value } => {
            let value = match value {
                Some(handle) => Some(eval_expr(module, runtime, function, frame, *handle)?),
                None => None,
            };
            Ok(Flow::Return(value))
        }
        Statement::Kill => {
            runtime.discarded = true;
            Ok(Flow::Kill)
        }
        Statement::Store { pointer, value } => {
            let pointer = eval_expr(module, runtime, function, frame, *pointer)?;
            let Value::Pointer(pointer) = pointer else {
                return Err(ShaderError::Runtime(
                    "store target is not a pointer".to_owned(),
                ));
            };
            let value_handle = *value;
            let value = eval_expr(module, runtime, function, frame, value_handle)?;
            let derivative_target =
                (runtime.track_derivatives && pointer.path.is_empty()).then_some(pointer.storage);
            let derivatives = if derivative_target.is_some() {
                Some((
                    eval_expr_derivative(
                        module,
                        runtime,
                        function,
                        frame,
                        value_handle,
                        DerivativeAxis::X,
                    )?
                    .unwrap_or_else(|| zero_like(&value)),
                    eval_expr_derivative(
                        module,
                        runtime,
                        function,
                        frame,
                        value_handle,
                        DerivativeAxis::Y,
                    )?
                    .unwrap_or_else(|| zero_like(&value)),
                ))
            } else {
                None
            };
            write_pointer(runtime, &pointer, value)?;
            if let (Some(target), Some((derivative_x, derivative_y))) =
                (derivative_target, derivatives)
            {
                match target {
                    Storage::Global(index) => {
                        runtime.global_derivatives[index] = (derivative_x, derivative_y);
                    }
                    Storage::Local { depth, index } => {
                        runtime.local_derivatives[depth][index] = (derivative_x, derivative_y);
                    }
                }
            }
            Ok(Flow::Normal)
        }
        Statement::Call {
            function: callee,
            arguments,
            result,
        } => {
            let mut values = Vec::with_capacity(arguments.len());
            for argument in arguments {
                values.push(eval_expr(module, runtime, function, frame, *argument)?);
            }
            let mut derivatives = Vec::new();
            if runtime.track_derivatives {
                derivatives.reserve(arguments.len());
                for (argument, value) in arguments.iter().zip(&values) {
                    let dx = eval_expr_derivative(
                        module,
                        runtime,
                        function,
                        frame,
                        *argument,
                        DerivativeAxis::X,
                    )?
                    .unwrap_or_else(|| zero_like(value));
                    let dy = eval_expr_derivative(
                        module,
                        runtime,
                        function,
                        frame,
                        *argument,
                        DerivativeAxis::Y,
                    )?
                    .unwrap_or_else(|| zero_like(value));
                    derivatives.push((dx, dy));
                }
            }
            let callee_handle = *callee;
            let callee = &module.functions[callee_handle];
            let returned = call_function(
                runtime,
                module,
                callee,
                values,
                derivatives,
                FrameKey::Function(callee_handle.index()),
            )?;
            if let Some(result) = result {
                frame.cache[result.index()] = returned;
            }
            Ok(Flow::Normal)
        }
        _ => Err(ShaderError::Unsupported(
            "statement kind is outside the scalar/vector CPU shader subset".to_owned(),
        )),
    }
}

fn eval_expr(
    module: &Module,
    runtime: &mut Runtime<'_>,
    function: &Function,
    frame: &mut Frame,
    handle: Handle<Expression>,
) -> Result<Value, ShaderError> {
    let index = handle.index();
    if let Some(value) = &frame.cache[index] {
        return Ok(value.clone());
    }
    let result = match &function.expressions[handle] {
        Expression::Literal(literal) => Value::Scalar(
            ScalarValue::from_literal(*literal)
                .ok_or_else(|| ShaderError::Unsupported(format!("literal {literal:?}")))?,
        ),
        Expression::Constant(constant) => {
            let init = module.constants[*constant].init;
            eval_global_expr(module, init)?
        }
        Expression::Override(overridden) => {
            let init = module.overrides[*overridden]
                .init
                .ok_or_else(|| ShaderError::Runtime("override has no default".to_owned()))?;
            eval_global_expr(module, init)?
        }
        Expression::ZeroValue(ty) => Value::zero(module, *ty),
        Expression::Compose { ty, components } => {
            let mut values = Vec::with_capacity(components.len());
            for component in components {
                values.push(eval_expr(module, runtime, function, frame, *component)?);
            }
            compose_value(module, *ty, values)?
        }
        Expression::Access { base, index } => {
            let base = eval_expr(module, runtime, function, frame, *base)?;
            let index_value = eval_expr(module, runtime, function, frame, *index)?
                .as_scalar()
                .ok_or_else(|| ShaderError::Runtime("access index is not scalar".to_owned()))?;
            let index = usize::try_from(index_value.as_i32().max(0)).unwrap_or(0);
            access_value(module, base, index)?
        }
        Expression::AccessIndex { base, index } => {
            let base = eval_expr(module, runtime, function, frame, *base)?;
            access_value(module, base, *index as usize)?
        }
        Expression::Splat { size, value } => {
            let value = eval_expr(module, runtime, function, frame, *value)?
                .as_scalar()
                .ok_or_else(|| ShaderError::Runtime("splat input is not scalar".to_owned()))?;
            Value::Vector(vec![value; vector_len(*size)].into())
        }
        Expression::Swizzle {
            size,
            vector,
            pattern,
        } => {
            let vector = eval_expr(module, runtime, function, frame, *vector)?;
            let source = vector
                .as_vector()
                .ok_or_else(|| ShaderError::Runtime("swizzle input is not vector".to_owned()))?;
            let mut result = Vec::with_capacity(vector_len(*size));
            for component in &pattern[..vector_len(*size)] {
                let index = *component as usize;
                result.push(ScalarValue::Float(*source.get(index).ok_or_else(|| {
                    ShaderError::Runtime("swizzle component is out of range".to_owned())
                })?));
            }
            Value::Vector(result.into())
        }
        Expression::FunctionArgument(index) => {
            frame.args.get(*index as usize).cloned().ok_or_else(|| {
                ShaderError::Runtime(format!(
                    "function '{}' argument {index} is out of range ({} supplied)",
                    function.name.as_deref().unwrap_or("?"),
                    frame.args.len()
                ))
            })?
        }
        Expression::GlobalVariable(handle) => {
            let global = &module.global_variables[*handle];
            if matches!(
                module.types[global.ty].inner,
                TypeInner::Image { .. } | TypeInner::Sampler { .. }
            ) {
                runtime.globals[handle.index()].clone()
            } else {
                Value::Pointer(Pointer {
                    storage: Storage::Global(handle.index()),
                    path: Vec::new(),
                })
            }
        }
        Expression::LocalVariable(handle) => Value::Pointer(Pointer {
            storage: Storage::Local {
                depth: frame.depth,
                index: handle.index(),
            },
            path: Vec::new(),
        }),
        Expression::Load { pointer } => {
            let pointer = eval_expr(module, runtime, function, frame, *pointer)?;
            let Value::Pointer(pointer) = pointer else {
                return Err(ShaderError::Runtime(
                    "load operand is not pointer".to_owned(),
                ));
            };
            read_pointer(runtime, &pointer)?
        }
        Expression::ImageSample {
            image, coordinate, ..
        } => {
            let image = eval_expr(module, runtime, function, frame, *image)?;
            let Value::Texture(unit) = image else {
                return Err(ShaderError::Runtime(
                    "sampled image did not resolve to a texture unit".to_owned(),
                ));
            };
            let coordinate = eval_expr(module, runtime, function, frame, *coordinate)?
                .as_vector()
                .ok_or_else(|| {
                    ShaderError::Runtime("texture coordinate is not a vector".to_owned())
                })?;
            let texture = runtime
                .textures
                .get(&unit)
                .ok_or_else(|| ShaderError::Runtime(format!("texture unit {unit} is not bound")))?;
            sample_texture(texture, &coordinate)?
        }
        Expression::ImageLoad { .. } | Expression::ImageQuery { .. } => {
            return Err(ShaderError::Unsupported(
                "texelFetch/imageSize are not implemented for WebGL 1 samplers".to_owned(),
            ));
        }
        Expression::Unary { op, expr } => {
            let value = eval_expr(module, runtime, function, frame, *expr)?;
            unary(*op, value)?
        }
        Expression::Binary { op, left, right } => {
            let left = eval_expr(module, runtime, function, frame, *left)?;
            let right = eval_expr(module, runtime, function, frame, *right)?;
            binary(*op, left, right)?
        }
        Expression::Select {
            condition,
            accept,
            reject,
        } => {
            let condition = eval_expr(module, runtime, function, frame, *condition)?;
            let accept = eval_expr(module, runtime, function, frame, *accept)?;
            let reject = eval_expr(module, runtime, function, frame, *reject)?;
            select(condition, accept, reject)?
        }
        Expression::Derivative { axis, expr, .. } => {
            let value = eval_expr(module, runtime, function, frame, *expr)?;
            let dx =
                eval_expr_derivative(module, runtime, function, frame, *expr, DerivativeAxis::X)?
                    .unwrap_or_else(|| zero_like(&value));
            let dy =
                eval_expr_derivative(module, runtime, function, frame, *expr, DerivativeAxis::Y)?
                    .unwrap_or_else(|| zero_like(&value));
            match axis {
                DerivativeAxis::X => dx,
                DerivativeAxis::Y => dy,
                DerivativeAxis::Width => {
                    let dx = dx.as_vector().unwrap_or_default();
                    let dy = dy.as_vector().unwrap_or_default();
                    let values = dx
                        .iter()
                        .zip(dy)
                        .map(|(dx, dy)| dx.abs() + dy.abs())
                        .collect::<Vec<_>>();
                    float_result(&value, &values)?
                }
            }
        }
        Expression::Relational { fun, argument } => {
            let value = eval_expr(module, runtime, function, frame, *argument)?;
            relational(*fun, value)?
        }
        Expression::Math {
            fun,
            arg,
            arg1,
            arg2,
            arg3,
        } => {
            let arg = eval_expr(module, runtime, function, frame, *arg)?;
            let arg1 = arg1
                .map(|handle| eval_expr(module, runtime, function, frame, handle))
                .transpose()?;
            let arg2 = arg2
                .map(|handle| eval_expr(module, runtime, function, frame, handle))
                .transpose()?;
            let arg3 = arg3
                .map(|handle| eval_expr(module, runtime, function, frame, handle))
                .transpose()?;
            math(*fun, arg, arg1, arg2, arg3)?
        }
        Expression::As { expr, target } => {
            let value = eval_expr(module, runtime, function, frame, *expr)?;
            convert_scalar(value, *target)
        }
        Expression::Bitcast { expr, .. } => eval_expr(module, runtime, function, frame, *expr)?,
        Expression::CallResult(_) => {
            return Err(ShaderError::Runtime(
                "call result was read before its call executed".to_owned(),
            ));
        }
        other => {
            return Err(ShaderError::Unsupported(format!(
                "expression {}",
                expression_label(other)
            )));
        }
    };
    frame.cache[index] = Some(result.clone());
    Ok(result)
}

fn expression_label(expression: &Expression) -> &'static str {
    match expression {
        Expression::ArrayLength(_) => "ArrayLength",
        Expression::RayQueryProceedResult => "RayQueryProceedResult",
        Expression::AtomicResult { .. } => "AtomicResult",
        Expression::WorkGroupUniformLoadResult { .. } => "WorkGroupUniformLoadResult",
        Expression::SubgroupBallotResult => "SubgroupBallotResult",
        Expression::SubgroupOperationResult { .. } => "SubgroupOperationResult",
        Expression::CooperativeLoad { .. } => "CooperativeLoad",
        Expression::CooperativeMultiplyAdd { .. } => "CooperativeMultiplyAdd",
        _ => "unsupported variant",
    }
}

pub(crate) fn compose_value(
    module: &Module,
    ty: Handle<naga::Type>,
    components: Vec<Value>,
) -> Result<Value, ShaderError> {
    match &module.types[ty].inner {
        TypeInner::Vector { size, scalar } => {
            let mut values = Vec::new();
            for component in components {
                match component {
                    Value::Scalar(value) => values.push(value.convert(*scalar)),
                    Value::Vector(parts) => {
                        values.extend(parts.into_iter().map(|v| v.convert(*scalar)));
                    }
                    _ => {
                        return Err(ShaderError::Runtime(
                            "non-numeric vector component".to_owned(),
                        ));
                    }
                }
            }
            if values.len() != vector_len(*size) {
                return Err(ShaderError::Runtime(
                    "vector constructor arity mismatch".to_owned(),
                ));
            }
            Ok(Value::Vector(values.into()))
        }
        TypeInner::Matrix { columns, rows, .. } => {
            let columns_len = vector_len(*columns);
            let rows_len = vector_len(*rows);
            let mut values = Vec::with_capacity(columns_len * rows_len);
            for component in components {
                match component {
                    Value::Vector(column) => {
                        values.extend(column.into_iter().map(ScalarValue::as_f32));
                    }
                    Value::Scalar(value) => values.push(value.as_f32()),
                    _ => {
                        return Err(ShaderError::Runtime(
                            "invalid matrix constructor".to_owned(),
                        ));
                    }
                }
            }
            if values.len() == 1 {
                values.resize(columns_len * rows_len, values[0]);
            }
            if values.len() != columns_len * rows_len {
                return Err(ShaderError::Runtime(
                    "matrix constructor arity mismatch".to_owned(),
                ));
            }
            Ok(Value::Matrix {
                columns: columns_len,
                rows: rows_len,
                values: values.into(),
            })
        }
        TypeInner::Struct { .. } => Ok(Value::Struct(components)),
        TypeInner::Array { .. } => Ok(Value::Array(components)),
        TypeInner::Scalar(scalar) => {
            let value = components
                .first()
                .and_then(Value::as_scalar)
                .unwrap_or_else(|| ScalarValue::zero(*scalar));
            Ok(Value::Scalar(value.convert(*scalar)))
        }
        _ => Err(ShaderError::Runtime(
            "unsupported compose target".to_owned(),
        )),
    }
}

pub(crate) fn access_value(
    module: &Module,
    base: Value,
    index: usize,
) -> Result<Value, ShaderError> {
    match base {
        Value::Pointer(mut pointer) => {
            pointer.path.push(index);
            Ok(Value::Pointer(pointer))
        }
        Value::Vector(values) => values
            .get(index)
            .copied()
            .map(Value::Scalar)
            .ok_or_else(|| ShaderError::Runtime("vector access out of range".to_owned())),
        Value::Matrix {
            columns,
            rows,
            values,
        } => {
            if index >= columns {
                return Err(ShaderError::Runtime(
                    "matrix column out of range".to_owned(),
                ));
            }
            Ok(Value::Vector(
                values[index * rows..(index + 1) * rows]
                    .iter()
                    .copied()
                    .map(ScalarValue::Float)
                    .collect(),
            ))
        }
        Value::Struct(values) | Value::Array(values) => values
            .get(index)
            .cloned()
            .ok_or_else(|| ShaderError::Runtime("composite access out of range".to_owned())),
        _ => {
            let _ = module;
            Err(ShaderError::Runtime(
                "access base is not composite".to_owned(),
            ))
        }
    }
}

fn read_pointer(runtime: &Runtime<'_>, pointer: &Pointer) -> Result<Value, ShaderError> {
    let mut value = match pointer.storage {
        Storage::Global(index) => runtime
            .globals
            .get(index)
            .cloned()
            .ok_or_else(|| ShaderError::Runtime("global pointer out of range".to_owned()))?,
        Storage::Local { depth, index } => runtime
            .locals
            .get(depth)
            .and_then(|frame| frame.get(index))
            .cloned()
            .ok_or_else(|| ShaderError::Runtime("local pointer out of range".to_owned()))?,
    };
    for index in &pointer.path {
        value = access_value_empty(value, *index)?;
    }
    Ok(value)
}

fn access_value_empty(base: Value, index: usize) -> Result<Value, ShaderError> {
    match base {
        Value::Vector(values) => values
            .get(index)
            .copied()
            .map(Value::Scalar)
            .ok_or_else(|| ShaderError::Runtime("vector pointer out of range".to_owned())),
        Value::Matrix {
            columns,
            rows,
            values,
        } => {
            if index >= columns {
                return Err(ShaderError::Runtime(
                    "matrix pointer out of range".to_owned(),
                ));
            }
            Ok(Value::Vector(
                values[index * rows..(index + 1) * rows]
                    .iter()
                    .copied()
                    .map(ScalarValue::Float)
                    .collect(),
            ))
        }
        Value::Struct(values) | Value::Array(values) => values
            .get(index)
            .cloned()
            .ok_or_else(|| ShaderError::Runtime("composite pointer out of range".to_owned())),
        _ => Err(ShaderError::Runtime(
            "pointer traverses a scalar".to_owned(),
        )),
    }
}

fn write_pointer(
    runtime: &mut Runtime<'_>,
    pointer: &Pointer,
    new_value: Value,
) -> Result<(), ShaderError> {
    let target = match pointer.storage {
        Storage::Global(index) => runtime
            .globals
            .get_mut(index)
            .ok_or_else(|| ShaderError::Runtime("global store out of range".to_owned()))?,
        Storage::Local { depth, index } => runtime
            .locals
            .get_mut(depth)
            .and_then(|frame| frame.get_mut(index))
            .ok_or_else(|| ShaderError::Runtime("local store out of range".to_owned()))?,
    };
    assign_path(target, &pointer.path, new_value)
}

pub(crate) fn assign_path(
    target: &mut Value,
    path: &[usize],
    new_value: Value,
) -> Result<(), ShaderError> {
    let Some((&index, rest)) = path.split_first() else {
        *target = new_value;
        return Ok(());
    };
    match target {
        Value::Struct(values) | Value::Array(values) => values
            .get_mut(index)
            .ok_or_else(|| ShaderError::Runtime("composite store out of range".to_owned()))
            .and_then(|value| assign_path(value, rest, new_value)),
        Value::Vector(values) => {
            if !rest.is_empty() {
                return Err(ShaderError::Runtime(
                    "store traverses scalar vector".to_owned(),
                ));
            }
            let scalar = new_value.as_scalar().ok_or_else(|| {
                ShaderError::Runtime("vector element store is not scalar".to_owned())
            })?;
            let slot = values
                .get_mut(index)
                .ok_or_else(|| ShaderError::Runtime("vector store out of range".to_owned()))?;
            *slot = scalar.convert(Scalar {
                kind: slot_kind(*slot),
                width: 4,
            });
            Ok(())
        }
        Value::Matrix {
            columns,
            rows,
            values,
        } => {
            if index >= *columns {
                return Err(ShaderError::Runtime(
                    "matrix store column out of range".to_owned(),
                ));
            }
            if rest.is_empty() {
                let vector = new_value.as_vector().ok_or_else(|| {
                    ShaderError::Runtime("matrix column store is not vector".to_owned())
                })?;
                if vector.len() != *rows {
                    return Err(ShaderError::Runtime(
                        "matrix column length mismatch".to_owned(),
                    ));
                }
                values[index * *rows..(index + 1) * *rows].copy_from_slice(&vector);
                Ok(())
            } else if rest.len() == 1 {
                let scalar = new_value.as_scalar().ok_or_else(|| {
                    ShaderError::Runtime("matrix element store is not scalar".to_owned())
                })?;
                let offset = index * *rows + rest[0];
                let slot = values.get_mut(offset).ok_or_else(|| {
                    ShaderError::Runtime("matrix store row out of range".to_owned())
                })?;
                *slot = scalar.as_f32();
                Ok(())
            } else {
                Err(ShaderError::Runtime(
                    "matrix store path is too deep".to_owned(),
                ))
            }
        }
        _ => Err(ShaderError::Runtime("store traverses a scalar".to_owned())),
    }
}

fn slot_kind(slot: ScalarValue) -> ScalarKind {
    match slot {
        ScalarValue::Float(_) => ScalarKind::Float,
        ScalarValue::Sint(_) => ScalarKind::Sint,
        ScalarValue::Uint(_) => ScalarKind::Uint,
        ScalarValue::Bool(_) => ScalarKind::Bool,
    }
}

pub(crate) fn convert_scalar(value: Value, target: Scalar) -> Value {
    match value {
        Value::Scalar(value) => Value::Scalar(value.convert(target)),
        Value::Vector(values) => Value::Vector(
            values
                .into_iter()
                .map(|value| value.convert(target))
                .collect(),
        ),
        other => other,
    }
}

pub(crate) fn unary(operator: UnaryOperator, value: Value) -> Result<Value, ShaderError> {
    match value {
        Value::Scalar(value) => Ok(Value::Scalar(unary_scalar(operator, value))),
        Value::Vector(values) => Ok(Value::Vector(
            values
                .into_iter()
                .map(|value| unary_scalar(operator, value))
                .collect(),
        )),
        Value::Matrix {
            columns,
            rows,
            mut values,
        } if matches!(operator, UnaryOperator::Negate) => {
            for value in &mut values {
                *value = -*value;
            }
            Ok(Value::Matrix {
                columns,
                rows,
                values,
            })
        }
        _ => Err(ShaderError::Runtime("invalid unary operand".to_owned())),
    }
}

fn unary_scalar(operator: UnaryOperator, value: ScalarValue) -> ScalarValue {
    match operator {
        UnaryOperator::Negate => match value {
            ScalarValue::Float(v) => ScalarValue::Float(-v),
            ScalarValue::Sint(v) => ScalarValue::Sint(v.wrapping_neg()),
            ScalarValue::Uint(v) => ScalarValue::Uint(v.wrapping_neg()),
            ScalarValue::Bool(v) => ScalarValue::Bool(!v),
        },
        UnaryOperator::LogicalNot => ScalarValue::Bool(!value.as_bool()),
        UnaryOperator::BitwiseNot => match value {
            ScalarValue::Sint(v) => ScalarValue::Sint(!v),
            ScalarValue::Uint(v) => ScalarValue::Uint(!v),
            _ => ScalarValue::Bool(!value.as_bool()),
        },
    }
}

pub(crate) fn binary(
    operator: BinaryOperator,
    left: Value,
    right: Value,
) -> Result<Value, ShaderError> {
    if matches!(operator, BinaryOperator::Multiply) {
        return multiply(left, right);
    }
    match (left, right) {
        (Value::Scalar(left), Value::Scalar(right)) => {
            Ok(Value::Scalar(binary_scalar(operator, left, right)?))
        }
        (Value::Vector(left), Value::Vector(right)) => {
            if left.len() != right.len() {
                return Err(ShaderError::Runtime("vector lengths differ".to_owned()));
            }
            let values = left
                .into_iter()
                .zip(right)
                .map(|(left, right)| binary_scalar(operator, left, right))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Value::Vector(values.into()))
        }
        (
            Value::Matrix {
                columns: lc,
                rows: lr,
                values: lv,
            },
            Value::Matrix {
                columns: rc,
                rows: rr,
                values: rv,
            },
        ) if lc == rc && lr == rr => {
            let values = lv
                .into_iter()
                .zip(rv)
                .map(|(left, right)| {
                    binary_scalar(
                        operator,
                        ScalarValue::Float(left),
                        ScalarValue::Float(right),
                    )
                    .map(ScalarValue::as_f32)
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Value::Matrix {
                columns: lc,
                rows: lr,
                values: values.into(),
            })
        }
        _ => Err(ShaderError::Runtime(format!(
            "binary operator {operator:?} received incompatible values"
        ))),
    }
}

fn binary_scalar(
    operator: BinaryOperator,
    left: ScalarValue,
    right: ScalarValue,
) -> Result<ScalarValue, ShaderError> {
    use BinaryOperator as Op;
    let float = matches!(left, ScalarValue::Float(_)) || matches!(right, ScalarValue::Float(_));
    let result = match operator {
        Op::Add => {
            if float {
                ScalarValue::Float(left.as_f32() + right.as_f32())
            } else if matches!(left, ScalarValue::Uint(_)) || matches!(right, ScalarValue::Uint(_))
            {
                ScalarValue::Uint(left.as_u32().wrapping_add(right.as_u32()))
            } else {
                ScalarValue::Sint(left.as_i32().wrapping_add(right.as_i32()))
            }
        }
        Op::Subtract => {
            if float {
                ScalarValue::Float(left.as_f32() - right.as_f32())
            } else if matches!(left, ScalarValue::Uint(_)) || matches!(right, ScalarValue::Uint(_))
            {
                ScalarValue::Uint(left.as_u32().wrapping_sub(right.as_u32()))
            } else {
                ScalarValue::Sint(left.as_i32().wrapping_sub(right.as_i32()))
            }
        }
        Op::Multiply => {
            if float {
                ScalarValue::Float(left.as_f32() * right.as_f32())
            } else if matches!(left, ScalarValue::Uint(_)) || matches!(right, ScalarValue::Uint(_))
            {
                ScalarValue::Uint(left.as_u32().wrapping_mul(right.as_u32()))
            } else {
                ScalarValue::Sint(left.as_i32().wrapping_mul(right.as_i32()))
            }
        }
        Op::Divide => {
            if float {
                ScalarValue::Float(left.as_f32() / right.as_f32())
            } else if matches!(left, ScalarValue::Uint(_)) || matches!(right, ScalarValue::Uint(_))
            {
                ScalarValue::Uint(left.as_u32().checked_div(right.as_u32()).unwrap_or(0))
            } else {
                ScalarValue::Sint(left.as_i32().checked_div(right.as_i32()).unwrap_or(0))
            }
        }
        Op::Modulo => {
            if float {
                ScalarValue::Float(left.as_f32() % right.as_f32())
            } else if matches!(left, ScalarValue::Uint(_)) || matches!(right, ScalarValue::Uint(_))
            {
                ScalarValue::Uint(left.as_u32().checked_rem(right.as_u32()).unwrap_or(0))
            } else {
                ScalarValue::Sint(left.as_i32().checked_rem(right.as_i32()).unwrap_or(0))
            }
        }
        Op::Equal => ScalarValue::Bool(scalar_cmp(left, right) == Some(std::cmp::Ordering::Equal)),
        Op::NotEqual => {
            ScalarValue::Bool(scalar_cmp(left, right) != Some(std::cmp::Ordering::Equal))
        }
        Op::Less => ScalarValue::Bool(scalar_cmp(left, right) == Some(std::cmp::Ordering::Less)),
        Op::LessEqual => ScalarValue::Bool(matches!(
            scalar_cmp(left, right),
            Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
        )),
        Op::Greater => {
            ScalarValue::Bool(scalar_cmp(left, right) == Some(std::cmp::Ordering::Greater))
        }
        Op::GreaterEqual => ScalarValue::Bool(matches!(
            scalar_cmp(left, right),
            Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)
        )),
        Op::LogicalAnd => ScalarValue::Bool(left.as_bool() && right.as_bool()),
        Op::LogicalOr => ScalarValue::Bool(left.as_bool() || right.as_bool()),
        Op::And => ScalarValue::Sint(left.as_i32() & right.as_i32()),
        Op::ExclusiveOr => ScalarValue::Sint(left.as_i32() ^ right.as_i32()),
        Op::InclusiveOr => ScalarValue::Sint(left.as_i32() | right.as_i32()),
        Op::ShiftLeft => ScalarValue::Sint(left.as_i32().wrapping_shl(right.as_u32())),
        Op::ShiftRight => ScalarValue::Sint(left.as_i32().wrapping_shr(right.as_u32())),
    };
    Ok(result)
}

fn scalar_cmp(left: ScalarValue, right: ScalarValue) -> Option<std::cmp::Ordering> {
    if matches!(left, ScalarValue::Bool(_)) || matches!(right, ScalarValue::Bool(_)) {
        return Some(left.as_bool().cmp(&right.as_bool()));
    }
    if matches!(left, ScalarValue::Float(_)) || matches!(right, ScalarValue::Float(_)) {
        return left.as_f32().partial_cmp(&right.as_f32());
    }
    if matches!(left, ScalarValue::Uint(_)) && matches!(right, ScalarValue::Uint(_)) {
        return Some(left.as_u32().cmp(&right.as_u32()));
    }
    Some(left.as_i32().cmp(&right.as_i32()))
}

fn multiply(left: Value, right: Value) -> Result<Value, ShaderError> {
    match (left, right) {
        (Value::Scalar(left), Value::Scalar(right)) => Ok(Value::Scalar(binary_scalar(
            BinaryOperator::Multiply,
            left,
            right,
        )?)),
        (Value::Scalar(scalar), Value::Vector(values))
        | (Value::Vector(values), Value::Scalar(scalar)) => {
            let scalar = scalar.as_f32();
            Ok(Value::Vector(
                values
                    .into_iter()
                    .map(|value| ScalarValue::Float(value.as_f32() * scalar))
                    .collect(),
            ))
        }
        (
            Value::Scalar(scalar),
            Value::Matrix {
                columns,
                rows,
                mut values,
            },
        )
        | (
            Value::Matrix {
                columns,
                rows,
                mut values,
            },
            Value::Scalar(scalar),
        ) => {
            let scalar = scalar.as_f32();
            for value in &mut values {
                *value *= scalar;
            }
            Ok(Value::Matrix {
                columns,
                rows,
                values,
            })
        }
        (Value::Vector(left), Value::Vector(right)) => {
            if left.len() != right.len() {
                return Err(ShaderError::Runtime(
                    "vector multiply length mismatch".to_owned(),
                ));
            }
            Ok(Value::Vector(
                left.into_iter()
                    .zip(right)
                    .map(|(left, right)| ScalarValue::Float(left.as_f32() * right.as_f32()))
                    .collect(),
            ))
        }
        (
            Value::Matrix {
                columns,
                rows,
                values,
            },
            Value::Vector(vector),
        ) => {
            if vector.len() != columns {
                return Err(ShaderError::Runtime(
                    "matrix*vector dimension mismatch".to_owned(),
                ));
            }
            let mut result = vec![0.0_f32; rows];
            for column in 0..columns {
                let scalar = vector[column].as_f32();
                for row in 0..rows {
                    result[row] += values[column * rows + row] * scalar;
                }
            }
            Ok(Value::Vector(
                result.into_iter().map(ScalarValue::Float).collect(),
            ))
        }
        (
            Value::Vector(vector),
            Value::Matrix {
                columns,
                rows,
                values,
            },
        ) => {
            if vector.len() != rows {
                return Err(ShaderError::Runtime(
                    "vector*matrix dimension mismatch".to_owned(),
                ));
            }
            let mut result = vec![0.0_f32; columns];
            for column in 0..columns {
                for row in 0..rows {
                    result[column] += vector[row].as_f32() * values[column * rows + row];
                }
            }
            Ok(Value::Vector(
                result.into_iter().map(ScalarValue::Float).collect(),
            ))
        }
        (
            Value::Matrix {
                columns: left_columns,
                rows: left_rows,
                values: left_values,
            },
            Value::Matrix {
                columns: right_columns,
                rows: right_rows,
                values: right_values,
            },
        ) => {
            if left_columns != right_rows {
                return Err(ShaderError::Runtime(
                    "matrix*matrix dimension mismatch".to_owned(),
                ));
            }
            // left is (left_columns x left_rows), right is (right_columns x right_rows);
            // the result has right_columns columns and left_rows rows, stored column-major.
            let mut values = vec![0.0_f32; right_columns * left_rows];
            for column in 0..right_columns {
                for row in 0..left_rows {
                    let mut sum = 0.0_f32;
                    for k in 0..left_columns {
                        sum += left_values[k * left_rows + row]
                            * right_values[column * right_rows + k];
                    }
                    values[column * left_rows + row] = sum;
                }
            }
            Ok(Value::Matrix {
                columns: right_columns,
                rows: left_rows,
                values: values.into(),
            })
        }
        _ => Err(ShaderError::Runtime("invalid multiply operands".to_owned())),
    }
}

pub(crate) fn select(condition: Value, accept: Value, reject: Value) -> Result<Value, ShaderError> {
    match condition {
        Value::Scalar(value) => Ok(if value.as_bool() { accept } else { reject }),
        Value::Vector(conditions) => match (accept, reject) {
            (Value::Vector(accept), Value::Vector(reject))
                if accept.len() == conditions.len() && reject.len() == conditions.len() =>
            {
                Ok(Value::Vector(
                    conditions
                        .into_iter()
                        .zip(accept)
                        .zip(reject)
                        .map(
                            |((condition, accept), reject)| {
                                if condition.as_bool() { accept } else { reject }
                            },
                        )
                        .collect(),
                ))
            }
            _ => Err(ShaderError::Runtime(
                "vector select shape mismatch".to_owned(),
            )),
        },
        _ => Err(ShaderError::Runtime(
            "select condition is not boolean".to_owned(),
        )),
    }
}

#[allow(clippy::cast_possible_truncation)]
pub(crate) fn sample_texture(
    texture: &Texture2D<'_>,
    coordinate: &[f32],
) -> Result<Value, ShaderError> {
    if texture.width == 0
        || texture.height == 0
        || texture.pixels.len() < texture.width as usize * texture.height as usize * 4
    {
        return Err(ShaderError::Runtime(
            "bound texture has no complete RGBA8 base level".to_owned(),
        ));
    }
    let (Some(&u), Some(&v)) = (coordinate.first(), coordinate.get(1)) else {
        return Err(ShaderError::Runtime(
            "texture2D requires a vec2 coordinate".to_owned(),
        ));
    };
    if !u.is_finite() || !v.is_finite() {
        return Ok(Value::Vector(vec![ScalarValue::Float(0.0); 4].into()));
    }
    let linear = matches!(texture.min_filter, 0x2601 | 0x2701 | 0x2703);
    if !linear {
        let x = wrap_texel(
            (u * texture.width as f32).floor() as i32,
            texture.width,
            texture.wrap_s,
        );
        let y = wrap_texel(
            (v * texture.height as f32).floor() as i32,
            texture.height,
            texture.wrap_t,
        );
        return Ok(fetch_texel(texture, x, y));
    }
    let fx = u * texture.width as f32 - 0.5;
    let fy = v * texture.height as f32 - 0.5;
    let x0 = fx.floor() as i32;
    let y0 = fy.floor() as i32;
    let tx = fx - fx.floor();
    let ty = fy - fy.floor();
    let x1 = x0.saturating_add(1);
    let y1 = y0.saturating_add(1);
    let samples = [
        (
            fetch_rgba(texture, x0, y0, texture.wrap_s, texture.wrap_t),
            (1.0 - tx) * (1.0 - ty),
        ),
        (
            fetch_rgba(texture, x1, y0, texture.wrap_s, texture.wrap_t),
            tx * (1.0 - ty),
        ),
        (
            fetch_rgba(texture, x0, y1, texture.wrap_s, texture.wrap_t),
            (1.0 - tx) * ty,
        ),
        (
            fetch_rgba(texture, x1, y1, texture.wrap_s, texture.wrap_t),
            tx * ty,
        ),
    ];
    let mut result = [0.0_f32; 4];
    for (sample, weight) in samples {
        for (channel, value) in result.iter_mut().zip(sample) {
            *channel += value * weight;
        }
    }
    Ok(Value::Vector(
        result.into_iter().map(ScalarValue::Float).collect(),
    ))
}

fn wrap_texel(coordinate: i32, size: u32, mode: u32) -> u32 {
    let size_i32 = i32::try_from(size).unwrap_or(i32::MAX).max(1);
    let wrapped = match mode {
        0x812F => coordinate.clamp(0, size_i32 - 1),
        0x8370 => {
            let period = size_i32.saturating_mul(2);
            let value = coordinate.rem_euclid(period);
            if value < size_i32 {
                value
            } else {
                period - 1 - value
            }
        }
        _ => coordinate.rem_euclid(size_i32),
    };
    wrapped.cast_unsigned()
}

fn fetch_texel(texture: &Texture2D<'_>, x: u32, y: u32) -> Value {
    let index = ((y as usize * texture.width as usize) + x as usize) * 4;
    Value::Vector(
        texture.pixels[index..index + 4]
            .iter()
            .map(|channel| ScalarValue::Float(f32::from(*channel) / 255.0))
            .collect(),
    )
}

fn fetch_rgba(texture: &Texture2D<'_>, x: i32, y: i32, wrap_s: u32, wrap_t: u32) -> [f32; 4] {
    let x = wrap_texel(x, texture.width, wrap_s);
    let y = wrap_texel(y, texture.height, wrap_t);
    let index = ((y as usize * texture.width as usize) + x as usize) * 4;
    std::array::from_fn(|channel| f32::from(texture.pixels[index + channel]) / 255.0)
}

fn zero_like(value: &Value) -> Value {
    match value {
        Value::Vector(values) => Value::Vector(vec![ScalarValue::Float(0.0); values.len()].into()),
        Value::Matrix { columns, rows, .. } => Value::Matrix {
            columns: *columns,
            rows: *rows,
            values: vec![0.0; columns.saturating_mul(*rows)].into(),
        },
        Value::Struct(values) => Value::Struct(values.iter().map(zero_like).collect()),
        Value::Array(values) => Value::Array(values.iter().map(zero_like).collect()),
        _ => Value::Scalar(ScalarValue::Float(0.0)),
    }
}

#[allow(clippy::only_used_in_recursion)]
fn eval_expr_derivative(
    module: &Module,
    runtime: &Runtime<'_>,
    function: &Function,
    frame: &Frame,
    handle: Handle<Expression>,
    axis: DerivativeAxis,
) -> Result<Option<Value>, ShaderError> {
    if !runtime.track_derivatives {
        return Ok(None);
    }
    match &function.expressions[handle] {
        Expression::Load { pointer } => {
            let derivative = match &function.expressions[*pointer] {
                Expression::GlobalVariable(global) => {
                    runtime.global_derivatives.get(global.index()).cloned()
                }
                Expression::LocalVariable(local) => runtime
                    .local_derivatives
                    .last()
                    .and_then(|values| values.get(local.index()))
                    .cloned(),
                _ => None,
            };
            let result = derivative.map(|(dx, dy)| match axis {
                DerivativeAxis::X | DerivativeAxis::Width => dx.clone(),
                DerivativeAxis::Y => dy.clone(),
            });
            Ok(result)
        }
        Expression::FunctionArgument(index) => {
            let result = runtime
                .argument_derivatives
                .last()
                .and_then(|values| values.get(*index as usize))
                .map(|(dx, dy)| match axis {
                    DerivativeAxis::X | DerivativeAxis::Width => dx.clone(),
                    DerivativeAxis::Y => dy.clone(),
                });
            Ok(result)
        }
        Expression::Swizzle {
            size,
            vector,
            pattern,
        } => {
            let Some(vector) =
                eval_expr_derivative(module, runtime, function, frame, *vector, axis)?
            else {
                return Ok(None);
            };
            let Some(source) = vector.as_vector() else {
                return Ok(None);
            };
            let mut values = Vec::with_capacity(vector_len(*size));
            for component in &pattern[..vector_len(*size)] {
                values.push(ScalarValue::Float(
                    *source.get(*component as usize).ok_or_else(|| {
                        ShaderError::Runtime("derivative swizzle is out of range".to_owned())
                    })?,
                ));
            }
            Ok(Some(Value::Vector(values.into())))
        }
        Expression::AccessIndex { base, index } => {
            let Some(base) = eval_expr_derivative(module, runtime, function, frame, *base, axis)?
            else {
                return Ok(None);
            };
            Ok(Some(access_value(module, base, *index as usize)?))
        }
        Expression::Unary {
            op: UnaryOperator::Negate,
            expr,
        } => {
            let Some(value) = eval_expr_derivative(module, runtime, function, frame, *expr, axis)?
            else {
                return Ok(None);
            };
            Ok(Some(unary(UnaryOperator::Negate, value)?))
        }
        Expression::Splat { size, value } => {
            let Some(value) = eval_expr_derivative(module, runtime, function, frame, *value, axis)?
            else {
                return Ok(None);
            };
            let Some(scalar) = value.as_scalar() else {
                return Ok(None);
            };
            Ok(Some(Value::Vector(vec![scalar; vector_len(*size)].into())))
        }
        Expression::Binary {
            op: op @ (BinaryOperator::Add | BinaryOperator::Subtract),
            left,
            right,
        } => {
            let (Some(left), Some(right)) = (
                eval_expr_derivative(module, runtime, function, frame, *left, axis)?,
                eval_expr_derivative(module, runtime, function, frame, *right, axis)?,
            ) else {
                return Ok(None);
            };
            Ok(Some(binary(*op, left, right)?))
        }
        _ => Ok(None),
    }
}

pub(crate) fn relational(function: RelationalFunction, value: Value) -> Result<Value, ShaderError> {
    let bools = match &value {
        Value::Scalar(value) => vec![value.as_bool()],
        Value::Vector(values) => values.iter().map(|value| value.as_bool()).collect(),
        _ => {
            return Err(ShaderError::Runtime(
                "relational argument is not boolean".to_owned(),
            ));
        }
    };
    Ok(match function {
        RelationalFunction::All => {
            Value::Scalar(ScalarValue::Bool(bools.into_iter().all(|value| value)))
        }
        RelationalFunction::Any => {
            Value::Scalar(ScalarValue::Bool(bools.into_iter().any(|value| value)))
        }
        RelationalFunction::IsNan => {
            let nan = match &value {
                Value::Scalar(value) => value.as_f32().is_nan(),
                Value::Vector(values) => values.iter().all(|value| value.as_f32().is_nan()),
                _ => false,
            };
            Value::Scalar(ScalarValue::Bool(nan))
        }
        RelationalFunction::IsInf => {
            let inf = match &value {
                Value::Scalar(value) => value.as_f32().is_infinite(),
                Value::Vector(values) => values.iter().all(|value| value.as_f32().is_infinite()),
                _ => false,
            };
            Value::Scalar(ScalarValue::Bool(inf))
        }
    })
}

#[allow(clippy::float_cmp)]
pub(crate) fn math(
    function: MathFunction,
    arg: Value,
    arg1: Option<Value>,
    arg2: Option<Value>,
    _arg3: Option<Value>,
) -> Result<Value, ShaderError> {
    use MathFunction as F;
    match function {
        F::Pow => return binary_float_map(arg, arg1, f32::powf),
        F::Min => return binary_float_map(arg, arg1, f32::min),
        F::Max => return binary_float_map(arg, arg1, f32::max),
        F::Atan2 => return binary_float_map(arg, arg1, f32::atan2),
        F::Step => {
            return binary_float_map(
                arg,
                arg1,
                |edge, value| if value < edge { 0.0 } else { 1.0 },
            );
        }
        F::Clamp => {
            let Some(low) = arg1 else {
                return Err(ShaderError::Runtime(
                    "clamp needs three arguments".to_owned(),
                ));
            };
            let Some(high) = arg2 else {
                return Err(ShaderError::Runtime(
                    "clamp needs three arguments".to_owned(),
                ));
            };
            let low = low
                .as_vector()
                .ok_or_else(|| ShaderError::Runtime("clamp low is not numeric".to_owned()))?;
            let high = high
                .as_vector()
                .ok_or_else(|| ShaderError::Runtime("clamp high is not numeric".to_owned()))?;
            return unary_float_map(arg, |value| value)?.zip_map_args(&low, &high, f32::clamp);
        }
        F::Mix => {
            let Some(interpolant) = arg2 else {
                return Err(ShaderError::Runtime("mix needs three arguments".to_owned()));
            };
            let Some(second) = arg1 else {
                return Err(ShaderError::Runtime("mix needs three arguments".to_owned()));
            };
            let a = arg
                .as_vector()
                .ok_or_else(|| ShaderError::Runtime("mix operand is not numeric".to_owned()))?;
            let b = second
                .as_vector()
                .ok_or_else(|| ShaderError::Runtime("mix operand is not numeric".to_owned()))?;
            let t = interpolant
                .as_vector()
                .ok_or_else(|| ShaderError::Runtime("mix interpolant is not numeric".to_owned()))?;
            let values = (0..a.len())
                .map(|index| {
                    let t = if t.len() == 1 { t[0] } else { t[index] };
                    a[index] * (1.0 - t) + b[index] * t
                })
                .collect::<Vec<_>>();
            return float_result(&arg, &values);
        }
        F::SmoothStep => {
            let Some(high) = arg1 else {
                return Err(ShaderError::Runtime(
                    "smoothstep needs three arguments".to_owned(),
                ));
            };
            let Some(value) = arg2 else {
                return Err(ShaderError::Runtime(
                    "smoothstep needs three arguments".to_owned(),
                ));
            };
            let low = arg
                .as_vector()
                .ok_or_else(|| ShaderError::Runtime("smoothstep low is not numeric".to_owned()))?;
            let high = high
                .as_vector()
                .ok_or_else(|| ShaderError::Runtime("smoothstep high is not numeric".to_owned()))?;
            let x = value.as_vector().ok_or_else(|| {
                ShaderError::Runtime("smoothstep value is not numeric".to_owned())
            })?;
            let length = low.len().max(high.len()).max(x.len());
            if [low.len(), high.len(), x.len()]
                .into_iter()
                .any(|candidate| candidate != 1 && candidate != length)
            {
                return Err(ShaderError::Runtime(
                    "smoothstep vector lengths differ".to_owned(),
                ));
            }
            let values = (0..length)
                .map(|index| {
                    let low = low[if low.len() == 1 { 0 } else { index }];
                    let high = high[if high.len() == 1 { 0 } else { index }];
                    let x = x[if x.len() == 1 { 0 } else { index }];
                    if low == high {
                        return if x < low { 0.0 } else { 1.0 };
                    }
                    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t)
                })
                .collect::<Vec<_>>();
            return float_result(&value, &values);
        }
        F::Dot => {
            let a = arg
                .as_vector()
                .ok_or_else(|| ShaderError::Runtime("dot operand is not vector".to_owned()))?;
            let b = arg1
                .and_then(|value| value.as_vector())
                .ok_or_else(|| ShaderError::Runtime("dot needs two vectors".to_owned()))?;
            if a.len() != b.len() {
                return Err(ShaderError::Runtime("dot vector lengths differ".to_owned()));
            }
            return Ok(Value::Scalar(ScalarValue::Float(
                a.iter().zip(&b).map(|(a, b)| a * b).sum(),
            )));
        }
        F::Length => {
            let a = arg
                .as_vector()
                .ok_or_else(|| ShaderError::Runtime("length operand is not vector".to_owned()))?;
            return Ok(Value::Scalar(ScalarValue::Float(
                a.iter().map(|value| value * value).sum::<f32>().sqrt(),
            )));
        }
        F::Distance => {
            let a = arg
                .as_vector()
                .ok_or_else(|| ShaderError::Runtime("distance operand is not vector".to_owned()))?;
            let b = arg1
                .and_then(|value| value.as_vector())
                .ok_or_else(|| ShaderError::Runtime("distance needs two vectors".to_owned()))?;
            if a.len() != b.len() {
                return Err(ShaderError::Runtime(
                    "distance vector lengths differ".to_owned(),
                ));
            }
            return Ok(Value::Scalar(ScalarValue::Float(
                a.iter()
                    .zip(&b)
                    .map(|(a, b)| (a - b).powi(2))
                    .sum::<f32>()
                    .sqrt(),
            )));
        }
        F::Normalize => {
            let a = arg.as_vector().ok_or_else(|| {
                ShaderError::Runtime("normalize operand is not vector".to_owned())
            })?;
            let length = a.iter().map(|value| value * value).sum::<f32>().sqrt();
            let values = a
                .iter()
                .map(|value| if length == 0.0 { 0.0 } else { value / length })
                .collect::<Vec<_>>();
            return float_result(&arg, &values);
        }
        F::Cross => {
            let a = arg
                .as_vector()
                .ok_or_else(|| ShaderError::Runtime("cross operand is not vector".to_owned()))?;
            let b = arg1
                .and_then(|value| value.as_vector())
                .ok_or_else(|| ShaderError::Runtime("cross needs two vectors".to_owned()))?;
            if a.len() != 3 || b.len() != 3 {
                return Err(ShaderError::Runtime(
                    "cross requires vec3 operands".to_owned(),
                ));
            }
            return Ok(Value::Vector(
                vec![
                    ScalarValue::Float(a[1] * b[2] - a[2] * b[1]),
                    ScalarValue::Float(a[2] * b[0] - a[0] * b[2]),
                    ScalarValue::Float(a[0] * b[1] - a[1] * b[0]),
                ]
                .into(),
            ));
        }
        F::Reflect => {
            let incident = arg.as_vector().ok_or_else(|| {
                ShaderError::Runtime("reflect incident is not a vector".to_owned())
            })?;
            let normal = arg1
                .and_then(|value| value.as_vector())
                .ok_or_else(|| ShaderError::Runtime("reflect normal is not a vector".to_owned()))?;
            if incident.len() != normal.len() {
                return Err(ShaderError::Runtime(
                    "reflect vector lengths differ".to_owned(),
                ));
            }
            let projection = incident
                .iter()
                .zip(&normal)
                .map(|(incident, normal)| incident * normal)
                .sum::<f32>()
                * 2.0;
            let values = incident
                .iter()
                .zip(&normal)
                .map(|(incident, normal)| incident - projection * normal)
                .collect::<Vec<_>>();
            return float_result(&arg, &values);
        }
        F::Transpose => {
            let Value::Matrix {
                columns,
                rows,
                values,
            } = arg
            else {
                return Err(ShaderError::Runtime(
                    "transpose operand is not matrix".to_owned(),
                ));
            };
            let mut result = vec![0.0_f32; columns * rows];
            for column in 0..columns {
                for row in 0..rows {
                    result[row * columns + column] = values[column * rows + row];
                }
            }
            return Ok(Value::Matrix {
                columns: rows,
                rows: columns,
                values: result.into(),
            });
        }
        _ => {}
    }
    let unary_function: Option<fn(f32) -> f32> = match function {
        F::Abs => Some(f32::abs),
        F::Saturate => Some(|value| value.clamp(0.0, 1.0)),
        F::Cos => Some(f32::cos),
        F::Cosh => Some(f32::cosh),
        F::Sin => Some(f32::sin),
        F::Sinh => Some(f32::sinh),
        F::Tan => Some(f32::tan),
        F::Tanh => Some(f32::tanh),
        F::Acos => Some(f32::acos),
        F::Asin => Some(f32::asin),
        F::Atan => Some(f32::atan),
        F::Radians => Some(f32::to_radians),
        F::Degrees => Some(f32::to_degrees),
        F::Ceil => Some(f32::ceil),
        F::Floor => Some(f32::floor),
        F::Round => Some(f32::round),
        F::Fract => Some(|value| value - value.floor()),
        F::Trunc => Some(f32::trunc),
        F::Exp => Some(f32::exp),
        F::Exp2 => Some(f32::exp2),
        F::Log => Some(f32::ln),
        F::Log2 => Some(f32::log2),
        F::Sign => Some(|value| if value == 0.0 { 0.0 } else { value.signum() }),
        F::Sqrt => Some(f32::sqrt),
        F::InverseSqrt => Some(|value| 1.0 / value.sqrt()),
        _ => None,
    };
    if let Some(function) = unary_function {
        return unary_float_map(arg, function);
    }
    Err(ShaderError::Unsupported(format!(
        "math function {function:?}"
    )))
}

fn unary_float_map(value: Value, function: fn(f32) -> f32) -> Result<Value, ShaderError> {
    match value {
        Value::Scalar(value) => Ok(Value::Scalar(ScalarValue::Float(function(value.as_f32())))),
        Value::Vector(values) => Ok(Value::Vector(
            values
                .into_iter()
                .map(|value| ScalarValue::Float(function(value.as_f32())))
                .collect(),
        )),
        _ => Err(ShaderError::Runtime(
            "math operand is not numeric scalar/vector".to_owned(),
        )),
    }
}

trait ZipMapArgs {
    fn zip_map_args(
        self,
        low: &[f32],
        high: &[f32],
        function: fn(f32, f32, f32) -> f32,
    ) -> Result<Value, ShaderError>;
}

impl ZipMapArgs for Value {
    fn zip_map_args(
        self,
        low: &[f32],
        high: &[f32],
        function: fn(f32, f32, f32) -> f32,
    ) -> Result<Value, ShaderError> {
        let values = self
            .as_vector()
            .ok_or_else(|| ShaderError::Runtime("clamp operand is not numeric".to_owned()))?;
        let result = values
            .iter()
            .enumerate()
            .map(|(index, value)| {
                let low = if low.len() == 1 { low[0] } else { low[index] };
                let high = if high.len() == 1 {
                    high[0]
                } else {
                    high[index]
                };
                ScalarValue::Float(function(*value, low, high))
            })
            .collect::<Vec<_>>();
        if matches!(self, Value::Scalar(_)) {
            Ok(Value::Scalar(result[0]))
        } else {
            Ok(Value::Vector(result.into()))
        }
    }
}

fn binary_float_map(
    left: Value,
    right: Option<Value>,
    function: fn(f32, f32) -> f32,
) -> Result<Value, ShaderError> {
    let right = right
        .ok_or_else(|| ShaderError::Runtime("math function needs a second argument".to_owned()))?;
    let a = left
        .as_vector()
        .ok_or_else(|| ShaderError::Runtime("math operand is not numeric".to_owned()))?;
    let b = right
        .as_vector()
        .ok_or_else(|| ShaderError::Runtime("math operand is not numeric".to_owned()))?;
    let length = a.len().max(b.len());
    let values = (0..length)
        .map(|index| {
            let a = if a.len() == 1 { a[0] } else { a[index] };
            let b = if b.len() == 1 { b[0] } else { b[index] };
            function(a, b)
        })
        .collect::<Vec<_>>();
    float_result(&left, &values)
}

fn float_result(shape: &Value, values: &[f32]) -> Result<Value, ShaderError> {
    if matches!(shape, Value::Scalar(_)) || values.len() == 1 {
        Ok(Value::Scalar(ScalarValue::Float(
            values.first().copied().unwrap_or(0.0),
        )))
    } else {
        Ok(Value::Vector(
            values.iter().copied().map(ScalarValue::Float).collect(),
        ))
    }
}

pub(crate) fn eval_global_expr(
    module: &Module,
    handle: Handle<Expression>,
) -> Result<Value, ShaderError> {
    match &module.global_expressions[handle] {
        Expression::Literal(literal) => Ok(Value::Scalar(
            ScalarValue::from_literal(*literal)
                .ok_or_else(|| ShaderError::Unsupported(format!("literal {literal:?}")))?,
        )),
        Expression::Constant(constant) => {
            let init = module.constants[*constant].init;
            eval_global_expr(module, init)
        }
        Expression::ZeroValue(ty) => Ok(Value::zero(module, *ty)),
        Expression::Compose { ty, components } => {
            let values = components
                .iter()
                .map(|component| eval_global_expr(module, *component))
                .collect::<Result<Vec<_>, _>>()?;
            compose_value(module, *ty, values)
        }
        Expression::Splat { size, value } => {
            let value = eval_global_expr(module, *value)?
                .as_scalar()
                .ok_or_else(|| {
                    ShaderError::Runtime("global splat input is not scalar".to_owned())
                })?;
            Ok(Value::Vector(vec![value; vector_len(*size)].into()))
        }
        Expression::Unary { op, expr } => unary(*op, eval_global_expr(module, *expr)?),
        Expression::Binary { op, left, right } => binary(
            *op,
            eval_global_expr(module, *left)?,
            eval_global_expr(module, *right)?,
        ),
        Expression::Select {
            condition,
            accept,
            reject,
        } => select(
            eval_global_expr(module, *condition)?,
            eval_global_expr(module, *accept)?,
            eval_global_expr(module, *reject)?,
        ),
        Expression::As { expr, target } => {
            Ok(convert_scalar(eval_global_expr(module, *expr)?, *target))
        }
        other => Err(ShaderError::Unsupported(format!(
            "global constant expression {}",
            expression_label(other)
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::{Program, Shader, ShaderStage};

    #[test]
    fn direct_loop_evaluation_refreshes_expression_cache() {
        let vertex = Shader::compile(
            ShaderStage::Vertex,
            "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        )
        .unwrap();
        let fragment = Shader::compile(
            ShaderStage::Fragment,
            r"
            precision highp float;
            void main() {
                float sum = 0.0;
                for (int index = 0; index < 4; index++) {
                    switch (index) {
                        case 0: sum += 1.0; break;
                        case 1: sum += 2.0; break;
                        default: sum += 3.0; break;
                    }
                }
                gl_FragColor = vec4(sum / 12.0, 0.5, 0.25, 1.0);
            }
            ",
        )
        .unwrap();
        let program = Program::link(&vertex, &fragment, &[]).unwrap();
        let textures = HashMap::<u32, Texture2D<'_>>::new();
        let output = execute_entry(&program, &program.fragment, Vec::new(), &textures)
            .unwrap()
            .unwrap();
        let Value::Struct(fields) = output else {
            panic!("fragment entry did not return its output struct");
        };
        let color = fields
            .iter()
            .find_map(Value::as_vector)
            .expect("fragment output has a color");
        assert_eq!(color, [0.75, 0.5, 0.25, 1.0]);
    }
}
