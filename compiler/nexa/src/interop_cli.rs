//! `nexa nidl`, `nexa bindgen`, and `nexa adapter` subcommands.
//!
//! Kept out of `main.rs` so the driver stays a thin dispatcher. All three
//! commands are deterministic: the same contract produces byte-identical output
//! regardless of environment, which is what CI checks.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use nexa_nidl::codegen::{Options, Target};

/// Usage text for the interop commands.
pub fn usage() -> &'static str {
    "INTEROP COMMANDS:\n  \
     nexa nidl check <contract.nidl>\n  \
     nexa nidl gen <contract.nidl> --target <c-header|nexa|python|typescript|wit|jni|json|all>\n                  [--out <dir>] [--note <text>]\n  \
     nexa nidl compat --old <a.nidl> --new <b.nidl>\n  \
     nexa bindgen c-header <header.h> (--out <file.nidl> | --stdout) --package <ns:name@ver>\n  \
     nexa adapter validate <manifest.toml>\n  \
     nexa adapter list <dir> [--verify]\n  \
     nexa adapter compat <dir> [--target-nexa <ver>] [--framework-ver <v>] [--require-verified] [--registry-json] [--json]\n"
}

/// Entry point; returns `None` when `argv[0]` is not an interop command.
pub fn run(argv: &[String]) -> Option<ExitCode> {
    match argv.first().map(String::as_str)? {
        "nidl" => Some(nidl(&argv[1..])),
        "bindgen" => Some(bindgen(&argv[1..])),
        "adapter" => Some(adapter(&argv[1..])),
        _ => None,
    }
}

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("nexa: {msg}");
    ExitCode::from(2)
}

fn report(diagnostics: &[nexa_nidl::ast::Diagnostic]) -> bool {
    let mut errors = false;
    for d in diagnostics {
        let severity = match d.severity {
            nexa_nidl::ast::Severity::Error => {
                errors = true;
                "error"
            }
            nexa_nidl::ast::Severity::Unsupported => "unsupported",
            nexa_nidl::ast::Severity::Note => "note",
        };
        eprintln!(
            "{}: {}: {} [{}:{}]",
            d.path, severity, d.message, d.line, d.column
        );
        let _ = d.code;
    }
    errors
}

fn read(path: &Path) -> Result<String, ExitCode> {
    fs::read_to_string(path).map_err(|e| fail(format!("{}: {e}", path.display())))
}

