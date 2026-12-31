//! # Nexa UI runtime (`nxr-ui`, Rust surface)
//!
//! Rust implementation of the `ui::*` runtime builtins that
//! `docs/ui/UI_LANGUAGE.md` §9.3's desugaring emits, plus inspection of the
//! resulting node tree. This crate is the host-side mirror of the C ABI that
//! the compiler targets — the same two-layer split as `runtime/nxr-core`
//! (C ABI consumed by generated code) versus `runtime/nexa-runtime-core`
//! (Rust surface), documented in `docs/runtime/RUNTIME_API.md`:
//!
//! * **C ABI** (`runtime/nexa-ui/nxr_ui.{h,c}`): embedded into generated C by
//!   `nexa-codegen-c`; the normative artifact-facing implementation.
//! * **Rust surface** (this crate): safe-Rust host API, unit-tested here and
//!   usable by tooling (tests, preview drivers). It includes committed-tree
//!   construction, state/dependency tracking, scheduling and handler/hook
//!   lifecycle APIs, plus the pure 9C layout module in [`layout`].
//!
//! ## Scope (Phase 09)
//!
//! The Rust surface implements the runtime's state and reactive scheduling
//! paths, along with node inspection, context paths, keys, handler storage,
//! lifecycle hooks, and the in-house fixed-point layout pass. It does not
//! implement rendering (9D) or generated-C lifecycle/event dispatch. The C
//! ABI remains tree-only; it does not expose a layout or rendering call.
//! Handler and hook tables can be invoked explicitly through this Rust host
//! API; OQ-UI-16's erased escaping-closure representation is resolved by
//! ADR-0020.

use std::any::Any;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::rc::Rc;

/// Pure fixed-point layout engine, canonical IR, and deterministic text
/// metrics for 9C.
pub mod layout;

/// Production text pipeline: bundled fonts, shaping, wrapping, and the
/// `ShapedText` output for 9D (Phase 09 9E).
pub mod text;

/// Graphics primitives: colour model, paint tokens, theme tables, inset
/// decoration, and image/vector-asset policy (Phase 09 9E).
pub mod graphics;

/// Accessibility: Semantics IR v1 and the focus model (Phase 09 9E).
pub mod a11y;

/// Rendering architecture: Scene builder, display list, renderer interface,
/// hit-testing, and input dispatch (Phase 09 9D).
pub mod render;

/// Navigation stack and deterministic animation timing (Phase 09 9F).
pub mod nav;

/// Android platform integration: lifecycle mapping and project generation (Phase 09 9G).
pub mod android;

/// Handle value crossing the C ABI (`uint64_t`); 0 is the null handle.
pub type Handle = u64;

/// One named element property value (mirrors `nx_ui_prop`).
#[derive(Clone, Debug, PartialEq)]
pub enum PropValue {
    /// Omitted `Option<T>` property.
    None,
    /// `str` / `String` property.
    Str(String),
    /// `F32` property.
    F32(f32),
    /// `F64` property.
    F64(f64),
    /// Signed integer property.
    I64(i64),
    /// Unsigned integer property.
    U64(u64),
    /// `Bool` property.
    Bool(bool),
    /// Enum tag property (`Align`, `Axis`, `TextRole`, …).
    U32(u32),
    /// `Vec<ui::Node>` property (the `children` property of container
    /// elements); extracted into [`Node::children`] by
    /// [`UiRuntime::element`], exactly as `nx_ui_element` does.
    Nodes(Vec<Node>),
    /// `Handler<E>` property value (see [`PropValue::handle_display`]).
    Handler(Handle),
    /// `State<T>` property value (see [`PropValue::handle_display`]).
    State(Handle),
}

impl PropValue {
    /// Rendered handle label (`<handler#N>` / `<state#N>`), or `None`.
    #[must_use]
    pub fn handle_display(&self) -> Option<String> {
        match self {
            Self::Handler(h) => Some(format!("<handler#{h}>")),
            Self::State(h) => Some(format!("<state#{h}>")),
            _ => None,
        }
    }
}

/// Instance identity: the path of `(slot, key)` frames from the root
/// (§4.6 / §9.3.2). Two contexts are equal iff their paths are equal.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Context {
    path: Vec<(u64, Key)>,
}

impl Context {
    /// The empty root context (what a future `ui::run` host would create).
    #[must_use]
    pub fn root() -> Self {
        Self::default()
    }

    /// `__ctx.child(slot, key)` (§9.3.2): the frame an element runs under.
    #[must_use]
    pub fn child(&self, slot: u64, key: Key) -> Self {
        let mut path = self.path.clone();
        path.push((slot, key));
        Self { path }
    }

    /// `__ctx.keyed(k)` (§9.3.3): the per-iteration frame of a keyed `for`.
    #[must_use]
    pub fn keyed(&self, key: Key) -> Self {
        let mut path = self.path.clone();
        path.push((0, key));
        Self { path }
    }

    /// The frame path of this context (for tests and identity inspection).
    #[must_use]
    pub fn path(&self) -> &[(u64, Key)] {
        &self.path
    }

    /// Distance of this context from the root in frames (root = 0, its
    /// children = 1, …).  An ancestor always has a strictly smaller depth
    /// than its descendants (STATE_MODEL §5 / 9B.3c-1).
    #[must_use]
    pub fn depth(&self) -> usize {
        self.path.len()
    }

    /// True when `self` is a **proper** ancestor of `other`: `self`'s frame
    /// path is a strict prefix of `other`'s (STATE_MODEL §5 parent chain).
    /// A context is not its own ancestor.
    #[must_use]
    pub fn is_ancestor_of(&self, other: &Context) -> bool {
        self.path.len() < other.path.len() && other.path.starts_with(&self.path)
    }
}

/// A list key (§4.6). Values follow `nxr_ui.c` so both surfaces agree:
/// `none = 0`, `index(i) = (i+1) * 2654435761`, FNV-1a for `from_*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key(u64);

impl Key {
    /// `ui::Key::none()`.
    #[must_use]
    pub fn none() -> Self {
        Self(0)
    }

    /// `ui::Key::index(i)` — the unkeyed-loop counter key (§9.3.3).
    #[must_use]
    pub fn index(index: u64) -> Self {
        Self(nonzero((index.wrapping_add(1)).wrapping_mul(2_654_435_761)))
    }

    /// `ui::Key::from(v)` for integer keys.
    #[must_use]
    pub fn from_i64(value: i64) -> Self {
        // FNV-1a-style seed; digit groups are cosmetic — the value must stay
        // bit-identical to the C surface's `nx_ui_key_from_i64` constant.
        let mut h: u64 = 1_469_598_103_934_665_603;
        h ^= value as u64;
        h = h.wrapping_mul(1_099_511_628_211);
        Self(nonzero(h))
    }

    /// `ui::Key::from(v)` for string keys (FNV-1a over the bytes).
    // Clippy `should_implement_trait`: kept as an inherent constructor because
    // its name mirrors the C ABI (`nx_ui_key_from_str`) and it cannot fail;
    // `std::str::FromStr` would force a `Result` at every call site. Renaming or
    // trait-ifying is deferred (hygiene F-04 extension, documented allow).
    #[allow(clippy::should_implement_trait)]
    #[must_use]
    pub fn from_str(value: &str) -> Self {
        let mut h: u64 = 1_469_598_103_934_665_603;
        for byte in value.as_bytes() {
            h ^= u64::from(*byte);
            h = h.wrapping_mul(1_099_511_628_211);
        }
        Self(nonzero(h))
    }

    /// Raw key value (stable across the Rust and C surfaces).
    #[must_use]
    pub fn raw(self) -> u64 {
        self.0
    }
}

fn nonzero(k: u64) -> u64 {
    if k == 0 { 1 } else { k }
}

/// An element or fragment node of the tree (§4.7 `ui::Node`).
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// Element kind (`"Text"`, `"Column"`, `"Fragment"`, …).
    pub kind: String,
    /// The `(slot, key)` frame the element was built under (§9.3.2).
    pub ctx: Context,
    /// Properties in declaration order; a `Nodes` property named
    /// `children` is retained for parity with the C surface (the dump
    /// skips it and prints [`Node::children`] nested instead).
    pub props: Vec<(String, PropValue)>,
    /// Children extracted from the `children` property.
    pub children: Vec<Node>,
}

impl Node {
    /// Number of nodes in this subtree (1 for a leaf).
    #[must_use]
    pub fn count(&self) -> usize {
        1 + self.children.iter().map(Self::count).sum::<usize>()
    }

    /// First node in this subtree (pre-order) with the given kind.
    #[must_use]
    pub fn find(&self, kind: &str) -> Option<&Node> {
        if self.kind == kind {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(kind))
    }

    /// Indented recursive render in the same format as `nx_ui_dump`.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        self.render_into(&mut out, 0);
        out
    }

    fn render_into(&self, out: &mut String, depth: usize) {
        for _ in 0..depth {
            out.push_str("  ");
        }
        let _ = write!(out, "{}(", self.kind);
        let mut first = true;
        for (name, value) in &self.props {
            if matches!(value, PropValue::Nodes(_)) {
                continue;
            }
            if !first {
                out.push_str(", ");
            }
            first = false;
            let _ = write!(out, "{name}: {}", render_value(value));
        }
        out.push_str(")\n");
        for child in &self.children {
            child.render_into(out, depth + 1);
        }
    }
}

fn render_value(value: &PropValue) -> String {
    match value {
        PropValue::None => "<none>".into(),
        PropValue::Str(s) => format!("\"{s}\""),
        PropValue::F32(f) => format_f64(f64::from(*f)),
        PropValue::F64(f) => format_f64(*f),
        PropValue::I64(v) => v.to_string(),
        PropValue::U64(v) => v.to_string(),
        PropValue::Bool(b) => b.to_string(),
        PropValue::U32(v) => v.to_string(),
        PropValue::Nodes(_) => String::new(),
        PropValue::Handler(_) | PropValue::State(_) => value
            .handle_display()
            .expect("handle_display covers handler/state"),
    }
}

fn format_f64(v: f64) -> String {
    // Rust's Display for floats already matches C's `%g` for the values
    // tests care about (`4.0` prints as `4`, `0.5` as `0.5`).
    format!("{v}")
}

/// Concrete component-instance key used by the Rust dependency graph.
/// `Context` retains the complete `(slot, key)` path.
pub type ComponentInstanceId = Context;

/// Logical state-slot identity: the owning instance path and slot ordinal.
/// The C mirror uses an arena-stable state handle for the same identity.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StateId {
    pub context: Context,
    pub ordinal: u64,
}

impl StateId {
    #[must_use]
    pub fn new(context: Context, ordinal: u64) -> Self {
        Self { context, ordinal }
    }
}

#[derive(Debug)]
struct RenderFrame {
    ctx: ComponentInstanceId,
    reads: BTreeSet<StateId>,
}

#[derive(Debug, Default)]
struct DependencyInner {
    /// Source of truth: committed reads keyed by component instance.
    reads: BTreeMap<ComponentInstanceId, BTreeSet<StateId>>,
    /// Derived reverse index: state slot to observing component instances.
    readers: BTreeMap<StateId, BTreeSet<ComponentInstanceId>>,
    /// Pending owner contexts, deduplicated until a future scheduler takes
    /// them at render-attempt start (STATE_MODEL §5.1).
    dirty: BTreeSet<ComponentInstanceId>,
    /// Independent temporary read sets for nested component renders.
    render_stack: Vec<RenderFrame>,
}

/// Host-side mirror of the C runtime's bidirectional dependency graph.
/// Clones share the same graph, which lets each `State<T>` handle record into
/// the render context belonging to its `UiRuntime`.
#[derive(Clone, Default)]
pub struct DependencyTable {
    inner: Rc<RefCell<DependencyInner>>,
}

impl std::fmt::Debug for DependencyTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = self.inner.borrow();
        f.debug_struct("DependencyTable")
            .field("components", &inner.reads.len())
            .field("states", &inner.readers.len())
            .field("dirty", &inner.dirty.len())
            .field("active_renders", &inner.render_stack.len())
            .finish()
    }
}

impl DependencyTable {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Start an independent temporary read set for `ctx`.
    pub fn render_begin(&self, ctx: &Context) {
        let mut inner = self.inner.borrow_mut();
        assert!(
            !inner.render_stack.iter().any(|frame| &frame.ctx == ctx),
            "recursive render for the same component"
        );
        inner.render_stack.push(RenderFrame {
            ctx: ctx.clone(),
            reads: BTreeSet::new(),
        });
    }

    /// Commit the top render's reads, replacing stale forward and reverse
    /// edges. The previous committed set remains unchanged on abort.
    pub fn render_commit(&self, ctx: &Context) {
        let mut inner = self.inner.borrow_mut();
        assert!(
            inner
                .render_stack
                .last()
                .is_some_and(|frame| &frame.ctx == ctx),
            "render commit without matching begin"
        );
        let frame = inner.render_stack.pop().expect("checked render frame");
        let next = frame.reads;
        let old = inner.reads.remove(ctx).unwrap_or_default();

        for old_id in &old {
            if next.contains(old_id) {
                continue;
            }
            let remove_entry = if let Some(readers) = inner.readers.get_mut(old_id) {
                readers.remove(ctx);
                readers.is_empty()
            } else {
                false
            };
            if remove_entry {
                inner.readers.remove(old_id);
            }
        }
        for id in &next {
            inner
                .readers
                .entry(id.clone())
                .or_default()
                .insert(ctx.clone());
        }
        inner.reads.insert(ctx.clone(), next);
    }

    /// Discard the top render's temporary reads without changing the graph.
    pub fn render_abort(&self, ctx: &Context) {
        let mut inner = self.inner.borrow_mut();
        assert!(
            inner
                .render_stack
                .last()
                .is_some_and(|frame| &frame.ctx == ctx),
            "render abort without matching begin"
        );
        inner.render_stack.pop();
    }

    /// Record a whole-slot read in the innermost active render, if any.
    pub fn record_read(&self, id: &StateId) {
        let mut inner = self.inner.borrow_mut();
        if let Some(frame) = inner.render_stack.last_mut() {
            frame.reads.insert(id.clone());
        }
    }

    #[must_use]
    pub fn read_set(&self, ctx: &Context) -> BTreeSet<StateId> {
        self.inner
            .borrow()
            .reads
            .get(ctx)
            .cloned()
            .unwrap_or_default()
    }

    #[must_use]
    pub fn reader_set(&self, id: &StateId) -> BTreeSet<ComponentInstanceId> {
        self.inner
            .borrow()
            .readers
            .get(id)
            .cloned()
            .unwrap_or_default()
    }

    #[must_use]
    pub fn read_count(&self, ctx: &Context) -> usize {
        self.inner.borrow().reads.get(ctx).map_or(0, BTreeSet::len)
    }

    #[must_use]
    pub fn has_read(&self, ctx: &Context, id: &StateId) -> bool {
        self.inner
            .borrow()
            .reads
            .get(ctx)
            .is_some_and(|reads| reads.contains(id))
    }

    #[must_use]
    pub fn reader_count(&self, id: &StateId) -> usize {
        self.inner.borrow().readers.get(id).map_or(0, BTreeSet::len)
    }

    #[must_use]
    pub fn has_reader(&self, id: &StateId, ctx: &Context) -> bool {
        self.inner
            .borrow()
            .readers
            .get(id)
            .is_some_and(|readers| readers.contains(ctx))
    }

    /// Whether `ctx` is pending in the owner-dirty set.
    #[must_use]
    pub fn dirty_is_dirty(&self, ctx: &Context) -> bool {
        self.inner.borrow().dirty.contains(ctx)
    }

    /// Snapshot of pending dirty component identities. Taking a snapshot does
    /// not consume entries; `dirty_take` models §5's removal at render-attempt
    /// start.
    #[must_use]
    pub fn dirty_components(&self) -> BTreeSet<ComponentInstanceId> {
        self.inner.borrow().dirty.clone()
    }

    /// Number of distinct pending dirty component identities.
    #[must_use]
    pub fn dirty_count(&self) -> usize {
        self.inner.borrow().dirty.len()
    }

    /// Remove `ctx` when its render attempt begins; false means it was not
    /// pending. A later write can insert it again for a subsequent tick.
    pub fn dirty_take(&self, ctx: &Context) -> bool {
        self.inner.borrow_mut().dirty.remove(ctx)
    }

    fn mark_dirty(&self, ctx: &Context) {
        self.inner.borrow_mut().dirty.insert(ctx.clone());
    }

    /// Compute the re-render schedule for the next host frame tick
    /// (STATE_MODEL §5 / 9B.3c-1).
    ///
    /// Pure logic over a snapshot of the pending owner-dirty set, the
    /// committed reader index, and context paths: it mutates nothing and
    /// makes no render calls (execution is 9B.3c-2).
    ///
    /// The schedule contains every pending dirty owner, plus each committed
    /// reader of a slot owned by a dirty owner that parent reconciliation
    /// does not already reach (no proper ancestor in the
    /// dirty-union-candidate set).  Ordering is deterministic tree order:
    /// ascending [`Context::depth`] (parents before children), ties broken
    /// by context path order.
    #[must_use]
    pub fn schedule_compute(&self) -> Vec<ComponentInstanceId> {
        let inner = self.inner.borrow();
        let relevant: BTreeSet<ComponentInstanceId> = inner
            .dirty
            .iter()
            .chain(
                inner
                    .readers
                    .iter()
                    .filter(|(id, _)| inner.dirty.contains(&id.context))
                    .flat_map(|(_, readers)| readers.iter()),
            )
            .cloned()
            .collect();

        let mut entries: Vec<ComponentInstanceId> = relevant
            .iter()
            .filter(|ctx| {
                // Dirty owners always appear; a reader candidate appears
                // only when parent reconciliation does not already reach it.
                inner.dirty.contains(*ctx)
                    || !relevant.iter().any(|ancestor| ancestor.is_ancestor_of(ctx))
            })
            .cloned()
            .collect();
        entries.sort_by(|a, b| a.depth().cmp(&b.depth()).then_with(|| a.cmp(b)));
        entries
    }

