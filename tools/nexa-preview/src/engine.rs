//! The preview session engine (PREVIEW_ARCHITECTURE §2/§5, ADR-0032).
//!
//! Drives the **real** `nexa-ui` runtime through the bounded interpreter:
//! component render fns run via registered render callbacks and
//! schedule-compute/execute — **never `ui::run`** (§7). State slots use the
//! real `State<T>` dependency machinery (a copyable slot token type keeps the
//! exact `get/set/replace/with/update` semantics); handler and hook bodies run
//! synchronously through the pending-call queue at frame boundaries.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use nexa_http::Value as Json;
use nexa_mir::{MirFnId, MirProgram};
use nexa_ui::{Context, Event, HandlerTable, Key, Node, PropValue, State, UiRuntime};

use crate::errors::{DiagnosticKind, Placeholder, PreviewDiagnostic};
use crate::fixtures::StateFixture;
use crate::interp::{Addr, ClosureVal, InterpCore, InterpError, Value};
use crate::limits::{Budgets, LimitCounters};
use crate::mocks::MockRegistry;
use crate::provenance::{Mode, Provenance};

/// Session configuration.
#[derive(Clone, Debug)]
pub struct PreviewConfig {
    /// Root component name (`"Counter"`).
    pub root_component: String,
    /// Root props as JSON literals (the v1 fixture codec; OQ-UI-23 OPEN).
    pub root_props: Vec<(String, Json)>,
    /// Optional state fixture (STATE_MODEL §16).
    pub fixture: Option<StateFixture>,
    /// Mock registry (deny-by-default when empty).
    pub mocks: MockRegistry,
    /// Deterministic budgets.
    pub budgets: Budgets,
    /// TUI viewport (width, height) in dp.
    pub viewport: (u32, u32),
    /// Inline direction.
    pub dir: String,
    /// Frame ticks advanced after each event.
    pub ticks_per_event: u64,
}

impl Default for PreviewConfig {
    fn default() -> Self {
        Self {
            root_component: String::new(),
            root_props: Vec::new(),
            fixture: None,
            mocks: MockRegistry::deny_all(),
            budgets: crate::limits::DEFAULT_BUDGETS,
            viewport: (80, 24),
            dir: "ltr".to_string(),
            ticks_per_event: 1,
        }
    }
}

/// One produced artifact: the committed tree plus the mandatory provenance
/// envelope, diagnostics, and placeholders.
#[derive(Clone, Debug)]
pub struct PreviewArtifact {
    /// The committed UI tree root (presentation adapters project it).
    pub root: Option<Node>,
    /// Deterministic human-readable frame text (built by the TUI adapter).
    pub frame: String,
    /// `nexa.preview.provenance/v1` envelope.
    pub provenance: Provenance,
    /// Diagnostics produced during evaluation (nexa-diag projections).
    pub diagnostics: Vec<PreviewDiagnostic>,
    /// Rendered placeholders for out-of-subset/error/limit constructs.
    pub placeholders: Vec<Placeholder>,
    /// Read-only inspector snapshot JSON (`nexa.ui.state-inspector/v1`).
    pub inspector: Json,
}

/// Copyable state slot token (T is `Copy`, so the exact `State<T>`
/// get/set/replace/with/update semantics apply; values live in the engine
/// store).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotVal(pub u64);

/// The engine's dynamic state store.
#[derive(Debug)]
struct StateStore {
    /// Values by storage index.
    values: Vec<Value>,
    /// Typed handles (slot identity). `Value::State(i)` indexes here.
    handles: Vec<State<SlotVal>>,
    /// Current storage index per handle (mutation path without read edges).
    current: Vec<u64>,
    /// `(ctx path, ordinal)` → handle index.
    slots: BTreeMap<(Vec<(u64, Key)>, u64), usize>,
}

impl StateStore {
    fn new() -> Self {
        Self {
            values: Vec::new(),
            handles: Vec::new(),
            current: Vec::new(),
            slots: BTreeMap::new(),
        }
    }

    fn alloc_value(&mut self, value: Value) -> u64 {
        let idx = self.values.len() as u64;
        self.values.push(value);
        idx
    }
}

/// A queued handler/hook body invocation (runs at frame boundaries).
struct PendingCall {
    closure: Rc<ClosureVal>,
    args: Vec<Value>,
}

type Queue = Rc<RefCell<VecDeque<PendingCall>>>;

/// Shared engine state (behind `Rc<RefCell<..>>` so render callbacks and
/// handler/hook closures can reach it).
struct Shared {
    core: InterpCore,
    store: StateStore,
    queue: Queue,
    diagnostics: Vec<PreviewDiagnostic>,
    placeholders: Vec<Placeholder>,
    /// Component name by instance ctx path (fixture targeting).
    component_names: BTreeMap<Vec<(u64, Key)>, String>,
    /// State member names in declaration order, by component name (AST).
    state_members: BTreeMap<String, Vec<String>>,
    /// Fixture override values by `(component, member)`.
    fixture_values: BTreeMap<(String, String), Json>,
    mocks: MockRegistry,
    handlers: HandlerTable,
    frames_used: u64,
    events_used: u64,
}

impl Shared {
    fn push_diag(&mut self, kind: DiagnosticKind, message: String) {
        self.diagnostics
            .push(PreviewDiagnostic::new(kind, message.clone()));
        self.placeholders.push(match kind {
            DiagnosticKind::LimitExceeded => Placeholder::limit("budget"),
            DiagnosticKind::Runtime | DiagnosticKind::Compile => Placeholder::error(&message),
            _ => Placeholder::unsupported(&message),
        });
    }
}

/// Backend bound to the real `UiRuntime` (render path).
struct EngineBackend<'a> {
    rt: &'a mut UiRuntime,
    shared_rc: &'a Rc<RefCell<Shared>>,
    program: Rc<MirProgram>,
    store: &'a mut StateStore,
    queue: &'a Queue,
    diagnostics: &'a mut Vec<PreviewDiagnostic>,
    placeholders: &'a mut Vec<Placeholder>,
    component_names: &'a mut BTreeMap<Vec<(u64, Key)>, String>,
    state_members: &'a BTreeMap<String, Vec<String>>,
    fixture_values: &'a BTreeMap<(String, String), Json>,
    mocks: &'a mut MockRegistry,
    limits: Rc<RefCell<LimitCounters>>,
}