fn nidl(args: &[String]) -> ExitCode {
    let Some(sub) = args.first().map(String::as_str) else {
        eprint!("{}", usage());
        return ExitCode::from(2);
    };
    match sub {
        "check" => {
            let Some(path) = args.get(1) else {
                return fail("`nexa nidl check` requires a contract path");
            };
            let path = Path::new(path);
            let source = match read(path) {
                Ok(s) => s,
                Err(c) => return c,
            };
            let loaded = nexa_nidl::load(&source, &path.display().to_string());
            if report(&loaded.diagnostics) {
                return ExitCode::from(1);
            }
            let plan = nexa_nidl::plan(&loaded.contract);
            println!(
                "contract {}:{} {}: {} record(s), {} enum(s), {} resource(s), \
                 {} callback(s), {} function(s) across {} interface(s)",
                loaded.contract.package.namespace,
                loaded.contract.package.name,
                loaded.contract.package.version,
                plan.records.len(),
                plan.enums.len(),
                plan.resources.len(),
                plan.callbacks.len(),
                plan.functions.len(),
                loaded.contract.interfaces.len()
            );
            if !loaded.diagnostics.is_empty() {
                println!(
                    "{} declaration(s) cannot be represented on the C ABI",
                    loaded.diagnostics.len()
                );
            }
            ExitCode::SUCCESS
        }
        "gen" => {
            let Some(path) = args.get(1) else {
                return fail("`nexa nidl gen` requires a contract path");
            };
            let mut target = String::from("all");
            let mut out_dir: Option<PathBuf> = None;
            let mut note = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--target" => {
                        i += 1;
                        target = args.get(i).cloned().unwrap_or_else(|| "all".into());
                    }
                    "--out" => {
                        i += 1;
                        out_dir = args.get(i).map(PathBuf::from);
                    }
                    "--note" => {
                        i += 1;
                        note = args.get(i).cloned();
                    }
                    other => return fail(format!("unknown `nidl gen` option `{other}`")),
                }
                i += 1;
            }
            let path = Path::new(path);
            let source = match read(path) {
                Ok(s) => s,
                Err(c) => return c,
            };
            let loaded = nexa_nidl::load(&source, &path.display().to_string());
            if report(&loaded.diagnostics) {
                return ExitCode::from(1);
            }
            let plan = nexa_nidl::plan(&loaded.contract);
            let options = Options { note };
            let targets: Vec<Target> = if target == "all" {
                vec![
                    Target::CHeader,
                    Target::Nexa,
                    Target::Python,
                    Target::TypeScript,
                    Target::Wit,
                    Target::Jni,
                    Target::Json,
                ]
            } else {
                match Target::parse(&target) {
                    Some(t) => vec![t],
                    None => return fail(format!("unknown target `{target}`")),
                }
            };
            let out_dir = out_dir.unwrap_or_else(|| PathBuf::from("."));
            if let Err(e) = fs::create_dir_all(&out_dir) {
                return fail(format!("{}: {e}", out_dir.display()));
            }
            let mut unsupported = 0usize;
            for t in targets {
                let (files, diags) =
                    nexa_nidl::codegen::generate(t, &loaded.contract, &plan, &options);
                for d in &diags {
                    if d.severity == nexa_nidl::ast::Severity::Unsupported {
                        unsupported += 1;
                        eprintln!("{}: unsupported: {}", t.name(), d.message);
                    }
                }
                for f in files {
                    let dest = out_dir.join(&f.name);
                    if let Err(e) = fs::write(&dest, f.contents) {
                        return fail(format!("{}: {e}", dest.display()));
                    }
                    println!("{}", dest.display());
                }
            }
            if unsupported > 0 {
                eprintln!("{unsupported} declaration(s) were reported as unsupported (see above)");
            }
            ExitCode::SUCCESS
        }
        "compat" => {
            let mut old = None;
            let mut new = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--old" => {
                        i += 1;
                        old = args.get(i).cloned();
                    }
                    "--new" => {
                        i += 1;
                        new = args.get(i).cloned();
                    }
                    other => return fail(format!("unknown `nidl compat` option `{other}`")),
                }
                i += 1;
            }
            let (Some(old), Some(new)) = (old, new) else {
                return fail("`nexa nidl compat --old <a.nidl> --new <b.nidl>`");
            };
            let old_src = match read(Path::new(&old)) {
                Ok(s) => s,
                Err(c) => return c,
            };
            let new_src = match read(Path::new(&new)) {
                Ok(s) => s,
                Err(c) => return c,
            };
            let a = nexa_nidl::load(&old_src, &old);
            let b = nexa_nidl::load(&new_src, &new);
            if report(&a.diagnostics) || report(&b.diagnostics) {
                return ExitCode::from(1);
            }
            let compat = nexa_nidl::compat::check_compatibility(&a.contract, &b.contract);
            let (text, diags) = nexa_nidl::compat::render(&compat);
            print!("{text}");
            for d in &diags {
                eprintln!("{}: {}", d.code, d.message);
            }
            let breaking = compat.breaking().count();
            if breaking > 0 {
                println!("incompatible: {breaking} breaking change(s)");
                ExitCode::from(1)
            } else if !compat.is_compatible() {
                println!("source-compatible but ABI-breaking changes detected");
                ExitCode::SUCCESS
            } else {
                println!("compatible");
                ExitCode::SUCCESS
            }
        }
        other => fail(format!("unknown `nidl` subcommand `{other}`")),
    }
}

fn bindgen(args: &[String]) -> ExitCode {
    if args.first().map(String::as_str) != Some("c-header") {
        return fail("usage: nexa bindgen c-header <header.h> --package <ns:name@ver> [--out <f>]");
    }
    let Some(header) = args.get(1) else {
        return fail("`nexa bindgen c-header` requires a header path");
    };
    let mut package = None;
    let mut out: Option<PathBuf> = None;
    let mut stdout = false;
    let mut link = None;
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--package" => {
                i += 1;
                package = args.get(i).cloned();
            }
            "--out" => {
                i += 1;
                out = args.get(i).map(PathBuf::from);
            }
            "--link" => {
                i += 1;
                link = args.get(i).cloned();
            }
            "--stdout" => stdout = true,
            other => return fail(format!("unknown `bindgen` option `{other}`")),
        }
        i += 1;
    }
    let Some(package) = package else {
        return fail("`--package <namespace:name@version>` is required");
    };
    let Some(mut hint) = nexa_cbind::PackageHint::parse(&package) else {
        return fail("`--package` must look like `mk:mathkit@1.0.0`");
    };
    hint.link = link.map(|l| {
        let (lib, kind) = l.split_once(':').unwrap_or((l.as_str(), "static"));
        (lib.to_string(), kind.to_string())
    });
    let source = match read(Path::new(header)) {
        Ok(s) => s,
        Err(c) => return c,
    };
    let imported = nexa_cbind::import_header(&source, &hint);
    for skip in &imported.skipped {
        eprintln!(
            "{}: skipped `{}`: {}",
            header, skip.declaration, skip.reason
        );
    }
    if !imported.is_ok() {
        report(&imported.diagnostics);
        return ExitCode::from(1);
    }
    if stdout {
        print!("{}", imported.source);
        return ExitCode::SUCCESS;
    }
    let dest = out.unwrap_or_else(|| PathBuf::from(format!("{}.nidl", hint.name)));
    match fs::write(&dest, &imported.source) {
        Ok(()) => {
            println!("{}", dest.display());
            ExitCode::SUCCESS
        }
        Err(e) => fail(format!("{}: {e}", dest.display())),
    }
}