    fn assert_write_allowed(&self) {
        assert!(
            self.inner.borrow().render_stack.is_empty(),
            "state written during render"
        );
    }

    /// Remove a component's committed edges. Active renders are rejected so
    /// cleanup cannot invalidate an in-flight temporary set.
    pub fn remove_component(&self, ctx: &Context) {
        let mut inner = self.inner.borrow_mut();
        assert!(
            !inner.render_stack.iter().any(|frame| &frame.ctx == ctx),
            "cannot remove a component during its render"
        );
        inner.reads.remove(ctx);
        inner.dirty.remove(ctx);
        for readers in inner.readers.values_mut() {
            readers.remove(ctx);
        }
        inner.readers.retain(|_, readers| !readers.is_empty());
    }

    /// Remove a slot from every committed and in-flight read set and discard
    /// its reverse index. This is graph cleanup, not payload destruction.
    pub fn remove_state(&self, id: &StateId) {
        let mut inner = self.inner.borrow_mut();
        for reads in inner.reads.values_mut() {
            reads.remove(id);
        }
        for frame in &mut inner.render_stack {
            frame.reads.remove(id);
        }
        inner.readers.remove(id);
    }
}

/// Lifecycle hook kinds (§2.8 / §9.3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HookKind {
    /// `on mount`.
    Mount,
    /// `on update`.
    Update,
    /// `on unmount`.
    Unmount,
}

/// Per-instance state handle (§6.2 `State<T>`), a copyable handle to a
/// cell created by [`UiRuntime::state_slot`].
pub struct State<T> {
    cell: Rc<RefCell<StateCell<T>>>,
    id: StateId,
    dependencies: DependencyTable,
}

impl<T> std::fmt::Debug for State<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("strong_count", &Rc::strong_count(&self.cell))
            .finish()
    }
}

/// Internal storage of one state slot.
struct StateCell<T> {
    value: Option<T>,
    fresh: bool,
    destroyed: bool,
}

impl<T> StateCell<T> {
    fn assert_alive(&self) {
        assert!(!self.destroyed, "state slot after unmount (destroyed)");
    }

    fn get_ref(&self) -> &T {
        self.assert_alive();
        self.value.as_ref().expect("live state slot holds a value")
    }

    fn get_mut(&mut self) -> &mut T {
        self.assert_alive();
        self.value.as_mut().expect("live state slot holds a value")
    }
}

impl<T> Clone for State<T> {
    fn clone(&self) -> Self {
        Self {
            cell: Rc::clone(&self.cell),
            id: self.id.clone(),
            dependencies: self.dependencies.clone(),
        }
    }
}

impl<T> State<T> {
    /// Logical identity of this slot for dependency inspection.
    #[must_use]
    pub fn state_id(&self) -> &StateId {
        &self.id
    }
}

impl<T: Clone> State<T> {
    /// `state.get()` (§6.2). During render this records the whole slot in
    /// the innermost component's temporary read set.
    #[must_use]
    pub fn get(&self) -> T {
        let value = self.cell.borrow().get_ref().clone();
        self.dependencies.record_read(&self.id);
        value
    }

    /// `state.get_clone()` records the same whole-slot dependency as `get`
    /// and returns an independent `Clone` result.
    #[must_use]
    pub fn get_clone(&self) -> T {
        self.get()
    }

    /// Whether this slot was created since the last call — mirrors
    /// `nx_ui_state_is_fresh`, consumed by generated code to run the
    /// initializer thunk exactly once (§9.3.1).
    pub fn take_fresh(&self) -> bool {
        let mut cell = self.cell.borrow_mut();
        cell.assert_alive();
        let was = cell.fresh;
        cell.fresh = false;
        was
    }
}

impl<T: Copy> State<T> {
    /// Keep the exclusive borrow alive throughout the synchronous callback,
    /// then mark the owning component dirty once after normal completion.
    pub fn update(&self, mut f: impl FnMut(&mut T)) {
        self.dependencies.assert_write_allowed();
        f(self.cell.borrow_mut().get_mut());
        self.dependencies.mark_dirty(&self.id.context);
    }
}

impl<T> State<T> {
    /// `state.set(v)` (§6.2): replace the value immediately and mark the
    /// owning component dirty, regardless of equality.
    pub fn set(&self, value: T) {
        self.dependencies.assert_write_allowed();
        *self.cell.borrow_mut().get_mut() = value;
        self.dependencies.mark_dirty(&self.id.context);
    }

    /// `state.replace(v)` (§3.1–3.2): swap the value, return the old owned
    /// value, and mark the owner dirty unconditionally.
    pub fn replace(&self, value: T) -> T {
        self.dependencies.assert_write_allowed();
        let old = std::mem::replace(self.cell.borrow_mut().get_mut(), value);
        self.dependencies.mark_dirty(&self.id.context);
        old
    }

    /// `state.with(f)` (§3.1–3.2): lend a synchronous shared borrow and
    /// return the closure's owned result. During render the whole slot is
    /// recorded before the synchronous callback runs. The `RefCell` borrow
    /// remains active for the call, so nested reads/with calls are allowed
    /// while a same-slot `set` panics just as it does in the C runtime.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let cell = self.cell.borrow();
        let value = cell.get_ref();
        self.dependencies.record_read(&self.id);
        f(value)
    }
}

/// Event handler handle (§7.3 `Handler<E>`): an escaping closure stored by
/// `ui::Handler::new` (rule H, §9.3.5).
#[derive(Clone)]
pub struct Handler<E> {
    id: Handle,
    f: Rc<dyn Fn(E)>,
}

impl<E> std::fmt::Debug for Handler<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Handler").field("id", &self.id).finish()
    }
}

impl<E> Handler<E> {
    /// Store `f` as the handler, returning its handle (mirrors
    /// `nx_ui_handler_new`). The closure is stored, never dropped.
    #[must_use]
    pub fn new<F: Fn(E) + 'static>(f: F, id: Handle) -> Self {
        Self { id, f: Rc::new(f) }
    }

    /// Handle value for packing into a `Handler` property.
    #[must_use]
    pub fn id(&self) -> Handle {
        self.id
    }

    /// Invoke the stored closure. Only reachable from Rust host code —
    /// generated C has no dispatch path yet (OQ-UI-16 stays open).
    pub fn call(&self, event: E) {
        (self.f)(event);
    }
}

/// Packed handler handle — the Rust mirror of the C `nx_ui_href`
/// (ADR-0020, STATE_MODEL §14.1).
///
/// The packed `u64` is what generated code stores: the generation counter in
/// the upper 32 bits, the 1-based slot index in the lower 32, and `0` is the
/// null handle. Handles are opaque; decoding is only for tests and diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HandlerRef {
    /// 1-based slot index (`0` = the null handle).
    pub idx: u32,
    /// Slot generation, advanced at every final release.
    pub generation: u32,
}

impl HandlerRef {
    /// Pack into the `uint64_t` generated code carries.
    #[must_use]
    pub fn pack(self) -> Handle {
        (u64::from(self.generation) << 32) | u64::from(self.idx)
    }

    /// Decode a packed handle.
    #[must_use]
    pub fn unpack(handle: Handle) -> Self {
        Self {
            idx: (handle & 0xFFFF_FFFF) as u32,
            generation: (handle >> 32) as u32,
        }
    }
}

/// Erased call adapter stored per slot — the Rust mirror of the C
/// `nx_ui_erased_call` (the closure-specific typed signature erased to a
/// uniform `&[u8]` event ABI).
type ErasedCall = Rc<dyn Fn(&[u8])>;

/// One slot of [`HandlerTable`] — the Rust mirror of the C `nx_ui_hslot`.
struct HandlerSlot {
    /// The closure owns its captured environment, exactly as the C entry owns
    /// its heap copy of the environment bytes.
    call: Option<ErasedCall>,
    /// Advances at every final release; never wraps (a slot at `u32::MAX` is
    /// retired instead of reused).
    generation: u32,
    /// Non-atomic reference count: the whole table is UI-executor-confined.
    refs: usize,
    /// A live slot holds at least one owner; a dead slot is reusable.
    live: bool,
}

#[derive(Default)]
struct HandlerTableInner {
    slots: Vec<HandlerSlot>,
    /// Dead slot indices (0-based), reused LIFO by the next creation.
    free: Vec<usize>,
}

/// Host mirror of the C erased-handler table (ADR-0020 Option C,
/// STATE_MODEL §14.1).
///
/// This is the Rust-side equivalent of the `nx_ui_handler_*` C entry points,
/// for host tests and tooling; it is **not** the C representation and must not
/// be cited as C ABI evidence (ADR-0020, "Host mirror"). The semantics are the
/// ones the C ABI is required to implement:
///
/// * [`new_erased`](Self::new_erased) creates a live slot owning the closure
///   (the environment) with one reference and returns a packed `(idx, gen)`
///   handle.
/// * [`retain`](Self::retain) is `Handler::clone`: one more reference, no
///   allocation, same handle.
/// * [`call`](Self::call) checks the generation, takes a temporary retain
///   across the invocation, then releases it — which is what makes a reentrant
///   [`replace`](Self::replace)/[`release`](Self::release) from inside the
///   adapter safe.
/// * [`replace`](Self::replace) transfers the already-owned reference for the
///   new handle into the committed slot and releases exactly the old committed
///   reference; outstanding clones of the old handle stay valid. Replacing a
///   handle with itself is a no-op.
/// * [`release`](Self::release) (the mirror of `nx_ui_handler_drop`) drops one
///   reference; the final release drops the closure — and with it the captured
///   environment — exactly once and advances the slot generation.
///
/// A stale handle (null, out of range, dead, or carrying an outdated
/// generation) panics instead of touching freed state, mirroring the C
/// panic + abort.
#[derive(Default)]
pub struct HandlerTable {
    inner: RefCell<HandlerTableInner>,
}

impl std::fmt::Debug for HandlerTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = self.inner.borrow();
        f.debug_struct("HandlerTable")
            .field("slots", &inner.slots.len())
            .field("live", &inner.slots.iter().filter(|s| s.live).count())
            .field("free", &inner.free.len())
            .finish()
    }
}

impl HandlerTable {
    /// Creates an empty table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `nx_ui_handler_new_erased`: create a live handler with one reference.
    /// The closure owns its captures (the environment), so non-`Copy` captures
    /// work and are dropped exactly once at final release.
    pub fn new_erased<F: Fn(&[u8]) + 'static>(&self, call: F) -> Handle {
        let mut inner = self.inner.borrow_mut();
        let (idx, generation) = match inner.free.pop() {
            Some(idx) => (idx, inner.slots[idx].generation),
            None => {
                inner.slots.push(HandlerSlot {
                    call: None,
                    generation: 1,
                    refs: 0,
                    live: false,
                });
                (inner.slots.len() - 1, 1)
            }
        };
        let slot = &mut inner.slots[idx];
        slot.call = Some(Rc::new(call));
        slot.refs = 1;
        slot.live = true;
        HandlerRef {
            idx: idx as u32 + 1,
            generation,
        }
        .pack()
    }

    /// `nx_ui_handler_retain` (`Handler::clone`): one more reference, no
    /// allocation, same handle.
    pub fn retain(&self, handle: Handle) -> Handle {
        let mut inner = self.inner.borrow_mut();
        let idx = resolve(&inner, handle, "retain");
        inner.slots[idx].refs += 1;
        handle
    }

    /// `nx_ui_handler_call`: invoke the adapter with the runtime-owned
    /// environment and the event bytes, holding a temporary reference across
    /// the call. Panics on a stale handle without invoking the adapter.
    pub fn call(&self, handle: Handle, event: &[u8]) {
        let call = {
            let mut inner = self.inner.borrow_mut();
            let idx = resolve(&inner, handle, "call");
            let call = Rc::clone(
                inner.slots[idx]
                    .call
                    .as_ref()
                    .expect("a live handler slot has an adapter"),
            );
            // Temporary retain: a reentrant replace/release inside the
            // adapter cannot reclaim the environment under this call.
            inner.slots[idx].refs += 1;
            call
        };
        call(event);
        // Reacquire by index; the temporary reference guarantees the slot was
        // not reclaimed, so this releases the temporary reference only.
        self.release_at(HandlerRef::unpack(handle).idx as usize - 1);
    }

    /// `nx_ui_handler_replace`: adopt `new_handle`'s already-owned reference as
    /// the committed one and release exactly the old committed reference.
    pub fn replace(&self, old_handle: Handle, new_handle: Handle) {
        if old_handle == new_handle {
            // Replacing a committed handler with itself transfers nothing and
            // releases nothing; releasing would drop the reference the
            // committed slot still holds.
            return;
        }
        let mut inner = self.inner.borrow_mut();
        // Validate both sides before mutating anything.
        let _ = resolve(&inner, new_handle, "replace (new)");
        let idx = resolve(&inner, old_handle, "replace (old)");
        release_slot(&mut inner, idx);
    }

    /// `nx_ui_handler_drop`: release one reference; the final release drops the
    /// captured environment and advances the generation.
    pub fn release(&self, handle: Handle) {
        let idx = resolve(&self.inner.borrow(), handle, "drop");
        self.release_at(idx);
    }

    fn release_at(&self, idx: usize) {
        release_slot(&mut self.inner.borrow_mut(), idx);
    }

    /// Current reference count of a live handle (`None` when stale).
    #[must_use]
    pub fn refs(&self, handle: Handle) -> Option<usize> {
        let inner = self.inner.borrow();
        try_resolve(&inner, handle).map(|idx| inner.slots[idx].refs)
    }

    /// Whether a handle still resolves to a live slot.
    #[must_use]
    pub fn is_live(&self, handle: Handle) -> bool {
        try_resolve(&self.inner.borrow(), handle).is_some()
    }

    /// Number of slots ever allocated (live plus reclaimed).
    #[must_use]
    pub fn slot_count(&self) -> usize {
        self.inner.borrow().slots.len()
    }

    /// Number of currently live handlers.
    #[must_use]
    pub fn live_count(&self) -> usize {
        self.inner.borrow().slots.iter().filter(|s| s.live).count()
    }
}

fn try_resolve(inner: &HandlerTableInner, handle: Handle) -> Option<usize> {
    let href = HandlerRef::unpack(handle);
    if href.idx == 0 {
        return None;
    }
    let idx = href.idx as usize - 1;
    let slot = inner.slots.get(idx)?;
    (slot.live && slot.generation == href.generation).then_some(idx)
}

fn resolve(inner: &HandlerTableInner, handle: Handle, op: &str) -> usize {
    try_resolve(inner, handle)
        .unwrap_or_else(|| panic!("handler {op} after replace/drop (stale handle)"))
}

fn release_slot(inner: &mut HandlerTableInner, idx: usize) {
    let slot = &mut inner.slots[idx];
    assert!(slot.refs > 0, "ui handler reference count underflow");
    slot.refs -= 1;
    if slot.refs > 0 {
        return;
    }
    // Final release: drop the closure (and with it the captured environment)
    // exactly once, mark the slot dead, and advance the generation before the
    // slot can be reused.
    let call = slot.call.take();
    slot.refs = 0;
    slot.live = false;
    let reusable = slot.generation < u32::MAX;
    if reusable {
        slot.generation += 1;
    }
    drop(call);
    if reusable {
        inner.free.push(idx);
    }
}

/// One stored lifecycle-hook closure, keyed by instance path + kind.
struct HookEntry {
    ctx: Vec<(u64, Key)>,
    kind: HookKind,
    f: Rc<dyn Fn()>,
}

/// Host mirror of the C erased-environment lifecycle-hook table.
///
/// Hooks are keyed by stable context identity plus [`HookKind`], so they do
/// not need generation-checked handles. `set_erased` moves the closure (and
/// its captures) into the table; replacing or clearing releases the previous
/// closure. `invoke` clones an `Rc` before calling it, which is the Rust mirror
/// of the C runtime's temporary retain and makes reentrant replacement safe.
/// This table exposes explicit invocation for host tests/tooling; it does not
/// wire a lifecycle loop into generated C.
#[derive(Clone, Default)]
pub struct HookTable {
    hooks: Rc<RefCell<Vec<HookEntry>>>,
}

impl std::fmt::Debug for HookTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HookTable")
            .field("slots", &self.hooks.borrow().len())
            .finish()
    }
}

impl HookTable {
    /// Creates an empty hook table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `nx_ui_hook_set_erased`: move an owned zero-argument closure into the
    /// `(ctx, kind)` slot, replacing and releasing any previously registered
    /// closure. The Rust mirror uses a typed `Fn()` rather than C env bytes.
    pub fn set_erased(&self, ctx: &Context, kind: HookKind, f: impl Fn() + 'static) {
        let path = ctx.path().to_vec();
        let new_f: Rc<dyn Fn()> = Rc::new(f);
        let old = {
            let mut hooks = self.hooks.borrow_mut();
            if let Some(entry) = hooks
                .iter_mut()
                .find(|entry| entry.ctx == path && entry.kind == kind)
            {
                Some(std::mem::replace(&mut entry.f, new_f))
            } else {
                hooks.push(HookEntry {
                    ctx: path,
                    kind,
                    f: new_f,
                });
                None
            }
        };
        // Release outside the RefCell borrow: a capture's destructor may
        // re-enter this table, and an in-flight invoke may still hold a clone.
        drop(old);
    }

    /// `nx_ui_hook_invoke`: synchronously invoke the registered hook. An
    /// empty slot is a no-op. The temporary `Rc` keeps the closure alive if it
    /// replaces or clears its own slot while running.
    pub fn invoke(&self, ctx: &Context, kind: HookKind) {
        let call = self
            .hooks
            .borrow()
            .iter()
            .find(|entry| entry.ctx == ctx.path() && entry.kind == kind)
            .map(|entry| Rc::clone(&entry.f));
        if let Some(call) = call {
            call();
        }
    }

