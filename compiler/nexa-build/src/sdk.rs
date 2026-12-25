//! SDK / toolchain discovery and `nexa doctor` diagnostics.
//!
//! Discovery order follows `BUILD_ARCHITECTURE.md` §10:
//! 1. explicit CLI flag or `nexa.toml` override;
//! 2. environment variables (`NEXA_CC`, `CC`, `AR`, `STRIP`, `ANDROID_HOME`,
//!    `ANDROID_NDK_HOME`);
//! 3. well-known OS locations — never silent fallback: every probed location
//!    is reported by [`doctor`].

use std::env;
use std::path::{Path, PathBuf};

use nexa_codegen::linker::find_on_path;
use nexa_codegen::{CompilerKind, TargetSpec, Toolchain, discover_toolchain};

use crate::codes;
use crate::manifest::BuildError;

/// One probed requirement reported by `nexa doctor`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoctorCheck {
    /// Requirement name (e.g. `"cc"`).
    pub name: String,
    /// Whether the requirement is satisfied.
    pub ok: bool,
    /// Discovered path or value.
    pub detail: String,
    /// How it was discovered (`cli`, `env:CC`, `PATH`, ...).
    pub source: String,
    /// Remediation hint when `ok` is false.
    pub hint: Option<String>,
}

/// Full toolchain report for the requested target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoctorReport {
    /// Checks in display order.
    pub checks: Vec<DoctorCheck>,
}

impl DoctorReport {
    /// Whether every required check passed.
    #[must_use]
    pub fn all_ok(&self) -> bool {
        self.checks.iter().all(|c| c.ok)
    }
}

/// Default cross-compiler triples for non-host targets.
fn cross_compiler_candidates(target: &TargetSpec) -> Vec<String> {
    if target.triple.is_host() {
        return Vec::new();
    }
    match (
        target.triple.arch.as_str(),
        target.triple.os.as_str(),
        target.triple.env.as_str(),
    ) {
        ("aarch64", "linux", "gnu") => vec![
            "aarch64-linux-gnu-gcc".into(),
            "aarch64-linux-gnu-cc".into(),
            "clang".into(),
        ],
        ("x86_64", "windows", "gnu") => vec!["x86_64-w64-mingw32-gcc".into()],
        ("aarch64", "linux", "android") => {
            vec!["aarch64-linux-android-clang".into(), "clang".into()]
        }
        _ => vec!["clang".into()],
    }
}

/// Probes the host/native toolchain for `target`, honoring `cc_override`.
///
/// Precedence: explicit `--cc` → `NEXA_CC` → `CC` → cross-prefixed compilers →
/// `cc`/`gcc`/`clang` on `PATH`; archiver and stripper via `AR`/`STRIP` or
/// `PATH`.
///
/// # Errors
/// Returns `E0822` when no C compiler can be found.
pub fn discover_for_target(
    cc_override: Option<&Path>,
    target: &TargetSpec,
) -> Result<Toolchain, BuildError> {
    discover_toolchain(cc_override, target)
        .map_err(|msg| BuildError::plain(codes::E0822, msg, None))
}

/// Describes how the C compiler was located (for `doctor` output).
#[must_use]
pub fn describe_cc_source(cc_override: Option<&Path>, target: &TargetSpec) -> (String, String) {
    if let Some(path) = cc_override {
        return (format!("cli:{}", path.display()), "cli".into());
    }
    if let Some(v) = env::var_os("NEXA_CC").filter(|s| !s.is_empty()) {
        return (
            format!("env:NEXA_CC={}", v.to_string_lossy()),
            "env:NEXA_CC".into(),
        );
    }
    if let Some(v) = env::var_os("CC").filter(|s| !s.is_empty()) {
        return (format!("env:CC={}", v.to_string_lossy()), "env:CC".into());
    }
    for candidate in cross_compiler_candidates(target) {
        if find_on_path(Path::new(&candidate)).is_some() {
            return (candidate.clone(), "PATH(cross)".into());
        }
    }
    for name in ["cc", "gcc", "clang"] {
        if let Some(found) = find_on_path(Path::new(name)) {
            return (found.display().to_string(), "PATH".into());
        }
    }
    (
        "not found (checked NEXA_CC, CC, cross prefix, cc/gcc/clang)".into(),
        "none".into(),
    )
}

