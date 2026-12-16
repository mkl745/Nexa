//! Target triples, ABI metadata, and honest verification tiers.

use std::fmt;

/// CPU architecture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TargetArch {
    /// 64-bit x86 (AMD64 / Intel 64).
    X86_64,
    /// 64-bit ARM (ARMv8-A / AArch64).
    Aarch64,
}

impl TargetArch {
    /// Canonical triple component.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64",
            Self::Aarch64 => "aarch64",
        }
    }
}

/// Operating system.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TargetOs {
    /// Linux kernel (including Android userspace).
    Linux,
    /// Microsoft Windows.
    Windows,
    /// Apple macOS (Darwin).
    MacOs,
}

impl TargetOs {
    /// Canonical triple component.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Windows => "windows",
            Self::MacOs => "darwin",
        }
    }
}

/// Userspace libc / ABI environment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TargetEnv {
    /// GNU libc / MinGW-w64.
    Gnu,
    /// Microsoft Visual C runtime.
    Msvc,
    /// Android Bionic.
    Android,
    /// No separate environment component (e.g. Darwin).
    None,
}

impl TargetEnv {
    /// Canonical suffix when non-empty.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gnu => "gnu",
            Self::Msvc => "msvc",
            Self::Android => "android",
            Self::None => "none",
        }
    }
}

/// Byte order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Endianness {
    /// Little-endian.
    Little,
}

/// Honest verification status for a target.
///
/// A target is marked [`SupportTier::Verified`] **only** when compilation,
/// linking, and execution (or artifact validation) are tested in this repo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupportTier {
    /// Compiled, linked, and executed end-to-end.
    Verified,
    /// Descriptor exists and can be passed with a cross-compiler, but unverified.
    Experimental,
    /// Roadmap candidate only; not tested in Phase 05.
    Planned,
}

impl SupportTier {
    /// Lowercase label for reports and artifact metadata JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::Experimental => "experimental",
            Self::Planned => "planned",
        }
    }
}

/// Parsed target triple.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TargetTriple {
    /// Canonical LLVM/Rust-style triple string.
    pub raw: String,
    /// Architecture.
    pub arch: TargetArch,
    /// Operating system.
    pub os: TargetOs,
    /// ABI environment.
    pub env: TargetEnv,
}

impl TargetTriple {
    /// Returns the compile-time host target triple.
    #[must_use]
    pub fn host() -> Self {
        #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
        {
            Self::parse("x86_64-unknown-linux-gnu").expect("host triple")
        }
        #[cfg(all(target_arch = "aarch64", target_os = "linux"))]
        {
            Self::parse("aarch64-unknown-linux-gnu").expect("host triple")
        }
        #[cfg(all(target_arch = "x86_64", target_os = "macos"))]
        {
            Self::parse("x86_64-apple-darwin").expect("host triple")
        }
        #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
        {
            Self::parse("aarch64-apple-darwin").expect("host triple")
        }
        #[cfg(all(target_arch = "x86_64", target_os = "windows", target_env = "msvc"))]
        {
            Self::parse("x86_64-pc-windows-msvc").expect("host triple")
        }
        #[cfg(all(target_arch = "x86_64", target_os = "windows", target_env = "gnu"))]
        {
            Self::parse("x86_64-pc-windows-gnu").expect("host triple")
        }
    }

    /// Parses a supported or roadmap target triple string.
    ///
    /// # Errors
    /// Returns an error message when the triple is unrecognized.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        for spec in known_targets() {
            if spec.triple.raw == trimmed {
                return Ok(spec.triple);
            }
        }
        Err(format!(
            "unsupported target triple `{trimmed}`; known targets: {}",
            known_targets()
                .iter()
                .map(|s| s.triple.raw.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))
    }

    /// Returns `true` if `self` matches the host target.
    #[must_use]
    pub fn is_host(&self) -> bool {
        self.raw == Self::host().raw
    }
}

impl fmt::Display for TargetTriple {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.raw)
    }
}

/// Complete target specification consumed by backends and the linker driver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetSpec {
    /// Triple.
    pub triple: TargetTriple,
    /// Pointer width in bits.
    pub pointer_width_bits: u16,
    /// Endianness.
    pub endianness: Endianness,
    /// Executable filename suffix (e.g. `""` or `".exe"`).
    pub exe_suffix: &'static str,
    /// Object file suffix (e.g. `".o"` or `".obj"`).
    pub obj_suffix: &'static str,
    /// Static library prefix (e.g. `"lib"`).
    pub staticlib_prefix: &'static str,
    /// Static library suffix (e.g. `".a"` or `".lib"`).
    pub staticlib_suffix: &'static str,
    /// Shared library prefix (e.g. `"lib"`).
    pub dylib_prefix: &'static str,
    /// Shared library suffix (e.g. `".so"`, `".dylib"`, `".dll"`).
    pub dylib_suffix: &'static str,
    /// Human-readable C ABI description.
    pub c_abi: &'static str,
    /// Default linker flags applied for this target.
    pub default_link_args: Vec<&'static str>,
    /// Honest verification status.
    pub support_tier: SupportTier,
    /// Notes / caveats.
    pub notes: &'static str,
}

impl TargetSpec {
    /// Looks up the [`TargetSpec`] for `triple`.
    #[must_use]
    pub fn from_triple(triple: &TargetTriple) -> Self {
        known_targets()
            .into_iter()
            .find(|s| s.triple.raw == triple.raw)
            .expect("TargetTriple is always constructed from known_targets")
    }

