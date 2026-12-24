//! Phase 09 9J: Local headless mobile performance measurement test.
//!
//! Measures startup (TextPipeline init + initial frame), per-frame cost
//! (layout + scene + display list + semantics), and prints raw methodology
//! and numbers honestly. Does NOT claim Android/iOS device performance.

use std::collections::BTreeMap;
use std::time::Instant;

use nexa_ui::a11y::build_semantics;
use nexa_ui::layout::{
    Direction, LayoutMeasurements, Lu, NodeId, Size, TextMetrics, Viewport, layout_committed,
};
use nexa_ui::render::{build_scene, emit_display_list};
use nexa_ui::text::{FontScale, TextPipeline};
use nexa_ui::{Context, Key, Node, PropValue, UiRuntime};

fn build_sample_screen(rt: &mut UiRuntime, root: &Context) -> (Node, LayoutMeasurements) {
    let mut m = LayoutMeasurements::default();
    let mut kids = Vec::new();
    for i in 0..10 {
        kids.push(rt.element(
            &root.child(1, Key::index(i)),
            "Text",
            vec![("text".into(), PropValue::Str(format!("List item #{i}")))],
        ));
    }
    let btn = rt.element(
        &root.child(2, Key::none()),
        "Button",
        vec![("label".into(), PropValue::Str("Submit".into()))],
    );
    let tf_ctx = root.child(3, Key::none());
    let tf = rt.element(
        &tf_ctx,
        "TextField",
        vec![
            ("value".into(), PropValue::Str(String::new())),
            ("placeholder".into(), PropValue::Str("Input".into())),
        ],
    );
    let _ = m.set_intrinsic_size(
        NodeId::from_context(&tf_ctx),
        Size::new(Lu::from_dp(200.0).unwrap(), Lu::from_dp(40.0).unwrap()),
    );
    kids.push(btn);
    kids.push(tf);
    let tree = rt.element(
        &root.child(0, Key::none()),
        "Column",
        vec![("children".into(), PropValue::Nodes(kids))],
    );
    (tree, m)
}

#[test]
fn measure_headless_mobile_startup_and_frame_cost() {
    let t_start = Instant::now();
    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled pipeline");
    let t_pipeline = t_start.elapsed();

    let mut rt = UiRuntime::new();
    let root = Context::root();
    let (tree, m) = build_sample_screen(&mut rt, &root);
    let vp = Viewport {
        width: Lu::from_dp(360.0).unwrap(),
        height: Lu::from_dp(640.0).unwrap(),
        direction: Direction::Ltr,
        metrics: pipeline.metrics_id().clone(),
    };

    // Initial frame (cold).
    let t_frame0 = Instant::now();
    let ir0 = layout_committed(&tree, vp.clone(), &pipeline, &m).unwrap();
    let scene0 = build_scene(&tree, &ir0, &BTreeMap::new(), Direction::Ltr).unwrap();
    let dl0 = emit_display_list(&scene0, None);
    let sem0 = build_semantics(&tree, &ir0, Direction::Ltr, None, pipeline.metrics_id());
    let t_cold_frame = t_frame0.elapsed();

    assert!(!dl0.commands.is_empty());
    assert_eq!(sem0.root.children.len(), 12);

    // Warm-up (10 iterations).
    for _ in 0..10 {
        let ir = layout_committed(&tree, vp.clone(), &pipeline, &m).unwrap();
        let scene = build_scene(&tree, &ir, &BTreeMap::new(), Direction::Ltr).unwrap();
        let _dl = emit_display_list(&scene, None);
        let _sem = build_semantics(&tree, &ir, Direction::Ltr, None, pipeline.metrics_id());
    }

    // Measure 100 iterations.
    let iters = 100u32;
    let t_loop = Instant::now();
    for _ in 0..iters {
        let ir = layout_committed(&tree, vp.clone(), &pipeline, &m).unwrap();
        let scene = build_scene(&tree, &ir, &BTreeMap::new(), Direction::Ltr).unwrap();
        let _dl = emit_display_list(&scene, None);
        let _sem = build_semantics(&tree, &ir, Direction::Ltr, None, pipeline.metrics_id());
    }
    let total_loop = t_loop.elapsed();
    let avg_us = total_loop.as_micros() / u128::from(iters);

    eprintln!("9J_PERF pipeline_init_us={}", t_pipeline.as_micros());
    eprintln!("9J_PERF cold_frame_us={}", t_cold_frame.as_micros());
    eprintln!(
        "9J_PERF warm_frame_avg_us={avg_us} (iters={iters}, total_us={})",
        total_loop.as_micros()
    );
    eprintln!("9J_PERF display_list_cmds={}", dl0.commands.len());
}
