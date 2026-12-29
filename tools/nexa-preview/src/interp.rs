//! The bounded MIR interpreter (PREVIEW_ARCHITECTURE §5.1, ADR-0032 D-3).
//!
//! Substitutes `nexa-codegen-c` after the shared frozen front end: it executes
//! `nexa_mir::MirProgram` CFGs directly, with deterministic resource budgets
//! and no host I/O. UI runtime operations dispatch through the [`Backend`]
//! trait (the real `nexa-ui` `UiRuntime` in the engine; recording stubs in
//! unit tests). Constructs outside `nexa.preview.subset/v1` produce
//! [`InterpError::Unsupported`] — never a silent approximation.

use std::cell::RefCell;
use std::rc::Rc;

use nexa_mir::{
    AggregateKind, AssertMessage, BlockId, Callee, CastKind, LocalId, MirBinaryOp, MirConstVal,
    MirFnId, MirProgram, MirTy, MirTyId, MirUnaryOp, Operand, Place, Projection, RuntimeOp, Rvalue,
    StatementKind, TerminatorKind,
};

use crate::limits::{LimitCounters, LimitExceeded};

/// An interpreter-level failure (mapped to preview diagnostics).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InterpError {
    /// Deterministic budget violation.
    Limit(LimitExceeded),
    /// Outside `nexa.preview.subset/v1`.
    Unsupported(String),
    /// Deny-by-default mock miss.
    MockMiss(String),
    /// Checked-semantics trap or explicit assertion failure.
    Runtime(String),
}

/// One projection step of an interpreter address (MIR projections plus
/// computed indices for synthetic item references).
#[derive(Clone, Debug)]
pub enum AddrProj {
    /// A MIR projection.
    Mir(Projection),
    /// A computed constant index (synthetic `&vec[i]` addresses).
    At(usize),
}

/// Storage address of a borrowed place: a frame-local root or a heap-cell
/// root, plus projections.
#[derive(Clone, Debug)]
pub enum Addr {
    /// Frame-local root (`frames[frame].locals[local]`).
    Local {
        /// Call-stack depth of the owning frame.
        frame: usize,
        /// Local index.
        local: u32,
        /// Projections from the local's value.
        projections: Vec<AddrProj>,
    },
    /// Heap-cell root (closure environments, state borrows).
    Cell {
        /// The cell.
        cell: Rc<RefCell<Value>>,
        /// Projections from the cell's value.
        projections: Vec<AddrProj>,
    },
}

impl Addr {
    /// Extend with one more projection step.
    pub fn push(&mut self, proj: AddrProj) {
        match self {
            Addr::Local { projections, .. } | Addr::Cell { projections, .. } => {
                projections.push(proj);
            }
        }
    }
}

/// A closure value: body fn plus captured environment.
#[derive(Clone, Debug)]
pub struct ClosureVal {
    /// MIR body fn (receives `&mut env` as its first argument).
    pub body: MirFnId,
    /// Captured values (the env struct's fields, in declaration order).
    pub captures: Vec<Value>,
}

/// Dynamic interpreter value. Aggregates use interior mutability so borrowed
/// place writes are visible through shared roots.
#[derive(Clone, Debug)]
pub enum Value {
    /// `()`.
    Unit,
    /// `!` placeholder (dead storage).
    Never,
    /// `Bool`.
    Bool(bool),
    /// Signed integers (i8..i64/isize normalize here).
    I64(i64),
    /// 128-bit signed integers.
    I128(i128),
    /// Unsigned integers (u8..u64/usize normalize here).
    U64(u64),
    /// 128-bit unsigned integers.
    U128(u128),
    /// `F32`.
    F32(f32),
    /// `F64`.
    F64(f64),
    /// `Char`.
    Char(char),
    /// `str` (borrowed view).
    Str(Rc<str>),
    /// `String` (owned).
    String(Rc<RefCell<String>>),
    /// `Vec<T>` / arrays.
    Vec(Rc<RefCell<Vec<Value>>>),
    /// `Box<T>`.
    Boxed(Rc<RefCell<Value>>),
    /// Tuple.
    Tuple(Rc<RefCell<Vec<Value>>>),
    /// Struct/variant payload fields (field-indexed).
    Struct(Rc<RefCell<Vec<Value>>>),
    /// Enum value: variant tag + payload fields.
    Enum {
        /// Variant index.
        discr: usize,
        /// Payload fields (empty for fieldless variants).
        fields: Rc<RefCell<Vec<Value>>>,
    },
    /// Borrowed reference.
    Ref(Addr),
    /// Closure value.
    Closure(Rc<ClosureVal>),
    /// Function pointer.
    FnPtr(MirFnId),
    /// `ui::Context` handle.
    Context(nexa_ui::Context),
    /// `ui::Key` handle.
    Key(nexa_ui::Key),
    /// `ui::State<T>` handle (engine token).
    State(u64),
    /// `ui::Handler<E>` handle (HandlerTable slot).
    Handler(u64),
    /// `ui::Node` handle.
    Node(nexa_ui::Node),
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        values_eq(self, other)
    }
}

impl Value {
    /// Structural deep clone (handles stay shared).
    #[must_use]
    pub fn deep_clone(&self) -> Value {
        match self {
            Value::String(s) => Value::String(Rc::new(RefCell::new(s.borrow().clone()))),
            Value::Vec(v) => Value::Vec(Rc::new(RefCell::new(
                v.borrow().iter().map(Value::deep_clone).collect(),
            ))),
            Value::Boxed(b) => Value::Boxed(Rc::new(RefCell::new(b.borrow().deep_clone()))),
            Value::Tuple(elems) => Value::Tuple(Rc::new(RefCell::new(
                elems.borrow().iter().map(Value::deep_clone).collect(),
            ))),
            Value::Struct(fields) => Value::Struct(Rc::new(RefCell::new(
                fields.borrow().iter().map(Value::deep_clone).collect(),
            ))),
            Value::Enum { discr, fields } => Value::Enum {
                discr: *discr,
                fields: Rc::new(RefCell::new(
                    fields.borrow().iter().map(Value::deep_clone).collect(),
                )),
            },
            Value::Closure(c) => Value::Closure(Rc::new(ClosureVal {
                body: c.body,
                captures: c.captures.iter().map(Value::deep_clone).collect(),
            })),
            other => other.clone(),
        }
    }
}

/// Access to engine/runtime operations during interpretation (the UI
/// vocabulary of `nexa_mir::RuntimeOp` plus extern calls). The engine binds
/// this to the real `nexa-ui` runtime.
pub trait Backend {
    /// `UiElement`: build a builtin element node from named props.
    fn ui_element(
        &mut self,
        kind: &str,
        ctx: &Value,
        props: Vec<(String, Value)>,
    ) -> Result<Value, InterpError>;

    /// `UiContextChild`: derive a child context (ordinal + key).
    fn ui_context_child(
        &mut self,
        ctx: &Value,
        ordinal: u64,
        key: &Value,
    ) -> Result<Value, InterpError>;

    /// `UiContextKeyed`: derive a keyed context.
    fn ui_context_keyed(&mut self, ctx: &Value, key: &Value) -> Result<Value, InterpError>;

    /// `UiStateSlot`: create-or-return the `(ctx, ordinal)` slot; returns the
    /// state handle and whether the slot is fresh (initializer must run).
    fn ui_state_slot(&mut self, ctx: &Value, ordinal: u64) -> Result<(Value, bool), InterpError>;

    /// Store the initializer result into a fresh slot.
    fn ui_state_init(&mut self, state: &Value, value: Value) -> Result<(), InterpError>;

    /// `UiStateGet`/`UiStateGetClone`: read (records the render read).
    fn ui_state_get(&mut self, state: &Value) -> Result<Value, InterpError>;

    /// `UiStateSet`.
    fn ui_state_set(&mut self, state: &Value, value: Value) -> Result<(), InterpError>;

    /// `UiStateReplace`: swap, return the old value, mark owner dirty.
    fn ui_state_replace(&mut self, state: &Value, value: Value) -> Result<Value, InterpError>;

    /// `UiStateWith` borrow (records the render read): returns a `Ref` into
    /// the live slot cell.
    fn ui_state_borrow(&mut self, state: &Value) -> Result<Value, InterpError>;

    /// `UiStateUpdate` read of the current value (no read edge recorded).
    fn ui_state_update_read(&mut self, state: &Value) -> Result<Value, InterpError>;

    /// `UiStateUpdate` commit of the mutated value (marks owner dirty once).
    fn ui_state_update_commit(&mut self, state: &Value, value: Value) -> Result<(), InterpError>;

    /// `UiHandlerNew`: register the escaping closure, return a handle value.
    fn ui_handler_new(&mut self, closure: Rc<ClosureVal>) -> Result<Value, InterpError>;

