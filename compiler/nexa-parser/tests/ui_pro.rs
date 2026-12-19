//! Pro UI parser tests (Phase 09 — 9A.1.2).
//!
//! These tests exercise the Pro surface of `docs/ui/UI_LANGUAGE.md` §3 and
//! the valid/invalid examples of §10/§11. They live in an integration test
//! file so they exercise only the public parser API.

use nexa_ast::*;
use nexa_parser::{Parsed, parse};
use nexa_source::FileId;

fn parse_src(source: &str, surface: Surface) -> Parsed {
    parse(FileId(0), source, surface)
}

fn assert_parses(source: &str, surface: Surface, label: &str) -> Parsed {
    let result = parse_src(source, surface);
    assert!(
        !result.diagnostics.has_errors(),
        "{label}: unexpected diagnostics: {:?}",
        result.diagnostics.as_slice()
    );
    assert!(!result.program.recovered, "{label}: recovered AST");
    result
}

fn assert_rejects(result: &Parsed, code: &str, label: &str) {
    let diags = result.diagnostics.as_slice();
    assert!(
        diags.iter().any(|d| d.code == code),
        "{label}: expected {code}, got {:?}",
        diags
            .iter()
            .map(|d| (d.code.as_str(), d.message.as_str()))
            .collect::<Vec<_>>()
    );
}

fn first_component(result: &Parsed) -> &ComponentDecl {
    for item in &result.program.items {
        if let ItemKind::Component(component) = &item.kind {
            return component;
        }
    }
    panic!("no component item found");
}

// =====================================================================
// A. Valid §10.2 Pro examples
// =====================================================================

/// V-07 `Toggle` — the Pro spelling of V-01 (UI_LANGUAGE.md lines 1627–1640).
#[test]
fn pro_valid_v07_toggle() {
    let source = r#"use ui::{State, ClickEvent};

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
}"#;
    let result = assert_parses(source, Surface::Pro, "V-07");
    let component = first_component(&result);
    assert_eq!(component.name, "Toggle");
    assert_eq!(component.properties.len(), 2);
    assert_eq!(component.properties[0].mode, PropMode::Borrow);
    assert_eq!(component.properties[0].name, "label");
    assert_eq!(component.properties[1].mode, PropMode::Take);
    assert_eq!(component.properties[1].name, "children");
    let ComponentBody::Full(body) = &component.body else {
        panic!("expected full body");
    };
    assert_eq!(body.members.len(), 1);
    let ComponentMember::State(state) = &body.members[0] else {
        panic!("expected state");
    };
    assert_eq!(state.name, "open");
    assert!(state.ty.is_some(), "Pro state requires an explicit type");
    assert_eq!(body.view.entries.len(), 1);
    let ViewEntry::Node(ViewNode::Element(column)) = &body.view.entries[0] else {
        panic!("expected Column element");
    };
    assert_eq!(column.path.display_name(), "Column");
    let children = column.children.as_ref().expect("Column children");
    assert_eq!(children.entries.len(), 2);
    assert!(matches!(
        children.entries[0],
        ViewEntry::Node(ViewNode::Element(_))
    ));
    assert!(matches!(
        children.entries[1],
        ViewEntry::Node(ViewNode::If(_))
    ));
}

/// V-08 `Status` — enum state, `match` arms with blocks, all three hooks
/// (UI_LANGUAGE.md lines 1646–1677).
#[test]
fn pro_valid_v08_status() {
    let source = r#"use ui::{State, ClickEvent};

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
}"#;
    let result = assert_parses(source, Surface::Pro, "V-08");
    let component = first_component(&result);
    assert_eq!(component.name, "Status");
    let ComponentBody::Full(body) = &component.body else {
        panic!("expected full body");
    };
    assert_eq!(body.members.len(), 5, "state + let + three hooks");
    assert!(matches!(body.members[0], ComponentMember::State(_)));
    assert!(matches!(body.members[1], ComponentMember::Let(_)));
    let ComponentMember::Hook(hook) = &body.members[2] else {
        panic!("expected hook");
    };
    assert_eq!(hook.kind, HookKind::Mount);
    let ComponentMember::Hook(hook) = &body.members[3] else {
        panic!("expected hook");
    };
    assert_eq!(hook.kind, HookKind::Update);
    let ComponentMember::Hook(hook) = &body.members[4] else {
        panic!("expected hook");
    };
    assert_eq!(hook.kind, HookKind::Unmount);
    // match inside the view with four arms; the last arm is a block.
    let ViewEntry::Node(ViewNode::Element(column)) = &body.view.entries[0] else {
        panic!("expected Column element");
    };
    let column_children = column.children.as_ref().expect("Column children");
    let ViewEntry::Node(ViewNode::Match(view_match)) = &column_children.entries[1] else {
        panic!("expected match");
    };
    assert_eq!(view_match.arms.len(), 4);
    assert!(matches!(view_match.arms[3].body, ViewArmBody::Block(_)));
}