    /// `nx_ui_hook_clear`: remove a registered hook and release it. Clearing
    /// an empty slot is a no-op.
    pub fn clear(&self, ctx: &Context, kind: HookKind) {
        let old = {
            let mut hooks = self.hooks.borrow_mut();
            hooks
                .iter()
                .position(|entry| entry.ctx == ctx.path() && entry.kind == kind)
                .map(|index| hooks.remove(index).f)
        };
        drop(old);
    }

    /// Whether a hook is currently registered for this context and kind.
    #[must_use]
    pub fn is_registered(&self, ctx: &Context, kind: HookKind) -> bool {
        self.hooks
            .borrow()
            .iter()
            .any(|entry| entry.ctx == ctx.path() && entry.kind == kind)
    }

    /// Number of currently occupied `(context, kind)` slots.
    #[must_use]
    pub fn len(&self) -> usize {
        self.hooks.borrow().len()
    }

    /// Whether no hook slots are occupied.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Render closure registered for a component instance (9B.3c-2 host mirror
/// of `nx_ui_render_fn`). Returning `None` signals a failed/aborted render
/// (§4: old subtree, state, hooks, and committed dependency graph stay intact).
type RenderCallback = Rc<dyn Fn(&mut UiRuntime, &Context) -> Option<Node>>;

struct StateSlotRecord {
    ctx: Vec<(u64, Key)>,
    ordinal: u64,
    cell: Rc<dyn Any>,
    destroy: Option<Box<dyn FnOnce()>>,
}

/// Runtime-owned input event (mirror of the C `nx_ui_event`, STATE_MODEL
/// §7.1 / 9B.4): identifies the target committed element and the event
/// kind/property name, and carries the owned payload bytes.
///
/// The C ABI targets elements by arena node handle; the safe-Rust mirror
/// targets them by the element's exact [`Context`] (its `(slot, key)` frame).
/// `value_drop` is the in-place type-specific value destruction glue; see
/// [`UiRuntime::event_dispatch`] for the routed/discarded drop semantics.
pub struct Event {
    /// Target committed element identity.
    pub target: Context,
    /// Event property name (`"on_click"`).
    pub kind: String,
    /// Owned event value bytes (must match the handler's event type).
    pub payload: Vec<u8>,
    /// Type-specific value drop glue, or `None` for trivially copyable
    /// payloads.
    pub value_drop: Option<Box<dyn FnOnce(Vec<u8>)>>,
}

impl Event {
    /// Build a runtime-owned event payload (mirror of `nx_ui_event_make`).
    #[must_use]
    pub fn make(
        target: Context,
        kind: &str,
        payload: Vec<u8>,
        value_drop: Option<Box<dyn FnOnce(Vec<u8>)>>,
    ) -> Self {
        Self {
            target,
            kind: kind.to_string(),
            payload,
            value_drop,
        }
    }
}

impl std::fmt::Debug for Event {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Event")
            .field("target", &self.target)
            .field("kind", &self.kind)
            .field("payload", &self.payload)
            .field("has_value_drop", &self.value_drop.is_some())
            .finish()
    }
}

/// The UI runtime: arenas/registries backing the builtins, plus the
/// builtins themselves. One instance per host (tests, preview driver);
/// generated C talks to the C ABI instead, which holds equivalent
/// process-global arenas.
#[derive(Default)]
pub struct UiRuntime {
    states: Vec<StateSlotRecord>,
    next_handler: Handle,
    handlers: HandlerTable,
    hooks: HookTable,
    dependencies: DependencyTable,
    renderers: BTreeMap<ComponentInstanceId, RenderCallback>,
    mounted: BTreeSet<ComponentInstanceId>,
    root: Option<(ComponentInstanceId, Node)>,
    executing: bool,
    trace: RefCell<(bool, Vec<ComponentInstanceId>)>,
}

impl std::fmt::Debug for UiRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiRuntime")
            .field("states", &self.states.len())
            .field("next_handler", &self.next_handler)
            .field("handlers", &self.handlers)
            .field("hooks", &self.hooks.len())
            .field("dependencies", &self.dependencies)
            .field("renderers", &self.renderers.len())
            .field("mounted", &self.mounted.len())
            .field("has_root", &self.root.is_some())
            .field("executing", &self.executing)
            .finish()
    }
}

impl UiRuntime {
    /// Creates an empty runtime.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `ui::element(kind, props)` / an element call head (§9.3.2): builds
    /// one node under `ctx`, extracting the `children` `Nodes` property
    /// into [`Node::children`] exactly like `nx_ui_element`.
    #[must_use]
    pub fn element(&self, ctx: &Context, kind: &str, props: Vec<(String, PropValue)>) -> Node {
        let mut children = Vec::new();
        for (name, value) in &props {
            if name == "children"
                && let PropValue::Nodes(nodes) = value
            {
                children = nodes.clone();
            }
        }
        Node {
            kind: kind.to_string(),
            ctx: ctx.clone(),
            props,
            children,
        }
    }

    /// `ui::Fragment(children)` — a fragment node (§9.3.4).
    #[must_use]
    pub fn fragment(&self, ctx: &Context, children: Vec<Node>) -> Node {
        self.element(
            ctx,
            "Fragment",
            vec![("children".to_string(), PropValue::Nodes(children))],
        )
    }

    /// `ui::__state_slot::<T>(__ctx, ordinal, || init)` (§9.3.1): the
    /// initializer runs only when the slot for `(ctx, ordinal)` is created;
    /// later calls return the existing cell without evaluating `init`.
    pub fn state_slot<T: 'static>(
        &mut self,
        ctx: &Context,
        ordinal: u64,
        init: impl FnOnce() -> T,
    ) -> State<T> {
        let id = StateId::new(ctx.clone(), ordinal);
        if let Some(existing) = self
            .states
            .iter()
            .find(|rec| rec.ctx.as_slice() == ctx.path() && rec.ordinal == ordinal)
            .and_then(|rec| rec.cell.clone().downcast::<RefCell<StateCell<T>>>().ok())
        {
            return State {
                cell: existing,
                id,
                dependencies: self.dependencies.clone(),
            };
        }
        let cell = Rc::new(RefCell::new(StateCell {
            value: Some(init()),
            fresh: true,
            destroyed: false,
        }));
        let cell_for_drop = Rc::clone(&cell);
        let destroy = Box::new(move || {
            let old = {
                let mut guard = cell_for_drop.borrow_mut();
                guard.destroyed = true;
                guard.value.take()
            };
            drop(old);
        });
        self.states.push(StateSlotRecord {
            ctx: ctx.path().to_vec(),
            ordinal,
            cell: Rc::clone(&cell) as Rc<dyn Any>,
            destroy: Some(destroy),
        });
        State {
            cell,
            id,
            dependencies: self.dependencies.clone(),
        }
    }

    /// Begin a host-driven component render (the C ABI's
    /// `nx_ui_render_begin`). Host tests drive commits explicitly; no
    /// scheduler or `ui::run` loop is introduced.
    pub fn render_begin(&self, ctx: &Context) {
        self.dependencies.render_begin(ctx);
    }

    /// Commit the current host-driven render's dependency set.
    pub fn render_commit(&self, ctx: &Context) {
        self.dependencies.render_commit(ctx);
        let mut trace = self.trace.borrow_mut();
        if trace.0 {
            // Re-append so nested child commits stay before their parent.
            trace.1.retain(|c| c != ctx);
            trace.1.push(ctx.clone());
        }
    }

    /// Abort the current host-driven render without committing partial reads.
    pub fn render_abort(&self, ctx: &Context) {
        self.dependencies.render_abort(ctx);
    }

    /// Shared access to the host dependency table for inspection and tests.
    #[must_use]
    pub fn dependency_table(&self) -> DependencyTable {
        self.dependencies.clone()
    }

    #[must_use]
    pub fn dependency_read_count(&self, ctx: &Context) -> usize {
        self.dependencies.read_count(ctx)
    }

    #[must_use]
    pub fn dependency_has_read(&self, ctx: &Context, id: &StateId) -> bool {
        self.dependencies.has_read(ctx, id)
    }

    #[must_use]
    pub fn dependency_reader_count(&self, id: &StateId) -> usize {
        self.dependencies.reader_count(id)
    }

    #[must_use]
    pub fn dependency_has_reader(&self, id: &StateId, ctx: &Context) -> bool {
        self.dependencies.has_reader(id, ctx)
    }

    /// Whether `ctx` is pending in the deduplicated owner-dirty set.
    #[must_use]
    pub fn dirty_is_dirty(&self, ctx: &Context) -> bool {
        self.dependencies.dirty_is_dirty(ctx)
    }

    /// Snapshot of pending dirty component identities; does not consume them.
    #[must_use]
    pub fn dirty_components(&self) -> BTreeSet<ComponentInstanceId> {
        self.dependencies.dirty_components()
    }

    /// Number of distinct pending dirty component identities.
    #[must_use]
    pub fn dirty_count(&self) -> usize {
        self.dependencies.dirty_count()
    }

    /// Remove `ctx` when its render attempt begins; false means it was not
    /// pending. A later write can enqueue it again.
    pub fn dirty_take(&self, ctx: &Context) -> bool {
        self.dependencies.dirty_take(ctx)
    }

    /// Compute the re-render schedule for the next host frame tick
    /// (C ABI mirror: `nx_ui_schedule_compute`, STATE_MODEL §5 / 9B.3c-1).
    /// Pure snapshot; no mutation and no render calls (execution is
    /// [`UiRuntime::schedule_execute`], the frame boundary is 9B.4's
    /// `ui::run`).
    #[must_use]
    pub fn schedule_compute(&self) -> Vec<ComponentInstanceId> {
        self.dependencies.schedule_compute()
    }

    /// Register or replace a component's render callback (mirror of
    /// `nx_ui_component_register`). Returning `None` from `f` signals a
    /// failed/aborted render (§4).
    pub fn component_register(
        &mut self,
        ctx: &Context,
        f: impl Fn(&mut UiRuntime, &Context) -> Option<Node> + 'static,
    ) {
        self.renderers.insert(ctx.clone(), Rc::new(f));
    }

    /// Invoke a registered render closure directly — host composition of a
    /// nested component inside its parent's render (the mirror of a
    /// generated `Child()` call running the child's render within the
    /// parent's render frame).
    pub fn render_component(&mut self, ctx: &Context) -> Option<Node> {
        let f = self.renderers.get(ctx).cloned()?;
        f(self, ctx)
    }

    /// Remove a component's registered render callback (mirror of
    /// `nx_ui_component_unregister`).
    pub fn component_unregister(&mut self, ctx: &Context) {
        self.renderers.remove(ctx);
    }

    /// Install the committed tree root for `root_ctx` (mirror of
    /// `nx_ui_tree_set_root`), recording mounted component identities found
    /// in the tree from committed reads, registered renderers, and `root_ctx`.
    pub fn tree_set_root(&mut self, root_ctx: &Context, root_node: Node) {
        self.mounted.clear();
        let candidates: BTreeSet<ComponentInstanceId> = std::iter::once(root_ctx.clone())
            .chain(self.renderers.keys().cloned())
            .chain(self.dependencies.inner.borrow().reads.keys().cloned())
            .collect();
        for ctx in candidates {
            if find_component_path(&root_node, &ctx).is_some() {
                self.mounted.insert(ctx);
            }
        }
        self.root = Some((root_ctx.clone(), root_node));
    }

    /// Current committed tree root node (mirror of `nx_ui_tree_root`).
    #[must_use]
    pub fn tree_root(&self) -> Option<&Node> {
        self.root.as_ref().map(|(_, node)| node)
    }

    /// Execute one frame tick of [`UiRuntime::schedule_compute`] (mirror of
    /// `nx_ui_schedule_execute`, STATE_MODEL §§4, 5, 8, 11 / 9B.3c-2).
    ///
    /// Renders scheduled components (skipping descendants already rebuilt by
    /// an ancestor), swaps committed subtrees in place, unmounts disappeared
    /// instances (`on unmount` parent-before-children, clear hooks, drop
    /// state slots in reverse declaration order, remove dependency edges,
    /// unregister render closures), and finally fires `on mount` /
    /// `on update` in committed-tree post-order (children first, siblings
    /// in source order).
    ///
    /// Returns the number of top-level scheduled entries whose render
    /// succeeded (`0` for an empty schedule). Panics if called during an
    /// active render or reentrantly.
    pub fn schedule_execute(&mut self) -> usize {
        assert!(
            self.dependencies.inner.borrow().render_stack.is_empty(),
            "schedule_execute called during active render"
        );
        assert!(!self.executing, "schedule_execute called reentrantly");

        let schedule = self.schedule_compute();
        if schedule.is_empty() {
            return 0;
        }

        self.executing = true;
        {
            let mut trace = self.trace.borrow_mut();
            trace.0 = true;
            trace.1.clear();
        }

        struct ExecGuard<'a> {
            rt: &'a mut UiRuntime,
        }
        impl Drop for ExecGuard<'_> {
            fn drop(&mut self) {
                let mut trace = self.rt.trace.borrow_mut();
                trace.0 = false;
                trace.1.clear();
                self.rt.executing = false;
            }
        }

        let guard = ExecGuard { rt: self };
        let mut rendered_count = 0usize;
        let mut covered_comps: BTreeSet<ComponentInstanceId> = BTreeSet::new();
        let mut unmount_candidates: BTreeSet<ComponentInstanceId> = BTreeSet::new();
        let mut mount_pending: BTreeSet<ComponentInstanceId> = BTreeSet::new();
        let mut update_pending: BTreeSet<ComponentInstanceId> = BTreeSet::new();

        for entry in schedule {
            if covered_comps.contains(&entry) {
                let _ = guard.rt.dirty_take(&entry);
                continue;
            }
            let Some(render_fn) = guard.rt.renderers.get(&entry).cloned() else {
                // Skip unregistered entries without consuming their dirty bit.
                continue;
            };
            let Some(old_path) = guard
                .rt
                .root
                .as_ref()
                .and_then(|(_, root)| find_component_path(root, &entry))
            else {
                // Skip unmounted entries without consuming their dirty bit.
                continue;
            };

            let old_comps: BTreeSet<ComponentInstanceId> = guard
                .rt
                .root
                .as_ref()
                .map(|(_, root)| {
                    let old_sub = node_at_path(root, &old_path);
                    guard
                        .rt
                        .mounted
                        .iter()
                        .filter(|c| {
                            c.depth() >= entry.depth()
                                && entry_covers(&entry, c)
                                && find_component_path(old_sub, c).is_some()
                        })
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();

            // §5.1: clear dirty at render-attempt begin so writes from later
            // hooks enqueue for the next frame tick.
            let _ = guard.rt.dirty_take(&entry);
            let trace_mark = guard.rt.trace.borrow().1.len();
            let stack_mark = guard.rt.dependencies.inner.borrow().render_stack.len();

            let maybe_new = render_fn(guard.rt, &entry);

            // Unwind any leaked render frames left open by a failed render.
            loop {
                let leaked = {
                    let inner = guard.rt.dependencies.inner.borrow();
                    if inner.render_stack.len() > stack_mark {
                        inner.render_stack.last().map(|f| f.ctx.clone())
                    } else {
                        None
                    }
                };
                match leaked {
                    Some(ctx) => guard.rt.render_abort(&ctx),
                    None => break,
                }
            }

            let Some(new_node) = maybe_new else {
                // §4: failed render commits no partial set; truncate trace and
                // keep the old subtree, state, hooks, and read set intact.
                guard.rt.trace.borrow_mut().1.truncate(trace_mark);
                continue;
            };

            let new_trace: Vec<ComponentInstanceId> = guard
                .rt
                .trace
                .borrow()
                .1
                .iter()
                .skip(trace_mark)
                .cloned()
                .collect();
            guard.rt.trace.borrow_mut().1.truncate(trace_mark);

            if let Some((_, root)) = guard.rt.root.as_mut() {
                replace_at_path(root, &old_path, new_node);
            }

            let mut new_comps: BTreeSet<ComponentInstanceId> = BTreeSet::new();
            new_comps.insert(entry.clone());
            for c in new_trace {
                if guard
                    .rt
                    .root
                    .as_ref()
                    .and_then(|(_, root)| find_component_path(root, &c))
                    .is_some()
                {
                    new_comps.insert(c);
                }
            }

            for old_c in &old_comps {
                if !new_comps.contains(old_c) {
                    unmount_candidates.insert(old_c.clone());
                }
            }

            for new_c in &new_comps {
                covered_comps.insert(new_c.clone());
                unmount_candidates.remove(new_c);
                if old_comps.contains(new_c) || guard.rt.mounted.contains(new_c) {
                    update_pending.insert(new_c.clone());
                    mount_pending.remove(new_c);
                } else {
                    mount_pending.insert(new_c.clone());
                }
                guard.rt.mounted.insert(new_c.clone());
            }

            rendered_count += 1;
        }

        // Unmount disappeared instances parent-before-children (§8.1).
        let mut to_unmount: Vec<ComponentInstanceId> = unmount_candidates.into_iter().collect();
        to_unmount.sort_by(|a, b| a.depth().cmp(&b.depth()).then_with(|| a.cmp(b)));

        for ctx in &to_unmount {
            guard.rt.hooks.invoke(ctx, HookKind::Unmount);
        }
        for ctx in &to_unmount {
            guard.rt.hooks.clear(ctx, HookKind::Mount);
            guard.rt.hooks.clear(ctx, HookKind::Update);
            guard.rt.hooks.clear(ctx, HookKind::Unmount);
            guard.rt.destroy_states_for_ctx(ctx);
            guard.rt.dependency_remove_component(ctx);
            guard.rt.component_unregister(ctx);
            guard.rt.mounted.remove(ctx);
        }

        // Post-commit hooks: children first, siblings in source order (§8.1).
        let pending_all: BTreeSet<ComponentInstanceId> = mount_pending
            .iter()
            .chain(update_pending.iter())
            .cloned()
            .collect();
        let mut hook_order: Vec<ComponentInstanceId> = Vec::new();
        if let Some((_, root)) = guard.rt.root.as_ref() {
            let mut path_buf = Vec::new();
            let mut by_path: BTreeMap<Vec<usize>, Vec<ComponentInstanceId>> = BTreeMap::new();
            for ctx in &pending_all {
                if let Some(p) = find_component_path(root, ctx) {
                    by_path.entry(p).or_default().push(ctx.clone());
                }
            }
            for list in by_path.values_mut() {
                // Deeper child fires before a wrapper sharing the same node.
                list.sort_by(|a, b| b.depth().cmp(&a.depth()).then_with(|| a.cmp(b)));
            }
            collect_post_order_hooks(root, &mut path_buf, &by_path, &mut hook_order);
        }
        for ctx in &pending_all {
            if !hook_order.contains(ctx) {
                hook_order.push(ctx.clone());
            }
        }

        for ctx in &hook_order {
            if mount_pending.contains(ctx) {
                guard.rt.hooks.invoke(ctx, HookKind::Mount);
            } else if update_pending.contains(ctx) {
                guard.rt.hooks.invoke(ctx, HookKind::Update);
            }
        }

        drop(guard);
        rendered_count
    }

    /// Destroy all state slots owned by `ctx` in reverse declaration order
    /// (descending ordinal), detaching dependency edges before running each
    /// value destructor.
    fn destroy_states_for_ctx(&mut self, ctx: &Context) {
        let mut doomed: Vec<StateSlotRecord> = Vec::new();
        let mut i = 0;
        while i < self.states.len() {
            if self.states[i].ctx.as_slice() == ctx.path() {
                doomed.push(self.states.remove(i));
            } else {
                i += 1;
            }
        }
        doomed.sort_by_key(|slot| std::cmp::Reverse(slot.ordinal));
        for mut slot in doomed {
            let id = StateId::new(ctx.clone(), slot.ordinal);
            self.dependencies.remove_state(&id);
            if let Some(destroy) = slot.destroy.take() {
                destroy();
            }
        }
    }

    /// Graph-only unmount cleanup hook; payload/context teardown is separate.
    pub fn dependency_remove_component(&self, ctx: &Context) {
        self.dependencies.remove_component(ctx);
    }

    /// Graph-only slot-destruction cleanup hook; payload teardown is separate.
    pub fn dependency_remove_state(&self, id: &StateId) {
        self.dependencies.remove_state(id);
    }

    /// `ui::Handler::new(closure)` (rule H): stores the escaping closure
    /// and returns its handle. Ids are 1-based, like the C arena.
    pub fn handler_new<E, F: Fn(E) + 'static>(&mut self, f: F) -> Handler<E> {
        let id = self.next_handler;
        self.next_handler += 1;
        Handler::new(f, id + 1)
    }

    /// `ui::__hook_mount/update/unmount(__ctx, closure)` (§9.3.1): stores
    /// the hook, replacing any hook of the same kind already stored for
    /// this instance.
    pub fn hook(&mut self, ctx: &Context, kind: HookKind, f: impl Fn() + 'static) {
        self.hooks.set_erased(ctx, kind, f);
    }

    /// `ui::__hook_mount` shorthand.
    pub fn hook_mount(&mut self, ctx: &Context, f: impl Fn() + 'static) {
        self.hook(ctx, HookKind::Mount, f);
    }

    /// `ui::__hook_update` shorthand.
    pub fn hook_update(&mut self, ctx: &Context, f: impl Fn() + 'static) {
        self.hook(ctx, HookKind::Update, f);
    }

    /// `ui::__hook_unmount` shorthand.
    pub fn hook_unmount(&mut self, ctx: &Context, f: impl Fn() + 'static) {
        self.hook(ctx, HookKind::Unmount, f);
    }

    /// Manually invoke a stored hook in the host mirror. The generated-C
    /// lifecycle loop remains a separate 9B.4 integration task.
    pub fn hook_invoke(&self, ctx: &Context, kind: HookKind) {
        self.hooks.invoke(ctx, kind);
    }

    /// Clear a stored hook, as a component unmount would.
    pub fn hook_clear(&self, ctx: &Context, kind: HookKind) {
        self.hooks.clear(ctx, kind);
    }

    /// Whether a hook of `kind` is stored for `ctx` (test inspection).
    #[must_use]
    pub fn hook_registered(&self, ctx: &Context, kind: HookKind) -> bool {
        self.hooks.is_registered(ctx, kind)
    }

    /// Shared access to the ADR-0020 erased-handler table used by
    /// [`UiRuntime::event_dispatch`] routing (test/preview wiring of
    /// `PropValue::Handler` properties).
    #[must_use]
    pub fn handlers(&self) -> &HandlerTable {
        &self.handlers
    }

    /// `nx_ui_event_dispatch` (STATE_MODEL §7.1): resolve `(target, kind)`
    /// against the last committed tree and invoke the stored `on_*` handler
    /// through the ADR-0020 table. Returns `true` when a handler was invoked,
    /// `false` when the event was discarded (unmounted/detached target,
    /// unknown kind, or absent optional handler — the handler is not called).
    ///
    /// The mirror's erased adapters borrow the payload bytes
    /// (`Fn(&[u8])`), so the runtime-owned value is destroyed exactly once by
    /// dispatch in both the routed and discarded paths via `value_drop`. The
    /// C ABI instead transfers the value into the invocation (§14.1: the
    /// closure is invoked with `E` by value) and runs `payload_drop` only on
    /// discard and stale rejection — the drop side of that transfer belongs
    /// to the frozen Core call-argument ownership path (see
    /// KNOWN_LIMITATIONS.md, 5th Core debt).
    pub fn event_dispatch(&self, ev: Event) -> bool {
        let Event {
            target,
            kind,
            payload,
            value_drop,
        } = ev;
        let mut routed: Option<Handle> = None;
        if let Some((_, root)) = self.root.as_ref()
            && let Some(node) = find_node_by_ctx(root, &target)
        {
            for (name, value) in &node.props {
                if name == &kind
                    && let PropValue::Handler(handle) = value
                {
                    // A `None`/absent optional handler is `PropValue::None`;
                    // a null handle is not invocable (mirrors the C discard).
                    if *handle != 0 {
                        routed = Some(*handle);
                    }
                    break;
                }
            }
        }
        let Some(handle) = routed else {
            if let Some(drop) = value_drop {
                drop(payload);
            }
            return false;
        };
        self.handlers.call(handle, &payload);
        if let Some(drop) = value_drop {
            drop(payload);
        }
        true
    }

    /// `nx_ui_tree_shutdown` (9B.4): tear down the whole committed tree —
    /// unmounts every component instance parent-before-children (§8.1),
    /// clears hooks, drops state slots in reverse declaration order, removes
    /// dependency edges, and unregisters render closures. No-op without a
    /// committed tree.
    pub fn tree_shutdown(&mut self) {
        assert!(
            self.dependencies.inner.borrow().render_stack.is_empty(),
            "tree_shutdown called during active render"
        );
        assert!(!self.executing, "tree_shutdown called reentrantly");
        self.executing = true;
        let mut comps: Vec<ComponentInstanceId> =
            std::mem::take(&mut self.mounted).into_iter().collect();
        // §8.1: unmount runs parent before children.
        comps.sort_by(|a, b| a.depth().cmp(&b.depth()).then_with(|| a.cmp(b)));
        for ctx in &comps {
            self.hooks.invoke(ctx, HookKind::Unmount);
        }
        for ctx in &comps {
            self.hooks.clear(ctx, HookKind::Mount);
            self.hooks.clear(ctx, HookKind::Update);
            self.hooks.clear(ctx, HookKind::Unmount);
            self.destroy_states_for_ctx(ctx);
            self.dependencies.remove_component(ctx);
            self.component_unregister(ctx);
        }
        self.root = None;
        self.executing = false;
    }

    /// Fire `on mount` for every component instance of a freshly committed
    /// tree in §8.1 post-order (children first, siblings in source order),
    /// reusing the hook-ordering machinery of [`UiRuntime::schedule_execute`].
    fn fire_initial_mounts(&self) {
        let Some((_, root)) = self.root.as_ref() else {
            return;
        };
        let mut by_path: BTreeMap<Vec<usize>, Vec<ComponentInstanceId>> = BTreeMap::new();
        for ctx in &self.mounted {
            if let Some(p) = find_component_path(root, ctx) {
                by_path.entry(p).or_default().push(ctx.clone());
            }
        }
        for list in by_path.values_mut() {
            list.sort_by(|a, b| b.depth().cmp(&a.depth()).then_with(|| a.cmp(b)));
        }
        let mut hook_order: Vec<ComponentInstanceId> = Vec::new();
        let mut path_buf = Vec::new();
        collect_post_order_hooks(root, &mut path_buf, &by_path, &mut hook_order);
        for ctx in &self.mounted {
            if !hook_order.contains(ctx) {
                hook_order.push(ctx.clone());
            }
        }
        for ctx in &hook_order {
            self.hooks.invoke(ctx, HookKind::Mount);
        }
    }

    /// Provisional `ui::run` (STATE_MODEL §13.2 / OQ-UI-21 — documented
    /// provisional contract per the 9B.4 re-run authorization; OQ-UI-21
    /// stays OPEN). Blocking; returns `i32` (0 clean, 1 initial-render
    /// failure). One root per call. Owns the application task scope
    /// (ADR-0011; no `ui::spawn` exists before 9B.5, so nothing cancels).
    ///
    /// Runs the initial render and install, fires `on mount` (§8.1
    /// post-order), then loops: one input event per iteration —
    /// [`UiRuntime::event_dispatch`] then one [`UiRuntime::schedule_execute`]
    /// frame tick. The loop ends when `pump` returns `None` (host
    /// termination) or the committed root unmounts (§5.3). Pending frames
    /// scheduled by hook writes (§5.1) are drained at shutdown under the
    /// §5.3 runaway guard (panic after 50 consecutive input-free frames,
    /// naming the pending component). Shutdown runs
    /// [`UiRuntime::tree_shutdown`].
    ///
    /// The C pump can also fail with a nonzero status (return 2); the Rust
    /// pump reports errors through its own captured state instead.
    pub fn run(
        &mut self,
        root_ctx: &Context,
        render: impl Fn(&mut UiRuntime, &Context) -> Option<Node> + 'static,
        mut pump: impl FnMut(&mut UiRuntime) -> Option<Event>,
    ) -> i32 {
        assert!(
            self.dependencies.inner.borrow().render_stack.is_empty(),
            "run called during active render"
        );
        assert!(!self.executing, "run called reentrantly");
        self.component_register(root_ctx, render);
        let render_fn = self
            .renderers
            .get(root_ctx)
            .cloned()
            .expect("render closure just registered");
        let node = render_fn(self, root_ctx);
        let Some(node) = node else {
            // A failed initial render leaves no committed tree (nonzero).
            self.component_unregister(root_ctx);
            return 1;
        };
        self.tree_set_root(root_ctx, node);
        self.fire_initial_mounts();

        loop {
            if self.root.is_none() {
                break; /* root unmounted ends the loop (§5.3) */
            }
            let Some(ev) = pump(self) else {
                break;
            };
            let _ = self.event_dispatch(ev);
            self.schedule_execute();
        }

        // Drain frames pending from hook writes (§5.1) with the §5.3
        // provisional runaway guard (N = 50 input-free frames).
        let mut drained = 0usize;
        while self.root.is_some() && self.dependencies.dirty_count() > 0 {
            if drained >= 50 {
                let culprit = self
                    .dependencies
                    .dirty_components()
                    .into_iter()
                    .next()
                    .map_or_else(|| "<unknown>".to_string(), |c| format!("{c:?}"));
                panic!(
                    "ui frame loop exceeded 50 consecutive input-free frames \
                     (runaway update loop); pending component {culprit}"
                );
            }
            self.schedule_execute();
            drained += 1;
        }

        self.tree_shutdown();
        0
    }
}