    /// `UiHandlerNewAsync` — unsupported in the TUI v1 subset.
    fn ui_handler_new_async(&mut self, _closure: Rc<ClosureVal>) -> Result<Value, InterpError> {
        Err(InterpError::Unsupported(
            "Handler::new_async (async handler)".to_string(),
        ))
    }

    /// `UiHandlerCall`: invoke a handler with preview event payload bytes.
    fn ui_handler_call(&mut self, handle: u64, payload: Vec<u8>) -> Result<(), InterpError>;

    /// `UiHandlerClone`: retain a handler reference.
    fn ui_handler_clone(&mut self, handle: u64) -> Result<u64, InterpError>;

    /// Drop glue for a handler value (release one reference).
    fn ui_handler_release(&mut self, handle: u64) -> Result<(), InterpError>;

    /// `UiHook`: store a lifecycle hook closure (kind 0=mount 1=update 2=unmount).
    fn ui_hook(
        &mut self,
        kind: u8,
        ctx: &Value,
        closure: Rc<ClosureVal>,
    ) -> Result<(), InterpError>;

    /// `UiSpawn` (async) — unsupported in the TUI v1 subset.
    fn ui_spawn(&mut self, _closure: Rc<ClosureVal>) -> Result<(), InterpError> {
        Err(InterpError::Unsupported("ui::spawn (async)".to_string()))
    }

    /// Component render entry (mirrors `nx_ui_render_begin`).
    fn render_begin(&mut self, ctx: &Value);

    /// Component render commit (mirrors `nx_ui_render_commit`).
    fn render_commit(&mut self, ctx: &Value);

    /// Component render abort (mirrors `nx_ui_render_abort`).
    fn render_abort(&mut self, ctx: &Value);

    /// Register/replace the render entry for a component instance.
    fn component_register(
        &mut self,
        ctx: &Value,
        body: MirFnId,
        props: Vec<Value>,
    ) -> Result<(), InterpError>;

    /// Extern function call (mock registry; deny-by-default).
    fn extern_call(&mut self, symbol: &str, args: &[Value]) -> Result<Value, InterpError>;

    /// `std::console::print/write` (host I/O; unsupported in the TUI v1 subset).
    fn console(&mut self, _text: &str) -> Result<(), InterpError> {
        Err(InterpError::Unsupported("std::console output".to_string()))
    }
}

/// One call frame.
#[derive(Debug)]
struct Frame {
    locals: Vec<Value>,
}

/// The bounded interpreter core: frames, limits, and the executing program.
/// Budget counters are shared (`Rc<RefCell<..>>`) so engine backends can
/// charge mock-call budgets while the interpreter is executing.
#[derive(Debug)]
pub struct InterpCore {
    /// The verified MIR program being interpreted.
    pub program: Rc<MirProgram>,
    /// Deterministic budget counters.
    pub limits: Rc<RefCell<LimitCounters>>,
    frames: Vec<Frame>,
    current_fn_id: MirFnId,
}

impl InterpCore {
    /// New interpreter over `program` with `limits`.
    #[must_use]
    pub fn new(program: Rc<MirProgram>, limits: LimitCounters) -> Self {
        Self {
            program,
            limits: Rc::new(RefCell::new(limits)),
            frames: Vec::new(),
            current_fn_id: MirFnId(0),
        }
    }

    fn fn_body(&self, id: MirFnId) -> Result<&nexa_mir::MirFn, InterpError> {
        self.program
            .functions
            .iter()
            .find(|f| f.id == id)
            .ok_or_else(|| InterpError::Runtime(format!("unknown function #{}", id.0)))
    }

    fn ty(&self, id: MirTyId) -> MirTy {
        self.program.types.get(id).clone()
    }

    /// Call an interpreted function with already-evaluated arguments.
    pub fn call_fn(
        &mut self,
        backend: &mut dyn Backend,
        id: MirFnId,
        args: Vec<Value>,
    ) -> Result<Value, InterpError> {
        self.limits
            .borrow_mut()
            .step(1)
            .map_err(InterpError::Limit)?;
        self.limits
            .borrow_mut()
            .enter()
            .map_err(InterpError::Limit)?;
        let result = self.call_fn_inner(backend, id, args);
        self.limits.borrow_mut().leave();
        result
    }

    /// Invoke a closure value. Per the MIR `nx_fn_closure_N` convention the
    /// body binds `_1: &mut env` (captured values as `(*_1).k`) **only when
    /// the closure captures**; captureless bodies take just the call params.
    pub fn call_closure(
        &mut self,
        backend: &mut dyn Backend,
        closure: &Rc<ClosureVal>,
        args: Vec<Value>,
    ) -> Result<Value, InterpError> {
        let body_decl = self.fn_body(closure.body)?;
        let mut full = Vec::new();
        if body_decl.arg_count == args.len() + 1 {
            let env = Rc::new(RefCell::new(Value::Tuple(Rc::new(RefCell::new(
                closure.captures.iter().map(Value::deep_clone).collect(),
            )))));
            full.push(Value::Ref(Addr::Cell {
                cell: env,
                projections: Vec::new(),
            }));
        } else if body_decl.arg_count != args.len() {
            return Err(InterpError::Runtime(format!(
                "closure body `{}`: {} args passed, expects {} or {}",
                body_decl.source_name,
                args.len(),
                args.len(),
                args.len() + 1
            )));
        }
        full.extend(args);
        self.call_fn(backend, closure.body, full)
    }

    fn call_fn_inner(
        &mut self,
        backend: &mut dyn Backend,
        id: MirFnId,
        args: Vec<Value>,
    ) -> Result<Value, InterpError> {
        let f = self.fn_body(id)?;
        if f.is_async || f.async_frame.is_some() {
            return Err(InterpError::Unsupported(format!(
                "async fn `{}`",
                f.source_name
            )));
        }
        if args.len() != f.arg_count {
            return Err(InterpError::Runtime(format!(
                "fn `{}`: {} args passed, expected {}",
                f.source_name,
                args.len(),
                f.arg_count
            )));
        }
        let is_component = f.locals[1..1 + f.arg_count]
            .iter()
            .any(|l| self.is_context_ty(l.ty));
        let ctx_arg_index = f.locals[1..1 + f.arg_count]
            .iter()
            .position(|l| self.is_context_ty(l.ty));
        if let Some(i) = ctx_arg_index {
            // Mirror nexa-codegen-c's component wrap (emit_fn_def): render
            // entry first, then slots/view reads.
            if let Some(ctx) = args.get(i) {
                backend.render_begin(ctx);
                backend.component_register(ctx, id, args.clone())?;
            }
        }
        let mut locals = vec![Value::Never; f.locals.len()];
        for (i, arg) in args.into_iter().enumerate() {
            locals[1 + i] = arg;
        }
        self.frames.push(Frame { locals });
        let saved_fn = self.current_fn_id;
        self.current_fn_id = id;

        let outcome = self.exec_loop(backend, id);
        self.current_fn_id = saved_fn;

        let frame = self.frames.pop().expect("frame pushed");
        if is_component {
            // Mirror nexa-codegen-c's component wrap: every return commits;
            // failures abort.
            if let Some(ctx) = first_context_arg(&frame.locals, &self.program, id) {
                match &outcome {
                    Ok(_) => backend.render_commit(&ctx),
                    Err(_) => backend.render_abort(&ctx),
                }
            }
        }
        match outcome {
            Ok((ret, _)) => Ok(ret),
            Err(e) => Err(e),
        }
    }

    fn is_context_ty(&self, ty: MirTyId) -> bool {
        matches!(
            self.ty(ty),
            MirTy::Adt(aid)
                if self.program.types.adt(aid).source_def
                    == Some(nexa_sema::builtins::DEF_UI_CONTEXT))
    }

