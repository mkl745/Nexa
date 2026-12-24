//! Interpreter core tests: pure expressions, selected functions, structured
//! data, control flow, closures, deny-by-default extern calls, out-of-subset
//! diagnostics, and deterministic limit trips — all against real
//! front-end-compiled MIR.

use std::rc::Rc;

use nexa_ast::Surface;
use nexa_mir::{MirFnId, MirProgram};
use nexa_preview::interp::{Backend, ClosureVal, InterpCore, InterpError, Value};
use nexa_preview::limits::{Budgets, DEFAULT_BUDGETS, LimitCategory, LimitCounters};
use nexa_preview::mocks::{MockManifest, MockRegistry};
use nexa_sema::model::SourceUnit;
use nexa_source::SourceMap;

/// Full shared-front-end pipeline: parse → analyze_full → lower_to_hir →
/// verify_hir → lower_to_mir (the frozen boundary per ADR-0032).
fn compile(source: &str) -> Rc<MirProgram> {
    let mut sources = SourceMap::new();
    let file = sources.add_file("test.nx", source);
    let parsed = nexa_parser::parse(file, source, Surface::Mixed);
    assert!(
        parsed.diagnostics.is_empty(),
        "fixture must parse cleanly: {:?}",
        parsed.diagnostics
    );
    let unit = SourceUnit {
        file,
        module_path: Vec::new(),
        program: parsed.program,
    };
    let analysis = nexa_sema::analyze_full(vec![unit], &mut sources, Surface::Mixed);
    assert!(
        analysis.diagnostics.is_empty(),
        "fixture must analyze cleanly: {:?}",
        analysis.diagnostics
    );
    let (hir, hir_diags) = nexa_hir::lower_to_hir(&analysis);
    assert!(hir_diags.is_empty(), "HIR lowering: {hir_diags:?}");
    let verify_diags = nexa_hir::verify_hir(&hir);
    assert!(verify_diags.is_empty(), "HIR verify: {verify_diags:?}");
    let (mir, mir_diags) = nexa_mir::lower_to_mir(&hir);
    assert!(mir_diags.is_empty(), "MIR lowering: {mir_diags:?}");
    Rc::new(mir)
}

fn find_fn(program: &MirProgram, name: &str) -> MirFnId {
    program
        .functions
        .iter()
        .find(|f| f.source_name == name)
        .unwrap_or_else(|| {
            panic!(
                "fn `{name}` not found in {:#?}",
                program
                    .functions
                    .iter()
                    .map(|f| &f.source_name)
                    .collect::<Vec<_>>()
            )
        })
        .id
}

/// Recording backend: UI ops are recorded; extern calls are deny-by-default.
#[derive(Default)]
struct Recording {
    externs: Vec<String>,
}