/// Backend for handler/hook bodies (state + handler table + mocks; no tree
/// construction — those are render-time operations).
struct BodyBackend<'a> {
    store: &'a mut StateStore,
    queue: &'a Queue,
    mocks: &'a mut MockRegistry,
    handlers: &'a HandlerTable,
    limits: Rc<RefCell<LimitCounters>>,
}

fn unsupported_now<T>(what: String) -> Result<T, InterpError> {
    Err(InterpError::Unsupported(what))
}

// ----------------------------------------------------------------------
// Shared state-op implementations (used by both backends)
// ----------------------------------------------------------------------

fn child_context(ctx: &Value, ordinal: u64, key: &Value) -> Result<Value, InterpError> {
    let Value::Context(parent) = ctx else {
        return Err(InterpError::Runtime("child of non-context".to_string()));
    };
    let key = match key {
        Value::Key(k) => *k,
        Value::Never => Key::none(),
        other => {
            return Err(InterpError::Runtime(format!(
                "bad key {}",
                crate::interp::value_preview(other)
            )));
        }
    };
    Ok(Value::Context(parent.child(ordinal, key)))
}

fn keyed_context(ctx: &Value, key: &Value) -> Result<Value, InterpError> {
    let Value::Context(parent) = ctx else {
        return Err(InterpError::Runtime("keyed of non-context".to_string()));
    };
    let Value::Key(k) = key else {
        return Err(InterpError::Runtime("keyed without key".to_string()));
    };
    Ok(Value::Context(parent.keyed(*k)))
}

fn state_get(store: &mut StateStore, state: &Value) -> Result<Value, InterpError> {
    let Value::State(i) = state else {
        return Err(InterpError::Runtime("get of non-state".to_string()));
    };
    let handle = store
        .handles
        .get(*i as usize)
        .ok_or_else(|| InterpError::Runtime("dangling state handle".to_string()))?;
    let SlotVal(current) = handle.get();
    Ok(store.values[current as usize].deep_clone())
}

fn state_set(store: &mut StateStore, state: &Value, value: Value) -> Result<(), InterpError> {
    let Value::State(i) = state else {
        return Err(InterpError::Runtime("set of non-state".to_string()));
    };
    let handle = store
        .handles
        .get(*i as usize)
        .ok_or_else(|| InterpError::Runtime("dangling state handle".to_string()))?
        .clone();
    let new_idx = store.alloc_value(value);
    handle.set(SlotVal(new_idx));
    store.current[*i as usize] = new_idx;
    Ok(())
}

fn state_replace(
    store: &mut StateStore,
    state: &Value,
    value: Value,
) -> Result<Value, InterpError> {
    let Value::State(i) = state else {
        return Err(InterpError::Runtime("replace of non-state".to_string()));
    };
    let handle = store
        .handles
        .get(*i as usize)
        .ok_or_else(|| InterpError::Runtime("dangling state handle".to_string()))?
        .clone();
    let new_idx = store.alloc_value(value);
    let SlotVal(old) = handle.replace(SlotVal(new_idx));
    store.current[*i as usize] = new_idx;
    Ok(store.values[old as usize].deep_clone())
}

fn state_borrow(store: &mut StateStore, state: &Value) -> Result<Value, InterpError> {
    let Value::State(i) = state else {
        return Err(InterpError::Runtime("with of non-state".to_string()));
    };
    let handle = store
        .handles
        .get(*i as usize)
        .ok_or_else(|| InterpError::Runtime("dangling state handle".to_string()))?;
    let borrowed = handle.with(|SlotVal(current)| store.values[*current as usize].deep_clone());
    Ok(Value::Ref(Addr::Cell {
        cell: Rc::new(RefCell::new(borrowed)),
        projections: Vec::new(),
    }))
}

fn state_update_read(store: &mut StateStore, state: &Value) -> Result<Value, InterpError> {
    let Value::State(i) = state else {
        return Err(InterpError::Runtime("update of non-state".to_string()));
    };
    let current = *store
        .current
        .get(*i as usize)
        .ok_or_else(|| InterpError::Runtime("dangling state handle".to_string()))?;
    Ok(store.values[current as usize].deep_clone())
}

fn state_init_value(
    store: &mut StateStore,
    state: &Value,
    value: Value,
) -> Result<(), InterpError> {
    let Value::State(i) = state else {
        return Err(InterpError::Runtime("init of non-state".to_string()));
    };
    let current = *store
        .current
        .get(*i as usize)
        .ok_or_else(|| InterpError::Runtime("dangling state handle".to_string()))?;
    store.values[current as usize] = value;
    Ok(())
}

fn extern_call(
    mocks: &mut MockRegistry,
    limits: &Rc<RefCell<LimitCounters>>,
    symbol: &str,
    args: &[Value],
) -> Result<Value, InterpError> {
    let arg = args
        .first()
        .map(crate::interp::value_preview)
        .unwrap_or_default();
    let mut borrowed = limits.borrow_mut();
    let result = mocks.call(symbol, &arg, &mut borrowed);
    result.map(|j| json_to_value(&j)).map_err(|d| {
        if d.kind == DiagnosticKind::MockNotConfigured {
            InterpError::MockMiss(symbol.to_string())
        } else {
            InterpError::Runtime(d.message)
        }
    })
}

/// Generic JSON → interpreter value (mock results; the deterministic
/// encoding decodes back exactly).
fn json_to_value(json: &Json) -> Value {
    match json {
        Json::Null => Value::Unit,
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(n) => {
            if n.fract() == 0.0 && n.abs() < 9.0e15 {
                Value::I64(*n as i64)
            } else {
                Value::F64(*n)
            }
        }
        Json::String(s) => Value::Str(Rc::from(s.as_str())),
        Json::Array(items) => Value::Vec(Rc::new(RefCell::new(
            items.iter().map(json_to_value).collect(),
        ))),
        Json::Object(_) => Value::Unit,
    }
}