/// V-09 `LoginForm` — two two-way bindings, derived `can_submit`, optional
/// error, callback with a struct payload (UI_LANGUAGE.md lines 1683–1713).
#[test]
fn pro_valid_v09_login_form() {
    let source = r#"use ui::{State, Handler, ClickEvent};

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
}"#;
    let result = assert_parses(source, Surface::Pro, "V-09");
    let component = first_component(&result);
    assert_eq!(component.name, "LoginForm");
    let ComponentBody::Full(body) = &component.body else {
        panic!("expected full body");
    };
    assert_eq!(body.members.len(), 4);
    assert!(matches!(body.members[3], ComponentMember::Let(_)));
    let ViewEntry::Node(ViewNode::Element(column)) = &body.view.entries[0] else {
        panic!("expected Column element");
    };
    assert_eq!(
        column.children.as_ref().expect("children").entries.len(),
        5
    );
}

/// V-10 `Gallery` — `Scroll`, `Image`, keyed loop over strings, `match` arm
/// that is an element with children (UI_LANGUAGE.md lines 1719–1743).
#[test]
fn pro_valid_v10_gallery() {
    let source = r#"use ui::{State, ClickEvent};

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
}"#;
    let result = assert_parses(source, Surface::Pro, "V-10");
    let component = first_component(&result);
    assert_eq!(component.name, "Gallery");
    let ComponentBody::Full(body) = &component.body else {
        panic!("expected full body");
    };
    let ViewEntry::Node(ViewNode::Element(column)) = &body.view.entries[0] else {
        panic!("expected Column element");
    };
    let entries = &column.children.as_ref().expect("children").entries;
    let ViewEntry::Node(ViewNode::Element(scroll)) = &entries[2] else {
        panic!("expected Scroll element");
    };
    let scroll_entries = &scroll.children.as_ref().expect("scroll children").entries;
    let ViewEntry::Node(ViewNode::For(view_for)) = &scroll_entries[0] else {
        panic!("expected for loop");
    };
    assert!(view_for.key.is_some());
    // The loop body starts with a `let` entry, then the Column element.
    assert_eq!(view_for.body.entries.len(), 2);
    assert!(matches!(view_for.body.entries[0], ViewEntry::Let(_)));
}

/// Examples P-A, P-B, P-C from §3.3.
#[test]
fn pro_valid_section_3_examples() {
    let p_a = r#"component Greeting(borrow name: str) {
    view {
        Text(text: name);
    }
}"#;
    let result = assert_parses(p_a, Surface::Pro, "P-A");
    assert_eq!(first_component(&result).name, "Greeting");

    let p_b = r#"use ui::{State, ClickEvent};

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
}"#;
    let result = assert_parses(p_b, Surface::Pro, "P-B");
    assert_eq!(first_component(&result).name, "Toggle");

    let p_c = r#"use ui::{State, ClickEvent};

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
}"#;
    let result = assert_parses(p_c, Surface::Pro, "P-C");
    assert_eq!(first_component(&result).name, "Status");
}

// =====================================================================
// B. Semantic equivalence with Compact (§10.3 side-by-side pairs)
// =====================================================================

/// Canonical dump of an AST with spans and `NodeId`s omitted. Surface-only
/// spelling differences (`UI_LANGUAGE.md` §3.1) are normalised:
///
/// 1. A property's `borrow` mode may be spelled before the name (Pro) or in
///    type position (Compact); both lower to `mode = borrow` + the inner type.
/// 2. `state` / `let` type annotations may be omitted in Compact (§3.1).
/// 3. Closure parameter types (and their fresh names/wildcards) are surface
///    spelling (§3.1 "closure parameter types in handlers").
/// 4. Pro requires `;` after every non-tail statement; a trailing `expr;` is
///    normalised to the block tail expression.
fn canonical(program: &Program) -> String {
    let mut out = String::new();
    for item in &program.items {
        canon_item(item, &mut out);
        out.push('\n');
    }
    out
}

fn canon_item(item: &Item, out: &mut String) {
    out.push_str(match item.visibility {
        Visibility::Public => "pub ",
        Visibility::Private => "",
    });
    match &item.kind {
        ItemKind::Component(component) => canon_component(component, out),
        ItemKind::Use(use_decl) => {
            out.push_str("use ");
            out.push_str(&use_decl.path.display_name());
            if !use_decl.group.is_empty() {
                out.push_str("::{");
                for (index, name) in use_decl.group.iter().enumerate() {
                    if index != 0 {
                        out.push(',');
                    }
                    out.push_str(&name.name);
                }
                out.push('}');
            }
        }
        ItemKind::Enum(decl) => {
            out.push_str("enum ");
            out.push_str(&decl.name);
            for variant in &decl.variants {
                out.push(' ');
                out.push_str(&variant.name);
                if !variant.tuple_fields.is_empty() {
                    out.push('(');
                    for (index, ty) in variant.tuple_fields.iter().enumerate() {
                        if index != 0 {
                            out.push(',');
                        }
                        canon_type(ty, out);
                    }
                    out.push(')');
                }
            }
        }
        ItemKind::Struct(decl) => {
            out.push_str("struct ");
            out.push_str(&decl.name);
            for field in &decl.fields {
                out.push(' ');
                out.push_str(&field.name);
                out.push(':');
                canon_type(&field.ty, out);
            }
        }
        ItemKind::Impl(decl) => {
            out.push_str("impl ");
            canon_type(&decl.self_type, out);
            for member in &decl.items {
                if let ImplItem::Function(function) = member {
                    out.push_str(" fn ");
                    out.push_str(&function.name);
                    for param in &function.params {
                        out.push(' ');
                        canon_pattern(&param.pattern, out);
                        out.push(':');
                        canon_type(&param.ty, out);
                    }
                    if let Some(FunctionBody::Block(block)) = &function.body {
                        canon_block(block, out);
                    }
                }
            }
        }
        _ => out.push_str("other-item"),
    }
}