fn entry_covers(entry: &Context, ctx: &Context) -> bool {
    entry == ctx || entry.is_ancestor_of(ctx)
}

/// Pre-order search for the node built under exactly `ctx` (dispatch target
/// resolution for [`Event::target`]).
fn find_node_by_ctx<'a>(node: &'a Node, ctx: &Context) -> Option<&'a Node> {
    if &node.ctx == ctx {
        return Some(node);
    }
    node.children
        .iter()
        .find_map(|child| find_node_by_ctx(child, ctx))
}

fn find_component_path(node: &Node, ctx: &Context) -> Option<Vec<usize>> {
    let mut path = Vec::new();
    find_component_path_inner(node, ctx, &mut path).then_some(path)
}

fn find_component_path_inner(node: &Node, ctx: &Context, path: &mut Vec<usize>) -> bool {
    if node.ctx.path().starts_with(ctx.path()) {
        return true;
    }
    for (idx, child) in node.children.iter().enumerate() {
        path.push(idx);
        if find_component_path_inner(child, ctx, path) {
            return true;
        }
        path.pop();
    }
    false
}

fn node_at_path<'a>(root: &'a Node, path: &[usize]) -> &'a Node {
    let mut cur = root;
    for &idx in path {
        cur = &cur.children[idx];
    }
    cur
}

fn replace_at_path(root: &mut Node, path: &[usize], new_node: Node) {
    if path.is_empty() {
        *root = new_node;
        return;
    }
    let mut cur = root;
    for &idx in &path[..path.len() - 1] {
        cur = &mut cur.children[idx];
    }
    cur.children[*path.last().expect("non-empty path")] = new_node;
}

fn collect_post_order_hooks(
    node: &Node,
    path: &mut Vec<usize>,
    by_path: &BTreeMap<Vec<usize>, Vec<ComponentInstanceId>>,
    out: &mut Vec<ComponentInstanceId>,
) {
    for (idx, child) in node.children.iter().enumerate() {
        path.push(idx);
        collect_post_order_hooks(child, path, by_path, out);
        path.pop();
    }
    if let Some(list) = by_path.get(path) {
        out.extend(list.iter().cloned());
    }
}

/// ADR-0051 (13C-textfield): explicit write of a `String` value into the
/// slot `handle` (`PropValue::State`, the 1-based state-arena index; `0` =
/// null).
///
/// Mirrors `State::set`: `assert_write_allowed` (panics on reentrant
/// same-slot write during render/with), value replaced, owner context
/// dirty-marked. Failure (unknown handle, non-`String` slot, destroyed
/// slot, panic-during-borrow) is reported, never silently swallowed.
///
/// `Err(())` is returned for every recoverable failure mode; the caller
/// (input dispatch) drops the input rather than calling the handler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextfieldValueWriteError {
    /// Slot index out of range or destroyed.
    UnknownHandle,
    /// Slot is not a `String` slot.
    WrongType,
}

impl UiRuntime {
    /// Encode the state arena handle carried by `PropValue::State` for
    /// `state` (the C ABI's 1-based index convention; `None` if the slot is
    /// not live in this runtime's arena).
    #[must_use]
    pub fn state_prop_handle<T: 'static>(&self, state: &State<T>) -> Option<Handle> {
        let cell = Rc::clone(&state.cell) as Rc<dyn Any>;
        self.states
            .iter()
            .position(|rec| Rc::ptr_eq(&rec.cell, &cell))
            .map(|i| i as u64 + 1)
    }

    /// ADR-0051 pre-dispatch write for `TextEdit`: copy `value` into the
    /// bound `State<String>` slot. See [`TextfieldValueWriteError`].
    pub(crate) fn textfield_value_write(
        &self,
        handle: Handle,
        value: &str,
    ) -> Result<(), TextfieldValueWriteError> {
        if handle == 0 {
            return Err(TextfieldValueWriteError::UnknownHandle);
        }
        let Some(rec) = self.states.get((handle - 1) as usize) else {
            return Err(TextfieldValueWriteError::UnknownHandle);
        };
        let Ok(cell) = Rc::clone(&rec.cell).downcast::<RefCell<StateCell<String>>>() else {
            return Err(TextfieldValueWriteError::WrongType);
        };
        // Mirror `State::set`: reentrant writes panic, exactly as the
        // `RefCell` guard in `get_mut()` would for the typed path.
        self.dependencies.assert_write_allowed();
        *cell.borrow_mut().get_mut() = value.to_owned();
        self.dependencies
            .mark_dirty(&Context::from_path(rec.ctx.clone()));
        Ok(())
    }

    /// Resolve the current strings of bound `TextField` slots in `committed`
    /// (ADR-0051, §5 of the resolution contract). Read-only and one-shot;
    /// deterministic: same committed tree + same slot contents ⇒ identical
    /// map ⇒ byte-identical output of the `*_with_values` builders.
    ///
    /// Slots that cannot be resolved (null/unknown handle, non-`String`
    /// slot, destroyed slot) are omitted from the map — the caller treats
    /// the absence as `value: None`, matching the default builders.
    #[must_use]
    pub fn resolved_text_values(
        &self,
        committed: &Node,
    ) -> BTreeMap<crate::layout::NodeId, String> {
        let mut out = BTreeMap::new();
        let mut stack: Vec<&Node> = vec![committed];
        while let Some(node) = stack.pop() {
            for child in &node.children {
                stack.push(child);
            }
            if node.kind != "TextField" {
                continue;
            }
            let Some(PropValue::State(handle)) = node
                .props
                .iter()
                .find(|(name, _)| name == "value")
                .map(|(_, value)| value)
            else {
                continue;
            };
            if *handle == 0 {
                continue;
            }
            let Some(rec) = self.states.get((*handle - 1) as usize) else {
                continue;
            };
            let Ok(cell) = Rc::clone(&rec.cell).downcast::<RefCell<StateCell<String>>>() else {
                continue;
            };
            let Ok(cell) = cell.try_borrow() else {
                continue;
            };
            let Some(value) = cell.value.clone() else {
                continue;
            };
            out.insert(crate::layout::NodeId::from_context(&node.ctx), value);
        }
        out
    }
}