/// Runs the full `nexa doctor` probe set for `target`.
#[must_use]
pub fn doctor(cc_override: Option<&Path>, target: &TargetSpec) -> DoctorReport {
    let mut checks = Vec::new();

    // 1. C compiler.
    match discover_for_target(cc_override, target) {
        Ok(toolchain) => {
            let (_detail, source) = describe_cc_source(cc_override, target);
            checks.push(DoctorCheck {
                name: "C compiler".into(),
                ok: true,
                detail: format!(
                    "{} ({}) — {}",
                    toolchain.cc.display(),
                    plan_kind(toolchain.kind),
                    toolchain.version_line
                ),
                source,
                hint: None,
            });
            checks.push(DoctorCheck {
                name: "archiver".into(),
                ok: toolchain.ar.is_some(),
                detail: toolchain
                    .ar
                    .as_ref()
                    .map_or_else(|| "not found".to_string(), |p| p.display().to_string()),
                source: if env::var_os("AR").is_some() {
                    "env:AR/PATH".into()
                } else {
                    "PATH".into()
                },
                hint: if toolchain.ar.is_some() {
                    None
                } else {
                    Some("install binutils (`ar`) to build static libraries".into())
                },
            });
            checks.push(DoctorCheck {
                name: "strip".into(),
                ok: toolchain.strip.is_some(),
                detail: toolchain
                    .strip
                    .as_ref()
                    .map_or_else(|| "not found".to_string(), |p| p.display().to_string()),
                source: if env::var_os("STRIP").is_some() {
                    "env:STRIP/PATH".into()
                } else {
                    "PATH".into()
                },
                hint: if toolchain.strip.is_some() {
                    None
                } else {
                    Some("optional: install binutils (`strip`) for --strip builds".into())
                },
            });
        }
        Err(err) => {
            let (detail, source) = describe_cc_source(cc_override, target);
            checks.push(DoctorCheck {
                name: "C compiler".into(),
                ok: false,
                detail: format!("{detail} — {}", err.message),
                source,
                hint: Some("install gcc/clang, or set NEXA_CC / CC, or pass --cc".into()),
            });
            checks.push(DoctorCheck {
                name: "archiver".into(),
                ok: false,
                detail: "unknown (no toolchain)".into(),
                source: "none".into(),
                hint: None,
            });
            checks.push(DoctorCheck {
                name: "strip".into(),
                ok: false,
                detail: "unknown (no toolchain)".into(),
                source: "none".into(),
                hint: None,
            });
        }
    }

    // 2. Target support tier.
    let tier = target.support_tier.as_str();
    checks.push(DoctorCheck {
        name: "target".into(),
        ok: target.support_tier != nexa_codegen::SupportTier::Planned,
        detail: format!("{} ({tier}): {}", target.triple.raw, target.notes),
        source: "built-in".into(),
        hint: if target.support_tier == nexa_codegen::SupportTier::Planned {
            Some(format!(
                "target `{}` is roadmapped but not verified in this release",
                target.triple.raw
            ))
        } else {
            None
        },
    });

    // 3. Android SDK / NDK (only relevant for the Android target).
    if target.triple.env.as_str() == "android" {
        let android_home = env::var_os("ANDROID_HOME").map(PathBuf::from);
        let ndk_home = env::var_os("ANDROID_NDK_HOME").map(PathBuf::from);
        let ndk_present = ndk_home.as_ref().is_some_and(|p| p.is_dir())
            || android_home
                .as_ref()
                .is_some_and(|home| home.join("ndk").is_dir());
        checks.push(DoctorCheck {
            name: "Android NDK".into(),
            ok: ndk_present,
            detail: ndk_home
                .as_ref()
                .map(|p| p.display().to_string())
                .or_else(|| {
                    android_home
                        .as_ref()
                        .map(|p| p.join("ndk").display().to_string())
                })
                .unwrap_or_else(|| "not found".into()),
            source: if env::var_os("ANDROID_NDK_HOME").is_some() {
                "env:ANDROID_NDK_HOME".into()
            } else if env::var_os("ANDROID_HOME").is_some() {
                "env:ANDROID_HOME".into()
            } else {
                "none".into()
            },
            hint: if ndk_present {
                None
            } else {
                Some("install Android NDK r30+ and set ANDROID_NDK_HOME (or ANDROID_HOME)".into())
            },
        });
    }

    // 4. Cache location.
    let cache = crate::cas::CachePaths::discover();
    checks.push(DoctorCheck {
        name: "build cache".into(),
        ok: true,
        detail: cache.root.display().to_string(),
        source: if env::var_os("NEXA_CACHE_DIR").is_some() {
            "env:NEXA_CACHE_DIR".into()
        } else if env::var_os("XDG_CACHE_HOME").is_some() {
            "env:XDG_CACHE_HOME".into()
        } else {
            "default".into()
        },
        hint: None,
    });

    // 5. SOURCE_DATE_EPOCH (informational).
    let sde = env::var_os("SOURCE_DATE_EPOCH");
    checks.push(DoctorCheck {
        name: "SOURCE_DATE_EPOCH".into(),
        ok: true,
        detail: sde.as_ref().map_or_else(
            || "unset (reproducible builds default to 0)".into(),
            |v| v.to_string_lossy().into_owned(),
        ),
        source: if sde.is_some() {
            "env".into()
        } else {
            "default".into()
        },
        hint: None,
    });

    // 6. Optional host C debuggers (gdb/lldb) — informational only, never fails `nexa doctor`.
    let gdb = crate::debug_status::probe_host_debugger("gdb");
    let lldb = crate::debug_status::probe_host_debugger("lldb");
    let dbg_summary = match (&gdb.path, &lldb.path) {
        (Some(g), Some(l)) => format!(
            "optional: gdb ({}), lldb ({}) [host C-debugger only; Nexa DAP not implemented]",
            g.display(),
            l.display()
        ),
        (Some(g), None) => format!(
            "optional: gdb ({}), lldb (not found) [host C-debugger only; Nexa DAP not implemented]",
            g.display()
        ),
        (None, Some(l)) => format!(
            "optional: gdb (not found), lldb ({}) [host C-debugger only; Nexa DAP not implemented]",
            l.display()
        ),
        (None, None) => {
            "optional: gdb (not found), lldb (not found) [host C-debugger only; Nexa DAP not implemented]"
                .into()
        }
    };
    checks.push(DoctorCheck {
        name: "host debugger (gdb/lldb)".into(),
        ok: true,
        detail: dbg_summary,
        source: "PATH".into(),
        hint: Some(
            "optional — required only for manual host C debugging; Nexa DAP (D2) is deferred"
                .into(),
        ),
    });

    // 7. Optional Linux `perf` CPU profiler — informational only, never fails `nexa doctor`.
    let perf_probe = crate::profiler::probe_linux_perf();
    let perf_detail = if perf_probe.probe_permitted {
        format!(
            "optional: available ({}, perf_event_paranoid={:?})",
            perf_probe.perf_version.as_deref().unwrap_or("perf"),
            perf_probe.perf_event_paranoid
        )
    } else {
        format!(
            "optional: unavailable — {}",
            perf_probe
                .unavailable_reason
                .as_deref()
                .unwrap_or("perf not found or restricted")
        )
    };
    checks.push(DoctorCheck {
        name: "host profiler (linux perf)".into(),
        ok: true,
        detail: perf_detail,
        source: "PATH+kernel".into(),
        hint: Some("optional — required only for `nexa profile cpu`; `nexa profile --build` works without perf".into()),
    });

    DoctorReport { checks }
}

