# Nexa UI Language Specification (UI-2027, draft 0.1)

**Status:** Phase 09 Part 1 design specification (2026-12-17). **Specified, not implemented.** No parser, type-checker rule, runtime API or test described here exists in the repository at the time of writing; Phase 9A–9J implement it. Where this document says an implementation MUST do something, it constrains the future implementation; it does not describe current behaviour.
**Applies to:** language release `0.1.x`, edition `2027`, Compact and Pro surfaces.
**Normative keywords:** MUST / MUST NOT / SHOULD / MAY as in `LANGUAGE_SPEC.md`.
**Authority:** This document is subordinate to `docs/specification/LANGUAGE_SPEC.md`, `TYPE_SYSTEM.md`, `MEMORY_MODEL.md`, `COMPACT_PRO_EQUIVALENCE.md` and the accepted ADRs (notably ADR-0002, ADR-0004 v2, ADR-0005, ADR-0008, ADR-0011, ADR-0019). It extends them; it does not change Core-2027 syntax or semantics. If a rule here appears to contradict one of those documents, the Core document wins and the contradiction is a defect in this document.

### Status vocabulary used inside this document

| Marker | Meaning |
|---|---|
| **Decided** | Chosen in this specification with a stated rationale. Phase 9A may implement directly. Changing it requires a documented reason in the Phase 9A report. |
| **Provisional** | Chosen so that examples are type-checkable, but owned by a later sub-phase (named) that may revise it without a language change. |
| **OPEN** | Cannot be decided without implementation feedback or a decision outside this document. Every OPEN item is listed in §12 with the question, why it is open, and what resolves it. No OPEN item has an invented answer. |

### Section status (required by the Phase 09 brief)

| § | Section | Status | Notes |
|---|---|---|---|
| 1 | Scope and non-goals | **COMPLETE** | availability decided: no profile gate, no new conformance level, no LANGUAGE_SPEC §2.2 change (§1.5) |
| 2 | Component declaration — Compact | **COMPLETE** | EBNF + 3 examples; keyword reservation OPEN (OQ-UI-1), default values OPEN (OQ-UI-2) |
| 3 | Component declaration — Pro | **COMPLETE** | EBNF + 3 examples + 2 pairs; Pro named capturing handlers OPEN (OQ-UI-17) |
| 4 | Composition and reuse | **PARTIAL** | nesting/props/children/generics/identity decided; primitive table Provisional (9C); render-props OPEN (OQ-UI-8); generic keys OPEN (OQ-UI-14) |
| 5 | Conditional rendering and lists | **COMPLETE** | — |
| 6 | State, binding, reactivity | **PARTIAL** | observable semantics decided; memoised derivations OPEN (OQ-UI-3); error boundaries OPEN (OQ-UI-6) |
| 7 | Event handling | **PARTIAL** | synchronous handlers decided; **async handlers SUPPORTED** (shape decided, §7.4; detailed semantics tracked in 9A.1.8); event set Provisional (9C/9E) |
| 8 | Lifecycle | **PARTIAL** | timing/ordering decided, including instance task-scope cancellation and drain on unmount (§7.4.2, §8.1); cleanup API Provisional (9B); update payload OPEN (OQ-UI-12); cleanup closure OPEN (OQ-UI-13) |
| 9 | Compilation to the shared semantic model | **PARTIAL** | components-are-functions decided; AST, checks, desugaring, diagnostic block (E1010–E1018) and convergence decided; callable class decided as builtin-only (OQ-UI-15 resolved; generalisation is a Core roadmap item); closure erasure in Backend 0 (OQ-UI-16) OPEN |
| 10 | Valid examples | **COMPLETE** | 13 components (6 Compact, 4 Pro, 3 side-by-side pairs) |
| 11 | Invalid examples | **COMPLETE** | 29 cases, 14 in the mandated categories; UI diagnostic family allocated (§11.3) |
| 12 | Open questions | **COMPLETE** | 17 items, each with resolver; 4 resolved on 2026-12-17 (OQ-UI-7, 10, 11, 15), 13 remain OPEN |

---

## 1. Scope and non-goals

### 1.1 What this document defines

The **UI-2027** extension of Nexa: a declarative component syntax that is parsed by the shared Nexa parser, checked by the shared type/ownership checker, and lowered to the **same typed HIR** that Core-2027 programs use. Concretely:

1. A new item form, the **component declaration** (`component`), in Compact and Pro.
2. The **view grammar** used inside components: elements (component instantiation with named properties and children), conditional rendering (`if`/`else`, `match`), repetition (`for … key …`), local bindings, and embedded node expressions.
3. **Component members**: `state` declarations, derived `let` bindings, lifecycle hooks (`on mount`, `on update`, `on unmount`), and the `view`.
4. The **library types the syntax depends on** — `ui::Node`, `ui::State<T>`, `ui::Handler<E>`, `ui::Key`, the MVP event payload types, and a provisional table of built-in primitive elements — to the extent needed to type-check the syntax. Their *behaviour* (layout, rendering, scheduling) is owned by later sub-phases.
5. **Observable semantics** of state, binding, re-rendering, event dispatch and lifecycle: what is guaranteed to happen, in what order, and what is deliberately unspecified.
6. **Lowering**: how every UI construct desugars to existing HIR constructs plus calls into the `ui` library, which AST and semantic entities exist for UI constructs, how the type checker validates them, and how Compact and Pro converge.
7. **Diagnostics**: categories and proposed stable codes for invalid components.
8. Valid and invalid examples, and the list of OPEN questions.

### 1.2 What this document does NOT define (deferred)

| Area | Owner | What this document assumes about it |
|---|---|---|
| Reactive runtime implementation: dependency tracking data structures, scheduling, frame batching, diffing | Phase 9B (`STATE_MODEL.md`) | Only the *observable* rules in §6 and §8 are fixed here. |
| Layout model, primitive property semantics, units, alignment, scrolling, text layout | Phase 9C (`LAYOUT_ENGINE.md`, `COMPONENT_MODEL.md`) | The primitive table in §4.7 is **Provisional**: names and types only, no layout meaning. 9C may extend or correct it. |
| Rendering architecture: render tree, platform renderer, Vector Scene Graph | Phase 9D (`RENDERING_ARCHITECTURE.md`) | `ui::Node` is opaque to user code; its representation is not specified here. **Layout IR schema is produced and versioned by 9C; 9D and Phase 10 consume it losslessly and may change it only for a documented reason.** |
| Graphics, typography, theming, accessibility model, RTL | Phase 9E (`ACCESSIBILITY.md`) | Only `a11y_label` appears on interactive primitives, as a placeholder for the real model. |
| Navigation stack, routes, transitions, animation | Phase 9F | No navigation or animation syntax exists in this document. |
| Native platform APIs, Android host, lifecycle events of the OS process, permissions, JNI | Phase 9G (`ANDROID.md`) | Component lifecycle hooks (§8) are *component* lifecycle, not Activity lifecycle. |
| Headless preview (TUI/SVG/Web), partial-build error rendering, hot reload | Phase 10 | Nothing here depends on preview. |

### 1.3 Explicit non-goals

- No styling language, selector system, theme DSL, or string templates (`"Count: ${n}"` is **not** Nexa; see LANGUAGE_SPEC §1).
- No named call arguments, default arguments, or trailing-closure syntax for *ordinary functions*. Element syntax (§2.9) is a UI-only production and lowers to ordinary positional calls.
- No reflection, runtime type information, dynamic dispatch through trait objects, or macros. Everything is resolved statically and monomorphized.
- No implicit clone, implicit move, implicit allocation by the *language*; library functions that allocate say so (§4.7).
- No way to construct `ui::Node` values outside a component in this version (§12, OQ-UI-9).
- No claim that any of this is implemented, rendered, or validated on a device.

### 1.4 Design principles (Decided)

- **P1 — Components are functions.** A `component` is an ordinary function item in the semantic model: it has a symbol, generics, parameters, a fixed return type `ui::Node`, and one hidden parameter (the UI context). There is no second kind of callable entity. Rationale and consequences: §9.1.
- **P2 — One semantic model.** UI constructs exist in the AST and in the semantic checker; they do **not** exist in HIR, MIR or codegen. Lowering desugars every UI construct into existing HIR constructs (`let`, calls, `if`, `for`, `match`, closures, struct/enum construction) plus calls into the `ui` library. This mirrors how postfix `?` is typed by sema and desugared at AST→HIR lowering (`docs/compiler/LOWERING.md` §2).
- **P3 — Ownership stays explicit.** Props follow the Core parameter modes (`borrow` default, `take`); nothing is cloned or moved implicitly; escaping closures must be `move`; borrowed data cannot be stored in nodes. The cost is visible `.clone()` calls; the benefit is that the UI layer adds no new ownership rule.
- **P4 — Two surfaces, one meaning.** Every Compact component has a Pro spelling and vice versa; both lower to byte-identical canonical HIR (modulo spans). The permitted differences are exactly the Core ones (inference, separators, shorthand, expression bodies) applied to the new productions.
- **P5 — No silent ambiguity.** Where this document could not decide, it says OPEN. An implementation MUST NOT guess a meaning for an OPEN item; it MUST reject the construct with a diagnostic until the item is resolved.
- **P6 — The compiler knows signatures, the library owns behaviour.** Built-in primitives (`Text`, `Column`, …) are declared to the compiler as components with signatures; what they *do* is defined by the `ui` library and the layout/render phases.

### 1.5 Availability: no profile gate, no new conformance level (Decided — resolves OQ-UI-11)

**UI-2027** names the contents of this document — the grammar of §2/§3, the semantics of §4–§8 and the `ui` library module — not a separately gated dialect or conformance level.

1. **The syntax is part of the language in every profile.** `component` items and view blocks are parsed, resolved, type-checked and ownership-checked by every conforming compiler, in every manifest `profile` (`core`, `async`, `server`, `mobile`, `dev`) and under every `surface` (`compact`, `pro`, `mixed`). There is no manifest switch, feature flag or edition that turns the syntax on or off, and no diagnostic is ever issued merely for *writing* a component. (This differs deliberately from the Core precedent for `async`, whose syntax is feature-gated per CONCURRENCY_MODEL §1; the UI grammar has no runtime cost until a component is linked, so gating it would only fragment tooling — LSP, formatter, preview — across profiles.)
2. **The `ui` module follows the ordinary library-availability rule.** Like `Vec` (needs an allocator-capable profile), `TcpStream` (server profile) or `TaskScope` (async profile), the `ui` module is "linked only when referenced and allowed by profile" (STANDARD_LIBRARY_SPEC §2). A package whose profile does not provide `ui` can still *check* components — the `ui` types are compiler-known, so diagnostics, formatting and preview work everywhere — but **emission** reports the existing **E0801** (*unsupported target/profile feature: module `ui` is not available in profile `core`*) at the first component that would be linked, exactly as it does for any unavailable API (LANGUAGE_SPEC §2.2 "Unsupported APIs are compile-time unavailable, not runtime stubs"). Which profiles provide `ui` is a STANDARD_LIBRARY_SPEC §2 matter owned by 9B/9G; at minimum `mobile` and `dev` (preview) do, and `core` cannot (no allocator promise, and `ui::Node` trees allocate).
3. **No LANGUAGE_SPEC §2.2 change.** The three conformance levels (Core-2027, Async-2027, Interop-2027) are unchanged; UI availability is already expressed by the "available library modules" item that compilers MUST report in their machine-readable metadata (LANGUAGE_SPEC §2.2 *Profile conformance*). The keywords stay contextual (§1.6), so LANGUAGE_SPEC §2.4's reserved set is untouched. 9A.1.1 adds the UI productions to `GRAMMAR_COMPACT.ebnf`/`GRAMMAR_PRO.ebnf` as **additive** alternatives (`item_core = … | component_decl`); no existing production changes.

**Verification against the Master Prompt.** *Compact and Pro are the only two surfaces* (Part I §5): the UI grammar exists identically in both surfaces and is not a third surface or a manifest-selected dialect; the same component lowers to the same HIR from either surface (§3.5, §9.7). *No breaking change to existing Nexa code*: no new reserved word, no lexer change, no existing production altered; a Core program that uses `component`, `state`, `view`, `on` or `key` as identifiers keeps compiling (the words are special only in positions where Core has no valid construct — §1.6). *MVP 5 (stable, documented diagnostics)*: the only diagnostic involved is the pre-existing E0801 with its specified meaning; no profile-specific UI error code is introduced.

### 1.6 New contextual keywords (Decided, with an OPEN follow-up)

UI-2027 introduces **no globally reserved keywords**. LANGUAGE_SPEC §2.4 fixes the reserved set and makes additions a pre-1.0 breaking change requiring an ADR and migration note. Instead, the following identifiers are **contextual**: they have special meaning only in the positions listed and remain ordinary identifiers everywhere else, exactly like `borrow` in Core-2027.

| Word | Special only when… | Elsewhere |
|---|---|---|
| `component` | at item start (after attributes/visibility), followed by `NAME` | identifier |
| `state` | at component-member start, followed by `NAME` | identifier (e.g. `state: AppState` as a parameter is legal) |
| `view` | at component-member start, followed by `{` | identifier |
| `on` | at component-member start, followed by `mount`, `update` or `unmount` | identifier |
| `mount`, `update`, `unmount` | immediately after member-start `on` | identifiers |
| `key` | in a view `for` head, after the iterable expression and before `{` | identifier |

Because component bodies and view blocks are new syntactic contexts with no expression statements at member level, no existing Core production can begin with these tokens in those positions; the disambiguation is a bounded two-token lookahead. Whether edition `2027` should additionally reserve `component` and `view` globally is **OPEN** (OQ-UI-1).

---

## 2. Component declaration — Compact form

### 2.1 Anatomy

```nx
use ui::{State, Handler, ClickEvent};

pub component Counter(label: borrow str, start: I32) {      // 1 signature: name + properties
    state count: I32 = start                                // 2 state (initialised once, on mount)
    let doubled = count.get() * 2                           // 3 derived value (recomputed every render)

    on mount { log("Counter mounted") }                     // 4 lifecycle hooks
    on unmount { log("Counter gone") }

    view {                                                  // 5 exactly one view, last member
        Column(gap: 8.0) {                                  //    element with properties and children
            Text(text: label)
            Text(text: count.get())
            Text(text: doubled)
            Button(label: "+", on_click: move |_| count.set(count.get() + 1))   // 6 event handler
            if count.get() != start {                        // 7 conditional rendering
                Button(label: "reset", on_click: move |_| count.set(start))
            }
        }
    }
}
```

(Examples in this document call a helper `fn log(msg: borrow str) -> () { let ignored = std::console::write(msg) }`, defined once and omitted from listings; they otherwise use only the standard library of `STANDARD_LIBRARY_SPEC.md` — `Vec::{new,push,pop,len,is_empty,get,remove,iter,iter_mut}`, `String::{new,from,push_str,as_str,is_empty,len_bytes}`, `str::{len_bytes,is_empty,contains,starts_with}`, `to_string` on primitives, derived `Clone`/`Eq` — and the `ui` module of §4.7.)

A component declaration consists of, in this order: (1) an optional attribute list and visibility, the contextual keyword `component`, a name, optional generic parameters, a parenthesised **property list**, an optional `where` clause; (2) zero or more `state` declarations, `let` bindings and lifecycle hooks in any relative order; (3) exactly one `view` member, which MUST be the last member. A Compact-only short form `component Name(props) = view_node` declares a stateless component whose view is a single node (§2.10).

### 2.2 Grammar (Compact, normative EBNF)

Notation and shared productions are those of `GRAMMAR_COMPACT.ebnf` (`type`, `expr`, `pattern`, `block`, `path`, `generic_params`, `where_clause`, `let_stmt`, `attribute`, `visibility`, `separator`, `NAME`). UI-2027 adds `component_decl` as an alternative of `item_core`; nothing else in the Core grammar changes.

```ebnf
(* ---- items ---------------------------------------------------------- *)
item_core        = (* Core alternatives unchanged *) | component_decl ;

component_decl   = "component", NAME, [ generic_params ], "(", [ prop_params ], ")",
                   [ where_clause ], ( component_body | "=", view_node ) ;
prop_params      = prop_param, { ",", prop_param }, [ "," ] ;
prop_param       = [ prop_mode ], NAME, ":", type ;
prop_mode        = "borrow" | "take" ;                 (* `mut` is rejected: E1013 *)

(* ---- component body -------------------------------------------------- *)
component_body   = "{", { separator }, { component_member, { separator } },
                   view_member, { separator }, "}" ;
component_member = state_decl | let_stmt | hook_decl ;
state_decl       = "state", NAME, [ ":", type ], "=", expr ;
hook_decl        = "on", ( "mount" | "update" | "unmount" ), block ;
view_member      = "view", view_block ;

(* ---- view blocks ----------------------------------------------------- *)
view_block       = "{", { separator }, [ view_entry, { separator, view_entry } ],
                   { separator }, "}" ;
view_entry       = let_stmt | view_node ;
view_node        = element | view_if | view_for | view_match | view_embed ;

element          = path, ( "(", [ prop_args ], ")", [ view_block ] | view_block ) ;
prop_args        = prop_arg, { ",", prop_arg }, [ "," ] ;
prop_arg         = NAME, ":", expr | NAME ;            (* shorthand `NAME` ≡ `NAME: NAME` *)

view_if          = "if", expr, view_block, [ "else", ( view_block | view_if ) ] ;
view_for         = "for", pattern, "in", expr, [ "key", expr ], view_block ;
view_match       = "match", expr, "{", [ view_arm, { ",", view_arm }, [ "," ] ], "}" ;
view_arm         = pattern, [ "if", expr ], "=>", ( view_block | view_node ) ;
view_embed       = "{", expr, "}" ;
```

Disambiguation rules (normative):

1. **Element head.** In `view_node` position a `path` followed by `(` or `{` is always an element head, never a function call or struct literal. A Core expression that yields a node is written as a `view_embed` (`{ helper_component_output }`); see §4.3.
2. **Braces after an element head.** `(` introduces properties; a `{` that follows the head (or the closing `)`) on the **same logical line** introduces children. A `{` on a following line is a new `view_entry` (a `view_embed`), because `{` is not a Core continuation token (LANGUAGE_SPEC §2.1). The formatter always prints the children brace on the head line.
3. **`{` at entry start** is a `view_embed`; `{` after `if`/`else`/`for … key …`/`=>` is a `view_block`. Inside a `view_block` an embedded expression therefore always needs its own braces (`=> { { helper } }` embeds; `=> { helper() }` is the element `helper` with no properties).
4. **Separators** inside `component_body` and `view_block` follow the Core Compact statement rule: NEWLINE or `;` separates entries; inside `( … )` property lists, `match` heads and expressions NEWLINE is trivia. The statement-boundary rule of LANGUAGE_SPEC §2.1 applies unchanged (a complete element followed by a non-continuation token ends the entry).
5. **`key`** is recognised only after the iterable expression of a `view_for`; the iterable expression ends before it because `NAME` is not a continuation token.
6. **Member ordering.** `view` MUST be the last member and MUST occur exactly once; a `state`/`let`/`on` member after `view`, a second `view`, or an expression statement at member level is a syntax error (E0002) with a UI-specific message.