fn adapter(args: &[String]) -> ExitCode {
    let Some(sub) = args.first().map(String::as_str) else {
        eprint!("{}", usage());
        return ExitCode::from(2);
    };
    match sub {
        "validate" => {
            let Some(path) = args.get(1) else {
                return fail("`nexa adapter validate` requires a manifest path");
            };
            let path = Path::new(path);
            let source = match read(path) {
                Ok(s) => s,
                Err(c) => return c,
            };
            match nexa_adapter::Manifest::parse(&source, &path.display().to_string()) {
                Ok(m) => {
                    for w in &m.warnings {
                        eprintln!("{}: warning: {}", path.display(), w);
                    }
                    println!(
                        "{} {}: strategy {}, {} API(s), {} test(s), verification {}",
                        m.id,
                        m.framework_version,
                        m.strategy.as_str(),
                        m.apis.len(),
                        m.tests.len(),
                        m.verification.as_str()
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    for d in e.iter() {
                        eprintln!("{}: {}", d.code, d.message);
                    }
                    ExitCode::from(1)
                }
            }
        }
        "list" => {
            let Some(dir) = args.get(1) else {
                return fail("`nexa adapter list` requires a directory");
            };
            let dir = Path::new(dir);
            let verify = args.iter().any(|a| a == "--verify");
            match nexa_adapter::Registry::load_dir(dir) {
                Ok(reg) => {
                    for entry in reg.manifests() {
                        println!(
                            "{:<28} {:<10} {:<18} {} api(s)  {}",
                            entry.id,
                            entry.strategy.as_str(),
                            entry.framework_version,
                            entry.apis.len(),
                            entry.verification.as_str()
                        );
                    }
                    if verify {
                        let report = reg.verify();
                        for line in &report.lines {
                            println!("{line}");
                        }
                        if report.failed() {
                            return ExitCode::from(1);
                        }
                    }
                    println!("{} manifest(s) loaded", reg.manifests().len());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("nexa: {e}");
                    ExitCode::from(1)
                }
            }
        }
        "compat" => {
            let Some(dir) = args.get(1) else {
                return fail("`nexa adapter compat` requires an adapter directory");
            };
            let dir = Path::new(dir);
            let mut query = nexa_adapter::compat::AdapterCompatQuery::default();
            let mut as_json = false;
            let mut registry_json = false;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--json" => as_json = true,
                    "--registry-json" => registry_json = true,
                    "--require-verified" => query.require_verified = true,
                    "--target-nexa" => {
                        i += 1;
                        let Some(v) = args.get(i) else {
                            return fail("missing value for `--target-nexa`");
                        };
                        query.target_nexa = v.clone();
                    }
                    s if s.starts_with("--target-nexa=") => {
                        query.target_nexa = s["--target-nexa=".len()..].to_string();
                    }
                    "--framework-ver" => {
                        i += 1;
                        let Some(v) = args.get(i) else {
                            return fail("missing value for `--framework-ver`");
                        };
                        query.framework_version = Some(v.clone());
                    }
                    s if s.starts_with("--framework-ver=") => {
                        query.framework_version = Some(s["--framework-ver=".len()..].to_string());
                    }
                    other => return fail(format!("unknown `adapter compat` flag `{other}`")),
                }
                i += 1;
            }
            if registry_json {
                let reg = match nexa_adapter::Registry::load_dir(dir) {
                    Ok(r) => r,
                    Err(e) => {
                        eprintln!("nexa: {e}");
                        return ExitCode::from(1);
                    }
                };
                let doc = nexa_adapter::compat::build_compat_registry_v1(&reg, 1_798_134_400);
                println!("{}", doc.to_json());
                return ExitCode::SUCCESS;
            }
            match nexa_adapter::compat::check_registry_compat(dir, &query) {
                Ok(report) => {
                    if as_json {
                        println!("{}", report.to_json());
                    } else {
                        print!("{}", report.format_text());
                    }
                    if report.all_compatible {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::from(1)
                    }
                }
                Err(e) => {
                    eprintln!("nexa: {e}");
                    ExitCode::from(1)
                }
            }
        }
        other => fail(format!("unknown `adapter` subcommand `{other}`")),
    }
}