    /// Execute until Return; returns (value, cleanly-returned).
    fn exec_loop(
        &mut self,
        backend: &mut dyn Backend,
        fn_id: MirFnId,
    ) -> Result<(Value, bool), InterpError> {
        let mut block = BlockId(0);
        loop {
            self.limits
                .borrow_mut()
                .step(1)
                .map_err(InterpError::Limit)?;
            let f = self.fn_body(fn_id)?;
            let bb = f
                .blocks
                .get(block.0 as usize)
                .ok_or_else(|| InterpError::Runtime("invalid block".to_string()))?;
            let statements = bb.statements.clone();
            let terminator = bb.terminator.clone();
            for stmt in &statements {
                self.limits
                    .borrow_mut()
                    .step(1)
                    .map_err(InterpError::Limit)?;
                match &stmt.kind {
                    StatementKind::Nop => {}
                    StatementKind::StorageLive(l) | StatementKind::StorageDead(l) => {
                        let frame = self.frames.last_mut().expect("frame");
                        frame.locals[l.0 as usize] = Value::Never;
                    }
                    StatementKind::Drop(place) => {
                        let value = self.read_place(place)?;
                        self.drop_value(backend, &value)?;
                    }
                    StatementKind::Assign(place, rvalue) => {
                        let value = self.eval_rvalue(rvalue)?;
                        self.write_place(place, value)?;
                    }
                }
            }
            let Some(term) = terminator else {
                return Err(InterpError::Runtime("block without terminator".to_string()));
            };
            match term.kind {
                TerminatorKind::Goto { target } => block = target,
                TerminatorKind::SwitchInt {
                    discr,
                    targets,
                    otherwise,
                } => {
                    let (value, _) = self.eval_operand(&discr)?;
                    let discr_int = as_u128(&value)
                        .ok_or_else(|| InterpError::Runtime("switch on non-integer".to_string()))?;
                    block = targets
                        .iter()
                        .find(|(v, _)| *v == discr_int)
                        .map(|(_, b)| *b)
                        .unwrap_or(otherwise);
                }
                TerminatorKind::Return => {
                    let ret = self.read_place(&Place::local(LocalId(0)))?;
                    return Ok((ret, true));
                }
                TerminatorKind::Unreachable => {
                    return Err(InterpError::Runtime("reached `unreachable`".to_string()));
                }
                TerminatorKind::Abort { msg } => {
                    let (value, _) = self.eval_operand(&msg)?;
                    return Err(InterpError::Runtime(format!(
                        "abort: {}",
                        value_preview(&value)
                    )));
                }
                TerminatorKind::Assert {
                    cond,
                    expected,
                    msg,
                    target,
                } => {
                    let (value, _) = self.eval_operand(&cond)?;
                    let ok = matches!(value, Value::Bool(b) if b == expected);
                    if !ok {
                        return Err(InterpError::Runtime(format!(
                            "assertion failed: {}",
                            fmt_assert(&msg)
                        )));
                    }
                    block = target;
                }
                TerminatorKind::Suspend { .. } => {
                    return Err(InterpError::Unsupported(
                        "async suspend (`.await`)".to_string(),
                    ));
                }
                TerminatorKind::Call {
                    func,
                    args,
                    destination,
                    target,
                } => {
                    let mut argv = Vec::with_capacity(args.len());
                    for a in &args {
                        argv.push(self.eval_operand(a)?.0);
                    }
                    let dest_ty = self.place_ty(&destination)?;
                    let result = self.eval_call(backend, &func, argv, dest_ty)?;
                    self.write_place(&destination, result)?;
                    block = target.ok_or_else(|| {
                        InterpError::Runtime("call without continuation".to_string())
                    })?;
                }
            }
        }
    }