/// JSON literal → interpreter value shaped like `template` (v1 codec;
/// OQ-UI-23 arbitrary types stay `NotFixtureable`).
fn json_to_value_like(json: &Json, template: &Value) -> Option<Value> {
    match (json, template) {
        (Json::Number(n), Value::I64(_)) => Some(Value::I64(*n as i64)),
        (Json::Number(n), Value::I128(_)) => Some(Value::I128(*n as i128)),
        (Json::Number(n), Value::U64(_)) => Some(Value::U64(*n as u64)),
        (Json::Number(n), Value::U128(_)) => Some(Value::U128(*n as u128)),
        (Json::Number(n), Value::F32(_)) => Some(Value::F32(*n as f32)),
        (Json::Number(n), Value::F64(_)) => Some(Value::F64(*n)),
        (Json::Number(n), Value::Char(_)) => char::from_u32(*n as u32).map(Value::Char),
        (Json::Bool(b), Value::Bool(_)) => Some(Value::Bool(*b)),
        (Json::String(s), Value::Str(_)) => Some(Value::Str(Rc::from(s.as_str()))),
        (Json::String(s), Value::String(_)) => {
            Some(Value::String(Rc::new(RefCell::new(s.clone()))))
        }
        (Json::Array(items), Value::Vec(_)) => {
            let hint = Value::I64(0);
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(json_to_value_like(item, &hint)?);
            }
            Some(Value::Vec(Rc::new(RefCell::new(out))))
        }
        (Json::Null, Value::Enum { fields, .. }) if fields.borrow().is_empty() => {
            Some(Value::Enum {
                discr: 0,
                fields: Rc::new(RefCell::new(Vec::new())),
            })
        }
        (other, Value::Enum { .. }) => {
            let hint = Value::I64(0);
            let inner = json_to_value_like(other, &hint)?;
            Some(Value::Enum {
                discr: 1,
                fields: Rc::new(RefCell::new(vec![inner])),
            })
        }
        // Shape-driven fallbacks (the JSON v1 codec wins; the template only
        // refines concrete storage kinds).
        (Json::Number(n), _) => {
            if n.fract() == 0.0 && n.abs() < 9.0e15 {
                Some(Value::I64(*n as i64))
            } else {
                Some(Value::F64(*n))
            }
        }
        (Json::Bool(b), _) => Some(Value::Bool(*b)),
        (Json::String(s), _) => Some(Value::Str(Rc::from(s.as_str()))),
        (Json::Array(_), _) | (Json::Null, _) | (Json::Object(_), _) => None,
    }
}

/// Props declared as `Option<..>` in the Builtins schema — the emit.rs
/// packing tag-tests these (None → `PropValue::None`, Some(x) → pack(x));
/// fieldless enums pack as U32 tags. The shapes are identical
/// (`Enum { discr, fields: [] }`), so the schema disambiguates.
fn is_option_prop(element: &str, prop: &str) -> bool {
    matches!(
        (element, prop),
        ("Column", "gap" | "padding" | "align")
            | ("Row", "gap" | "padding" | "align")
            | ("Stack", "padding")
            | ("Scroll", "axis")
            | ("Spacer", "size")
            | ("Text", "role")
            | ("Button", "enabled" | "a11y_label")
            | ("Image", "a11y_label")
            | (
                "TextField",
                "placeholder" | "on_input" | "on_submit" | "on_focus"
            )
    )
}

/// Display formatting for the generic `Text<T: Display>(text: T)` prop: the
/// committed-tree prop is the rendered string (the native surface calls the
/// Display impl at build time; the 9C Node contract requires `PropValue::Str`).
fn display_string(value: &Value) -> String {
    match value {
        Value::Unit | Value::Never => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::I64(i) => i.to_string(),
        Value::I128(i) => i.to_string(),
        Value::U64(u) => u.to_string(),
        Value::U128(u) => u.to_string(),
        Value::F32(f) => f.to_string(),
        Value::F64(f) => f.to_string(),
        Value::Char(c) => c.to_string(),
        Value::Str(s) => s.to_string(),
        Value::String(s) => s.borrow().clone(),
        other => crate::interp::value_preview(other),
    }
}

/// Schema-aware property packing for one element call (mirrors emit.rs).
pub fn pack_prop(element: &str, prop: &str, value: &Value) -> Result<PropValue, InterpError> {
    // Generic `T: Display` text prop packs as its Display string.
    if (element, prop) == ("Text", "text") {
        return Ok(PropValue::Str(display_string(value)));
    }
    if is_option_prop(element, prop)
        && let Value::Enum { discr, fields } = value
    {
        let fields = fields.borrow();
        return Ok(if *discr == 0 {
            PropValue::None
        } else {
            match fields.first() {
                Some(inner) => to_prop_value(inner)?,
                None => PropValue::None,
            }
        });
    }
    to_prop_value(value)
}

/// Convert an interpreter value to a `nexa_ui::PropValue` (the emit.rs
/// mapping: str/String→Str, F32/F64, Bool, signed→I64, unsigned/Char→U64,
/// fieldless enum tags→U32, Option→tag test, Vec<Node>→Nodes).
pub fn to_prop_value(value: &Value) -> Result<PropValue, InterpError> {
    Ok(match value {
        Value::Unit | Value::Never => PropValue::None,
        Value::Str(s) => PropValue::Str(s.to_string()),
        Value::String(s) => PropValue::Str(s.borrow().clone()),
        Value::F32(f) => PropValue::F32(*f),
        Value::F64(f) => PropValue::F64(*f),
        Value::Bool(b) => PropValue::Bool(*b),
        Value::I64(i) => PropValue::I64(*i),
        Value::I128(i) => PropValue::I64(*i as i64),
        Value::U64(u) => PropValue::U64(*u),
        Value::U128(u) => PropValue::U64(*u as u64),
        Value::Char(c) => PropValue::U64(*c as u64),
        Value::Enum { discr, fields } => {
            if fields.borrow().is_empty() {
                PropValue::U32(*discr as u32)
            } else if *discr == 0 {
                PropValue::None
            } else {
                let payload = fields.borrow().first().cloned().unwrap_or(Value::Unit);
                to_prop_value(&payload)?
            }
        }
        Value::Vec(items) => {
            let mut nodes = Vec::new();
            for item in items.borrow().iter() {
                if let Value::Node(n) = item {
                    nodes.push(n.clone());
                }
            }
            PropValue::Nodes(nodes)
        }
        Value::State(_)
        | Value::Handler(_)
        | Value::Key(_)
        | Value::Context(_)
        | Value::Node(_) => PropValue::None,
        Value::Ref(_)
        | Value::Closure(_)
        | Value::FnPtr(_)
        | Value::Boxed(_)
        | Value::Tuple(_)
        | Value::Struct(_) => {
            return Err(InterpError::Unsupported(format!(
                "property value {}",
                crate::interp::value_preview(value)
            )));
        }
    })
}

