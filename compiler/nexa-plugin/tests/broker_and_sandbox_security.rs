use std::fs;
use std::path::PathBuf;

use nexa_pkg::sha256_prefixed;
use nexa_plugin::wasm_validate::{CoreWasmImportSpec, op};
use nexa_plugin::*;

struct TempDir {
    root: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("nexa_plg_step2_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let canon = fs::canonicalize(&root).unwrap();
        Self { root: canon }
    }
    fn path(&self) -> &std::path::Path {
        &self.root
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn make_manifest_json(id: &str, plugin_class: &str, wasm_sha256: &str, perms_json: &str) -> String {
    format!(
        r#"{{
  "schema": "{PLUGIN_MANIFEST_SCHEMA_V1}",
  "id": "{id}",
  "name": "{id}",
  "version": "0.1.0",
  "plugin_class": "{plugin_class}",
  "host_abi": "{PLUGIN_HOST_ABI_V1}",
  "nexa_compat": ">=0.1.0, <0.3.0",
  "wit_world": "nexa:plugin/{plugin_class}@0.1.0",
  "wasm_sha256": "{wasm_sha256}",
  "permissions": {perms_json}
}}"#
    )
}

fn parse_m(src: &str) -> PluginManifestV1 {
    parse_plugin_manifest_json(src.as_bytes(), active_nexa_version()).expect("manifest valid")
}

#[test]
fn wasm_validate_core_and_reject_shared_memory_sockets_threads_and_corrupt_binary() {
    let limits = PluginLimits::default();

    // 1. Valid Core Wasm 1.0 module.
    let mut ops = Vec::new();
    op::i32_const(&mut ops, 42);
    let valid_bin = build_core_wasm_module(&CoreWasmModuleSpec {
        memory_min_pages: 1,
        run_opcodes: ops,
        ..Default::default()
    });
    assert_eq!(
        &valid_bin[0..8],
        &[0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]
    );
    let rep = validate_wasm_binary(&valid_bin, &limits).expect("valid Core Wasm");
    assert_eq!(rep.format, WasmFormat::CoreModuleV1);
    assert!(rep.has_run_export);
    assert!(!rep.has_shared_memory);

    // 2. Invalid magic -> E0846 PLG_INVALID_WASM.
    let bad_magic = validate_wasm_binary(b"NOT_WASM", &limits).unwrap_err();
    assert_eq!(bad_magic.code, "E0846");
    assert_eq!(bad_magic.plugin_code, "PLG_INVALID_WASM");

    // 3. Corrupt/truncated binary -> E0846 PLG_INVALID_WASM.
    let trunc = validate_wasm_binary(&valid_bin[..12], &limits).unwrap_err();
    assert_eq!(trunc.code, "E0846");
    assert_eq!(trunc.plugin_code, "PLG_INVALID_WASM");

    // 4. Shared memory declaration -> E0846 PLG_INVALID_WASM (ADR-0007).
    let mut ops = Vec::new();
    op::i32_const(&mut ops, 0);
    let shared_bin = build_core_wasm_module(&CoreWasmModuleSpec {
        memory_min_pages: 1,
        declare_shared_memory: true,
        run_opcodes: ops,
        ..Default::default()
    });
    let shared_err = validate_wasm_binary(&shared_bin, &limits).unwrap_err();
    assert_eq!(shared_err.code, "E0846");
    assert_eq!(shared_err.plugin_code, "PLG_INVALID_WASM");

    // 5. Forbidden `wasi:sockets/tcp` import -> E0844 PLG_NET_DENIED.
    let mut ops = Vec::new();
    op::i32_const(&mut ops, 0);
    let sock_bin = build_core_wasm_module(&CoreWasmModuleSpec {
        extra_raw_imports: vec![("wasi:sockets/tcp".to_string(), "connect".to_string())],
        run_opcodes: ops,
        ..Default::default()
    });
    let sock_err = validate_wasm_binary(&sock_bin, &limits).unwrap_err();
    assert_eq!(sock_err.code, "E0844");
    assert_eq!(sock_err.plugin_code, "PLG_NET_DENIED");

    // 6. Forbidden `wasi:threads/spawn` or `wasi:filesystem/preopens` import -> E0846 PLG_INVALID_WASM.
    for (m, n) in [
        ("wasi:threads/spawn", "spawn"),
        ("wasi:filesystem/preopens", "get_directories"),
    ] {
        let mut ops = Vec::new();
        op::i32_const(&mut ops, 0);
        let bad_imp = build_core_wasm_module(&CoreWasmModuleSpec {
            extra_raw_imports: vec![(m.to_string(), n.to_string())],
            run_opcodes: ops,
            ..Default::default()
        });
        let e = validate_wasm_binary(&bad_imp, &limits).unwrap_err();
        assert_eq!(e.code, "E0846");
        assert_eq!(e.plugin_code, "PLG_INVALID_WASM");
    }
}

