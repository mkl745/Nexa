//! Engine session tests: component rendering through the real nexa-ui
//! runtime, state fixtures, events + schedule-compute/execute frames,
//! deny-by-default mocks, deterministic budgets, and byte-identical outputs.

use nexa_http::Value as Json;
use nexa_preview::engine::{PreviewConfig, PreviewSession};
use nexa_preview::errors::DiagnosticKind;
use nexa_preview::fixtures::StateFixture;
use nexa_preview::limits::Budgets;
use nexa_preview::mocks::{MockManifest, MockRegistry};
use nexa_ui::{Context, Node, PropValue};

const COUNTER: &str = r#"use std::collections::Vec;
use ui::{State, ClickEvent};

pub component Counter(label: borrow str, start: I32) {
    let initial = *start
    state count = initial
    view {
        Row(gap: 8.0) {
            Text(text: label)
            Text(text: count.get())
            Button(label: "+", on_click: move |_| count.set(count.get() + 1))
            if count.get() != initial {
                Button(label: "reset", on_click: move |_| count.set(initial))
            }
        }
    }
}
"#;

const TABLE: &str = r#"use std::collections::Vec;

pub component Table() {
    view {
        Column(gap: 4.0) {
            Row(gap: 2.0) {
                Text(text: "name")
                Text(text: "qty")
            }
            Row(gap: 2.0) {
                Text(text: "apples")
                Text(text: "3")
            }
            Row(gap: 2.0) {
                Text(text: "pears")
                Text(text: "5")
            }
        }
    }
}
"#;

const EXTERN_USER: &str = r#"pub component Status() {
    let v = unsafe { fetch() }
    view {
        Text(text: v)
    }
}
extern "C" { fn fetch() -> I32; }
"#;

/// Collect `(kind, ctx, props)` triples recursively.
fn walk(node: &Node, out: &mut Vec<(String, Context, Vec<(String, PropValue)>)>) {
    out.push((node.kind.clone(), node.ctx.clone(), node.props.clone()));
    for child in &node.children {
        walk(child, out);
    }
}

fn text_values(nodes: &[(String, Context, Vec<(String, PropValue)>)]) -> Vec<String> {
    let mut out = Vec::new();
    for (kind, _, props) in nodes {
        if kind == "Text" {
            for (name, value) in props {
                if name == "text" {
                    out.push(match value {
                        PropValue::Str(s) => s.clone(),
                        PropValue::I64(i) => i.to_string(),
                        PropValue::U64(u) => u.to_string(),
                        other => format!("{other:?}"),
                    });
                }
            }
        }
    }
    out
}

fn find_button<'a>(
    nodes: &'a [(String, Context, Vec<(String, PropValue)>)],
    label: &str,
) -> Option<Context> {
    nodes.iter().find_map(|(kind, ctx, props)| {
        if kind != "Button" {
            return None;
        }
        props
            .iter()
            .any(|(n, v)| n == "label" && matches!(v, PropValue::Str(s) if s == label))
            .then(|| ctx.clone())
    })
}

fn counter_config(fixture_json: Option<&str>) -> PreviewConfig {
    PreviewConfig {
        root_component: "Counter".to_string(),
        root_props: vec![
            ("label".to_string(), Json::String("hi".to_string())),
            ("start".to_string(), Json::Number(0.0)),
        ],
        fixture: fixture_json.map(|j| StateFixture::parse("counter.json", j).unwrap()),
        ..PreviewConfig::default()
    }
}

#[test]
fn a_component_renders_through_the_real_runtime_with_fixture_state() {
    let config = counter_config(Some(
        r#"{"schema":"nexa.ui.state-fixture/v1","component":"Counter","states":{"count":10}}"#,
    ));
    let artifact = PreviewSession::compile(COUNTER, config).unwrap().render(1);
    let root = artifact.root.as_ref().expect("tree committed");
    let mut nodes = Vec::new();
    walk(root, &mut nodes);
    let texts = text_values(&nodes);
    // Fixture supplied `count: 10` (label "hi" from props).
    assert!(texts.contains(&"hi".to_string()), "texts: {texts:?}");
    assert!(texts.contains(&"10".to_string()), "texts: {texts:?}");
    // Mode is mocked (fixture present) and provenance carries the envelope.
    assert_eq!(artifact.provenance.mode, nexa_preview::Mode::Mocked);
    assert!(!artifact.provenance.fixture_inputs.is_empty());
    assert!(artifact.provenance.determinism_key.starts_with("sha256:"));
}