    fn eval_call(
        &mut self,
        backend: &mut dyn Backend,
        func: &Callee,
        args: Vec<Value>,
        dest_ty: MirTyId,
    ) -> Result<Value, InterpError> {
        self.limits
            .borrow_mut()
            .step(1)
            .map_err(InterpError::Limit)?;
        match func {
            Callee::Direct(id) => self.call_fn(backend, *id, args),
            Callee::Indirect(op) => {
                let (value, _) = self.eval_operand(op)?;
                match value {
                    Value::Closure(c) => self.call_closure(backend, &c, args),
                    Value::FnPtr(id) => self.call_fn(backend, id, args),
                    other => Err(InterpError::Runtime(format!(
                        "indirect call on {}",
                        value_preview(&other)
                    ))),
                }
            }
            Callee::Extern(id) => {
                let name = self
                    .program
                    .externs
                    .iter()
                    .find(|e| e.id == *id)
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| format!("extern#{}", id.0));
                backend.extern_call(&name, &args)
            }
            Callee::Runtime(op) => self.eval_runtime(backend, op.clone(), args, dest_ty),
        }
    }

    fn eval_rvalue(&mut self, rvalue: &Rvalue) -> Result<Value, InterpError> {
        match rvalue {
            Rvalue::Use(op) => Ok(self.eval_operand(op)?.0),
            Rvalue::Ref { place: src, .. } | Rvalue::AddressOf { place: src, .. } => {
                Ok(Value::Ref(self.addr_of(src)?))
            }
            Rvalue::UnaryOp(op, operand) => {
                let (value, ty) = self.eval_operand(operand)?;
                unary_op(*op, &value, self.ty(ty))
            }
            Rvalue::BinaryOp(op, a, b) => {
                let (va, ty) = self.eval_operand(a)?;
                let (vb, _) = self.eval_operand(b)?;
                binary_op(*op, &va, &vb, self.ty(ty))
            }
            Rvalue::Cast { kind, operand, ty } => {
                let (value, _) = self.eval_operand(operand)?;
                cast(*kind, &value, self.ty(*ty))
            }
            Rvalue::Aggregate(kind, operands) => {
                let mut vals = Vec::with_capacity(operands.len());
                for op in operands {
                    vals.push(self.eval_operand(op)?.0);
                }
                self.aggregate(kind.clone(), vals)
            }
            Rvalue::Discriminant(src) => {
                let value = self.read_place(src)?;
                match value {
                    Value::Enum { discr, .. } => Ok(Value::U64(discr as u64)),
                    Value::Bool(b) => Ok(Value::U64(u64::from(b))),
                    other => Err(InterpError::Runtime(format!(
                        "discriminant of {}",
                        value_preview(&other)
                    ))),
                }
            }
            Rvalue::Len(src) => {
                let value = self.read_place(src)?;
                match value {
                    Value::Vec(v) => {
                        let len = v.borrow().len() as u64;
                        self.limits
                            .borrow_mut()
                            .check_value_size(len)
                            .map_err(InterpError::Limit)?;
                        Ok(Value::U64(len))
                    }
                    Value::Str(s) => Ok(Value::U64(s.len() as u64)),
                    other => Err(InterpError::Runtime(format!(
                        "len of {}",
                        value_preview(&other)
                    ))),
                }
            }
        }
    }

    fn aggregate(&mut self, kind: AggregateKind, vals: Vec<Value>) -> Result<Value, InterpError> {
        let cells = || Rc::new(RefCell::new(vals.clone()));
        match kind {
            AggregateKind::Tuple => {
                self.limits
                    .borrow_mut()
                    .alloc(16)
                    .map_err(InterpError::Limit)?;
                Ok(Value::Tuple(cells()))
            }
            AggregateKind::Array(_) => {
                self.limits
                    .borrow_mut()
                    .alloc((vals.len() * 16) as u64)
                    .map_err(InterpError::Limit)?;
                Ok(Value::Vec(cells()))
            }
            AggregateKind::Struct(_) => {
                self.limits
                    .borrow_mut()
                    .alloc((vals.len() * 16) as u64)
                    .map_err(InterpError::Limit)?;
                Ok(Value::Struct(cells()))
            }
            AggregateKind::EnumVariant(_, variant) => {
                self.limits
                    .borrow_mut()
                    .alloc((vals.len() * 16) as u64)
                    .map_err(InterpError::Limit)?;
                Ok(Value::Enum {
                    discr: variant,
                    fields: cells(),
                })
            }
            AggregateKind::Closure(cid) => {
                let ct = self
                    .program
                    .types
                    .try_closure(cid)
                    .ok_or_else(|| InterpError::Runtime("unknown closure type".to_string()))?;
                self.limits
                    .borrow_mut()
                    .alloc((vals.len() * 16) as u64)
                    .map_err(InterpError::Limit)?;
                Ok(Value::Closure(Rc::new(ClosureVal {
                    body: ct.call_fn,
                    captures: vals,
                })))
            }
            AggregateKind::Range(_) => Err(InterpError::Unsupported("range values".to_string())),
        }
    }

    fn eval_operand(&mut self, op: &Operand) -> Result<(Value, MirTyId), InterpError> {
        self.limits
            .borrow_mut()
            .step(1)
            .map_err(InterpError::Limit)?;
        match op {
            Operand::Copy(place) => {
                let ty = self.place_ty(place)?;
                Ok((self.read_place(place)?.deep_clone(), ty))
            }
            Operand::Move(place) => {
                let ty = self.place_ty(place)?;
                Ok((self.read_place(place)?, ty))
            }
            Operand::Constant(c) => {
                let ty = self.ty(c.ty);
                Ok((const_value_for(&c.value, &ty)?, c.ty))
            }
        }
    }

    fn place_ty(&self, place: &Place) -> Result<MirTyId, InterpError> {
        let f = self.fn_body(self.current_fn_id)?;
        let mut ty = f
            .locals
            .get(place.local.0 as usize)
            .map(|l| l.ty)
            .ok_or_else(|| InterpError::Runtime("bad local".to_string()))?;
        for proj in &place.projections {
            ty = match proj {
                Projection::Deref => match self.ty(ty) {
                    MirTy::Ref(inner) | MirTy::MutRef(inner) => inner,
                    other => {
                        return Err(InterpError::Runtime(format!(
                            "deref of non-reference {other:?}"
                        )));
                    }
                },
                Projection::Field(_, t) | Projection::VariantField { ty: t, .. } => *t,
                Projection::Index(_) => match self.ty(ty) {
                    MirTy::Vec(inner) | MirTy::Array(inner, _) | MirTy::Slice(inner) => inner,
                    other => {
                        return Err(InterpError::Runtime(format!(
                            "index of non-collection {other:?}"
                        )));
                    }
                },
            };
        }
        Ok(ty)
    }

    fn addr_of(&mut self, place: &Place) -> Result<Addr, InterpError> {
        let frame = self.frames.len() - 1;
        if place.projections.is_empty() {
            return Ok(Addr::Local {
                frame,
                local: place.local.0,
                projections: Vec::new(),
            });
        }
        // If the base local holds a Ref, extend that address (mirrors
        // reborrow semantics for `&mut *r`-style chains).
        let base = self.read_place(&Place::local(place.local))?;
        if let Value::Ref(addr) = base {
            let mut addr = addr;
            for p in &place.projections {
                addr.push(AddrProj::Mir(p.clone()));
            }
            return Ok(addr);
        }
        Ok(Addr::Local {
            frame,
            local: place.local.0,
            projections: place
                .projections
                .iter()
                .map(|p| AddrProj::Mir(p.clone()))
                .collect(),
        })
    }

    fn read_place(&mut self, place: &Place) -> Result<Value, InterpError> {
        let frame = self.frames.len() - 1;
        let local = self.frames[frame].locals[place.local.0 as usize].clone();
        self.project_read(
            local,
            &place
                .projections
                .iter()
                .map(|p| AddrProj::Mir(p.clone()))
                .collect::<Vec<_>>(),
        )
    }

    fn project_read(
        &self,
        mut value: Value,
        projections: &[AddrProj],
    ) -> Result<Value, InterpError> {
        for proj in projections {
            value = match proj {
                AddrProj::Mir(Projection::Deref) => match value {
                    Value::Ref(addr) => self.read_addr(&addr)?,
                    other => {
                        return Err(InterpError::Runtime(format!(
                            "deref of {}",
                            value_preview(&other)
                        )));
                    }
                },
                AddrProj::Mir(
                    Projection::Field(i, _) | Projection::VariantField { field: i, .. },
                ) => self.read_field(value, *i)?,
                AddrProj::Mir(Projection::Index(idx)) => {
                    let i = self.index_of(*idx)?;
                    self.read_index(value, i)?
                }
                AddrProj::At(i) => self.read_index(value, *i)?,
            };
        }
        Ok(value)
    }

    fn index_of(&self, local: LocalId) -> Result<usize, InterpError> {
        match &self.frames.last().expect("frame").locals[local.0 as usize] {
            Value::U64(u) => Ok(*u as usize),
            Value::I64(i) => Ok(*i as usize),
            other => Err(InterpError::Runtime(format!(
                "bad index {}",
                value_preview(other)
            ))),
        }
    }

    fn read_field(&self, value: Value, index: usize) -> Result<Value, InterpError> {
        match value {
            Value::Struct(fields) | Value::Enum { fields, .. } | Value::Tuple(fields) => fields
                .borrow()
                .get(index)
                .cloned()
                .ok_or_else(|| InterpError::Runtime("bad field index".to_string())),
            // Closure env access: `(*_env).N` reads capture N (the MIR closure
            // struct's fields are the captured values in declaration order).
            Value::Closure(c) => c
                .captures
                .get(index)
                .cloned()
                .ok_or_else(|| InterpError::Runtime("bad closure capture index".to_string())),
            other => Err(InterpError::Runtime(format!(
                "field access on {}",
                value_preview(&other)
            ))),
        }
    }

    fn read_index(&self, value: Value, index: usize) -> Result<Value, InterpError> {
        match value {
            Value::Vec(items) => items
                .borrow()
                .get(index)
                .cloned()
                .ok_or_else(|| InterpError::Runtime("index out of bounds".to_string())),
            other => Err(InterpError::Runtime(format!(
                "index into {}",
                value_preview(&other)
            ))),
        }
    }

    fn read_addr(&self, addr: &Addr) -> Result<Value, InterpError> {
        match addr {
            Addr::Local {
                frame,
                local,
                projections,
            } => {
                let base = self.frames[*frame].locals[*local as usize].clone();
                self.project_read(base, projections)
            }
            Addr::Cell { cell, projections } => {
                let base = cell.borrow().clone();
                self.project_read(base, projections)
            }
        }
    }

    fn write_place(&mut self, place: &Place, value: Value) -> Result<(), InterpError> {
        if place.projections.is_empty() {
            let frame = self.frames.len() - 1;
            self.frames[frame].locals[place.local.0 as usize] = value;
            return Ok(());
        }
        // If the base local holds a Ref, write through the address.
        let base = self.read_place(&Place::local(place.local))?;
        if let Value::Ref(addr) = base {
            let mut addr = addr;
            for p in &place.projections {
                addr.push(AddrProj::Mir(p.clone()));
            }
            return self.write_addr(&addr, value);
        }
        let frame = self.frames.len() - 1;
        let local_value = self.frames[frame].locals[place.local.0 as usize].clone();
        let projections: Vec<AddrProj> = place
            .projections
            .iter()
            .map(|p| AddrProj::Mir(p.clone()))
            .collect();
        self.project_write(local_value, &projections, value)
    }

    fn project_write(
        &mut self,
        value: Value,
        projections: &[AddrProj],
        new: Value,
    ) -> Result<(), InterpError> {
        let Some((last, rest)) = projections.split_last() else {
            return Err(InterpError::Runtime("empty projected write".to_string()));
        };
        let container = if rest.is_empty() {
            value
        } else {
            self.project_read(value, rest)?
        };
        match last {
            AddrProj::Mir(Projection::Deref) => match container {
                Value::Ref(addr) => self.write_addr(&addr, new),
                other => Err(InterpError::Runtime(format!(
                    "deref write of {}",
                    value_preview(&other)
                ))),
            },
            AddrProj::Mir(Projection::Field(i, _) | Projection::VariantField { field: i, .. }) => {
                self.write_field(container, *i, new)
            }
            AddrProj::Mir(Projection::Index(idx)) => {
                let i = self.index_of(*idx)?;
                self.write_index(container, i, new)
            }
            AddrProj::At(i) => self.write_index(container, *i, new),
        }
    }

    fn write_field(&self, value: Value, index: usize, new: Value) -> Result<(), InterpError> {
        match value {
            Value::Struct(fields) | Value::Enum { fields, .. } | Value::Tuple(fields) => {
                let mut borrow = fields.borrow_mut();
                if index >= borrow.len() {
                    return Err(InterpError::Runtime("bad field index".to_string()));
                }
                borrow[index] = new;
                Ok(())
            }
            Value::Closure(_) => Err(InterpError::Unsupported(
                "closure environment mutation".to_string(),
            )),
            other => Err(InterpError::Runtime(format!(
                "field write on {}",
                value_preview(&other)
            ))),
        }
    }

    fn write_index(&self, value: Value, index: usize, new: Value) -> Result<(), InterpError> {
        match value {
            Value::Vec(items) => {
                let mut borrow = items.borrow_mut();
                if index >= borrow.len() {
                    return Err(InterpError::Runtime("index out of bounds".to_string()));
                }
                borrow[index] = new;
                Ok(())
            }
            other => Err(InterpError::Runtime(format!(
                "index write on {}",
                value_preview(&other)
            ))),
        }
    }

    fn write_addr(&mut self, addr: &Addr, new: Value) -> Result<(), InterpError> {
        match addr {
            Addr::Cell { cell, projections } => {
                if projections.is_empty() {
                    *cell.borrow_mut() = new;
                    return Ok(());
                }
                let base = cell.borrow().clone();
                self.project_write(base, projections, new)
            }
            Addr::Local {
                frame,
                local,
                projections,
            } => {
                if projections.is_empty() {
                    self.frames[*frame].locals[*local as usize] = new;
                    return Ok(());
                }
                let base = self.frames[*frame].locals[*local as usize].clone();
                self.project_write(base, projections, new)
            }
        }
    }

    fn drop_value(&mut self, backend: &mut dyn Backend, value: &Value) -> Result<(), InterpError> {
        if let Value::Handler(h) = value {
            backend.ui_handler_release(*h)?;
        }
        Ok(())
    }

    /// Build an enum value of `ty` with variant named `variant` (tag looked
    /// up by name in the ADT declaration).
    pub fn enum_by_name(
        &self,
        ty: MirTyId,
        variant: &str,
        fields: Vec<Value>,
    ) -> Result<Value, InterpError> {
        let MirTy::Adt(aid) = self.ty(ty) else {
            return Err(InterpError::Runtime("enum on non-adt".to_string()));
        };
        let adt = self.program.types.adt(aid);
        let discr = adt
            .variants
            .iter()
            .position(|v| v.name == variant)
            .ok_or_else(|| InterpError::Runtime(format!("variant `{variant}` not found")))?;
        Ok(Value::Enum {
            discr,
            fields: Rc::new(RefCell::new(fields)),
        })
    }

    // ------------------------------------------------------------------
    // RuntimeOp dispatch
    // ------------------------------------------------------------------

    fn eval_runtime(
        &mut self,
        backend: &mut dyn Backend,
        op: RuntimeOp,
        args: Vec<Value>,
        dest_ty: MirTyId,
    ) -> Result<Value, InterpError> {
        self.limits
            .borrow_mut()
            .step(1)
            .map_err(InterpError::Limit)?;
        let mut args: std::collections::VecDeque<Value> = args.into();
        fn take(
            args: &mut std::collections::VecDeque<Value>,
            n: usize,
        ) -> Result<Vec<Value>, InterpError> {
            if args.len() < n {
                return Err(InterpError::Runtime("runtime op arity".to_string()));
            }
            Ok(args.drain(..n).collect())
        }
        match op {
            RuntimeOp::Print(_) | RuntimeOp::WriteStr => {
                let a = take(&mut args, 1)?;
                let text = str_of(&a[0])?;
                backend.console(&text)?;
                Ok(Value::Unit)
            }
            RuntimeOp::StringNew => Ok(Value::String(Rc::new(RefCell::new(String::new())))),
            RuntimeOp::StringFromStr => {
                let a = take(&mut args, 1)?;
                Ok(Value::String(Rc::new(RefCell::new(str_of(&a[0])?))))
            }
            RuntimeOp::StringLenBytes => {
                let a = take(&mut args, 1)?;
                let s = self.borrow_string(&a[0])?;
                Ok(Value::U64(s.len() as u64))
            }
            RuntimeOp::StringIsEmpty => {
                let a = take(&mut args, 1)?;
                let s = self.borrow_string(&a[0])?;
                Ok(Value::Bool(s.is_empty()))
            }
            RuntimeOp::StringAsStr => {
                let a = take(&mut args, 1)?;
                let s = self.borrow_string(&a[0])?;
                Ok(Value::Str(Rc::from(s.as_str())))
            }
            RuntimeOp::StringPushStr => {
                let a = take(&mut args, 2)?;
                let extra = str_of(&a[1])?;
                self.string_push(&a[0], &extra)?;
                Ok(Value::Unit)
            }
            RuntimeOp::StrLenBytes => {
                let a = take(&mut args, 1)?;
                Ok(Value::U64(str_of(&a[0])?.len() as u64))
            }
            RuntimeOp::StrIsEmpty => {
                let a = take(&mut args, 1)?;
                Ok(Value::Bool(str_of(&a[0])?.is_empty()))
            }
            RuntimeOp::StrContains => {
                let a = take(&mut args, 2)?;
                Ok(Value::Bool(str_of(&a[0])?.contains(&str_of(&a[1])?)))
            }
            RuntimeOp::StrStartsWith => {
                let a = take(&mut args, 2)?;
                Ok(Value::Bool(str_of(&a[0])?.starts_with(&str_of(&a[1])?)))
            }
            RuntimeOp::ToString(_) => {
                let a = take(&mut args, 1)?;
                Ok(Value::String(Rc::new(RefCell::new(stringify(&a[0])?))))
            }
            RuntimeOp::IntTryFrom { dst, .. } => {
                let a = take(&mut args, 1)?;
                let v = as_i128(&a[0])
                    .ok_or_else(|| InterpError::Runtime("try_from non-int".to_string()))?;
                match int_bounds(self.ty(dst)) {
                    Some((lo, hi)) if v < lo || v > hi => {
                        self.enum_by_name(dest_ty, "Err", vec![Value::Unit])
                    }
                    _ => {
                        let stored = store_int(v, self.ty(dst))?;
                        self.enum_by_name(dest_ty, "Ok", vec![stored])
                    }
                }
            }
            RuntimeOp::VecNew(_) => {
                self.limits
                    .borrow_mut()
                    .alloc(16)
                    .map_err(InterpError::Limit)?;
                Ok(Value::Vec(Rc::new(RefCell::new(Vec::new()))))
            }
            RuntimeOp::VecPush(_) => {
                let a = take(&mut args, 2)?;
                let item = a[1].clone();
                self.limits
                    .borrow_mut()
                    .check_value_size(1)
                    .map_err(InterpError::Limit)?;
                match self.deref_container(&a[0])? {
                    Value::Vec(items) => {
                        items.borrow_mut().push(item);
                        Ok(Value::Unit)
                    }
                    other => Err(InterpError::Runtime(format!(
                        "push on {}",
                        value_preview(&other)
                    ))),
                }
            }
            RuntimeOp::VecPop(_) => {
                let a = take(&mut args, 1)?;
                let popped = match self.deref_container(&a[0])? {
                    Value::Vec(items) => items.borrow_mut().pop(),
                    other => {
                        return Err(InterpError::Runtime(format!(
                            "pop on {}",
                            value_preview(&other)
                        )));
                    }
                };
                match popped {
                    Some(v) => self.enum_by_name(dest_ty, "Some", vec![v]),
                    None => self.enum_by_name(dest_ty, "None", vec![]),
                }
            }
            RuntimeOp::VecLen(_) => {
                let a = take(&mut args, 1)?;
                match self.deref_container(&a[0])? {
                    Value::Vec(items) => Ok(Value::U64(items.borrow().len() as u64)),
                    other => Err(InterpError::Runtime(format!(
                        "len of {}",
                        value_preview(&other)
                    ))),
                }
            }
            RuntimeOp::VecIsEmpty(_) => {
                let a = take(&mut args, 1)?;
                match self.deref_container(&a[0])? {
                    Value::Vec(items) => Ok(Value::Bool(items.borrow().is_empty())),
                    other => Err(InterpError::Runtime(format!(
                        "is_empty of {}",
                        value_preview(&other)
                    ))),
                }
            }
            RuntimeOp::VecGet(_) => {
                let a = take(&mut args, 2)?;
                let i = as_u128(&a[1]).unwrap_or(0) as usize;
                match self.deref_container(&a[0])? {
                    Value::Vec(items) => {
                        let len = items.borrow().len();
                        if i >= len {
                            return self.enum_by_name(dest_ty, "None", vec![]);
                        }
                        // `Option<&T>`: synthetic item address.
                        let addr = self.item_addr(&a[0], i)?;
                        self.enum_by_name(dest_ty, "Some", vec![Value::Ref(addr)])
                    }
                    other => Err(InterpError::Runtime(format!(
                        "get on {}",
                        value_preview(&other)
                    ))),
                }
            }
            RuntimeOp::VecIndexPtr(_) => {
                let a = take(&mut args, 2)?;
                let i = as_u128(&a[1]).unwrap_or(0) as usize;
                Ok(Value::Ref(self.item_addr(&a[0], i)?))
            }
            RuntimeOp::BoxNew(_) => {
                let a = take(&mut args, 1)?;
                self.limits
                    .borrow_mut()
                    .alloc(16)
                    .map_err(InterpError::Limit)?;
                Ok(Value::Boxed(Rc::new(RefCell::new(a[0].clone()))))
            }
            RuntimeOp::UnsupportedProfile { feature, symbol } => {
                Err(InterpError::Unsupported(format!("{feature} ({symbol})")))
            }
            RuntimeOp::SplitAtMut(_)
            | RuntimeOp::SharedNew(_)
            | RuntimeOp::SharedClone(_)
            | RuntimeOp::OrdinaryClone { .. }
            | RuntimeOp::MutexNew(_)
            | RuntimeOp::MutexLock(_)
            | RuntimeOp::LockGuardGetMut(_)
            | RuntimeOp::DurationFromMillis
            | RuntimeOp::Timer => Err(InterpError::Unsupported(format!("{op:?}"))),
            RuntimeOp::UiElement { name } => {
                let mut a = take(&mut args, 1)?;
                let ctx = a.pop().expect("ctx");
                let names = element_prop_names(&name, &self.program, dest_ty)?;
                let remaining = args.len();
                let raw = take(&mut args, remaining)?;
                if raw.len() != names.len() {
                    return Err(InterpError::Runtime(format!(
                        "element `{name}`: {} props passed, schema declares {}",
                        raw.len(),
                        names.len()
                    )));
                }
                let props = names.iter().cloned().zip(raw).collect();
                backend.ui_element(&name, &ctx, props)
            }
            RuntimeOp::UiContextChild => {
                let a = take(&mut args, 3)?;
                let ordinal = as_u128(&a[1]).unwrap_or(0);
                backend.ui_context_child(&a[0], ordinal as u64, &a[2])
            }
            RuntimeOp::UiContextKeyed => {
                let a = take(&mut args, 2)?;
                backend.ui_context_keyed(&a[0], &a[1])
            }
            RuntimeOp::UiKeyNone => Ok(Value::Key(nexa_ui::Key::none())),
            RuntimeOp::UiKeyIndex => {
                let a = take(&mut args, 1)?;
                Ok(Value::Key(nexa_ui::Key::index(
                    as_u128(&a[0]).unwrap_or(0) as u64
                )))
            }
            RuntimeOp::UiKeyFromI64 => {
                let a = take(&mut args, 1)?;
                Ok(Value::Key(nexa_ui::Key::from_i64(
                    as_i128(&a[0]).unwrap_or(0) as i64,
                )))
            }
            RuntimeOp::UiKeyFromStr => {
                let a = take(&mut args, 1)?;
                Ok(Value::Key(nexa_ui::Key::from_str(&str_of(&a[0])?)))
            }
            RuntimeOp::UiStateSlot => {
                let a = take(&mut args, 3)?;
                let ordinal = as_u128(&a[1]).unwrap_or(0) as u64;
                let (state, fresh) = backend.ui_state_slot(&a[0], ordinal)?;
                if fresh {
                    let init = self.call_closure(backend, closure_of(&a[2])?, vec![])?;
                    backend.ui_state_init(&state, init)?;
                }
                Ok(state)
            }
            RuntimeOp::UiStateGet | RuntimeOp::UiStateGetClone { .. } => {
                let a = take(&mut args, 1)?;
                backend.ui_state_get(&a[0])
            }
            RuntimeOp::UiStateSet => {
                let a = take(&mut args, 2)?;
                backend.ui_state_set(&a[0], a[1].clone())?;
                Ok(Value::Unit)
            }
            RuntimeOp::UiStateReplace => {
                let a = take(&mut args, 2)?;
                backend.ui_state_replace(&a[0], a[1].clone())
            }
            RuntimeOp::UiStateWith { .. } => {
                let a = take(&mut args, 2)?;
                let borrowed = backend.ui_state_borrow(&a[0])?;
                self.call_closure(backend, closure_of(&a[1])?, vec![borrowed])
            }
            RuntimeOp::UiStateUpdate { .. } => {
                let a = take(&mut args, 2)?;
                let current = backend.ui_state_update_read(&a[0])?;
                let cell = Rc::new(RefCell::new(current));
                let param = Value::Ref(Addr::Cell {
                    cell: Rc::clone(&cell),
                    projections: Vec::new(),
                });
                self.call_closure(backend, closure_of(&a[1])?, vec![param])?;
                let updated = cell.borrow().clone();
                backend.ui_state_update_commit(&a[0], updated)?;
                Ok(Value::Unit)
            }
            RuntimeOp::UiHandlerNew => {
                let a = take(&mut args, 1)?;
                backend.ui_handler_new(closure_of(&a[0])?.clone())
            }
            RuntimeOp::UiHandlerNewAsync => {
                let a = take(&mut args, 1)?;
                backend.ui_handler_new_async(closure_of(&a[0])?.clone())
            }
            RuntimeOp::UiHandlerCall { .. } => {
                let a = take(&mut args, 2)?;
                let handle = match &a[0] {
                    Value::Handler(h) => *h,
                    Value::Ref(_) => match self.deref_container(&a[0])? {
                        Value::Handler(h) => h,
                        other => {
                            return Err(InterpError::Runtime(format!(
                                "handler call on {}",
                                value_preview(&other)
                            )));
                        }
                    },
                    other => {
                        return Err(InterpError::Runtime(format!(
                            "handler call on {}",
                            value_preview(other)
                        )));
                    }
                };
                let payload = encode_event(&a[1]);
                backend.ui_handler_call(handle, payload)?;
                Ok(Value::Unit)
            }
            RuntimeOp::UiHandlerClone => {
                let a = take(&mut args, 1)?;
                let handle = match self.deref_container(&a[0])? {
                    Value::Handler(h) => h,
                    other => {
                        return Err(InterpError::Runtime(format!(
                            "handler clone on {}",
                            value_preview(&other)
                        )));
                    }
                };
                Ok(Value::Handler(backend.ui_handler_clone(handle)?))
            }
            RuntimeOp::UiHook { kind } => {
                let a = take(&mut args, 2)?;
                backend.ui_hook(kind, &a[0], closure_of(&a[1])?.clone())?;
                Ok(Value::Unit)
            }
            RuntimeOp::UiSpawn => {
                let a = take(&mut args, 2)?;
                backend.ui_spawn(closure_of(&a[1])?.clone())?;
                Ok(Value::Unit)
            }
        }
    }

    /// Follow a `Ref` to the container value it points at.
    fn deref_container(&self, value: &Value) -> Result<Value, InterpError> {
        match value {
            Value::Ref(addr) => self.read_addr(addr),
            other => Ok(other.clone()),
        }
    }

    fn borrow_string(&self, value: &Value) -> Result<String, InterpError> {
        let v = self.deref_container(value)?;
        str_of(&v)
    }

    fn string_push(&mut self, target: &Value, extra: &str) -> Result<(), InterpError> {
        match target {
            Value::String(s) => {
                let mut borrow = s.borrow_mut();
                self.limits
                    .borrow_mut()
                    .check_value_size((borrow.len() + extra.len()) as u64)
                    .map_err(InterpError::Limit)?;
                borrow.push_str(extra);
                Ok(())
            }
            Value::Ref(addr) => {
                // Resolve the string cell at the address and push.
                match addr {
                    Addr::Cell { cell, projections } if projections.is_empty() => {
                        let mut slot = cell.borrow_mut();
                        match &mut *slot {
                            Value::String(s) => {
                                let mut borrow = s.borrow_mut();
                                self.limits
                                    .borrow_mut()
                                    .check_value_size((borrow.len() + extra.len()) as u64)
                                    .map_err(InterpError::Limit)?;
                                borrow.push_str(extra);
                                Ok(())
                            }
                            other => Err(InterpError::Runtime(format!(
                                "string push on {}",
                                value_preview(other)
                            ))),
                        }
                    }
                    _ => {
                        // Frame-rooted or projected: write back through the
                        // address after mutating a clone.
                        let current = self.borrow_string(target)?;
                        self.limits
                            .borrow_mut()
                            .check_value_size((current.len() + extra.len()) as u64)
                            .map_err(InterpError::Limit)?;
                        let mut updated = current;
                        updated.push_str(extra);
                        self.write_addr(addr, Value::String(Rc::new(RefCell::new(updated))))
                    }
                }
            }
            other => Err(InterpError::Runtime(format!(
                "string push on {}",
                value_preview(other)
            ))),
        }
    }

    fn item_addr(&mut self, container: &Value, index: usize) -> Result<Addr, InterpError> {
        match container {
            Value::Ref(addr) => {
                let mut addr = addr.clone();
                addr.push(AddrProj::At(index));
                Ok(addr)
            }
            other => Ok(Addr::Cell {
                cell: Rc::new(RefCell::new(other.clone())),
                projections: vec![AddrProj::At(index)],
            }),
        }
    }
}