#[test]
fn wasm_component_validates_structure_rejects_forbidden_imports_and_honestly_returns_e0846_unavailable()
 {
    let limits = PluginLimits::default();

    // 1. Genuine WebAssembly Component Model v1 binary (`\0asm\x0d\x00\x01\x00` + framed section).
    let mut comp_ok = Vec::new();
    comp_ok.extend_from_slice(&WASM_MAGIC);
    comp_ok.extend_from_slice(&WASM_COMPONENT_V1_VERSION);
    // Section 10 (import), len 16, containing "wasi:cli/stdin"
    let name = b"wasi:cli/stdin";
    comp_ok.push(10);
    comp_ok.push((1 + name.len()) as u8);
    comp_ok.push(name.len() as u8);
    comp_ok.extend_from_slice(name);

    let rep = validate_wasm_binary(&comp_ok, &limits).expect("valid Component Model framing");
    assert_eq!(rep.format, WasmFormat::ComponentV1);
    assert_eq!(rep.imports, vec!["wasi:cli/stdin".to_string()]);

    // 2. Component Model importing `wasi:sockets/tcp` -> E0844 PLG_NET_DENIED.
    let mut comp_sock = Vec::new();
    comp_sock.extend_from_slice(&WASM_MAGIC);
    comp_sock.extend_from_slice(&WASM_COMPONENT_V1_VERSION);
    let sname = b"wasi:sockets/tcp@0.3.0";
    comp_sock.push(10);
    comp_sock.push((1 + sname.len()) as u8);
    comp_sock.push(sname.len() as u8);
    comp_sock.extend_from_slice(sname);
    let sock_err = validate_wasm_binary(&comp_sock, &limits).unwrap_err();
    assert_eq!(sock_err.code, "E0844");
    assert_eq!(sock_err.plugin_code, "PLG_NET_DENIED");

    // 3. Honest refusal of Wasmtime / WASI 0.3 execution -> E0846 PLG_ENGINE_UNAVAILABLE (zero fabrication!).
    let eng = WasmtimeWasi03Engine;
    assert!(WasmtimeWasi03Engine::status_reason().contains("OQ-PLG-01"));
    let err = eng
        .execute_component("org.example.nidl-codegen-extra", &comp_ok)
        .unwrap_err();
    assert_eq!(err.code, "E0846");
    assert_eq!(err.plugin_code, "PLG_ENGINE_UNAVAILABLE");
}