fn canon_component(component: &ComponentDecl, out: &mut String) {
    out.push_str("component ");
    out.push_str(&component.name);
    out.push('(');
    for (index, prop) in component.properties.iter().enumerate() {
        if index != 0 {
            out.push(',');
        }
        out.push_str(mode_str(prop.mode));
        out.push(' ');
        out.push_str(&prop.name);
        out.push(':');
        // Normalisation 1: `borrow` in type position is the same mode.
        match (&prop.ty.kind, prop.mode) {
            (TypeKind::Reference { mode, inner }, PropMode::Borrow)
                if *mode == ParamMode::Borrow =>
            {
                canon_type(inner, out);
            }
            _ => canon_type(&prop.ty, out),
        }
    }
    out.push(')');
    match &component.body {
        ComponentBody::Full(body) => {
            out.push_str("{ ");
            for member in &body.members {
                match member {
                    ComponentMember::State(state) => {
                        out.push_str("state ");
                        out.push_str(&state.name);
                        // Normalisation 2: state type annotation is optional
                        // in Compact, mandatory in Pro.
                        out.push_str(" = ");
                        canon_expr(&state.initializer, out);
                        out.push_str("; ");
                    }
                    ComponentMember::Let(stmt) => {
                        canon_stmt(stmt, out);
                        out.push(' ');
                    }
                    ComponentMember::Hook(hook) => {
                        out.push_str("on ");
                        out.push_str(match hook.kind {
                            HookKind::Mount => "mount",
                            HookKind::Update => "update",
                            HookKind::Unmount => "unmount",
                        });
                        out.push(' ');
                        canon_block(&hook.body, out);
                        out.push(' ');
                    }
                }
            }
            out.push_str("view ");
            canon_view_block(&body.view, out);
            out.push_str(" }");
        }
        ComponentBody::Short(node) => {
            out.push_str(" = ");
            canon_view_node(node, out);
        }
    }
}

fn mode_str(mode: PropMode) -> &'static str {
    match mode {
        PropMode::Borrow => "borrow",
        PropMode::Take => "take",
    }
}

fn canon_view_block(block: &ViewBlock, out: &mut String) {
    out.push('{');
    for entry in &block.entries {
        out.push(' ');
        match entry {
            ViewEntry::Let(stmt) => canon_stmt(stmt, out),
            ViewEntry::Node(node) => canon_view_node(node, out),
        }
        out.push(';');
    }
    out.push_str(" }");
}

fn canon_view_node(node: &ViewNode, out: &mut String) {
    match node {
        ViewNode::Element(element) => {
            out.push_str(&element.path.display_name());
            out.push('(');
            for (index, prop) in element.properties.iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                out.push_str(&prop.name);
                out.push(':');
                canon_expr(&prop.value, out);
            }
            out.push(')');
            if let Some(children) = &element.children {
                out.push(' ');
                canon_view_block(children, out);
            }
        }
        ViewNode::If(view_if) => {
            out.push_str("if ");
            canon_expr(&view_if.condition, out);
            out.push(' ');
            canon_view_block(&view_if.then_block, out);
            if let Some(branch) = &view_if.else_branch {
                out.push_str(" else ");
                match branch {
                    ViewElseBranch::Block(block) => canon_view_block(block, out),
                    ViewElseBranch::If(nested) => canon_view_node(&ViewNode::If((**nested).clone()), out),
                }
            }
        }
        ViewNode::For(view_for) => {
            out.push_str("for ");
            canon_pattern(&view_for.pattern, out);
            out.push_str(" in ");
            canon_expr(&view_for.iterator, out);
            if let Some(key) = &view_for.key {
                out.push_str(" key ");
                canon_expr(key, out);
            }
            out.push(' ');
            canon_view_block(&view_for.body, out);
        }
        ViewNode::Match(view_match) => {
            out.push_str("match ");
            canon_expr(&view_match.scrutinee, out);
            out.push_str(" {");
            for arm in &view_match.arms {
                out.push(' ');
                canon_pattern(&arm.pattern, out);
                if let Some(guard) = &arm.guard {
                    out.push_str(" if ");
                    canon_expr(guard, out);
                }
                out.push_str(" => ");
                match &arm.body {
                    ViewArmBody::Block(block) => canon_view_block(block, out),
                    ViewArmBody::Node(node) => canon_view_node(node, out),
                }
                out.push(',');
            }
            out.push_str(" }");
        }
        ViewNode::Embed(embed) => {
            out.push_str("{ ");
            canon_expr(&embed.expr, out);
            out.push_str(" }");
        }
        ViewNode::Error => out.push_str("<error>"),
    }
}