### 2.3 Signature and properties (Decided)

- The component name is an item name in the enclosing module (same namespace as functions). Convention, not rule: UpperCamelCase.
- Each property is `[mode] NAME: type`. The type is always explicit in both surfaces (Core rule for parameters). The pattern form of Core parameters is **not** allowed because property names are used at element sites (E1013 for a non-`NAME` pattern).
- Modes are the Core modes with one restriction: `borrow` (default when omitted) or `take`; `mut` is rejected (E1013) because a render MUST NOT mutate its caller's places (§6.6).
- A property named `children` is reserved (§2.4).
- Generic parameters and `where` clauses are the Core productions; bounds are checked exactly as for functions (E0210 on violation). Generic argument inference at element sites follows call-site inference; explicit arguments use the path form `Name::<T>( … )`.
- There is no return type annotation in either surface: the result type of a component is always `ui::Node` (P1).
- Properties are immutable bindings inside the body (as Core parameters are). A `take` property may be moved at most once (E0401 otherwise); a `borrow` property cannot be stored in state, nodes or escaping closures (E0412/E0201 as in Core; hook bodies are excepted — §2.8).
- **Optional properties.** There are no default values (Core has no default arguments; OQ-UI-2). A property whose declared type is `Option<T>` is *optional at element sites*: omission passes `None` (§4.2 rule O1). This is the only optionality mechanism.

### 2.4 Children (Decided)

A component accepts children iff its property list contains a property spelled exactly `take children: Vec<ui::Node>` (any import alias of `ui::Node` is accepted; the mode MUST be `take` because the vector is moved into the component — E1013 *invalid property declaration* for any other type or mode). At an element site a trailing `view_block` supplies that property; if the property is declared and no block is given, an empty vector is passed; if a block is given to a component that does not declare `children`, the element is rejected (E1011 *unknown property* — the block is an undeclared `children` property). Inside the body `children` is an ordinary `Vec<ui::Node>` value: it is spliced into the view with `{ children }` (§4.3), may be inspected (`children.len()`), and, being a `take` value, may be used by value only once.

### 2.5 State (Decided; storage model Provisional — 9B)

`state NAME [: T] = init` declares one **state slot** owned by the component instance and binds `NAME` to a handle of type `ui::State<T>`. In Compact the type may be omitted when `init` has a uniquely known type under Core inference rules (an untyped `None`/empty collection requires the annotation — E0202, as for `let`). `init` is evaluated **at most once per instance, on first mount**, in the component's render context with the properties in scope; it is not evaluated on later renders. `init` may move a `take` property (that property is then unavailable to later members — ordinary E0401) and may borrow a `borrow` property. The handle `NAME` is an immutable binding; `NAME = …` is a type error (E0201) — state changes only through the handle API (§6.2). State declarations are permitted only at member level (not inside `if`, `for`, `view` or closures): the slot set of a component is static.

### 2.6 Event handlers (Decided)

A handler is a closure of type `|E| -> ()` supplied to a property of type `ui::Handler<E>` (or `Option<ui::Handler<E>>`), or a pre-built `Handler<E>` value forwarded from a property. Two spellings:

```nx
// inline
Button(label: "+", on_click: move |_| count.set(count.get() + 1))

// named — an ordinary let binding of a closure, declared before the view
let increment = move |_: ClickEvent| count.set(count.get() + 1)
…
Button(label: "+", on_click: increment)
```

The named spelling relies on Compact's inferred `let`; in Pro every `let` carries an explicit type and closure types are anonymous, so a *capturing* named handler has no Pro spelling today (OQ-UI-17) — Pro examples inline their handlers, and a non-capturing named handler can be typed `fn(ClickEvent) -> ()`.