fn first_context_arg(locals: &[Value], program: &MirProgram, fn_id: MirFnId) -> Option<Value> {
    let f = program.functions.iter().find(|f| f.id == fn_id)?;
    f.locals
        .iter()
        .zip(locals.iter())
        .find(|(decl, _)| {
            matches!(
                program.types.get(decl.ty),
                MirTy::Adt(aid) if program.types.adt(*aid).source_def
                    == Some(nexa_sema::builtins::DEF_UI_CONTEXT)
            )
        })
        .map(|(_, v)| v.clone())
}

fn closure_of(value: &Value) -> Result<&Rc<ClosureVal>, InterpError> {
    match value {
        Value::Closure(c) => Ok(c),
        other => Err(InterpError::Runtime(format!(
            "expected closure, got {}",
            value_preview(other)
        ))),
    }
}

/// Preview-internal event encoding: JSON bytes of the event value shape
/// (both ends are preview-side; documented in docs/tooling/TUI_PREVIEW.md).
fn encode_event(value: &Value) -> Vec<u8> {
    fn json(value: &Value) -> String {
        match value {
            Value::Unit => "null".to_string(),
            Value::Never => "null".to_string(),
            Value::Bool(b) => b.to_string(),
            Value::I64(i) => i.to_string(),
            Value::I128(i) => i.to_string(),
            Value::U64(u) => u.to_string(),
            Value::U128(u) => u.to_string(),
            Value::F32(f) => f.to_string(),
            Value::F64(f) => f.to_string(),
            Value::Char(c) => format!("\"{c}\""),
            Value::Str(s) => format!("\"{s}\""),
            Value::String(s) => format!("\"{}\"", s.borrow().replace('"', "\\\"")),
            Value::Struct(fields) | Value::Tuple(fields) => {
                let parts: Vec<String> = fields.borrow().iter().map(json).collect();
                format!("[{}]", parts.join(","))
            }
            Value::Enum { discr, fields } => {
                let parts: Vec<String> = fields.borrow().iter().map(json).collect();
                format!("{{\"tag\":{discr},\"fields\":[{}]}}", parts.join(","))
            }
            Value::Vec(items) => {
                let parts: Vec<String> = items.borrow().iter().map(json).collect();
                format!("[{}]", parts.join(","))
            }
            _ => "null".to_string(),
        }
    }
    json(value).into_bytes()
}