/// Preview-internal event payload decoding (inverse of the interpreter's
/// JSON-bytes encoding).
fn decode_event(bytes: &[u8]) -> Value {
    let text = String::from_utf8_lossy(bytes).to_string();
    match Json::parse(&text) {
        Ok(Json::Null) => Value::Unit,
        Ok(Json::Bool(b)) => Value::Bool(b),
        Ok(Json::Number(n)) => Value::I64(n as i64),
        Ok(Json::String(s)) => Value::String(Rc::new(RefCell::new(s))),
        Ok(Json::Array(items)) => Value::Struct(Rc::new(RefCell::new(
            items
                .iter()
                .map(|i| match i {
                    Json::Number(n) => Value::I64(*n as i64),
                    Json::String(s) => Value::String(Rc::new(RefCell::new(s.clone()))),
                    Json::Bool(b) => Value::Bool(*b),
                    _ => Value::Unit,
                })
                .collect(),
        ))),
        Ok(Json::Object(map)) => {
            let tag = map.get("tag").and_then(Json::as_i64).unwrap_or(0) as usize;
            let fields = map
                .get("fields")
                .and_then(Json::as_array)
                .map(|items| {
                    items
                        .iter()
                        .map(|i| match i {
                            Json::Number(n) => Value::I64(*n as i64),
                            Json::String(s) => Value::String(Rc::new(RefCell::new(s.clone()))),
                            Json::Bool(b) => Value::Bool(*b),
                            _ => Value::Unit,
                        })
                        .collect()
                })
                .unwrap_or_default();
            Value::Enum {
                discr: tag,
                fields: Rc::new(RefCell::new(fields)),
            }
        }
        Err(_) => Value::Unit,
    }
}

// ----------------------------------------------------------------------
// EngineBackend (render path)
// ----------------------------------------------------------------------

impl crate::interp::Backend for EngineBackend<'_> {
    fn ui_element(
        &mut self,
        kind: &str,
        ctx: &Value,
        props: Vec<(String, Value)>,
    ) -> Result<Value, InterpError> {
        let Value::Context(context) = ctx else {
            return Err(InterpError::Runtime("element without context".to_string()));
        };
        let mut out = Vec::with_capacity(props.len());
        for (name, value) in props {
            // Handler/State handle props pack the engine's runtime handle.
            let pv = match (&name, &value) {
                (_, Value::Handler(h)) => PropValue::Handler(*h),
                (_, Value::State(i)) => PropValue::State(*i),
                _ => pack_prop(kind, &name, &value)?,
            };
            out.push((name, pv));
        }
        let node = self.rt.element(context, kind, out);
        Ok(Value::Node(node))
    }

    fn ui_context_child(
        &mut self,
        ctx: &Value,
        ordinal: u64,
        key: &Value,
    ) -> Result<Value, InterpError> {
        child_context(ctx, ordinal, key)
    }

    fn ui_context_keyed(&mut self, ctx: &Value, key: &Value) -> Result<Value, InterpError> {
        keyed_context(ctx, key)
    }

    fn ui_state_slot(&mut self, ctx: &Value, ordinal: u64) -> Result<(Value, bool), InterpError> {
        let Value::Context(context) = ctx else {
            return Err(InterpError::Runtime(
                "state slot without context".to_string(),
            ));
        };
        let key = (context.path().to_vec(), ordinal);
        if let Some(&i) = self.store.slots.get(&key) {
            return Ok((Value::State(i as u64), false));
        }
        // Fresh slot: reserve the initial storage, create the typed handle.
        let idx = self.store.alloc_value(Value::Unit);
        let handle = self.rt.state_slot(context, ordinal, || SlotVal(idx));
        let i = self.store.handles.len();
        self.store.handles.push(handle);
        self.store.current.push(idx);
        self.store.slots.insert(key, i);
        Ok((Value::State(i as u64), true))
    }

    fn ui_state_init(&mut self, state: &Value, value: Value) -> Result<(), InterpError> {
        // Fixture override at initializer time (STATE_MODEL §16).
        let value = self.apply_fixture(state, value);
        state_init_value(self.store, state, value)
    }

    fn ui_state_get(&mut self, state: &Value) -> Result<Value, InterpError> {
        state_get(self.store, state)
    }

    fn ui_state_set(&mut self, state: &Value, value: Value) -> Result<(), InterpError> {
        state_set(self.store, state, value)
    }

    fn ui_state_replace(&mut self, state: &Value, value: Value) -> Result<Value, InterpError> {
        state_replace(self.store, state, value)
    }

    fn ui_state_borrow(&mut self, state: &Value) -> Result<Value, InterpError> {
        state_borrow(self.store, state)
    }

    fn ui_state_update_read(&mut self, state: &Value) -> Result<Value, InterpError> {
        state_update_read(self.store, state)
    }

    fn ui_state_update_commit(&mut self, state: &Value, value: Value) -> Result<(), InterpError> {
        state_set(self.store, state, value)
    }

    fn ui_handler_new(&mut self, closure: Rc<ClosureVal>) -> Result<Value, InterpError> {
        let queue = Rc::clone(self.queue);
        let handle = self.rt.handlers().new_erased(move |bytes| {
            queue.borrow_mut().push_back(PendingCall {
                closure: Rc::clone(&closure),
                args: vec![decode_event(bytes)],
            });
        });
        Ok(Value::Handler(handle))
    }

    fn ui_handler_call(&mut self, handle: u64, payload: Vec<u8>) -> Result<(), InterpError> {
        self.rt.handlers().call(handle, &payload);
        Ok(())
    }

    fn ui_handler_clone(&mut self, handle: u64) -> Result<u64, InterpError> {
        Ok(self.rt.handlers().retain(handle))
    }

    fn ui_handler_release(&mut self, handle: u64) -> Result<(), InterpError> {
        self.rt.handlers().release(handle);
        Ok(())
    }

    fn ui_hook(
        &mut self,
        kind: u8,
        ctx: &Value,
        closure: Rc<ClosureVal>,
    ) -> Result<(), InterpError> {
        let Value::Context(context) = ctx else {
            return Err(InterpError::Runtime("hook without context".to_string()));
        };
        let queue = Rc::clone(self.queue);
        let run = move || {
            queue.borrow_mut().push_back(PendingCall {
                closure: Rc::clone(&closure),
                args: Vec::new(),
            });
        };
        match kind {
            0 => self.rt.hook_mount(context, run),
            1 => self.rt.hook_update(context, run),
            _ => self.rt.hook_unmount(context, run),
        }
        Ok(())
    }

    fn render_begin(&mut self, ctx: &Value) {
        if let Value::Context(context) = ctx {
            self.rt.render_begin(context);
        }
    }

    fn render_commit(&mut self, ctx: &Value) {
        if let Value::Context(context) = ctx {
            self.rt.render_commit(context);
        }
    }

    fn render_abort(&mut self, ctx: &Value) {
        if let Value::Context(context) = ctx {
            self.rt.render_abort(context);
        }
    }

    fn component_register(
        &mut self,
        ctx: &Value,
        body: MirFnId,
        props: Vec<Value>,
    ) -> Result<(), InterpError> {
        let Value::Context(context) = ctx else {
            return Err(InterpError::Runtime("register without context".to_string()));
        };
        // Record the component name (fixture targeting).
        let name = self
            .program
            .functions
            .iter()
            .find(|f| f.id == body)
            .map(|f| f.source_name.clone())
            .unwrap_or_default();
        self.component_names.insert(context.path().to_vec(), name);

        // Register/replace the render entry so schedule_execute can
        // independently re-render this instance (STATE_MODEL §5).
        let shared_rc = Rc::clone(self.shared_rc);
        let context_for_render = context.clone();
        self.rt.component_register(context, move |rt, _ctx| {
            run_render(&shared_rc, rt, body, props.clone())
        });
        let _ = context_for_render;
        Ok(())
    }

    fn extern_call(&mut self, symbol: &str, args: &[Value]) -> Result<Value, InterpError> {
        extern_call(self.mocks, &self.limits, symbol, args)
    }
}