Rules: a handler closure MUST be repeatably callable (shared or mutable captures; a closure that *consumes* a capture is one-shot and rejected — E1017); it MUST capture by `move` if it captures anything that would otherwise be borrowed (Core ADR-0004 rule 6; violation is the existing E0412); it runs after the render that created it has completed, on the UI thread (§7.5). `State<T>` handles are `Copy`, so capturing them by `move` leaves the outer binding usable. Closure parameter types may be omitted in Compact only where an expected handler type supplies them (the property position does; a bare `let` does not). These capture checks are rule H as it applies to element `on_*` handlers; hook bodies (§2.8) are `move` frames but are exempt from them (V-13's `on update` reads a `borrow` property directly).

### 2.7 Binding expressions (Decided)

There is **no binding mini-language**. A property value is any Core `expr`, evaluated once per render, in written order (§4.2):

- **One-way binding**: an expression that reads state (`count.get()`, `name.with(|s| s.len_bytes())`) or any other value. Re-evaluated on every render of the component.
- **Two-way binding**: passing a `State<T>` handle to a property declared `State<T>` (e.g. `TextField(value: draft)`). The receiving component reads and writes through the handle; writes schedule a re-render of the *declaring* component (§6.4).
- Reading a handle is always explicit (`.get()`, `.get_clone()`, `.with(…)`). Automatic unwrapping of `State<T>` in expression position is a non-goal (P3).

### 2.8 Lifecycle hooks (Decided)

`on mount block`, `on update block`, `on unmount block` — at most one of each per component (E1016 *invalid component member*). The block is an ordinary Core `block` of type `()`, lowered to a `move` closure stored on the instance (§8). Hooks are `move` frames: Core move-capture rules apply. Hook bodies are exempt from rule H's handler capture checks — the view-capture restriction (E0412), the borrow-param move-out check (E0410), and the repeatability check (E1017) apply only to element `on_*` handlers (§7.3); a `borrow` property may therefore be read directly inside a hook (V-13). *Editorial correction:* earlier wording said a `borrow` property could not be used inside a hook without first copying it (ordinary E0412); V-13 (§10) is normative and direct reads are valid. Timing and ordering are in §8.

### 2.9 View block and elements (Decided)

The `view` member contains a `view_block`: a sequence of `let` bindings and nodes. A node is one of

| Node | Form | Produces |
|---|---|---|
| element | `Path(props) { children }` | exactly one node |
| conditional | `if c { … } else { … }` | the nodes of the taken branch (zero or more) |
| repetition | `for pat in iter key k { … }` | the nodes of every iteration |
| match | `match e { pat => …, … }` | the nodes of the matching arm |
| embed | `{ expr }` | `expr` of type `ui::Node` (one node) or `Vec<ui::Node>` (all of them) |

The view's node list becomes the component's result: if the list consists of exactly one *element* entry (ignoring `let`s), that element is the root; otherwise the implementation wraps the produced nodes in an implicit `ui::Fragment`, which is transparent to layout (requirement handed to 9C; §4.7). Elements are instantiated eagerly, in source order, during the render of the enclosing component (§9.4).

### 2.10 Compact examples

**Example C-A — stateless short form.** One node, no state; `name` is a borrowed property passed on by borrow.

```nx
component Greeting(name: borrow str) = Text(text: name)
```

**Example C-B — state, handler, conditional, children.**

```nx
use ui::{State, ClickEvent};

pub component Toggle(label: borrow str, take children: Vec<ui::Node>) {
    state open: Bool = false

    view {
        Column(gap: 4.0) {
            Button(label: label, on_click: move |_| open.set(!open.get()))
            if open.get() {
                { children }
            }
        }
    }
}
```

**Example C-C — list with keys, two-way binding, empty state.**

```nx
use ui::{State, InputEvent, SubmitEvent};

#[derive(Clone)]
struct Note { id: I64, text: String }

fn remove_note(mut notes: Vec<Note>, id: I64) -> () {
    let mut i: Usize = 0
    while i < notes.len() {
        let hit = match notes.get(i) { Some(n) => n.id == id, None => false }
        if hit { let gone = notes.remove(i) } else { i += 1 }
    }
}

pub component Notes(take initial: Vec<Note>) {
    state notes: Vec<Note> = initial
    state draft: String = String::from("")
    state next_id: I64 = 1

    let count = notes.with(|n| n.len())

    view {
        Column(gap: 8.0) {
            TextField(value: draft, placeholder: "New note", on_submit: move |_| {
                let text = draft.get_clone()
                if !text.is_empty() {
                    let id = next_id.get()
                    notes.update(|n| n.push(Note { id, text: text.clone() }))
                    next_id.set(id + 1)
                    draft.set(String::from(""))
                }
            })
            if count == 0 {
                Text(text: "No notes yet")
            } else {
                for note in notes.get_clone().iter() key note.id {
                    let id = note.id
                    Row(gap: 4.0) {
                        Text(text: note.text)
                        Button(label: "x", on_click: move |_| notes.update(|n| remove_note(n, id)))
                    }
                }
            }
        }
    }
}
```

Notes on C-C: `notes.get_clone()` clones the vector once per render because a `with(…)` closure cannot contain element syntax (OQ-UI-9). `note` is a borrow produced by the iterator, so it cannot be captured by the escaping handler closure (Core E0412); the `let id = note.id` entry copies the `Copy` key out first, which is why `let` is permitted inside view blocks. The `update` closure captures `id` (a `Copy` value) — closures passed to `State::update`/`with` may capture because those methods are *non-escaping callable-accepting builtins* (§6.2, §9.5), not `fn`-pointer parameters; `remove_note` is an ordinary function because Core has no `Vec::retain`.

---

## 3. Component declaration — Pro form

### 3.1 What Pro changes (Decided)

Pro applies the Core Pro rules (`COMPACT_PRO_EQUIVALENCE.md` §2) to the new productions and nothing more:

| Construct | Compact | Pro |
|---|---|---|
| state type | may be inferred from `init` | explicit `: T` required |
| derived `let` | Core Compact `let_stmt` | Core Pro `let_stmt` (explicit type, `;`) |
| member terminator | NEWLINE or `;` | `;` after `state`/`let` members; hooks and `view` end with their block |
| view entries | NEWLINE or `;` | each entry terminated by `;` (as Pro `expr_stmt`) |
| property shorthand `Name(label)` | allowed | not allowed; `label: label` |
| closure parameter types in handlers | may be omitted when the property supplies the expected type | explicit |
| named (`let`-bound) capturing handlers | allowed (inferred `let`) | no spelling — Pro `let` requires a type and closure types are anonymous (OQ-UI-17); inline the handler |
| short form `component N(…) = node` | allowed | not allowed; braced body with `view` |
| modes | omitted = `borrow` | omitted = `borrow` (formatter prints `borrow`) |
| optional-property omission, `Some`/`Handler` elaboration (§4.2) | applies | applies (these are element-site lowering rules, not inference; Pro has no technical reason to spell them out — master prompt §5) |

Everything else — grammar shape, property rules, children, state semantics, hooks, lowering — is identical.

### 3.2 Grammar (Pro, normative EBNF)

Shared productions are those of `GRAMMAR_PRO.ebnf`.

```ebnf
item_core        = (* Core alternatives unchanged *) | component_decl ;

component_decl   = "component", NAME, [ generic_params ], "(", [ prop_params ], ")",
                   [ where_clause ], component_body ;
prop_params      = prop_param, { ",", prop_param }, [ "," ] ;
prop_param       = [ prop_mode ], NAME, ":", type ;
prop_mode        = "borrow" | "take" ;

component_body   = "{", { component_member }, view_member, "}" ;
component_member = state_decl | let_stmt | hook_decl ;
state_decl       = "state", NAME, ":", type, "=", expr, ";" ;
hook_decl        = "on", ( "mount" | "update" | "unmount" ), block ;
view_member      = "view", view_block ;

view_block       = "{", { view_entry }, "}" ;
view_entry       = let_stmt | ( view_node, ";" ) ;
view_node        = element | view_if | view_for | view_match | view_embed ;

element          = path, ( "(", [ prop_args ], ")", [ view_block ] | view_block ) ;
prop_args        = prop_arg, { ",", prop_arg }, [ "," ] ;
prop_arg         = NAME, ":", expr ;

view_if          = "if", expr, view_block, [ "else", ( view_block | view_if ) ] ;
view_for         = "for", pattern, "in", expr, [ "key", expr ], view_block ;
view_match       = "match", expr, "{", [ view_arm, { ",", view_arm }, [ "," ] ], "}" ;
view_arm         = pattern, [ "if", expr ], "=>", ( view_block | view_node ) ;
view_embed       = "{", expr, "}" ;
```

Disambiguation rules 1–3 and 5–6 of §2.2 apply unchanged; rule 4 is replaced by the Pro terminator rule (`;` after every entry, including `if`/`for`/`match` entries, mirroring Pro `expr_stmt`). The parenthesised grouping in `view_entry` makes explicit what strict EBNF already implied: Pro `let_stmt` ends in its own `;`, so only `view_node` takes the explicit terminator — the production denotes the same language as the original `let_stmt | view_node, ";"` spelling (disambiguation recorded pre-9A.1.4; see `GRAMMAR_PRO.ebnf`).

### 3.3 Pro examples

**Example P-A — stateless (the Pro spelling of C-A).**

```nx
component Greeting(borrow name: str) {
    view {
        Text(text: name);
    }
}
```

**Example P-B — state, handler, conditional, children (the Pro spelling of C-B).**

```nx
use ui::{State, ClickEvent};

pub component Toggle(borrow label: str, take children: Vec<ui::Node>) {
    state open: Bool = false;

    view {
        Column(gap: 4.0) {
            Button(label: label, on_click: move |e: ClickEvent| open.set(!open.get()));
            if open.get() {
                { children };
            };
        };
    }
}
```

**Example P-C — match on a state enum, hooks, derived value.**

```nx
use ui::{State, ClickEvent};

enum Load { Idle, Busy, Done(String), Failed(String) }

pub component Status(borrow label: str) {
    state load: Load = Load::Idle;
    let title: String = String::from(label);

    on mount { load.set(Load::Busy); }
    on unmount { log("status unmounted"); }

    view {
        Column(gap: 6.0) {
            Text(text: title);
            match load.get_clone() {
                Load::Idle => Text(text: "idle"),
                Load::Busy => Text(text: "loading…"),
                Load::Done(body) => Text(text: body),
                Load::Failed(reason) => {
                    Text(text: reason);
                    Button(label: "retry", on_click: move |e: ClickEvent| load.set(Load::Busy));
                },
            };
        };
    }
}
```

(`Load` must be `Clone` for `get_clone()`; add `#[derive(Clone)]`. `Busy` is flipped to `Done`/`Failed` by an asynchronous task started with `ui::spawn` in `on mount` — see the full pattern in §7.4.5.)

### 3.4 Side-by-side equivalents

**Pair 1 — Counter.** Both declarations lower to the same HIR function (§9.3); the differences are exactly the §3.1 table.

Compact:
```nx
pub component Counter(label: borrow str, start: I32) {
    state count = start
    view {
        Row(gap: 8.0) {
            Text(text: label)
            Text(text: count.get())
            Button(label: "+", on_click: move |_| count.set(count.get() + 1))
            if count.get() != start { Button(label: "reset", on_click: move |_| count.set(start)) }
        }
    }
}
```

Pro:
```nx
pub component Counter(borrow label: str, borrow start: I32) {
    state count: I32 = start;
    view {
        Row(gap: 8.0) {
            Text(text: label);
            Text(text: count.get());
            Button(label: "+", on_click: move |e: ui::ClickEvent| count.set(count.get() + 1));
            if count.get() != start { Button(label: "reset", on_click: move |e: ui::ClickEvent| count.set(start)); };
        };
    }
}
```

**Pair 2 — Card with children and shorthand.**

Compact:
```nx
pub component Card(title: borrow str, take children: Vec<ui::Node>) {
    state expanded = true
    let title_len = title.len_bytes()
    view {
        Column(gap: 4.0, padding: 12.0) {
            Row { Text(text: title); Button(label: "±", on_click: move |_| expanded.set(!expanded.get())) }
            if expanded.get() { { children } } else { Text(text: title_len) }
        }
    }
}
```

Pro:
```nx
pub component Card(borrow title: str, take children: Vec<ui::Node>) {
    state expanded: Bool = true;
    let title_len: Usize = title.len_bytes();
    view {
        Column(gap: 4.0, padding: 12.0) {
            Row { Text(text: title); Button(label: "±", on_click: move |e: ui::ClickEvent| expanded.set(!expanded.get())); };
            if expanded.get() { { children }; } else { Text(text: title_len); };
        };
    }
}
```

### 3.5 Equivalence contract and formatter conversion (Decided)

- After parsing and surface normalisation, a component written in either surface MUST produce byte-identical canonical HIR (`dump_fn_canonical`) modulo spans, exactly as `COMPACT_PRO_EQUIVALENCE.md` §1 requires for Core. The generated slot identifiers (§4.6) are assigned from lexical order and are therefore identical for both spellings.
- `nexa fmt --surface pro` materialises inferred state and `let` types, expands shorthand properties, inserts `;` terminators, expands the `= node` short form into a braced body with `view`, and adds closure parameter types from the resolved handler type. `nexa fmt --surface compact` performs the inverse where the Compact restrictions allow (a state type that is not inferable from its initialiser stays explicit). Conversion that cannot represent a construct — today, a Compact `let`-bound capturing handler converted to Pro (OQ-UI-17) — fails with a source-located diagnostic and changes no file (LANGUAGE_SPEC §2.5).
- Equivalence tests for UI (§9.7) pair every valid example in §10.

---

## 4. Composition and reuse

### 4.1 Using a component inside another (Decided)

A component is used by writing an **element** in a view block: `Path(props) { children }`. `Path` is resolved by ordinary name resolution (module scope, `use` imports, visibility) and MUST resolve to a component item — either a user component or a built-in primitive (§4.7). A path that resolves to a plain function, struct, enum or anything else is rejected (E1014 "expected a component"). Because components are function symbols, `use widgets::Card;`, `widgets::Card(…)`, `pub component`, `#[cfg(…)]` and module privacy (E0112) all work without new rules.

An element is evaluated **eagerly** during the render of the enclosing component: the callee's render function runs to completion and returns its `ui::Node`, which becomes a child of the enclosing node (§9.4). There is no lazy/deferred component construction in UI-2027.

### 4.2 Passing properties (Decided)

Given a component `C` with declared properties `p1: T1, …, pn: Tn` (in declaration order) and an element `C(a1: e1, …, am: em)`:

- **Names.** Every `ai` MUST be a declared property name (E1011 unknown property); no name may appear twice (E1012); every declared property that is not of type `Option<_>` and is not `children` MUST be supplied (E1010 missing required property).
- **Evaluation order.** Property expressions are evaluated in **written** order, left to right, each into a temporary, before the component is called; the call then receives the temporaries in **declaration** order. This preserves LANGUAGE_SPEC §3 ("arguments in written order") while allowing any property order at the site.
- **Modes.** The declared mode applies as for a Core call: a `borrow` property receives a shared view for the duration of the call (auto-borrow of a place, as `TYPE_CHECKER.md` describes); a `take` property moves the argument. Nothing is cloned implicitly. **Borrow across element sites (Decided — 9B.6a-spec, resolves Q1).** A `borrow` property of a user component, passed at an element site, may receive only a value that the child can keep for its whole life: a scalar or `Copy` value (stored by value in the child instance, STATE_MODEL §5.4), or a `str` whose value is a string literal (static bytes). Any other `borrow` argument is rejected with **E0412** at the element call: a non-Copy value, a view of a caller temporary or local, and a forwarded `borrow` property of the enclosing component. A forwarded non-Copy borrow therefore needs `take` (the outer component takes the value and passes it on). Root components are entered by the host runtime (§9.3.4), not from an element site, and this rule does not apply to them.
- **Type check.** The argument is checked against the declared type with the Core rules (E0201 on mismatch), after the following two element-site elaborations, applied in this order:
  - **Rule H (handlers).** If the declared type is `Handler<E>` (or `Option<Handler<E>>`) and the argument is a closure or has a closure/function type `|E| -> ()` (synchronous handler) or `|E| -> Future<()>` (asynchronous handler, §7.4 — written `move |e| async move { … }` or an `async fn` item), the lowering wraps it: `Handler::new(arg)` or `Handler::new_async(arg)` respectively. A value that already has type `Handler<E>` passes unchanged. A closure with any other signature is E0201 against `Handler<E>`. See §7.
  - **Rule O (optionals).** If the declared type is `Option<T>`: an omitted property passes `None` (**O1**); an argument that checks against `Option<T>` passes unchanged (**O2**); otherwise the argument is checked against `T` and wrapped in `Some(…)` (**O3**). The attempt in O2 is a quiet unification (as the checker's `finish()` already does for coercions) and emits nothing; failure of both O2 and O3 reports E0201 against `T`.
  Rules H and O are **element-site lowering rules**, not new general coercions: TYPE_SYSTEM §7's coercion list is unchanged for ordinary calls. They exist because Core has no default arguments and because every closure written in a handler position would otherwise need a mandatory `Handler::new(…)` wrapper. Both rules apply identically in Compact and Pro (§3.1).
- **Generics.** Generic arguments are inferred from the property arguments as for a call, or given explicitly with the Core path form `C::<T>(…)`. Unconstrained parameters are E0202.

### 4.3 Passing and rendering children (Decided)

- The children block of an element lowers to a `Vec<ui::Node>` built in source order (§9.4) and passed as the `children` property.
- Inside the receiving component, `{ children }` splices the vector into the current position. Because `children` is a `take` value, splicing it twice is E0401 (use after move); a component that needs the same children in two places must accept them as two properties or render the children once. This is Core ownership, not a UI rule.
- An embed `{ e }` accepts `ui::Node` (push one) or `Vec<ui::Node>` (append all); any other type is E0201 with expected type `ui::Node`.
- There is no way to inspect, filter or re-key individual child nodes in UI-2027 beyond `Vec` operations; node introspection is a non-goal.
- **Take and children across child-only renders (Decided — 9B.6a-spec, resolves Q2; implemented in 9B.6a-pin).** A child that re-renders alone (its own write, STATE_MODEL §5.1) must still see its `take` properties and its `children`. At parent delivery each non-Copy `take` value and the `children` vector are moved into runtime-owned storage of the child instance. Each child-only render reads that storage, and the children are spliced from a copy of the handle list. Node handles held by the storage are pinned: a node that leaves the committed tree while pinned is not freed until the storage releases it. A parent re-delivery replaces the storage, and the previous value is dropped after the parent's commit. Unmount drops it when the instance's tasks have drained (§8.1). Pinning is implemented (RUNTIME_API, 9B.6a-pin): a child-only render of a composed component with a `take` `Vec<ui::Node>` or `children` keeps its children and does not report the §5.3 runaway. A `take` type that holds a node handle other than a direct `Vec<ui::Node>` is not registered and keeps the direct call (KNOWN_LIMITATIONS).

### 4.4 Declaring reusable components (Decided)

Nothing beyond Core module rules: a component is an item; `pub` exports it; it may live in any module; two components may not share a name in one module (E0102). A component may instantiate itself (recursion through elements is function recursion); unbounded recursion is a stack overflow, as for functions. Components may be generic (§4.5). A library package can export components exactly as it exports functions; the package must depend on the `ui` library.

### 4.5 Generic components (Decided; render-props OPEN)

Generic parameters and bounds are supported on components exactly as on functions and are monomorphized per instantiation. Example:

```nx
use ui::{State, ClickEvent};

pub component Chooser<T: Clone + Display>(options: borrow Vec<T>, selected: State<Option<T>>) {
    state open: Bool = false
    let current = selected.get_clone()

    view {
        Column(gap: 4.0) {
            Row(gap: 4.0) {
                match current {
                    Some(v) => Text(text: v),
                    None => Text(text: "none"),
                }
                Button(label: "change", on_click: move |_| open.set(!open.get()))
            }
            if open.get() {
                for opt in options.iter() {
                    let choice = opt.clone()
                    Row(gap: 4.0) {
                        Text(text: choice)
                        Button(label: "pick", on_click: move |_| {
                            selected.set(Some(choice.clone()))
                            open.set(false)
                        })
                    }
                }
            }
        }
    }
}
```

`choice` is an owned `T` produced per iteration; the handler captures it by `move` and clones it on every call (the handler must stay repeatable, §7.3), while `Text(text: choice)` earlier in the same iteration only borrows it. The `for` has no `key`, so instances follow the index (W1001 does not fire: `Row`/`Text`/`Button` declare no state).

What is **not** available: closure-valued properties that build nodes (render-props, item templates) — Core v0.1 has no `Fn`-trait bounds and capturing closures cannot be passed to user functions, and there is no `view` expression outside components. This is OQ-UI-8. Lists are therefore rendered by the component that owns the loop, and reuse of per-item UI goes through an item component (`for item in … { ItemRow(item: item) }`).

### 4.6 Component identity and keys (Decided)

- Every **element occurrence** in a view block receives a compile-time **slot id**, unique within the enclosing component and assigned in lexical order (so both surfaces agree). Each branch of `if`/`match` and the body of `for` contains distinct slots.
- A **component instance** is identified by the triple *(parent instance, slot id, key)*. The key is the value of the `for … key k` expression for elements inside the loop body (nested loops concatenate keys), or the zero-based iteration index when the `for` has no `key` clause; outside loops the key is empty.
- Instance identity determines **state preservation**: on a re-render, a slot whose identity existed in the previous render keeps its state slots and does not re-run `state` initialisers; a new identity mounts a fresh instance; an identity that disappears unmounts (§8). Switching an `if` branch unmounts the old branch's instances. Reordering a keyed list preserves each item's instance; reordering an unkeyed list re-associates state by index.
- **Key expression type.** The key expression `k` has some type `K` for which `From<K> for ui::Key` exists. The `ui` library provides the impls for `Bool`, `Char`, all fixed-width and pointer-width integers, `String` and `borrow str` (copied); user types may `impl From<MyId> for ui::Key`. The expression is evaluated once per iteration and consumed. (A fully generic `Eq + Hash` key without the `Key` conversion is OQ-UI-14.)
- **Duplicate keys** within one `for` in one render are a programming error: the implementation MUST detect them and panic (abort, ADR-0005) with the duplicated key in the message. Keys of different `for` loops never interact.
- **Lint W1001** (SHOULD): a `for` without `key` whose body directly instantiates a component that declares `state` is reported as a warning ("unkeyed list of stateful components; state follows the index").

### 4.7 Built-in primitives and library types (Provisional — owned by 9C/9D; shapes needed for type-checking)

The compiler knows the following components by signature. Their visual and layout semantics are **not** defined here. Numeric sizes are `F32` in logical pixels (dp); the enums are `ui` library enums. 9C may add properties and primitives; renaming or removing anything below is a specification change that must be recorded.

| Element | Properties (declaration order) | Children | Notes |
|---|---|---|---|
| `Column` | `gap: Option<F32>`, `padding: Option<F32>`, `align: Option<ui::Align>` | yes | vertical flow |
| `Row` | `gap: Option<F32>`, `padding: Option<F32>`, `align: Option<ui::Align>` | yes | horizontal flow |
| `Stack` | `padding: Option<F32>` | yes | overlay |
| `Scroll` | `axis: Option<ui::Axis>` | yes | |
| `Fragment` | — | yes | transparent to layout; also produced implicitly (§2.9) |
| `Spacer` | `size: Option<F32>` | no | |
| `Text<T: Display>` | `text: borrow T`, `role: Option<ui::TextRole>` | no | copies the displayed text into the node (allocates) |
| `Button` | `label: borrow str`, `on_click: Handler<ClickEvent>`, `enabled: Option<Bool>`, `a11y_label: Option<borrow str>` | no | copies `label` |
| `TextField` | `value: State<String>`, `placeholder: Option<borrow str>`, `on_input: Option<Handler<InputEvent>>`, `on_submit: Option<Handler<SubmitEvent>>`, `on_focus: Option<Handler<FocusEvent>>` | no | two-way bound through `value` |
| `Image` | `source: borrow str`, `a11y_label: Option<borrow str>` | no | asset reference; placeholder in MVP 4 |

Library types referenced by the syntax (module `ui`; exact internal names are 9A/9B's, the shapes are normative):

| Type | Shape | Notes |
|---|---|---|
| `ui::Node` | opaque, owned, not `Copy` | result of every component; constructible only through elements |
| `ui::State<T>` | handle; `Copy`, `!Send`, `!Sync` | API in §6.2 |
| `ui::Handler<E>` | opaque, owned, not `Copy`; `Handler::new(|E| -> ())`, `call(borrow self, take e: E)` | compiler-known erased callable, §7.3 |
| `ui::Key` | library enum with `From` impls (§4.6) | |
| `ui::Align { Start, Center, End, Stretch }`, `ui::Axis { Vertical, Horizontal }`, `ui::TextRole { Body, Heading, Caption }` | plain enums | provisional |
| `ui::ClickEvent {}`, `ui::InputEvent { value: String }`, `ui::FocusEvent { focused: Bool }`, `ui::SubmitEvent {}` | plain structs | §7.2 |
| `ui::Context` | compiler-internal instance handle; `Copy`, `!Send`; the hidden first parameter of every component | §9.2; not nameable by user code in UI-2027; carried implicitly into handlers, hooks and `ui::spawn` (§7.4) |

---

## 5. Conditional rendering and lists

### 5.1 `if` / `else` (Decided)

```nx
if cond { nodes… } else if cond2 { nodes… } else { nodes… }
```

- `cond` is any Core expression of type `Bool` (E0201 otherwise), evaluated once per render in source order with the surrounding entries.
- Each branch is a `view_block`: zero or more entries, including nested `let`s, elements, loops and embeds. Branches need not produce the same number of nodes; a missing `else` produces zero nodes when `cond` is false.
- The branches are **distinct slots** (§4.6): switching branches unmounts the instances of the previous branch and mounts the new branch's instances with fresh state. Two syntactically identical elements in different branches are different slots.
- `if let` is not Core-2027 syntax and is therefore not view syntax either; use `match`.

### 5.2 `match` (Decided)

```nx
match expr { Pat1 => node, Pat2 if guard => { nodes… }, _ => {} }
```

- Patterns, guards and exhaustiveness follow Core `match` unchanged (E0220 for a non-exhaustive match). An arm whose right-hand side is a single `view_node` produces that node; a `view_block` arm produces its entries; `{}` produces nothing.
- Pattern bindings are available in the arm's entries with Core binding semantics (by value when the scrutinee is owned, as views when it is borrowed). The scrutinee is evaluated once per render.
- Each arm is a distinct slot group, as for `if` branches.

### 5.3 `for … key …` (Decided)

```nx
for pat in iterable key key_expr { nodes… }
```

- `iterable` is any expression accepted by Core `for` (`Iterator`, or a value with `into_iter()` per `STANDARD_LIBRARY_SPEC.md`); `pat` is a Core pattern. The loop runs to completion during the render; the entries of each iteration are appended in iteration order.
- `key_expr` is evaluated once per iteration, after `pat` is bound and before the body; its value (converted through `From<K> for ui::Key`, §4.6) identifies the iteration's instances. Omitting `key` uses the iteration index (§4.6, W1001).
- `break` and `continue` are **not** allowed inside a view `for` body (E1016), because the body is lowered into node construction, not into a statement loop with user control flow. Use the iterator adaptors (`filter`, `take`) or a `match`/`if` inside the body.
- Nested loops are permitted; keys compose per nesting level (§4.6). A `for` directly inside another `for` without any intervening element keeps both keys.
- A keyed loop MUST NOT yield two equal keys in one render (panic, §4.6).

### 5.4 Empty lists (Decided)

A `for` over an empty iterable produces **zero nodes** and no slots. There is no automatic placeholder. The idiomatic empty state is an explicit `if` on the collection, which keeps the "empty" view a separate slot:

```nx
if items.with(|v| v.is_empty()) {
    Text(text: "Nothing here yet")
} else {
    for item in items.get_clone().iter() key item.id { ItemRow(item: item) }
}
```

### 5.5 Where loops and conditions may appear (Decided)

`if`/`match`/`for` view forms are **view entries** only — they may appear directly in a `view_block` (including nested blocks and children blocks) but not inside a property expression. Inside property expressions the ordinary Core expression forms are used (`enabled: if x { true } else { false }`, `match`), because they produce values, not nodes. A node-producing form in expression position is a syntax error (E0002) with a message pointing at this rule.

### 5.6 Worked example

```nx
use ui::{State, ClickEvent};

#[derive(Clone, Eq)]
enum Filter { All, Open, Done }

#[derive(Clone)]
struct Todo { id: I64, title: String, done: Bool }

pub component TodoList(take todos: Vec<Todo>) {
    state items: Vec<Todo> = todos
    state filter: Filter = Filter::All

    let f = filter.get_clone()
    let visible = items.with(|all| {
        let mut out: Vec<Todo> = Vec::new()
        for t in all.iter() {
            let keep = match f { Filter::All => true, Filter::Open => !t.done, Filter::Done => t.done }
            if keep { out.push(t.clone()) }
        }
        out
    })

    view {
        Column(gap: 8.0) {
            Row(gap: 4.0) {
                Button(label: "All",  on_click: move |_| filter.set(Filter::All))
                Button(label: "Open", on_click: move |_| filter.set(Filter::Open))
                Button(label: "Done", on_click: move |_| filter.set(Filter::Done))
            }
            match visible.len() {
                0 => Text(text: "Nothing to show"),
                n => {
                    Text(text: n)
                    for todo in visible.iter() key todo.id {
                        let id = todo.id
                        Row(gap: 4.0) {
                            Text(text: todo.title)
                            if todo.done { Text(text: "✓") } else { Text(text: "·") }
                            Button(label: "toggle", on_click: move |_| items.update(|all| {
                                for t in all.iter_mut() { if t.id == id { t.done = !t.done } }
                            }))
                        }
                    }
                },
            }
        }
    }
}
```

The `with` closure captures `f` by borrow, which is legal because `with` runs the closure before returning (§6.2); the `update` closure in the toggle handler captures the `Copy` value `id`. `match visible.len() { 0 => …, n => … }` uses Core literal and binding patterns; the `n` arm is a `view_block` producing a `Text` followed by the nodes of the loop.

---

## 6. State, binding and reactivity

### 6.1 Model (Decided)

A component **instance** owns a fixed set of **state slots**, one per `state` member. A **render** is a run of the component's body: it evaluates derived `let`s, builds the view and returns a `ui::Node`. Renders are pure with respect to slots: a render reads slots and MUST NOT write them (§6.6). Slots are written only from **handlers** and **hooks**, through `State<T>` handles. A write marks the owning instance dirty; dirty instances are re-rendered together at the next frame tick; all writes between two frames coalesce into one re-render (UI_ARCHITECTURE §"Reactive State"). The frame tick, scheduling and diffing are owned by Phase 9B; the rules below are the observable contract they MUST satisfy.

### 6.2 `State<T>` API (Decided surface; internal representation Provisional — 9B)

| Method | Signature | Semantics |
|---|---|---|
| `get` | `fn get(borrow self) -> T where T: Copy` | copy of the current value |
| `get_clone` | `fn get_clone(borrow self) -> T where T: Clone` | clone of the current value |
| `with` | `fn with<R>(borrow self, f: |borrow T| -> R) -> R` | run `f` synchronously on a view of the value; `R` MUST NOT borrow from `T` (ordinary Core escape rule E0411) |
| `set` | `fn set(borrow self, take value: T)` | replace the value; drop the old one; mark dirty |
| `update` | `fn update(borrow self, f: |mut T| -> ())` | run `f` synchronously on the value with write access; mark dirty |
| `replace` | `fn replace(borrow self, take value: T) -> T` | swap, returning the old value; mark dirty |

- **Closure parameters.** `with` and `update` are *callable-accepting builtins* (§9.5): the compiler types their `f` argument directly against the written closure type (`Ty::Closure`), so the closure **may capture** surrounding bindings by borrow or copy, and it is **not** coerced to a `fn` pointer. This is deliberately narrower than a general higher-order facility — TYPE_SYSTEM §7 ("capturing closure cannot coerce to `fn`") is unchanged for user code — and the closure cannot escape because the builtin calls it before returning. Exposing the same ability to user-defined functions is a recorded Core roadmap item (OQ-UI-15, resolved as "builtin-only for MVP 4, generalisation deferred" — §9.5).
- Handles are `Copy`, `!Send` and `!Sync`; they are valid for the lifetime of the owning instance. Using a handle after its instance was unmounted is a programming error: the implementation MUST panic (abort) rather than silently drop the write. (Guaranteeing this statically is OQ-UI-4.)
- `with`/`update` closures run synchronously and MUST NOT call `set`/`update`/`replace` on the **same** handle (re-entrancy): the implementation MUST panic. Calls on other handles are permitted.
- Writes take effect **immediately** for subsequent reads (a handler that calls `n.set(1)` then `n.get()` reads `1`); only the re-render is deferred to the next frame. This is the "explicit mutation closures, updates batch to next frame" model of UI_ARCHITECTURE: the *batching* applies to tree updates, not to values.
- A write **always** marks the instance dirty; there is no equality short-cut (it would require `T: Eq`). 9B MAY add `set_if_changed` with an `Eq` bound as a library extension.
- `T` has no bounds except those implied by the methods used: `get` needs `Copy`, `get_clone` needs `Clone`, `with`/`set`/`update`/`replace` need nothing. `T` MUST be `'static` in the Core sense: views (`borrow str`, `borrow Vec<_>`) cannot be stored in state (E0201 against the `Sized`, owned requirement — in Core terms a reference type is not allowed as the `T` of `State<T>`; the checker rejects a `Ty::Reference` argument with E1018).

### 6.3 Declaring and initialising state (Decided)

Restated from §2.5 for completeness: `state NAME [: T] = init` — initialiser runs exactly once per instance (on mount), may consume `take` props, may read other state declared earlier (`state b = a.get() + 1` is legal; forward references are E0101), is **not** re-run when props change later. "Resetting state when a prop changes" is done explicitly in `on update` (§8.3) or by giving the element a different `key`.

### 6.4 One-way and two-way binding (Decided)

- **One-way (parent → child).** A property value is computed during the parent's render and copied/moved/borrowed into the child's render. When the parent re-renders, the child re-renders with the new value (a child whose parent re-rendered is **always** re-rendered in UI-2027; memoising children by prop equality is 9B's optimisation and MUST NOT change observable results beyond skipping pure work).
- **Two-way (child writes parent state).** The parent passes a `State<T>` handle (`TextField(value: draft)`). The child reads through it during its render and writes through it from its handlers. Because the slot belongs to the parent, the write marks the **parent** dirty; the parent's re-render re-renders the child. No event bubbling or "update out" parameter exists; the handle is the channel.
- **Callbacks (child → parent events).** A parent passes a `Handler<E>` capturing its own handles; the child invokes it from its handler. This is the only upward communication besides shared handles.
- There is no implicit observation of a `State<T>` read in a property expression beyond "the parent re-renders when its own slots change". Reading a *grandparent's* handle passed down as a prop and writing it marks the grandparent dirty, which re-renders the whole subtree.

### 6.5 Derived values (Decided; memoised derivations OPEN)

A derived value is an ordinary `let` member or view-block `let`, recomputed on every render in source order. It may read any number of slots and props. It is **not** a slot: it cannot be written, is not preserved across renders, and does not itself trigger anything. The memoised `Derived<T>` signal named in UI_ARCHITECTURE is a Phase 9B library facility (and possibly a `derived` member keyword) — OQ-UI-3. UI-2027 needs no syntax for it; a `let` is always correct, only potentially redundant.

### 6.6 What triggers a re-render and what does not (Decided)

| Event | Re-render? |
|---|---|
| `set`/`update`/`replace` on a slot of instance *I* | *I* is re-rendered at the next frame (once, regardless of count) |
| *I*'s parent re-renders | *I* re-renders (same frame, after the parent) |
| a prop value changes | only via the parent re-rendering (props cannot change otherwise) |
| a derived `let` "changes" | never by itself |
| reading a slot (`get`/`with`) | never |
| writing a slot from a `with` closure of a different handle | yes, for that slot's owner |
| handler invocation without writes | never |
| `on mount`/`on update` writing a slot | yes (next frame; §8.5 guards infinite loops) |
| a timer, task completion or platform event | only if its callback writes a slot |
| an async handler task or `ui::spawn` task writing a slot (§7.4) | yes — same rule as a handler write; a task of a detached (unmounting) instance writes with no visible effect |

Render purity: a render body (members other than hooks, and the view) MUST NOT call `set`/`update`/`replace`. The checker cannot see through all call chains, so this is enforced **dynamically**: the handle methods panic when invoked while the owning tree is rendering ("state written during render"). 9A MAY add a static lint for the direct case (`W1002`). `mut` props are rejected statically for the same reason (§2.3).

### 6.7 Error state semantics (Decided; error boundaries OPEN)

- A component cannot fail: there is no `Result`-returning render and no `?` in a view (E0201: `?` needs a `Result`/`Option`-returning context; the render context is `ui::Node`). Fallible work happens in handlers and hooks, which may use `?` internally only inside their own nested closures/functions that return `Result`; the handler itself returns `()` and MUST decide what to do with an error — typically store it in a slot of enum type and render it (`Load::Failed(reason)` in Example P-C). Ignoring a `Result` in a handler is the existing **W0201**.
- A panic anywhere in render, handler or hook aborts the process (ADR-0005 `panic=abort`). Error-boundary components that catch failures of a subtree are **not** in UI-2027 (OQ-UI-6).
- Compile-time error tolerance (rendering partially broken trees in the preview, `Error` nodes) belongs to Phase 10 and does not affect these semantics.

### 6.8 Examples

**Explicit reset on prop change:**

```nx
pub component Pager(page_count: I32) {
    state page: I32 = 0
    on update { if page_count > 0 && page.get() >= page_count { page.set(0) } }
    view {
        Row(gap: 4.0) {
            Button(label: "<", on_click: move |_| page.set(page.get() - 1), enabled: page.get() > 0)
            Text(text: page.get() + 1)
            Button(label: ">", on_click: move |_| page.set(page.get() + 1), enabled: page.get() + 1 < page_count)
        }
    }
}
```

`page_count` is a `borrow I32`, i.e. a `Copy` value received by view; inside the `move` closures `page_count` is copied, which is permitted because Core copies `Copy` values out of views (TYPE_CHECKER §Inference "auto-deref-copy"). The `on update` hook writes a slot: that schedules one more render in which the condition is false, so the loop terminates (§8.5).

**Two-way binding with validation state:**

```nx
use ui::{State, SubmitEvent};

pub component EmailForm(take on_valid: Handler<String>) {
    state email: String = String::from("")
    state error: Option<String> = None

    let submit = move |_: SubmitEvent| {
        let value = email.get_clone()
        if value.as_str().contains("@") {
            error.set(None)
            on_valid.call(value)
        } else {
            error.set(Some(String::from("missing @")))
        }
    }

    view {
        Column(gap: 4.0) {
            TextField(value: email, placeholder: "email", on_submit: submit)
            match error.get_clone() {
                Some(msg) => Text(text: msg, role: ui::TextRole::Caption),
                None => {},
            }
        }
    }
}
```

`on_valid` is declared `take`: the closure `submit` captures it by `move`, which requires an owned value. Had the property been `borrow on_valid: Handler<String>` (the default mode), the `move` capture would move out of a borrowed place — the Core error E0410 — and the fix would be either `take` (as here; the parent constructs a fresh handler every render anyway) or an explicit `on_valid.clone()` into a `let` before the closure (`Handler<E>` is `Clone`, §7.3). The invalid variant is X-8 in §11. This is P3 in action: the UI layer adds no ownership rule, so the Core rule shows up unchanged.

---

## 7. Event handling

### 7.1 Declaring handlers (Decided)

A component that *emits* events declares a property of type `Handler<E>` (required) or `Option<Handler<E>>` (optional). A component that *consumes* events supplies a closure or `Handler<E>` value at the element site (§2.6). Built-in primitives declare their events the same way (§4.7); there is no separate "event attribute" syntax, and property names starting with `on_` are a convention, not a rule.

Calling a handler: `h.call(event)` (consumes the event value). Calling an optional handler: `match h { Some(h) => h.call(e), None => {} }`. `Handler<E>` MUST NOT be called during a render (dynamic panic, same rule as state writes §6.6) — handlers are for reacting, not for computing views.

### 7.2 MVP event types and payloads (Provisional — 9C/9E may extend; shapes normative for 9A)

| Event | Payload struct (module `ui`) | Emitted by | Notes |
|---|---|---|---|
| click | `ClickEvent {}` | `Button` | pointer/keyboard/a11y activation collapse into one event |
| input | `InputEvent { value: String }` | `TextField` (`on_input`) | fires per edit; `value` is the full new text (the bound `State<String>` is updated by the runtime **before** the handler runs — write-then-dispatch, resolved 2026-12-26 by ADR-0051) |
| submit | `SubmitEvent {}` | `TextField` (`on_submit`) | IME "done"/Enter |
| focus | `FocusEvent { focused: Bool }` | `TextField` (`on_focus`) | one event type for gain and loss |

Events are plain structs: owned, `Clone`, `Send`-neutral (they contain no handles). Pointer coordinates, key codes, long-press, scroll and gesture events are **not** in UI-2027 (handed to 9C/9E; the `Handler<E>` shape does not change when they are added). User components define their own event payload types freely — any `E` works (`Handler<String>` in §6.8 is legal).

### 7.3 `Handler<E>` (Decided shape; implementation Provisional — 9A/9B)

- `Handler<E>` is an owned, `Clone`, non-`Copy`, `!Send` value wrapping a repeatably callable closure `|E| -> ()`. It is the **only** place in UI-2027 where a capturing closure crosses a function boundary; Core-2027 forbids passing capturing closures to user functions (ADR-0004 v2 "no `Fn` trait bounds"), so `Handler::new` is a **compiler-known constructor** (registered like other builtin associated functions in `nexa-sema::builtins`) that accepts a `Ty::Closure` or `Ty::Function` of the right shape and erases it. The erased representation (a heap cell with a refcount, a monomorphized vtable, or a closure-specific adapter struct) is 9A/9B's decision and is not observable.
- Captures: the closure is created in a render, stored in a node, and invoked after the render returns. Hence every capture that is not `Copy` MUST be owned (`move`) and views cannot be captured (Core E0412). `State<T>` handles, `Handler<E>` clones, and owned data cloned in the render are the normal captures.
- The closure MUST be callable any number of times: a capture consumed inside the body (`move |_| sink.send(owned_value)` where `owned_value: String` is moved) makes it one-shot, which is rejected with **E1017** ("event handler consumes its capture; it must be callable repeatedly"). The ownership checker already distinguishes by-value use of a captured binding from borrowed use when computing closure capture modes (LOWERING §"closure captures Borrow/Mut/Move"); 9A reuses that analysis.
- Handler return type is `()` for a synchronous handler or `Future<()>` for an asynchronous one (§7.4). A closure returning any other type is E0201 (expected `()` or `Future<()>`). Returning a "handled / propagate" flag is not supported because no bubbling exists (§7.5).

### 7.4 Async handlers and asynchronous work (SUPPORTED — Decided shape, resolves OQ-UI-7; detailed semantics tracked in 9A.1.8)

Asynchronous event handlers and asynchronous loading **are part of UI-2027**. An earlier draft rejected them with E0601; that would have made the MVP 4 sample application (network request, loading and error states — Master Prompt Phase 9 Workstream 9; "Async state" in Workstream 2) inexpressible and is withdrawn. The shape below is Decided; the items listed under *9A.1.8* are refinements of this shape, not alternatives to it.

#### 7.4.1 Two spellings, no new syntax

| Form | Spelling | Meaning |
|---|---|---|
| **Async handler** | a handler closure whose body is an `async move` block: `on_click: move |_| async move { … .await … }` (Pro: `move |e: ClickEvent| async move { … }`), or an `async fn` item of type `fn(E) -> Future<()>` | the closure runs synchronously on the UI thread when the event fires and produces a `Future<()>`; the runtime **spawns** that future on the component instance's task scope (§7.4.2). Rule H (§4.2) selects `Handler::new_async` for the `|E| -> Future<()>` shape. |
| **`ui::spawn(future)`** | `ui::spawn(async move { … })` anywhere inside a component's hooks or handler bodies (e.g. `on mount { ui::spawn(async move { … }) }`) | spawns `future: Future<()>` on the instance's task scope and returns `()`. `ui::spawn` is a compiler-known builtin that is lowered to `ui::__spawn(__ctx, future)`; it is legal only where a component context exists — outside a component body it is the existing **E0602** (spawn outside a task scope), and in a render expression (member `let`s, state initialisers, property expressions) it is **E1016** because renders must not start work. |

Both forms use Core async syntax unchanged (`async move { }` blocks, `.await`, `async fn`); no `async` closure syntax is introduced. A `.await` written directly in a *synchronous* handler or hook body remains the ordinary **E0601** (the body is not an async context); the fix is the first form.

#### 7.4.2 Lifetime scope: the instance task scope (Decided)

- Every component instance owns one **task scope** — a `TaskScope` in the sense of CONCURRENCY_MODEL §2 — created lazily on the first spawn and a child of the application's root scope. All futures from async handlers and `ui::spawn` of that instance are direct children of it. There are no detached tasks (CONCURRENCY_MODEL §2), and a task may itself open an ordinary Core `TaskScope` for structured sub-tasks.
- **Unmount cancels.** When the instance's identity disappears from the committed tree (§8.1), cancellation is requested for its scope **before** `on unmount` runs. Cancellation is cooperative at `.await` points (Core rule). The instance is then *detached but draining*: its state slots stay alive until every child task has completed its cancellation; writes through handles during this window are accepted and simply have no visible effect (the instance is no longer rendered). Draining never blocks the UI thread — it completes across subsequent frames if a child is waiting on a worker; only after the drain are the slots dropped (reverse declaration order) and the instance destroyed, after which handle use panics as §6.2 specifies. A `ui::spawn` issued by a task of a detached instance is a no-op (the scope is no longer live).
- Tasks of one instance are **not** serialized or de-duplicated: a second event while a previous task is pending spawns a second task. Superseding a stale response is the author's decision; the generation-counter idiom in §7.4.5 is the recommended pattern. 9A.1.8 may add a convenience (`ui::spawn_latest`) that cancels the previous task of the same handler.

#### 7.4.3 Where tasks run and what they may touch (Decided)

- Instance tasks are polled by the **UI executor**: a single-threaded executor driven on the UI thread by the host frame loop (the `platform` UI dispatcher of STANDARD_LIBRARY_SPEC §2 `mobile`; the preview's loop in `dev`). Consequently their futures need **not** be `Send`: they may capture `State<T>` handles, `Handler<E>` values and `ui::Context`, all of which are `!Send`.
- A task's synchronous segment between two suspension points runs exactly like a handler invocation (§7.5): never concurrently with a render, a hook, another handler or another task's segment. State writes inside it follow §6.2 — the value changes immediately, the re-render is coalesced to the next frame.
- CPU-heavy, blocking or I/O work MUST NOT run on the UI executor. The pattern is Core's: offload with `spawn_blocking` or a worker-executor task, which requires `Send` captures — a `State<T>` handle captured into such a task is the existing **E0603** — await the result in the UI task, then write state. Runtime I/O futures (`nxr-net`, filesystem, timers) are driven by the runtime reactor/blocking pool and may be awaited directly from a UI task without blocking the UI thread.
- E0420 (borrow held across `.await`) applies unchanged; because handles and event payloads are owned/`Copy`, idiomatic tasks hold no borrows across awaits.

#### 7.4.4 Errors, profiles and prerequisites

- The future's output type is `()`. Failures are values: store them in a slot (`Remote::Failed(err)`) and render them. (9A.1.8 may additionally accept `Future<Result<(), E>>` with a documented policy for `Err`; until then `?` is used inside helper `async fn`s that return `Result`, as in §7.4.5.)
- Async handlers require the Async-2027 level (`nxr-async`, LANGUAGE_SPEC §2.2). A package whose profile lacks async hits the **existing Core gate** on the `async` block (E0801, CONCURRENCY_MODEL §1) — there is no UI-specific gate, and synchronous handlers remain available everywhere (§1.5). The MVP 4 sample application therefore needs `async` in its (`mobile`) profile; 9G/STANDARD_LIBRARY_SPEC §2 must link `nxr-async` for `mobile`.
- **Implementation prerequisite (recorded, not a language rule):** the compiler does not yet emit async state machines (PHASE_08 report; Backend 0 reports E0801 for async codegen). Async handlers can be parsed and type-checked by 9A.1 immediately; running them natively depends on async codegen landing, and the Phase 10 MIR interpreter may execute them in preview earlier.

**Tracked for 9A.1.8 (refinements inside this shape):** exact scope creation point and drain scheduling; whether `ui::spawn` returns a cancellable handle; `ui::spawn_latest`; `Future<Result<(), E>>` policy; executor hand-off details with 9G's dispatcher; test matrix (cancel on unmount, stale response, re-entrancy, write-after-detach).

#### 7.4.5 Example — network request with loading and error states (the MVP 4 pattern)

```nx
use ui::{State, ClickEvent};
use app::net::{fetch_user, User, NetError}   // app-provided: `async fn fetch_user(id: I64) -> Result<User, NetError>`; `User`, `NetError: Clone`; `NetError: Display`

#[derive(Clone)]
enum Remote { Loading, Ready(User), Failed(NetError) }

// Bumps the generation, shows the loading state and returns this attempt's generation number.
fn begin(generation: State<U32>, remote: State<Remote>) -> U32 {
    let g = generation.get() + 1
    generation.set(g)
    remote.set(Remote::Loading)
    g
}

// Runs on the UI executor; a stale completion (superseded by a newer attempt) writes nothing.
async fn load_user(user_id: I64, my_gen: U32, generation: State<U32>, remote: State<Remote>) -> () {
    let outcome = fetch_user(user_id).await
    if generation.get() != my_gen { return }
    match outcome {
        Ok(user) => remote.set(Remote::Ready(user)),
        Err(e) => remote.set(Remote::Failed(e)),
    }
}

pub component UserCard(user_id: I64) {
    state remote: Remote = Remote::Loading
    state generation: U32 = 0

    on mount {                                     // asynchronous loading from a synchronous hook
        let g = begin(generation, remote)
        ui::spawn(load_user(user_id, g, generation, remote))
    }

    view {
        Column(gap: 6.0) {
            match remote.get_clone() {
                Remote::Loading => Text(text: "Loading…"),
                Remote::Ready(user) => Text(text: user.name),
                Remote::Failed(reason) => {
                    Text(text: reason, role: ui::TextRole::Caption)
                    Button(label: "Retry", on_click: move |_| {          // synchronous handler that spawns
                        let g = begin(generation, remote)
                        ui::spawn(load_user(user_id, g, generation, remote))
                    })
                },
            }
            Button(label: "Refresh", on_click: move |_| async move {    // asynchronous handler
                let g = begin(generation, remote)
                load_user(user_id, g, generation, remote).await
            })
        }
    }
}
```

If `UserCard` is unmounted while a request is in flight, the instance scope is cancelled: `fetch_user(..).await` observes cancellation, `load_user` completes without writing, the slots are dropped, and no handler or task of the old instance can run again.

#### 7.4.6 Verification against the Master Prompt

- **Async/await and structured concurrency (Part II §19):** uses Core `async`/`.await`/`async fn` unchanged; every task is a child of a `TaskScope` (the instance scope) under the application root — no detached tasks, hierarchical cancellation, drain before destruction — exactly CONCURRENCY_MODEL §2.
- **Closures (§19):** an async handler is an ordinary closure returning an `async move` block; no new closure form.
- **Reactive state and component model (§25) / Workstream 2 "Async state":** tasks write state through the same handles with the same re-render rules (§6.2, §6.6); no second state mechanism.
- **MVP 4 — network requests in the UI sample app:** §7.4.5 is the required pattern (request, loading state, error state, retry, cancellation on navigation away) and is expressible with this specification.
- **MVP 5 — stable, documented diagnostics:** no new code beyond the allocated family: E0601 keeps its meaning for synchronous bodies, E0602 for `ui::spawn` outside a component, E0603 for `!Send` captures in worker tasks, E0420 for borrows across awaits, E1016 for spawning in a render.
- **Compact/Pro equivalence (Part I §5):** the two surfaces differ only by the Core Pro rules (explicit closure parameter types and terminators); both lower to the same `Handler::new_async`/`ui::__spawn` calls.

### 7.5 Dispatch guarantees (Decided; threading Provisional — 9B/9G)

- Handlers — and the synchronous segments of instance tasks (§7.4.3) — run on the **UI thread** (the thread that owns the component tree, named by the `platform` dispatcher in 9G), never concurrently with a render, another handler, a task segment, or a hook of the same tree.
- A handler runs for the **last committed render**: a handler created in render *n* is the one invoked until render *n+1* commits, after which the handler created in render *n+1* replaces it. An event that arrives between a write and the following frame is delivered to the still-committed handler; this is why handlers read state through handles rather than captured snapshots.
- There is no event propagation (bubbling/capture) between components in UI-2027: an event is delivered to exactly the handler of the primitive that produced it. Parents learn about it only through callbacks or shared handles (§6.4).
- Handler exceptions do not exist (panic = abort). A handler that must report failure stores it in state (§6.7).

### 7.6 Examples

**Inline, named and forwarded handlers in one component:**

```nx
use ui::{State, Handler, ClickEvent, InputEvent};

pub component SearchBox(take on_search: Handler<String>, placeholder: Option<borrow str>) {
    state query: String = String::from("")
    state touched: Bool = false

    let mark_touched = move |_: InputEvent| touched.set(true)

    view {
        Row(gap: 4.0) {
            TextField(value: query, placeholder: placeholder, on_input: mark_touched)
            Button(label: "Go", enabled: touched.get(), on_click: move |_| on_search.call(query.get_clone()))
        }
    }
}
```

`on_search` is a `take Handler<String>`; the `move` closure takes ownership of it, so it may be captured once (one closure) and called repeatedly (`call` borrows `self`). `placeholder: Option<borrow str>` is forwarded unchanged (rule O2) — it is a view that lives for the duration of this render, and `TextField` copies it into the node, so no escape occurs.

---

## 8. Lifecycle

### 8.1 Instance lifecycle (Decided)

An instance passes through exactly these phases:

```
create ─► [state initialisers] ─► first render ─► commit ─► on mount
   ─► { (dirty or parent re-render) ─► render ─► commit ─► on update }*
   ─► detach (cancel instance task scope, §7.4.2) ─► on unmount ─► drain tasks (across frames if needed)
   ─► drop state slots (reverse declaration order) ─► destroyed
```

- **create**: the identity (§4.6) appears for the first time in a committed render of the parent.
- **state initialisers** run in declaration order, once.
- **render** runs the body; **commit** makes the resulting nodes the current tree (the diff/apply step is 9B/9D's).
- **`on mount`** runs once, after the first commit of the instance and of its whole subtree (children mount before parents; siblings in source order). The tree is therefore complete when `on mount` runs, which is what subscriptions and measurements need.
- **`on update`** runs after every subsequent commit of the instance (whether triggered by its own slots or by a parent re-render), after its children's `on update`/`on mount` hooks. It does **not** run after the first commit.
- **`on unmount`** runs when the identity disappears from the parent's committed render, when the parent itself unmounts, or when the application tears the tree down. Cancellation of the instance's task scope is requested first (§7.4.2). Parents unmount before children (so a parent's `on unmount` can still see a consistent subtree); after the hook returns and the instance's tasks have drained, the state slots are dropped in **reverse declaration order** (MEMORY_MODEL reverse-drop rule), which runs the `Drop` of any guard stored in state.
- Hooks of **different** instances in one frame run in the order given above (children first, siblings in source order); hooks never run concurrently with each other or with a render.

### 8.2 What hooks may do (Decided)

| Inside a hook you may… | Notes |
|---|---|
| read and write state slots (`get`/`set`/`update`/…) | writes mark the instance dirty for the next frame (§8.5) |
| read `take`/owned props captured by `move` (copied or cloned at hook creation), and read `borrow` props directly (V-13) | hooks are `move` frames but exempt from rule H's handler capture checks (E0410/E0412/E1017) — those apply only to element `on_*` handlers (§2.8, §7.3) |
| call ordinary functions, do I/O, log, start timers/subscriptions whose guard is stored in a slot | blocking I/O stalls the frame; discouraged |
| call `Handler<E>` props | e.g. notify a parent on mount |
| start asynchronous work with `ui::spawn(async move { … })` | the task belongs to the instance scope and is cancelled on unmount (§7.4) |

| Inside a hook you may NOT… | Enforcement |
|---|---|
| produce nodes or change the view directly | no view syntax outside `view` (syntax) |
| return a value | hook block type is `()` (E0201) |
| `.await` directly in the hook block | E0601 — a hook block is synchronous; put the asynchronous part in `ui::spawn(async move { … })` (§7.4) |
| write a slot of an instance that has unmounted | dynamic panic (§6.2) |
| access another instance's slots without a handle | impossible by construction |

### 8.3 `on update` and prop changes (Decided; payload OPEN)

`on update` receives no arguments; it observes the *current* props and slots. To react to a prop change the component compares against a slot that stores the previously seen value:

```nx
pub component UserCard(user_id: I64) {
    state shown_id: I64 = user_id
    state profile: Option<String> = None

    on mount { profile.set(load_profile(user_id)) }
    on update {
        if shown_id.get() != user_id {
            shown_id.set(user_id)
            profile.set(load_profile(user_id))
        }
    }

    view {
        match profile.get_clone() {
            Some(name) => Text(text: name),
            None => Text(text: "loading…"),
        }
    }
}
```

(`load_profile` is a blocking function returning `Option<String>`.) Whether `on update` should receive previous props/state as an argument instead is OQ-UI-12.

### 8.4 Cleanup: subscriptions and timers (Decided; API Provisional — 9B)

Cleanup follows the Core model — RAII, not callbacks. Anything that must be undone on unmount is represented by a **guard value** whose `Drop` performs the cleanup (timer handle, subscription token, file handle). The guard is created in `on mount` and stored in a state slot of type `Option<Guard>`; when the instance unmounts the slot is dropped and the guard's `Drop` runs. `on unmount` is for work that is **not** naturally a `Drop` (final logging, flushing, telling a parent through a handler). Returning a cleanup closure from `on mount` is not supported (OQ-UI-13).

```nx
use ui::{State, Timer, Tick};

pub component Clock() {
    state seconds: I64 = 0
    state ticker: Option<Timer> = None

    on mount {
        ticker.set(Some(Timer::every_ms(1000, move |_: Tick| seconds.update(|s| *s += 1))))
    }
    on unmount { log("clock stopped") }

    view { Text(text: seconds.get()) }
}
```

Requirements this places on 9B's `ui::Timer`: construction from the UI thread, callbacks dispatched on the UI thread (so the `State` handle is usable), `Drop` cancels, callbacks delivered after `Drop` are impossible. The `Tick` payload type and `every_ms` name are illustrative.

### 8.5 Hooks that write state (Decided)

A write in `on mount` or `on update` marks the instance dirty and causes **one more** render in the next frame, after which `on update` runs again. A hook that writes unconditionally on every update therefore loops forever at one render per frame. The implementation MUST detect **N consecutive frames** in which the same instance was re-rendered solely because its own `on update` wrote state (recommended N = 50, Provisional — 9B) and panic with a diagnostic message naming the component; it MUST NOT silently throttle. The idiom in §8.3 (compare before writing) converges in one extra frame.

**Guards over collections (Decided — 9B.6a-spec, resolves Q3).** A clamp that writes a state derived from a collection's length MUST include the non-empty condition in its guard: `if count > 0 && page.get() >= count { page.set(0) }`. A guard of the form `page >= count` alone does not terminate when `count == 0` (`0 >= 0` holds at every render), and the §5.3 detector reports it. An empty collection renders its empty branch and performs no write. The state keeps its value and is clamped by the first update in which the collection is non-empty. W1002 (direct writes in a render) stays optional and is not mandated by this rule.

### 8.6 Lifecycle and the host platform

Component lifecycle is **not** the Android Activity lifecycle (`Created/Resumed/Paused/Stopped/…`, UI_ARCHITECTURE/PREVIEW_ARCHITECTURE). Process-level events are delivered by 9G's `platform` module as ordinary subscriptions whose guards live in state (§8.4). A backgrounded application does not unmount its components; a destroyed application unmounts the root, which cascades.

---

## 9. Compilation to the shared semantic model

This section is normative for Phase 9A. It fixes *where* UI constructs exist in the pipeline, *what* they become, and *which* checks apply. The guiding rule is **P2**: UI syntax exists in the AST and is understood by the semantic checker; it does **not** exist in HIR, MIR, or codegen. Every UI construct is defined by its desugaring (§9.3) — the ownership and type semantics of a construct **are** those of its desugared form, and an implementation may check the construct directly or check the desugared form, as long as diagnostics point at the UI source.

### 9.1 Components are functions (Decided)

**Decision.** A component is an ordinary function item in the semantic model, with (a) a fixed return type `ui::Node`, (b) a hidden first parameter `__ctx: ui::Context` (a `Copy`, `!Send` instance handle passed by value, so that `move` closures and tasks can carry it), (c) a flag on its symbol that marks it as a component, and (d) a side table describing its properties and slots. It is not a struct, not a trait implementation, and not a new symbol kind.

**Alternatives considered.**

| Alternative | Why rejected |
|---|---|
| Struct per component + `trait Component { fn render(…) }` | A node tree holds *heterogeneous* children, which needs trait objects or associated types; Core-2027 has neither (ADR-0004 v2, TYPE_SYSTEM). State would also require a second ownership story for the struct instance. |
| A new item kind with its own symbol kind, its own HIR node and a UI-specific IR | Duplicates name resolution, generics, monomorphization, closure capture, ownership and codegen for a construct that is, operationally, "evaluate arguments, call, get a node" — violates the user's constraint that UI must not be a parallel language; the Core checker already handles every piece needed. |
| Pure AST→AST desugaring in the parser (no sema knowledge) | Loses property names at diagnostics, cannot enforce "components only in views / views only of components", and cannot type the hidden context, keys and slot ownership. Also makes Compact/Pro formatter conversion lossy. |
| Plain functions with an `#[component]` attribute and ordinary call syntax (the UI_ARCHITECTURE `counter_view` sketch) | Already judged by LANGUAGE_SPEC §1 to need "ordinary function calls" rewriting; without named properties, children blocks, keyed loops and slot identity it cannot express the required semantics, and `#[component]` is outside the attribute whitelist (E0701) — adding it is the same amount of language change as a contextual keyword with far less syntax to show for it. |

**Consequences.**

- Name resolution, `use`, visibility, generics, bounds, monomorphization, recursion, `#[cfg]`, documentation and the module system work on components with **no new rules** (§4.4).
- HIR, MIR, `verify`, and all backends receive a function with one extra leading parameter. `dump_fn_canonical` prints it like any other parameter.
- Two restrictions make the function nature internal: a component path is legal **only** as an element head or as the argument of the root-mount builtin (§9.3.9); using it as a call target or as a value is **E1015** ("components are instantiated in view blocks, not called"). Conversely, an element head MUST resolve to a component (E1014).
- The hidden parameter is not nameable in UI-2027. Asynchronous work does not need it: `ui::spawn` (§7.4) is lowered against it implicitly. OQ-UI-5 asks whether it should become nameable for imperative platform/layout APIs.

### 9.2 Pipeline placement (Decided)

```
source ──► nexa-lexer ──► nexa-parser ──► nexa-ast ──► nexa-sema ──► nexa-hir (lower) ──► verify ──► nexa-mir ──► codegen
           unchanged      + component     + Component   + ComponentInfo   desugars every UI      unchanged (no new HIR kinds)
                          + view grammar    + View nodes   + element/view checks   construct (§9.3)
                                                           + callable-accepting
                                                             builtin params (§9.5)
                                                           + `ui` builtin module
```

| Crate | Change required by UI-2027 | New IR kinds |
|---|---|---|
| `nexa-token`, `nexa-lexer` | **none** — the contextual words are ordinary `Ident` tokens (§1.6) | — |
| `nexa-ast` | `ItemKind::Component` and the view node types of §9.4 | AST only |
| `nexa-parser` | `component_decl` and view grammar for both surfaces, in the *same* `Parser` (surface-aware, as Core) | — |
| `nexa-sema` | `ComponentInfo` side table; `check_component`, `check_element`, `check_view_block`; callable-accepting parameter class for builtins; registration of the `ui` builtin module (types, primitives, methods) via the existing `method!`/`assoc!` tables; diagnostics E10xx/E11xx, W10xx | — |
| `nexa-hir` (`lower`) | desugaring of §9.3 | **none** — output uses existing `HirExprKind`/`HirCallKind` only |
| `nexa-hir` (`verify`), `nexa-mir` | none for the language. (`Handler` erasure may need a MIR/codegen capability, §9.5/OQ-UI-16.) | — |
| `nexa-codegen-c` / Backend 0 | none for the language; closure erasure support per OQ-UI-16 | — |
| `nexa-format` | printing of the new nodes; `--surface` conversion rules of §3.5 | — |
| `runtime/` (`ui` runtime, Phase 9B) | instances, slots, dirty set, frame tick, handler storage, key table, timers | — |

### 9.3 Desugaring (Decided)

The desugaring is specified as source-to-source for readability, but it is performed **at AST→HIR lowering**, after type checking, on typed trees; the intermediate names (`__ctx`, `__c3`, `__kids`, `__k`) are HIR locals with no surface spelling and never collide with user names (no `_`-prefixed identifiers exist in source, LANGUAGE_SPEC/E0001). Library entry points written `ui::__name` are compiler-known and not resolvable from source.

#### 9.3.1 Component item

```nx
pub component C<G: B>(a: borrow A, take b: Bv, take children: Vec<ui::Node>) where G: W {
    state s1: T1 = init1
    let d = derived_expr
    on mount   { m_body }
    on update  { u_body }
    on unmount { x_body }
    view { ENTRIES }
}
```
⇓
```nx
pub fn C<G: B>(__ctx: ui::Context, a: borrow A, take b: Bv, take children: Vec<ui::Node>) -> ui::Node where G: W {
    let s1: ui::State<T1> = ui::__state_slot::<T1>(__ctx, 0, | | init1)      // once-callable thunk, slot ordinal 0
    let d = derived_expr                                                      // unchanged
    ui::__hook_mount(__ctx,   move | | { m_body })                            // escaping, repeatable
    ui::__hook_update(__ctx,  move | | { u_body })
    ui::__hook_unmount(__ctx, move | | { x_body })
    ⟦ENTRIES⟧ᵣₒₒₜ                                                             // §9.3.3
}
```

- Slot ordinals are assigned in declaration order starting at 0; the slot set of the function is recorded in `ComponentInfo` and verified by the runtime on mount (type and count), which is how `State<T>` handles stay typed without reflection.
- The initialiser thunk is a **once** callable-accepting argument (§9.5): it may move `take` properties; it is dropped unevaluated when the instance already exists.
- A hook's `move` closure is created on every render and replaces the instance's stored hook of that kind; it is invoked per §8.1. Hooks capture exactly what Core `move` closures capture.
- The short form `component N(props) = node` is parsed as a body whose view holds the single entry `node`; nothing else differs.

#### 9.3.2 Element

For a component `K` with declared properties `p₁…pₙ` (declaration order), children index `c` (if any), and an element `K(aᵢ: eᵢ …) { CHILD_ENTRIES }` occurring at slot `σ` under the current context `__ctx`:

```nx
{
    let __cσ: ui::Context = __ctx.child(σ, ⟦key⟧)          // ⟦key⟧ = the key of the enclosing `for` frame, else ui::Key::none()
    let __tᵢ = ⟦eᵢ⟧ₕₒ   for each written argument, in WRITTEN order    // ⟦·⟧ₕₒ applies rules H and O of §4.2
    let mut __kids: Vec<ui::Node> = Vec::new()              // only if K declares children
    ⟦CHILD_ENTRIES⟧ into __kids                             // §9.3.3
    K::<…>(__cσ, arg(p₁), …, arg(pₙ))                       // positional call in DECLARATION order:
                                                            //   arg(pⱼ) = __tᵢ if written, None if omitted Option, __kids for `children`
}
```

The block has type `ui::Node`. Modes apply at the call exactly as for a Core call (borrow of `__tᵢ` for `borrow` properties; move for `take`). Because each `eᵢ` is evaluated into a temporary **before** the call, a `borrow` property argument that is a temporary (e.g. `label: name.get_clone().as_str()`) lives until the end of the enclosing block — long enough for the callee, which must copy anything it keeps (§4.7).

#### 9.3.3 View entries

Let `__kids` be the vector of the nearest enclosing element (or the root vector, §9.3.4). Entries lower in source order:

| Entry | Lowering |
|---|---|
| `let` | unchanged `let` in the same block scope |
| element `E` | `__kids.push(⟦E⟧)` |
| `{ e }` with `e: ui::Node` | `__kids.push(e)` |
| `{ e }` with `e: Vec<ui::Node>` | `for __n in e { __kids.push(__n) }` |
| `if c { A } else { B }` | `if c { ⟦A⟧ } else { ⟦B⟧ }` — both branches push into the same `__kids`; each branch's elements have their own slot ordinals |
| `match e { pᵢ [if gᵢ] => Bᵢ }` | `match e { pᵢ [if gᵢ] => { ⟦Bᵢ⟧ } }`, arms of type `()` |
| `for pat in it key k { B }` | `for pat in it { let __k: ui::Key = ui::Key::from(k); let __cf: ui::Context = __ctx.keyed(__k); ⟦B⟧ with __ctx := __cf }` |
| `for pat in it { B }` (no key) | as above with `let __i: Usize` counter declared before the loop, `ui::Key::index(__i)` as the key, and `__i += 1` at the end of the body |

Slot ordinals (`σ`) are assigned to element occurrences in a pre-order walk of the whole view in **source order**, continuing the numbering across branches and loop bodies; this makes the numbering identical for the Compact and Pro spellings (§3.5). An element inside a `for` body therefore has a fixed `σ` and a per-iteration key; the runtime's instance identity is the path of `(σ, key)` frames from the root (§4.6).

#### 9.3.4 Root

If the view's entries (ignoring `let`s) consist of exactly one element and there are no `let` entries after it, that element's lowering is the function's tail expression. If one or more `let` entries follow the sole element, lowering evaluates the element at its source position into a synthetic local, lowers the trailing entries in order, and returns that local as the function tail. Otherwise the function ends with

```nx
let mut __kids: Vec<ui::Node> = Vec::new()
⟦ENTRIES⟧ into __kids
ui::Fragment(__ctx.child(σ_root, ui::Key::none()), __kids)
```

**Root ordinals.** A view whose only element entry is the component root assigns that element `σ_root = 0` (as in the worked lowering in §9.3.8). When the view requires an implicit root `Fragment`, the Fragment's context frame also uses `σ_root = 0`; the synthetic Fragment does not consume an element-occurrence ordinal, so the first element in `__kids` has ordinal 0 in the Fragment context at depth 1. Subsequent element occurrences continue the pre-order, source-order sequence of §9.3.3. The full nested context path distinguishes equal numeric ordinals at different depths (e.g. the root/child path `(0, 0)`).

#### 9.3.5 Handlers and optionals (rules H and O)

`⟦e⟧ₕₒ` for a property of declared type `D`:

| `D` | argument `e` | result |
|---|---|---|
| `Handler<E>` | closure / fn of type `|E| -> ()` | `ui::Handler::new(e)` (escaping, repeatable callable-accepting argument) |
| `Handler<E>` | closure / fn of type `|E| -> Future<()>` | `ui::Handler::new_async(e)` (escaping, repeatable; each invocation's future is spawned on the instance scope, §7.4) |
| `Handler<E>` | value of type `Handler<E>` | `e` |
| `Option<Handler<E>>` | closure | `Some(ui::Handler::new(e))` / `Some(ui::Handler::new_async(e))` |
| `Option<T>` | omitted | `None` |
| `Option<T>` | `e: Option<T>` | `e` |
| `Option<T>` | `e: T` | `Some(e)` |
| anything else | `e` | `e` (ordinary check against `D`) |

#### 9.3.6 State handles

`State<T>` methods are ordinary builtin methods on a builtin generic struct; no desugaring beyond §9.5 for `with`/`update`. The runtime representation (instance id + slot ordinal, or a pointer to a per-instance cell) is 9B's.

#### 9.3.7 Children parameter

No desugaring: `children` is a real `take` parameter of type `Vec<ui::Node>`. `{ children }` is an ordinary embed (`for __n in children { __kids.push(__n) }`), which consumes it — hence E0401 on a second use.

#### 9.3.8 Worked lowering of §3.4 Pair 1

Both spellings of `Counter` lower to (HIR shown as source for readability):

```nx
pub fn Counter(__ctx: ui::Context, label: borrow str, start: borrow I32) -> ui::Node {
    let count: ui::State<I32> = ui::__state_slot::<I32>(__ctx, 0, | | start)
    {
        let __c0: ui::Context = __ctx.child(0, ui::Key::none())
        let __t0: Option<F32> = Some(8.0)
        let mut __kids: Vec<ui::Node> = Vec::new()
        __kids.push({ let __c1 = __c0.child(1, ui::Key::none()); Text::<str>(__c1, label, None) })
        __kids.push({ let __c2 = __c0.child(2, ui::Key::none()); let __t = count.get(); Text::<I32>(__c2, borrow __t, None) })
        __kids.push({ let __c3 = __c0.child(3, ui::Key::none());
                      let __h = ui::Handler::new(move |__e: ui::ClickEvent| count.set(count.get() + 1));
                      Button(__c3, "+", __h, None, None) })
        if count.get() != start {
            __kids.push({ let __c4 = __c0.child(4, ui::Key::none());
                          let __h = ui::Handler::new(move |__e: ui::ClickEvent| count.set(start));
                          Button(__c4, "reset", __h, None, None) })
        }
        Row(__c0, __t0, None, None, __kids)
    }
}
```

(`start` is a `Copy` value received by view; the `move` closure copies it, as Core does for `Copy` captures.) The canonical dumps of the Compact and Pro inputs are identical because every name, ordinal and temporary is derived from declaration/source order, not from surface tokens.

#### 9.3.9 Application entry (Provisional — 9B/9G)

Something must create the root `ui::Context` and call the root component. The intended shape is a builtin `ui::run(App)` in a Core `fn main`, where the argument position is a *component-item* callable-accepting parameter (class `root`) requiring a component with no required properties; it lowers to a closure `|__ctx| App(__ctx)` handed to the runtime. The host loop (Android `Choreographer`, headless preview) is 9G/Phase 10. This is Provisional because the host contract does not exist yet; it introduces no syntax.

### 9.4 AST additions (Decided)

All new nodes carry `id: NodeId` and `span: Span`, contain no `DefId`s (AST invariant, AST_SPEC), and participate in the existing recovery rules (`recovered = true` trees refuse emission).

```text
ItemKind::Component(Component)

Component       { attributes, visibility, name: Ident, generics: Generics,
                  props: Vec<Param>,                 // Param.mode ∈ {Borrow, Take}; Param.pattern MUST be a plain binding (E1013)
                  where_clause, body: ComponentBody }
ComponentBody   { members: Vec<ComponentMember>, view: ViewBlock }
ComponentMember = State { name: Ident, ty: Option<Type>, init: Expr }
                | Let(LetStmt)                        // the Core let statement node, reused
                | Hook { kind: HookKind, body: Block }
HookKind        = Mount | Update | Unmount
ViewBlock       { entries: Vec<ViewEntry> }
ViewEntry       = Let(LetStmt) | Node(ViewNode)
ViewNode        = Element { path: Path, args: Vec<PropArg>, children: Option<ViewBlock> }
                | If { cond: Expr, then_block: ViewBlock, else_branch: Option<ViewElse> }
                | For { pattern: Pattern, iter: Expr, key: Option<Expr>, body: ViewBlock }
                | Match { scrutinee: Expr, arms: Vec<ViewArm> }
                | Embed(Expr)
ViewElse        = Block(ViewBlock) | ElseIf(Box<ViewNode /* If */>)
ViewArm         { pattern: Pattern, guard: Option<Expr>, body: ViewArmBody }
ViewArmBody     = Block(ViewBlock) | Node(Box<ViewNode>)
PropArg         { name: Ident, value: Option<Expr> }  // None = Compact shorthand, expanded by the surface normaliser to Path(name)
```

The `Expr`, `Type`, `Pattern`, `Block`, `LetStmt`, `Param`, `Generics` and `Path` nodes are the existing Core nodes; no `ExprKind` is added (a view form is not an expression — §5.5). `nexa-format` prints `Component` per §3.5.

### 9.5 Callable-accepting builtin parameters (Decided — resolves OQ-UI-15; generalisation is a Core roadmap item)

Core-2027 lets a closure be *called* through its own type and lets only **non-capturing** closures coerce to `fn` pointers (TYPE_SYSTEM §7). UI-2027 needs, in a closed list of library entry points, to pass **capturing** closures to a callee. Rather than add `Fn` traits (a Core change, ADR-0004 v2), UI-2027 introduces a **builtin-only parameter class** in `nexa-sema::builtins`: a parameter declared `Callable { class, params, ret }` is checked by typing the argument with expected type `Ty::Closure(_, params, ret)` (the path `check_closure` already takes when an expected closure type is present) and then applying the class rule:

| Class | Capture rule | Repeatability | Used by |
|---|---|---|---|
| `once` | any capture mode, including `move` of non-`Copy` values | called at most once by the builtin, synchronously | `ui::__state_slot` initialiser thunk |
| `sync` | borrowed/copied captures allowed; `move` optional | may be called any number of times, synchronously, before the builtin returns | `State::with`, `State::update` |
| `escaping` | MUST be `move` if it captures anything non-`Copy`; capturing a view is E0412 (existing rule); a capture *consumed* in the body is E1017 — all three for `Handler::new`/`Handler::new_async`; `ui::__hook_*` takes only the move requirement (hooks are exempt from the view-capture and repeatability checks, §2.8 / V-13) | stored and called later, any number of times, on the UI thread | `Handler::new`, `Handler::new_async` (closure returning `Future<()>`, §7.4), `ui::__hook_*`, `Timer::every_ms` (9B) |
| `root` | a component item path with no required properties | called by the runtime | `ui::run` (Provisional) |

User-defined functions **cannot** declare callable parameters in UI-2027. Lowering passes the closure value unchanged (`HirExprKind::Closure` with its captures, as today); the callee is a builtin whose runtime implementation calls it through `HirCallKind::Indirect` (sync/once) or stores it erased (escaping). How Backend 0 represents an erased escaping closure remains OQ-UI-16.

**Decision (resolves OQ-UI-15).** For MVP 4 the exception is **builtin-only and closed**: exactly the entry points in the table above (`ui::__state_slot`, `State::with`, `State::update`, `Handler::new`, `ui::__hook_mount/update/unmount`, `ui::Timer::every_ms`, `ui::run`) accept capturing closures; 9B may add further `ui` entry points to this list only by amending this table. No user-visible syntax or trait is introduced. **Generalising closure-passing to user-defined functions is recorded as a Core roadmap item — it is deferred, not dropped:** 9A.1.4 adds to `docs/specification/ROADMAP.md` the line *"Callable parameters for user-defined functions (`Fn`-like bounds or a `callable` parameter marker): post-MVP 4, ADR required under ADR-0004 v2; until then capturing closures cross a function boundary only through the `ui` builtins and `Handler<E>`"*, and OQ-UI-8 (render-props) is explicitly downstream of that item.

**Verification against the Master Prompt.** *Closures (Part II §19)* are preserved as a language feature: closures are defined, capture by borrow/mut/move, are called through their own type, coerce to `fn` pointers when non-capturing, and — new with UI-2027 — may be handed, capturing, to the `ui` builtins; the only thing deferred is passing a *capturing* closure to a *user-defined* function, which Core v0.1 never permitted (TYPE_SYSTEM §7), so no existing program regresses. *Compact/Pro equivalence (Part I §5)*: the class is a rule on builtin signatures in `nexa-sema`, applied identically to both surfaces (Pro only adds explicit closure parameter types, which the expected `Ty::Closure` already determines); the lowering is the same closure value in both. *Reactive state and component model (§25)*: `State::update(|n| …)` with captures — the "explicit mutation closures" of UI_ARCHITECTURE — is exactly what the `sync` class enables, so the reactive model needs no weaker substitute. *MVP 5*: a closure given to a non-builtin function keeps producing the existing Core diagnostic (E0201 against the `fn` type) — no new code, no message churn.

### 9.6 Semantic checks (Decided)

`nexa-sema` performs the following on UI constructs, in the stated passes. Codes E1010–E1018 and W1001–W1002 are the **allocated** UI diagnostic codes (OQ-UI-10, resolved — §11.3); the registry entries in `diag_codes.rs` and `ERROR_SEMANTICS.md` are added by 9A.1.1 with exactly these numbers. All other codes are existing Core codes reused unchanged.

**Declaration pass (symbols/resolve).** A `Component` item declares a function symbol with return type `ui::Node`, the hidden context parameter, and a `ComponentInfo { prop_names, prop_modes, children_index, slots: Vec<(name, ty)>, hooks }` entry. Checks: duplicate item name E0102; property pattern not a plain binding or mode `mut` → **E1013**; a property named `children` with any type/mode other than `take Vec<ui::Node>` → **E1013**; duplicate hook kind → **E1016**; missing or duplicated `view` → E0002 (parser); `state` outside member level → E0002 (parser).

**Type pass (`check`).**

| Construct | Check | Code |
|---|---|---|
| `state n: T = e` | `e` against `T` (or infer `T` from `e`, Compact); `T` MUST NOT be a reference/view type | E0201 / E0202 / **E1018** |
| derived `let` | Core `let` rules | Core |
| hook body | checked as a `move` closure body with expected type `()`; a direct `.await` → E0601 (use `ui::spawn`) | E0201 / E0601 |
| `ui::spawn(f)` | `f: Future<()>`; legal in handler closures, member closures and hooks; in a render expression → **E1016**; outside any component → E0602 | E0201 / **E1016** / E0602 |
| element head | resolves to a component symbol | E0101 / **E1014** |
| element args | unknown name **E1011**; duplicate **E1012**; missing required **E1010**; each value checked against the declared type after rules H/O; generic inference per call rules | E0201 / E0202 / E0210 |
| element children block | component must declare `children` (otherwise the block is an unknown property) | **E1011** |
| element call to a user component: a `borrow` property receiving a non-storable value or a non-literal `str` (§4.2) | **E0412** (view escapes into child storage). Enforced today by the generated-C backend at the element call; the sema element-site check is the target location and is a follow-up (sema is frozen for 9B.6a-spec) | E0412 |
| `if` condition | `Bool` | E0201 |
| `match` | Core pattern/exhaustiveness rules | E0220 etc. |
| `for` iterable | Core `for` rules (`IntoIterator`) | Core |
| `for` key | `From<K> for ui::Key` satisfied | E0210 (message names `ui::Key`) |
| `break`/`continue` in view `for` | rejected | **E1016** |
| duplicate lifecycle hook | rejected | **E1016** |
| embed `{ e }` | `e: ui::Node` or `Vec<ui::Node>` | E0201 |
| component used as call target or value | rejected | **E1015** |
| handler closure | signature `|E| -> ()` or `|E| -> Future<()>` (§7.4); consumes a capture → **E1017**; captures a view → E0412 | E0201 / E0412 / **E1017** |
| `?` in a view or render expression | no `Result`/`Option` return context | E0201 |
| `component` item in a profile that does not provide the `ui` module | parsed and checked normally; **emission** of the package reports the ordinary unavailable-API diagnostic at the first linked component (§1.5) | E0801 |

**Ownership/CFG pass.** Operates on the desugared shape: element arguments are evaluated in written order (moves of `take` arguments happen there), children blocks are nested blocks, `for` is a Core loop whose body cannot `break`, handler and hook closures are `move` closures, the state initialiser is a once-closure. Diagnostics: E0401 (e.g. `{ children }` twice, `take` prop moved twice), E0402, E0410/E0411/E0412 (views escaping into handlers or state; hook bodies are exempt from the handler view-capture check — §2.8), E0403 (assignment to a `state` binding or to a property).

**Lints.** **W1001** unkeyed `for` directly instantiating a stateful component; **W1002** (optional) direct `set`/`update`/`replace` call in a render expression; W0201 (existing) ignored `Result` inside handlers.

### 9.7 Compact/Pro convergence (Decided)

- One parser, surface-parameterised, as for Core (FRONTEND_DESIGN). The Compact-only relaxations (inferred state type, property shorthand, implicit closure parameter types in handler position, `= node` short form, newline separators) are resolved during parsing/normalisation into the same AST shapes (`PropArg.value = Some(Path(name))`, inferred types left `None` for sema to fill, as Compact `let` does today).
- Everything after the AST is surface-blind. The equivalence test for UI (`tests/ui_equivalence/*`, 9A) parses each §10 pair under both surfaces, runs `analyze_full` + `lower_to_hir`, and asserts byte-identical `dump_fn_canonical` output, reusing the harness that already enforces COMPACT_PRO_EQUIVALENCE for Core.
- `nexa fmt --surface` conversions are those of §3.5 and are lossless in both directions for every construct in this document.

### 9.8 Preview and error-tolerance interaction (Informative)

Because UI constructs reach HIR as ordinary functions, the Phase 10 bounded MIR interpreter and `Error`-node tolerance (PREVIEW_ARCHITECTURE) need no UI-specific IR. A component with a type error in one property renders, under the preview's partial-build rules, with that element replaced by the preview's error placeholder — a property of the **preview**, not of this language. Nothing in UI-2027 relaxes "recovered trees refuse emission" for real builds.

### 9.9 What remains OPEN in this section

| Item | Question (details in §12) |
|---|---|
| OQ-UI-5 | Should the hidden `ui::Context` be nameable (e.g. `ctx` as an implicit binding) so that handlers can spawn scoped tasks? |
| OQ-UI-16 | How does Backend 0 (C11) represent an erased, escaping closure for `Handler<E>` — boxed environment + generated thunk, or a monomorphized adapter per closure type stored behind a runtime vtable? |
| OQ-UI-9 | Should a `view { … }` *expression* exist so helper functions and `with` closures can build nodes without being components? |

---

## 10. Valid examples

Thirteen components; every one has a name, properties, child elements, at least one `state` slot, at least one event handler, and at least one conditional or list. All are intended to parse under the grammar of §2/§3 and to type-check under §4–§9 once Phase 9A exists; none has been compiled (nothing here is implemented). Shared declarations: `fn log(msg: borrow str) -> () { let ignored = std::console::write(msg) }` and the `ui` module of §4.7. Phase 9A SHOULD turn this section into fixture files under `examples/ui/` and the pairs of §10.3 into equivalence tests.

### 10.1 Compact

**V-01 `Toggle` — children property, state, handler, conditional**

```nx
use ui::{State, ClickEvent};

pub component Toggle(label: borrow str, take children: Vec<ui::Node>) {
    state open: Bool = false

    view {
        Column(gap: 4.0) {
            Button(label: label, on_click: move |_| open.set(!open.get()))
            if open.get() {
                { children }
            }
        }
    }
}
```

**V-02 `Notes` — keyed list, two-way binding, empty state, helper function**

```nx
use ui::{State, SubmitEvent, ClickEvent};

#[derive(Clone)]
struct Note { id: I64, text: String }

fn remove_note(mut notes: Vec<Note>, id: I64) -> () {
    let mut i: Usize = 0
    while i < notes.len() {
        let hit = match notes.get(i) { Some(n) => n.id == id, None => false }
        if hit { let gone = notes.remove(i) } else { i += 1 }
    }
}

pub component Notes(take initial: Vec<Note>) {
    state notes: Vec<Note> = initial
    state draft: String = String::new()
    state next_id: I64 = 1

    let count = notes.with(|n| n.len())

    view {
        Column(gap: 8.0) {
            TextField(value: draft, placeholder: "New note", on_submit: move |_| {
                let text = draft.get_clone()
                if !text.is_empty() {
                    let id = next_id.get()
                    notes.update(|n| n.push(Note { id, text: text.clone() }))
                    next_id.set(id + 1)
                    draft.set(String::new())
                }
            })
            if count == 0 {
                Text(text: "No notes yet")
            } else {
                for note in notes.get_clone().iter() key note.id {
                    let id = note.id
                    Row(gap: 4.0) {
                        Text(text: note.text)
                        Button(label: "x", on_click: move |_| notes.update(|n| remove_note(n, id)))
                    }
                }
            }
        }
    }
}
```

**V-03 `TodoList` — derived list, `match` with literal pattern, loop with `iter_mut` update**

```nx
use ui::{State, ClickEvent};

#[derive(Clone, Eq)]
enum Filter { All, Open, Done }

#[derive(Clone)]
struct Todo { id: I64, title: String, done: Bool }

pub component TodoList(take todos: Vec<Todo>) {
    state items: Vec<Todo> = todos
    state filter: Filter = Filter::All

    let f = filter.get_clone()
    let visible = items.with(|all| {
        let mut out: Vec<Todo> = Vec::new()
        for t in all.iter() {
            let keep = match f { Filter::All => true, Filter::Open => !t.done, Filter::Done => t.done }
            if keep { out.push(t.clone()) }
        }
        out
    })

    view {
        Column(gap: 8.0) {
            Row(gap: 4.0) {
                Button(label: "All",  on_click: move |_| filter.set(Filter::All))
                Button(label: "Open", on_click: move |_| filter.set(Filter::Open))
                Button(label: "Done", on_click: move |_| filter.set(Filter::Done))
            }
            match visible.len() {
                0 => Text(text: "Nothing to show"),
                n => {
                    Text(text: n)
                    for todo in visible.iter() key todo.id {
                        let id = todo.id
                        Row(gap: 4.0) {
                            Text(text: todo.title)
                            if todo.done { Text(text: "done") } else { Text(text: "open") }
                            Button(label: "toggle", on_click: move |_| items.update(|all| {
                                for t in all.iter_mut() { if t.id == id { t.done = !t.done } }
                            }))
                        }
                    }
                },
            }
        }
    }
}
```

**V-04 `Chooser<T>` — generic component with bounds, two-way `State<Option<T>>` property**

```nx
use ui::{State, ClickEvent};

pub component Chooser<T: Clone + Display>(options: borrow Vec<T>, selected: State<Option<T>>) {
    state open: Bool = false
    let current = selected.get_clone()

    view {
        Column(gap: 4.0) {
            Row(gap: 4.0) {
                match current {
                    Some(v) => Text(text: v),
                    None => Text(text: "none"),
                }
                Button(label: "change", on_click: move |_| open.set(!open.get()))
            }
            if open.get() {
                for opt in options.iter() {
                    let choice = opt.clone()
                    Row(gap: 4.0) {
                        Text(text: choice)
                        Button(label: "pick", on_click: move |_| {
                            selected.set(Some(choice.clone()))
                            open.set(false)
                        })
                    }
                }
            }
        }
    }
}
```

**V-05 `Accordion` — string keys, derived per-item flag, conditional inside a loop**

```nx
use ui::{State, ClickEvent};

#[derive(Clone)]
struct Section { title: String, body: String }

pub component Accordion(heading: borrow str, take sections: Vec<Section>) {
    state items: Vec<Section> = sections
    state open: Option<String> = None

    view {
        Column(gap: 2.0) {
            Text(text: heading, role: ui::TextRole::Heading)
            for section in items.get_clone().iter() key section.title.as_str() {
                let title = section.title.clone()
                let is_open = open.with(|o| match o { Some(t) => t.as_str() == title.as_str(), None => false })
                Column(gap: 0.0) {
                    Button(label: section.title.as_str(), on_click: move |_| {
                        if is_open { open.set(None) } else { open.set(Some(title.clone())) }
                    })
                    if is_open { Text(text: section.body) }
                }
            }
        }
    }
}
```

**V-06 `Modal` — `Handler<()>` callback property, children, two-step confirmation**

```nx
use ui::{State, Handler, ClickEvent};

pub component Modal(title: borrow str, take on_close: Handler<()>, take children: Vec<ui::Node>) {
    state confirming = false

    view {
        Stack(padding: 16.0) {
            Column(gap: 8.0) {
                Text(text: title, role: ui::TextRole::Heading)
                { children }
                if confirming.get() {
                    Row(gap: 4.0) {
                        Button(label: "Close anyway", on_click: move |_| on_close.call(()))
                        Button(label: "Stay", on_click: move |_| confirming.set(false))
                    }
                } else {
                    Button(label: "Close", on_click: move |_| confirming.set(true))
                }
            }
        }
    }
}
```

### 10.2 Pro

**V-07 `Toggle` — the Pro spelling of V-01**

```nx
use ui::{State, ClickEvent};

pub component Toggle(borrow label: str, take children: Vec<ui::Node>) {
    state open: Bool = false;

    view {
        Column(gap: 4.0) {
            Button(label: label, on_click: move |e: ClickEvent| open.set(!open.get()));
            if open.get() {
                { children };
            };
        };
    }
}
```

**V-08 `Status` — enum state, `match` arms with blocks, all three hooks**

```nx
use ui::{State, ClickEvent};

#[derive(Clone)]
enum Load { Idle, Busy, Done(String), Failed(String) }

pub component Status(borrow label: str) {
    state load: Load = Load::Idle;
    let title: String = String::from(label);

    on mount { load.set(Load::Busy); }
    on update { if load.get_clone().is_busy() { log("still loading"); } }
    on unmount { log("status unmounted"); }

    view {
        Column(gap: 6.0) {
            Text(text: title);
            match load.get_clone() {
                Load::Idle => Text(text: "idle"),
                Load::Busy => Text(text: "loading"),
                Load::Done(body) => Text(text: body),
                Load::Failed(reason) => {
                    Text(text: reason);
                    Button(label: "retry", on_click: move |e: ClickEvent| load.set(Load::Busy));
                },
            };
        };
    }
}

impl Load {
    pub fn is_busy(borrow self) -> Bool { match self { Load::Busy => true, _ => false } }
}
```

**V-09 `LoginForm` — two two-way bindings, derived `can_submit`, optional error, callback with a struct payload**

```nx
use ui::{State, Handler, ClickEvent};

#[derive(Clone)]
struct Credentials { user: String, password: String }

pub component LoginForm(borrow title: str, take on_login: Handler<Credentials>) {
    state user: String = String::new();
    state password: String = String::new();
    state error: Option<String> = None;
    let can_submit: Bool = user.with(|u: borrow String| !u.is_empty()) && password.with(|p: borrow String| p.len_bytes() >= 8);

    view {
        Column(gap: 6.0) {
            Text(text: title, role: ui::TextRole::Heading);
            TextField(value: user, placeholder: "user");
            TextField(value: password, placeholder: "password");
            match error.get_clone() {
                Some(msg) => Text(text: msg, role: ui::TextRole::Caption),
                None => {},
            };
            Button(label: "Sign in", enabled: can_submit, on_click: move |e: ClickEvent| {
                if can_submit {
                    error.set(None);
                    on_login.call(Credentials { user: user.get_clone(), password: password.get_clone() });
                } else {
                    error.set(Some(String::from("user required and password of at least 8 bytes")));
                }
            });
        };
    }
}
```

**V-10 `Gallery` — `Scroll`, `Image`, keyed loop over strings, `match` arm that is an element with children**

```nx
use ui::{State, ClickEvent};

pub component Gallery(borrow caption: str, take images: Vec<String>) {
    state shots: Vec<String> = images;
    state favourite: Option<String> = None;

    view {
        Column(gap: 8.0) {
            Text(text: caption, role: ui::TextRole::Heading);
            match favourite.get_clone() {
                Some(path) => Row(gap: 4.0) { Text(text: "Favourite:"); Image(source: path.as_str(), a11y_label: path.as_str()); },
                None => Text(text: "No favourite yet"),
            };
            Scroll(axis: ui::Axis::Horizontal) {
                for path in shots.get_clone().iter() key path.as_str() {
                    let chosen: String = path.clone();
                    Column(gap: 2.0) {
                        Image(source: path.as_str(), a11y_label: path.as_str());
                        Button(label: "favourite", on_click: move |e: ClickEvent| favourite.set(Some(chosen.clone())));
                    };
                };
            };
        };
    }
}
```

### 10.3 Side-by-side pairs (byte-identical canonical HIR required, §3.5)

**V-11 `Counter`**

Compact:
```nx
use ui::{State, ClickEvent};

pub component Counter(label: borrow str, start: I32) {
    state count = start
    view {
        Row(gap: 8.0) {
            Text(text: label)
            Text(text: count.get())
            Button(label: "+", on_click: move |_| count.set(count.get() + 1))
            if count.get() != start { Button(label: "reset", on_click: move |_| count.set(start)) }
        }
    }
}
```

Pro:
```nx
use ui::{State, ClickEvent};

pub component Counter(borrow label: str, borrow start: I32) {
    state count: I32 = start;
    view {
        Row(gap: 8.0) {
            Text(text: label);
            Text(text: count.get());
            Button(label: "+", on_click: move |e: ClickEvent| count.set(count.get() + 1));
            if count.get() != start { Button(label: "reset", on_click: move |e: ClickEvent| count.set(start)); };
        };
    }
}
```

**V-12 `Card`**

Compact:
```nx
use ui::{State, ClickEvent};

pub component Card(title: borrow str, take children: Vec<ui::Node>) {
    state expanded = true
    let title_len = title.len_bytes()
    view {
        Column(gap: 4.0, padding: 12.0) {
            Row { Text(text: title); Button(label: "toggle", on_click: move |_| expanded.set(!expanded.get())) }
            if expanded.get() { { children } } else { Text(text: title_len) }
        }
    }
}
```

Pro:
```nx
use ui::{State, ClickEvent};

pub component Card(borrow title: str, take children: Vec<ui::Node>) {
    state expanded: Bool = true;
    let title_len: Usize = title.len_bytes();
    view {
        Column(gap: 4.0, padding: 12.0) {
            Row { Text(text: title); Button(label: "toggle", on_click: move |e: ClickEvent| expanded.set(!expanded.get())); };
            if expanded.get() { { children }; } else { Text(text: title_len); };
        };
    }
}
```

**V-13 `Pager` — root that is a conditional (implicit `Fragment`), `on update`, cloned handler**

Compact:
```nx
use ui::{State, Handler, ClickEvent};

pub component Pager(page_count: I32, take on_page: Handler<I32>) {
    state page = 0
    let notify = on_page.clone()
    on update { if page_count > 0 && page.get() >= page_count { page.set(0) } }
    view {
        if page_count == 0 {
            Text(text: "No pages")
        } else {
            Row(gap: 4.0) {
                Button(label: "prev", enabled: page.get() > 0, on_click: move |_| { page.set(page.get() - 1); on_page.call(page.get()) })
                Text(text: page.get() + 1)
                Button(label: "next", enabled: page.get() + 1 < page_count, on_click: move |_| { page.set(page.get() + 1); notify.call(page.get()) })
            }
        }
    }
}
```

Pro:
```nx
use ui::{State, Handler, ClickEvent};

pub component Pager(borrow page_count: I32, take on_page: Handler<I32>) {
    state page: I32 = 0;
    let notify: Handler<I32> = on_page.clone();
    on update { if page_count > 0 && page.get() >= page_count { page.set(0); } }
    view {
        if page_count == 0 {
            Text(text: "No pages");
        } else {
            Row(gap: 4.0) {
                Button(label: "prev", enabled: page.get() > 0, on_click: move |e: ClickEvent| { page.set(page.get() - 1); on_page.call(page.get()); });
                Text(text: page.get() + 1);
                Button(label: "next", enabled: page.get() + 1 < page_count, on_click: move |e: ClickEvent| { page.set(page.get() + 1); notify.call(page.get()); });
            };
        };
    }
}
```

**V-13 empty collection (normative, 9B.6a-spec).** With `page_count == 0` the view renders `No pages`, and the update hook performs no write because its guard `page_count > 0` is false. `page` keeps its last value and is clamped by the first update in which `page_count > 0`. The guard in both forms was corrected from `page.get() >= page_count` (see §8.5). The corrected samples are the verbatim fixtures used by the 9B.6a tests.

### 10.4 Coverage matrix

| Example | Surface | Props | Children | State | Handler | Conditional / list | Also exercises |
|---|---|---|---|---|---|---|---|
| V-01 Toggle | Compact | borrow str, children | prop + elements | 1 | inline | `if` | `{ children }` |
| V-02 Notes | Compact | take Vec | elements | 3 | 2 inline | `if`/`else` + keyed `for` | two-way, helper fn, `update` with capture |
| V-03 TodoList | Compact | take Vec | elements | 2 | 4 inline | `match` + keyed `for` + `if` | derived list, `iter_mut` |
| V-04 Chooser | Compact | borrow Vec\<T\>, State\<Option\<T\>\> | elements | 1 | 2 inline | `match` + `if` + unkeyed `for` | generics with bounds |
| V-05 Accordion | Compact | borrow str, take Vec | elements | 2 | inline | keyed `for` + `if` | string keys, per-item derived |
| V-06 Modal | Compact | borrow str, take Handler\<()\>, children | prop + elements | 1 | 3 inline | `if`/`else` | callback property |
| V-07 Toggle | Pro | as V-01 | prop + elements | 1 | inline | `if` | Pro terminators |
| V-08 Status | Pro | borrow str | elements | 1 | inline | `match` | all hooks, `impl` method |
| V-09 LoginForm | Pro | borrow str, take Handler | elements | 3 | inline | `match` | derived Bool, two two-way bindings |
| V-10 Gallery | Pro | borrow str, take Vec | elements | 2 | inline | `match` + keyed `for` | `Scroll`, `Image`, element arm |
| V-11 Counter | both | borrow str, I32 | elements | 1 | 2 inline | `if` | equivalence |
| V-12 Card | both | borrow str, children | prop + elements | 1 | inline | `if`/`else` | shorthand `Row { … }`, derived |
| V-13 Pager | both | I32, take Handler | elements | 1 | 2 inline | `if`/`else` root | implicit Fragment, `on update`, `Handler::clone` |

---

## 11. Invalid examples

Expected diagnostics use existing Core codes where the Core rule applies unchanged and the allocated UI codes (E1010–E1018, W1001–W1002 — §11.3) otherwise. Format follows `examples/language/invalid_examples.md`. Each example is the smallest component that triggers the diagnostic; omitted `use` lines are `use ui::{State, ClickEvent}`.

### 11.1 Mandated categories

| ID | Category | Source | Expected |
|---|---|---|---|
| X-01 | missing required property | `component A() { state n = 0; view { Button(label: "go") } }` | **E1010** missing required property `on_click` of `Button` (declared `Handler<ClickEvent>`, not `Option`) |
| X-02 | property type mismatch | `component A() { state n = 0; view { Text(text: 1, role: 3.5) } }` | **E0201** expected `Option<ui::TextRole>` (after rule O: tried `ui::TextRole`), found `F64` |
| X-03 | property type mismatch (handler shape) | `component A() { state n = 0; view { Button(label: "go", on_click: move |x: I32| n.set(x)) } }` | **E0201** expected handler `|ui::ClickEvent| -> ()`, found closure `|I32| -> ()` (rule H requires the event parameter type) |
| X-04 | invalid state update (assignment) | `component A() { state n = 0; view { Button(label: "go", on_click: move |_| n = 5) } }` | **E0403** cannot assign to immutable binding `n` of type `ui::State<I32>` (hint: use `n.set(5)`) |
| X-05 | invalid state update (type) | `component A() { state n: I32 = 0; view { Button(label: "go", on_click: move |_| n.set("five")) } }` | **E0201** expected `I32`, found `str` in argument to `State::set` |
| X-06 | invalid state update (placement) | `component A(flag: Bool) { view { if flag { state n = 0 } } }` | **E0002** `state` declarations are permitted only at component member level, before `view` |
| X-07 | invalid event handler (non-move capture of a view) | `component A(label: borrow str) { state n = 0; view { Button(label: label, on_click: |_| log(label)) } }` | **E0412** closure captures borrowed value `label` but escapes into `Handler::new`; capture must be owned (`move`) and `label` is a view |
| X-08 | invalid event handler (move out of borrowed property) | `component A(on_done: Handler<I32>) { state n = 0; view { Button(label: "go", on_click: move |_| on_done.call(n.get())) } }` | **E0410** cannot move `on_done` out of a `borrow` parameter (declare `take on_done` or clone it) |
| X-09 | invalid event handler (consumes capture) | `component A(take sink: Sender<String>) { state n = 0; view { Button(label: "go", on_click: move |_| { let s = String::new(); let r = sink.send_sync(s) }) } }` — assume `send_sync(take self, take msg)` | **E1017** event handler consumes its capture `sink`; handlers must be callable repeatedly |
| X-10 | invalid event handler (`.await` in a synchronous body) | `component A() { state n = 0; view { Button(label: "go", on_click: move |_| { fetch().await }) } }` | **E0601** `.await` outside an async context — the closure body is synchronous; write `move |_| async move { fetch().await }` to make it an async handler (§7.4) |
| X-11 | malformed children (children given to a leaf) | `component A() { state n = 0; view { Text(text: "hi") { Text(text: "nested") } } }` | **E1011** `Text` does not accept children (no `children` property) |
| X-12 | malformed children (wrong declaration) | `component A(children: Vec<ui::Node>) { state n = 0; view { Column { { children } } } }` | **E1013** property `children` must be declared `take children: Vec<ui::Node>` (found mode `borrow`) |
| X-13 | malformed children (spliced twice) | `component A(take children: Vec<ui::Node>) { state n = 0; view { Column { { children } { children } } } }` | **E0401** use of moved value `children` (second splice) |
| X-14 | malformed children (wrong embed type) | `component A() { state n = 0; view { Column { { n.get() } } } }` | **E0201** expected `ui::Node` or `Vec<ui::Node>` in embedded expression, found `I32` |

### 11.2 Additional invalid cases

| ID | Category | Source | Expected |
|---|---|---|---|
| X-15 | unknown property | `component A() { state n = 0; view { Button(label: "go", on_click: move |_| {}, colour: 1) } }` | **E1011** unknown property `colour` on `Button` |
| X-16 | duplicate property | `component A() { state n = 0; view { Text(text: "a", text: "b") } }` | **E1012** property `text` given twice |
| X-17 | `mut` property mode | `component A(mut n: I32) { view { Text(text: n) } }` | **E1013** component properties may be `borrow` or `take`, not `mut` (renders must not mutate caller state) |
| X-18 | element head is not a component | `fn helper() -> I32 = 1` + `component A() { state n = 0; view { helper() } }` | **E1014** expected a component, found function `helper` |
| X-19 | component called as a function | `component A() { state n = 0; view { Text(text: n.get()) } }` + `fn main() -> () { let x = A() }` | **E1015** components are instantiated in view blocks, not called |
| X-20 | `break` inside a view loop | `component A(take xs: Vec<I32>) { state n = 0; view { Column { for x in xs.iter() { if *x > 3 { break } Text(text: x) } } } }` | **E1016** `break`/`continue` are not allowed inside a view `for` |
| X-21 | duplicate hook / missing view | `component A() { state n = 0; on mount {} on mount {} view { Text(text: n.get()) } }` and `component B() { state n = 0 }` | **E1016** duplicate `on mount`; **E0002** component body must end with exactly one `view` |
| X-22 | view type stored in state | `component A(label: borrow str) { state cached: borrow str = label; view { Text(text: cached.get()) } }` | **E1018** state type must be an owned type; `borrow str` is a view (hint: `String::from(label)`) |
| X-23 | `?` in view | `component A() { state n = 0; view { Text(text: parse_i32("1")?) } }` | **E0201** `?` requires an enclosing `Result`/`Option` context; a component renders `ui::Node` |
| X-24 | bad key type | `struct Id { raw: I64 }` + `component A(take xs: Vec<Id>) { state n = 0; view { Column { for x in xs.iter() key x { Text(text: x.raw) } } } }` | **E0210** trait `From<borrow Id>` is not implemented for `ui::Key` |
| X-25 | shorthand in Pro | Pro: `component A(borrow label: str) { state n: I32 = 0; view { Text(text: label, role) } }` | **E0002** Pro property arguments require `name: expr` |
| X-26 | unkeyed stateful list (warning) | `component A(take xs: Vec<I32>) { state n = 0; view { Column { for x in xs.iter() { Counter(label: "n", start: *x) } } } }` | **W1001** unkeyed `for` instantiates stateful component `Counter`; state follows the index |
| X-28 | spawning in a render | `component A(id: I64) { state n = 0; let started = ui::spawn(load(id)); view { Text(text: n.get()) } }` | **E1016** `ui::spawn` is not allowed in a render expression; start tasks from a hook or handler (§7.4.1) |
| X-29 | `!Send` handle captured into a worker task | `… on_click: move |_| async move { let r = spawn_blocking(move \| \| n.set(compute())).await }` | **E0603** `State<I32>` is `!Send` and cannot be moved into a worker task; compute on the worker, then write state in the UI task (§7.4.3) |
| X-27 | emission in a profile without `ui` | manifest `profile = "core"` + any component, then `nexa build` | parses and type-checks cleanly (no UI gate, §1.5); **E0801** at emission: module `ui` is not available in profile `core` (allocator-capable profile required) — the same diagnostic a `TcpStream` use produces in `core` |

### 11.3 UI diagnostic code block (Decided — resolves OQ-UI-10)

**Allocation.** UI diagnostics occupy the **E1000–E1099** family ("UI language"), mirrored by **W1001–W1099** for UI warnings, following the precedent by which the IR phase allocated E0901/E0902 outside the original ERROR_SEMANTICS §3 list and the convention that warning numbers mirror their error family (W0201 ↔ E02xx, W0420 ↔ E04xx). The nine errors below are assigned **E1010–E1018**; **E1019** is reserved for the next UI error; **E1020–E1099** and **W1003–W1099** are reserved for later UI sub-phases and MUST NOT be used for non-UI diagnostics. Codes are never renumbered or reused for an unrelated meaning (ERROR_SEMANTICS §3 stability rule); message wording may improve without a code change. 9A.1.1 registers the family in `compiler/nexa-sema/src/diag_codes.rs` (comment block "UI language family (E1000–E1099)") and adds one sentence to `ERROR_SEMANTICS.md` §3 extending the family list with `E1000–1099 UI language; W1001–1099 UI warnings`.

| Code | Meaning | Replaces (draft 0.1 proposal) |
|---|---|---|
| **E1010** | missing required property at an element site | E1010 |
| **E1011** | unknown property at an element site — includes a children block given to a component that declares no `children` | E1011 / E1020 |
| **E1012** | duplicate property at an element site | E1012 |
| **E1013** | invalid property declaration: mode `mut`, non-binding pattern, or a `children` property that is not `take children: Vec<ui::Node>` | E1013 / E1021 |
| **E1014** | element head does not resolve to a component | E1022 |
| **E1015** | component used outside a view (called as a function or used as a value) | E1023 |
| **E1016** | invalid component member or view construct: duplicate lifecycle hook; `break`/`continue` inside a view `for`; `ui::spawn` or other context-requiring builtin in a render expression | E1031 / E1032 |
| **E1017** | event handler is not repeatable (consumes a capture) | E1035 |
| **E1018** | state slot type must be an owned type (view/reference type given) | E1041 |
| E1019 | *reserved — next UI error* | — |
| E1020–E1099 | *reserved for UI sub-phases 9A–9J* | — |
| **W1001** | unkeyed `for` instantiates a stateful component (state follows the index) | W1001 |
| **W1002** | direct state write (`set`/`update`/`replace`) in a render expression | W1002 |
| W1003–W1099 | *reserved* | — |

**Verification against the Master Prompt (MVP 5 — stable, documented diagnostics):** every UI diagnostic has a fixed code in a dedicated, documented family; codes are stable within the diagnostic schema major version and are never reused; the JSON diagnostic schema v1 (`code`, `severity`, `stage`, spans, notes, fixes) is unchanged, so agent-oriented structured diagnostics and automated repair consume UI diagnostics exactly like Core ones. Syntax-level UI errors continue to use E0001/E0002 (lexical/syntax family) so parser-recovery tooling needs no UI knowledge.

---

## 12. Open questions

Each item: the question, why it cannot be decided here, and what resolves it. Items are numbered as referenced throughout the document. **Status 2026-12-17:** 17 items raised; OQ-UI-7, OQ-UI-10, OQ-UI-11 and OQ-UI-15 are resolved (rows struck through, decision recorded in place); **13 remain OPEN**. None of the remaining items blocks Phase 9A.1 from implementing §2–§5 and §9.3–§9.4 (parser, AST, element checking, desugaring).

| ID | Question | Why it is open | What resolves it |
|---|---|---|---|
| **OQ-UI-1** | Should edition `2027` reserve `component` and `view` as keywords (breaking for identifiers so named), or keep them contextual permanently? | LANGUAGE_SPEC §2.4 makes any keyword addition an ADR-level pre-1.0 change; the contextual approach is sufficient for the grammar but costs a two-token lookahead and allows confusing identifiers. | An ADR (proposed ADR-0020) after 9A measures parser complexity; a corpus check of `component`/`view` as identifiers in existing examples. |
| **OQ-UI-2** | Should properties support default values (`gap: F32 = 0.0`)? | Core has no default arguments (LANGUAGE_SPEC §1 gap 1); allowing them only on components would make element sites differ from calls in a way that Pro cannot spell explicitly. `Option<T>` + rule O covers omission but not non-`None` defaults. | A Core-level decision on default arguments (ADR), or an explicit statement that `Option<T>` is final for v0.1. |
| **OQ-UI-3** | Is a memoised derived signal (`Derived<T>`, UI_ARCHITECTURE) needed as syntax (`derived x = …`) or only as a library type? | Depends on measured render cost; plain `let` is always correct. | Phase 9B `STATE_MODEL.md` profiling on the counter/list examples. |
| **OQ-UI-4** | Can "handle used after unmount" be made a compile-time error instead of a runtime panic? | Would require handles to carry a lifetime bound to the instance, which Core's ownership model expresses only for views — and views cannot be stored in handlers. | 9B decides between panic (specified default) and a weak-handle API; a Core extension is out of scope. |
| **OQ-UI-5** | Should the hidden `ui::Context` be nameable (implicit `ctx` binding) so handlers can query layout or call imperative platform APIs? | Asynchronous work no longer needs it (`ui::spawn`, §7.4); the remaining motivation is 9C/9E/9G imperative APIs, whose shape does not exist yet; exposing the handle widens the surface. | 9B/9G define the Context API; then an amendment adds the binding (no grammar change — it is an implicit local). |
| **OQ-UI-6** | Are error-boundary components (catch a subtree failure, render fallback) required for MVP 4? | Panic = abort (ADR-0005) makes catching impossible without a Core change; the alternative is "errors are values in state", which this document specifies. | Product decision in MVP_DEFINITIONS for MVP 4; if required, an ADR on recoverable panics. |
| ~~OQ-UI-7~~ **RESOLVED — SUPPORTED** (2026-12-17) | Async event handlers and asynchronous loading. | — | **Decision:** async handlers **are supported** (§7.4): a handler closure may return `Future<()>` (`move |e| async move { … }`), and `ui::spawn(future)` is available in hooks and handlers; every such future is spawned on the **component instance's task scope** (child of the application root scope), cancelled when the instance unmounts, drained before its slots drop, and polled on the UI executor so `!Send` handles may be captured; offloaded work uses Core's `spawn_blocking`/worker tasks with `Send` captures. Detailed semantics (scope creation point, drain scheduling, spawn handle, `spawn_latest`, `Result` policy, test matrix) are tracked in **9A.1.8** inside this shape. Preserves async/await + structured concurrency (§19), MVP 4 network requests, MVP 5 diagnostics (only existing codes E0601/E0602/E0603/E0420 plus allocated E1016) and Compact/Pro equivalence. |
| **OQ-UI-8** | Should closure-valued properties that build nodes (render-props, item templates) be supported? | Requires closures returning `ui::Node` passed to *user* components, i.e. user-declared callable parameters (the Core roadmap item recorded under OQ-UI-15) and a `view` expression (OQ-UI-9). | Resolution of OQ-UI-9 plus delivery of the OQ-UI-15 roadmap item. |
| **OQ-UI-9** | Should a `view { … }` *expression* exist in ordinary functions and closures, so helpers can build nodes without being components? | Elements need a context (`__ctx`) for identity; a helper without one has no slot path. Could be solved by passing `Context` explicitly (OQ-UI-5) or by making helper functions components with the `= node` short form (already possible). | Experience from writing the §10 examples suggests the short form suffices; revisit after 9A fixtures exist. |
| ~~OQ-UI-10~~ **RESOLVED** (2026-12-17) | Diagnostic code block. | — | **Decision:** family E1000–E1099 for UI errors, W1001–W1099 for UI warnings; nine errors assigned E1010–E1018, E1019 reserved for the next UI error, E1020–E1099 reserved (§11.3). W-codes follow the ordinary lint policy (`--deny-warnings` promotes them, as any W-code). Registration in `diag_codes.rs`/`ERROR_SEMANTICS.md` is 9A.1.1's first task. Preserves MVP 5 (stable, documented diagnostics): dedicated family, no reuse, schema unchanged. |
| ~~OQ-UI-11~~ **RESOLVED** (2026-12-17) | Profile gate and §2.2 registration. | — | **Decision:** no profile gate — the UI syntax is parsed and checked in every profile and surface; the `ui` module follows the ordinary library-availability rule (E0801 at emission where the profile lacks it); keywords stay contextual; **no LANGUAGE_SPEC §2.2 change** and no new conformance level; 9A.1.1 adds the productions to the two grammar files additively (§1.5). Preserves Part I §5 (Compact/Pro remain the only two surfaces; identical UI grammar in both) and makes no breaking change to existing code. |
| **OQ-UI-12** | Should `on update` receive previous props/state (an `UpdateInfo` argument) instead of requiring a "shadow" state slot? | The idiom works but is verbose; a payload needs `Clone` on props or a snapshot mechanism that 9B owns. | 9B after implementing the §8.3 idiom in at least two real components. |
| **OQ-UI-13** | Should `on mount` be allowed to return a cleanup closure (React-style) in addition to RAII guards in state? | RAII is consistent with MEMORY_MODEL and needs nothing new; a returned closure is an escaping callable, which is possible (§9.5) but duplicates `on unmount`. | 9B's subscription API design; if guards cover timers/subscriptions, close as "RAII only". |
| **OQ-UI-14** | Should keys accept any `Eq + Hash` type directly, without `From<K> for ui::Key`? | Requires the reconciler to be generic over key types per loop or to hash erased values; `Key` conversion keeps the runtime monomorphic-free. | 9B reconciler design. |
| ~~OQ-UI-15~~ **RESOLVED** (2026-12-17) | Closure parameters. | — | **Decision:** for MVP 4, capturing closures are accepted only by the closed list of `ui` builtins in §9.5 (`State::update`/`with`, `Handler::new`, hooks, state initialiser, timers, `ui::run`) through the builtin-only callable class; generalisation to user-defined functions is a **Core roadmap item** (ROADMAP line added by 9A.1.4; ADR under ADR-0004 v2), explicitly not dropped. Preserves Closures (§19): closures exist and work at the language level; only passing capturing closures to user functions — never permitted in Core v0.1 — stays deferred. |
| **OQ-UI-16** | How does Backend 0 (C11) represent erased escaping closures for `Handler<E>` and hooks — boxed environment + generated call thunk, refcounted cell, or per-closure adapter behind a runtime vtable? **9A-blocking for codegen, not for the front end** | No closure boxing exists in the current codegen; the choice affects runtime ABI and the preview interpreter, but not language semantics. | 9A/9B implementation spike with the Counter example compiled through Backend 0. |
| **OQ-UI-17** | How does Pro spell a `let`-bound **capturing** handler? Pro requires an explicit type on every `let` (parser rule) and closure types are anonymous; only non-capturing closures can be typed `fn(E) -> ()`. | This is a Core gap exposed by UI (named handlers are common); `nexa fmt --surface pro` must currently refuse such conversions rather than invent a type. | Either a nameable `Handler<E>` annotation with an element-site-independent rule H for `let` (`let h: Handler<E> = move |e| …`), or a Core decision on inferred closure bindings in Pro. Recommended: the former, decided in 9A.1. |

---

## 13. Reactive-state specification companion (additive clarification)

This appendix is additive and does not alter the Compact/Pro grammar, diagnostic allocation, or the existing 13 OPEN questions in §12. Runtime semantics are specified in [`STATE_MODEL.md`](STATE_MODEL.md). All syntax and behavior below remains **specified, not implemented** unless a separate implementation report establishes otherwise.

### 13.1 Existing state declaration syntax

The existing member production is the complete state-declaration syntax for this version:

```ebnf
(* Compact *) state_decl = "state", NAME, [ ":", type ], "=", expr ;
(* Pro *)     state_decl = "state", NAME, ":", type, "=", expr, ";" ;
```

Compact type inference, Pro explicit type, static member-level placement, owned-payload E1018, and one-time per-instance initialization remain as §§2.5, 3.1 and 6.3 specify. State operations do not add syntax or new diagnostics. The `State<T>` operation signatures, ownership, deep-copy requirements and invalidation contract are in `STATE_MODEL.md` §§2–3.

Compact/Pro equivalent pairs:
```nx
// Compact
state count = 0
// Pro
state count: I32 = 0;
```
```nx
// Compact
state name: String = String::from("Nexa")
// Pro
state name: String = String::from("Nexa");
```

### 13.2 Derived values: no new declaration form

A normal component `let` is the only specified derived calculation: it is recomputed during each render, and is not a state slot. There is **no** `derived` keyword/member production or memoization guarantee. OQ-UI-3 remains OPEN; see `STATE_MODEL.md` §6 / OQ-UI-19. This appendix deliberately does not add an EBNF production for an unapproved form.

Compact/Pro equivalent pairs (ordinary `let`, not memoized signals):
```nx
// Compact
let doubled = count.get() * 2
// Pro
let doubled: I32 = count.get() * 2;
```
```nx
// Compact
let empty = items.with(|xs| xs.is_empty())
// Pro
let empty: Bool = items.with(|xs: borrow Vec<Item>| xs.is_empty());
```

The following is invalid under the current grammar; implementations MUST NOT silently accept it as an already-defined feature:
```nx
component Counter() {
    derived doubled = count.get() * 2
    view { Text(text: doubled) }
}
```

### 13.3 Async state: ordinary state plus existing async work

There is no async-state declaration syntax. Existing `state` slots may hold an application-defined enum (`Loading`, `Ready(T)`, `Failed(E)`); existing `ui::spawn`/async-handler rules (§7.4) may update it. No implicit async initializer, stored `Future<T>`, built-in loading/error tag, or automatic cancellation rule beyond the component task-scope contract is introduced. See `STATE_MODEL.md` §9 and OQ-UI-20.

Compact/Pro equivalent pairs:
```nx
// Compact
state remote: Remote = Remote::Loading
// Pro
state remote: Remote = Remote::Loading;
```
```nx
// Compact
on mount { ui::spawn(load_user(id, remote)) }
// Pro
on mount { ui::spawn(load_user(id, remote)); }
```

Invalid / not specified:
```nx
async state user: User = fetch_user(id)
```
The absence of this syntax does not prohibit async handlers or `ui::spawn` that already have the shape defined by §7.4.

### 13.4 Error values: ordinary enum state, no error-boundary syntax

UI-2027 defines no `error state`, `try view`, `catch`, or error-boundary production. Errors from async work can be represented in an application enum stored in ordinary `State<T>` and rendered with `match`; component render remains `ui::Node`, panic remains abort under ADR-0005, and OQ-UI-6 stays OPEN. No new diagnostic code is allocated. See `STATE_MODEL.md` §10.

Compact/Pro equivalent pairs:
```nx
// Compact
state result: Remote = Remote::Loading
// Pro
state result: Remote = Remote::Loading;
```
```nx
// Compact
match result.get_clone() { Remote::Failed(e) => Text(text: e), _ => Text(text: "working") }
// Pro
match result.get_clone() { Remote::Failed(e) => Text(text: e); _ => Text(text: "working"); };
```

Invalid / not specified:
```nx
component Screen() {
    error state problem: NetError
    view { Text(text: problem) }
}
```

### 13.5 Event dispatch, hooks, runner, and spawn references

No new event or hook syntax is introduced. Event invocation and committed-handler replacement are specified in `STATE_MODEL.md` §7; lifecycle timing follows §8.1 and is expanded in `STATE_MODEL.md` §8. Compact/Pro event and hook spellings remain those in §§2.6–2.8 and 3.1–3.4; Pro requires explicit closure parameter types and statement terminators.

`ui::spawn(future) -> ()` keeps the existing provisional-but-decided shape from §7.4: component-context hooks and handlers only, instance-scoped structured task, no render-time spawn. It is not a new syntax form. `ui::run(App)` remains provisional in §9.3.9; exact signature, blocking behavior, root multiplicity and shutdown are OPEN in `STATE_MODEL.md` §13 / OQ-UI-21. This appendix does not settle them.

### 13.6 Diagnostics and equivalence

No additional diagnostic code is allocated. Existing E1018 applies to view/reference state payloads; existing E0201/E0202 apply to Core type/inference failures; E1016/E0602 apply to invalid spawn placement/context; E0603 remains the Core worker-boundary diagnostic. The diagnostic family remains E1010–E1018 as in §11.3. OQ-UI-16 remains OPEN with the 9B.2 resolution plan in `STATE_MODEL.md` §14.

The Compact and Pro spellings above describe the same semantic constructs and MUST lower identically, consistent with ADR-0002 and §§3.5/9.7. A construct without an approved syntax has no surface-specific spelling and is not made available in either surface by this appendix.
