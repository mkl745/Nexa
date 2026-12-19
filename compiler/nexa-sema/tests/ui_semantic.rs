//! PHASE_09 Part 4 (9A.1.3): UI semantic analysis tests — all §10 valid
//! examples (V-01..V-13), the §11 invalids in scope (X-01..X-05,
//! X-07..X-16, X-18, X-22..X-24, X-26..X-28) with their expected codes,
//! plus normalization/inference/hook/handler/element unit tests.
//!
//! Spec adaptations (documented in reports/PHASE_09_PART4_REPORT.md):
//! - bare `Vec<...>` needs `use std::collections::Vec;` (not in prelude);
//! - `log(...)` from the spec examples is not a registered builtin —
//!   tests use `std::console::write(...)` instead.

use nexa_ast::Surface;
use nexa_sema::model::{SemanticModel, SourceUnit};
use nexa_source::SourceMap;

fn analyze(source: &str) -> (SemanticModel, nexa_diag::Diagnostics) {
    let mut sources = SourceMap::new();
    let file = sources.add_file("main.nx", source);
    let parsed = nexa_parser::parse(file, source, Surface::Mixed);
    assert!(
        parsed.diagnostics.is_empty(),
        "fixture must parse cleanly: {:?}",
        parsed
            .diagnostics
            .iter()
            .map(|d| (d.code.clone(), d.message.clone()))
            .collect::<Vec<_>>()
    );
    let unit = SourceUnit {
        file,
        module_path: Vec::new(),
        program: parsed.program,
    };
    nexa_sema::analyze(vec![unit], &mut sources, Surface::Mixed)
}

fn codes_of(diags: &nexa_diag::Diagnostics) -> Vec<String> {
    diags.iter().map(|d| d.code.to_string()).collect()
}

/// Asserts every expected code is present.
fn assert_codes(source: &str, expected: &[&str]) {
    let (_, diags) = analyze(source);
    let codes = codes_of(&diags);
    for want in expected {
        assert!(
            codes.iter().any(|c| c == want),
            "expected {want}, got {codes:?}\nsource:\n{source}"
        );
    }
}

/// Asserts the source analyzes with no error diagnostics (warnings ok).
fn assert_clean(source: &str) {
    let (_, diags) = analyze(source);
    let detailed: Vec<String> = diags
        .iter()
        .map(|d| format!("{}: {}", d.code, d.message))
        .collect();
    assert!(
        !diags.has_errors(),
        "expected clean analysis, got {detailed:?}\nsource:\n{source}"
    );
}

// ===========================================================================
// §10 valid examples — V-01 .. V-13
// ===========================================================================

#[test]
fn v01_toggle_compact() {
    // V-01: children property, state, handler, conditional.
    assert_clean(
        r#"
use std::collections::Vec;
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
"#,
    );
}

#[test]
fn v02_notes_keyed_list() {
    // V-02: keyed list, two-way binding, empty state, helper function.
    assert_clean(
        r#"
use std::collections::Vec;
use ui::{State, SubmitEvent, ClickEvent};

#[derive(Clone)]
pub struct Note { id: I64, text: String }

fn remove_note(mut notes: Vec<Note>, id: I64) -> () {
    let mut i: Usize = 0;
    while i < notes.len() {
        let hit = match notes.get(i) { Some(n) => n.id == id, None => false };
        if hit { let gone = notes.remove(i); } else { i += 1; }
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
"#,
    );
}

#[test]
fn v03_todo_list_iter_mut() {
    // V-03: derived list, match with literal pattern, iter_mut update.
    assert_clean(
        r#"
use std::collections::Vec;
use ui::{State, ClickEvent};

#[derive(Clone, Eq)]
pub enum Filter { All, Open, Done }

#[derive(Clone)]
pub struct Todo { id: I64, title: String, done: Bool }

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
"#,
    );
}

#[test]
fn v04_chooser_generic_bounds() {
    // V-04: generic component with bounds, State<Option<T>> property.
    assert_clean(
        r#"
use std::collections::Vec;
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
"#,
    );
}

#[test]
fn v05_accordion_string_keys() {
    // V-05: string keys, derived per-item flag, conditional inside a loop.
    assert_clean(
        r#"
use std::collections::Vec;
use ui::{State, ClickEvent};

#[derive(Clone)]
pub struct Section { title: String, body: String }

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
"#,
    );
}

#[test]
fn v06_modal_handler_children() {
    // V-06: Handler<()> callback property, children, two-step confirmation.
    assert_clean(
        r#"
use std::collections::Vec;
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
"#,
    );
}

#[test]
fn v07_toggle_pro_spelling() {
    // V-07: the Pro spelling of V-01.
    assert_clean(
        r#"
use std::collections::Vec;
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
    };
}
"#,
    );
}