#[test]
fn a_click_event_updates_state_and_the_frame_rerenders() {
    let config = counter_config(Some(
        r#"{"schema":"nexa.ui.state-fixture/v1","component":"Counter","states":{"count":10}}"#,
    ));
    let mut session = PreviewSession::compile(COUNTER, config).unwrap();
    let artifact = session.render(1);
    let mut nodes = Vec::new();
    walk(artifact.root.as_ref().unwrap(), &mut nodes);
    let plus = find_button(&nodes, "+").expect("plus button");
    drop(nodes);

    let artifact = session.dispatch_event(plus, "on_click", "[]");
    let mut nodes = Vec::new();
    walk(artifact.root.as_ref().unwrap(), &mut nodes);
    let texts = text_values(&nodes);
    assert!(
        texts.contains(&"11".to_string()),
        "texts after click: {texts:?}"
    );
}

#[test]
fn tables_and_lists_render_as_keyed_children_rows() {
    let config = PreviewConfig {
        root_component: "Table".to_string(),
        ..PreviewConfig::default()
    };
    let artifact = PreviewSession::compile(TABLE, config).unwrap().render(1);
    let root = artifact.root.as_ref().unwrap();
    assert_eq!(root.kind, "Column");
    assert_eq!(root.children.len(), 3, "three rows");
    for row in &root.children {
        assert_eq!(row.kind, "Row");
        assert_eq!(row.children.len(), 2, "two cells");
    }
    let mut nodes = Vec::new();
    walk(root, &mut nodes);
    let texts = text_values(&nodes);
    assert_eq!(texts, ["name", "qty", "apples", "3", "pears", "5"]);
}

#[test]
fn unmocked_extern_calls_are_reported_not_silently_dropped() {
    let config = PreviewConfig {
        root_component: "Status".to_string(),
        ..PreviewConfig::default()
    };
    let artifact = PreviewSession::compile(EXTERN_USER, config)
        .unwrap()
        .render(1);
    assert!(
        artifact
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::MockNotConfigured),
        "diagnostics: {:?}",
        artifact.diagnostics
    );
    assert!(!artifact.placeholders.is_empty());
}

#[test]
fn mocked_extern_calls_answer_declared_values() {
    let manifest = MockManifest::parse(
        "mocks.json",
        r#"{"schema":"nexa.preview.mocks/v1","calls":{"fetch":{"provider":"clock"}}}"#,
    )
    .unwrap();
    let config = PreviewConfig {
        root_component: "Status".to_string(),
        mocks: MockRegistry::from_manifest(&manifest),
        ..PreviewConfig::default()
    };
    let artifact = PreviewSession::compile(EXTERN_USER, config)
        .unwrap()
        .render(1);
    assert!(
        artifact
            .diagnostics
            .iter()
            .all(|d| d.kind != DiagnosticKind::MockNotConfigured),
        "diagnostics: {:?}",
        artifact.diagnostics
    );
}

#[test]
fn the_frames_budget_trips_deterministically() {
    let config = PreviewConfig {
        root_component: "Table".to_string(),
        budgets: Budgets {
            frames: 2,
            ..nexa_preview::limits::DEFAULT_BUDGETS
        },
        ..PreviewConfig::default()
    };
    let run = || {
        PreviewSession::compile(TABLE, config.clone())
            .unwrap()
            .render(5)
    };
    let a = run();
    let b = run();
    assert_eq!(a.provenance.incomplete, true);
    assert_eq!(a.provenance.to_json_string(), b.provenance.to_json_string());
    assert!(
        a.diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::LimitExceeded)
    );
}

#[test]
fn the_events_budget_trips_deterministically() {
    let config = PreviewConfig {
        root_component: "Table".to_string(),
        budgets: Budgets {
            events: 1,
            ..nexa_preview::limits::DEFAULT_BUDGETS
        },
        ..PreviewConfig::default()
    };
    let run = || {
        let mut session = PreviewSession::compile(TABLE, config.clone()).unwrap();
        session.render(1);
        session.dispatch_event(Context::root(), "on_click", "[]");
        session.dispatch_event(Context::root(), "on_click", "[]")
    };
    let a = run();
    let b = run();
    assert!(
        a.diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::LimitExceeded)
    );
    assert_eq!(a.provenance.to_json_string(), b.provenance.to_json_string());
}

#[test]
fn identical_inputs_produce_byte_identical_artifacts() {
    let config = counter_config(Some(
        r#"{"schema":"nexa.ui.state-fixture/v1","component":"Counter","states":{"count":10}}"#,
    ));
    let run = || {
        let mut session = PreviewSession::compile(COUNTER, config.clone()).unwrap();
        let artifact = session.render(1);
        let mut nodes = Vec::new();
        walk(artifact.root.as_ref().unwrap(), &mut nodes);
        let plus = find_button(&nodes, "+").unwrap();
        session.dispatch_event(plus, "on_click", "[]")
    };
    let a = run();
    let b = run();
    assert_eq!(a.provenance.to_json_string(), b.provenance.to_json_string());
    let mut na = Vec::new();
    walk(a.root.as_ref().unwrap(), &mut na);
    let mut nb = Vec::new();
    walk(b.root.as_ref().unwrap(), &mut nb);
    let ta = text_values(&na);
    let tb = text_values(&nb);
    assert_eq!(ta, tb);
}