#[test]
fn reference_sandbox_executes_isolated_core_wasm_with_deterministic_clock_rng_output_and_fresh_isolation()
 {
    let tmp = TempDir::new("ok_exec");
    fs::create_dir_all(tmp.path().join("gen")).unwrap();

    // Build a genuine Core Wasm module that:
    // - reads deterministic logical clock (call 0)
    // - reads seeded random (call 1)
    // - writes "hello" from guest memory offset 0 to `gen/out.txt` (call 2)
    // - emits "done" to output (call 3)
    // - returns 0
    let mut ops = Vec::new();
    op::call(&mut ops, 0); // clock_now -> 0
    ops.push(0x1a); // drop
    op::call(&mut ops, 1); // random_u32
    ops.push(0x1a); // drop
    // fs_write(path_ptr=0, path_len=11, data_ptr=16, data_len=5)
    op::i32_const(&mut ops, 0);
    op::i32_const(&mut ops, 11);
    op::i32_const(&mut ops, 16);
    op::i32_const(&mut ops, 5);
    op::call(&mut ops, 2); // env.fs_write
    ops.push(0x1a); // drop
    // emit_output(ptr=16, len=5)
    op::i32_const(&mut ops, 16);
    op::i32_const(&mut ops, 5);
    op::call(&mut ops, 3); // env.emit_output
    ops.push(0x1a); // drop
    op::i32_const(&mut ops, 0);

    let mut data = vec![0u8; 32];
    data[0..11].copy_from_slice(b"gen/out.txt");
    data[16..21].copy_from_slice(b"hello");

    let wasm = build_core_wasm_module(&CoreWasmModuleSpec {
        imports: vec![
            CoreWasmImportSpec::env("clock_now", AllowedHostImport::ClockNow),
            CoreWasmImportSpec::env("random_u32", AllowedHostImport::RandomU32),
            CoreWasmImportSpec::env("fs_write", AllowedHostImport::FsWrite),
            CoreWasmImportSpec::env("emit_output", AllowedHostImport::EmitOutput),
        ],
        memory_min_pages: 1,
        run_opcodes: ops,
        initial_data: data,
        ..Default::default()
    });

    let digest = sha256_prefixed(&wasm);
    let m = parse_m(&make_manifest_json(
        "org.example.codegen",
        "build-extension",
        &digest,
        r#"{
            "fs_read": ["src/**"],
            "fs_write": ["gen/**"],
            "net": [],
            "env": [],
            "clock": "logical",
            "random": "seeded",
            "diagnostics": true,
            "propose_patch": false
        }"#,
    ));

    let sandbox = ReferenceCoreWasmSandbox;
    let out1 = sandbox
        .invoke(tmp.path(), &wasm, &m, m.limits, b"seed-42", 1_700_000_000)
        .expect("sandbox execution succeeds");
    assert_eq!(out1.return_code, 0);
    assert_eq!(out1.output, b"hello");
    assert!(out1.observed.fuel_consumed > 0);
    assert_eq!(out1.observed.peak_memory_bytes, 65536);
    assert_eq!(
        fs::read_to_string(tmp.path().join("gen/out.txt")).unwrap(),
        "hello"
    );

    // Fresh invocation produces bit-identical deterministic output & diagnostics (zero leaked state).
    let out2 = sandbox
        .invoke(
            tmp.path(),
            &wasm,
            &m,
            m.limits,
            b"seed-42",
            1_800_000_000, // different wall_clock_epoch MUST NOT affect logical clock or seeded random!
        )
        .expect("second isolated invocation succeeds");
    assert_eq!(out1.output, out2.output);
    assert_eq!(out1.return_code, out2.return_code);
}