#[test]
fn v08_status_enum_state_hooks() {
    // V-08: enum state, match arms with blocks, all three hooks.
    // (`log(...)` from the spec replaced with `std::console::write`.)
    assert_clean(
        r#"
use std::collections::Vec;
use ui::{State, ClickEvent};

#[derive(Clone)]
pub enum Load { Idle, Busy, Done(String), Failed(String) }

pub component Status(borrow label: str) {
    state load: Load = Load::Idle;
    let title: String = String::from(label);

    on mount { load.set(Load::Busy); }
    on update { if load.get_clone().is_busy() { let ignored = std::console::write("still loading"); } }
    on unmount { let ignored = std::console::write("status unmounted"); }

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
"#,
    );
}

#[test]
fn v09_login_form_two_way_bindings() {
    // V-09: two two-way bindings, derived can_submit, optional error,
    // callback with a struct payload.
    assert_clean(
        r#"
use std::collections::Vec;
use ui::{State, Handler, ClickEvent};

#[derive(Clone)]
pub struct Credentials { user: String, password: String }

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
    };
}
"#,
    );
}

#[test]
fn v10_gallery_keyed_strings_match_element() {
    // V-10: Scroll, Image, keyed loop over strings, match arm that is an
    // element with children.
    assert_clean(
        r#"
use std::collections::Vec;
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
    };
}
"#,
    );
}

#[test]
fn v11_counter_compact() {
    // V-11: side-by-side pair — Compact spelling.
    assert_clean(
        r#"
use std::collections::Vec;
use ui::{State, ClickEvent};

pub component Counter(label: borrow str, start: I32) {
    state count = start
    view {
        Row(gap: 8.0) {
            Text(text: label)
            Text(text: count.get())
            Button(label: "+", on_click: move |_| count.set(count.get() + 1))
        }
    }
}
"#,
    );
}

#[test]
fn v12_card_compact_and_pro() {
    // V-12: Card — Compact and Pro spellings.
    assert_clean(
        r#"
use std::collections::Vec;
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
"#,
    );
    assert_clean(
        r#"
use std::collections::Vec;
use ui::{State, ClickEvent};

pub component Card(borrow title: str, take children: Vec<ui::Node>) {
    state expanded: Bool = true;
    let title_len: Usize = title.len_bytes();
    view {
        Column(gap: 4.0, padding: 12.0) {
            Row { Text(text: title); Button(label: "toggle", on_click: move |_| expanded.set(!expanded.get())); }
            if expanded.get() { { children }; } else { Text(text: title_len); }
        };
    };
}
"#,
    );
}

#[test]
fn v13_pager_conditional_root_cloned_handler() {
    // V-13: root conditional (implicit Fragment), on update, cloned handler.
    assert_clean(
        r#"
use std::collections::Vec;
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
"#,
    );
}

// ===========================================================================
// §11 invalid examples — expected codes
// ===========================================================================

#[test]
fn x01_missing_required_property() {
    assert_codes(
        r#"component A() { state n = 0; view { Button(label: "go") } }"#,
        &["E1010"],
    );
}

#[test]
fn x02_property_type_mismatch() {
    assert_codes(
        r#"component A() { state n = 0; view { Text(text: 1, role: 3.5) } }"#,
        &["E0201"],
    );
}

#[test]
fn x03_handler_shape_mismatch() {
    assert_codes(
        r#"
use ui::{State, ClickEvent};
component A() { state n = 0; view { Button(label: "go", on_click: move |x: I32| n.set(x)) } }
"#,
        &["E0201"],
    );
}

#[test]
fn x04_state_update_by_assignment() {
    assert_codes(
        r#"
use ui::State;
component A() { state n = 0; view { Button(label: "go", on_click: move |_| n = 5) } }
"#,
        &["E0403"],
    );
}

#[test]
fn x05_state_update_type_mismatch() {
    assert_codes(
        r#"
use ui::State;
component A() { state n: I32 = 0; view { Button(label: "go", on_click: move |_| n.set("five")) } }
"#,
        &["E0201"],
    );
}

#[test]
fn x07_non_move_capture_of_view() {
    // (`log(label)` replaced with a console write binding the block to `()`.)
    assert_codes(
        r#"
use ui::State;
component A(label: borrow str) {
    state n = 0;
    view {
        Button(label: label, on_click: |_| { let ignored = std::console::write(label); })
    }
}
"#,
        &["E0412"],
    );
}