fn canon_stmt(stmt: &Stmt, out: &mut String) {
    match &stmt.kind {
        StmtKind::Let {
            mutable,
            pattern,
            ty: _,
            initializer,
        } => {
            out.push_str("let ");
            if *mutable {
                out.push_str("mut ");
            }
            canon_pattern(pattern, out);
            // Normalisation 2: let type annotation is optional in Compact.
            out.push_str(" = ");
            canon_expr(initializer, out);
            out.push(';');
        }
        StmtKind::Expr { expr, .. } => {
            canon_expr(expr, out);
            out.push(';');
        }
        StmtKind::Const(decl) => {
            out.push_str("const ");
            out.push_str(&decl.name);
            out.push_str(" = ");
            if let Some(value) = &decl.value {
                canon_expr(value, out);
            }
            out.push(';');
        }
        StmtKind::Defer(expr) => {
            out.push_str("defer ");
            canon_expr(expr, out);
            out.push(';');
        }
        StmtKind::Error => out.push_str("<error>"),
    }
}

fn canon_block(block: &Block, out: &mut String) {
    // Normalisation 4: a trailing `expr;` is equivalent to a tail expression.
    out.push('{');
    let trailing_semi = block.tail.is_none()
        && matches!(
            block.statements.last().map(|s| &s.kind),
            Some(StmtKind::Expr {
                has_semicolon: true,
                ..
            })
        );
    let count = if trailing_semi {
        block.statements.len() - 1
    } else {
        block.statements.len()
    };
    for stmt in &block.statements[..count] {
        out.push(' ');
        canon_stmt(stmt, out);
    }
    if let Some(tail) = &block.tail {
        out.push_str(" tail ");
        canon_expr(tail, out);
    } else if trailing_semi {
        if let Some(Stmt {
            kind: StmtKind::Expr { expr, .. },
            ..
        }) = block.statements.last()
        {
            out.push_str(" tail ");
            canon_expr(expr, out);
        }
    }
    out.push_str(" }");
}

