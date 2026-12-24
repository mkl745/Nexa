//! Reproducible, headless Phase 10.5j UI/runtime workload.
//!
//! This measures Rust-side UI construction, reactive scheduling, layout,
//! scene/display-list generation, and accessibility IR. It does not measure
//! Android Canvas rasterization, GPU work, ART, or a device's frame loop.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::hint::black_box;
use std::process::ExitCode;
use std::time::Instant;

use nexa_ui::a11y::{SemanticsIr, build_semantics};
use nexa_ui::layout::{
    Direction, LayoutIr, LayoutMeasurements, Lu, NodeId, Size, TextMetrics, Viewport,
    layout_committed,
};
use nexa_ui::render::{DisplayList, Scene, build_scene, emit_display_list};
use nexa_ui::text::{FontScale, TextPipeline};
use nexa_ui::{Context, Key, Node, PropValue, UiRuntime};

const TEXT_ROWS: usize = 10;
const SCHEDULE_CHILDREN: usize = 32;
const SCREEN_NODE_COUNT: usize = TEXT_ROWS + 3; // Column + Text rows + Button + TextField.
const SCREEN_CHILD_COUNT: usize = TEXT_ROWS + 2;
const SCHEMA: &str = "nexa.phase10_5j.ui-bench/v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Startup,
    Frames,
}

#[derive(Clone, Copy, Debug)]
struct Options {
    mode: Mode,
    warmup: usize,
    iterations: usize,
}