#[test]
fn x08_move_out_of_borrow_property() {
    assert_codes(
        r#"
use ui::{State, Handler};
component A(on_done: Handler<I32>) {
    state n = 0;
    view { Button(label: "go", on_click: move |_| on_done.call(n.get())) }
}
"#,
        &["E0410"],
    );
}

#[test]
fn x09_handler_consumes_capture() {
    // The spec's `Sender::send_sync(take self, take msg)` is modelled with
    // an equivalent user `take self` method.
    assert_codes(
        r#"
use std::collections::Vec;
use ui::State;

struct Sink { }
impl Sink {
    fn send_sync(take self, take msg: String) -> () { }
}

component A(take sink: Sink) {
    state n = 0;
    view {
        Button(label: "go", on_click: move |_| {
            let s = String::new();
            let r = sink.send_sync(s);
        })
    }
}
"#,
        &["E1017"],
    );
}

#[test]
fn x10_await_in_sync_handler() {
    assert_codes(
        r#"
use ui::State;
async fn fetch() -> I32 { 1 }
component A() {
    state n = 0;
    view { Button(label: "go", on_click: move |_| { fetch().await }) }
}
"#,
        &["E0601"],
    );
}

#[test]
fn x11_children_given_to_leaf() {
    assert_codes(
        r#"
use std::collections::Vec;
component A() { state n = 0; view { Text(text: "hi") { Text(text: "nested") } } }
"#,
        &["E1011"],
    );
}

#[test]
fn x12_malformed_children_declaration() {
    assert_codes(
        r#"
use std::collections::Vec;
use ui::State;
component A(children: Vec<ui::Node>) { state n = 0; view { Column { { children } } } }
"#,
        &["E1013"],
    );
}

#[test]
fn x13_children_spliced_twice() {
    assert_codes(
        r#"
use std::collections::Vec;
use ui::State;
component A(take children: Vec<ui::Node>) { state n = 0; view { Column { { children } { children } } } }
"#,
        &["E0401"],
    );
}

#[test]
fn x14_wrong_embed_type() {
    assert_codes(
        r#"
use ui::State;
component A() { state n = 0; view { Column { { n.get() } } } }
"#,
        &["E0201"],
    );
}

#[test]
fn x15_unknown_property() {
    assert_codes(
        r#"
use ui::State;
component A() { state n = 0; view { Button(label: "go", on_click: move |_| {}, colour: 1) } }
"#,
        &["E1011"],
    );
}

#[test]
fn x16_duplicate_property() {
    assert_codes(
        r#"component A() { state n = 0; view { Text(text: "a", text: "b") } }"#,
        &["E1012"],
    );
}

#[test]
fn x18_element_head_is_not_a_component() {
    assert_codes(
        r#"
fn helper() -> I32 = 1
component A() { state n = 0; view { helper() } }
"#,
        &["E1014"],
    );
}

#[test]
fn x20_break_continue_in_view_for() {
    // X-20: `break`/`continue` inside a view `for` body are rejected
    // (E1016), including inside a nested view `if` — the body is node
    // construction, not a statement loop (§9.4/§9.6).
    //
    // The §11 fixture's direct spelling (`if *x > 3 { break }`) cannot
    // parse under the current view grammar (`view_entry = let_stmt |
    // view_node` has no break/continue alternative — parser frozen in
    // this session; recorded as BLOCKED with a proposed fix in
    // reports/PHASE_09_PART4_CLEANUP_REPORT.md). The embed spelling
    // `{ break }` is the parseable form of the same construct.
    assert_codes(
        r#"
use std::collections::Vec;
component A(take xs: Vec<I32>) {
    state n = 0
    view { Column { for x in xs.iter() { { break } Text(text: "t") } } }
}
"#,
        &["E1016"],
    );
    // §11's structure: `break` inside a view `if` inside the view `for`.
    assert_codes(
        r#"
use std::collections::Vec;
component A(take xs: Vec<I32>) {
    state n = 0
    view { Column { for x in xs.iter() { if *x > 3 { { break } } Text(text: "t") } } }
}
"#,
        &["E1016"],
    );
    // `continue` follows the same rule.
    assert_codes(
        r#"
use std::collections::Vec;
component A(take xs: Vec<I32>) {
    state n = 0
    view { Column { for x in xs.iter() { { continue } Text(text: "t") } } }
}
"#,
        &["E1016"],
    );
}

#[test]
fn x22_view_type_stored_in_state() {
    assert_codes(
        r#"
use ui::State;
component A(label: borrow str) { state cached: borrow str = label; view { Text(text: cached.get()) } }
"#,
        &["E1018"],
    );
}