fn canon_expr(expr: &Expr, out: &mut String) {
    match &expr.kind {
        ExprKind::Literal(literal) => canon_literal(literal, out),
        ExprKind::Path(path) => out.push_str(&path.display_name()),
        ExprKind::Tuple(items) => {
            out.push('(');
            for (index, item) in items.iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                canon_expr(item, out);
            }
            out.push(')');
        }
        ExprKind::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                canon_expr(item, out);
            }
            out.push(']');
        }
        ExprKind::Struct { path, fields } => {
            out.push_str(&path.display_name());
            out.push_str(" { ");
            for (index, field) in fields.iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                out.push_str(&field.name);
                out.push(':');
                canon_expr(&field.value, out);
            }
            out.push_str(" }");
        }
        ExprKind::Call { callee, args } => {
            canon_expr(callee, out);
            out.push('(');
            for (index, arg) in args.iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                canon_expr(arg, out);
            }
            out.push(')');
        }
        ExprKind::Index { target, index } => {
            canon_expr(target, out);
            out.push('[');
            canon_expr(index, out);
            out.push(']');
        }
        ExprKind::Field { target, field } => {
            canon_expr(target, out);
            out.push('.');
            out.push_str(field);
        }
        ExprKind::Await(inner) => {
            canon_expr(inner, out);
            out.push_str(".await");
        }
        ExprKind::Try(inner) => {
            canon_expr(inner, out);
            out.push('?');
        }
        ExprKind::Cast { expr, ty } => {
            canon_expr(expr, out);
            out.push_str(" as ");
            canon_type(ty, out);
        }
        ExprKind::Unary { op, expr } => {
            out.push_str(match op {
                UnaryOp::Not => "!",
                UnaryOp::Neg => "-",
                UnaryOp::Plus => "+",
                UnaryOp::BitNot => "~",
                UnaryOp::Deref => "*",
                UnaryOp::AddrOf => "&",
                UnaryOp::AddrOfMut => "&mut ",
            });
            canon_expr(expr, out);
        }
        ExprKind::Binary { op, left, right } => {
            canon_expr(left, out);
            out.push_str(match op {
                BinaryOp::Or => " || ",
                BinaryOp::And => " && ",
                BinaryOp::Eq => " == ",
                BinaryOp::NotEq => " != ",
                BinaryOp::Less => " < ",
                BinaryOp::LessEq => " <= ",
                BinaryOp::Greater => " > ",
                BinaryOp::GreaterEq => " >= ",
                BinaryOp::BitOr => " | ",
                BinaryOp::BitXor => " ^ ",
                BinaryOp::BitAnd => " & ",
                BinaryOp::Shl => " << ",
                BinaryOp::Shr => " >> ",
                BinaryOp::Add => " + ",
                BinaryOp::Sub => " - ",
                BinaryOp::Mul => " * ",
                BinaryOp::Div => " / ",
                BinaryOp::Rem => " % ",
            });
            canon_expr(right, out);
        }
        ExprKind::Assign { op, target, value } => {
            canon_expr(target, out);
            out.push_str(match op {
                AssignOp::Set => " = ",
                AssignOp::Add => " += ",
                AssignOp::Sub => " -= ",
                AssignOp::Mul => " *= ",
                AssignOp::Div => " /= ",
            });
            canon_expr(value, out);
        }
        ExprKind::Range {
            inclusive,
            start,
            end,
        } => {
            canon_expr(start, out);
            out.push_str(if *inclusive { "..=" } else { ".." });
            canon_expr(end, out);
        }
        ExprKind::Block(block) => canon_block(block, out),
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            out.push_str("if ");
            canon_expr(condition, out);
            out.push(' ');
            canon_block(then_branch, out);
            if let Some(branch) = else_branch {
                out.push_str(" else ");
                match branch {
                    ElseBranch::Block(block) => canon_block(block, out),
                    ElseBranch::If(nested) => canon_expr(nested, out),
                }
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            out.push_str("match ");
            canon_expr(scrutinee, out);
            out.push_str(" {");
            for arm in arms {
                out.push(' ');
                canon_pattern(&arm.pattern, out);
                if let Some(guard) = &arm.guard {
                    out.push_str(" if ");
                    canon_expr(guard, out);
                }
                out.push_str(" => ");
                canon_expr(&arm.body, out);
                out.push(',');
            }
            out.push_str(" }");
        }
        ExprKind::While { condition, body } => {
            out.push_str("while ");
            canon_expr(condition, out);
            out.push(' ');
            canon_block(body, out);
        }
        ExprKind::Loop { body } => {
            out.push_str("loop ");
            canon_block(body, out);
        }
        ExprKind::For {
            pattern,
            iterator,
            body,
        } => {
            out.push_str("for ");
            canon_pattern(pattern, out);
            out.push_str(" in ");
            canon_expr(iterator, out);
            out.push(' ');
            canon_block(body, out);
        }
        ExprKind::Return(value) => {
            out.push_str("return");
            if let Some(value) = value {
                out.push(' ');
                canon_expr(value, out);
            }
        }
        ExprKind::Break(value) => {
            out.push_str("break");
            if let Some(value) = value {
                out.push(' ');
                canon_expr(value, out);
            }
        }
        ExprKind::Continue => out.push_str("continue"),
        ExprKind::Closure {
            is_move,
            params,
            body,
        } => {
            if *is_move {
                out.push_str("move ");
            }
            out.push('|');
            // Normalisation 3: closure parameter names/types are surface
            // spelling; only the arity is semantically shared at AST level.
            for index in 0..params.len() {
                if index != 0 {
                    out.push(',');
                }
                out.push('_');
            }
            out.push('|');
            match body {
                ClosureBody::Expression(expr) => {
                    out.push(' ');
                    canon_expr(expr, out);
                }
                ClosureBody::Block(block) => {
                    out.push(' ');
                    canon_block(block, out);
                }
            }
        }
        ExprKind::Async { is_move, block } => {
            out.push_str("async ");
            if *is_move {
                out.push_str("move ");
            }
            canon_block(block, out);
        }
        ExprKind::Unsafe(block) => {
            out.push_str("unsafe ");
            canon_block(block, out);
        }
        ExprKind::Error => out.push_str("<error>"),
    }
}

fn canon_literal(literal: &Literal, out: &mut String) {
    match literal {
        Literal::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Literal::Int(text) | Literal::Float(text) | Literal::Char(text) => out.push_str(text),
        Literal::String(text) | Literal::Bytes(text) => {
            out.push('"');
            out.push_str(text);
            out.push('"');
        }
    }
}

fn canon_pattern(pattern: &Pattern, out: &mut String) {
    match &pattern.kind {
        PatternKind::Wildcard => out.push('_'),
        PatternKind::Binding { name, mutable } => {
            if *mutable {
                out.push_str("mut ");
            }
            out.push_str(name);
        }
        PatternKind::Literal(literal) => canon_literal(literal, out),
        PatternKind::Tuple(items) => {
            out.push('(');
            for (index, item) in items.iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                canon_pattern(item, out);
            }
            out.push(')');
        }
        PatternKind::Path { path, payload } => {
            out.push_str(&path.display_name());
            if !payload.is_empty() {
                out.push('(');
                for (index, item) in payload.iter().enumerate() {
                    if index != 0 {
                        out.push(',');
                    }
                    canon_pattern(item, out);
                }
                out.push(')');
            }
        }
        PatternKind::Struct { path, fields } => {
            out.push_str(&path.display_name());
            out.push_str(" { ");
            for field in fields {
                out.push_str(&field.name);
                if let Some(pattern) = &field.pattern {
                    out.push(':');
                    canon_pattern(pattern, out);
                }
                out.push(' ');
            }
            out.push('}');
        }
        PatternKind::Or(items) => {
            for (index, item) in items.iter().enumerate() {
                if index != 0 {
                    out.push('|');
                }
                canon_pattern(item, out);
            }
        }
        PatternKind::Error => out.push_str("<error>"),
    }
}