impl Backend for Recording {
    fn ui_element(
        &mut self,
        _kind: &str,
        _ctx: &Value,
        _props: Vec<(String, Value)>,
    ) -> Result<Value, InterpError> {
        Ok(Value::Unit)
    }
    fn ui_context_child(
        &mut self,
        _ctx: &Value,
        _ordinal: u64,
        _key: &Value,
    ) -> Result<Value, InterpError> {
        Ok(Value::Unit)
    }
    fn ui_context_keyed(&mut self, _ctx: &Value, _key: &Value) -> Result<Value, InterpError> {
        Ok(Value::Unit)
    }
    fn ui_state_slot(&mut self, _ctx: &Value, _ordinal: u64) -> Result<(Value, bool), InterpError> {
        Ok((Value::State(1), true))
    }
    fn ui_state_init(&mut self, _state: &Value, _value: Value) -> Result<(), InterpError> {
        Ok(())
    }
    fn ui_state_get(&mut self, _state: &Value) -> Result<Value, InterpError> {
        Ok(Value::I64(0))
    }
    fn ui_state_set(&mut self, _state: &Value, _value: Value) -> Result<(), InterpError> {
        Ok(())
    }
    fn ui_state_replace(&mut self, _state: &Value, _value: Value) -> Result<Value, InterpError> {
        Ok(Value::I64(0))
    }
    fn ui_state_borrow(&mut self, _state: &Value) -> Result<Value, InterpError> {
        Ok(Value::Unit)
    }
    fn ui_state_update_read(&mut self, _state: &Value) -> Result<Value, InterpError> {
        Ok(Value::I64(0))
    }
    fn ui_state_update_commit(&mut self, _state: &Value, _value: Value) -> Result<(), InterpError> {
        Ok(())
    }
    fn ui_handler_new(&mut self, _closure: Rc<ClosureVal>) -> Result<Value, InterpError> {
        Ok(Value::Handler(1))
    }
    fn ui_handler_call(&mut self, _handle: u64, _payload: Vec<u8>) -> Result<(), InterpError> {
        Ok(())
    }
    fn ui_handler_clone(&mut self, handle: u64) -> Result<u64, InterpError> {
        Ok(handle)
    }
    fn ui_handler_release(&mut self, _handle: u64) -> Result<(), InterpError> {
        Ok(())
    }
    fn ui_hook(
        &mut self,
        _kind: u8,
        _ctx: &Value,
        _closure: Rc<ClosureVal>,
    ) -> Result<(), InterpError> {
        Ok(())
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
    fn extern_call(&mut self, symbol: &str, _args: &[Value]) -> Result<Value, InterpError> {
        self.externs.push(symbol.to_string());
        Err(InterpError::MockMiss(symbol.to_string()))
    }
    // `console` intentionally not overridden: the trait default is deny-all
    // (`UnsupportedInPreview`) per the TUI v1 subset.
}

fn run(program: &Rc<MirProgram>, name: &str, args: Vec<Value>) -> Value {
    let mut core = InterpCore::new(Rc::clone(program), LimitCounters::new(DEFAULT_BUDGETS));
    let mut backend = Recording::default();
    core.call_fn(&mut backend, find_fn(program, name), args)
        .unwrap_or_else(|e| panic!("`{name}` failed: {e:?}"))
}

#[test]
fn pure_expressions_evaluate() {
    let program = compile("fn pure() -> I32 { let x = 3 + 4; x * 2 }");
    assert_eq!(run(&program, "pure", vec![]), Value::I64(14));
}

#[test]
fn selected_functions_evaluate_including_recursion() {
    let program = compile(
        "fn fact(n: I32) -> I32 { if n <= 1 { 1 } else { n * fact(n - 1) } }\n\
         fn ten() -> I32 { fact(5) }",
    );
    assert_eq!(run(&program, "ten", vec![]), Value::I64(120));
}

#[test]
fn structured_data_vectors_strings_and_options_work() {
    let program = compile(
        "use std::collections::Vec;\n\
         fn build() -> I32 {\n\
             let mut v: Vec<I32> = Vec::new();\n\
             v.push(10);\n\
             v.push(20);\n\
             match v.pop() { Some(x) => x, None => 0 }\n\
         }",
    );
    assert_eq!(run(&program, "build", vec![]), Value::I64(20));
}

#[test]
fn string_ops_evaluate() {
    let program = compile(
        "fn greet() -> Bool {\n\
             let mut s = String::from(\"hi\");\n\
             s.push_str(\" there\");\n\
             s.as_str().contains(\"there\")\n\
         }",
    );
    assert_eq!(run(&program, "greet", vec![]), Value::Bool(true));
}

#[test]
fn closures_are_values_and_callable() {
    let program = compile(
        "fn apply() -> I32 {\n\
             let k = 7;\n\
             let f = |x: I32| x + k;\n\
             f(1)\n\
         }",
    );
    assert_eq!(run(&program, "apply", vec![]), Value::I64(8));
}

#[test]
fn extern_calls_are_denied_by_default() {
    let program = compile(
        "extern \"C\" { fn fetch() -> I32; }\n\
         fn use_it() -> I32 { unsafe { fetch() } }",
    );
    let mut core = InterpCore::new(Rc::clone(&program), LimitCounters::new(DEFAULT_BUDGETS));
    let mut backend = Recording::default();
    let err = core
        .call_fn(&mut backend, find_fn(&program, "use_it"), vec![])
        .unwrap_err();
    assert_eq!(err, InterpError::MockMiss("fetch".to_string()));
}

#[test]
fn mocked_extern_calls_answer_only_declared_rows() {
    // The mock registry answers by symbol + table key (deny-by-default).
    let manifest = MockManifest::parse(
        "mocks.json",
        r#"{"schema":"nexa.preview.mocks/v1","calls":{"fetch":{"provider":"fs","value":{"/data":"42"}}}}"#,
    )
    .unwrap();
    let mut registry = MockRegistry::from_manifest(&manifest);
    let mut limits = LimitCounters::new(DEFAULT_BUDGETS);
    assert_eq!(
        registry.call("fetch", "/data", &mut limits).unwrap(),
        nexa_http::Value::String("42".into()),
    );
    let err = registry.call("fetch", "/other", &mut limits).unwrap_err();
    assert_eq!(err.kind, nexa_preview::DiagnosticKind::MockNotConfigured);
}

#[test]
fn outside_subset_constructs_report_unsupported() {
    // Console output is host I/O: deny-all in the TUI v1 subset.
    let program = compile("fn talk() -> () { let _ = std::console::write(\"hi\"); }");
    let mut core = InterpCore::new(Rc::clone(&program), LimitCounters::new(DEFAULT_BUDGETS));
    let mut backend = Recording::default();
    let err = core
        .call_fn(&mut backend, find_fn(&program, "talk"), vec![])
        .unwrap_err();
    match err {
        InterpError::Unsupported(what) => assert!(what.contains("console"), "{what}"),
        other => panic!("expected Unsupported, got {other:?}"),
    }
}

#[test]
fn the_step_budget_trips_deterministically() {
    let program = compile(
        "fn spin(n: I32) -> I32 { if n <= 0 { 0 } else { spin(n - 1) } }\n\
         fn deep() -> I32 { spin(100) }",
    );
    let budgets = Budgets {
        steps: 50,
        depth: 200,
        ..DEFAULT_BUDGETS
    };
    let trip = || {
        let mut core = InterpCore::new(Rc::clone(&program), LimitCounters::new(budgets));
        let mut backend = Recording::default();
        core.call_fn(&mut backend, find_fn(&program, "deep"), vec![])
    };
    let first = trip().unwrap_err();
    let second = trip().unwrap_err();
    assert_eq!(first, second);
    assert!(matches!(
        first,
        InterpError::Limit(l) if l.category == LimitCategory::Steps
    ));
}

#[test]
fn the_depth_budget_trips_deterministically() {
    let program = compile(
        "fn spin(n: I32) -> I32 { if n <= 0 { 0 } else { spin(n - 1) } }\n\
         fn deep() -> I32 { spin(100) }",
    );
    let budgets = Budgets {
        depth: 4,
        ..DEFAULT_BUDGETS
    };
    let mut core = InterpCore::new(Rc::clone(&program), LimitCounters::new(budgets));
    let mut backend = Recording::default();
    let err = core
        .call_fn(&mut backend, find_fn(&program, "deep"), vec![])
        .unwrap_err();
    match err {
        InterpError::Limit(l) => {
            assert_eq!(l.category, LimitCategory::Depth);
            assert_eq!(l.budget, 4);
            assert_eq!(l.consumed, 5);
        }
        other => panic!("expected limit, got {other:?}"),
    }
}

#[test]
fn the_value_size_budget_trips_on_string_growth() {
    let program = compile(
        "fn grow() -> I32 {\n\
             let mut s = String::from(\"0123456789\");\n\
             s.push_str(\"abcdefghij\");\n\
             1\n\
         }",
    );
    let budgets = Budgets {
        value_size: 12,
        ..DEFAULT_BUDGETS
    };
    let mut core = InterpCore::new(Rc::clone(&program), LimitCounters::new(budgets));
    let mut backend = Recording::default();
    let err = core
        .call_fn(&mut backend, find_fn(&program, "grow"), vec![])
        .unwrap_err();
    match err {
        InterpError::Limit(l) => assert_eq!(l.category, LimitCategory::ValueSize),
        other => panic!("expected limit, got {other:?}"),
    }
}

#[test]
fn the_heap_budget_trips_on_allocation() {
    let program = compile(
        "use std::collections::Vec;\n\
         fn churn(n: I32) -> I32 {\n\
             if n <= 0 { 0 } else {\n\
                 let mut v: Vec<I32> = Vec::new();\n\
                 v.push(n);\n\
                 churn(n - 1)\n\
             }\n\
         }\n\
         fn churner() -> I32 { churn(100) }",
    );
    let budgets = Budgets {
        heap_bytes: 64,
        ..DEFAULT_BUDGETS
    };
    let mut core = InterpCore::new(Rc::clone(&program), LimitCounters::new(budgets));
    let mut backend = Recording::default();
    let err = core
        .call_fn(&mut backend, find_fn(&program, "churner"), vec![])
        .unwrap_err();
    match err {
        InterpError::Limit(l) => assert_eq!(l.category, LimitCategory::Heap),
        other => panic!("expected limit, got {other:?}"),
    }
}

#[test]
fn mock_call_budget_trips_in_the_registry() {
    let manifest = MockManifest::parse(
        "m.json",
        r#"{"schema":"nexa.preview.mocks/v1","calls":{"c":{"provider":"clock"}}}"#,
    )
    .unwrap();
    let mut registry = MockRegistry::from_manifest(&manifest);
    let budgets = Budgets {
        mock_calls: 2,
        ..DEFAULT_BUDGETS
    };
    let mut limits = LimitCounters::new(budgets);
    assert!(registry.call("c", "", &mut limits).is_ok());
    assert!(registry.call("c", "", &mut limits).is_ok());
    let err = registry.call("c", "", &mut limits).unwrap_err();
    assert_eq!(err.kind, nexa_preview::DiagnosticKind::LimitExceeded);
}

#[test]
fn identical_inputs_produce_identical_results() {
    let program = compile(
        "fn fact(n: I32) -> I32 { if n <= 1 { 1 } else { n * fact(n - 1) } }\n\
         fn out() -> I32 { fact(6) }",
    );
    let a = run(&program, "out", vec![]);
    let b = run(&program, "out", vec![]);
    assert_eq!(a, b);
    assert_eq!(a, Value::I64(720));
}
