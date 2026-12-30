//! Host-side (Leg B) verification of the frame artifact: determinism,
//! committed-fixture byte identity, fail-closed validation, and the
//! metrics-identity gate. Runs on the host toolchain — no wasm required.

use std::path::PathBuf;

use nxr_web::artifact::{ArtifactError, check_metrics_id, parse_and_validate};
use nxr_web::fixtures::{ALL, Scenario, build_scenario};
use nxr_web::frame::{artifact_len, build_frame_artifact, frame, last_error, set_scenario};

fn fixture_bytes(stem: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/web/fixtures")
        .join(format!("{stem}.json"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

#[test]
fn every_scenario_builds_and_validates() {
    for scenario in ALL {
        let artifact = build_frame_artifact(scenario, 0)
            .unwrap_or_else(|e| panic!("{} builds: {e}", scenario.fixture_stem()));
        let view = parse_and_validate(&artifact)
            .unwrap_or_else(|e| panic!("{} validates: {e}", scenario.fixture_stem()));
        assert_eq!(
            view.list_version,
            if scenario == Scenario::V2TransformOpacity {
                2
            } else {
                1
            }
        );
        assert!(view.metrics_id.starts_with("nexa-hb/1:"));
        assert!(view.theme_tokens > 0);
    }
}

#[test]
fn committed_fixtures_are_byte_identical_to_regeneration() {
    for scenario in ALL {
        let artifact = build_frame_artifact(scenario, 0).expect("fixture builds");
        let committed = fixture_bytes(scenario.fixture_stem());
        assert_eq!(
            committed,
            artifact,
            "fixture {} drifted; regenerate with `cargo run -p nxr-web --example dump_fixtures`",
            scenario.fixture_stem()
        );
    }
}

#[test]
fn artifact_is_deterministic_across_calls() {
    for scenario in ALL {
        let a = build_frame_artifact(scenario, 0).expect("first");
        let b = build_frame_artifact(scenario, 0).expect("second");
        assert_eq!(a, b, "{} is not deterministic", scenario.fixture_stem());
    }
}

#[test]
fn draw_text_fixture_carries_the_section_6_5_payload() {
    let artifact = build_frame_artifact(Scenario::DrawText, 0).expect("builds");
    assert!(artifact.contains("\"cmd\":\"draw_text\""));
    assert!(artifact.contains("\"lines\":[{\"baseline_y\":"));
    assert!(artifact.contains("\"glyphs\":[{\"id\":"));
    assert!(artifact.contains("\"cluster\":"));
    assert!(artifact.contains("\"size_lu\":1024"));
    assert!(artifact.contains("\"span\":[0,5]"));
    let view = parse_and_validate(&artifact).expect("validates");
    assert_eq!(view.draw_text_count, 1);
    assert_eq!(view.face_count, 10);
}

#[test]
fn artifact_embeds_the_bundled_faces_and_ofl_text() {
    let artifact = build_frame_artifact(Scenario::FillRect, 0).expect("builds");
    let root = nxr_web::json::parse(&artifact).expect("artifact parses");
    let root = root.as_obj().expect("artifact is an object");
    let faces = root
        .iter()
        .find(|(k, _)| k == "faces")
        .map(|(_, v)| v)
        .expect("faces payload")
        .as_arr()
        .expect("faces is an array");
    assert_eq!(faces.len(), 10);
    let mut slots = Vec::with_capacity(faces.len());
    for (index, entry) in faces.iter().enumerate() {
        let obj = entry.as_obj().expect("face entry is an object");
        let get = |key: &str| &obj.iter().find(|(k, _)| k == key).expect("key").1;
        assert_eq!(get("index").as_int().expect("index"), index as i64);
        slots.push(get("slot").as_str().expect("slot").to_owned());
        let sha = get("sha256").as_str().expect("sha256");
        assert_eq!(sha.len(), 64);
        assert!(
            sha.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        );
        let bytes = get("bytes").as_str().expect("bytes");
        assert!(nxr_web::faces::base64_decode_ok(bytes));
        assert!(!get("family").as_str().expect("family").is_empty());
    }
    assert_eq!(
        slots,
        [
            "sans-latin",
            "sans-latin",
            "sans-arabic",
            "sans-arabic",
            "sans-hebrew",
            "sans-hebrew",
            "sans-devanagari",
            "sans-devanagari",
            "sans-thai",
            "sans-thai"
        ]
    );
    let license = root
        .iter()
        .find(|(k, _)| k == "faces_license")
        .map(|(_, v)| v)
        .and_then(|v| v.as_str())
        .expect("faces_license");
    assert!(license.contains("SIL Open Font License"));
}

#[test]
fn ligature_fixture_carries_a_three_codepoint_ligature_cluster() {
    // "office": rustybuzz (HarfBuzz defaults, bundled Noto Sans) shapes the
    // bytes 1..4 ("ffi") as one ligature glyph; the engine's cluster map
    // leaves byte 4 for 'c'. The per-cluster painter draws the full cluster
    // string, so this fixture pins the byte layout the painter relies on.
    let committed = fixture_bytes("text-ligature");
    let root = nxr_web::json::parse(&committed).expect("parses");
    let root = root.as_obj().expect("object");
    let list = &root.iter().find(|(k, _)| k == "list").expect("list").1;
    let list = list.as_obj().expect("list object");
    let commands = list
        .iter()
        .find(|(k, _)| k == "commands")
        .expect("commands")
        .1
        .as_arr()
        .expect("commands array");
    let cmd = &commands[0];
    let cmd = cmd.as_obj().expect("command object");
    let get = |key: &str| &cmd.iter().find(|(k, _)| k == key).expect("key").1;
    assert_eq!(get("text").as_str().expect("text"), "office");
    assert_eq!(get("size_lu").as_int().expect("size_lu"), 1024);
    let lines = get("lines").as_arr().expect("lines");
    assert_eq!(lines.len(), 1);
    let line = lines[0].as_obj().expect("line object");
    let runs = &line.iter().find(|(k, _)| k == "runs").expect("runs").1;
    let run = &runs.as_arr().expect("runs array")[0];
    let run = run.as_obj().expect("run object");
    let span = &run.iter().find(|(k, _)| k == "span").expect("span").1;
    let span = span.as_arr().expect("span array");
    assert_eq!(span[0].as_int().expect("span start"), 0);
    assert_eq!(span[1].as_int().expect("span end"), 6);
    let glyphs = &run.iter().find(|(k, _)| k == "glyphs").expect("glyphs").1;
    let glyphs = glyphs.as_arr().expect("glyphs array");
    assert_eq!(glyphs.len(), 4, "o + ffi ligature + c + e");
    let clusters: Vec<i64> = glyphs
        .iter()
        .map(|g| {
            g.as_obj()
                .expect("glyph object")
                .iter()
                .find(|(k, _)| k == "cluster")
                .expect("cluster")
                .1
                .as_int()
                .expect("cluster int")
        })
        .collect();
    assert_eq!(clusters, vec![0, 1, 4, 5], "ligature covers bytes 1..4");
}

#[test]
fn text_placeholder_fixture_has_fail_closed_reason() {
    let artifact = build_frame_artifact(Scenario::TextPlaceholder, 0).expect("builds");
    assert!(artifact.contains("\"cmd\":\"text_placeholder\""));
    assert!(artifact.contains("\"reason\":\"no shaped text binding\""));
}

#[test]
fn unknown_command_is_rejected() {
    let artifact = build_frame_artifact(Scenario::FillRect, 0).expect("builds");
    let tampered = artifact.replacen("\"cmd\":\"fill_rect\"", "\"cmd\":\"warp_grid\"", 1);
    let error = parse_and_validate(&tampered).unwrap_err();
    assert!(matches!(error, ArtifactError::Structural(ref m) if m.contains("warp_grid")));
}

#[test]
fn float_tokens_are_rejected() {
    let artifact = build_frame_artifact(Scenario::FillRect, 0).expect("builds");
    let tampered = artifact.replacen("\"frame\":0,", "\"frame\":0.5,", 1);
    let error = parse_and_validate(&tampered).unwrap_err();
    assert!(matches!(error, ArtifactError::Json(ref e) if e.message.contains("floating-point")));
}

#[test]
fn v2_scopes_validate_and_v1_rejects_v2_commands() {
    let artifact = build_frame_artifact(Scenario::V2TransformOpacity, 0).expect("builds");
    let view = parse_and_validate(&artifact).expect("v2 validates");
    assert_eq!(view.list_version, 2);

    let v1 = build_frame_artifact(Scenario::FillRect, 0).expect("builds");
    // Splice a v2 command into a v1 list: validation must refuse it.
    let tampered = v1.replacen(
        "\"commands\":[{",
        "\"commands\":[{\"cmd\":\"push_opacity\",\"node\":\"n\",\"opacity_permille\":500},{",
        1,
    );
    let error = parse_and_validate(&tampered).unwrap_err();
    assert!(matches!(error, ArtifactError::Structural(ref m) if m.contains("list_version 1")));
}

#[test]
fn unbalanced_scopes_are_rejected() {
    let artifact = build_frame_artifact(Scenario::V2TransformOpacity, 0).expect("builds");
    // Remove the first whole pop_opacity command object plus one separating
    // comma; the remaining list has one unclosed opacity scope.
    let needle = "{\"cmd\":\"pop_opacity\"";
    let start = artifact.find(needle).expect("pop_opacity present");
    let end = artifact[start..]
        .find('}')
        .map(|i| start + i + 1)
        .expect("command end");
    let mut end2 = end;
    if artifact[end2..].starts_with(',') {
        end2 += 1;
    }
    let tampered = format!("{}{}", &artifact[..start], &artifact[end2..]);
    assert!(tampered.len() < artifact.len());
    let error = parse_and_validate(&tampered).unwrap_err();
    assert!(
        matches!(error, ArtifactError::Structural(ref m) if m.contains("opacity")),
        "expected opacity-scope balance error, got {error:?}"
    );
}

#[test]
fn metrics_id_mismatch_refuses_the_frame() {
    let artifact = build_frame_artifact(Scenario::FillRect, 0).expect("builds");
    // Both occurrences (viewport + the draw_text command) carry the same
    // identity; rewriting them consistently keeps the artifact structurally
    // valid so the identity gate — not the structural validator — is what
    // fires (RA §7.1 `MetricsIdMismatch` posture).
    let tampered = artifact.replacen(
        "\"metrics_id\":\"nexa-hb/1:",
        "\"metrics_id\":\"nexa-hb/1:deadbeef",
        2,
    );
    assert_ne!(tampered, artifact, "two occurrences must be rewritten");
    let error = check_metrics_id(
        // What the engine built the scene with:
        &build_scenario(Scenario::FillRect).list.viewport.metrics_id,
        &tampered,
    )
    .unwrap_err();
    assert!(matches!(error, ArtifactError::MetricsIdMismatch { .. }));
}

#[test]
fn draw_text_metrics_mismatch_is_refused_before_the_painter() {
    let artifact = build_frame_artifact(Scenario::DrawText, 0).expect("builds");
    // Tamper only the draw_text command's metrics_id (its occurrence follows
    // the viewport's in the canonical byte order). The artifact-internal
    // gate (ADR-0060 amendment §4(ii)) refuses the frame.
    let viewport_at = artifact
        .find("\"metrics_id\":\"nexa-hb/1:")
        .expect("viewport id");
    let cmd_at = artifact[viewport_at + 1..]
        .find("\"metrics_id\":\"nexa-hb/1:")
        .map(|i| viewport_at + 1 + i)
        .expect("draw_text id");
    let tampered = format!(
        "{}deadbeef{}",
        &artifact[..cmd_at + "\"metrics_id\":\"nexa-hb/1:".len()],
        &artifact[cmd_at + "\"metrics_id\":\"nexa-hb/1:".len()..]
    );
    let error = parse_and_validate(&tampered).unwrap_err();
    assert!(
        matches!(error, ArtifactError::Structural(ref m) if m.contains("draw_text metrics_id"))
    );
}

#[test]
fn frame_publish_path_is_fail_visible_on_unknown_scenario() {
    // Uses the thread-local path the wasm export uses.
    set_scenario(9999);
    assert!(last_error().contains("unknown scenario id 9999"));
    // No scenario is selected: frame() refuses and says so.
    assert!(!frame(0));
    assert_eq!(artifact_len(), 0);
    // A valid selection recovers and publishes bytes.
    set_scenario(Scenario::FillRect.id());
    assert!(frame(0));
    assert!(artifact_len() > 0);
}

#[test]
fn committed_fixture_set_matches_registered_scenarios() {
    // Guards against fixture/example drift: every scenario has exactly one
    // committed fixture and vice versa.
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/web/fixtures");
    let mut committed: Vec<String> = std::fs::read_dir(&dir)
        .expect("fixtures dir")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    committed.sort();
    let mut expected: Vec<String> = ALL
        .iter()
        .map(|s| format!("{}.json", s.fixture_stem()))
        .collect();
    expected.sort();
    assert_eq!(committed, expected);
}

/// CJK + emoji never reach the web painter: the bundled shaper refuses
/// unsupported characters with a typed error (§9E TXT-R-08), so the
/// fail-closed contract for out-of-subset scripts is enforced at the engine.
/// The painter's script-agnostic fail-closed (impl-1 fails every draw_text)
/// is pinned separately in `tests/web/painter.test.mjs`.
#[test]
fn cjk_and_emoji_fail_closed_before_they_reach_the_painter() {
    use nexa_ui::layout::{TextDirection, TextMetrics, TextRequest, TextRole};
    use nexa_ui::text::{FontScale, TextPipeline, TextShapeError};

    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled pipeline");
    for bad in ["你好", "\u{1F44B}", "世界 👋"] {
        let error = pipeline
            .shape(TextRequest {
                utf8: bad,
                role: TextRole::Body,
                direction: TextDirection::Ltr,
                max_width: None,
                metrics: pipeline.metrics_id(),
            })
            .expect_err("unsupported characters must refuse to shape");
        match error {
            TextShapeError::UnsupportedCharacter(_) | TextShapeError::UnsupportedControl(_) => {}
            other => panic!("unexpected error for {bad:?}: {other:?}"),
        }
        let label = error.placeholder_label().expect("TXT-R-08 label");
        assert!(label.starts_with("unsupported text"), "label: {label}");
    }
}

// --- Semantics projection (13D-impl-4; design §9; ADR-0058 amendment §1) ---

fn collect_focused<'j>(node: &'j nxr_web::json::Json, out: &mut Vec<&'j str>) {
    let obj = node.as_obj().expect("semantics node is an object");
    let get = |key: &str| {
        obj.iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
            .unwrap_or_else(|| panic!("semantics node missing `{key}`"))
    };
    let state = get("state").as_obj().expect("state is an object");
    let focused = state
        .iter()
        .find(|(k, _)| k == "focused")
        .map(|(_, v)| v)
        .expect("state has `focused`");
    if matches!(focused, nxr_web::json::Json::Bool(true)) {
        out.push(get("role").as_str().expect("role is a string"));
    }
    for child in get("children").as_arr().expect("children is an array") {
        collect_focused(child, out);
    }
}

fn focused_roles(artifact: &str) -> Vec<String> {
    let root = nxr_web::json::parse(artifact).expect("artifact parses");
    let root = root.as_obj().expect("artifact is an object");
    let semantics = root
        .iter()
        .find(|(k, _)| k == "semantics")
        .map(|(_, v)| v)
        .expect("semantics key present")
        .as_obj()
        .expect("semantics is an object")
        .to_vec();
    let root_node = semantics
        .iter()
        .find(|(k, _)| k == "root")
        .map(|(_, v)| v)
        .expect("semantics has `root`");
    let mut out = Vec::new();
    collect_focused(root_node, &mut out);
    out.into_iter().map(str::to_owned).collect()
}

#[test]
fn every_scenario_carries_the_semantics_projection() {
    for scenario in ALL {
        let artifact = build_frame_artifact(scenario, 0).expect("builds");
        assert!(
            artifact.contains(
                ",\"semantics\":{\"version\":1,\"layout_version\":1,\"viewport_dir\":\"ltr\","
            ),
            "{}: artifact must carry the engine semantics document",
            scenario.fixture_stem()
        );
        let view = parse_and_validate(&artifact).expect("validates");
        assert!(
            view.semantics_node_count >= 1,
            "{}: at least one semantic node",
            scenario.fixture_stem()
        );
    }
}

#[test]
fn semantics_bytes_are_the_engines_canonical_json() {
    // No second serializer exists in this crate: the spliced bytes must be
    // exactly `SemanticsIr::to_json()` from the same build.
    let build = nxr_web::fixtures::build_scenario(Scenario::FocusIndicator);
    let artifact = build_frame_artifact(Scenario::FocusIndicator, 0).expect("builds");
    let spliced = format!("\"semantics\":{}", build.semantics.to_json());
    assert!(
        artifact.contains(&spliced),
        "artifact must splice the engine's canonical semantics bytes verbatim"
    );
}

#[test]
fn semantics_focus_state_matches_the_scenarios_initial_focus() {
    // FocusIndicator starts focused on its button; every other scenario
    // starts unfocused (fixtures keep the engine's §6.3 initial state).
    assert_eq!(
        focused_roles(&build_frame_artifact(Scenario::FocusIndicator, 0).expect("builds")),
        vec!["button".to_string()]
    );
    for scenario in ALL {
        if scenario == Scenario::FocusIndicator {
            continue;
        }
        assert_eq!(
            focused_roles(&build_frame_artifact(scenario, 0).expect("builds")),
            Vec::<String>::new(),
            "{}: starts unfocused",
            scenario.fixture_stem()
        );
    }
}

#[test]
fn semantics_tampering_fails_closed() {
    let artifact = build_frame_artifact(Scenario::FillRect, 0).expect("builds");
    // (a) missing key entirely — the spliced document is the last top-level
    // key, so strip it and re-close the object.
    let at = artifact.find(",\"semantics\":").expect("semantics present");
    let stripped = format!("{}}}", &artifact[..at]);
    let err = parse_and_validate(&stripped).expect_err("missing semantics must refuse the frame");
    assert!(
        format!("{err}").contains("semantics"),
        "error names the semantics key, got {err}"
    );
    // (b) unknown role outside the closed v1 vocabulary
    let bad = artifact.replace("\"role\":\"button\"", "\"role\":\"widget\"");
    parse_and_validate(&bad).expect_err("unknown role must fail closed");
    // (c) focused flag that is not a JSON boolean
    let bad = artifact.replace("\"focused\":false", "\"focused\":\"false\"");
    parse_and_validate(&bad).expect_err("non-boolean focused must fail closed");
    // (d) live regions are not in v0.1 — checked/expanded/busy must be null
    let bad = artifact.replace("\"checked\":null", "\"checked\":true");
    parse_and_validate(&bad).expect_err("non-null checked must fail closed");
    // (e) focus_order is null or a non-negative integer
    let bad = artifact.replace("\"focus_order\":0", "\"focus_order\":-1");
    parse_and_validate(&bad).expect_err("negative focus_order must fail closed");
    // (f) unsupported semantics version
    let bad = artifact.replace(
        "\"semantics\":{\"version\":1",
        "\"semantics\":{\"version\":2",
    );
    parse_and_validate(&bad).expect_err("semantics version 2 must fail closed");
}

#[test]
fn view_reports_semantics_node_and_diagnostic_counts() {
    let view =
        parse_and_validate(&build_frame_artifact(Scenario::FocusIndicator, 0).expect("builds"))
            .expect("validates");
    // container (root-anchor) + the button — two nodes, no diagnostics.
    assert_eq!(view.semantics_node_count, 2);
    assert_eq!(view.semantics_diagnostics_count, 0);
}