fn canon_type(ty: &Type, out: &mut String) {
    match &ty.kind {
        TypeKind::Never => out.push('!'),
        TypeKind::Path(path) => {
            out.push_str(&path.display_name());
            if !path.generic_args.is_empty() {
                out.push('<');
                for (index, arg) in path.generic_args.iter().enumerate() {
                    if index != 0 {
                        out.push(',');
                    }
                    canon_type(arg, out);
                }
                out.push('>');
            }
        }
        TypeKind::Reference { mode, inner } => {
            out.push_str(match mode {
                ParamMode::Borrow => "borrow ",
                ParamMode::Mut => "mut ",
                ParamMode::Take => "take ",
            });
            canon_type(inner, out);
        }
        TypeKind::Pointer { mutable, inner } => {
            out.push_str(if *mutable { "*mut " } else { "*const " });
            canon_type(inner, out);
        }
        TypeKind::Function {
            params,
            return_type,
        } => {
            out.push_str("fn(");
            for (index, param) in params.iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                canon_type(param, out);
            }
            out.push_str(")->");
            canon_type(return_type, out);
        }
        TypeKind::Tuple(items) => {
            out.push('(');
            for (index, item) in items.iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                canon_type(item, out);
            }
            out.push(')');
        }
        TypeKind::Array { element, .. } => {
            out.push('[');
            canon_type(element, out);
            out.push_str(";?]");
        }
        TypeKind::Slice(element) => {
            out.push('[');
            canon_type(element, out);
            out.push(']');
        }
        TypeKind::Error => out.push_str("<type-error>"),
    }
}

/// V-11 `Counter` — Compact and Pro spellings produce structurally identical
/// ASTs modulo the documented surface normalisations.
#[test]
fn pro_compact_equivalence_v11_counter() {
    let compact = r#"use ui::{State, ClickEvent};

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
}"#;
    let pro = r#"use ui::{State, ClickEvent};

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
}"#;
    let compact_parsed = assert_parses(compact, Surface::Compact, "V-11 compact");
    let pro_parsed = assert_parses(pro, Surface::Pro, "V-11 pro");
    assert_eq!(
        canonical(&compact_parsed.program),
        canonical(&pro_parsed.program),
        "V-11 Compact/Pro AST mismatch"
    );
}

/// V-12 `Card` — children, shorthand-vs-explicit property args and a
/// `let` member.
#[test]
fn pro_compact_equivalence_v12_card() {
    let compact = r#"use ui::{State, ClickEvent};

pub component Card(title: borrow str, take children: Vec<ui::Node>) {
    state expanded = true
    let title_len = title.len_bytes()
    view {
        Column(gap: 4.0, padding: 12.0) {
            Row { Text(text: title); Button(label: "toggle", on_click: move |_| expanded.set(!expanded.get())) }
            if expanded.get() { { children } } else { Text(text: title_len) }
        }
    }
}"#;
    let pro = r#"use ui::{State, ClickEvent};

pub component Card(borrow title: str, take children: Vec<ui::Node>) {
    state expanded: Bool = true;
    let title_len: Usize = title.len_bytes();
    view {
        Column(gap: 4.0, padding: 12.0) {
            Row { Text(text: title); Button(label: "toggle", on_click: move |e: ClickEvent| expanded.set(!expanded.get())); };
            if expanded.get() { { children }; } else { Text(text: title_len); };
        };
    }
}"#;
    let compact_parsed = assert_parses(compact, Surface::Compact, "V-12 compact");
    let pro_parsed = assert_parses(pro, Surface::Pro, "V-12 pro");
    assert_eq!(
        canonical(&compact_parsed.program),
        canonical(&pro_parsed.program),
        "V-12 Compact/Pro AST mismatch"
    );
}

/// V-13 `Pager` — root conditional, `on update` hook, cloned handler.
#[test]
fn pro_compact_equivalence_v13_pager() {
    let compact = r#"use ui::{State, Handler, ClickEvent};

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
}"#;
    let pro = r#"use ui::{State, Handler, ClickEvent};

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
}"#;
    let compact_parsed = assert_parses(compact, Surface::Compact, "V-13 compact");
    let pro_parsed = assert_parses(pro, Surface::Pro, "V-13 pro");
    assert_eq!(
        canonical(&compact_parsed.program),
        canonical(&pro_parsed.program),
        "V-13 Compact/Pro AST mismatch"
    );
}

