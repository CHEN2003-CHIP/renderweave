//! Straight-line fragment bytecode used as a faster path over the typed Naga interpreter.
//!
//! The compiler deliberately accepts only a small, statically checkable subset. A shader with
//! control flow, dynamic pointers or an unknown expression returns `None` and keeps using the
//! complete tree-walking interpreter. Accepted functions preserve its value, pointer and error
//! semantics, but execute a flat instruction list with pooled value registers.

#![allow(clippy::too_many_lines)]

use std::collections::HashMap;

use naga::{
    AddressSpace, BinaryOperator, DerivativeAxis, Expression, Function, Handle, Literal,
    MathFunction, Module, RelationalFunction, Scalar, Statement, SwitchValue, TypeInner,
    UnaryOperator, VectorSize,
};

use crate::interpreter::{
    Runtime, access_value, assign_path, binary, compose_value, convert_scalar, eval_global_expr,
    math, relational, sample_texture, select, unary,
};
use crate::program::ShaderError;
use crate::value::{ScalarValue, Texture2D, Value, vector_len};

const MAX_VM_BACKWARD_JUMPS: u32 = 1_000_000;

pub(crate) struct CompiledProgram {
    functions: Vec<Option<CompiledFunction>>,
}

#[derive(Clone)]
pub(crate) struct CompiledFunction {
    local_types: Vec<Handle<naga::Type>>,
    expression_count: usize,
    ops: Vec<Op>,
    cacheable: Vec<bool>,
}

#[derive(Clone, Copy, Default)]
struct Dependency {
    arguments: u64,
    external: bool,
}

impl Dependency {
    fn merge(self, other: Self) -> Self {
        Self {
            arguments: self.arguments | other.arguments,
            external: self.external || other.external,
        }
    }

    const fn external() -> Self {
        Self {
            arguments: 0,
            external: true,
        }
    }

    const fn is_invariant(self) -> bool {
        self.arguments == 0 && !self.external
    }
}

struct FunctionAnalysis {
    expressions: Vec<Dependency>,
    returned: Dependency,
    side_effects: bool,
    side_effect_results: Vec<bool>,
}

impl CompiledProgram {
    fn has_control_flow(&self, entry: usize) -> Option<bool> {
        fn visit(
            functions: &[Option<CompiledFunction>],
            index: usize,
            states: &mut [u8],
        ) -> Option<bool> {
            match states[index] {
                2 => return Some(false),
                1 => return None,
                _ => {}
            }
            states[index] = 1;
            let function = functions[index].as_ref()?;
            for op in &function.ops {
                match &op.kind {
                    OpKind::Jump { .. }
                    | OpKind::JumpIfFalse { .. }
                    | OpKind::JumpIfCase { .. }
                    | OpKind::Discard => {
                        return Some(true);
                    }
                    OpKind::Call { function, .. }
                        if visit(functions, *function as usize, states)? =>
                    {
                        return Some(true);
                    }
                    _ => {}
                }
            }
            states[index] = 2;
            Some(false)
        }

        visit(
            &self.functions,
            entry,
            &mut vec![0_u8; self.functions.len()],
        )
    }

    fn inline_entry(&mut self, entry: usize) -> Option<()> {
        let mut expansions = 0_usize;
        loop {
            let entry_function = self.functions[entry].as_ref()?;
            let Some(position) = entry_function
                .ops
                .iter()
                .position(|op| matches!(&op.kind, OpKind::Call { .. }))
            else {
                return Some(());
            };
            let call = entry_function.ops[position].clone();
            let OpKind::Call {
                dst,
                function,
                arguments,
            } = call.kind
            else {
                return None;
            };
            let callee = self.functions[function as usize].as_ref()?.clone();
            let entry_function = self.functions[entry].as_mut()?;
            let register_base = u32::try_from(entry_function.expression_count).ok()?;
            let local_base = u32::try_from(entry_function.local_types.len()).ok()?;
            entry_function
                .local_types
                .extend_from_slice(&callee.local_types);
            let mut replacement = Vec::with_capacity(callee.ops.len());
            for mut op in callee.ops {
                match &mut op.kind {
                    OpKind::Argument { dst: target, index } => {
                        let source = *arguments.get(*index as usize)?;
                        let target = target.checked_add(register_base)?;
                        op.kind = OpKind::Copy {
                            dst: target,
                            src: source,
                        };
                    }
                    OpKind::Return { value } => {
                        if let (Some(target), Some(source)) = (dst, *value) {
                            replacement.push(Op {
                                kind: OpKind::Copy {
                                    dst: target,
                                    src: source.checked_add(register_base)?,
                                },
                            });
                        }
                        continue;
                    }
                    _ => remap_operation(&mut op.kind, register_base, local_base)?,
                }
                replacement.push(op);
            }
            entry_function.ops.splice(position..=position, replacement);
            entry_function.expression_count = entry_function
                .expression_count
                .checked_add(callee.expression_count)?;
            expansions = expansions.checked_add(1)?;
            if expansions > 4096 || entry_function.expression_count > 65_536 {
                return None;
            }
        }
    }

    fn analyze(&mut self, entry: usize) -> Result<(), ()> {
        fn visit(
            functions: &[Option<CompiledFunction>],
            index: usize,
            states: &mut [u8],
            order: &mut Vec<usize>,
        ) -> Result<(), ()> {
            match states[index] {
                2 => return Ok(()),
                1 => return Err(()),
                _ => {}
            }
            states[index] = 1;
            let function = functions[index].as_ref().ok_or(())?;
            for op in &function.ops {
                if let OpKind::Call { function, .. } = &op.kind {
                    visit(functions, *function as usize, states, order)?;
                }
            }
            states[index] = 2;
            order.push(index);
            Ok(())
        }

        let mut states = vec![0_u8; self.functions.len()];
        let mut order = Vec::new();
        visit(&self.functions, entry, &mut states, &mut order)?;
        let mut analyses: Vec<Option<FunctionAnalysis>> =
            (0..self.functions.len()).map(|_| None).collect();
        for &index in &order {
            let function = self.functions[index].as_ref().ok_or(())?;
            let evaluation = analyze_function(function, &analyses)?;
            let cacheable = cacheable_ops(function, &evaluation);
            self.functions[index].as_mut().ok_or(())?.cacheable = cacheable;
            analyses[index] = Some(evaluation);
        }
        Ok(())
    }
}