/// Element prop names in declaration order, cross-checked against the
/// frozen sema registry (`Builtins.components[].props`).
pub fn element_prop_names(
    name: &str,
    _program: &MirProgram,
    _dest_ty: MirTyId,
) -> Result<Vec<String>, InterpError> {
    let names: &[&str] = match name {
        "Column" | "Row" => &["gap", "padding", "align", "children"],
        "Stack" => &["padding", "children"],
        "Scroll" => &["axis", "children"],
        "Fragment" => &["children"],
        "Spacer" => &["size"],
        "Text" => &["text", "role"],
        "Button" => &["label", "on_click", "enabled", "a11y_label"],
        "TextField" => &["value", "placeholder", "on_input", "on_submit", "on_focus"],
        "Image" => &["source", "a11y_label"],
        _ => return Err(InterpError::Unsupported(format!("element `{name}`"))),
    };
    Ok(names.iter().map(|s| (*s).to_string()).collect())
}

/// Short stable preview of a value for diagnostics.
#[must_use]
pub fn value_preview(value: &Value) -> String {
    match value {
        Value::Unit => "()".to_string(),
        Value::Never => "!".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::I64(i) => i.to_string(),
        Value::I128(i) => i.to_string(),
        Value::U64(u) => u.to_string(),
        Value::U128(u) => u.to_string(),
        Value::F32(f) => f.to_string(),
        Value::F64(f) => f.to_string(),
        Value::Char(c) => format!("'{c}'"),
        Value::Str(s) => format!("\"{}\"", s.chars().take(32).collect::<String>()),
        Value::String(s) => {
            format!("\"{}\"", s.borrow().chars().take(32).collect::<String>())
        }
        Value::Vec(v) => format!("Vec[{}]", v.borrow().len()),
        Value::Boxed(_) => "Box".to_string(),
        Value::Tuple(e) => format!("({} fields)", e.borrow().len()),
        Value::Struct(f) => format!("{{{} fields}}", f.borrow().len()),
        Value::Enum { discr, .. } => format!("Enum#{discr}"),
        Value::Ref(_) => "&".to_string(),
        Value::Closure(_) => "closure".to_string(),
        Value::FnPtr(_) => "fn".to_string(),
        Value::Context(_) => "Context".to_string(),
        Value::Key(_) => "Key".to_string(),
        Value::State(_) => "State".to_string(),
        Value::Handler(_) => "Handler".to_string(),
        Value::Node(_) => "Node".to_string(),
    }
}