#[test]
fn out_of_subset_and_error_paths_leave_placeholders_not_silence() {
    // The console write in a handler body is outside the TUI v1 subset.
    let source = r#"use ui::{State, ClickEvent};

pub component Talk() {
    state n = 0
    view {
        Button(label: "go", on_click: move |_| {
            let _ = std::console::write("hi");
            n.set(1)
        })
    }
}
"#;
    let config = PreviewConfig {
        root_component: "Talk".to_string(),
        ..PreviewConfig::default()
    };
    let mut session = PreviewSession::compile(source, config).unwrap();
    let artifact = session.render(1);
    let mut nodes = Vec::new();
    walk(artifact.root.as_ref().unwrap(), &mut nodes);
    let go = find_button(&nodes, "go").unwrap();
    let artifact = session.dispatch_event(go, "on_click", "[]");
    assert!(
        artifact
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::UnsupportedInPreview),
        "diagnostics: {:?}",
        artifact.diagnostics
    );
    assert!(!artifact.placeholders.is_empty());
}

#[test]
fn element_prop_schemas_match_the_builtin_declarations() {
    // Cross-check against `nexa_sema::builtins` (the schema the emit path
    // packs): every rendered element's props must appear in the declared
    // name order.
    // The schema mirrors `nexa_sema::builtins::BuiltinComponent` (the emit
    // path packs exactly these names, in this order).
    let schema: &[(&str, &[&str])] = &[
        ("Column", &["gap", "padding", "align", "children"]),
        ("Row", &["gap", "padding", "align", "children"]),
        ("Stack", &["padding", "children"]),
        ("Scroll", &["axis", "children"]),
        ("Fragment", &["children"]),
        ("Spacer", &["size"]),
        ("Text", &["text", "role"]),
        ("Button", &["label", "on_click", "enabled", "a11y_label"]),
        (
            "TextField",
            &["value", "placeholder", "on_input", "on_submit", "on_focus"],
        ),
        ("Image", &["source", "a11y_label"]),
    ];
    let config = counter_config(Some(
        r#"{"schema":"nexa.ui.state-fixture/v1","component":"Counter","states":{"count":10}}"#,
    ));
    let artifact = PreviewSession::compile(COUNTER, config).unwrap().render(1);
    let mut nodes = Vec::new();
    walk(artifact.root.as_ref().unwrap(), &mut nodes);
    assert!(!nodes.is_empty());
    for (kind, _, props) in &nodes {
        let expected: Vec<String> = schema
            .iter()
            .find(|(name, _)| *name == *kind)
            .unwrap_or_else(|| panic!("built-in `{kind}` must be in the schema"))
            .1
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        let actual: Vec<String> = props.iter().map(|(n, _)| n.clone()).collect();
        assert_eq!(
            actual, expected,
            "props of `{kind}` must match the Builtins schema order"
        );
    }
}

#[test]
fn artifacts_carry_frames_and_read_only_inspector_snapshots() {
    let config = counter_config(Some(
        r#"{"schema":"nexa.ui.state-fixture/v1","component":"Counter","states":{"count":10}}"#,
    ));
    let artifact = PreviewSession::compile(COUNTER, config).unwrap().render(1);
    // The frame shows the rendered surface (text, button labels).
    assert!(artifact.frame.contains("hi"), "frame: {}", artifact.frame);
    assert!(artifact.frame.contains("[+]"), "frame: {}", artifact.frame);
    // The inspector snapshot is the read-only v1 document reflecting state.
    let inspector = artifact.inspector.to_json_string();
    assert!(inspector.contains("nexa.ui.state-inspector/v1"));
    assert!(inspector.contains("read-only"));
    assert!(inspector.contains("\"count\""));
    assert!(inspector.contains("\"value\":10"), "inspector: {inspector}");
}

#[test]
fn frames_and_inspector_snapshots_are_byte_identical_across_runs() {
    let config = counter_config(Some(
        r#"{"schema":"nexa.ui.state-fixture/v1","component":"Counter","states":{"count":10}}"#,
    ));
    let run = || {
        PreviewSession::compile(COUNTER, config.clone())
            .unwrap()
            .render(1)
    };
    let a = run();
    let b = run();
    assert_eq!(a.frame, b.frame);
    assert_eq!(a.inspector.to_json_string(), b.inspector.to_json_string());
}