#[test]
fn reference_sandbox_enforces_all_seven_hard_limits_fuel_memory_wall_host_calls_output_diagnostics_and_traps()
 {
    let tmp = TempDir::new("limits");

    // 1. Infinite loop -> E0845 PLG_FUEL_EXCEEDED.
    // loop (0x03 0x40) br 0 (0x0c 0x00) end (0x0x0b) i32.const 0
    let inf_loop = build_core_wasm_module(&CoreWasmModuleSpec {
        run_opcodes: vec![0x03, 0x40, 0x0c, 0x00, 0x0b, 0x41, 0x00],
        ..Default::default()
    });
    let m_loop = parse_m(&make_manifest_json(
        "org.example.inf-loop",
        "build-extension",
        &sha256_prefixed(&inf_loop),
        "{}",
    ));
    let mut lim_loop = m_loop.limits;
    lim_loop.max_fuel = 20_000;
    let err = ReferenceCoreWasmSandbox
        .invoke(tmp.path(), &inf_loop, &m_loop, lim_loop, b"s", 0)
        .unwrap_err();
    assert_eq!(err.code, "E0845");
    assert_eq!(err.plugin_code, "PLG_FUEL_EXCEEDED");

    // 2. memory.grow past max_memory_bytes -> E0845 PLG_MEMORY_LIMIT.
    let mut oom_ops = Vec::new();
    op::i32_const(&mut oom_ops, 2); // grow by 2 pages (128 KiB) with limit 64 KiB
    oom_ops.push(0x40);
    oom_ops.push(0x00); // memory.grow 0
    oom_ops.push(0x1a); // drop
    op::i32_const(&mut oom_ops, 0);
    let oom_wasm = build_core_wasm_module(&CoreWasmModuleSpec {
        memory_min_pages: 1,
        run_opcodes: oom_ops,
        ..Default::default()
    });
    let m_oom = parse_m(&make_manifest_json(
        "org.example.oom",
        "build-extension",
        &sha256_prefixed(&oom_wasm),
        "{}",
    ));
    let mut lim_oom = m_oom.limits;
    lim_oom.max_memory_bytes = 65536; // 1 page exact
    let err = ReferenceCoreWasmSandbox
        .invoke(tmp.path(), &oom_wasm, &m_oom, lim_oom, b"s", 0)
        .unwrap_err();
    assert_eq!(err.code, "E0845");
    assert_eq!(err.plugin_code, "PLG_MEMORY_LIMIT");

    // 3. Wall-clock timeout -> E0845 PLG_TIMEOUT (genuine Instant::now() >= deadline!).
    let mut slow_ops = Vec::new();
    op::i32_const(&mut slow_ops, 80); // request 80 ms sleep
    op::call(&mut slow_ops, 0); // env.slow_host_call
    slow_ops.push(0x1a);
    op::i32_const(&mut slow_ops, 0);
    let slow_wasm = build_core_wasm_module(&CoreWasmModuleSpec {
        imports: vec![CoreWasmImportSpec::env(
            "slow_host_call",
            AllowedHostImport::SlowHostCall,
        )],
        run_opcodes: slow_ops,
        ..Default::default()
    });
    let m_slow = parse_m(&make_manifest_json(
        "org.example.slow",
        "build-extension",
        &sha256_prefixed(&slow_wasm),
        "{}",
    ));
    let mut lim_slow = m_slow.limits;
    lim_slow.max_fuel = u64::MAX; // isolate wall-clock liveness timeout from fuel
    lim_slow.max_wall_ms = 15; // 15 ms wall deadline
    let err = ReferenceCoreWasmSandbox
        .invoke(tmp.path(), &slow_wasm, &m_slow, lim_slow, b"s", 0)
        .unwrap_err();
    assert_eq!(err.code, "E0845");
    assert_eq!(err.plugin_code, "PLG_TIMEOUT");

    // 4. Host-call amplification -> E0845 PLG_HOST_CALL_LIMIT.
    let mut hc_ops = Vec::new();
    for _ in 0..6 {
        op::i32_const(&mut hc_ops, 1);
        op::call(&mut hc_ops, 0);
        hc_ops.push(0x1a);
    }
    op::i32_const(&mut hc_ops, 0);
    let hc_wasm = build_core_wasm_module(&CoreWasmModuleSpec {
        imports: vec![CoreWasmImportSpec::env(
            "host_echo",
            AllowedHostImport::HostEcho,
        )],
        run_opcodes: hc_ops,
        ..Default::default()
    });
    let m_hc = parse_m(&make_manifest_json(
        "org.example.hc-flood",
        "build-extension",
        &sha256_prefixed(&hc_wasm),
        "{}",
    ));
    let mut lim_hc = m_hc.limits;
    lim_hc.max_host_calls = 3;
    let err = ReferenceCoreWasmSandbox
        .invoke(tmp.path(), &hc_wasm, &m_hc, lim_hc, b"s", 0)
        .unwrap_err();
    assert_eq!(err.code, "E0845");
    assert_eq!(err.plugin_code, "PLG_HOST_CALL_LIMIT");

    // 5. Output byte overflow -> E0845 PLG_OUTPUT_TOO_LARGE.
    let mut out_ops = Vec::new();
    op::i32_const(&mut out_ops, 0);
    op::i32_const(&mut out_ops, 20);
    op::call(&mut out_ops, 0);
    out_ops.push(0x1a);
    op::i32_const(&mut out_ops, 0);
    let out_wasm = build_core_wasm_module(&CoreWasmModuleSpec {
        imports: vec![CoreWasmImportSpec::env(
            "emit_output",
            AllowedHostImport::EmitOutput,
        )],
        memory_min_pages: 1,
        run_opcodes: out_ops,
        initial_data: vec![b'A'; 20],
        ..Default::default()
    });
    let m_out = parse_m(&make_manifest_json(
        "org.example.out-cap",
        "build-extension",
        &sha256_prefixed(&out_wasm),
        "{}",
    ));
    let mut lim_out = m_out.limits;
    lim_out.max_output_bytes = 10;
    let err = ReferenceCoreWasmSandbox
        .invoke(tmp.path(), &out_wasm, &m_out, lim_out, b"s", 0)
        .unwrap_err();
    assert_eq!(err.code, "E0845");
    assert_eq!(err.plugin_code, "PLG_OUTPUT_TOO_LARGE");

    // 6. Diagnostic cap -> E0845 PLG_DIAGNOSTIC_LIMIT.
    let mut diag_ops = Vec::new();
    for _ in 0..4 {
        op::i32_const(&mut diag_ops, 0);
        op::i32_const(&mut diag_ops, 3);
        op::call(&mut diag_ops, 0);
        diag_ops.push(0x1a);
    }
    op::i32_const(&mut diag_ops, 0);
    let diag_wasm = build_core_wasm_module(&CoreWasmModuleSpec {
        imports: vec![CoreWasmImportSpec::env(
            "emit_diag",
            AllowedHostImport::EmitDiag,
        )],
        memory_min_pages: 1,
        run_opcodes: diag_ops,
        initial_data: b"err".to_vec(),
        ..Default::default()
    });
    let m_diag = parse_m(&make_manifest_json(
        "org.example.diag-cap",
        "tooling",
        &sha256_prefixed(&diag_wasm),
        r#"{ "diagnostics": true }"#,
    ));
    let mut lim_diag = m_diag.limits;
    lim_diag.max_diagnostics = 2;
    let err = ReferenceCoreWasmSandbox
        .invoke(tmp.path(), &diag_wasm, &m_diag, lim_diag, b"s", 0)
        .unwrap_err();
    assert_eq!(err.code, "E0845");
    assert_eq!(err.plugin_code, "PLG_DIAGNOSTIC_LIMIT");

    // 7. Traps: unreachable, OOB memory load, and division by zero -> E0845 PLG_TRAP.
    let unreach_wasm = build_core_wasm_module(&CoreWasmModuleSpec {
        run_opcodes: vec![0x00, 0x41, 0x00],
        ..Default::default()
    });
    let m_u = parse_m(&make_manifest_json(
        "org.example.unreach",
        "build-extension",
        &sha256_prefixed(&unreach_wasm),
        "{}",
    ));
    let e_u = ReferenceCoreWasmSandbox
        .invoke(tmp.path(), &unreach_wasm, &m_u, m_u.limits, b"s", 0)
        .unwrap_err();
    assert_eq!(e_u.code, "E0845");
    assert_eq!(e_u.plugin_code, "PLG_TRAP");

    let mut oob_ops = Vec::new();
    op::i32_const(&mut oob_ops, 65536); // 1 byte past single 64 KiB page
    oob_ops.extend_from_slice(&[0x28, 0x02, 0x00]); // i32.load align=2 offset=0
    let oob_wasm = build_core_wasm_module(&CoreWasmModuleSpec {
        memory_min_pages: 1,
        run_opcodes: oob_ops,
        ..Default::default()
    });
    let m_oob = parse_m(&make_manifest_json(
        "org.example.oob",
        "build-extension",
        &sha256_prefixed(&oob_wasm),
        "{}",
    ));
    let e_oob = ReferenceCoreWasmSandbox
        .invoke(tmp.path(), &oob_wasm, &m_oob, m_oob.limits, b"s", 0)
        .unwrap_err();
    assert_eq!(e_oob.code, "E0845");
    assert_eq!(e_oob.plugin_code, "PLG_TRAP");

    let mut div0_ops = Vec::new();
    op::i32_const(&mut div0_ops, 10);
    op::i32_const(&mut div0_ops, 0);
    div0_ops.push(0x6d); // i32.div_s
    let div0_wasm = build_core_wasm_module(&CoreWasmModuleSpec {
        run_opcodes: div0_ops,
        ..Default::default()
    });
    let m_div0 = parse_m(&make_manifest_json(
        "org.example.div0",
        "build-extension",
        &sha256_prefixed(&div0_wasm),
        "{}",
    ));
    let e_div0 = ReferenceCoreWasmSandbox
        .invoke(tmp.path(), &div0_wasm, &m_div0, m_div0.limits, b"s", 0)
        .unwrap_err();
    assert_eq!(e_div0.code, "E0845");
    assert_eq!(e_div0.plugin_code, "PLG_TRAP");
}

