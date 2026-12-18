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
//! * **Rust surface** (this crate): safe-Rust mirror of the same semantics,
//!   unit-tested here and usable by host tooling (tests, preview drivers).
//!
//! ## Scope (Phase 09, 9A.1.5)
//!
//! Construction and inspection of an in-memory node tree, context paths,
//! keys, state slots, handler storage and lifecycle-hook registration. This
//! build does **not** implement reactive updates (9B), layout (9C),
//! rendering (9D), or event dispatch; handler closures are stored and can be
//! invoked through this Rust API, but no runtime dispatch path exists and
//! OQ-UI-16 (Backend 0's erased escaping-closure representation) stays open.

use std::any::Any;
use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;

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
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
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
}

/// A list key (§4.6). Values follow `nxr_ui.c` so both surfaces agree:
/// `none = 0`, `index(i) = (i+1) * 2654435761`, FNV-1a for `from_*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
        let mut h: u64 = 146_959_810_393_466_5603;
        h ^= value as u64;
        h = h.wrapping_mul(1_099_511_628_211);
        Self(nonzero(h))
    }

    /// `ui::Key::from(v)` for string keys (FNV-1a over the bytes).
    #[must_use]
    pub fn from_str(value: &str) -> Self {
        let mut h: u64 = 146_959_810_393_466_5603;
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
    value: T,
    fresh: bool,
}

impl<T> Clone for State<T> {
    fn clone(&self) -> Self {
        Self {
            cell: Rc::clone(&self.cell),
        }
    }
}

impl<T: Clone> State<T> {
    /// `state.get()` (§6.2).
    #[must_use]
    pub fn get(&self) -> T {
        self.cell.borrow().value.clone()
    }

    /// `state.set(v)` (§6.2).
    pub fn set(&self, value: T) {
        self.cell.borrow_mut().value = value;
    }

    /// Whether this slot was created since the last call — mirrors
    /// `nx_ui_state_is_fresh`, consumed by generated code to run the
    /// initializer thunk exactly once (§9.3.1).
    pub fn take_fresh(&self) -> bool {
        let mut cell = self.cell.borrow_mut();
        let was = cell.fresh;
        cell.fresh = false;
        was
    }
}

impl<T: Copy> State<T> {
    /// Keep the exclusive borrow alive throughout the synchronous callback.
    pub fn update(&self, mut f: impl FnMut(&mut T)) {
        f(&mut self.cell.borrow_mut().value);
    }

    /// `state.with(f)` (§3.1–3.2): lend a synchronous shared borrow and
    /// return the closure's owned result.  The `RefCell` borrow remains active
    /// for the call, so nested reads/with calls are allowed while a same-slot
    /// `set` panics just as it does in the C runtime.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let cell = self.cell.borrow();
        f(&cell.value)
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

/// One stored lifecycle-hook closure, keyed by instance path + kind.
struct HookEntry {
    ctx: Vec<(u64, Key)>,
    kind: HookKind,
    f: Rc<dyn Fn()>,
}

/// The UI runtime: arenas/registries backing the builtins, plus the
/// builtins themselves. One instance per host (tests, preview driver);
/// generated C talks to the C ABI instead, which holds equivalent
/// process-global arenas.
#[derive(Default)]
pub struct UiRuntime {
    states: Vec<((Vec<(u64, Key)>, u64), Rc<dyn Any>)>,
    next_handler: Handle,
    hooks: Vec<HookEntry>,
}

impl std::fmt::Debug for UiRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiRuntime")
            .field("states", &self.states.len())
            .field("next_handler", &self.next_handler)
            .field("hooks", &self.hooks.len())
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
        if let Some(existing) = self
            .states
            .iter()
            .find(|((path, ord), _)| path.as_slice() == ctx.path() && *ord == ordinal)
            .and_then(|(_, any)| any.clone().downcast::<RefCell<StateCell<T>>>().ok())
        {
            return State { cell: existing };
        }
        let cell = Rc::new(RefCell::new(StateCell {
            value: init(),
            fresh: true,
        }));
        self.states.push((
            (ctx.path().to_vec(), ordinal),
            Rc::clone(&cell) as Rc<dyn Any>,
        ));
        State { cell }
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
    /// this instance. Hooks are never invoked in this build.
    pub fn hook(&mut self, ctx: &Context, kind: HookKind, f: impl Fn() + 'static) {
        let path = ctx.path().to_vec();
        if let Some(entry) = self
            .hooks
            .iter_mut()
            .find(|e| e.ctx == path && e.kind == kind)
        {
            entry.f = Rc::new(f);
            return;
        }
        self.hooks.push(HookEntry {
            ctx: path,
            kind,
            f: Rc::new(f),
        });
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

    /// Whether a hook of `kind` is stored for `ctx` (test inspection).
    #[must_use]
    pub fn hook_registered(&self, ctx: &Context, kind: HookKind) -> bool {
        self.hooks
            .iter()
            .any(|e| e.ctx == ctx.path() && e.kind == kind)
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
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            state.update(|_| { let _ = state.get(); });
        })).is_err());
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
}