#[test]
fn x23_try_operator_in_view() {
    assert_codes(
        r#"
use ui::State;
fn parse_i32(s: borrow str) -> Result<I32, String> { Ok(1) }
component A() { state n = 0; view { Text(text: parse_i32("1")?) } }
"#,
        &["E0201"],
    );
}

#[test]
fn x24_bad_key_type() {
    assert_codes(
        r#"
use std::collections::Vec;
use ui::State;
struct Id { raw: I64 }
component A(take xs: Vec<Id>) { state n = 0; view { Column { for x in xs.iter() key x { Text(text: x.raw) } } } }
"#,
        &["E0210"],
    );
}

#[test]
fn x26_unkeyed_stateful_list_warns() {
    assert_codes(
        r#"
use std::collections::Vec;
use ui::{State, ClickEvent};

component Counter(label: borrow str, start: I32) {
    state count = start
    view { Text(text: count.get()) }
}

component A(take xs: Vec<I32>) {
    state n = 0;
    view { Column { for x in xs.iter() { Counter(label: "n", start: *x) } } }
}
"#,
        &["W1001"],
    );
}

#[test]
fn x27_core_profile_parses_and_type_checks_cleanly() {
    // The manifest/emission half of X-27 (E0801) is 9A.1.4's; sema has no
    // UI gate (§1.5) — a component must analyze cleanly.
    assert_clean(
        r#"
use std::collections::Vec;
use ui::{State, ClickEvent};
component A() { state n = 0; view { Text(text: n.get()) } }
"#,
    );
}

#[test]
fn x28_spawn_in_render_context() {
    assert_codes(
        r#"
use ui::State;
component A(id: I64) {
    state n = 0;
    let started = ui::spawn(async { });
    view { Text(text: n.get()) }
}
"#,
        &["E1016"],
    );
}

// ===========================================================================
// Unit tests: normalization, state inference, hooks, handlers, elements
// ===========================================================================

/// Finds a component's `ComponentInfo` by name.
fn component_of<'a>(model: &'a SemanticModel, name: &str) -> &'a nexa_sema::model::ComponentInfo {
    model
        .components
        .values()
        .find(|info| info.name == name)
        .unwrap_or_else(|| panic!("component `{name}` not registered"))
}

#[test]
fn normalization_compact_and_pro_prop_types_match() {
    let compact = r#"
use std::collections::Vec;
use ui::State;
component A(label: borrow str, enabled: Option<Bool>, take items: Vec<I32>) {
    state n = 0
    view { Text(text: label) }
}
"#;
    let pro = r#"
use std::collections::Vec;
use ui::State;
component A(borrow label: str, borrow enabled: Option<Bool>, take items: Vec<I32>) {
    state n: I32 = 0;
    view { Text(text: label); }
}
"#;
    let (m1, d1) = analyze(compact);
    let (m2, d2) = analyze(pro);
    assert!(!d1.has_errors(), "compact: {:?}", codes_of(&d1));
    assert!(!d2.has_errors(), "pro: {:?}", codes_of(&d2));
    let a1 = component_of(&m1, "A");
    let a2 = component_of(&m2, "A");
    assert_eq!(a1.props.len(), a2.props.len());
    for (p1, p2) in a1.props.iter().zip(a2.props.iter()) {
        assert_eq!(p1.name, p2.name);
        assert_eq!(p1.mode, p2.mode, "mode of `{}`", p1.name);
        let t1 = m1.types.display(p1.ty);
        let t2 = m2.types.display(p2.ty);
        assert_eq!(t1, t2, "type of `{}` differs", p1.name);
    }
    // The `children` reservation is not triggered here.
    assert!(a1.children_index.is_none());
}

#[test]
fn normalization_children_declaration_rejected_without_take() {
    // X-12: `children` must be `take children: Vec<ui::Node>`.
    assert_codes(
        r#"
use std::collections::Vec;
component A(children: Vec<ui::Node>) { view { Column { { children } } } }
"#,
        &["E1013"],
    );
}

#[test]
fn state_inference_defaults_and_owned_rule() {
    let (model, diags) = analyze(
        r#"
use std::collections::Vec;
use ui::State;
component A() {
    state a = 0
    state b = 4.0
    state c: Option<Bool> = None
    view { Text(text: "x") }
}
"#,
    );
    assert!(!diags.has_errors(), "{:?}", codes_of(&diags));
    let info = component_of(&model, "A");
    let slots: Vec<(String, String)> = info
        .slots
        .iter()
        .map(|(n, t)| (n.clone(), model.types.display(*t)))
        .collect();
    assert_eq!(
        slots,
        vec![
            ("a".to_string(), "I32".to_string()),
            ("b".to_string(), "F64".to_string()),
            ("c".to_string(), "Option<Bool>".to_string()),
        ]
    );
}