#[test]
fn broker_blocks_traversal_symlink_escape_secret_files_direct_nx_write_env_secret_redaction_and_slsa_net()
 {
    let tmp = TempDir::new("broker_sec");
    let outside = TempDir::new("outside_secret");
    fs::write(outside.path().join("loot.txt"), "TOP_SECRET_OUTSIDE").unwrap();
    fs::create_dir_all(tmp.path().join("src")).unwrap();
    fs::create_dir_all(tmp.path().join("gen")).unwrap();
    fs::write(
        tmp.path().join("src/main.nx"),
        "fn main() -> I32 { return 0 }\n",
    )
    .unwrap();
    fs::write(tmp.path().join(".env"), "API_KEY=super-secret-value").unwrap();
    fs::write(tmp.path().join("src/ok.txt"), "hello").unwrap();
    fs::write(tmp.path().join("gen/allowed.txt"), "init").unwrap();

    // Create escaping symlinks inside workspace root.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            outside.path().join("loot.txt"),
            tmp.path().join("src/escape_file.txt"),
        )
        .unwrap();
        std::os::unix::fs::symlink(outside.path(), tmp.path().join("gen/escape_dir")).unwrap();
    }

    // Manifest layer already blocks overly broad `fs_write: ["**/*"]` before broker runs!
    let e_broad = parse_plugin_manifest_json(
        make_manifest_json(
            "org.example.broad-plugin",
            "tooling",
            &format!("sha256:{}", "a".repeat(64)),
            r#"{ "fs_write": ["**/*"] }"#,
        )
        .as_bytes(),
        active_nexa_version(),
    )
    .unwrap_err();
    assert_eq!(e_broad.code, "E0844");

    // Even with broad non-.nx-matching globs, broker MUST block traversal, symlink escapes, secrets, direct .nx writes, and SSRF!
    let m = parse_m(&make_manifest_json(
        "org.example.broad-plugin",
        "tooling",
        &format!("sha256:{}", "a".repeat(64)),
        r#"{
            "fs_read": ["**/*"],
            "fs_write": ["**/*.txt", "gen/**"],
            "env": ["PUBLIC_MODE"],
            "net": ["example.com:443"],
            "clock": "logical",
            "random": "seeded",
            "diagnostics": true,
            "propose_patch": true
        }"#,
    ));
    let mut broker = CapabilityBroker::new(
        tmp.path(),
        m,
        InvocationBudget::new(PluginLimits::default(), std::time::Instant::now()),
        b"seed",
        1000,
    );

    // 1. Valid allowed fs_read succeeds.
    assert_eq!(broker.fs_read("src/ok.txt").unwrap(), b"hello");

    // 2. `..` traversal -> E0844 PLG_PATH_ESCAPE.
    let e = broker.fs_read("../outside_secret/loot.txt").unwrap_err();
    assert_eq!(e.code, "E0844");
    assert_eq!(e.plugin_code, "PLG_PATH_ESCAPE");

    // 3. Absolute path outside root -> E0844 PLG_PATH_ESCAPE.
    let e = broker
        .fs_read(outside.path().join("loot.txt").to_str().unwrap())
        .unwrap_err();
    assert_eq!(e.code, "E0844");
    assert_eq!(e.plugin_code, "PLG_PATH_ESCAPE");

    // 4. Symlink file escape -> E0844 PLG_SYMLINK_ESCAPE.
    #[cfg(unix)]
    {
        let e = broker.fs_read("src/escape_file.txt").unwrap_err();
        assert_eq!(e.code, "E0844");
        assert_eq!(e.plugin_code, "PLG_SYMLINK_ESCAPE");

        // 5. Symlink parent directory write escape -> E0844 PLG_SYMLINK_ESCAPE.
        let e = broker
            .fs_write("gen/escape_dir/pwned.txt", b"evil")
            .unwrap_err();
        assert_eq!(e.code, "E0844");
        assert_eq!(e.plugin_code, "PLG_SYMLINK_ESCAPE");
        assert!(!outside.path().join("pwned.txt").exists());
    }

    // 6. Secret file read -> E0844 PLG_SECRET_BLOCKED and redacted in audit!
    let e = broker.fs_read(".env").unwrap_err();
    assert_eq!(e.code, "E0844");
    assert_eq!(e.plugin_code, "PLG_SECRET_BLOCKED");

    // 7. Direct `.nx` write -> E0844 PLG_PERMISSION_DENIED (user source untouched!).
    let e = broker.fs_write("src/main.nx", b"pwned").unwrap_err();
    assert_eq!(e.code, "E0844");
    assert_eq!(
        fs::read_to_string(tmp.path().join("src/main.nx")).unwrap(),
        "fn main() -> I32 { return 0 }\n"
    );

    // 8. Allowed generated write succeeds.
    broker.fs_write("gen/allowed.txt", b"generated").unwrap();
    assert_eq!(
        fs::read_to_string(tmp.path().join("gen/allowed.txt")).unwrap(),
        "generated"
    );

    // 9. Secret env access -> E0844 PLG_SECRET_BLOCKED, NEVER leaked in error or audit!
    let e = broker.env_get("AWS_SECRET_ACCESS_KEY").unwrap_err();
    assert_eq!(e.code, "E0844");
    assert_eq!(e.plugin_code, "PLG_SECRET_BLOCKED");
    assert!(!e.to_string().contains("AWS_SECRET_ACCESS_KEY"));
    assert!(
        broker
            .audit_records()
            .iter()
            .all(|r| !r.target.contains("AWS_SECRET_ACCESS_KEY"))
    );
    assert_eq!(redact_secrets("AWS_SECRET_ACCESS_KEY=xyz"), "[REDACTED]");

    // 10. SSRF loopback target blocked even when net allowlist exists -> E0844 PLG_NET_DENIED.
    let e = broker.net_connect("127.0.0.1:8080").unwrap_err();
    assert_eq!(e.code, "E0844");
    assert_eq!(e.plugin_code, "PLG_NET_DENIED");
    let e = broker.net_connect("localhost:3000").unwrap_err();
    assert_eq!(e.code, "E0844");
    assert_eq!(e.plugin_code, "PLG_NET_DENIED");
    let e = broker.net_connect("169.254.169.254:80").unwrap_err();
    assert_eq!(e.code, "E0844");
    assert_eq!(e.plugin_code, "PLG_NET_DENIED");
}