fn analyze_function(
    function: &CompiledFunction,
    analyses: &[Option<FunctionAnalysis>],
) -> Result<FunctionAnalysis, ()> {
    let mut expressions = vec![Dependency::default(); function.expression_count];
    let mut locals = vec![Dependency::default(); function.local_types.len()];
    let mut returned = Dependency::default();
    let mut side_effects = false;
    let mut side_effect_results = vec![false; function.expression_count];
    for op in &function.ops {
        let mut destination = None;
        let dependency = match &op.kind {
            OpKind::Literal { dst, .. }
            | OpKind::Constant { dst, .. }
            | OpKind::ZeroValue { dst, .. }
            | OpKind::GlobalValue { dst, .. } => {
                destination = Some(*dst);
                Dependency::default()
            }
            OpKind::LoadPlace { dst, place } => {
                destination = Some(*dst);
                match place {
                    Place::Local { index, .. } => locals[*index],
                    Place::Global { uniform: true, .. } => Dependency::default(),
                    Place::Global { .. } => Dependency::external(),
                }
            }
            OpKind::StorePlace { place, src } => {
                let source = expressions[*src as usize];
                match place {
                    Place::Local { index, .. } => {
                        locals[*index] = locals[*index].merge(source);
                    }
                    Place::Global { .. } => side_effects = true,
                }
                Dependency::default()
            }
            OpKind::LoadDynamicPlace { dst, .. } | OpKind::Derivative { dst, .. } => {
                destination = Some(*dst);
                Dependency::external()
            }
            OpKind::StoreDynamicPlace { place, .. } => {
                match &place.root {
                    Place::Local { index, .. } => {
                        locals[*index] = locals[*index].merge(Dependency::external());
                    }
                    Place::Global { .. } => side_effects = true,
                }
                Dependency::default()
            }
            OpKind::InitLocal { local, src } => {
                locals[*local as usize] = expressions[*src as usize];
                Dependency::default()
            }
            OpKind::Argument { dst, index } => {
                destination = Some(*dst);
                let bit = 1_u64.checked_shl(*index).ok_or(())?;
                Dependency {
                    arguments: bit,
                    external: false,
                }
            }
            OpKind::Compose {
                dst, components, ..
            } => {
                destination = Some(*dst);
                components
                    .iter()
                    .fold(Dependency::default(), |dependency, component| {
                        dependency.merge(expressions[*component as usize])
                    })
            }
            OpKind::AccessIndex { dst, base, .. }
            | OpKind::Swizzle {
                dst, vector: base, ..
            } => {
                destination = Some(*dst);
                expressions[*base as usize]
            }
            OpKind::Access { dst, base, index } => {
                destination = Some(*dst);
                expressions[*base as usize].merge(expressions[*index as usize])
            }
            OpKind::Splat { dst, value, .. }
            | OpKind::Unary {
                dst, src: value, ..
            }
            | OpKind::As {
                dst, src: value, ..
            }
            | OpKind::Bitcast {
                dst, src: value, ..
            }
            | OpKind::Copy { dst, src: value }
            | OpKind::Relational {
                dst,
                argument: value,
                ..
            } => {
                destination = Some(*dst);
                expressions[*value as usize]
            }
            OpKind::Binary {
                dst, left, right, ..
            } => {
                destination = Some(*dst);
                expressions[*left as usize].merge(expressions[*right as usize])
            }
            OpKind::Select {
                dst,
                condition,
                accept,
                reject,
            } => {
                destination = Some(*dst);
                expressions[*condition as usize]
                    .merge(expressions[*accept as usize])
                    .merge(expressions[*reject as usize])
            }
            OpKind::Math {
                dst,
                arg,
                arg1,
                arg2,
                arg3,
                ..
            } => {
                destination = Some(*dst);
                let mut dependency = expressions[*arg as usize];
                for operand in [arg1, arg2, arg3].into_iter().flatten() {
                    dependency = dependency.merge(expressions[*operand as usize]);
                }
                dependency
            }
            OpKind::ImageSample {
                dst,
                image,
                coordinate,
            } => {
                destination = Some(*dst);
                expressions[*image as usize]
                    .merge(expressions[*coordinate as usize])
                    .merge(Dependency::external())
            }
            OpKind::Call {
                dst,
                function: callee,
                arguments,
            } => {
                let callee = analyses[*callee as usize].as_ref().ok_or(())?;
                let mut dependency = Dependency {
                    arguments: 0,
                    external: callee.returned.external,
                };
                for (index, argument) in arguments.iter().enumerate() {
                    let bit = 1_u64
                        .checked_shl(u32::try_from(index).map_err(|_| ())?)
                        .ok_or(())?;
                    if callee.returned.arguments & bit != 0 {
                        dependency = dependency.merge(expressions[*argument as usize]);
                    }
                }
                side_effects |= callee.side_effects;
                destination = *dst;
                if callee.side_effects
                    && let Some(dst) = dst
                {
                    side_effect_results[*dst as usize] = true;
                }
                dependency
            }
            OpKind::Return { value } => {
                if let Some(value) = value {
                    returned = returned.merge(expressions[*value as usize]);
                }
                Dependency::default()
            }
            OpKind::Jump { .. }
            | OpKind::JumpIfFalse { .. }
            | OpKind::JumpIfCase { .. }
            | OpKind::Discard => Dependency::default(),
        };
        if let Some(dst) = destination {
            expressions[dst as usize] = dependency;
        }
    }
    Ok(FunctionAnalysis {
        expressions,
        returned,
        side_effects,
        side_effect_results,
    })
}

fn cacheable_ops(function: &CompiledFunction, analysis: &FunctionAnalysis) -> Vec<bool> {
    function
        .ops
        .iter()
        .map(|op| {
            let destination = match &op.kind {
                OpKind::Literal { dst, .. }
                | OpKind::Constant { dst, .. }
                | OpKind::ZeroValue { dst, .. }
                | OpKind::GlobalValue { dst, .. }
                | OpKind::LoadPlace { dst, .. }
                | OpKind::LoadDynamicPlace { dst, .. }
                | OpKind::Argument { dst, .. }
                | OpKind::Compose { dst, .. }
                | OpKind::AccessIndex { dst, .. }
                | OpKind::Access { dst, .. }
                | OpKind::Swizzle { dst, .. }
                | OpKind::Splat { dst, .. }
                | OpKind::Unary { dst, .. }
                | OpKind::Binary { dst, .. }
                | OpKind::Select { dst, .. }
                | OpKind::Math { dst, .. }
                | OpKind::As { dst, .. }
                | OpKind::Bitcast { dst, .. }
                | OpKind::Copy { dst, .. }
                | OpKind::Relational { dst, .. }
                | OpKind::Derivative { dst, .. }
                | OpKind::ImageSample { dst, .. } => Some(*dst),
                OpKind::Call { dst, .. } => *dst,
                OpKind::StorePlace { .. }
                | OpKind::StoreDynamicPlace { .. }
                | OpKind::InitLocal { .. }
                | OpKind::Return { .. }
                | OpKind::Jump { .. }
                | OpKind::JumpIfFalse { .. }
                | OpKind::JumpIfCase { .. }
                | OpKind::Discard => None,
            }?;
            let is_call = matches!(&op.kind, OpKind::Call { .. });
            Some(
                analysis.expressions[destination as usize].is_invariant()
                    && !(is_call && analysis.side_effect_results[destination as usize]),
            )
        })
        .map(|cacheable| cacheable.unwrap_or(false))
        .collect()
}

#[derive(Clone, Debug)]
struct Op {
    kind: OpKind,
}