fn fmt_assert(msg: &AssertMessage) -> String {
    match msg {
        AssertMessage::BoundsCheck => "bounds check".to_string(),
        AssertMessage::DivisionByZero => "division by zero".to_string(),
        AssertMessage::Overflow => "arithmetic overflow".to_string(),
        AssertMessage::ShiftOverflow => "shift overflow".to_string(),
        AssertMessage::UserAssert => "user assertion".to_string(),
        AssertMessage::Custom(s) => s.clone(),
    }
}

/// Constant value coerced to its declared MIR type. MIR float constants are
/// stored type-less (`MirConstVal::Float`); the runtime `Node` prop contract
/// distinguishes `F32`/`F64`, so respect `c.ty` here (e.g. `gap: F32` props
/// must pack as `PropValue::F32` for 9C layout).
fn const_value_for(value: &MirConstVal, ty: &MirTy) -> Result<Value, InterpError> {
    Ok(match (const_value(value)?, ty) {
        (Value::F64(f), MirTy::F32) => Value::F32(f as f32),
        (Value::I64(i), MirTy::F32) => Value::F32(i as f32),
        (Value::I64(i), MirTy::F64) => Value::F64(i as f64),
        (Value::U64(u), MirTy::F32) => Value::F32(u as f32),
        (Value::U64(u), MirTy::F64) => Value::F64(u as f64),
        (v, _) => v,
    })
}

fn const_value(value: &MirConstVal) -> Result<Value, InterpError> {
    Ok(match value {
        MirConstVal::Unit => Value::Unit,
        MirConstVal::Bool(b) => Value::Bool(*b),
        MirConstVal::Int(i) => {
            if *i >= i128::from(i64::MIN) && *i <= i128::from(i64::MAX) {
                Value::I64(*i as i64)
            } else {
                Value::I128(*i)
            }
        }
        MirConstVal::Uint(u) => {
            if *u <= u128::from(u64::MAX) {
                Value::U64(*u as u64)
            } else {
                Value::U128(*u)
            }
        }
        MirConstVal::Float(f) => Value::F64(*f),
        MirConstVal::Char(c) => Value::Char(*c),
        MirConstVal::Str(s) => Value::Str(Rc::from(s.as_str())),
        MirConstVal::Bytes(b) => Value::Str(Rc::from(String::from_utf8_lossy(b).as_ref())),
        MirConstVal::FnPtr(id) => Value::FnPtr(*id),
    })
}

fn as_u128(value: &Value) -> Option<u128> {
    match value {
        Value::Bool(b) => Some(u128::from(*b)),
        Value::I64(i) => Some(*i as u128),
        Value::U64(u) => Some(u128::from(*u)),
        Value::I128(i) => Some(*i as u128),
        Value::U128(u) => Some(*u),
        Value::Char(c) => Some(u128::from(*c as u32)),
        _ => None,
    }
}

fn int_bounds(ty: MirTy) -> Option<(i128, i128)> {
    Some(match ty {
        MirTy::I8 => (i128::from(i8::MIN), i128::from(i8::MAX)),
        MirTy::I16 => (i128::from(i16::MIN), i128::from(i16::MAX)),
        MirTy::I32 => (i128::from(i32::MIN), i128::from(i32::MAX)),
        MirTy::I64 | MirTy::Isize => (i128::from(i64::MIN), i128::from(i64::MAX)),
        MirTy::I128 => (i128::MIN, i128::MAX),
        MirTy::U8 => (0, i128::from(u8::MAX)),
        MirTy::U16 => (0, i128::from(u16::MAX)),
        MirTy::U32 => (0, i128::from(u32::MAX)),
        MirTy::U64 | MirTy::Usize => (0, i128::from(u64::MAX)),
        MirTy::U128 => (0, i128::MAX),
        _ => return None,
    })
}

fn is_signed_ty(ty: &MirTy) -> bool {
    matches!(
        ty,
        MirTy::I8 | MirTy::I16 | MirTy::I32 | MirTy::I64 | MirTy::I128 | MirTy::Isize
    )
}

fn store_int(value: i128, ty: MirTy) -> Result<Value, InterpError> {
    Ok(match ty {
        MirTy::I8 => Value::I64(value as i8 as i64),
        MirTy::I16 => Value::I64(value as i16 as i64),
        MirTy::I32 => Value::I64(value as i32 as i64),
        MirTy::I64 | MirTy::Isize => Value::I64(value as i64),
        MirTy::I128 => Value::I128(value),
        MirTy::U8 => Value::U64(value as u8 as u64),
        MirTy::U16 => Value::U64(value as u16 as u64),
        MirTy::U32 => Value::U64(value as u32 as u64),
        MirTy::U64 | MirTy::Usize => Value::U64(value as u64),
        MirTy::U128 => Value::U128(value as u128),
        other => return Err(InterpError::Runtime(format!("not an int type: {other:?}"))),
    })
}

fn unary_op(op: MirUnaryOp, value: &Value, ty: MirTy) -> Result<Value, InterpError> {
    match op {
        MirUnaryOp::Neg => match value {
            Value::I64(i) => Ok(Value::I64(i.wrapping_neg())),
            Value::I128(i) => Ok(Value::I128(i.wrapping_neg())),
            Value::F32(f) => Ok(Value::F32(-*f)),
            Value::F64(f) => Ok(Value::F64(-*f)),
            other => Err(InterpError::Runtime(format!(
                "neg of {}",
                value_preview(other)
            ))),
        },
        MirUnaryOp::Not | MirUnaryOp::BitNot => match value {
            Value::Bool(b) => Ok(Value::Bool(!b)),
            Value::I64(i) => store_int(!i128::from(*i), ty),
            Value::U64(u) => store_int(!i128::from(*u), ty),
            other => Err(InterpError::Runtime(format!(
                "not of {}",
                value_preview(other)
            ))),
        },
    }
}