#[test]
fn broker_blocks_confused_deputy_patch_auto_apply_t3_and_adr0034_fences_and_gates_valid_proposal() {
    let tmp = TempDir::new("patch_sec");
    fs::create_dir_all(tmp.path().join("src")).unwrap();
    fs::write(
        tmp.path().join("src/app.nx"),
        "fn main() -> I32 { return 0 }\n",
    )
    .unwrap();

    // A. Tooling plugin WITH propose_patch: true.
    let m_tool = parse_m(&make_manifest_json(
        "org.example.formatter",
        "tooling",
        &format!("sha256:{}", "b".repeat(64)),
        r#"{ "propose_patch": true }"#,
    ));
    let mut broker = CapabilityBroker::new(
        tmp.path(),
        m_tool,
        InvocationBudget::new(PluginLimits::default(), std::time::Instant::now()),
        b"seed",
        1000,
    );

    // 1. Direct `apply: true` MUST be rejected (E0844 PLG_PATCH_DENIED).
    let e = broker
        .propose_patch(r#"{"schema":"nexa.semantic_edit.op/v1","path":"src/app.nx","op":"rename_symbol","apply":true}"#)
        .unwrap_err();
    assert_eq!(e.code, "E0844");
    assert_eq!(e.plugin_code, "PLG_PATCH_DENIED");

    // 2. T3 security-sensitive edit (`unsafe`) MUST be hard-blocked (ADR-0009).
    let e = broker
        .propose_patch(r#"{"schema":"nexa.semantic_edit.op/v1","path":"src/app.nx","op":"apply_structured_patch","payload":"unsafe { rawPointer() }"}"#)
        .unwrap_err();
    assert_eq!(e.code, "E0844");
    assert_eq!(e.plugin_code, "PLG_PATCH_DENIED");

    // 3. ADR-0034 Core ownership fence (`State<I32>`) MUST be hard-blocked.
    let e = broker
        .propose_patch(r#"{"schema":"nexa.semantic_edit.op/v1","path":"src/app.nx","op":"apply_structured_patch","payload":"let s: State<I32> = State::new(0)"}"#)
        .unwrap_err();
    assert_eq!(e.code, "E0844");
    assert_eq!(e.plugin_code, "PLG_PATCH_DENIED");

    // 4. Duplicate keys / malformed JSON rejected (Threat T7).
    let e = broker
        .propose_patch(r#"{"schema":"nexa.semantic_edit.op/v1","path":"src/app.nx","path":"src/other.nx","op":"rename_symbol"}"#)
        .unwrap_err();
    assert_eq!(e.code, "E0846");
    assert_eq!(e.plugin_code, "PLG_INVALID_PAYLOAD");
    assert!(e.message.contains("duplicate"));

    // 5. Valid safe proposal succeeds as proposal ONLY (`auto_applied == false`, `requires_user_approval == true`).
    let prop = broker
        .propose_patch(r#"{"schema":"nexa.semantic_edit.op/v1","path":"src/app.nx","op":"rename_symbol","payload":"new_name"}"#)
        .expect("safe proposal accepted");
    assert!(!prop.auto_applied);
    assert!(prop.requires_user_approval);
    assert_eq!(prop.tier, "T2");
    assert_eq!(prop.adr0034_status, "approval_required");
    assert_eq!(
        fs::read_to_string(tmp.path().join("src/app.nx")).unwrap(),
        "fn main() -> I32 { return 0 }\n"
    );

    // B. Build extension attempting net/env/patch at runtime -> ALWAYS E0844 (SLSA Build L3).
    let m_ext = parse_m(&make_manifest_json(
        "org.example.build-ext",
        "build-extension",
        &format!("sha256:{}", "c".repeat(64)),
        "{}",
    ));
    let mut ext_broker = CapabilityBroker::new(
        tmp.path(),
        m_ext,
        InvocationBudget::new(PluginLimits::default(), std::time::Instant::now()),
        b"seed",
        1000,
    );
    assert_eq!(
        ext_broker.net_connect("example.com:443").unwrap_err().code,
        "E0844"
    );
    assert_eq!(ext_broker.env_get("PUBLIC_MODE").unwrap_err().code, "E0844");
    assert_eq!(
        ext_broker
            .propose_patch(
                r#"{"schema":"nexa.semantic_edit.op/v1","path":"src/app.nx","op":"rename_symbol"}"#
            )
            .unwrap_err()
            .code,
        "E0844"
    );
}