/// When Compact does spell the explicit state/let types and the Pro surface
/// uses the same prefix mode spelling, the ASTs agree *including* the type
/// annotations. This records that the only AST differences in the pairs above
/// are the documented §3.1 surface normalisations.
#[test]
fn pro_compact_equivalence_with_explicit_annotations_in_both() {
    let compact = r#"component A(borrow label: str) {
    state n: I32 = 0
    let m: I32 = n.get()
    view {
        Text(text: label)
        Text(text: m)
    }
}"#;
    let pro = r#"component A(borrow label: str) {
    state n: I32 = 0;
    let m: I32 = n.get();
    view {
        Text(text: label);
        Text(text: m);
    };
}"#;
    let compact_parsed = assert_parses(compact, Surface::Compact, "explicit compact");
    let pro_parsed = assert_parses(pro, Surface::Pro, "explicit pro");
    assert_eq!(
        canonical(&compact_parsed.program),
        canonical(&pro_parsed.program)
    );
}

// =====================================================================
// C. Invalid §11 examples (parser-level)
// =====================================================================

/// X-17: `mut` property mode is rejected with E1013 in Pro too.
#[test]
fn pro_invalid_x17_mut_property_mode() {
    let source = r#"component A(mut n: I32) {
    view {
        Text(text: n);
    }
}"#;
    let result = parse_src(source, Surface::Pro);
    assert_rejects(&result, "E1013", "X-17 (Pro)");
}

/// X-25: shorthand property argument is rejected in Pro (E0002).
#[test]
fn pro_invalid_x25_property_shorthand() {
    let source = r#"component A(borrow label: str) {
    state n: I32 = 0;
    view {
        Text(text: label, role);
    };
}"#;
    let result = parse_src(source, Surface::Pro);
    assert_rejects(&result, "E0002", "X-25");
}

/// X-21 (second case): a component body without a `view` member is rejected.
#[test]
fn pro_invalid_x21_missing_view() {
    let source = r#"component B() {
    state n: I32 = 0;
}"#;
    let result = parse_src(source, Surface::Pro);
    assert_rejects(&result, "E0002", "X-21 (Pro)");
}

/// X-06: `state` inside a view block is rejected.
#[test]
fn pro_invalid_x06_state_in_view_block() {
    let source = r#"component A(flag: Bool) {
    state n: I32 = 0;
    view {
        if flag {
            state m: I32 = 0;
        };
    };
}"#;
    let result = parse_src(source, Surface::Pro);
    assert!(result.diagnostics.has_errors(), "expected error for state in view");
}

// =====================================================================
// E. Closure regression (untyped `|e|` and typed `|e: T|` in UI handlers)
// =====================================================================

/// The `|` closure fix works in the Pro UI context: a typed Pro handler
/// `move |e: ClickEvent| ...` parses in the Pro surface.
#[test]
fn pro_closure_typed_in_pro_ui_handler() {
    let source = r#"component A() {
    state n: I32 = 0;
    view {
        Button(label: "go", on_click: move |e: ClickEvent| n.set(1));
    };
}"#;
    let result = assert_parses(source, Surface::Pro, "typed closure in Pro");
    let component = first_component(&result);
    let ComponentBody::Full(body) = &component.body else {
        panic!("expected full body");
    };
    let ViewEntry::Node(ViewNode::Element(button)) = &body.view.entries[0] else {
        panic!("expected Button element");
    };
    let PropArg { name, value, .. } = &button.properties[1];
    assert_eq!(name, "on_click");
    assert!(matches!(
        value.kind,
        ExprKind::Closure { is_move: true, .. }
    ));
}

/// The `|` closure fix works for untyped `|e|` in the Pro-shaped UI syntax
/// under the Mixed surface (Pro itself requires explicit closure parameter
/// types per §3.1, covered by the negative test below).
#[test]
fn pro_closure_untyped_in_mixed_ui_handler() {
    let source = r#"component A() {
    state n: I32 = 0;
    view {
        Button(label: "go", on_click: move |e| n.set(1));
    };
}"#;
    let result = assert_parses(source, Surface::Mixed, "untyped closure in Mixed");
    let component = first_component(&result);
    let ComponentBody::Full(body) = &component.body else {
        panic!("expected full body");
    };
    let ViewEntry::Node(ViewNode::Element(button)) = &body.view.entries[0] else {
        panic!("expected Button element");
    };
    let PropArg { name, value, .. } = &button.properties[1];
    assert_eq!(name, "on_click");
    let ExprKind::Closure { params, .. } = &value.kind else {
        panic!("expected closure");
    };
    assert_eq!(params.len(), 1);
    assert!(params[0].ty.is_none(), "untyped closure parameter in Mixed");
}

/// Untyped `|_|` closure in a Compact UI component still parses (regression
/// of the closure fix from the Compact side).
#[test]
fn compact_untyped_wildcard_closure_still_parses() {
    let source = r#"component A() {
    state n = 0
    view {
        Button(label: "go", on_click: move |_| n.set(1))
    }
}"#;
    assert_parses(source, Surface::Compact, "Compact |_|");
}

// =====================================================================
// F. Negative tests — Pro-specific syntax errors
// =====================================================================

#[test]
fn pro_rejects_missing_state_type() {
    let source = r#"component A() {
    state n = 0;
    view {
        Text(text: "x");
    };
}"#;
    let result = parse_src(source, Surface::Pro);
    assert_rejects(&result, "E0002", "missing state type");
}