#[derive(Clone, Debug)]
enum OpKind {
    Literal {
        dst: u32,
        literal: Literal,
    },
    Constant {
        dst: u32,
        constant: Handle<naga::Constant>,
    },
    ZeroValue {
        dst: u32,
        ty: Handle<naga::Type>,
    },
    GlobalValue {
        dst: u32,
        global: u32,
    },
    LoadPlace {
        dst: u32,
        place: Place,
    },
    StorePlace {
        place: Place,
        src: u32,
    },
    LoadDynamicPlace {
        dst: u32,
        place: DynamicPlace,
    },
    StoreDynamicPlace {
        place: DynamicPlace,
        src: u32,
    },
    InitLocal {
        local: u32,
        src: u32,
    },
    Argument {
        dst: u32,
        index: u32,
    },
    Compose {
        dst: u32,
        ty: Handle<naga::Type>,
        components: Vec<u32>,
    },
    AccessIndex {
        dst: u32,
        base: u32,
        index: u32,
    },
    Access {
        dst: u32,
        base: u32,
        index: u32,
    },
    Swizzle {
        dst: u32,
        vector: u32,
        pattern: [u8; 4],
        length: u8,
    },
    Splat {
        dst: u32,
        value: u32,
        size: VectorSize,
    },
    Unary {
        dst: u32,
        operator: UnaryOperator,
        src: u32,
    },
    Binary {
        dst: u32,
        operator: BinaryOperator,
        left: u32,
        right: u32,
    },
    Select {
        dst: u32,
        condition: u32,
        accept: u32,
        reject: u32,
    },
    Math {
        dst: u32,
        function: MathFunction,
        arg: u32,
        arg1: Option<u32>,
        arg2: Option<u32>,
        arg3: Option<u32>,
    },
    As {
        dst: u32,
        src: u32,
        target: Scalar,
    },
    Bitcast {
        dst: u32,
        src: u32,
    },
    Copy {
        dst: u32,
        src: u32,
    },
    Jump {
        target: u32,
    },
    JumpIfFalse {
        condition: u32,
        target: u32,
    },
    JumpIfCase {
        selector: u32,
        case: SwitchValue,
        target: u32,
    },
    Discard,
    Relational {
        dst: u32,
        function: RelationalFunction,
        argument: u32,
    },
    Derivative {
        dst: u32,
        axis: DerivativeAxis,
        src: u32,
    },
    ImageSample {
        dst: u32,
        image: u32,
        coordinate: u32,
    },
    Call {
        dst: Option<u32>,
        function: u32,
        arguments: Vec<u32>,
    },
    Return {
        value: Option<u32>,
    },
}

#[derive(Clone, Debug)]
enum Place {
    Global {
        index: usize,
        path: Vec<usize>,
        uniform: bool,
    },
    Local {
        index: usize,
        path: Vec<usize>,
    },
}

impl Place {
    fn with_index(mut self, index: usize) -> Self {
        let path = match &mut self {
            Self::Global { path, .. } | Self::Local { path, .. } => path,
        };
        path.push(index);
        self
    }
}

#[derive(Clone, Debug)]
struct DynamicPlace {
    root: Place,
    indices: Vec<PlaceIndex>,
}

impl DynamicPlace {
    fn from_place(place: Place) -> Self {
        let mut indices = Vec::new();
        let path = match &place {
            Place::Global { path, .. } | Place::Local { path, .. } => path,
        };
        indices.extend(path.iter().copied().map(PlaceIndex::Static));
        let mut root = place;
        match &mut root {
            Place::Global { path, .. } | Place::Local { path, .. } => path.clear(),
        }
        Self { root, indices }
    }

    fn with_static(mut self, index: usize) -> Self {
        self.indices.push(PlaceIndex::Static(index));
        self
    }

    fn with_register(mut self, register: u32) -> Self {
        self.indices.push(PlaceIndex::Register(register));
        self
    }
}

#[derive(Clone, Debug)]
enum PlaceIndex {
    Static(usize),
    Register(u32),
}

#[derive(Clone)]
enum Resolved {
    Slot(u32),
    Place(Place),
    DynamicPlace(DynamicPlace),
}

struct Compiler<'module> {
    module: &'module Module,
    functions: Vec<Option<CompiledFunction>>,
    visiting: Vec<bool>,
}

impl<'module> Compiler<'module> {
    fn compile(module: &'module Module, entry: &Function) -> Option<CompiledProgram> {
        let count = module.functions.len() + 1;
        let entry_index = module.functions.len();
        let mut compiler = Self {
            module,
            functions: (0..count).map(|_| None).collect(),
            visiting: vec![false; count],
        };
        compiler.compile_function_ref(entry_index, entry).ok()?;
        let mut program = CompiledProgram {
            functions: compiler.functions,
        };
        if !program.has_control_flow(entry_index)? {
            program.inline_entry(entry_index)?;
            program.analyze(entry_index).ok()?;
        }
        Some(program)
    }

    fn compile_function(&mut self, handle: Handle<Function>) -> Result<(), ()> {
        let index = handle.index();
        if self.visiting[index] || self.functions[index].is_some() {
            return Ok(());
        }
        let module = self.module;
        self.compile_function_ref(index, &module.functions[handle])
    }

    fn compile_function_ref(&mut self, index: usize, function: &Function) -> Result<(), ()> {
        if self.visiting[index] || self.functions[index].is_some() {
            return Ok(());
        }
        self.visiting[index] = true;
        let mut builder = FunctionBuilder {
            module: self.module,
            function,
            resolved: vec![None; function.expressions.len()],
            ops: Vec::new(),
            controls: Vec::new(),
        };
        for (index, (_, local)) in function.local_variables.iter().enumerate() {
            if let Some(init) = local.init {
                let source = builder.value(init)?;
                builder.ops.push(Op {
                    kind: OpKind::InitLocal {
                        local: u32::try_from(index).map_err(|_| ())?,
                        src: source,
                    },
                });
            }
        }
        builder.block(self, &function.body)?;
        let compiled = CompiledFunction {
            local_types: function
                .local_variables
                .iter()
                .map(|(_, local)| local.ty)
                .collect(),
            expression_count: function.expressions.len(),
            ops: builder.ops,
            cacheable: Vec::new(),
        };
        self.visiting[index] = false;
        self.functions[index] = Some(compiled);
        Ok(())
    }
}

struct FunctionBuilder<'module> {
    module: &'module Module,
    function: &'module Function,
    resolved: Vec<Option<Resolved>>,
    ops: Vec<Op>,
    controls: Vec<ControlBuilder>,
}

#[derive(Default)]
struct LoopBuilder {
    breaks: Vec<usize>,
    body_continues: Vec<usize>,
    continuing_continues: Vec<usize>,
    in_continuing: bool,
}

enum ControlBuilder {
    Loop(LoopBuilder),
    Switch { breaks: Vec<usize> },
}

impl ControlBuilder {
    fn breaks_mut(&mut self) -> &mut Vec<usize> {
        match self {
            Self::Loop(loop_builder) => &mut loop_builder.breaks,
            Self::Switch { breaks } => breaks,
        }
    }
}