    /// Returns the host target specification.
    #[must_use]
    pub fn host() -> Self {
        Self::from_triple(&TargetTriple::host())
    }
}

/// Returns all known Phase 05 target specifications (host verified + roadmap).
#[must_use]
pub fn known_targets() -> Vec<TargetSpec> {
    vec![
        TargetSpec {
            triple: TargetTriple {
                raw: "x86_64-unknown-linux-gnu".into(),
                arch: TargetArch::X86_64,
                os: TargetOs::Linux,
                env: TargetEnv::Gnu,
            },
            pointer_width_bits: 64,
            endianness: Endianness::Little,
            exe_suffix: "",
            obj_suffix: ".o",
            staticlib_prefix: "lib",
            staticlib_suffix: ".a",
            dylib_prefix: "lib",
            dylib_suffix: ".so",
            c_abi: "System V AMD64",
            default_link_args: vec!["-lm"],
            support_tier: SupportTier::Verified,
            notes: "Primary verified host target in Phase 05 (gcc 12 / glibc, ASan+UBSan tested).",
        },
        TargetSpec {
            triple: TargetTriple {
                raw: "aarch64-unknown-linux-gnu".into(),
                arch: TargetArch::Aarch64,
                os: TargetOs::Linux,
                env: TargetEnv::Gnu,
            },
            pointer_width_bits: 64,
            endianness: Endianness::Little,
            exe_suffix: "",
            obj_suffix: ".o",
            staticlib_prefix: "lib",
            staticlib_suffix: ".a",
            dylib_prefix: "lib",
            dylib_suffix: ".so",
            c_abi: "AAPCS64",
            default_link_args: vec!["-lm"],
            support_tier: SupportTier::Experimental,
            notes: "Unverified in Phase 05; requires an aarch64-linux-gnu cross-compiler and sysroot.",
        },
        TargetSpec {
            triple: TargetTriple {
                raw: "x86_64-pc-windows-gnu".into(),
                arch: TargetArch::X86_64,
                os: TargetOs::Windows,
                env: TargetEnv::Gnu,
            },
            pointer_width_bits: 64,
            endianness: Endianness::Little,
            exe_suffix: ".exe",
            obj_suffix: ".o",
            staticlib_prefix: "lib",
            staticlib_suffix: ".a",
            dylib_prefix: "",
            dylib_suffix: ".dll",
            c_abi: "Win64",
            default_link_args: vec![],
            support_tier: SupportTier::Planned,
            notes: "Unverified in Phase 05; requires MinGW-w64 toolchain.",
        },
        TargetSpec {
            triple: TargetTriple {
                raw: "x86_64-pc-windows-msvc".into(),
                arch: TargetArch::X86_64,
                os: TargetOs::Windows,
                env: TargetEnv::Msvc,
            },
            pointer_width_bits: 64,
            endianness: Endianness::Little,
            exe_suffix: ".exe",
            obj_suffix: ".obj",
            staticlib_prefix: "",
            staticlib_suffix: ".lib",
            dylib_prefix: "",
            dylib_suffix: ".dll",
            c_abi: "Win64",
            default_link_args: vec![],
            support_tier: SupportTier::Planned,
            notes: "Unverified in Phase 05; requires MSVC / clang-cl.",
        },
        TargetSpec {
            triple: TargetTriple {
                raw: "x86_64-apple-darwin".into(),
                arch: TargetArch::X86_64,
                os: TargetOs::MacOs,
                env: TargetEnv::None,
            },
            pointer_width_bits: 64,
            endianness: Endianness::Little,
            exe_suffix: "",
            obj_suffix: ".o",
            staticlib_prefix: "lib",
            staticlib_suffix: ".a",
            dylib_prefix: "lib",
            dylib_suffix: ".dylib",
            c_abi: "System V AMD64 (Darwin)",
            default_link_args: vec![],
            support_tier: SupportTier::Planned,
            notes: "Unverified in Phase 05; requires Apple Clang / macOS SDK.",
        },
        TargetSpec {
            triple: TargetTriple {
                raw: "aarch64-apple-darwin".into(),
                arch: TargetArch::Aarch64,
                os: TargetOs::MacOs,
                env: TargetEnv::None,
            },
            pointer_width_bits: 64,
            endianness: Endianness::Little,
            exe_suffix: "",
            obj_suffix: ".o",
            staticlib_prefix: "lib",
            staticlib_suffix: ".a",
            dylib_prefix: "lib",
            dylib_suffix: ".dylib",
            c_abi: "Apple ARM64 (AAPCS64)",
            default_link_args: vec![],
            support_tier: SupportTier::Planned,
            notes: "Unverified in Phase 05; requires Apple Clang / macOS SDK.",
        },
        TargetSpec {
            triple: TargetTriple {
                raw: "aarch64-linux-android".into(),
                arch: TargetArch::Aarch64,
                os: TargetOs::Linux,
                env: TargetEnv::Android,
            },
            pointer_width_bits: 64,
            endianness: Endianness::Little,
            exe_suffix: "",
            obj_suffix: ".o",
            staticlib_prefix: "lib",
            staticlib_suffix: ".a",
            dylib_prefix: "lib",
            dylib_suffix: ".so",
            c_abi: "AAPCS64 (Android Bionic)",
            default_link_args: vec!["-lm", "-Wl,-z,max-page-size=16384"],
            support_tier: SupportTier::Planned,
            notes: "Unverified in Phase 05; requires Android NDK r30+ and 16 KiB ELF alignment (Phase 09 gate).",
        },
    ]
}