fn plan_kind(kind: CompilerKind) -> &'static str {
    match kind {
        CompilerKind::Gcc => "gcc",
        CompilerKind::Clang => "clang",
        CompilerKind::Unknown => "cc",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_doctor_finds_a_c_compiler_in_this_repo_ci_environment() {
        let target = TargetSpec::host();
        let report = doctor(None, &target);
        let cc = report
            .checks
            .iter()
            .find(|c| c.name == "C compiler")
            .unwrap();
        // The test environment must have a C compiler (Phase 5 requirement).
        assert!(cc.ok, "no C compiler found: {}", cc.detail);
        assert!(
            cc.detail.contains("gcc") || cc.detail.contains("clang") || cc.detail.contains("cc")
        );
    }

    #[test]
    fn explicit_cc_override_is_reported() {
        let target = TargetSpec::host();
        let report = doctor(Some(Path::new("/usr/bin/gcc")), &target);
        let cc = report
            .checks
            .iter()
            .find(|c| c.name == "C compiler")
            .unwrap();
        assert_eq!(cc.source, "cli");
        assert!(cc.detail.contains("/usr/bin/gcc"));
    }

    #[test]
    fn planned_target_reports_honest_tier() {
        let target = TargetSpec::from_triple(
            &nexa_codegen::TargetTriple::parse("x86_64-pc-windows-gnu").unwrap(),
        );
        let report = doctor(None, &target);
        let check = report.checks.iter().find(|c| c.name == "target").unwrap();
        assert!(!check.ok);
        assert!(check.detail.contains("planned"));
        assert!(check.hint.is_some());
    }
}