impl FunctionBuilder<'_> {
    fn block(&mut self, compiler: &mut Compiler<'_>, block: &naga::Block) -> Result<(), ()> {
        for statement in block {
            match statement {
                Statement::Emit(range) => {
                    for handle in range.clone() {
                        let _ = self.resolve(handle)?;
                    }
                }
                Statement::Block(block) => self.block(compiler, block)?,
                Statement::Store { pointer, value } => {
                    let target = self.resolve(*pointer)?;
                    let source = self.value(*value)?;
                    match target {
                        Resolved::Place(place) => self.ops.push(Op {
                            kind: OpKind::StorePlace { place, src: source },
                        }),
                        Resolved::DynamicPlace(place) => self.ops.push(Op {
                            kind: OpKind::StoreDynamicPlace { place, src: source },
                        }),
                        Resolved::Slot(_) => return Err(()),
                    }
                }
                Statement::Call {
                    function,
                    arguments,
                    result,
                } => {
                    compiler.compile_function(*function)?;
                    let mut values = Vec::with_capacity(arguments.len());
                    for argument in arguments {
                        values.push(self.value(*argument)?);
                    }
                    let destination = result.map(|handle| {
                        let slot = u32::try_from(handle.index()).map_err(|_| ())?;
                        self.resolved[handle.index()] = Some(Resolved::Slot(slot));
                        Ok::<_, ()>(slot)
                    });
                    let destination = destination.transpose()?;
                    self.ops.push(Op {
                        kind: OpKind::Call {
                            dst: destination,
                            function: u32::try_from(function.index()).map_err(|_| ())?,
                            arguments: values,
                        },
                    });
                }
                Statement::If {
                    condition,
                    accept,
                    reject,
                } => {
                    let condition = self.value(*condition)?;
                    let branch = self.ops.len();
                    self.ops.push(Op {
                        kind: OpKind::JumpIfFalse {
                            condition,
                            target: 0,
                        },
                    });
                    self.block(compiler, accept)?;
                    let bypass = self.ops.len();
                    self.ops.push(Op {
                        kind: OpKind::Jump { target: 0 },
                    });
                    let reject_target = u32::try_from(self.ops.len()).map_err(|_| ())?;
                    let OpKind::JumpIfFalse { target, .. } = &mut self.ops[branch].kind else {
                        return Err(());
                    };
                    *target = reject_target;
                    self.block(compiler, reject)?;
                    let end = u32::try_from(self.ops.len()).map_err(|_| ())?;
                    let OpKind::Jump { target } = &mut self.ops[bypass].kind else {
                        return Err(());
                    };
                    *target = end;
                }
                Statement::Loop {
                    body,
                    continuing,
                    break_if,
                } => {
                    let loop_start = u32::try_from(self.ops.len()).map_err(|_| ())?;
                    self.controls
                        .push(ControlBuilder::Loop(LoopBuilder::default()));
                    self.block(compiler, body)?;
                    let continuing_start = u32::try_from(self.ops.len()).map_err(|_| ())?;
                    let body_continues = {
                        let ControlBuilder::Loop(context) = self.controls.last_mut().ok_or(())?
                        else {
                            return Err(());
                        };
                        context.in_continuing = true;
                        std::mem::take(&mut context.body_continues)
                    };
                    for jump in body_continues {
                        self.patch_jump(jump, continuing_start)?;
                    }
                    self.block(compiler, continuing)?;
                    let check = u32::try_from(self.ops.len()).map_err(|_| ())?;
                    let ControlBuilder::Loop(context) = self.controls.pop().ok_or(())? else {
                        return Err(());
                    };
                    for &jump in &context.continuing_continues {
                        self.patch_jump(jump, check)?;
                    }
                    let exit = if let Some(condition) = break_if {
                        let condition = self.value(*condition)?;
                        let false_jump = self.ops.len();
                        self.ops.push(Op {
                            kind: OpKind::JumpIfFalse {
                                condition,
                                target: 0,
                            },
                        });
                        let exit_jump = self.ops.len();
                        self.ops.push(Op {
                            kind: OpKind::Jump { target: 0 },
                        });
                        let after_exit = u32::try_from(self.ops.len()).map_err(|_| ())?;
                        self.patch_jump(false_jump, after_exit)?;
                        Some(exit_jump)
                    } else {
                        None
                    };
                    self.ops.push(Op {
                        kind: OpKind::Jump { target: loop_start },
                    });
                    let loop_end = u32::try_from(self.ops.len()).map_err(|_| ())?;
                    for jump in context.breaks {
                        self.patch_jump(jump, loop_end)?;
                    }
                    if let Some(exit_jump) = exit {
                        self.patch_jump(exit_jump, loop_end)?;
                    }
                }
                Statement::Switch { selector, cases } => {
                    let selector = self.value(*selector)?;
                    let mut dispatch_jumps = vec![None; cases.len()];
                    let mut default_dispatch = None;
                    let mut default_case = None;
                    for (index, case) in cases.iter().enumerate().rev() {
                        if matches!(case.value, naga::SwitchValue::Default) {
                            default_case = Some(index);
                        } else {
                            let jump = self.ops.len();
                            self.ops.push(Op {
                                kind: OpKind::JumpIfCase {
                                    selector,
                                    case: case.value,
                                    target: 0,
                                },
                            });
                            dispatch_jumps[index] = Some(jump);
                        }
                    }
                    let mut end_jumps = Vec::new();
                    if default_case.is_some() {
                        default_dispatch = Some(self.ops.len());
                        self.ops.push(Op {
                            kind: OpKind::Jump { target: 0 },
                        });
                    } else {
                        end_jumps.push(self.ops.len());
                        self.ops.push(Op {
                            kind: OpKind::Jump { target: 0 },
                        });
                    }
                    self.controls
                        .push(ControlBuilder::Switch { breaks: Vec::new() });
                    for (index, case) in cases.iter().enumerate() {
                        let start = u32::try_from(self.ops.len()).map_err(|_| ())?;
                        if let Some(jump) = dispatch_jumps[index] {
                            let OpKind::JumpIfCase { target, .. } = &mut self.ops[jump].kind else {
                                return Err(());
                            };
                            *target = start;
                        } else if let Some(jump) = default_dispatch {
                            let OpKind::Jump { target } = &mut self.ops[jump].kind else {
                                return Err(());
                            };
                            *target = start;
                            default_dispatch = None;
                        }
                        self.block(compiler, &case.body)?;
                        if !case.fall_through {
                            end_jumps.push(self.ops.len());
                            self.ops.push(Op {
                                kind: OpKind::Jump { target: 0 },
                            });
                        }
                    }
                    let end = u32::try_from(self.ops.len()).map_err(|_| ())?;
                    let Some(ControlBuilder::Switch { breaks }) = self.controls.pop() else {
                        return Err(());
                    };
                    for jump in end_jumps.into_iter().chain(breaks) {
                        self.patch_jump(jump, end)?;
                    }
                }
                Statement::Break => {
                    let jump = self.ops.len();
                    self.ops.push(Op {
                        kind: OpKind::Jump { target: 0 },
                    });
                    self.controls.last_mut().ok_or(())?.breaks_mut().push(jump);
                }
                Statement::Continue => {
                    let jump = self.ops.len();
                    self.ops.push(Op {
                        kind: OpKind::Jump { target: 0 },
                    });
                    let context = self
                        .controls
                        .iter_mut()
                        .rev()
                        .find_map(|control| match control {
                            ControlBuilder::Loop(context) => Some(context),
                            ControlBuilder::Switch { .. } => None,
                        })
                        .ok_or(())?;
                    if context.in_continuing {
                        context.continuing_continues.push(jump);
                    } else {
                        context.body_continues.push(jump);
                    }
                }
                Statement::Return { value } => {
                    let value = value.map(|handle| self.value(handle)).transpose()?;
                    self.ops.push(Op {
                        kind: OpKind::Return { value },
                    });
                }
                Statement::Kill => self.ops.push(Op {
                    kind: OpKind::Discard,
                }),
                _ => return Err(()),
            }
        }
        Ok(())
    }

    fn patch_jump(&mut self, index: usize, target: u32) -> Result<(), ()> {
        let OpKind::Jump { target: slot } = &mut self.ops.get_mut(index).ok_or(())?.kind else {
            return Err(());
        };
        *slot = target;
        Ok(())
    }

    fn value(&mut self, handle: Handle<Expression>) -> Result<u32, ()> {
        match self.resolve(handle)? {
            Resolved::Slot(slot) => Ok(slot),
            Resolved::Place(place) => {
                let dst = u32::try_from(handle.index()).map_err(|_| ())?;
                self.ops.push(Op {
                    kind: OpKind::LoadPlace { dst, place },
                });
                Ok(dst)
            }
            Resolved::DynamicPlace(place) => {
                let dst = u32::try_from(handle.index()).map_err(|_| ())?;
                self.ops.push(Op {
                    kind: OpKind::LoadDynamicPlace { dst, place },
                });
                Ok(dst)
            }
        }
    }

    fn resolve(&mut self, handle: Handle<Expression>) -> Result<Resolved, ()> {
        let index = handle.index();
        if let Some(resolved) = &self.resolved[index] {
            return Ok(resolved.clone());
        }
        let dst = u32::try_from(index).map_err(|_| ())?;
        let resolved = match self.expression(handle, dst)? {
            Resolved::Slot(slot) => {
                self.resolved[index] = Some(Resolved::Slot(slot));
                Resolved::Slot(slot)
            }
            Resolved::Place(place) => {
                self.resolved[index] = Some(Resolved::Place(place.clone()));
                Resolved::Place(place)
            }
            Resolved::DynamicPlace(place) => {
                self.resolved[index] = Some(Resolved::DynamicPlace(place.clone()));
                Resolved::DynamicPlace(place)
            }
        };
        Ok(resolved)
    }

    fn expression(&mut self, handle: Handle<Expression>, dst: u32) -> Result<Resolved, ()> {
        let expression = &self.function.expressions[handle];
        let kind = match expression {
            Expression::Literal(literal) => OpKind::Literal {
                dst,
                literal: *literal,
            },
            Expression::Constant(constant) => OpKind::Constant {
                dst,
                constant: *constant,
            },
            Expression::ZeroValue(ty) => OpKind::ZeroValue { dst, ty: *ty },
            Expression::Compose { ty, components } => {
                let mut values = Vec::with_capacity(components.len());
                for component in components {
                    values.push(self.value(*component)?);
                }
                OpKind::Compose {
                    dst,
                    ty: *ty,
                    components: values,
                }
            }
            Expression::Access { base, index } => {
                let index = self.value(*index)?;
                match self.resolve(*base)? {
                    Resolved::Slot(base) => OpKind::Access { dst, base, index },
                    Resolved::Place(place) => {
                        return Ok(Resolved::DynamicPlace(
                            DynamicPlace::from_place(place).with_register(index),
                        ));
                    }
                    Resolved::DynamicPlace(place) => {
                        return Ok(Resolved::DynamicPlace(place.with_register(index)));
                    }
                }
            }
            Expression::AccessIndex { base, index } => match self.resolve(*base)? {
                Resolved::Place(place) => {
                    return Ok(Resolved::Place(place.with_index(*index as usize)));
                }
                Resolved::DynamicPlace(place) => {
                    return Ok(Resolved::DynamicPlace(place.with_static(*index as usize)));
                }
                Resolved::Slot(base) => OpKind::AccessIndex {
                    dst,
                    base,
                    index: *index,
                },
            },
            Expression::Splat { size, value } => OpKind::Splat {
                dst,
                value: self.value(*value)?,
                size: *size,
            },
            Expression::Swizzle {
                size,
                vector,
                pattern,
            } => {
                let length = u8::try_from(vector_len(*size)).map_err(|_| ())?;
                let mut encoded = [0_u8; 4];
                for (target, component) in encoded.iter_mut().zip(pattern) {
                    *target = *component as u8;
                }
                OpKind::Swizzle {
                    dst,
                    vector: self.value(*vector)?,
                    pattern: encoded,
                    length,
                }
            }
            Expression::FunctionArgument(index) => OpKind::Argument { dst, index: *index },
            Expression::GlobalVariable(global) => {
                let variable = &self.module.global_variables[*global];
                if matches!(
                    self.module.types[variable.ty].inner,
                    TypeInner::Image { .. } | TypeInner::Sampler { .. }
                ) {
                    OpKind::GlobalValue {
                        dst,
                        global: u32::try_from(global.index()).map_err(|_| ())?,
                    }
                } else {
                    return Ok(Resolved::Place(Place::Global {
                        index: global.index(),
                        path: Vec::new(),
                        uniform: variable.space == AddressSpace::Uniform,
                    }));
                }
            }
            Expression::LocalVariable(local) => {
                return Ok(Resolved::Place(Place::Local {
                    index: local.index(),
                    path: Vec::new(),
                }));
            }
            Expression::Load { pointer } => match self.resolve(*pointer)? {
                Resolved::Place(place) => OpKind::LoadPlace { dst, place },
                Resolved::DynamicPlace(place) => OpKind::LoadDynamicPlace { dst, place },
                Resolved::Slot(_) => return Err(()),
            },
            Expression::ImageSample {
                image, coordinate, ..
            } => OpKind::ImageSample {
                dst,
                image: self.value(*image)?,
                coordinate: self.value(*coordinate)?,
            },
            Expression::Unary { op, expr } => OpKind::Unary {
                dst,
                operator: *op,
                src: self.value(*expr)?,
            },
            Expression::Binary { op, left, right } => OpKind::Binary {
                dst,
                operator: *op,
                left: self.value(*left)?,
                right: self.value(*right)?,
            },
            Expression::Select {
                condition,
                accept,
                reject,
            } => OpKind::Select {
                dst,
                condition: self.value(*condition)?,
                accept: self.value(*accept)?,
                reject: self.value(*reject)?,
            },
            Expression::Derivative { axis, expr, .. } => OpKind::Derivative {
                dst,
                axis: *axis,
                src: self.value(*expr)?,
            },
            Expression::Relational { fun, argument } => OpKind::Relational {
                dst,
                function: *fun,
                argument: self.value(*argument)?,
            },
            Expression::Math {
                fun,
                arg,
                arg1,
                arg2,
                arg3,
            } => OpKind::Math {
                dst,
                function: *fun,
                arg: self.value(*arg)?,
                arg1: arg1.map(|value| self.value(value)).transpose()?,
                arg2: arg2.map(|value| self.value(value)).transpose()?,
                arg3: arg3.map(|value| self.value(value)).transpose()?,
            },
            Expression::As { expr, target } => OpKind::As {
                dst,
                src: self.value(*expr)?,
                target: *target,
            },
            Expression::Bitcast { expr, .. } => OpKind::Bitcast {
                dst,
                src: self.value(*expr)?,
            },
            Expression::CallResult(_) => return Ok(Resolved::Slot(dst)),
            _ => return Err(()),
        };
        self.ops.push(Op { kind });
        Ok(Resolved::Slot(dst))
    }
}