#[test]
fn pro_rejects_missing_state_semicolon() {
    let source = r#"component A() {
    state n: I32 = 0
    view {
        Text(text: "x");
    };
}"#;
    let result = parse_src(source, Surface::Pro);
    assert_rejects(&result, "E0002", "missing state semicolon");
}

#[test]
fn pro_rejects_missing_view_entry_semicolon() {
    let source = r#"component A() {
    state n: I32 = 0;
    view {
        Text(text: "x")
    };
}"#;
    let result = parse_src(source, Surface::Pro);
    assert_rejects(&result, "E0002", "missing view entry semicolon");
}

#[test]
fn pro_rejects_short_form_component() {
    let source = "component Greeting(borrow name: str) = Text(text: name);";
    let result = parse_src(source, Surface::Pro);
    assert_rejects(&result, "E0002", "short form in Pro");
}

#[test]
fn pro_rejects_untyped_closure_param() {
    let source = r#"component A() {
    state n: I32 = 0;
    view {
        Button(label: "go", on_click: move |e| n.set(1));
    };
}"#;
    let result = parse_src(source, Surface::Pro);
    assert_rejects(&result, "E0002", "untyped closure in Pro");
}

#[test]
fn pro_rejects_missing_let_member_semicolon() {
    let source = r#"component A() {
    state n: I32 = 0;
    let m: I32 = n.get()
    view {
        Text(text: "x");
    };
}"#;
    let result = parse_src(source, Surface::Pro);
    assert_rejects(&result, "E0002", "missing let member semicolon");
}

#[test]
fn pro_rejects_missing_view_let_semicolon() {
    let source = r#"component A() {
    state n: I32 = 0;
    view {
        let m: I32 = n.get()
        Text(text: "x");
    };
}"#;
    let result = parse_src(source, Surface::Pro);
    assert_rejects(&result, "E0002", "missing let in view semicolon");
}

#[test]
fn pro_rejects_visibility_inside_component_body() {
    let source = r#"component A() {
    pub state n: I32 = 0;
    view {
        Text(text: "x");
    };
}"#;
    let result = parse_src(source, Surface::Pro);
    assert!(result.diagnostics.has_errors(), "expected error for pub in body");
}

#[test]
fn pro_rejects_malformed_state_type_annotation() {
    let source = r#"component A() {
    state n: = 0;
    view {
        Text(text: "x");
    };
}"#;
    let result = parse_src(source, Surface::Pro);
    assert_rejects(&result, "E0002", "malformed state type");
}

#[test]
fn pro_rejects_member_after_view() {
    let source = r#"component A() {
    view {
        Text(text: "x");
    };
    state n: I32 = 0;
}"#;
    let result = parse_src(source, Surface::Pro);
    assert_rejects(&result, "E0002", "member after view");
}

#[test]
fn pro_rejects_second_view_member() {
    let source = r#"component A() {
    view {
        Text(text: "x");
    };
    view {
        Text(text: "y");
    };
}"#;
    let result = parse_src(source, Surface::Pro);
    assert_rejects(&result, "E0002", "second view member");
}

// =====================================================================
// Spans and item-level visibility
// =====================================================================

#[test]
fn pro_source_spans_cover_exact_byte_ranges() {
    let source = "pub component A(x: I32) {\n    state n: I32 = x;\n    view {\n        Text(text: n);\n    };\n}";
    let result = assert_parses(source, Surface::Pro, "spans");
    assert_eq!(result.program.items.len(), 1);
    assert_eq!(result.program.items[0].visibility, Visibility::Public);
    let component = first_component(&result);
    let ComponentBody::Full(body) = &component.body else {
        panic!("expected full body");
    };
    let ComponentMember::State(state) = &body.members[0] else {
        panic!("expected state");
    };
    assert_eq!(
        &source[state.span.range()],
        "state n: I32 = x;",
        "state span mismatch"
    );
    let view_text = &source[body.view.span.range()];
    assert!(
        view_text.starts_with('{') && view_text.ends_with('}'),
        "view block span should be brace-delimited, got {view_text:?}"
    );
    let body_text = &source[body.span.range()];
    assert!(
        body_text.starts_with('{') && body_text.ends_with('}'),
        "body span should be brace-delimited, got {body_text:?}"
    );
}

#[test]
fn pro_item_visibility_and_attributes_are_accepted() {
    let source = r#"#[derive(Clone)]
pub component A() {
    state n: I32 = 0;
    view {
        Text(text: "x");
    };
}"#;
    let result = assert_parses(source, Surface::Pro, "visibility + attribute");
    assert_eq!(result.program.items.len(), 1);
    assert_eq!(result.program.items[0].visibility, Visibility::Public);
    assert_eq!(result.program.items[0].attributes.len(), 1);
    assert_eq!(first_component(&result).name, "A");
}

#[test]
fn pro_component_keyword_stays_contextual() {
    // `component` remains an ordinary identifier outside item-start position.
    let source = "fn f() -> I32 { let component: I32 = 1; component }";
    let result = assert_parses(source, Surface::Pro, "contextual keyword");
    assert!(matches!(result.program.items[0].kind, ItemKind::Function(_)));
}