impl EngineBackend<'_> {
    /// Fixture override for a state slot at initializer time.
    fn apply_fixture(&mut self, state: &Value, default: Value) -> Value {
        let Value::State(i) = state else {
            return default;
        };
        let Some(handle) = self.store.handles.get(*i as usize) else {
            return default;
        };
        let state_id = handle.state_id();
        let ctx_path = state_id.context.path().to_vec();
        let Some(component) = self.component_names.get(&ctx_path).cloned() else {
            return default;
        };
        let Some(member) = self
            .state_members
            .get(&component)
            .and_then(|m| m.get(state_id.ordinal as usize))
            .cloned()
        else {
            return default;
        };
        let Some(json) = self
            .fixture_values
            .get(&(component.clone(), member.clone()))
            .cloned()
        else {
            return default;
        };
        match json_to_value_like(&json, &default) {
            Some(v) => v,
            None => {
                let msg = format!(
                    "NotFixtureable: fixture value for `{component}::{member}` cannot \
                     be expressed in the JSON v1 codec (OQ-UI-23)"
                );
                self.diagnostics.push(PreviewDiagnostic::new(
                    DiagnosticKind::NotFixtureable,
                    msg.clone(),
                ));
                self.placeholders.push(Placeholder::unsupported(&msg));
                default
            }
        }
    }
}

// ----------------------------------------------------------------------
// BodyBackend (handler/hook path)
// ----------------------------------------------------------------------

impl crate::interp::Backend for BodyBackend<'_> {
    fn ui_element(
        &mut self,
        kind: &str,
        _ctx: &Value,
        _props: Vec<(String, Value)>,
    ) -> Result<Value, InterpError> {
        unsupported_now(format!("element `{kind}` in handler/hook body"))
    }
    fn ui_context_child(
        &mut self,
        ctx: &Value,
        ordinal: u64,
        key: &Value,
    ) -> Result<Value, InterpError> {
        child_context(ctx, ordinal, key)
    }
    fn ui_context_keyed(&mut self, ctx: &Value, key: &Value) -> Result<Value, InterpError> {
        keyed_context(ctx, key)
    }
    fn ui_state_slot(&mut self, _ctx: &Value, _ordinal: u64) -> Result<(Value, bool), InterpError> {
        unsupported_now("state slot in handler/hook body".to_string())
    }
    fn ui_state_init(&mut self, _state: &Value, _value: Value) -> Result<(), InterpError> {
        unsupported_now("state init in handler/hook body".to_string())
    }
    fn ui_state_get(&mut self, state: &Value) -> Result<Value, InterpError> {
        state_get(self.store, state)
    }
    fn ui_state_set(&mut self, state: &Value, value: Value) -> Result<(), InterpError> {
        state_set(self.store, state, value)
    }
    fn ui_state_replace(&mut self, state: &Value, value: Value) -> Result<Value, InterpError> {
        state_replace(self.store, state, value)
    }
    fn ui_state_borrow(&mut self, state: &Value) -> Result<Value, InterpError> {
        state_borrow(self.store, state)
    }
    fn ui_state_update_read(&mut self, state: &Value) -> Result<Value, InterpError> {
        state_update_read(self.store, state)
    }
    fn ui_state_update_commit(&mut self, state: &Value, value: Value) -> Result<(), InterpError> {
        state_set(self.store, state, value)
    }
    fn ui_handler_new(&mut self, closure: Rc<ClosureVal>) -> Result<Value, InterpError> {
        let queue = Rc::clone(self.queue);
        let handle = self.handlers.new_erased(move |bytes| {
            queue.borrow_mut().push_back(PendingCall {
                closure: Rc::clone(&closure),
                args: vec![decode_event(bytes)],
            });
        });
        Ok(Value::Handler(handle))
    }
    fn ui_handler_call(&mut self, handle: u64, payload: Vec<u8>) -> Result<(), InterpError> {
        self.handlers.call(handle, &payload);
        Ok(())
    }
    fn ui_handler_clone(&mut self, handle: u64) -> Result<u64, InterpError> {
        Ok(self.handlers.retain(handle))
    }
    fn ui_handler_release(&mut self, handle: u64) -> Result<(), InterpError> {
        self.handlers.release(handle);
        Ok(())
    }
    fn ui_hook(
        &mut self,
        _kind: u8,
        _ctx: &Value,
        _closure: Rc<ClosureVal>,
    ) -> Result<(), InterpError> {
        unsupported_now("hook registration in handler/hook body".to_string())
    }
    fn render_begin(&mut self, _ctx: &Value) {}
    fn render_commit(&mut self, _ctx: &Value) {}
    fn render_abort(&mut self, _ctx: &Value) {}
    fn component_register(
        &mut self,
        _ctx: &Value,
        _body: MirFnId,
        _props: Vec<Value>,
    ) -> Result<(), InterpError> {
        Ok(())
    }
    fn extern_call(&mut self, symbol: &str, args: &[Value]) -> Result<Value, InterpError> {
        extern_call(self.mocks, &self.limits, symbol, args)
    }
}