fn main() -> ExitCode {
    let main_started = Instant::now();
    let options = match parse_options(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("error: {message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };

    let startup = match initialize_and_render() {
        Ok(startup) => startup,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
    };
    let main_to_first_frame_ns = main_started.elapsed().as_nanos();

    let measurements = if options.mode == Mode::Frames {
        match measure_frames(&startup, options) {
            Ok(measurements) => measurements,
            Err(message) => {
                eprintln!("error: {message}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        Vec::new()
    };

    println!(
        "{}",
        json_document(options, &startup, main_to_first_frame_ns, &measurements)
    );
    ExitCode::SUCCESS
}

const USAGE: &str = "nexa-ui-perf [--mode startup|frames] [--warmup N] [--iterations N]\n\n\
  startup  initialize a fresh headless runtime and emit its first display list (default)\n\
  frames   also measure screen construction, schedule, layout, scene, display list,\n\
           accessibility IR, and the combined headless frame pipeline\n\
  --warmup N      discarded operation iterations per benchmark (default 5)\n\
  --iterations N  measured operation iterations per benchmark (default 100)";

fn parse_options(arguments: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut mode = Mode::Startup;
    let mut warmup = 5usize;
    let mut iterations = 100usize;
    let mut arguments = arguments;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--mode" => {
                mode = match arguments
                    .next()
                    .ok_or_else(|| "--mode requires startup or frames".to_string())?
                    .as_str()
                {
                    "startup" => Mode::Startup,
                    "frames" => Mode::Frames,
                    other => return Err(format!("unsupported mode `{other}`")),
                };
            }
            "--warmup" => {
                warmup = parse_positive_or_zero("--warmup", arguments.next(), true)?;
            }
            "--iterations" => {
                iterations = parse_positive_or_zero("--iterations", arguments.next(), false)?;
            }
            "--help" | "-h" => return Err("help requested".into()),
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    Ok(Options {
        mode,
        warmup,
        iterations,
    })
}

fn parse_positive_or_zero(
    name: &str,
    value: Option<String>,
    allow_zero: bool,
) -> Result<usize, String> {
    let value = value.ok_or_else(|| format!("{name} requires a number"))?;
    let parsed = value
        .parse::<usize>()
        .map_err(|_| format!("{name} expects a non-negative integer"))?;
    if !allow_zero && parsed == 0 {
        return Err(format!("{name} must be at least 1"));
    }
    Ok(parsed)
}

struct Startup {
    pipeline: TextPipeline,
    runtime: UiRuntime,
    tree: Node,
    layout_measurements: LayoutMeasurements,
    viewport: Viewport,
    layout: LayoutIr,
    scene: Scene,
    display_list: DisplayList,
    semantics: SemanticsIr,
    pipeline_init_ns: u128,
    tree_build_ns: u128,
    first_frame_ns: u128,
}

type FrameArtifacts = (LayoutIr, Scene, DisplayList, SemanticsIr);

fn initialize_and_render() -> Result<Startup, String> {
    let pipeline_started = Instant::now();
    let pipeline = TextPipeline::bundled(FontScale::One)
        .map_err(|error| format!("bundled TextPipeline initialization failed: {error}"))?;
    let pipeline_init_ns = pipeline_started.elapsed().as_nanos();

    let runtime = UiRuntime::new();
    let root = Context::root();
    let tree_started = Instant::now();
    let (tree, layout_measurements) = build_sample_screen(&runtime, &root);
    let tree_build_ns = tree_started.elapsed().as_nanos();
    let viewport = sample_viewport(&pipeline);

    let frame_started = Instant::now();
    let (layout, scene, display_list, semantics) =
        frame_once_parts(&tree, &viewport, &pipeline, &layout_measurements)?;
    let first_frame_ns = frame_started.elapsed().as_nanos();

    if tree.count() != SCREEN_NODE_COUNT {
        return Err(format!(
            "sample screen tree has {} nodes, expected {SCREEN_NODE_COUNT}",
            tree.count()
        ));
    }
    if display_list.commands.is_empty() {
        return Err("initial display list unexpectedly has no commands".into());
    }
    if semantics.root.children.len() != SCREEN_CHILD_COUNT {
        return Err(format!(
            "initial semantics has {} root children, expected {SCREEN_CHILD_COUNT}",
            semantics.root.children.len()
        ));
    }

    Ok(Startup {
        pipeline,
        runtime,
        tree,
        layout_measurements,
        viewport,
        layout,
        scene,
        display_list,
        semantics,
        pipeline_init_ns,
        tree_build_ns,
        first_frame_ns,
    })
}

fn frame_once(startup: &Startup) -> Result<FrameArtifacts, String> {
    frame_once_parts(
        &startup.tree,
        &startup.viewport,
        &startup.pipeline,
        &startup.layout_measurements,
    )
}

fn frame_once_parts(
    tree: &Node,
    viewport: &Viewport,
    pipeline: &TextPipeline,
    measurements: &LayoutMeasurements,
) -> Result<FrameArtifacts, String> {
    let layout = layout_committed(tree, viewport.clone(), pipeline, measurements)
        .map_err(|error| format!("layout failed: {error:?}"))?;
    let scene = build_scene(tree, &layout, &BTreeMap::new(), Direction::Ltr)
        .map_err(|error| format!("scene build failed: {error:?}"))?;
    let display_list = emit_display_list(&scene, None);
    let semantics = build_semantics(tree, &layout, Direction::Ltr, None, pipeline.metrics_id());
    Ok((layout, scene, display_list, semantics))
}

fn sample_viewport(pipeline: &TextPipeline) -> Viewport {
    Viewport {
        width: Lu::from_dp(360.0).expect("fixed viewport width is valid"),
        height: Lu::from_dp(640.0).expect("fixed viewport height is valid"),
        direction: Direction::Ltr,
        metrics: pipeline.metrics_id().clone(),
    }
}

fn build_sample_screen(runtime: &UiRuntime, root: &Context) -> (Node, LayoutMeasurements) {
    let mut measurements = LayoutMeasurements::default();
    let mut children = Vec::with_capacity(SCREEN_CHILD_COUNT);
    for index in 0..TEXT_ROWS {
        children.push(runtime.element(
            &root.child(1, Key::index(index as u64)),
            "Text",
            vec![("text".into(), PropValue::Str(format!("List item #{index}")))],
        ));
    }
    children.push(runtime.element(
        &root.child(2, Key::none()),
        "Button",
        vec![("label".into(), PropValue::Str("Submit".into()))],
    ));

    let text_field_context = root.child(3, Key::none());
    children.push(runtime.element(
        &text_field_context,
        "TextField",
        vec![
            ("value".into(), PropValue::Str(String::new())),
            ("placeholder".into(), PropValue::Str("Input".into())),
        ],
    ));
    measurements
        .set_intrinsic_size(
            NodeId::from_context(&text_field_context),
            Size::new(
                Lu::from_dp(200.0).expect("fixed text-field width is valid"),
                Lu::from_dp(40.0).expect("fixed text-field height is valid"),
            ),
        )
        .expect("fixed intrinsic size is valid");

    let tree = runtime.element(
        root,
        "Column",
        vec![("children".into(), PropValue::Nodes(children))],
    );
    (tree, measurements)
}

#[derive(Clone, Copy)]
struct Batch {
    iterations: usize,
    total_ns: u128,
}

fn measure_batch<T>(iterations: usize, mut operation: impl FnMut() -> T) -> Batch {
    let started = Instant::now();
    for _ in 0..iterations {
        black_box(operation());
    }
    Batch {
        iterations,
        total_ns: started.elapsed().as_nanos(),
    }
}

struct ScheduleWorkload {
    runtime: UiRuntime,
    root_context: Context,
    shared_state: nexa_ui::State<u64>,
}

fn build_schedule_workload() -> Result<ScheduleWorkload, String> {
    let mut runtime = UiRuntime::new();
    let root_context = Context::root();
    let shared_state = runtime.state_slot(&root_context, 0, || 0u64);
    let child_contexts: Vec<Context> = (0..SCHEDULE_CHILDREN)
        .map(|index| root_context.child(index as u64 + 1, Key::index(index as u64)))
        .collect();

    for (index, context) in child_contexts.iter().cloned().enumerate() {
        let child_state = shared_state.clone();
        runtime.component_register(&context, move |runtime, context| {
            runtime.render_begin(context);
            let state_value = child_state.get();
            let node = runtime.element(
                context,
                "Text",
                vec![(
                    "text".into(),
                    PropValue::Str(format!("Component {index}: {state_value}")),
                )],
            );
            runtime.render_commit(context);
            Some(node)
        });
    }

    let root_state = shared_state.clone();
    runtime.component_register(&root_context, move |runtime, context| {
        runtime.render_begin(context);
        let _root_value = root_state.get();
        let mut children = Vec::with_capacity(SCHEDULE_CHILDREN);
        for child_context in &child_contexts {
            let child = runtime.render_component(child_context)?;
            children.push(child);
        }
        let node = runtime.element(
            context,
            "Column",
            vec![("children".into(), PropValue::Nodes(children))],
        );
        runtime.render_commit(context);
        Some(node)
    });

    let root_node = runtime
        .render_component(&root_context)
        .ok_or_else(|| "scheduler workload root render failed".to_string())?;
    if root_node.count() != SCHEDULE_CHILDREN + 1 {
        return Err(format!(
            "scheduler workload has {} nodes, expected {}",
            root_node.count(),
            SCHEDULE_CHILDREN + 1
        ));
    }
    runtime.tree_set_root(&root_context, root_node);
    shared_state.set(1);
    let schedule = runtime.schedule_compute();
    if schedule.as_slice() != [root_context.clone()] {
        return Err(format!(
            "scheduler produced {} top-level entries, expected exactly one root entry",
            schedule.len()
        ));
    }
    if runtime.dependency_reader_count(shared_state.state_id()) != SCHEDULE_CHILDREN + 1 {
        return Err(format!(
            "scheduler workload has {} shared-state readers, expected {}",
            runtime.dependency_reader_count(shared_state.state_id()),
            SCHEDULE_CHILDREN + 1
        ));
    }
    Ok(ScheduleWorkload {
        runtime,
        root_context,
        shared_state,
    })
}

fn measure_frames(
    startup: &Startup,
    options: Options,
) -> Result<Vec<(&'static str, Batch)>, String> {
    let mut workload = build_schedule_workload()?;
    let empty_paint = BTreeMap::new();

    for iteration in 0..options.warmup {
        black_box(build_sample_screen(&startup.runtime, &Context::root()));
        black_box(
            layout_committed(
                &startup.tree,
                startup.viewport.clone(),
                &startup.pipeline,
                &startup.layout_measurements,
            )
            .map_err(|error| format!("warm-up layout failed: {error:?}"))?,
        );
        black_box(
            build_scene(&startup.tree, &startup.layout, &empty_paint, Direction::Ltr)
                .map_err(|error| format!("warm-up scene build failed: {error:?}"))?,
        );
        black_box(emit_display_list(&startup.scene, None));
        black_box(build_semantics(
            &startup.tree,
            &startup.layout,
            Direction::Ltr,
            None,
            startup.pipeline.metrics_id(),
        ));
        let warm_state = iteration as u64 + 2;
        workload.shared_state.set(warm_state);
        black_box(workload.runtime.schedule_compute());
        let _ = workload.runtime.dirty_take(&workload.root_context);
        workload.shared_state.set(warm_state + 1);
        if workload.runtime.schedule_execute() != 1 {
            return Err("scheduler warm-up did not render its root component".into());
        }
        black_box(frame_once(startup)?);
    }

    let screen_tree = measure_batch(options.iterations, || {
        build_sample_screen(&startup.runtime, &Context::root())
    });

    // Keep the same dirty dependency snapshot across this batch. schedule_compute
    // is specified to be pure, so repeated inspection is representative and
    // excludes setup/dirty-bit mutation from its timed interval.
    workload.shared_state.set(options.warmup as u64 + 3);
    let schedule_compute =
        measure_batch(options.iterations, || workload.runtime.schedule_compute());
    if !workload.runtime.dirty_is_dirty(&workload.root_context) {
        return Err("schedule_compute unexpectedly consumed the dirty owner".into());
    }
    let _ = workload.runtime.dirty_take(&workload.root_context);

    let state_write_and_schedule_execute = measure_batch(options.iterations, || {
        workload.shared_state.set(17);
        workload.runtime.schedule_execute()
    });
    if state_write_and_schedule_execute.iterations > 0
        && !workload
            .runtime
            .tree_root()
            .is_some_and(|node| node.count() == SCHEDULE_CHILDREN + 1)
    {
        return Err("scheduled root tree changed its expected node count".into());
    }

    let layout_committed_batch = measure_batch(options.iterations, || {
        layout_committed(
            &startup.tree,
            startup.viewport.clone(),
            &startup.pipeline,
            &startup.layout_measurements,
        )
        .expect("sample layout remains valid")
    });
    let build_scene_batch = measure_batch(options.iterations, || {
        build_scene(&startup.tree, &startup.layout, &empty_paint, Direction::Ltr)
            .expect("sample scene remains valid")
    });
    let emit_display_list_batch = measure_batch(options.iterations, || {
        emit_display_list(&startup.scene, None)
    });
    let build_semantics_batch = measure_batch(options.iterations, || {
        build_semantics(
            &startup.tree,
            &startup.layout,
            Direction::Ltr,
            None,
            startup.pipeline.metrics_id(),
        )
    });
    let frame_pipeline_batch = measure_batch(options.iterations, || {
        frame_once(startup).expect("sample frame remains valid")
    });

    Ok(vec![
        ("screen_tree_build", screen_tree),
        ("schedule_compute", schedule_compute),
        (
            "state_write_and_schedule_execute",
            state_write_and_schedule_execute,
        ),
        ("layout_committed", layout_committed_batch),
        ("build_scene", build_scene_batch),
        ("emit_display_list", emit_display_list_batch),
        ("build_semantics", build_semantics_batch),
        ("headless_frame_pipeline", frame_pipeline_batch),
    ])
}

fn json_document(
    options: Options,
    startup: &Startup,
    main_to_first_frame_ns: u128,
    measurements: &[(&'static str, Batch)],
) -> String {
    let mode = match options.mode {
        Mode::Startup => "startup",
        Mode::Frames => "frames",
    };
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let mut output = String::new();
    let _ = write!(
        output,
        "{{\"schema\":\"{SCHEMA}\",\"mode\":\"{mode}\",\"build_profile\":\"{profile}\",\
         \"warmup_iterations\":{},\"measured_iterations\":{},\
         \"workload\":{{\"viewport_dp\":[360,640],\"direction\":\"ltr\",\
         \"text_rows\":{TEXT_ROWS},\"screen_children\":{SCREEN_CHILD_COUNT},\
         \"screen_nodes\":{SCREEN_NODE_COUNT},\"schedule_components\":{},\
         \"shared_state_readers\":{},\"schedule_top_level_entries\":1}},\
         \"timings_ns\":{{\"text_pipeline_init\":{},\"screen_tree_build\":{},\
         \"initial_frame_layout_scene_display_list_semantics\":{},\
         \"main_to_first_frame\":{}}},\
         \"outputs\":{{\"display_list_commands\":{},\"semantic_root_children\":{},\
         \"schedule_child_nodes\":{}}},\"benchmarks\":{{",
        options.warmup,
        options.iterations,
        SCHEDULE_CHILDREN + 1,
        SCHEDULE_CHILDREN + 1,
        startup.pipeline_init_ns,
        startup.tree_build_ns,
        startup.first_frame_ns,
        main_to_first_frame_ns,
        startup.display_list.commands.len(),
        startup.semantics.root.children.len(),
        SCHEDULE_CHILDREN + 1,
    );
    for (index, (name, batch)) in measurements.iter().enumerate() {
        if index > 0 {
            output.push(',');
        }
        let _ = write!(
            output,
            "\"{name}\":{{\"iterations\":{},\"total_ns\":{}}}",
            batch.iterations, batch.total_ns
        );
    }
    output.push_str("}}");
    output
}

#[cfg(test)]
mod tests {
    use super::{Mode, parse_options};

    #[test]
    fn options_reject_zero_measured_iterations() {
        let args = ["--iterations", "0"].map(str::to_owned);
        assert!(parse_options(args.into_iter()).is_err());
    }

    #[test]
    fn options_allow_zero_warmup_and_select_frames() {
        let args = ["--mode", "frames", "--warmup", "0", "--iterations", "3"].map(str::to_owned);
        let options = parse_options(args.into_iter()).expect("valid options");
        assert_eq!(options.mode, Mode::Frames);
        assert_eq!(options.warmup, 0);
        assert_eq!(options.iterations, 3);
    }
}