fn remap_register(register: &mut u32, base: u32) -> Option<()> {
    *register = register.checked_add(base)?;
    Some(())
}

fn remap_place(place: &mut Place, local_base: u32) -> Option<()> {
    if let Place::Local { index, .. } = place {
        *index = index.checked_add(local_base as usize)?;
    }
    Some(())
}

fn remap_dynamic_place(
    place: &mut DynamicPlace,
    register_base: u32,
    local_base: u32,
) -> Option<()> {
    remap_place(&mut place.root, local_base)?;
    for index in &mut place.indices {
        if let PlaceIndex::Register(register) = index {
            remap_register(register, register_base)?;
        }
    }
    Some(())
}

fn remap_operation(kind: &mut OpKind, register_base: u32, local_base: u32) -> Option<()> {
    match kind {
        OpKind::Literal { dst, .. }
        | OpKind::Constant { dst, .. }
        | OpKind::ZeroValue { dst, .. }
        | OpKind::GlobalValue { dst, .. }
        | OpKind::Argument { dst, .. } => remap_register(dst, register_base),
        OpKind::LoadPlace { dst, place } => {
            remap_register(dst, register_base)?;
            remap_place(place, local_base)
        }
        OpKind::StorePlace { place, src } => {
            remap_place(place, local_base)?;
            remap_register(src, register_base)
        }
        OpKind::LoadDynamicPlace { dst, place } => {
            remap_register(dst, register_base)?;
            remap_dynamic_place(place, register_base, local_base)
        }
        OpKind::StoreDynamicPlace { place, src } => {
            remap_dynamic_place(place, register_base, local_base)?;
            remap_register(src, register_base)
        }
        OpKind::InitLocal { local, src } => {
            *local = local.checked_add(local_base)?;
            remap_register(src, register_base)
        }
        OpKind::Compose {
            dst, components, ..
        } => {
            remap_register(dst, register_base)?;
            for component in components {
                remap_register(component, register_base)?;
            }
            Some(())
        }
        OpKind::AccessIndex { dst, base, .. }
        | OpKind::Swizzle {
            dst, vector: base, ..
        } => {
            remap_register(dst, register_base)?;
            remap_register(base, register_base)
        }
        OpKind::Access { dst, base, index } => {
            remap_register(dst, register_base)?;
            remap_register(base, register_base)?;
            remap_register(index, register_base)
        }
        OpKind::Splat { dst, value, .. }
        | OpKind::Unary {
            dst, src: value, ..
        }
        | OpKind::As {
            dst, src: value, ..
        }
        | OpKind::Bitcast {
            dst, src: value, ..
        }
        | OpKind::Copy { dst, src: value }
        | OpKind::Relational {
            dst,
            argument: value,
            ..
        } => {
            remap_register(dst, register_base)?;
            remap_register(value, register_base)
        }
        OpKind::Binary {
            dst, left, right, ..
        } => {
            remap_register(dst, register_base)?;
            remap_register(left, register_base)?;
            remap_register(right, register_base)
        }
        OpKind::Select {
            dst,
            condition,
            accept,
            reject,
        } => {
            remap_register(dst, register_base)?;
            remap_register(condition, register_base)?;
            remap_register(accept, register_base)?;
            remap_register(reject, register_base)
        }
        OpKind::Math {
            dst,
            arg,
            arg1,
            arg2,
            arg3,
            ..
        } => {
            remap_register(dst, register_base)?;
            remap_register(arg, register_base)?;
            for operand in [arg1, arg2, arg3].into_iter().flatten() {
                remap_register(operand, register_base)?;
            }
            Some(())
        }
        OpKind::Derivative { dst, src, .. } => {
            remap_register(dst, register_base)?;
            remap_register(src, register_base)
        }
        OpKind::ImageSample {
            dst,
            image,
            coordinate,
        } => {
            remap_register(dst, register_base)?;
            remap_register(image, register_base)?;
            remap_register(coordinate, register_base)
        }
        OpKind::Call { dst, arguments, .. } => {
            if let Some(dst) = dst {
                remap_register(dst, register_base)?;
            }
            for argument in arguments {
                remap_register(argument, register_base)?;
            }
            Some(())
        }
        OpKind::Return { .. }
        | OpKind::Jump { .. }
        | OpKind::JumpIfFalse { .. }
        | OpKind::JumpIfCase { .. }
        | OpKind::Discard => None,
    }
}