// ----------------------------------------------------------------------
// Session
// ----------------------------------------------------------------------

fn default_value_of(program: &MirProgram, ty: nexa_mir::MirTyId) -> Value {
    use nexa_mir::MirTy;
    match program.types.get(ty).clone() {
        MirTy::Unit => Value::Unit,
        MirTy::Bool => Value::Bool(false),
        MirTy::I8 | MirTy::I16 | MirTy::I32 | MirTy::I64 | MirTy::Isize => Value::I64(0),
        MirTy::I128 => Value::I128(0),
        MirTy::U8 | MirTy::U16 | MirTy::U32 | MirTy::U64 | MirTy::Usize => Value::U64(0),
        MirTy::U128 => Value::U128(0),
        MirTy::F32 => Value::F32(0.0),
        MirTy::F64 => Value::F64(0.0),
        MirTy::Char => Value::Char('\0'),
        MirTy::Str => Value::Str(Rc::from("")),
        MirTy::String => Value::String(Rc::new(RefCell::new(String::new()))),
        MirTy::Vec(_) | MirTy::Array(_, _) => Value::Vec(Rc::new(RefCell::new(Vec::new()))),
        MirTy::Adt(_) => Value::Enum {
            discr: 0,
            fields: Rc::new(RefCell::new(Vec::new())),
        },
        _ => Value::Unit,
    }
}

/// The preview session: compile once, drive frames deterministically.
pub struct PreviewSession {
    shared: Rc<RefCell<Shared>>,
    runtime: UiRuntime,
    root_ctx: Context,
    root_fn: MirFnId,
    root_args: Vec<Value>,
    config: PreviewConfig,
    mode: Mode,
}

impl std::fmt::Debug for PreviewSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreviewSession")
            .field("root_component", &self.config.root_component)
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}