impl Context {
    /// Reconstruct a context from its frame path (ADR-0051; used only for
    /// dirty marking of the slot owner by the pre-dispatch write path).
    pub(crate) fn from_path(path: Vec<(u64, Key)>) -> Self {
        Self { path }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn element_builds_tree_with_props_and_children() {
        let rt = UiRuntime::new();
        let ctx = Context::root().child(0, Key::none());
        let text = rt.element(
            &ctx,
            "Text",
            vec![
                ("text".into(), PropValue::Str("hi".into())),
                ("role".into(), PropValue::None),
            ],
        );
        let column = rt.element(
            &ctx,
            "Column",
            vec![
                ("gap".into(), PropValue::F32(4.0)),
                ("children".into(), PropValue::Nodes(vec![text])),
            ],
        );
        assert_eq!(column.count(), 2);
        assert_eq!(column.children[0].kind, "Text");
        assert_eq!(column.children[0].ctx.path(), ctx.path());
        let rendered = column.render();
        assert!(rendered.contains("Column(gap: 4)"), "{rendered}");
        assert!(
            rendered.contains("  Text(text: \"hi\", role: <none>)"),
            "{rendered}"
        );
    }

    #[test]
    fn fragment_wraps_children() {
        let rt = UiRuntime::new();
        let ctx = Context::root();
        let leaf = rt.element(
            &ctx,
            "Text",
            vec![("text".into(), PropValue::Str("x".into()))],
        );
        let frag = rt.fragment(&ctx, vec![leaf]);
        assert_eq!(frag.kind, "Fragment");
        assert_eq!(frag.count(), 2);
        assert!(frag.render().starts_with("Fragment()\n  Text("));
    }

    #[test]
    fn context_frames_accumulate_paths() {
        let root = Context::root();
        let child = root.child(3, Key::index(1));
        let grandchild = child.child(0, Key::none());
        assert!(root.path().is_empty());
        assert_eq!(child.path().len(), 1);
        assert_eq!(grandchild.path().len(), 2);
        assert_eq!(grandchild.path()[0], (3, Key::index(1)));
        // Distinct frames are distinct identities (§4.6).
        assert_ne!(root.child(0, Key::none()), root.child(1, Key::none()));
        // `keyed` adds a loop frame without consuming a slot ordinal.
        let keyed = child.keyed(Key::from_str("k"));
        assert_eq!(keyed.path(), &[(3, Key::index(1)), (0, Key::from_str("k"))]);
    }

    #[test]
    fn keys_are_distinct_and_deterministic() {
        assert_eq!(Key::none().raw(), 0);
        assert_ne!(Key::index(0).raw(), 0);
        assert_ne!(Key::index(0), Key::index(1));
        assert_eq!(Key::from_i64(42), Key::from_i64(42));
        assert_eq!(Key::from_str("abc"), Key::from_str("abc"));
        assert_ne!(Key::from_str("abc"), Key::from_str("abd"));
        assert_ne!(Key::from_i64(0), Key::none());
    }

    #[test]
    fn state_slot_initialises_once_and_tracks_freshness() {
        let mut rt = UiRuntime::new();
        let ctx = Context::root().child(0, Key::none());
        let mut inits = 0;
        let s1 = rt.state_slot(&ctx, 0, || {
            inits += 1;
            false
        });
        assert!(s1.take_fresh());
        assert!(!s1.take_fresh(), "freshness is consumed once");
        s1.set(true);

        // Same (ctx, ordinal): initializer must NOT run again (§9.3.1).
        let s2 = rt.state_slot(&ctx, 0, || {
            inits += 1;
            false
        });
        assert_eq!(inits, 1);
        assert!(!s2.take_fresh());
        assert!(s2.get(), "state survives through the second handle");

        // A different ordinal is a different slot.
        let s3 = rt.state_slot(&ctx, 1, || {
            inits += 1;
            7i32
        });
        assert_eq!(inits, 2);
        assert!(s3.take_fresh());
        assert_eq!(s3.get(), 7);

        // A different instance (context path) gets its own slots.
        let other = rt.state_slot(&ctx.child(9, Key::none()), 0, || {
            inits += 1;
            false
        });
        assert_eq!(inits, 3);
        assert!(other.take_fresh());
    }

    #[test]
    fn state_update_exclusive_access() {
        let mut rt = UiRuntime::new();
        let ctx = Context::root();
        let state = rt.state_slot(&ctx, 0, || 10i32);
        let other = rt.state_slot(&ctx, 1, || 0i32);
        state.update(|v| {
            *v += 1;
            other.set(*v);
        });
        assert_eq!(other.get(), 11);
        assert!(
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                state.update(|_| {
                    let _ = state.get();
                });
            }))
            .is_err()
        );
        assert_eq!(state.get(), 11);
    }

    #[test]
    fn state_with_supports_shared_reentrancy_and_rejects_write() {
        let mut rt = UiRuntime::new();
        let ctx = Context::root().child(0, Key::none());
        let state = rt.state_slot(&ctx, 0, || 10i32);
        assert_eq!(state.with(|v| *v + 1), 11);
        assert_eq!(state.with(|v| state.get() + *v), 20);
        assert_eq!(state.with(|v| state.with(|w| *w + *v)), 20);

        let write = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            state.with(|_| state.set(20));
        }));
        assert!(write.is_err(), "same-slot write during with must panic");
        assert_eq!(state.get(), 10, "the forbidden write did not occur");
    }

    #[test]
    fn handler_stores_and_invokes_closure() {
        let mut rt = UiRuntime::new();
        let got = Rc::new(RefCell::new(None));
        let sink = Rc::clone(&got);
        let handler = rt.handler_new(move |n: i32| *sink.borrow_mut() = Some(n));
        assert_eq!(handler.id(), 1);
        handler.call(5);
        assert_eq!(*got.borrow(), Some(5));
        let second = rt.handler_new(|_: i32| {});
        assert_eq!(second.id(), 2);
    }

    // -- erased handler table (ADR-0020 Option C / STATE_MODEL §14.1) -----

    fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
        match payload.downcast::<String>() {
            Ok(msg) => *msg,
            Err(payload) => match payload.downcast::<&'static str>() {
                Ok(msg) => (*msg).to_string(),
                Err(_) => "<non-string panic>".to_string(),
            },
        }
    }

    #[test]
    fn handler_ref_packs_idx_and_generation_like_the_c_handle() {
        assert_eq!(
            HandlerRef {
                idx: 0,
                generation: 0
            }
            .pack(),
            0
        );
        assert_eq!(
            HandlerRef {
                idx: 2,
                generation: 1
            }
            .pack(),
            (1u64 << 32) | 2
        );
        for (idx, generation) in [(1u32, 1u32), (7, 3), (1234, 65535)] {
            let href = HandlerRef { idx, generation };
            assert_eq!(HandlerRef::unpack(href.pack()), href);
        }
        // The null handle never resolves.
        let table = HandlerTable::new();
        assert!(!table.is_live(0));
        assert!(table.refs(0).is_none());
    }

    #[test]
    fn handler_table_lifecycle_refcounts() {
        let table = HandlerTable::new();
        let calls = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&calls);
        let handle = table.new_erased(move |event: &[u8]| {
            sink.borrow_mut().push(event.to_vec());
        });
        assert_eq!(table.refs(handle), Some(1));
        assert_eq!(table.live_count(), 1);

        // retain == Handler::clone: refs 2, same handle, no new slot.
        let clone = table.retain(handle);
        assert_eq!(clone, handle);
        assert_eq!(table.refs(handle), Some(2));
        assert_eq!(table.slot_count(), 1);

        table.call(handle, &[1, 2, 3, 4]);
        assert_eq!(calls.borrow().as_slice(), &[vec![1u8, 2, 3, 4]]);
        // The temporary retain taken for dispatch is balanced again.
        assert_eq!(table.refs(handle), Some(2));

        // First release: still alive, the clone still works.
        table.release(handle);
        assert_eq!(table.refs(clone), Some(1));
        assert!(table.is_live(clone));
        table.call(clone, &[9]);
        assert_eq!(calls.borrow().len(), 2);

        // Second release: final, the slot is reclaimed.
        table.release(clone);
        assert!(!table.is_live(clone));
        assert_eq!(table.live_count(), 0);
        assert_eq!(table.slot_count(), 1, "the dead slot is kept for reuse");
    }

    #[test]
    fn handler_table_drops_the_environment_exactly_once() {
        // A non-Copy capture owned by the closure is dropped once at final
        // release; a clone keeps it alive past the first release
        // (requirement 3: previous handlers survive until replacement).
        struct Tracked(Rc<RefCell<i32>>);
        impl Drop for Tracked {
            fn drop(&mut self) {
                *self.0.borrow_mut() += 1;
            }
        }
        let drops = Rc::new(RefCell::new(0));
        let table = HandlerTable::new();
        let capture = Tracked(Rc::clone(&drops));
        let handle = table.new_erased(move |_: &[u8]| {
            let _ = &capture;
        });
        let clone = table.retain(handle);
        table.release(handle);
        assert_eq!(*drops.borrow(), 0, "the clone still owns the capture");
        table.release(clone);
        assert_eq!(*drops.borrow(), 1, "dropped exactly once at final release");
    }

    #[test]
    fn handler_table_stale_call_panics() {
        let table = HandlerTable::new();
        let handle = table.new_erased(|_: &[u8]| {});
        table.release(handle);

        let stale = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            table.call(handle, &[0]);
        }))
        .expect_err("a call on a released handle must panic");
        let msg = panic_message(stale);
        assert!(
            msg.contains("handler call after replace/drop (stale handle)"),
            "{msg}"
        );

        let null = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            table.call(0, &[0]);
        }));
        assert!(null.is_err(), "the null handle must not be callable");
    }

    #[test]
    fn handler_table_stale_retain_release_and_replace_panic() {
        let table = HandlerTable::new();
        let dead = table.new_erased(|_: &[u8]| {});
        table.release(dead);

        let retain = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            table.retain(dead);
        }));
        assert!(retain.is_err(), "retain of a stale handle must panic");

        let release = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            table.release(dead);
        }));
        assert!(release.is_err(), "a double release must panic");

        let old = table.new_erased(|_: &[u8]| {});
        let new = table.new_erased(|_: &[u8]| {});
        table.replace(old, new);
        assert!(!table.is_live(old), "replace released the old reference");
        let stale_old = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            table.replace(old, new);
        }));
        assert!(stale_old.is_err(), "replace with a stale old handle panics");

        let live = table.new_erased(|_: &[u8]| {});
        table.release(live);
        let stale_new = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            table.replace(new, live);
        }));
        assert!(stale_new.is_err(), "replace with a stale new handle panics");
        assert!(
            table.is_live(new),
            "a failed replace must not release the old reference"
        );
        table.release(new);
    }

    #[test]
    fn handler_table_replace_transfers_and_keeps_clones_alive() {
        let table = HandlerTable::new();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink_a = Rc::clone(&seen);
        let a = table.new_erased(move |event: &[u8]| {
            sink_a.borrow_mut().push(format!("a:{}", event[0]));
        });
        let sink_b = Rc::clone(&seen);
        let b = table.new_erased(move |event: &[u8]| {
            sink_b.borrow_mut().push(format!("b:{}", event[0]));
        });

        // An outstanding clone of A survives the replacement.
        let a_clone = table.retain(a);
        table.replace(a, b);
        assert!(
            table.is_live(a_clone),
            "outstanding clones survive replacement (requirement 3)"
        );
        assert_eq!(
            table.refs(a),
            Some(1),
            "the old committed reference was released; only the clone remains"
        );

        table.call(a_clone, &[1]);
        table.call(b, &[2]);
        assert_eq!(seen.borrow().as_slice(), &["a:1".to_string(), "b:2".into()]);
        table.release(a_clone);
        assert_eq!(table.live_count(), 1);
        table.release(b);
        assert_eq!(table.live_count(), 0);

        // replace(h, h) is a no-op, not a release.
        let same = table.new_erased(|_: &[u8]| {});
        table.replace(same, same);
        assert_eq!(table.refs(same), Some(1));
        table.call(same, &[]);
        table.release(same);
        assert!(!table.is_live(same));
    }

    #[test]
    fn handler_table_reentrant_replace_is_safe() {
        // The adapter replaces its own committed handler mid-call. The
        // temporary retain keeps the environment alive until the call
        // returns; the old environment is then dropped exactly once.
        struct Tracked(Rc<RefCell<i32>>);
        impl Drop for Tracked {
            fn drop(&mut self) {
                *self.0.borrow_mut() += 1;
            }
        }

        let table = Rc::new(HandlerTable::new());
        let drops = Rc::new(RefCell::new(0i32));
        let old_slot = Rc::new(std::cell::Cell::new(0u64));
        let new_slot = Rc::new(std::cell::Cell::new(0u64));
        let calls = Rc::new(std::cell::Cell::new(0i32));

        let new = {
            let calls = Rc::clone(&calls);
            let capture = Tracked(Rc::clone(&drops));
            table.new_erased(move |_: &[u8]| {
                calls.set(calls.get() + 100);
                let _ = &capture;
            })
        };
        new_slot.set(new);

        let old = {
            let table_for_closure = Rc::clone(&table);
            let old_slot = Rc::clone(&old_slot);
            let new_slot = Rc::clone(&new_slot);
            let calls = Rc::clone(&calls);
            let capture = Tracked(Rc::clone(&drops));
            table.new_erased(move |_: &[u8]| {
                calls.set(calls.get() + 1);
                let _ = &capture;
                // Reentrant replacement during dispatch.
                table_for_closure.replace(old_slot.get(), new_slot.get());
            })
        };
        old_slot.set(old);

        table.call(old, &[]); // must return normally, no panic
        assert_eq!(calls.get(), 1, "the old adapter ran once");
        assert!(!table.is_live(old), "old is stale after the replacement");
        assert!(table.is_live(new), "the replacement is live");
        assert_eq!(
            *drops.borrow(),
            1,
            "the old environment was dropped exactly once, at call return"
        );

        table.call(new, &[]);
        assert_eq!(calls.get(), 101);
        table.release(new);
        assert_eq!(*drops.borrow(), 2);
        assert_eq!(table.live_count(), 0);
    }

    #[test]
    fn handler_table_reuses_slots_with_a_fresh_generation() {
        let table = HandlerTable::new();
        let mut previous = 0u64;
        let mut previous_generation = 0u32;
        for i in 0..1000 {
            let handle = table.new_erased(|_: &[u8]| {});
            let href = HandlerRef::unpack(handle);
            assert_ne!(handle, 0);
            assert_ne!(href.generation, 0);
            if i > 0 {
                assert_ne!(handle, previous, "generation reuse must not collide");
                assert_eq!(
                    href.idx,
                    HandlerRef::unpack(previous).idx,
                    "the reclaimed slot is reused"
                );
                assert_eq!(
                    href.generation,
                    previous_generation + 1,
                    "the generation advances by one"
                );
            }
            previous = handle;
            previous_generation = href.generation;
            table.call(handle, &[i as u8]);
            table.release(handle);
        }
        assert_eq!(table.slot_count(), 1, "one slot served all 1000 handlers");
        assert_eq!(table.live_count(), 0);
        assert!(
            !table.is_live(previous),
            "the oldest handle never becomes valid again"
        );
    }

    #[test]
    fn handler_table_adapter_receives_env_and_exact_event_bytes() {
        let table = HandlerTable::new();
        let got = Rc::new(RefCell::new(None::<(String, Vec<u8>)>));
        let sink = Rc::clone(&got);
        // Non-Copy capture (String) owned by the handler's environment.
        let label = String::from("captured");
        let handle = table.new_erased(move |event: &[u8]| {
            *sink.borrow_mut() = Some((label.clone(), event.to_vec()));
        });
        let event: Vec<u8> = (0..16).collect();
        table.call(handle, &event);
        let (seen_label, seen_event) = got.borrow().clone().expect("adapter ran");
        assert_eq!(seen_label, "captured");
        assert_eq!(seen_event, event, "the adapter sees the exact event bytes");
        table.release(handle);
    }

    #[test]
    fn handler_table_is_parallel_to_the_legacy_handler_api() {
        // The legacy `Handler<E>` mirror keeps its own ids and is unaffected by
        // the handle table (9B.2-impl-a keeps both surfaces).
        let mut rt = UiRuntime::new();
        let table = HandlerTable::new();
        let legacy = rt.handler_new(|_: i32| {});
        let erased = table.new_erased(|_: &[u8]| {});
        assert_eq!(legacy.id(), 1);
        assert_eq!(HandlerRef::unpack(erased).idx, 1);
        assert_eq!(HandlerRef::unpack(erased).generation, 1);
        let _ = table.slot_count();
        table.release(erased);
    }

    #[test]
    fn hooks_register_and_replace_per_kind() {
        let mut rt = UiRuntime::new();
        let ctx = Context::root().child(0, Key::none());
        rt.hook_mount(&ctx, || {});
        rt.hook_update(&ctx, || {});
        assert!(rt.hook_registered(&ctx, HookKind::Mount));
        assert!(rt.hook_registered(&ctx, HookKind::Update));
        assert!(!rt.hook_registered(&ctx, HookKind::Unmount));
        // Re-render replaces the stored hook of the same kind (§9.3.1) —
        // registration stays single per (instance, kind).
        rt.hook_mount(&ctx, || {});
        assert!(rt.hook_registered(&ctx, HookKind::Mount));
        // Another instance keeps its own hooks.
        let other = ctx.child(1, Key::none());
        assert!(!rt.hook_registered(&other, HookKind::Mount));
    }

    #[test]
    fn hook_table_invokes_replaces_and_clears_noncopy_capture() {
        struct DropCounter(Rc<std::cell::Cell<usize>>);
        impl Drop for DropCounter {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }

        let table = HookTable::new();
        let ctx = Context::root().child(0, Key::none());
        let seen = Rc::new(std::cell::Cell::new(0));
        let drops = Rc::new(std::cell::Cell::new(0));
        let first_probe = DropCounter(Rc::clone(&drops));
        let first_seen = Rc::clone(&seen);
        table.set_erased(&ctx, HookKind::Mount, move || {
            let _keep_capture_alive = &first_probe;
            first_seen.set(1);
        });
        table.invoke(&ctx, HookKind::Mount);
        assert_eq!(seen.get(), 1);
        assert_eq!(drops.get(), 0);

        let second_probe = DropCounter(Rc::clone(&drops));
        let second_seen = Rc::clone(&seen);
        table.set_erased(&ctx, HookKind::Mount, move || {
            let _keep_capture_alive = &second_probe;
            second_seen.set(2);
        });
        assert_eq!(drops.get(), 1, "replace drops the old captured env");
        table.invoke(&ctx, HookKind::Mount);
        assert_eq!(seen.get(), 2);
        table.clear(&ctx, HookKind::Mount);
        assert_eq!(drops.get(), 2, "clear drops the current captured env");
        table.clear(&ctx, HookKind::Mount);
        table.invoke(&ctx, HookKind::Mount);
        assert_eq!(
            drops.get(),
            2,
            "clear is idempotent and empty invoke is a no-op"
        );
        assert!(!table.is_registered(&ctx, HookKind::Mount));
    }

    #[test]
    fn hook_table_reentrant_replace_defers_old_drop_until_invoke_returns() {
        struct DropCounter(Rc<std::cell::Cell<usize>>);
        impl Drop for DropCounter {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }

        let table = HookTable::new();
        let ctx = Context::root().child(0, Key::none());
        let drops = Rc::new(std::cell::Cell::new(0));
        let seen = Rc::new(std::cell::Cell::new(0));
        let old_probe = DropCounter(Rc::clone(&drops));
        let reentrant_table = table.clone();
        let reentrant_ctx = ctx.clone();
        let reentrant_drops = Rc::clone(&drops);
        let old_seen = Rc::clone(&seen);
        let seen_for_next = Rc::clone(&seen);
        let check_drop_deferred = Rc::clone(&drops);
        table.set_erased(&ctx, HookKind::Update, move || {
            let _keep_capture_alive = &old_probe;
            old_seen.set(10);
            let new_probe = DropCounter(Rc::clone(&reentrant_drops));
            let new_seen = Rc::clone(&seen_for_next);
            reentrant_table.set_erased(&reentrant_ctx, HookKind::Update, move || {
                let _keep_capture_alive = &new_probe;
                new_seen.set(20);
            });
            assert_eq!(
                check_drop_deferred.get(),
                0,
                "the temporary invocation retain keeps the old env alive"
            );
        });

        table.invoke(&ctx, HookKind::Update);
        assert_eq!(seen.get(), 10);
        assert_eq!(drops.get(), 1, "old env drops after the adapter returns");
        table.invoke(&ctx, HookKind::Update);
        assert_eq!(seen.get(), 20, "the reentrant replacement is now current");
        table.clear(&ctx, HookKind::Update);
        assert_eq!(drops.get(), 2);
    }

    #[test]
    fn v01_like_sequence_builds_inspectable_tree() {
        // The V-01 (Toggle) lowering sequence through the builtins:
        // state slot → element child frames → handler → Column with a
        // conditional Button child (open == false skips the embed).
        let mut rt = UiRuntime::new();
        let root = Context::root();
        let open = rt.state_slot(&root, 0, || false);
        let c0 = root.child(0, Key::none());

        let c1 = c0.child(1, Key::none());
        let handler = rt.handler_new({
            let open = open.clone();
            move |_: ()| open.set(!open.get())
        });
        let button = rt.element(
            &c1,
            "Button",
            vec![
                ("label".into(), PropValue::Str("toggle".into())),
                ("on_click".into(), PropValue::Handler(handler.id())),
                ("enabled".into(), PropValue::None),
                ("a11y_label".into(), PropValue::None),
            ],
        );

        let mut kids = vec![button];
        if open.get() {
            // Skipped while `open == false` — mirrors V-01's `if`.
            kids.push(rt.element(&c0.child(2, Key::none()), "Text", vec![]));
        }
        let column = rt.element(
            &c0,
            "Column",
            vec![
                ("gap".into(), PropValue::F32(4.0)),
                ("children".into(), PropValue::Nodes(kids)),
            ],
        );

        assert_eq!(column.count(), 2, "Column + Button only while closed");
        let button_node = column.find("Button").expect("Button child");
        assert_eq!(
            button_node.props[1],
            ("on_click".into(), PropValue::Handler(1))
        );
        let rendered = column.render();
        assert!(rendered.contains("Column(gap: 4)"), "{rendered}");
        assert!(
            rendered.contains("Button(label: \"toggle\", on_click: <handler#1>"),
            "{rendered}"
        );
        // The handler still works after the tree was built.
        handler.call(());
        assert!(open.get(), "closure captured the state handle");
    }

    #[test]
    fn dirty_set_deduplicates_queries_and_take_removes_one_component() {
        let table = DependencyTable::new();
        let first = Context::root().child(0, Key::none());
        let second = Context::root().child(1, Key::none());

        assert_eq!(table.dirty_count(), 0);
        assert!(table.dirty_components().is_empty());
        assert!(!table.dirty_is_dirty(&first));
        assert!(!table.dirty_take(&first));

        table.inner.borrow_mut().dirty.insert(first.clone());
        table.inner.borrow_mut().dirty.insert(first.clone());
        table.inner.borrow_mut().dirty.insert(second.clone());
        assert_eq!(table.dirty_count(), 2, "set insertion deduplicates");
        assert!(table.dirty_is_dirty(&first));
        assert_eq!(
            table.dirty_components(),
            BTreeSet::from([first.clone(), second.clone()])
        );

        assert!(table.dirty_take(&first));
        assert!(!table.dirty_is_dirty(&first));
        assert_eq!(table.dirty_count(), 1);
        // A write after the render attempt starts can enqueue it for a later
        // logical tick, matching STATE_MODEL §5.1.
        table.inner.borrow_mut().dirty.insert(first.clone());
        assert!(table.dirty_is_dirty(&first));
        assert!(table.dirty_take(&first));
        assert!(table.dirty_take(&second));
        assert_eq!(table.dirty_count(), 0);
    }

    #[test]
    fn state_set_dirties_owner_not_readers_and_equal_writes_coalesce() {
        let mut rt = UiRuntime::new();
        let owner = Context::root().child(0, Key::none());
        let reader_a = owner.child(1, Key::none());
        let reader_b = owner.child(2, Key::none());

        // Initial state creation is not a user write, even when performed
        // during the component's first render.
        rt.render_begin(&owner);
        let state = rt.state_slot(&owner, 0, || 10i32);
        rt.render_commit(&owner);
        let id = state.state_id().clone();
        assert_eq!(rt.dirty_count(), 0);

        rt.render_begin(&reader_a);
        assert_eq!(state.get(), 10);
        rt.render_commit(&reader_a);
        rt.render_begin(&reader_b);
        assert_eq!(state.get_clone(), 10);
        rt.render_commit(&reader_b);
        assert_eq!(rt.dependency_reader_count(&id), 2);

        // The published model dirties the owner, not the reverse-index readers.
        state.set(10); // equal value still invalidates
        assert!(rt.dirty_is_dirty(&owner));
        assert!(!rt.dirty_is_dirty(&reader_a));
        assert!(!rt.dirty_is_dirty(&reader_b));
        assert_eq!(rt.dirty_count(), 1);

        state.set(10);
        assert_eq!(rt.dirty_count(), 1, "repeated writes deduplicate the owner");
        assert!(rt.dirty_take(&owner));

        assert_eq!(state.replace(10), 10, "replace returns the previous value");
        assert!(rt.dirty_is_dirty(&owner), "equal replace dirties the owner");
        assert!(!rt.dirty_is_dirty(&reader_a));
        assert!(!rt.dirty_is_dirty(&reader_b));
        assert!(rt.dirty_take(&owner));

        state.update(|_| {}); // successful no-op still dirties
        assert!(rt.dirty_is_dirty(&owner), "update dirties after completion");
        assert!(!rt.dirty_is_dirty(&reader_a));
        assert!(!rt.dirty_is_dirty(&reader_b));
        assert!(rt.dirty_take(&owner));

        let before_read = rt.dirty_count();
        assert_eq!(state.get(), 10);
        assert_eq!(state.get_clone(), 10);
        assert_eq!(state.with(|value| *value), 10);
        assert_eq!(rt.dirty_count(), before_read, "reads do not dirty");
    }

    #[test]
    fn context_tree_navigation_depth_and_ancestry() {
        let root = Context::root();
        let child = root.child(1, Key::none());
        let grandchild = child.child(2, Key::none());
        let sibling = root.child(2, Key::none());

        assert_eq!(root.depth(), 0);
        assert_eq!(child.depth(), 1);
        assert_eq!(grandchild.depth(), 2);

        assert!(root.is_ancestor_of(&child));
        assert!(root.is_ancestor_of(&grandchild));
        assert!(child.is_ancestor_of(&grandchild));
        // Proper ancestry only: no self-ancestry, no upward or sibling links.
        assert!(!root.is_ancestor_of(&root));
        assert!(!grandchild.is_ancestor_of(&child));
        assert!(!child.is_ancestor_of(&root));
        assert!(!child.is_ancestor_of(&sibling));
        assert!(!sibling.is_ancestor_of(&child));
    }

    #[test]
    fn schedule_compute_empty_single_owner_and_frame_batching() {
        let mut rt = UiRuntime::new();

        // A — no writes: empty schedule.
        assert!(rt.schedule_compute().is_empty());

        // B — a single dirty owner is scheduled alone.
        let owner = Context::root().child(801, Key::none());
        let state = rt.state_slot(&owner, 800, || 1i32);
        state.set(1);
        assert!(rt.dirty_is_dirty(&owner));
        assert_eq!(rt.schedule_compute(), vec![owner.clone()]);

        // H — frame batching: repeated writes in one frame coalesce to one
        // schedule entry; recomputation is deterministic and never mutates
        // the pending set (§5.1 draining happens at render attempt).
        state.set(1);
        assert_eq!(rt.dirty_count(), 1);
        assert_eq!(rt.schedule_compute(), vec![owner.clone()]);
        assert_eq!(rt.dirty_count(), 1);
        assert!(rt.dirty_take(&owner));
        assert!(rt.schedule_compute().is_empty());
    }

    #[test]
    fn schedule_compute_parent_reconciliation_covers_child() {
        let mut rt = UiRuntime::new();
        let base = Context::root();
        let parent = base.child(802, Key::none());
        let child = parent.child(1, Key::none());

        // The child reads slot Y of the clean root — a different owner
        // than the slot being written.
        let root_state = rt.state_slot(&base, 802, || 1i32);
        let parent_state = rt.state_slot(&parent, 801, || 1i32);
        rt.render_begin(&child);
        let _ = root_state.get();
        rt.render_commit(&child);
        assert_eq!(rt.dependency_reader_count(root_state.state_id()), 1);

        // C — parent reconciliation: only the parent is scheduled; the
        // child re-renders through the parent's new subtree.
        parent_state.set(1);
        assert_eq!(rt.schedule_compute(), vec![parent]);
    }

    #[test]
    fn schedule_compute_targets_readers_outside_the_owner_subtree() {
        let mut rt = UiRuntime::new();
        let base = Context::root();
        let owner = base.child(803, Key::none());
        let reader = base.child(804, Key::none()); // sibling, not covered
        let state = rt.state_slot(&owner, 803, || 1i32);

        rt.render_begin(&reader);
        let _ = state.get();
        rt.render_commit(&reader);
        assert!(rt.dependency_has_reader(state.state_id(), &reader));

        // D — the reader index targets the uncovered reader directly.
        state.set(1);
        assert_eq!(rt.schedule_compute(), vec![owner.clone(), reader]);
    }

    #[test]
    fn schedule_compute_skips_reader_covered_by_parent() {
        let mut rt = UiRuntime::new();
        let base = Context::root();
        let owner = base.child(805, Key::none());
        let reader = owner.child(1, Key::none()); // descendant of owner
        let state = rt.state_slot(&owner, 804, || 1i32);

        rt.render_begin(&reader);
        let _ = state.get();
        rt.render_commit(&reader);

        // E — parent reconciliation already reaches the reader, so it is
        // pruned from the schedule (§11).
        state.set(1);
        assert_eq!(rt.schedule_compute(), vec![owner]);
    }

    #[test]
    fn schedule_compute_dirty_child_does_not_schedule_clean_parent() {
        let mut rt = UiRuntime::new();
        let base = Context::root();
        let parent = base.child(806, Key::none());
        let child = parent.child(1, Key::none());
        let state = rt.state_slot(&child, 805, || 1i32);

        // F — the dirty child schedules itself; the clean parent does not
        // re-render (§5.2 reconciles dirty components and their
        // descendants; UI_LANGUAGE §6.6 re-renders the written owner).
        state.set(1);
        assert!(rt.dirty_is_dirty(&child));
        assert!(!rt.dirty_is_dirty(&parent));
        assert_eq!(rt.schedule_compute(), vec![child]);
    }

    #[test]
    fn schedule_compute_orders_parents_before_children() {
        let mut rt = UiRuntime::new();
        let base = Context::root();
        let parent = base.child(807, Key::none());
        let child = parent.child(1, Key::none());
        let parent_state = rt.state_slot(&parent, 806, || 1i32);
        let child_state = rt.state_slot(&child, 807, || 1i32);

        child_state.set(1); // child written first
        parent_state.set(1);

        // G — deterministic tree order: parent before child even though
        // the child was dirtied first (§5.2, same logical frame).
        assert_eq!(rt.schedule_compute(), vec![parent, child]);
    }

    #[test]
    fn schedule_compute_includes_multiple_uncovered_readers() {
        let mut rt = UiRuntime::new();
        let base = Context::root();
        let owner = base.child(808, Key::none());
        let reader1 = base.child(809, Key::none());
        let reader2 = base.child(810, Key::none());
        let state = rt.state_slot(&owner, 808, || 1i32);

        rt.render_begin(&reader1);
        let _ = state.get();
        rt.render_commit(&reader1);
        rt.render_begin(&reader2);
        let _ = state.get();
        rt.render_commit(&reader2);
        assert_eq!(rt.dependency_reader_count(state.state_id()), 2);

        // I — owner first, then both uncovered readers in deterministic
        // (path) order.
        state.set(1);
        assert_eq!(rt.schedule_compute(), vec![owner, reader1, reader2]);
    }

    #[test]
    fn schedule_compute_drops_reader_whose_edge_was_removed() {
        let mut rt = UiRuntime::new();
        let base = Context::root();
        let owner = base.child(811, Key::none());
        let reader = base.child(812, Key::none());
        let state = rt.state_slot(&owner, 809, || 1i32);

        rt.render_begin(&reader);
        let _ = state.get();
        rt.render_commit(&reader);
        assert_eq!(rt.dependency_reader_count(state.state_id()), 1);

        // J — branch change: the second render commits without reading
        // the slot, so the reverse edge disappears.
        rt.render_begin(&reader);
        rt.render_commit(&reader);
        assert_eq!(rt.dependency_reader_count(state.state_id()), 0);

        state.set(1);
        assert_eq!(rt.schedule_compute(), vec![owner]);
    }

    #[test]
    fn state_write_during_render_panics_without_mutation_or_dirtying() {
        let mut rt = UiRuntime::new();
        let owner = Context::root().child(0, Key::none());
        let state = rt.state_slot(&owner, 0, || 1i32);

        rt.render_begin(&owner);
        let set = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            state.set(2);
        }));
        let replace = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            state.replace(3);
        }));
        let update = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            state.update(|value| *value = 4);
        }));
        assert!(set.is_err(), "set during render is forbidden");
        assert!(replace.is_err(), "replace during render is forbidden");
        assert!(update.is_err(), "update during render is forbidden");
        assert_eq!(state.get(), 1, "rejected writes must not mutate state");
        rt.render_abort(&owner);
        assert!(!rt.dirty_is_dirty(&owner));
        assert_eq!(state.get(), 1);
    }

    #[test]
    fn dependency_read_collection_commits_get_get_clone_and_with() {
        let mut rt = UiRuntime::new();
        let ctx = Context::root().child(0, Key::none());
        let number = rt.state_slot(&ctx, 0, || 4i32);
        let other = rt.state_slot(&ctx, 1, || 9i32);
        let number_id = number.state_id().clone();
        let other_id = other.state_id().clone();

        // Repeated reads of one slot are one edge; get, get_clone, and with
        // all participate, while a second slot adds a second edge.
        rt.render_begin(&ctx);
        assert_eq!(number.get(), 4);
        assert_eq!(number.get_clone(), 4);
        assert_eq!(number.with(|value| *value + 1), 5);
        assert_eq!(other.get(), 9);
        assert_eq!(rt.dependency_read_count(&ctx), 0, "temporary until commit");
        rt.render_commit(&ctx);

        assert_eq!(rt.dependency_read_count(&ctx), 2);
        assert!(rt.dependency_has_read(&ctx, &number_id));
        assert!(rt.dependency_has_read(&ctx, &other_id));
        assert!(rt.dependency_has_reader(&number_id, &ctx));
        assert!(rt.dependency_has_reader(&other_id, &ctx));
        assert_eq!(rt.dependency_reader_count(&number_id), 1);
    }

    #[test]
    fn dependency_commit_replaces_branch_reads_and_abort_preserves_old_set() {
        let mut rt = UiRuntime::new();
        let ctx = Context::root();
        let first = rt.state_slot(&ctx, 0, || true);
        let second = rt.state_slot(&ctx, 1, || 7i32);
        let first_id = first.state_id().clone();
        let second_id = second.state_id().clone();

        rt.render_begin(&ctx);
        assert!(first.get());
        rt.render_commit(&ctx);
        assert!(rt.dependency_has_read(&ctx, &first_id));

        // A successful render that skips the first branch removes its edge.
        rt.render_begin(&ctx);
        assert_eq!(second.get(), 7);
        rt.render_commit(&ctx);
        assert!(!rt.dependency_has_read(&ctx, &first_id));
        assert!(!rt.dependency_has_reader(&first_id, &ctx));
        assert!(rt.dependency_has_read(&ctx, &second_id));

        // An aborted render may read anything it likes, but cannot replace the
        // last successful set or its reverse edges.
        rt.render_begin(&ctx);
        assert!(first.get());
        rt.render_abort(&ctx);
        assert!(!rt.dependency_has_read(&ctx, &first_id));
        assert!(rt.dependency_has_read(&ctx, &second_id));
        assert!(!rt.dependency_has_reader(&first_id, &ctx));
        assert!(rt.dependency_has_reader(&second_id, &ctx));
    }

    #[test]
    fn dependency_nested_and_shared_readers_are_independent() {
        let mut rt = UiRuntime::new();
        let parent = Context::root();
        let child = parent.child(3, Key::none());
        let other = parent.child(4, Key::none());
        let shared = rt.state_slot(&child, 0, || 11i32);
        let parent_state = rt.state_slot(&parent, 0, || 12i32);
        let shared_id = shared.state_id().clone();
        let parent_id = parent_state.state_id().clone();

        rt.render_begin(&parent);
        assert_eq!(parent_state.get(), 12);
        rt.render_begin(&child);
        assert_eq!(shared.get(), 11);
        rt.render_commit(&child);
        assert!(rt.dependency_has_read(&child, &shared_id));
        assert!(!rt.dependency_has_read(&parent, &shared_id));
        assert!(rt.dependency_has_reader(&shared_id, &child));
        assert!(!rt.dependency_has_reader(&shared_id, &parent));
        rt.render_commit(&parent);
        assert!(rt.dependency_has_read(&parent, &parent_id));
        assert!(!rt.dependency_has_read(&parent, &shared_id));

        // A second component reading the same slot extends only the reverse
        // reader set; it does not duplicate or steal the first component edge.
        rt.render_begin(&other);
        assert_eq!(shared.get(), 11);
        rt.render_commit(&other);
        assert_eq!(rt.dependency_reader_count(&shared_id), 2);
        assert!(rt.dependency_has_reader(&shared_id, &child));
        assert!(rt.dependency_has_reader(&shared_id, &other));
        assert!(!rt.dependency_has_reader(&shared_id, &parent));
    }

    #[test]
    fn dependency_non_render_reads_and_graph_cleanup() {
        let mut rt = UiRuntime::new();
        let first_ctx = Context::root().child(0, Key::none());
        let second_ctx = Context::root().child(1, Key::none());
        let state = rt.state_slot(&first_ctx, 0, || String::from("owned"));
        let id = state.state_id().clone();

        // Handler/hook/task-like host reads have no active render frame.
        assert_eq!(state.get_clone(), "owned");
        assert_eq!(state.with(|value| value.len()), 5);

        let handler_state = state.clone();
        let handler = rt.handler_new(move |_: ()| {
            let _ = handler_state.get();
        });
        handler.call(());
        let hook_state = state.clone();
        rt.hook_mount(&second_ctx, move || {
            let _ = hook_state.get();
        });
        rt.hook_invoke(&second_ctx, HookKind::Mount);
        assert_eq!(rt.dependency_read_count(&second_ctx), 0);
        assert_eq!(rt.dependency_reader_count(&id), 0);

        rt.render_begin(&second_ctx);
        assert_eq!(state.get_clone(), "owned");
        rt.render_commit(&second_ctx);
        assert!(rt.dependency_has_read(&second_ctx, &id));
        assert!(rt.dependency_has_reader(&id, &second_ctx));

        rt.dependency_remove_state(&id);
        assert!(!rt.dependency_has_read(&second_ctx, &id));
        assert_eq!(rt.dependency_reader_count(&id), 0);

        rt.render_begin(&first_ctx);
        assert_eq!(state.get(), "owned");
        rt.render_commit(&first_ctx);
        assert!(rt.dependency_has_reader(&id, &first_ctx));
        rt.dependency_remove_component(&first_ctx);
        assert_eq!(rt.dependency_read_count(&first_ctx), 0);
        assert!(!rt.dependency_has_reader(&id, &first_ctx));
    }

    #[test]
    fn schedule_execute_empty_and_single_dirty_owner() {
        let mut rt = UiRuntime::new();
        assert_eq!(rt.schedule_execute(), 0);

        let root = Context::root();
        let count = rt.state_slot(&root, 0, || 0i32);
        let c_render = count.clone();
        rt.render_begin(&root);
        let initial = rt.element(
            &root.child(0, Key::none()),
            "Text",
            vec![(
                "text".into(),
                PropValue::Str(format!("count={}", count.get())),
            )],
        );
        rt.render_commit(&root);

        let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
        let l_upd = Rc::clone(&log);
        rt.hook_update(&root, move || l_upd.borrow_mut().push("update"));
        rt.component_register(&root, move |rt, ctx| {
            rt.render_begin(ctx);
            let v = c_render.get();
            let n = rt.element(
                &ctx.child(0, Key::none()),
                "Text",
                vec![("text".into(), PropValue::Str(format!("count={v}")))],
            );
            rt.render_commit(ctx);
            Some(n)
        });
        rt.tree_set_root(&root, initial);

        count.set(42);
        assert_eq!(rt.dirty_count(), 1);
        assert_eq!(rt.schedule_execute(), 1);
        assert_eq!(rt.dirty_count(), 0);
        assert_eq!(
            rt.tree_root().unwrap().render(),
            "Text(text: \"count=42\")\n"
        );
        assert_eq!(*log.borrow(), vec!["update"]);
    }

    #[test]
    fn schedule_execute_parent_reconciliation_and_both_dirty() {
        let mut rt = UiRuntime::new();
        let parent = Context::root();
        let child = parent.child(1, Key::none());
        let p_state = rt.state_slot(&parent, 0, || 1i32);
        let c_state = rt.state_slot(&child, 0, || 10i32);
        let child_renders = Rc::new(RefCell::new(0usize));
        let hook_log = Rc::new(RefCell::new(Vec::<&'static str>::new()));

        let build_child = {
            let c_state = c_state.clone();
            let child_renders = Rc::clone(&child_renders);
            let child_ctx = child.clone();
            Rc::new(move |rt: &mut UiRuntime| {
                rt.render_begin(&child_ctx);
                *child_renders.borrow_mut() += 1;
                let n = rt.element(
                    &child_ctx.child(0, Key::none()),
                    "Text",
                    vec![(
                        "text".into(),
                        PropValue::Str(format!("c={}", c_state.get())),
                    )],
                );
                rt.render_commit(&child_ctx);
                n
            })
        };

        rt.render_begin(&parent);
        let init_child = build_child(&mut rt);
        let pv = p_state.get();
        let init_root = rt.element(
            &parent.child(0, Key::none()),
            "Column",
            vec![
                ("tag".into(), PropValue::I64(pv.into())),
                ("children".into(), PropValue::Nodes(vec![init_child])),
            ],
        );
        rt.render_commit(&parent);
        *child_renders.borrow_mut() = 0;

        let p_h = Rc::clone(&hook_log);
        let c_h = Rc::clone(&hook_log);
        rt.hook_update(&parent, move || p_h.borrow_mut().push("parent"));
        rt.hook_update(&child, move || c_h.borrow_mut().push("child"));

        let p_for_p = p_state.clone();
        let bc_for_p = Rc::clone(&build_child);
        rt.component_register(&parent, move |rt, ctx| {
            rt.render_begin(ctx);
            let ch = bc_for_p(rt);
            let v = p_for_p.get();
            let n = rt.element(
                &ctx.child(0, Key::none()),
                "Column",
                vec![
                    ("tag".into(), PropValue::I64(v.into())),
                    ("children".into(), PropValue::Nodes(vec![ch])),
                ],
            );
            rt.render_commit(ctx);
            Some(n)
        });
        let bc_for_c = Rc::clone(&build_child);
        rt.component_register(&child, move |rt, _ctx| Some(bc_for_c(rt)));
        rt.tree_set_root(&parent, init_root);

        // Case G: dirty child first, then parent -> child renders ONCE and
        // update hooks fire children-first (child, then parent).
        c_state.set(20);
        p_state.set(2);
        assert_eq!(rt.schedule_compute(), vec![parent.clone(), child.clone()]);
        assert_eq!(rt.schedule_execute(), 1);
        assert_eq!(*child_renders.borrow(), 1);
        assert_eq!(rt.dirty_count(), 0);
        assert_eq!(*hook_log.borrow(), vec!["child", "parent"]);
        assert!(rt.tree_root().unwrap().render().contains("c=20"));

        // Case F: dirty child only -> clean parent stays untouched.
        hook_log.borrow_mut().clear();
        *child_renders.borrow_mut() = 0;
        c_state.set(30);
        assert_eq!(rt.schedule_execute(), 1);
        assert_eq!(*child_renders.borrow(), 1);
        assert_eq!(*hook_log.borrow(), vec!["child"]);
        assert!(rt.tree_root().unwrap().render().contains("c=30"));
    }

    #[test]
    fn schedule_execute_reader_not_covered_and_source_order_hooks() {
        let mut rt = UiRuntime::new();
        let root = Context::root();
        let owner = root.child(1, Key::none());
        let reader = root.child(2, Key::none());
        let shared = rt.state_slot(&owner, 0, || 1i32);

        let build_owner = {
            let shared = shared.clone();
            move |rt: &mut UiRuntime, ctx: &Context| {
                rt.render_begin(ctx);
                let v = shared.get();
                let n = rt.element(
                    &ctx.child(0, Key::none()),
                    "Text",
                    vec![("text".into(), PropValue::Str(format!("o={v}")))],
                );
                rt.render_commit(ctx);
                Some(n)
            }
        };
        let build_reader = {
            let shared = shared.clone();
            move |rt: &mut UiRuntime, ctx: &Context| {
                rt.render_begin(ctx);
                let v = shared.get();
                let n = rt.element(
                    &ctx.child(0, Key::none()),
                    "Text",
                    vec![("text".into(), PropValue::Str(format!("r={v}")))],
                );
                rt.render_commit(ctx);
                Some(n)
            }
        };

        let n_r = build_reader(&mut rt, &reader).unwrap();
        let n_o = build_owner(&mut rt, &owner).unwrap();
        // Tree source order puts `reader` BEFORE `owner`, opposite of schedule order.
        let root_node = rt.element(
            &root.child(0, Key::none()),
            "Column",
            vec![("children".into(), PropValue::Nodes(vec![n_r, n_o]))],
        );

        let hook_log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
        let lo = Rc::clone(&hook_log);
        let lr = Rc::clone(&hook_log);
        rt.hook_update(&owner, move || lo.borrow_mut().push("owner"));
        rt.hook_update(&reader, move || lr.borrow_mut().push("reader"));
        rt.component_register(&owner, build_owner);
        rt.component_register(&reader, build_reader);
        rt.tree_set_root(&root, root_node);

        shared.set(5);
        assert_eq!(rt.schedule_compute(), vec![owner.clone(), reader.clone()]);
        assert_eq!(rt.schedule_execute(), 2);
        assert_eq!(rt.dirty_count(), 0);
        assert_eq!(*hook_log.borrow(), vec!["reader", "owner"]);
        let dumped = rt.tree_root().unwrap().render();
        assert!(dumped.contains("r=5") && dumped.contains("o=5"), "{dumped}");
    }

    #[test]
    fn schedule_execute_unmounts_drops_reverse_order_and_remounts() {
        struct DropProbe {
            label: &'static str,
            drops: Rc<RefCell<Vec<&'static str>>>,
        }
        impl Drop for DropProbe {
            fn drop(&mut self) {
                self.drops.borrow_mut().push(self.label);
            }
        }

        let mut rt = UiRuntime::new();
        let root = Context::root();
        let panel = root.child(1, Key::none());
        let leaf = panel.child(1, Key::none());
        let open = rt.state_slot(&root, 0, || true);
        let drops = Rc::new(RefCell::new(Vec::<&'static str>::new()));
        let hooks = Rc::new(RefCell::new(Vec::<&'static str>::new()));
        let stale_slot: Rc<RefCell<Option<State<DropProbe>>>> = Rc::new(RefCell::new(None));

        let build_panel = {
            let drops = Rc::clone(&drops);
            let hooks = Rc::clone(&hooks);
            let stale_slot = Rc::clone(&stale_slot);
            let leaf_ctx = leaf.clone();
            Rc::new(move |rt: &mut UiRuntime, ctx: &Context| {
                rt.render_begin(ctx);
                let d1 = Rc::clone(&drops);
                let d2 = Rc::clone(&drops);
                let s1 = rt.state_slot(ctx, 0, move || DropProbe {
                    label: "slot0",
                    drops: d1,
                });
                let _s2 = rt.state_slot(ctx, 1, move || DropProbe {
                    label: "slot1",
                    drops: d2,
                });
                if stale_slot.borrow().is_none() {
                    *stale_slot.borrow_mut() = Some(s1);
                }
                let hp = Rc::clone(&hooks);
                rt.hook_unmount(ctx, move || hp.borrow_mut().push("unmount_panel"));
                rt.render_begin(&leaf_ctx);
                let hl = Rc::clone(&hooks);
                rt.hook_unmount(&leaf_ctx, move || hl.borrow_mut().push("unmount_leaf"));
                let ln = rt.element(&leaf_ctx.child(0, Key::none()), "Text", vec![]);
                rt.render_commit(&leaf_ctx);
                let pn = rt.element(
                    &ctx.child(0, Key::none()),
                    "Column",
                    vec![("children".into(), PropValue::Nodes(vec![ln]))],
                );
                rt.render_commit(ctx);
                pn
            })
        };

        let open_r = open.clone();
        let bp = Rc::clone(&build_panel);
        let panel_ctx = panel.clone();
        let root_render = Rc::new(move |rt: &mut UiRuntime, ctx: &Context| {
            rt.render_begin(ctx);
            let child_node = if open_r.get() {
                bp(rt, &panel_ctx)
            } else {
                rt.element(&ctx.child(2, Key::none()), "Text", vec![])
            };
            let n = rt.element(
                &ctx.child(0, Key::none()),
                "Column",
                vec![("children".into(), PropValue::Nodes(vec![child_node]))],
            );
            rt.render_commit(ctx);
            Some(n)
        });

        let init = root_render(&mut rt, &root).unwrap();
        let rr = Rc::clone(&root_render);
        rt.component_register(&root, move |rt, ctx| rr(rt, ctx));
        rt.tree_set_root(&root, init);

        // Close panel: unmount parent-before-children, clear hooks, drop slots
        // in reverse declaration order (slot1 before slot0).
        open.set(false);
        assert_eq!(rt.schedule_execute(), 1);
        assert_eq!(*hooks.borrow(), vec!["unmount_panel", "unmount_leaf"]);
        assert_eq!(*drops.borrow(), vec!["slot1", "slot0"]);
        assert!(!rt.hook_registered(&panel, HookKind::Unmount));
        assert!(!rt.hook_registered(&leaf, HookKind::Unmount));

        // Reading the stale slot after unmount must panic.
        let stale = stale_slot.borrow().clone().unwrap();
        let panic_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            stale.with(|p| p.label);
        }));
        assert!(panic_res.is_err());

        // Re-opening creates fresh state slots (distinct from the unmounted cell).
        open.set(true);
        assert_eq!(rt.schedule_execute(), 1);
        let fresh = rt.state_slot(&panel, 0, || DropProbe {
            label: "unexpected",
            drops: Rc::clone(&drops),
        });
        assert!(!Rc::ptr_eq(&stale.cell, &fresh.cell));
        assert!(fresh.with(|p| p.label == "slot0"));
    }

    #[test]
    fn schedule_execute_failed_render_preserves_old_subtree_and_deps() {
        let mut rt = UiRuntime::new();
        let root = Context::root();
        let state = rt.state_slot(&root, 0, || 1i32);
        let id = state.state_id().clone();
        let fail_flag = Rc::new(RefCell::new(true));
        let updated = Rc::new(RefCell::new(0usize));

        rt.render_begin(&root);
        let init = rt.element(
            &root.child(0, Key::none()),
            "Text",
            vec![("text".into(), PropValue::Str(format!("v={}", state.get())))],
        );
        rt.render_commit(&root);

        let u_flag = Rc::clone(&updated);
        rt.hook_update(&root, move || *u_flag.borrow_mut() += 1);
        let ff = Rc::clone(&fail_flag);
        let st = state.clone();
        rt.component_register(&root, move |rt, ctx| {
            rt.render_begin(ctx);
            let v = st.get();
            if *ff.borrow() {
                // Intentionally leave render open to verify unwind + abort.
                return None;
            }
            let n = rt.element(
                &ctx.child(0, Key::none()),
                "Text",
                vec![("text".into(), PropValue::Str(format!("v={v}")))],
            );
            rt.render_commit(ctx);
            Some(n)
        });
        rt.tree_set_root(&root, init);

        state.set(2);
        assert_eq!(rt.schedule_execute(), 0);
        assert_eq!(rt.dirty_count(), 0);
        assert_eq!(*updated.borrow(), 0);
        assert!(rt.dependency_has_read(&root, &id));
        assert_eq!(rt.tree_root().unwrap().render(), "Text(text: \"v=1\")\n");

        *fail_flag.borrow_mut() = false;
        state.set(3);
        assert_eq!(rt.schedule_execute(), 1);
        assert_eq!(*updated.borrow(), 1);
        assert_eq!(rt.tree_root().unwrap().render(), "Text(text: \"v=3\")\n");
    }

    #[test]
    fn schedule_execute_hook_write_enqueues_next_frame_and_wrapper_order() {
        let mut rt = UiRuntime::new();
        let root = Context::root();
        let inner = root.child(1, Key::none());
        let state = rt.state_slot(&root, 0, || 0i32);
        let st_h = state.clone();
        let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));

        let build_wrapper = {
            let state = state.clone();
            let inner = inner.clone();
            move |rt: &mut UiRuntime, ctx: &Context| {
                rt.render_begin(ctx);
                let v = state.get();
                rt.render_begin(&inner);
                let n = rt.element(
                    &inner.child(0, Key::none()),
                    "Text",
                    vec![("text".into(), PropValue::Str(format!("w={v}")))],
                );
                rt.render_commit(&inner);
                rt.render_commit(ctx);
                Some(n)
            }
        };

        let init = build_wrapper(&mut rt, &root).unwrap();
        rt.component_register(&root, build_wrapper);
        let l1 = Rc::clone(&log);
        let l2 = Rc::clone(&log);
        rt.hook_update(&inner, move || l1.borrow_mut().push("inner"));
        rt.hook_update(&root, move || {
            l2.borrow_mut().push("wrapper");
            if st_h.get() == 1 {
                st_h.set(2);
            }
        });
        rt.tree_set_root(&root, init);

        state.set(1);
        assert_eq!(rt.schedule_execute(), 1);
        assert_eq!(*log.borrow(), vec!["inner", "wrapper"]);
        // Write inside `on update` stays queued for the next frame tick.
        assert_eq!(rt.dirty_count(), 1);
        assert_eq!(rt.tree_root().unwrap().render(), "Text(text: \"w=1\")\n");

        assert_eq!(rt.schedule_execute(), 1);
        assert_eq!(rt.dirty_count(), 0);
        assert_eq!(rt.tree_root().unwrap().render(), "Text(text: \"w=2\")\n");
    }

    #[test]
    #[should_panic(expected = "schedule_execute called during active render")]
    fn schedule_execute_panics_during_active_render() {
        let mut rt = UiRuntime::new();
        let root = Context::root();
        rt.render_begin(&root);
        let _ = rt.schedule_execute();
    }

    // -- 9B.4 (re-run): provisional ui::run, event dispatch, lifecycle ------

    use std::cell::Cell;

    /// Counts drops of captured hook/state/handler environments.
    struct DropCounter(Rc<Cell<i32>>);
    impl Drop for DropCounter {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    type Log = Rc<RefCell<Vec<String>>>;

    #[test]
    fn run_initial_render_mount_and_shutdown() {
        let mut rt = UiRuntime::new();
        let root = Context::root();
        let child = root.child(1, Key::none());
        let log: Log = Rc::new(RefCell::new(Vec::new()));

        let c_log = Rc::clone(&log);
        let child_ctx = child.clone();
        rt.component_register(&child, move |rt, _ctx| {
            c_log.borrow_mut().push("render:child".into());
            rt.hook_mount(&child_ctx, {
                let l = Rc::clone(&c_log);
                move || l.borrow_mut().push("M:child".into())
            });
            rt.hook_unmount(&child_ctx, {
                let l = Rc::clone(&c_log);
                move || l.borrow_mut().push("X:child".into())
            });
            Some(rt.element(
                &child_ctx.child(0, Key::none()),
                "Text",
                vec![("text".into(), PropValue::Str("kid".into()))],
            ))
        });

        let r_log = Rc::clone(&log);
        let root_ctx = root.clone();
        let child_for_root = child.clone();
        let rc = rt.run(
            &root,
            move |rt, _ctx| {
                r_log.borrow_mut().push("render:root".into());
                rt.hook_mount(&root_ctx, {
                    let l = Rc::clone(&r_log);
                    move || l.borrow_mut().push("M:root".into())
                });
                rt.hook_unmount(&root_ctx, {
                    let l = Rc::clone(&r_log);
                    move || l.borrow_mut().push("X:root".into())
                });
                let kid = rt
                    .render_component(&child_for_root)
                    .expect("child render succeeds");
                Some(rt.element(
                    &root_ctx.child(0, Key::none()),
                    "Column",
                    vec![("children".into(), PropValue::Nodes(vec![kid]))],
                ))
            },
            |_| None,
        );
        assert_eq!(rc, 0);
        assert_eq!(
            *log.borrow(),
            vec![
                "render:root",
                "render:child",
                "M:child", // §8.1 post-order: children first
                "M:root",
                "X:root", // §8.1: unmount parent before children
                "X:child",
            ]
        );
        assert!(rt.tree_root().is_none());
        // Shutdown cleared the hooks.
        assert!(!rt.hook_registered(&root, HookKind::Mount));
        assert!(!rt.hook_registered(&child, HookKind::Unmount));
    }

    #[test]
    fn run_dispatch_state_write_rerender_update() {
        let mut rt = UiRuntime::new();
        let root = Context::root();
        let log: Log = Rc::new(RefCell::new(Vec::new()));
        let btn_ctx = root.child(0, Key::none());
        let counts = Rc::new(RefCell::new(Vec::new()));

        let r_log = Rc::clone(&log);
        let btn_for_render = btn_ctx.clone();
        let pump_btn = btn_ctx.clone();
        let pump_counts = Rc::clone(&counts);
        let mut step = 0;
        let rc = rt.run(
            &root,
            move |rt, ctx| {
                let count = rt.state_slot(ctx, 0, || 0i32);
                rt.hook_mount(&ctx.clone(), {
                    let l = Rc::clone(&r_log);
                    move || l.borrow_mut().push("M".into())
                });
                rt.hook_update(&ctx.clone(), {
                    let l = Rc::clone(&r_log);
                    move || l.borrow_mut().push("U".into())
                });
                let handler_state = count.clone();
                let handle = rt.handlers().new_erased(move |_: &[u8]| {
                    handler_state.set(handler_state.get() + 1);
                });
                let btn = rt.element(
                    &btn_for_render,
                    "Button",
                    vec![
                        ("label".into(), PropValue::Str("click".into())),
                        ("on_click".into(), PropValue::Handler(handle)),
                    ],
                );
                let mut kids = vec![btn];
                if count.get() > 0 {
                    kids.push(rt.element(
                        &ctx.child(1, Key::none()),
                        "Text",
                        vec![("text".into(), PropValue::Str("clicked".into()))],
                    ));
                }
                Some(rt.element(
                    &ctx.child(2, Key::none()),
                    "Column",
                    vec![("children".into(), PropValue::Nodes(kids))],
                ))
            },
            move |rt| {
                pump_counts
                    .borrow_mut()
                    .push(rt.tree_root().map_or(0, Node::count));
                if step == 0 {
                    step += 1;
                    Some(Event::make(pump_btn.clone(), "on_click", Vec::new(), None))
                } else {
                    None
                }
            },
        );
        assert_eq!(rc, 0);
        // Column + Button -> +conditional Text after the handler's write.
        assert_eq!(*counts.borrow(), vec![2, 3]);
        assert_eq!(*log.borrow(), vec!["M", "U"]);
    }

    #[test]
    fn run_multi_event_two_handlers_independent_state() {
        let mut rt = UiRuntime::new();
        let root = Context::root();
        let log: Log = Rc::new(RefCell::new(Vec::new()));
        let ctx_a = root.child(0, Key::none());
        let ctx_b = root.child(1, Key::none());
        let calls_a = Rc::new(Cell::new(0));
        let calls_b = Rc::new(Cell::new(0));

        let r_log = Rc::clone(&log);
        let ca = Rc::clone(&calls_a);
        let cb = Rc::clone(&calls_b);
        let render_a = ctx_a.clone();
        let render_b = ctx_b.clone();
        let pump_a = ctx_a.clone();
        let pump_b = ctx_b.clone();
        let final_count = Rc::new(Cell::new(0));
        let fc = Rc::clone(&final_count);
        let mut step = 0;
        let rc = rt.run(
            &root,
            move |rt, ctx| {
                rt.hook_update(&ctx.clone(), {
                    let l = Rc::clone(&r_log);
                    move || l.borrow_mut().push("U".into())
                });
                let state_a = rt.state_slot(ctx, 0, || 0i32);
                let state_b = rt.state_slot(ctx, 1, || 0i32);
                let ca = Rc::clone(&ca);
                let sa = state_a.clone();
                let ha = rt.handlers().new_erased(move |_: &[u8]| {
                    ca.set(ca.get() + 1);
                    sa.set(sa.get() + 1);
                });
                let cb = Rc::clone(&cb);
                let sb = state_b.clone();
                let hb = rt.handlers().new_erased(move |_: &[u8]| {
                    cb.set(cb.get() + 1);
                    sb.set(sb.get() + 1);
                });
                let btn_a = rt.element(
                    &render_a,
                    "Button",
                    vec![
                        ("label".into(), PropValue::Str("a".into())),
                        ("on_click".into(), PropValue::Handler(ha)),
                    ],
                );
                let btn_b = rt.element(
                    &render_b,
                    "Button",
                    vec![
                        ("label".into(), PropValue::Str("b".into())),
                        ("on_click".into(), PropValue::Handler(hb)),
                    ],
                );
                let mut kids = vec![btn_a, btn_b];
                if state_a.get() > 0 {
                    kids.push(rt.element(
                        &ctx.child(2, Key::none()),
                        "Text",
                        vec![("text".into(), PropValue::Str("a-hit".into()))],
                    ));
                }
                if state_b.get() > 0 {
                    kids.push(rt.element(
                        &ctx.child(3, Key::none()),
                        "Text",
                        vec![("text".into(), PropValue::Str("b-hit".into()))],
                    ));
                }
                Some(rt.element(
                    &ctx.child(4, Key::none()),
                    "Column",
                    vec![("children".into(), PropValue::Nodes(kids))],
                ))
            },
            move |rt| match step {
                0 => {
                    step += 1;
                    Some(Event::make(pump_a.clone(), "on_click", Vec::new(), None))
                }
                1 => {
                    step += 1;
                    Some(Event::make(pump_b.clone(), "on_click", Vec::new(), None))
                }
                _ => {
                    fc.set(rt.tree_root().map_or(0, Node::count));
                    None
                }
            },
        );
        assert_eq!(rc, 0);
        assert_eq!(calls_a.get(), 1);
        assert_eq!(calls_b.get(), 1);
        // One update render per event; both independent Texts appeared.
        assert_eq!(log.borrow().iter().filter(|l| *l == "U").count(), 2);
        assert_eq!(final_count.get(), 5);
    }

    #[test]
    fn run_unmount_clears_hooks_and_drops_state() {
        let mut rt = UiRuntime::new();
        let root = Context::root();
        let state_drops = Rc::new(Cell::new(0));
        let hook_drops = Rc::new(Cell::new(0));

        let sd = Rc::clone(&state_drops);
        let hd = Rc::clone(&hook_drops);
        let rc = rt.run(
            &root,
            move |rt, ctx| {
                rt.state_slot(ctx, 0, || DropCounter(sd.clone()));
                let h1 = DropCounter(Rc::clone(&hd));
                rt.hook_mount(&ctx.clone(), move || {
                    let _ = &h1;
                });
                let h2 = DropCounter(Rc::clone(&hd));
                rt.hook_unmount(&ctx.clone(), move || {
                    let _ = &h2;
                });
                Some(rt.element(
                    &ctx.child(0, Key::none()),
                    "Text",
                    vec![("text".into(), PropValue::Str("x".into()))],
                ))
            },
            |_| None,
        );
        assert_eq!(rc, 0);
        // Hooks cleared at shutdown (drop glue exactly once per registration).
        assert_eq!(hook_drops.get(), 2);
        // State slots dropped exactly once at teardown.
        assert_eq!(state_drops.get(), 1);
    }

    #[test]
    fn run_empty_dirty_noop_no_events_and_failed_initial_render() {
        let mut rt = UiRuntime::new();
        let root = Context::root();
        let btn_ctx = root.child(0, Key::none());

        // (a) No events: clean run.
        let rc = rt.run(
            &root,
            |rt, ctx| {
                Some(rt.element(
                    &ctx.child(1, Key::none()),
                    "Text",
                    vec![("text".into(), PropValue::Str("t".into()))],
                ))
            },
            |_| None,
        );
        assert_eq!(rc, 0);

        // (b) A handler that writes nothing: the frame tick after dispatch is
        // an empty-schedule no-op and the tree is unchanged.
        let render_btn = btn_ctx.clone();
        let pump_btn = btn_ctx.clone();
        let observed = Rc::new(Cell::new((0usize, false)));
        let obs = Rc::clone(&observed);
        let mut step = 0;
        let rc = rt.run(
            &root,
            move |rt, _ctx| {
                let handle = rt.handlers().new_erased(|_: &[u8]| {});
                Some(rt.element(
                    &render_btn,
                    "Button",
                    vec![
                        ("label".into(), PropValue::Str("noop".into())),
                        ("on_click".into(), PropValue::Handler(handle)),
                    ],
                ))
            },
            move |rt| {
                if step == 0 {
                    step += 1;
                    Some(Event::make(pump_btn.clone(), "on_click", Vec::new(), None))
                } else {
                    obs.set((rt.dirty_count(), rt.tree_root().map_or(0, Node::count) == 1));
                    None
                }
            },
        );
        assert_eq!(rc, 0);
        assert_eq!(observed.get(), (0, true));

        // (c) Failed initial render: nonzero error, no committed tree.
        assert_eq!(rt.run(&root, |_, _| None, |_| None), 1);
        assert!(rt.tree_root().is_none());
    }

    #[test]
    fn event_dispatch_routing_and_discards() {
        let mut rt = UiRuntime::new();
        let root = Context::root();
        let btn_ctx = root.child(0, Key::none());
        let nh_ctx = root.child(1, Key::none());
        let null_ctx = root.child(2, Key::none());
        let calls = Rc::new(Cell::new(0));
        let glue = Rc::new(Cell::new(0));

        let c = Rc::clone(&calls);
        let handle = rt.handlers().new_erased(move |_: &[u8]| {
            c.set(c.get() + 1);
        });
        let btn = rt.element(
            &btn_ctx,
            "Button",
            vec![
                ("label".into(), PropValue::Str("d".into())),
                ("on_click".into(), PropValue::Handler(handle)),
            ],
        );
        let no_handler = rt.element(
            &nh_ctx,
            "Button",
            vec![
                ("label".into(), PropValue::Str("nh".into())),
                ("on_click".into(), PropValue::None),
            ],
        );
        let null_handler = rt.element(
            &null_ctx,
            "Button",
            vec![("on_click".into(), PropValue::Handler(0))],
        );
        let kids = vec![btn, no_handler, null_handler];
        let col = rt.element(
            &root.child(3, Key::none()),
            "Column",
            vec![("children".into(), PropValue::Nodes(kids))],
        );
        rt.tree_set_root(&root, col);

        let mk = |target: &Context, kind: &str| {
            let g = Rc::clone(&glue);
            Event::make(
                target.clone(),
                kind,
                vec![1, 2, 3],
                Some(Box::new(move |_payload| g.set(g.get() + 1))),
            )
        };

        // (a) Routed: the handler runs and the value glue runs exactly once.
        assert!(rt.event_dispatch(mk(&btn_ctx, "on_click")));
        assert_eq!(calls.get(), 1);
        assert_eq!(glue.get(), 1);

        // (b) Unknown kind: discarded without a call; glue runs exactly once.
        assert!(!rt.event_dispatch(mk(&btn_ctx, "on_focus")));
        assert_eq!(calls.get(), 1);
        assert_eq!(glue.get(), 2);

        // (c) Absent optional handler: discarded.
        assert!(!rt.event_dispatch(mk(&nh_ctx, "on_click")));
        assert_eq!(glue.get(), 3);

        // (d) Null handler handle: discarded.
        assert!(!rt.event_dispatch(mk(&null_ctx, "on_click")));
        assert_eq!(glue.get(), 4);

        // (e) Detached target (not in the committed tree): discarded.
        assert!(!rt.event_dispatch(mk(&root.child(9, Key::none()), "on_click")));
        assert_eq!(glue.get(), 5);

        // (f) Unmounted target after shutdown: discarded.
        rt.tree_shutdown();
        assert!(!rt.event_dispatch(mk(&btn_ctx, "on_click")));
        assert_eq!(calls.get(), 1);
        assert_eq!(glue.get(), 6);
    }

    #[test]
    fn run_mount_write_schedules_post_mount_update_render() {
        let mut rt = UiRuntime::new();
        let root = Context::root();
        let log: Log = Rc::new(RefCell::new(Vec::new()));

        let r_log = Rc::clone(&log);
        let rc = rt.run(
            &root,
            move |rt, ctx| {
                let st = rt.state_slot(ctx, 0, || 0i32);
                let write_state = st.clone();
                rt.hook_mount(&ctx.clone(), move || {
                    write_state.set(7);
                });
                rt.hook_update(&ctx.clone(), {
                    let l = Rc::clone(&r_log);
                    move || l.borrow_mut().push("U".into())
                });
                let _ = st;
                Some(rt.element(
                    &ctx.child(0, Key::none()),
                    "Text",
                    vec![("text".into(), PropValue::Str("s7".into()))],
                ))
            },
            |_| None,
        );
        // No events: the mount write's post-mount update render (§8.1) is
        // drained at shutdown before unmount (§5.1 next-tick delivery).
        assert_eq!(rc, 0);
        assert_eq!(*log.borrow(), vec!["U"]);
    }

    #[test]
    #[should_panic(expected = "runaway update loop")]
    fn run_runaway_update_loop_trips_guard() {
        let mut rt = UiRuntime::new();
        let root = Context::root();
        let _ = rt.run(
            &root,
            |rt, ctx| {
                let st = rt.state_slot(ctx, 0, || 0i32);
                let mount_state = st.clone();
                rt.hook_mount(&ctx.clone(), move || mount_state.set(1));
                let update_state = st.clone();
                rt.hook_update(&ctx.clone(), move || {
                    update_state.set(update_state.get() + 1);
                });
                let _ = st;
                Some(rt.element(
                    &ctx.child(0, Key::none()),
                    "Text",
                    vec![("text".into(), PropValue::Str("r".into()))],
                ))
            },
            |_| None,
        );
    }
}