pub(crate) struct Executor<'texture> {
    globals: Vec<Value>,
    global_defaults: Vec<Value>,
    pools: Vec<Vec<Frame>>,
    textures: &'texture HashMap<u32, Texture2D<'texture>>,
    discarded: bool,
}

struct Frame {
    arguments: Vec<Value>,
    locals: Vec<Value>,
    values: Vec<Value>,
    cached: Vec<bool>,
}

impl<'texture> Executor<'texture> {
    pub(crate) fn new(runtime: Runtime<'texture>, function_count: usize) -> Self {
        Self {
            globals: runtime.globals,
            global_defaults: runtime.global_defaults,
            pools: (0..function_count).map(|_| Vec::new()).collect(),
            textures: runtime.textures,
            discarded: false,
        }
    }

    pub(crate) fn run_entry(
        &mut self,
        module: &Module,
        plan: &CompiledProgram,
        entry: usize,
        arguments: &[Value],
    ) -> Result<Option<Value>, ShaderError> {
        self.globals.clone_from(&self.global_defaults);
        self.discarded = false;
        let value = self.execute(module, plan, entry, arguments)?;
        if self.discarded { Ok(None) } else { Ok(value) }
    }

    fn execute(
        &mut self,
        module: &Module,
        plan: &CompiledProgram,
        function_index: usize,
        arguments: &[Value],
    ) -> Result<Option<Value>, ShaderError> {
        let function = plan.functions[function_index]
            .as_ref()
            .ok_or_else(|| ShaderError::Runtime("compiled function is unavailable".to_owned()))?;
        let mut frame = self.pools[function_index].pop().unwrap_or_else(|| Frame {
            arguments: Vec::new(),
            locals: Vec::new(),
            values: Vec::new(),
            cached: Vec::new(),
        });
        frame.arguments.clear();
        frame.arguments.extend_from_slice(arguments);
        frame.locals.clear();
        frame.locals.extend(
            function
                .local_types
                .iter()
                .map(|ty| Value::zero(module, *ty)),
        );
        frame
            .values
            .resize(function.expression_count, Value::Opaque);
        frame.cached.resize(function.expression_count, false);
        let result = self
            .execute_ops(module, plan, &function.ops, &function.cacheable, &mut frame)
            .map_err(|error| match error {
                ShaderError::Runtime(message) => ShaderError::Runtime(format!(
                    "compiled function {function_index} failed: {message}"
                )),
                other => other,
            });
        self.pools[function_index].push(frame);
        result
    }