impl PreviewSession {
    /// Compile `source` through the shared frozen front end and prepare the
    /// session (no execution yet).
    pub fn compile(source: &str, config: PreviewConfig) -> Result<Self, Vec<PreviewDiagnostic>> {
        let mut sources = nexa_source::SourceMap::new();
        let file = sources.add_file("preview.nx", source);
        let parsed = nexa_parser::parse(file, source, nexa_ast::Surface::Mixed);
        if !parsed.diagnostics.is_empty() {
            return Err(parsed.diagnostics.iter().map(compile_diag).collect());
        }
        let unit = nexa_sema::model::SourceUnit {
            file,
            module_path: Vec::new(),
            program: parsed.program.clone(),
        };
        let analysis = nexa_sema::analyze_full(vec![unit], &mut sources, nexa_ast::Surface::Mixed);
        if analysis
            .diagnostics
            .iter()
            .any(|d| d.severity == nexa_diag::Severity::Error)
        {
            return Err(analysis.diagnostics.iter().map(compile_diag).collect());
        }
        let (hir, hir_diags) = nexa_hir::lower_to_hir(&analysis);
        let (mir, mir_diags) = nexa_mir::lower_to_mir(&hir);
        let mut errors: Vec<PreviewDiagnostic> = hir_diags
            .iter()
            .chain(mir_diags.iter())
            .map(compile_diag)
            .collect();
        errors.retain(|d| d.kind == DiagnosticKind::Compile);
        if !errors.is_empty() {
            return Err(errors);
        }
        let program = Rc::new(mir);

        let root_fn = program
            .functions
            .iter()
            .find(|f| f.source_name == config.root_component)
            .map(|f| f.id)
            .ok_or_else(|| {
                vec![PreviewDiagnostic::new(
                    DiagnosticKind::InvalidStateOrInput,
                    format!(
                        "InvalidStateOrInput: root component `{}` not found",
                        config.root_component
                    ),
                )]
            })?;

        // State member names per component (AST declaration order).
        let mut state_members = BTreeMap::new();
        for item in &parsed.program.items {
            if let nexa_ast::ItemKind::Component(decl) = &item.kind
                && let nexa_ast::ComponentBody::Full(body) = &decl.body
            {
                let names = body
                    .members
                    .iter()
                    .filter_map(|m| match m {
                        nexa_ast::ComponentMember::State(s) => Some(s.name.clone()),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                state_members.insert(decl.name.clone(), names);
            }
        }

        let mut fixture_values = BTreeMap::new();
        if let Some(fixture) = &config.fixture {
            for (member, value) in &fixture.states {
                fixture_values.insert((fixture.component.clone(), member.clone()), value.clone());
            }
        }

        let mode = if config.fixture.is_some() || config.mocks.has_mocks() {
            Mode::Mocked
        } else {
            Mode::Interpreted
        };

        let core = InterpCore::new(Rc::clone(&program), LimitCounters::new(config.budgets));
        let handlers = HandlerTable::new();
        let shared = Rc::new(RefCell::new(Shared {
            core,
            store: StateStore::new(),
            queue: Rc::new(RefCell::new(VecDeque::new())),
            diagnostics: Vec::new(),
            placeholders: Vec::new(),
            component_names: BTreeMap::new(),
            state_members,
            fixture_values,
            mocks: config.mocks.clone(),
            handlers,
            frames_used: 0,
            events_used: 0,
        }));

        // Root props: JSON literals → values by declared param shapes.
        let root_fn_decl = program
            .functions
            .iter()
            .find(|f| f.id == root_fn)
            .expect("root fn");
        let mut root_args = vec![Value::Context(Context::root())];
        let prop_params = &root_fn_decl.locals[2..1 + root_fn_decl.arg_count];
        if config.root_props.len() != prop_params.len() {
            return Err(vec![PreviewDiagnostic::new(
                DiagnosticKind::InvalidStateOrInput,
                format!(
                    "InvalidStateOrInput: root props: {} passed, component declares {}",
                    config.root_props.len(),
                    prop_params.len()
                ),
            )]);
        }
        for ((name, json), decl) in config.root_props.iter().zip(prop_params.iter()) {
            let template = default_value_of(&program, decl.ty);
            let value = json_to_value_like(json, &template).ok_or_else(|| {
                vec![PreviewDiagnostic::new(
                    DiagnosticKind::NotFixtureable,
                    format!(
                        "NotFixtureable: root prop `{name}` cannot be expressed in the \
                         JSON v1 codec (OQ-UI-23)"
                    ),
                )]
            })?;
            // Ref/mut-ref params arrive as caller-made references (the
            // composition convention); root props wrap the literal the same
            // way.
            let value = if matches!(
                program.types.get(decl.ty),
                nexa_mir::MirTy::Ref(_) | nexa_mir::MirTy::MutRef(_)
            ) {
                Value::Ref(Addr::Cell {
                    cell: Rc::new(RefCell::new(value)),
                    projections: Vec::new(),
                })
            } else {
                value
            };
            root_args.push(value);
        }

        Ok(Self {
            shared,
            runtime: UiRuntime::new(),
            root_ctx: Context::root(),
            root_fn,
            root_args,
            config,
            mode,
        })
    }

    /// Initial render: register + render the root, commit the tree, advance
    /// `ticks` frames. Returns the artifact (frame text filled by the TUI
    /// adapter).
    pub fn render(&mut self, ticks: u64) -> PreviewArtifact {
        let root_ctx = self.root_ctx.clone();
        let root_fn = self.root_fn;
        let root_args = self.root_args.clone();
        let shared_rc = Rc::clone(&self.shared);

        self.runtime.component_register(&root_ctx, move |rt, _ctx| {
            run_render(&shared_rc, rt, root_fn, root_args.clone())
        });

        let node = self.runtime.render_component(&root_ctx);
        if let Some(node) = node {
            self.runtime.tree_set_root(&root_ctx, node);
        }
        self.drain_queue();
        self.tick(ticks)
    }

    /// Dispatch one preview event at the element identified by `target`,
    /// then advance `ticks_per_event` frames.
    pub fn dispatch_event(
        &mut self,
        target: Context,
        kind: &str,
        payload_json: &str,
    ) -> PreviewArtifact {
        {
            let mut shared = self.shared.borrow_mut();
            shared.events_used += 1;
            let over = shared.events_used > self.config.budgets.events;
            let consumed = shared.events_used;
            if over {
                shared.push_diag(
                    DiagnosticKind::LimitExceeded,
                    format!(
                        "PreviewLimitExceeded: events budget {} consumed {}",
                        self.config.budgets.events, consumed
                    ),
                );
                drop(shared);
                return self.artifact_now();
            }
        }
        let ev = Event {
            target,
            kind: kind.to_string(),
            payload: payload_json.as_bytes().to_vec(),
            value_drop: None,
        };
        self.runtime.event_dispatch(ev);
        self.drain_queue();
        let ticks = self.config.ticks_per_event;
        self.tick(ticks)
    }

    fn drain_queue(&mut self) {
        loop {
            let pending = self.shared.borrow_mut().queue.borrow_mut().pop_front();
            let Some(pending) = pending else { break };
            let mut shared = self.shared.borrow_mut();
            let result = {
                let Shared {
                    core,
                    store,
                    queue,
                    mocks,
                    handlers,
                    ..
                } = &mut *shared;
                let mut backend = BodyBackend {
                    store,
                    queue,
                    mocks,
                    handlers,
                    limits: Rc::clone(&core.limits),
                };
                core.call_closure(&mut backend, &pending.closure, pending.args)
            };
            if let Err(e) = result {
                let Shared {
                    diagnostics,
                    placeholders,
                    ..
                } = &mut *shared;
                shared_diag(diagnostics, placeholders, e);
            }
        }
    }

    /// Advance `ticks` frame ticks (schedule-compute/execute).
    pub fn tick(&mut self, ticks: u64) -> PreviewArtifact {
        for _ in 0..ticks {
            let mut hit_limit = false;
            {
                let mut shared = self.shared.borrow_mut();
                shared.frames_used += 1;
                let over = shared.frames_used > self.config.budgets.frames;
                let consumed = shared.frames_used;
                if over {
                    shared.push_diag(
                        DiagnosticKind::LimitExceeded,
                        format!(
                            "PreviewLimitExceeded: frames budget {} consumed {}",
                            self.config.budgets.frames, consumed
                        ),
                    );
                    hit_limit = true;
                }
            }
            if hit_limit {
                break;
            }
            self.runtime.schedule_execute();
            self.drain_queue();
        }
        self.artifact_now()
    }

    /// Read-only accessor to the runtime's committed tree (tests/inspector).
    #[must_use]
    pub fn tree_root(&self) -> Option<&Node> {
        self.runtime.tree_root()
    }

    /// The root context (for event targeting in tests).
    #[must_use]
    pub fn root_ctx(&self) -> &Context {
        &self.root_ctx
    }

    fn artifact_now(&mut self) -> PreviewArtifact {
        let shared = self.shared.borrow_mut();
        let (diagnostics, placeholders) = (shared.diagnostics.clone(), shared.placeholders.clone());
        let incomplete = diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::LimitExceeded);
        let mut provenance = Provenance::new(self.mode);
        provenance.viewport_width = self.config.viewport.0;
        provenance.viewport_height = self.config.viewport.1;
        provenance.dir = self.config.dir.clone();
        provenance.limits_profile = self.config.budgets.profile();
        provenance.engine_versions = vec![("nexa-ui".to_string(), "9G".to_string())];
        provenance.incomplete = incomplete;
        if let Some(fixture) = &self.config.fixture {
            provenance.fixture_inputs.push(fixture.input_ref());
        }
        // Determinism key over the run's inputs (§6.3): source identity is
        // folded in by the caller-visible config + the run's input set.
        let mut inputs = Vec::new();
        inputs.extend_from_slice(self.config.root_component.as_bytes());
        inputs.extend_from_slice(self.mode.as_str().as_bytes());
        if let Some(fixture) = &self.config.fixture {
            inputs.extend_from_slice(fixture.to_value().to_json_string().as_bytes());
        }
        for (name, value) in &self.config.root_props {
            inputs.extend_from_slice(name.as_bytes());
            inputs.extend_from_slice(value.to_json_string().as_bytes());
        }
        inputs.extend_from_slice(self.config.viewport.0.to_le_bytes().as_slice());
        inputs.extend_from_slice(self.config.viewport.1.to_le_bytes().as_slice());
        inputs.extend_from_slice(self.config.dir.as_bytes());
        inputs.extend_from_slice(&(self.config.ticks_per_event).to_le_bytes());
        inputs.extend_from_slice(&(self.config.budgets.steps).to_le_bytes());
        inputs.extend_from_slice(&(self.config.budgets.depth).to_le_bytes());
        provenance.seal(&inputs);
        let frame = crate::tui::render_frame(
            self.runtime.tree_root(),
            self.config.viewport,
            &self.config.dir,
            &placeholders,
        );
        let inspector = crate::inspector::StateSnapshot {
            components: shared
                .component_names
                .iter()
                .map(|(path, name)| crate::inspector::ComponentSnapshot {
                    name: name.clone(),
                    path: path
                        .iter()
                        .map(|(slot, key)| format!("{slot}:{key:?}"))
                        .collect::<Vec<_>>()
                        .join(","),
                    states: shared
                        .state_members
                        .get(name)
                        .map(|members| {
                            members
                                .iter()
                                .enumerate()
                                .map(|(ordinal, member)| {
                                    let value = shared
                                        .store
                                        .slots
                                        .get(&(path.clone(), ordinal as u64))
                                        .and_then(|i| shared.store.handles.get(*i))
                                        .map(|h| {
                                            let SlotVal(current) = h.get();
                                            crate::inspector::value_to_json(
                                                &shared.store.values[current as usize],
                                            )
                                        })
                                        .unwrap_or(Json::Null);
                                    (member.clone(), value)
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                })
                .collect(),
        }
        .to_value();
        PreviewArtifact {
            root: self.runtime.tree_root().cloned(),
            frame,
            provenance,
            diagnostics,
            placeholders,
            inspector,
        }
    }
}

fn compile_diag(d: &nexa_diag::Diagnostic) -> PreviewDiagnostic {
    PreviewDiagnostic::new(
        DiagnosticKind::Compile,
        format!("{}: {}", d.code, d.message),
    )
}

fn shared_diag(
    diagnostics: &mut Vec<PreviewDiagnostic>,
    placeholders: &mut Vec<Placeholder>,
    e: InterpError,
) {
    let (kind, message) = match &e {
        InterpError::Limit(l) => (
            DiagnosticKind::LimitExceeded,
            format!(
                "PreviewLimitExceeded: {} budget {} consumed {}",
                l.category.as_str(),
                l.budget,
                l.consumed
            ),
        ),
        InterpError::Unsupported(what) => (
            DiagnosticKind::UnsupportedInPreview,
            format!("UnsupportedInPreview: {what}"),
        ),
        InterpError::MockMiss(symbol) => (
            DiagnosticKind::MockNotConfigured,
            format!("MockNotConfigured: external call `{symbol}` has no declared mock"),
        ),
        InterpError::Runtime(msg) => (
            DiagnosticKind::Runtime,
            format!("PreviewRuntimeError: {msg}"),
        ),
    };
    diagnostics.push(PreviewDiagnostic::new(kind, message.clone()));
    placeholders.push(match kind {
        DiagnosticKind::LimitExceeded => Placeholder::limit("budget"),
        DiagnosticKind::Runtime => Placeholder::error(&message),
        _ => Placeholder::unsupported(&message),
    });
}

/// Run one component body through the interpreter with the render backend.
fn run_render(
    shared_rc: &Rc<RefCell<Shared>>,
    rt: &mut UiRuntime,
    body: MirFnId,
    args: Vec<Value>,
) -> Option<Node> {
    let mut shared = shared_rc.borrow_mut();
    let Shared {
        core,
        store,
        queue,
        diagnostics,
        placeholders,
        component_names,
        state_members,
        fixture_values,
        mocks,
        ..
    } = &mut *shared;
    let mut backend = EngineBackend {
        rt,
        shared_rc,
        program: Rc::clone(&core.program),
        store,
        queue,
        diagnostics,
        placeholders,
        component_names,
        state_members,
        fixture_values,
        mocks,
        limits: Rc::clone(&core.limits),
    };
    match core.call_fn(&mut backend, body, args) {
        Ok(Value::Node(node)) => Some(node),
        Ok(_) => None,
        Err(e) => {
            shared_diag(backend.diagnostics, backend.placeholders, e);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    // Engine integration tests live in tests/engine_session.rs (step 4).
}