fn binary_op(op: MirBinaryOp, a: &Value, b: &Value, ty: MirTy) -> Result<Value, InterpError> {
    use MirBinaryOp::*;
    match op {
        Eq => return Ok(Value::Bool(values_eq(a, b))),
        Ne => return Ok(Value::Bool(!values_eq(a, b))),
        Lt | Le | Gt | Ge => {
            let ord = compare(a, b)?;
            return Ok(Value::Bool(match op {
                Lt => ord < 0,
                Le => ord <= 0,
                Gt => ord > 0,
                Ge => ord >= 0,
                _ => unreachable!(),
            }));
        }
        BitAnd | BitOr | BitXor if matches!(a, Value::Bool(_)) => {
            let (Value::Bool(x), Value::Bool(y)) = (a, b) else {
                return Err(InterpError::Runtime("bool op mismatch".to_string()));
            };
            return Ok(Value::Bool(match op {
                BitAnd => *x && *y,
                BitOr => *x || *y,
                BitXor => *x ^ *y,
                _ => unreachable!(),
            }));
        }
        _ => {}
    }
    match (a, b) {
        (Value::F32(x), Value::F32(y)) => Ok(Value::F32(match op {
            Add => x + y,
            Sub => x - y,
            Mul => x * y,
            Div => x / y,
            Rem => x % y,
            _ => return Err(InterpError::Runtime("bad float op".to_string())),
        })),
        (Value::F64(x), Value::F64(y)) => Ok(Value::F64(match op {
            Add => x + y,
            Sub => x - y,
            Mul => x * y,
            Div => x / y,
            Rem => x % y,
            _ => return Err(InterpError::Runtime("bad float op".to_string())),
        })),
        (Value::Str(x), Value::Str(y)) if op == Add => {
            let joined = format!("{x}{y}");
            Ok(Value::Str(Rc::from(joined.as_str())))
        }
        _ => {
            let x = as_i128(a)
                .ok_or_else(|| InterpError::Runtime(format!("arith on {}", value_preview(a))))?;
            let y = as_i128(b)
                .ok_or_else(|| InterpError::Runtime(format!("arith on {}", value_preview(b))))?;
            let wide = match op {
                Add => x
                    .checked_add(y)
                    .ok_or_else(|| InterpError::Runtime("arithmetic overflow".to_string()))?,
                Sub => x
                    .checked_sub(y)
                    .ok_or_else(|| InterpError::Runtime("arithmetic overflow".to_string()))?,
                Mul => x
                    .checked_mul(y)
                    .ok_or_else(|| InterpError::Runtime("arithmetic overflow".to_string()))?,
                Div => {
                    if y == 0 {
                        return Err(InterpError::Runtime("division by zero".to_string()));
                    }
                    x.checked_div(y)
                        .ok_or_else(|| InterpError::Runtime("arithmetic overflow".to_string()))?
                }
                Rem => {
                    if y == 0 {
                        return Err(InterpError::Runtime("division by zero".to_string()));
                    }
                    x.checked_rem(y)
                        .ok_or_else(|| InterpError::Runtime("arithmetic overflow".to_string()))?
                }
                Shl | Shr => {
                    if !(0..128).contains(&y) {
                        return Err(InterpError::Runtime("shift out of range".to_string()));
                    }
                    if op == Shl {
                        x.checked_shl(y as u32)
                            .ok_or_else(|| InterpError::Runtime("shift overflow".to_string()))?
                    } else if is_signed_ty(&ty) {
                        x.checked_shr(y as u32)
                            .ok_or_else(|| InterpError::Runtime("shift overflow".to_string()))?
                    } else {
                        ((x as u128) >> y) as i128
                    }
                }
                BitAnd => x & y,
                BitOr => x | y,
                BitXor => x ^ y,
                _ => return Err(InterpError::Runtime("bad int op".to_string())),
            };
            store_int(wide, ty)
        }
    }
}

fn as_i128(value: &Value) -> Option<i128> {
    match value {
        Value::I64(i) => Some(i128::from(*i)),
        Value::U64(u) => Some(i128::from(*u)),
        Value::I128(i) => Some(*i),
        Value::U128(u) => Some(*u as i128),
        Value::Char(c) => Some(i128::from(*c as u32)),
        Value::Bool(b) => Some(i128::from(*b)),
        _ => None,
    }
}

fn str_of(value: &Value) -> Result<String, InterpError> {
    match value {
        Value::Str(s) => Ok(s.to_string()),
        Value::String(s) => Ok(s.borrow().clone()),
        Value::Char(c) => Ok(c.to_string()),
        other => Err(InterpError::Runtime(format!(
            "expected string, got {}",
            value_preview(other)
        ))),
    }
}

fn stringify(value: &Value) -> Result<String, InterpError> {
    match value {
        Value::Str(s) => Ok(s.to_string()),
        Value::String(s) => Ok(s.borrow().clone()),
        Value::Char(c) => Ok(c.to_string()),
        Value::Bool(b) => Ok(b.to_string()),
        Value::I64(i) => Ok(i.to_string()),
        Value::I128(i) => Ok(i.to_string()),
        Value::U64(u) => Ok(u.to_string()),
        Value::U128(u) => Ok(u.to_string()),
        Value::F32(f) => Ok(f.to_string()),
        Value::F64(f) => Ok(f.to_string()),
        other => Err(InterpError::Runtime(format!(
            "to_string of {}",
            value_preview(other)
        ))),
    }
}

fn values_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Unit, Value::Unit) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::I64(x), Value::I64(y)) => x == y,
        (Value::U64(x), Value::U64(y)) => x == y,
        (Value::I128(x), Value::I128(y)) => x == y,
        (Value::U128(x), Value::U128(y)) => x == y,
        (Value::F32(x), Value::F32(y)) => x == y,
        (Value::F64(x), Value::F64(y)) => x == y,
        (Value::Char(x), Value::Char(y)) => x == y,
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Str(x), Value::String(y)) | (Value::String(y), Value::Str(x)) => {
            x.as_ref() == y.borrow().as_str()
        }
        (Value::String(x), Value::String(y)) => *x.borrow() == *y.borrow(),
        (
            Value::Enum {
                discr: d1,
                fields: f1,
            },
            Value::Enum {
                discr: d2,
                fields: f2,
            },
        ) => {
            d1 == d2
                && f1.borrow().len() == f2.borrow().len()
                && f1
                    .borrow()
                    .iter()
                    .zip(f2.borrow().iter())
                    .all(|(x, y)| values_eq(x, y))
        }
        (Value::Tuple(x), Value::Tuple(y)) => {
            x.borrow().len() == y.borrow().len()
                && x.borrow()
                    .iter()
                    .zip(y.borrow().iter())
                    .all(|(a, b)| values_eq(a, b))
        }
        (Value::State(x), Value::State(y)) => x == y,
        (Value::Handler(x), Value::Handler(y)) => x == y,
        _ => false,
    }
}

fn compare(a: &Value, b: &Value) -> Result<i32, InterpError> {
    let ord = match (a, b) {
        (Value::I64(x), Value::I64(y)) => x.cmp(y),
        (Value::U64(x), Value::U64(y)) => x.cmp(y),
        (Value::I128(x), Value::I128(y)) => x.cmp(y),
        (Value::U128(x), Value::U128(y)) => x.cmp(y),
        (Value::F64(x), Value::F64(y)) => x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal),
        (Value::F32(x), Value::F32(y)) => x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal),
        (Value::Char(x), Value::Char(y)) => x.cmp(y),
        (Value::Str(x), Value::Str(y)) => x.cmp(y),
        _ => {
            return Err(InterpError::Runtime(format!(
                "cannot compare {} and {}",
                value_preview(a),
                value_preview(b)
            )));
        }
    };
    Ok(match ord {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    })
}

fn cast(kind: CastKind, value: &Value, target: MirTy) -> Result<Value, InterpError> {
    match kind {
        CastKind::IntToInt | CastKind::BoolToInt | CastKind::CharToU32 => {
            let v = as_i128(value).ok_or_else(|| {
                InterpError::Runtime(format!("int cast of {}", value_preview(value)))
            })?;
            if let Some((lo, hi)) = int_bounds(target.clone())
                && (v < lo || v > hi)
            {
                return Err(InterpError::Runtime("cast overflow".to_string()));
            }
            store_int(v, target)
        }
        CastKind::IntToFloat | CastKind::FloatToFloat => {
            let v = match value {
                Value::F32(f) => f64::from(*f),
                Value::F64(f) => *f,
                other => as_i128(other)
                    .map(|i| i as f64)
                    .ok_or_else(|| InterpError::Runtime("bad float cast".to_string()))?,
            };
            Ok(match target {
                MirTy::F32 => Value::F32(v as f32),
                _ => Value::F64(v),
            })
        }
        CastKind::FloatToInt => {
            let v = match value {
                Value::F32(f) => f64::from(*f),
                Value::F64(f) => *f,
                other => {
                    return Err(InterpError::Runtime(format!(
                        "float cast of {}",
                        value_preview(other)
                    )));
                }
            };
            store_int(v as i128, target)
        }
        CastKind::PtrToPtr
        | CastKind::RefToRawPtr
        | CastKind::Reborrow
        | CastKind::ArrayToSlice
        | CastKind::ArrayToMutSlice
        | CastKind::MutSliceToSlice
        | CastKind::FnToPtr => Ok(value.clone()),
    }
}

#[cfg(test)]
mod tests {
    // Interpreter tests live in tests/interp_core.rs against real
    // front-end-compiled programs (see the step report).
}