#[test]
fn hook_uniqueness_duplicate_mount_rejected() {
    assert_codes(
        r#"
use ui::State;
component A() {
    state n = 0;
    on mount { n.set(1); }
    on mount { n.set(2); }
    view { Text(text: n.get()) }
}
"#,
        &["E1016"],
    );
}

#[test]
fn handler_async_body_accepted() {
    // OQ-UI-7: `|E| -> Future<()>` handlers (via `async move` body).
    assert_clean(
        r#"
use ui::{State, ClickEvent};
async fn work() -> () { }
component A() {
    state n = 0;
    view {
        Button(label: "go", on_click: move |_| async move { work().await })
    }
}
"#,
    );
}

#[test]
fn handler_returning_value_rejected() {
    assert_codes(
        r#"
use ui::{State, ClickEvent};
component A() {
    state n = 0;
    view { Button(label: "go", on_click: move |_| { 1 + 1 }) }
}
"#,
        &["E0201"],
    );
}

#[test]
fn element_duplicate_and_unknown_properties() {
    assert_codes(
        r#"component A() { state n = 0; view { Text(text: "a", text: "b") } }"#,
        &["E1012"],
    );
    assert_codes(
        r#"
use ui::State;
component A() { state n = 0; view { Text(text: "a", colour: 1) } }
"#,
        &["E1011"],
    );
}

#[test]
fn element_component_instantiated_as_function_rejected() {
    // E1015: components are instantiated with element syntax, not called.
    assert_codes(
        r#"
use std::collections::Vec;
use ui::{State, ClickEvent};
component B() { state m = 0; view { Text(text: "b") } }
fn main2() -> () { let x = B(); }
"#,
        &["E1015"],
    );
}

#[test]
fn spawn_in_core_function_is_e0602() {
    // Outside a component (and not async): the existing task-scope error.
    assert_codes(
        r#"fn broken() -> () { ui::spawn(async { }); }"#,
        &["E0602"],
    );
}

#[test]
fn spawn_in_hook_body_is_allowed() {
    assert_clean(
        r#"
use ui::State;
component A() {
    state n = 0;
    on mount { ui::spawn(async { }); }
    view { Text(text: n.get()) }
}
"#,
    );
}

#[test]
fn key_conversion_accepts_strings_rejects_structs() {
    // Valid: `key` over `String`/`str` (V-05/V-10 shapes).
    assert_clean(
        r#"
use std::collections::Vec;
use ui::State;
component A(take xs: Vec<String>) {
    state n = 0;
    view { Column { for x in xs.iter() key x.as_str() { Text(text: x.as_str()) } } }
}
"#,
    );
    // Invalid: struct key without `impl From<Id> for ui::Key` (X-24).
    assert_codes(
        r#"
use std::collections::Vec;
use ui::State;
struct Id { raw: I64 }
component A(take xs: Vec<Id>) {
    state n = 0;
    view { Column { for x in xs.iter() key x { Text(text: x.raw) } } }
}
"#,
        &["E0210"],
    );
}

#[test]
fn user_from_impl_enables_key() {
    // The mirror of X-24: adding `impl From<Id> for ui::Key` accepts it.
    // (The impl body diverges — `ui::Key` has no builtin constructor yet.)
    assert_clean(
        r#"
use std::collections::Vec;
use ui::State;
struct Id { raw: I64 }
impl From<Id> for ui::Key {
    fn from(value: Id) -> ui::Key { std::panic("key") }
}
component A(take xs: Vec<Id>) {
    state n = 0;
    view { Column { for x in xs.iter() key x { Text(text: x.raw) } } }
}
"#,
    );
}

#[test]
fn unkeyed_loop_over_builtins_does_not_warn() {
    // W1001 fires only for elements that carry state (§9.4).
    let (_, diags) = analyze(
        r#"
use std::collections::Vec;
use ui::State;
component A(take xs: Vec<I32>) {
    state n = 0;
    view { Column { for x in xs.iter() { Text(text: *x) } } }
}
"#,
    );
    assert!(
        !codes_of(&diags).iter().any(|c| c == "W1001"),
        "unexpected W1001: {:?}",
        codes_of(&diags)
    );
    assert!(!diags.has_errors(), "{:?}", codes_of(&diags));
}