    fn execute_ops(
        &mut self,
        module: &Module,
        plan: &CompiledProgram,
        ops: &[Op],
        cacheable: &[bool],
        frame: &mut Frame,
    ) -> Result<Option<Value>, ShaderError> {
        let mut operation_index = 0_usize;
        let mut backward_jumps = 0_u32;
        while operation_index < ops.len() {
            let op_index = operation_index;
            let op = &ops[op_index];
            operation_index += 1;
            if cacheable.get(op_index).copied().unwrap_or(false)
                && matches!(&op.kind, OpKind::Literal { dst, .. }
                    | OpKind::Constant { dst, .. }
                    | OpKind::ZeroValue { dst, .. }
                    | OpKind::GlobalValue { dst, .. }
                    | OpKind::LoadPlace { dst, .. }
                    | OpKind::LoadDynamicPlace { dst, .. }
                    | OpKind::Argument { dst, .. }
                    | OpKind::Compose { dst, .. }
                    | OpKind::AccessIndex { dst, .. }
                    | OpKind::Access { dst, .. }
                    | OpKind::Swizzle { dst, .. }
                    | OpKind::Splat { dst, .. }
                    | OpKind::Unary { dst, .. }
                    | OpKind::Binary { dst, .. }
                    | OpKind::Select { dst, .. }
                    | OpKind::Math { dst, .. }
                    | OpKind::As { dst, .. }
                    | OpKind::Bitcast { dst, .. }
                    | OpKind::Copy { dst, .. }
                    | OpKind::Relational { dst, .. }
                    | OpKind::Derivative { dst, .. }
                    | OpKind::ImageSample { dst, .. }
                    | OpKind::Call { dst: Some(dst), .. }
                    if frame.cached[*dst as usize])
            {
                continue;
            }
            let value = match &op.kind {
                OpKind::Literal { dst, literal } => {
                    frame.values[*dst as usize] =
                        Value::Scalar(ScalarValue::from_literal(*literal).ok_or_else(|| {
                            ShaderError::Unsupported(format!("literal {literal:?}"))
                        })?);
                    continue;
                }
                OpKind::Constant { dst, constant } => {
                    frame.values[*dst as usize] =
                        eval_global_expr(module, module.constants[*constant].init)?;
                    continue;
                }
                OpKind::ZeroValue { dst, ty } => {
                    frame.values[*dst as usize] = Value::zero(module, *ty);
                    continue;
                }
                OpKind::GlobalValue { dst, global } => {
                    frame.values[*dst as usize] = self.globals[*global as usize].clone();
                    continue;
                }
                OpKind::LoadPlace { dst, place } => {
                    frame.values[*dst as usize] = self.load_place(module, place, &frame.locals)?;
                    continue;
                }
                OpKind::StorePlace { place, src } => {
                    let value = frame.values[*src as usize].clone();
                    let target = match place {
                        Place::Global { index, .. } => &mut self.globals[*index],
                        Place::Local { index, .. } => &mut frame.locals[*index],
                    };
                    let path = match place {
                        Place::Global { path, .. } | Place::Local { path, .. } => path,
                    };
                    assign_path(target, path, value)?;
                    continue;
                }
                OpKind::LoadDynamicPlace { dst, place } => {
                    let value =
                        self.load_dynamic_place(module, place, &frame.locals, &frame.values)?;
                    frame.values[*dst as usize] = value;
                    continue;
                }
                OpKind::StoreDynamicPlace { place, src } => {
                    let path = resolve_dynamic_path(place, &frame.values)?;
                    let value = frame.values[*src as usize].clone();
                    match &place.root {
                        Place::Global { index, .. } => {
                            assign_path(&mut self.globals[*index], &path, value)?;
                        }
                        Place::Local { index, .. } => {
                            assign_path(&mut frame.locals[*index], &path, value)?;
                        }
                    }
                    continue;
                }
                OpKind::InitLocal { local, src } => {
                    frame.locals[*local as usize] = frame.values[*src as usize].clone();
                    continue;
                }
                OpKind::Argument { dst, index } => {
                    frame.values[*dst as usize] = frame
                        .arguments
                        .get(*index as usize)
                        .cloned()
                        .ok_or_else(|| {
                            ShaderError::Runtime(format!(
                                "compiled function argument {index} is out of range"
                            ))
                        })?;
                    continue;
                }
                OpKind::Compose {
                    dst: _,
                    ty,
                    components,
                } => compose_value(
                    module,
                    *ty,
                    components
                        .iter()
                        .map(|component| frame.values[*component as usize].clone())
                        .collect(),
                )?,
                OpKind::AccessIndex {
                    dst: _,
                    base,
                    index,
                } => access_value(
                    module,
                    frame.values[*base as usize].clone(),
                    *index as usize,
                )?,
                OpKind::Access {
                    dst: _,
                    base,
                    index,
                } => {
                    let scalar = frame.values[*index as usize].as_scalar().ok_or_else(|| {
                        ShaderError::Runtime("access index is not scalar".to_owned())
                    })?;
                    let index = usize::try_from(scalar.as_i32().max(0)).unwrap_or(0);
                    access_value(module, frame.values[*base as usize].clone(), index)?
                }
                OpKind::Swizzle {
                    dst: _,
                    vector,
                    pattern,
                    length,
                } => {
                    let source = frame.values[*vector as usize].as_vector().ok_or_else(|| {
                        ShaderError::Runtime("swizzle input is not vector".to_owned())
                    })?;
                    let mut result: smallvec::SmallVec<[ScalarValue; 4]> =
                        smallvec::SmallVec::with_capacity(usize::from(*length));
                    for component in &pattern[..usize::from(*length)] {
                        let value =
                            source
                                .get(usize::from(*component))
                                .copied()
                                .ok_or_else(|| {
                                    ShaderError::Runtime(
                                        "swizzle component is out of range".to_owned(),
                                    )
                                })?;
                        result.push(ScalarValue::Float(value));
                    }
                    Value::Vector(result)
                }
                OpKind::Splat {
                    dst: _,
                    value,
                    size,
                } => {
                    let scalar = frame.values[*value as usize].as_scalar().ok_or_else(|| {
                        ShaderError::Runtime("splat input is not scalar".to_owned())
                    })?;
                    Value::Vector(vec![scalar; vector_len(*size)].into())
                }
                OpKind::Unary {
                    dst: _,
                    operator,
                    src,
                } => unary(*operator, frame.values[*src as usize].clone())?,
                OpKind::Binary {
                    dst: _,
                    operator,
                    left,
                    right,
                } => binary(
                    *operator,
                    frame.values[*left as usize].clone(),
                    frame.values[*right as usize].clone(),
                )?,
                OpKind::Select {
                    dst: _,
                    condition,
                    accept,
                    reject,
                } => select(
                    frame.values[*condition as usize].clone(),
                    frame.values[*accept as usize].clone(),
                    frame.values[*reject as usize].clone(),
                )?,
                OpKind::Math {
                    dst: _,
                    function,
                    arg,
                    arg1,
                    arg2,
                    arg3,
                } => math(
                    *function,
                    frame.values[*arg as usize].clone(),
                    arg1.map(|value| frame.values[value as usize].clone()),
                    arg2.map(|value| frame.values[value as usize].clone()),
                    arg3.map(|value| frame.values[value as usize].clone()),
                )?,
                OpKind::As {
                    dst: _,
                    src,
                    target,
                } => convert_scalar(frame.values[*src as usize].clone(), *target),
                OpKind::Bitcast { dst: _, src } | OpKind::Copy { dst: _, src } => {
                    frame.values[*src as usize].clone()
                }
                OpKind::Relational {
                    dst: _,
                    function,
                    argument,
                } => relational(*function, frame.values[*argument as usize].clone())?,
                OpKind::Derivative { dst: _, axis, src } => {
                    let _ = axis;
                    let value = &frame.values[*src as usize];
                    if let Some(vector) = value.as_vector() {
                        Value::Vector(vec![ScalarValue::Float(0.0); vector.len()].into())
                    } else {
                        Value::Scalar(ScalarValue::Float(0.0))
                    }
                }
                OpKind::ImageSample {
                    dst: _,
                    image,
                    coordinate,
                } => {
                    let Value::Texture(unit) = frame.values[*image as usize] else {
                        return Err(ShaderError::Runtime(
                            "sampled image did not resolve to a texture unit".to_owned(),
                        ));
                    };
                    let coordinate =
                        frame.values[*coordinate as usize]
                            .as_vector()
                            .ok_or_else(|| {
                                ShaderError::Runtime(
                                    "texture coordinate is not a vector".to_owned(),
                                )
                            })?;
                    let texture = self.textures.get(&unit).ok_or_else(|| {
                        ShaderError::Runtime(format!("texture unit {unit} is not bound"))
                    })?;
                    sample_texture(texture, &coordinate)?
                }
                OpKind::Call {
                    dst,
                    function,
                    arguments,
                } => {
                    let arguments: smallvec::SmallVec<[Value; 4]> = arguments
                        .iter()
                        .map(|argument| frame.values[*argument as usize].clone())
                        .collect();
                    let returned = self.execute(module, plan, *function as usize, &arguments)?;
                    if let Some(dst) = dst {
                        frame.values[*dst as usize] = returned.unwrap_or(Value::Opaque);
                    }
                    continue;
                }
                OpKind::Jump { target } => {
                    if *target as usize <= op_index {
                        backward_jumps += 1;
                        if backward_jumps > MAX_VM_BACKWARD_JUMPS {
                            return Err(ShaderError::Runtime(format!(
                                "shader loop exceeded {MAX_VM_BACKWARD_JUMPS} iterations"
                            )));
                        }
                    }
                    operation_index = *target as usize;
                    continue;
                }
                OpKind::JumpIfFalse { condition, target } => {
                    let condition =
                        frame.values[*condition as usize].as_bool().ok_or_else(|| {
                            ShaderError::Runtime("if condition is not boolean".to_owned())
                        })?;
                    if !condition {
                        if *target as usize <= op_index {
                            backward_jumps += 1;
                            if backward_jumps > MAX_VM_BACKWARD_JUMPS {
                                return Err(ShaderError::Runtime(format!(
                                    "shader loop exceeded {MAX_VM_BACKWARD_JUMPS} iterations"
                                )));
                            }
                        }
                        operation_index = *target as usize;
                    }
                    continue;
                }
                OpKind::JumpIfCase {
                    selector,
                    case,
                    target,
                } => {
                    let selector =
                        frame.values[*selector as usize]
                            .as_scalar()
                            .ok_or_else(|| {
                                ShaderError::Runtime("switch selector is not scalar".to_owned())
                            })?;
                    let matched = match case {
                        naga::SwitchValue::I32(value) => selector.as_i32() == *value,
                        naga::SwitchValue::U32(value) => selector.as_u32() == *value,
                        naga::SwitchValue::Default => true,
                    };
                    if matched {
                        operation_index = *target as usize;
                    }
                    continue;
                }
                OpKind::Discard => {
                    self.discarded = true;
                    return Ok(None);
                }
                OpKind::Return { value } => {
                    return Ok(value.map(|value| frame.values[value as usize].clone()));
                }
            };
            let dst = match &op.kind {
                OpKind::Literal { dst, .. }
                | OpKind::Constant { dst, .. }
                | OpKind::ZeroValue { dst, .. }
                | OpKind::GlobalValue { dst, .. }
                | OpKind::LoadPlace { dst, .. }
                | OpKind::LoadDynamicPlace { dst, .. }
                | OpKind::Argument { dst, .. }
                | OpKind::Compose { dst, .. }
                | OpKind::AccessIndex { dst, .. }
                | OpKind::Access { dst, .. }
                | OpKind::Swizzle { dst, .. }
                | OpKind::Splat { dst, .. }
                | OpKind::Unary { dst, .. }
                | OpKind::Binary { dst, .. }
                | OpKind::Select { dst, .. }
                | OpKind::Math { dst, .. }
                | OpKind::As { dst, .. }
                | OpKind::Bitcast { dst, .. }
                | OpKind::Copy { dst, .. }
                | OpKind::Relational { dst, .. }
                | OpKind::Derivative { dst, .. }
                | OpKind::ImageSample { dst, .. } => *dst as usize,
                OpKind::StorePlace { .. }
                | OpKind::StoreDynamicPlace { .. }
                | OpKind::InitLocal { .. }
                | OpKind::Call { .. }
                | OpKind::Return { .. }
                | OpKind::Jump { .. }
                | OpKind::JumpIfFalse { .. }
                | OpKind::JumpIfCase { .. }
                | OpKind::Discard => continue,
            };
            frame.values[dst] = value;
            if cacheable.get(op_index).copied().unwrap_or(false) {
                frame.cached[dst] = true;
            }
        }
        Ok(None)
    }

    fn load_place(
        &self,
        module: &Module,
        place: &Place,
        locals: &[Value],
    ) -> Result<Value, ShaderError> {
        let (mut value, path) = match place {
            Place::Global { index, path, .. } => (self.globals[*index].clone(), path),
            Place::Local { index, path } => (locals[*index].clone(), path),
        };
        for index in path {
            value = access_value(module, value, *index)?;
        }
        Ok(value)
    }

    fn load_dynamic_place(
        &self,
        module: &Module,
        place: &DynamicPlace,
        locals: &[Value],
        values: &[Value],
    ) -> Result<Value, ShaderError> {
        let path = resolve_dynamic_path(place, values)?;
        let mut value = self.load_place(module, &place.root, locals)?;
        for index in path {
            value = access_value(module, value, index)?;
        }
        Ok(value)
    }
}

fn resolve_dynamic_path(place: &DynamicPlace, values: &[Value]) -> Result<Vec<usize>, ShaderError> {
    let mut path = match &place.root {
        Place::Global { path, .. } | Place::Local { path, .. } => path.clone(),
    };
    for index in &place.indices {
        match index {
            PlaceIndex::Static(index) => path.push(*index),
            PlaceIndex::Register(register) => {
                let scalar = values[*register as usize].as_scalar().ok_or_else(|| {
                    ShaderError::Runtime("dynamic access index is not scalar".to_owned())
                })?;
                path.push(usize::try_from(scalar.as_i32().max(0)).unwrap_or(0));
            }
        }
    }
    Ok(path)
}

pub(crate) fn compile(module: &Module, entry: &Function) -> Option<CompiledProgram> {
    Compiler::compile(module, entry)
}
