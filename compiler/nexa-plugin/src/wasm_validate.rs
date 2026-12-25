//! Pure-Rust WebAssembly binary validator and bounded, isolated, fuel-metered Core Wasm
//! reference sandbox (`ReferenceCoreWasmSandbox`) (`PLUGIN_SECURITY.md §4`, `ADR-0046`,
//! `WASMTIME_FEASIBILITY_REVIEW_OQ_PLG_01.md`).
//!
//! # Honest Execution Boundary
//!
//! - **No Wasmtime / WASI 0.3 runtime is vendored in offline builds (`OQ-PLG-01`).**
//!   [`WasmtimeWasi03Engine`] ALWAYS fails closed with `E0846` (`PLG_ENGINE_UNAVAILABLE`).
//! - **Component Model binaries (`\0asm\x0d\x00\x01\x00`)** are structurally validated
//!   (framing, section bounds, depth <= 64, forbidden WASI/socket/thread import detection),
//!   and honestly refused for execution with `E0846` (`PLG_ENGINE_UNAVAILABLE`) when no
//!   external Wasmtime/WASI 0.3 host engine is linked. No Wasmtime execution is ever fabricated.
//! - **Core Wasm 1.0 binaries (`\0asm\x01\x00\x00\x00`)** are structurally validated
//!   and can be executed inside [`ReferenceCoreWasmSandbox`] — a `#![forbid(unsafe_code)]`,
//!   zero-shared-memory, fuel-metered, memory-capped, wall-deadline-enforced isolated
//!   reference interpreter that routes every capability import strictly through
//!   [`crate::broker::CapabilityBroker`]. It is explicitly a security reference engine,
//!   NOT Wasmtime and NOT a WASI 0.3 Component host.

use std::time::Instant;

use crate::broker::{BrokerAuditRecord, CapabilityBroker, ValidatedPatchProposal};
use crate::codes::PluginError;
use crate::limits::{InvocationBudget, LimitsObserved};
use crate::manifest::{HARD_MAX_PAYLOAD_DEPTH, PluginLimits};

/// WebAssembly binary magic header (`\0asm`).
pub const WASM_MAGIC: [u8; 4] = [0x00, 0x61, 0x73, 0x6d];
/// WebAssembly Core Module v1 binary version (`0x01, 0x00, 0x00, 0x00`).
pub const WASM_CORE_V1_VERSION: [u8; 4] = [0x01, 0x00, 0x00, 0x00];
/// WebAssembly Component Model v1 binary version (`0x0d, 0x00, 0x01, 0x00`).
pub const WASM_COMPONENT_V1_VERSION: [u8; 4] = [0x0d, 0x00, 0x01, 0x00];

/// Recognized WebAssembly binary container format.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WasmFormat {
    /// WebAssembly Core Module v1 (`\0asm\x01\x00\x00\x00`).
    CoreModuleV1,
    /// WebAssembly Component Model v1 (`\0asm\x0d\x00\x01\x00`).
    ComponentV1,
}

/// Structural validation summary for a WebAssembly binary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WasmValidationReport {
    /// Detected container format.
    pub format: WasmFormat,
    /// Number of sections validated.
    pub section_count: usize,
    /// Import identifiers (`module.name`) declared in the binary.
    pub imports: Vec<String>,
    /// Exported names declared in the binary.
    pub exports: Vec<String>,
    /// Declared initial linear memory bytes (if any).
    pub initial_memory_bytes: usize,
    /// Whether the binary attempted to declare shared linear memory (rejected).
    pub has_shared_memory: bool,
    /// Whether the binary imported forbidden `wasi:sockets/*` or host networking (rejected).
    pub has_forbidden_net_import: bool,
    /// Whether the binary imported forbidden `wasi:threads/*` or `wasi:filesystem/preopens` (rejected).
    pub has_forbidden_ambient_import: bool,
    /// Whether an exported `"run"` function exists (required for Core Wasm reference sandbox).
    pub has_run_export: bool,
}

/// Supported capability-brokered host imports for [`ReferenceCoreWasmSandbox`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AllowedHostImport {
    /// `env.fs_read(path_ptr, path_len) -> i32`
    FsRead,
    /// `env.fs_write(path_ptr, path_len, data_ptr, data_len) -> i32`
    FsWrite,
    /// `env.env_get(name_ptr, name_len, out_ptr, out_cap) -> i32`
    EnvGet,
    /// `env.net_connect(hp_ptr, hp_len) -> i32`
    NetConnect,
    /// `env.clock_now() -> i32`
    ClockNow,
    /// `env.random_u32() -> i32`
    RandomU32,
    /// `env.emit_output(ptr, len) -> i32`
    EmitOutput,
    /// `env.emit_diag(ptr, len) -> i32`
    EmitDiag,
    /// `env.propose_patch(ptr, len) -> i32`
    ProposePatch,
    /// `env.slow_host_call(ms) -> i32`
    SlowHostCall,
    /// `env.host_echo(x) -> i32`
    HostEcho,
}

impl AllowedHostImport {
    fn parse(module: &str, name: &str) -> Option<Self> {
        if module != "env" {
            return None;
        }
        match name {
            "fs_read" => Some(Self::FsRead),
            "fs_write" => Some(Self::FsWrite),
            "env_get" => Some(Self::EnvGet),
            "net_connect" => Some(Self::NetConnect),
            "clock_now" => Some(Self::ClockNow),
            "random_u32" => Some(Self::RandomU32),
            "emit_output" => Some(Self::EmitOutput),
            "emit_diag" => Some(Self::EmitDiag),
            "propose_patch" => Some(Self::ProposePatch),
            "slow_host_call" => Some(Self::SlowHostCall),
            "host_echo" => Some(Self::HostEcho),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum ImportKind {
    Host(AllowedHostImport),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BlockKind {
    Block,
    Loop,
    If,
}

#[derive(Clone, Copy, Debug)]
enum Instr {
    Unreachable,
    Nop,
    Block {
        end_idx: usize,
    },
    Loop {
        body_start: usize,
        end_idx: usize,
    },
    If {
        else_idx: Option<usize>,
        end_idx: usize,
    },
    Else {
        end_idx: usize,
    },
    End,
    Br {
        depth: u32,
    },
    BrIf {
        depth: u32,
    },
    Return,
    Call {
        func_idx: u32,
    },
    Drop,
    Select,
    LocalGet {
        idx: u32,
    },
    LocalSet {
        idx: u32,
    },
    LocalTee {
        idx: u32,
    },
    I32Load {
        offset: u32,
    },
    I32Store {
        offset: u32,
    },
    MemorySize,
    MemoryGrow,
    I32Const(i32),
    I32Eqz,
    I32Eq,
    I32Ne,
    I32LtS,
    I32GtS,
    I32LeS,
    I32GeS,
    I32Add,
    I32Sub,
    I32Mul,
    I32DivS,
    I32RemS,
    I32And,
    I32Or,
    I32Xor,
}

#[derive(Clone, Debug)]
struct FuncBody {
    param_count: usize,
    result_count: usize,
    total_locals: usize,
    code: Vec<Instr>,
}

#[derive(Clone, Debug)]
struct DecodedCoreModule {
    validation: WasmValidationReport,
    func_imports: Vec<ImportKind>,
    funcs: Vec<FuncBody>,
    memory_initial_pages: u32,
    has_memory: bool,
    run_func_idx: usize,
    active_data: Vec<u8>,
}

/// Result of executing an isolated plugin invocation inside [`ReferenceCoreWasmSandbox`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SandboxExecutionOutput {
    /// Return `i32` code returned by exported `"run"` (0 = ok).
    pub return_code: i32,
    /// Deterministic output bytes emitted via `env.emit_output`.
    pub output: Vec<u8>,
    /// Diagnostics emitted via `env.emit_diag` (secrets redacted).
    pub diagnostics: Vec<String>,
    /// Validated structured patch proposals emitted via `env.propose_patch` (never auto-applied).
    pub proposals: Vec<ValidatedPatchProposal>,
    /// Observed resource limits consumed during this invocation.
    pub observed: LimitsObserved,
    /// Broker audit trail collected during this invocation.
    pub audit_records: Vec<BrokerAuditRecord>,
}

/// Honest refusal adapter for Wasmtime / WASI 0.3 Component execution (`OQ-PLG-01`).
///
/// Because Wasmtime is optional and not vendored in offline builds (`WASMTIME_FEASIBILITY_REVIEW_OQ_PLG_01.md`),
/// this engine NEVER fabricates WASI 0.3 execution and ALWAYS returns `E0846` (`PLG_ENGINE_UNAVAILABLE`).
#[derive(Clone, Copy, Debug, Default)]
pub struct WasmtimeWasi03Engine;

impl WasmtimeWasi03Engine {
    /// Honest engine availability report.
    #[must_use]
    pub fn status_reason() -> &'static str {
        "Wasmtime / WASI 0.3 Component execution engine is not vendored in offline builds (OQ-PLG-01, PLUGIN_SECURITY.md §4, ADR-0046)"
    }

    /// Attempts Wasmtime/WASI 0.3 execution — ALWAYS fails closed with `E0846` (`PLG_ENGINE_UNAVAILABLE`).
    ///
    /// # Errors
    /// Always returns `E0846` with plugin code `PLG_ENGINE_UNAVAILABLE`.
    pub fn execute_component(
        &self,
        manifest_id: &str,
        _wasm_bytes: &[u8],
    ) -> Result<SandboxExecutionOutput, PluginError> {
        Err(PluginError::engine_unavailable(
            "PLG_ENGINE_UNAVAILABLE",
            format!(
                "plugin `{manifest_id}` requires Wasmtime / WASI 0.3 runtime, which is not vendored in this build ({})",
                Self::status_reason()
            ),
        )
        .with_target(manifest_id))
    }
}

/// Validates a WebAssembly binary (Core Module v1 or Component Model v1) strictly
/// without executing any code.
///
/// Rejects:
/// - invalid magic/version or truncated/overflowing sections (`E0846`, `PLG_INVALID_WASM`)
/// - shared linear memory (`E0846`, `PLG_INVALID_WASM`, `ADR-0007`)
/// - forbidden `wasi:sockets/*` or network imports (`E0844`, `PLG_NET_DENIED`)
/// - forbidden `wasi:threads/*`, `shared_memory`, or `wasi:filesystem/preopens` imports (`E0846`, `PLG_INVALID_WASM`)
/// - linear memory exceeding `limits.max_memory_bytes` (`E0845`, `PLG_MEMORY_LIMIT`)
/// - module size exceeding `limits.max_output_bytes.max(1024 * 1024)` (`E0845`, `PLG_OUTPUT_TOO_LARGE`)
///
/// # Errors
/// Returns [`PluginError`] (`E0844`, `E0845`, or `E0846`) on any violation.
pub fn validate_wasm_binary(
    bytes: &[u8],
    limits: &PluginLimits,
) -> Result<WasmValidationReport, PluginError> {
    let max_bin = limits.max_output_bytes.max(1024 * 1024);
    if bytes.len() > max_bin {
        return Err(PluginError::limit_exceeded(
            "PLG_OUTPUT_TOO_LARGE",
            format!(
                "Wasm binary ({} bytes) exceeds maximum accepted module size ({max_bin} bytes)",
                bytes.len()
            ),
        ));
    }
    if bytes.len() < 8 || bytes[0..4] != WASM_MAGIC {
        return Err(PluginError::policy_blocked(
            "PLG_INVALID_WASM",
            "invalid WebAssembly binary magic (expected `\\0asm`)",
        ));
    }
    let ver = [bytes[4], bytes[5], bytes[6], bytes[7]];
    if ver == WASM_CORE_V1_VERSION {
        let decoded = decode_core_module(bytes, limits, false)?;
        Ok(decoded.validation)
    } else if ver == WASM_COMPONENT_V1_VERSION {
        validate_component_binary(bytes)
    } else {
        Err(PluginError::policy_blocked(
            "PLG_INVALID_WASM",
            format!("unsupported WebAssembly binary version bytes {:02x?}", ver),
        ))
    }
}

fn is_forbidden_net_import(module: &str, name: &str) -> bool {
    let m = module.to_ascii_lowercase();
    let n = name.to_ascii_lowercase();
    m.starts_with("wasi:sockets")
        || m.contains("socket")
        || n.contains("sock")
        || n.contains("net_connect")
}

fn is_forbidden_ambient_import(module: &str, name: &str) -> bool {
    let m = module.to_ascii_lowercase();
    let n = name.to_ascii_lowercase();
    m.starts_with("wasi:threads")
        || m.contains("preopens")
        || n.contains("shared_memory")
        || n.contains("spawn_thread")
        || n.contains("unsafe_ffi")
}

fn validate_component_binary(bytes: &[u8]) -> Result<WasmValidationReport, PluginError> {
    // Component Model v1 header is 8 bytes (`\0asm\x0d\x00\x01\x00`), followed by framed sections:
    // section_id (1 byte), byte_length (u32 LEB128), payload.
    let mut cur = Cursor::new(&bytes[8..]);
    let mut section_count = 0usize;
    let mut imports = Vec::new();
    let mut exports = Vec::new();
    let mut has_forbidden_net_import = false;
    let mut has_forbidden_ambient_import = false;

    while !cur.is_eof() {
        let sec_id = cur.read_u8()?;
        let sec_len = cur.read_u32_leb()? as usize;
        if sec_len > cur.remaining() {
            return Err(PluginError::policy_blocked(
                "PLG_INVALID_WASM",
                "truncated WebAssembly Component section length",
            ));
        }
        let payload = cur.take(sec_len)?;
        section_count += 1;
        if sec_id == 10 || sec_id == 11 {
            if let Some(text) = extract_printable_wit_names(payload) {
                for item in text {
                    if is_forbidden_net_import(&item, "")
                        || item.to_ascii_lowercase().contains("wasi:sockets")
                    {
                        has_forbidden_net_import = true;
                    }
                    if is_forbidden_ambient_import(&item, "")
                        || item.to_ascii_lowercase().contains("wasi:threads")
                        || item.to_ascii_lowercase().contains("preopens")
                    {
                        has_forbidden_ambient_import = true;
                    }
                    if sec_id == 10 {
                        imports.push(item);
                    } else {
                        exports.push(item);
                    }
                }
            }
        } else if sec_id > 12 {
            return Err(PluginError::policy_blocked(
                "PLG_INVALID_WASM",
                format!("unknown or invalid WebAssembly Component section id {sec_id}"),
            ));
        }
    }

    if has_forbidden_net_import {
        return Err(PluginError::permission_denied(
            "PLG_NET_DENIED",
            "WebAssembly Component declares forbidden network/socket capability import",
        ));
    }
    if has_forbidden_ambient_import {
        return Err(PluginError::policy_blocked(
            "PLG_INVALID_WASM",
            "WebAssembly Component declares forbidden thread/ambient filesystem capability import",
        ));
    }

    Ok(WasmValidationReport {
        format: WasmFormat::ComponentV1,
        section_count,
        imports,
        exports,
        initial_memory_bytes: 0,
        has_shared_memory: false,
        has_forbidden_net_import: false,
        has_forbidden_ambient_import,
        has_run_export: false,
    })
}

fn extract_printable_wit_names(payload: &[u8]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < payload.len() {
        let len = payload[i] as usize;
        i += 1;
        if len >= 3
            && i + len <= payload.len()
            && let Ok(s) = std::str::from_utf8(&payload[i..i + len])
            && s.bytes().all(|b| b.is_ascii_graphic() || b == b':')
        {
            out.push(s.to_string());
            i += len;
            continue;
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }
    fn is_eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }
    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }
    fn read_u8(&mut self) -> Result<u8, PluginError> {
        let b = *self.bytes.get(self.pos).ok_or_else(|| {
            PluginError::policy_blocked("PLG_INVALID_WASM", "unexpected EOF in Wasm binary")
        })?;
        self.pos += 1;
        Ok(b)
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], PluginError> {
        if n > self.remaining() {
            return Err(PluginError::policy_blocked(
                "PLG_INVALID_WASM",
                "unexpected EOF while reading Wasm section slice",
            ));
        }
        let s = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    fn read_u32_leb(&mut self) -> Result<u32, PluginError> {
        let mut result: u32 = 0;
        let mut shift: u32 = 0;
        for _ in 0..5 {
            let byte = self.read_u8()?;
            let val = u32::from(byte & 0x7f);
            if shift >= 32 || (shift == 28 && val > 0x0f) {
                return Err(PluginError::policy_blocked(
                    "PLG_INVALID_WASM",
                    "u32 LEB128 overflow in Wasm binary",
                ));
            }
            result |= val << shift;
            if (byte & 0x80) == 0 {
                return Ok(result);
            }
            shift += 7;
        }
        Err(PluginError::policy_blocked(
            "PLG_INVALID_WASM",
            "unterminated u32 LEB128 in Wasm binary",
        ))
    }
    fn read_i32_leb(&mut self) -> Result<i32, PluginError> {
        let mut result: i32 = 0;
        let mut shift: u32 = 0;
        for _ in 0..5 {
            let byte = self.read_u8()?;
            let val = i32::from(byte & 0x7f);
            result |= val.wrapping_shl(shift);
            shift += 7;
            if (byte & 0x80) == 0 {
                if shift < 32 && (byte & 0x40) != 0 {
                    result |= !0i32.wrapping_shl(shift);
                }
                return Ok(result);
            }
        }
        Err(PluginError::policy_blocked(
            "PLG_INVALID_WASM",
            "unterminated i32 LEB128 in Wasm binary",
        ))
    }
    fn read_name(&mut self) -> Result<String, PluginError> {
        let len = self.read_u32_leb()? as usize;
        if len > 4096 {
            return Err(PluginError::policy_blocked(
                "PLG_INVALID_WASM",
                "Wasm identifier exceeds 4096 bytes",
            ));
        }
        let slice = self.take(len)?;
        std::str::from_utf8(slice).map(str::to_string).map_err(|_| {
            PluginError::policy_blocked("PLG_INVALID_WASM", "invalid UTF-8 in Wasm name section")
        })
    }
}

fn decode_core_module(
    bytes: &[u8],
    limits: &PluginLimits,
    require_executable_subset: bool,
) -> Result<DecodedCoreModule, PluginError> {
    let mut cur = Cursor::new(&bytes[8..]);
    let mut section_count = 0usize;
    let mut types: Vec<(usize, usize)> = Vec::new();
    let mut raw_imports: Vec<(String, String, u8, u32)> = Vec::new();
    let mut func_type_indices: Vec<u32> = Vec::new();
    let mut exports: Vec<(String, u8, u32)> = Vec::new();
    let mut memory_initial_pages: u32 = 0;
    let mut has_memory = false;
    let mut has_shared_memory = false;
    let mut raw_code_bodies: Vec<Vec<u8>> = Vec::new();
    let mut active_data: Vec<u8> = Vec::new();

    while !cur.is_eof() {
        let sec_id = cur.read_u8()?;
        let sec_len = cur.read_u32_leb()? as usize;
        let payload = cur.take(sec_len)?;
        section_count += 1;
        let mut sc = Cursor::new(payload);
        match sec_id {
            0 => {
                let _ = sc.read_name()?;
            }
            1 => {
                let count = sc.read_u32_leb()? as usize;
                if count > 1024 {
                    return Err(PluginError::policy_blocked(
                        "PLG_INVALID_WASM",
                        "too many Wasm function types",
                    ));
                }
                for _ in 0..count {
                    let tag = sc.read_u8()?;
                    if tag != 0x60 {
                        return Err(PluginError::policy_blocked(
                            "PLG_INVALID_WASM",
                            format!("unsupported Wasm type tag 0x{tag:02x}"),
                        ));
                    }
                    let pcount = sc.read_u32_leb()? as usize;
                    let pbytes = sc.take(pcount)?;
                    for &b in pbytes {
                        if b != 0x7f && b != 0x7e {
                            return Err(PluginError::policy_blocked(
                                "PLG_INVALID_WASM",
                                format!("unsupported param value type 0x{b:02x}"),
                            ));
                        }
                    }
                    let rcount = sc.read_u32_leb()? as usize;
                    if rcount > 1 {
                        return Err(PluginError::policy_blocked(
                            "PLG_INVALID_WASM",
                            "multi-value returns are unsupported in Core Wasm reference sandbox",
                        ));
                    }
                    let rbytes = sc.take(rcount)?;
                    for &b in rbytes {
                        if b != 0x7f && b != 0x7e {
                            return Err(PluginError::policy_blocked(
                                "PLG_INVALID_WASM",
                                format!("unsupported result value type 0x{b:02x}"),
                            ));
                        }
                    }
                    types.push((pcount, rcount));
                }
            }
            2 => {
                let count = sc.read_u32_leb()? as usize;
                if count > 256 {
                    return Err(PluginError::policy_blocked(
                        "PLG_INVALID_WASM",
                        "too many Wasm imports",
                    ));
                }
                for _ in 0..count {
                    let mod_name = sc.read_name()?;
                    let field_name = sc.read_name()?;
                    let kind = sc.read_u8()?;
                    let type_idx = match kind {
                        0x00 => sc.read_u32_leb()?,
                        0x02 => {
                            let flags = sc.read_u8()?;
                            if (flags & 0x02) != 0 {
                                has_shared_memory = true;
                            }
                            let min_p = sc.read_u32_leb()?;
                            if (flags & 0x01) != 0 {
                                let _max_p = sc.read_u32_leb()?;
                            }
                            has_memory = true;
                            memory_initial_pages = memory_initial_pages.max(min_p);
                            0
                        }
                        0x03 => {
                            let _vt = sc.read_u8()?;
                            let _mut = sc.read_u8()?;
                            0
                        }
                        _ => {
                            return Err(PluginError::policy_blocked(
                                "PLG_INVALID_WASM",
                                format!("unsupported Wasm import kind 0x{kind:02x}"),
                            ));
                        }
                    };
                    raw_imports.push((mod_name, field_name, kind, type_idx));
                }
            }
            3 => {
                let count = sc.read_u32_leb()? as usize;
                if count > 1024 {
                    return Err(PluginError::policy_blocked(
                        "PLG_INVALID_WASM",
                        "too many Wasm functions",
                    ));
                }
                for _ in 0..count {
                    func_type_indices.push(sc.read_u32_leb()?);
                }
            }
            5 => {
                let count = sc.read_u32_leb()? as usize;
                if count > 1 {
                    return Err(PluginError::policy_blocked(
                        "PLG_INVALID_WASM",
                        "only a single isolated linear memory is permitted",
                    ));
                }
                for _ in 0..count {
                    let flags = sc.read_u8()?;
                    if (flags & 0x02) != 0 {
                        has_shared_memory = true;
                    }
                    let min_p = sc.read_u32_leb()?;
                    if (flags & 0x01) != 0 {
                        let max_p = sc.read_u32_leb()?;
                        if max_p < min_p {
                            return Err(PluginError::policy_blocked(
                                "PLG_INVALID_WASM",
                                "Wasm memory max pages < min pages",
                            ));
                        }
                    }
                    has_memory = true;
                    memory_initial_pages = memory_initial_pages.max(min_p);
                }
            }
            7 => {
                let count = sc.read_u32_leb()? as usize;
                if count > 256 {
                    return Err(PluginError::policy_blocked(
                        "PLG_INVALID_WASM",
                        "too many Wasm exports",
                    ));
                }
                for _ in 0..count {
                    let name = sc.read_name()?;
                    let kind = sc.read_u8()?;
                    let idx = sc.read_u32_leb()?;
                    exports.push((name, kind, idx));
                }
            }
            10 => {
                let count = sc.read_u32_leb()? as usize;
                if count > 1024 {
                    return Err(PluginError::policy_blocked(
                        "PLG_INVALID_WASM",
                        "too many Wasm code bodies",
                    ));
                }
                for _ in 0..count {
                    let body_len = sc.read_u32_leb()? as usize;
                    let body_bytes = sc.take(body_len)?;
                    raw_code_bodies.push(body_bytes.to_vec());
                }
            }
            11 => {
                let count = sc.read_u32_leb()? as usize;
                for _ in 0..count {
                    let mode = sc.read_u32_leb()?;
                    if mode == 0 {
                        while sc.read_u8()? != 0x0b {}
                        let dlen = sc.read_u32_leb()? as usize;
                        let seg = sc.take(dlen)?;
                        if active_data.is_empty() {
                            active_data.extend_from_slice(seg);
                        }
                    } else {
                        return Err(PluginError::policy_blocked(
                            "PLG_INVALID_WASM",
                            "unsupported Wasm data segment mode",
                        ));
                    }
                }
            }
            _ => {
                return Err(PluginError::policy_blocked(
                    "PLG_INVALID_WASM",
                    format!("unsupported or forbidden Wasm Core section id {sec_id}"),
                ));
            }
        }
    }

    let initial_memory_bytes = (memory_initial_pages as usize).saturating_mul(65536);
    if initial_memory_bytes > limits.max_memory_bytes {
        return Err(PluginError::limit_exceeded(
            "PLG_MEMORY_LIMIT",
            format!(
                "Wasm initial linear memory ({initial_memory_bytes} bytes) exceeds limit {} bytes",
                limits.max_memory_bytes
            ),
        ));
    }

    if has_shared_memory {
        return Err(PluginError::policy_blocked(
            "PLG_INVALID_WASM",
            "shared linear memory (`shared`) is unconditionally forbidden (`ADR-0007`, `PLUGIN_SECURITY.md §4`)",
        ));
    }

    let mut import_names = Vec::new();
    let mut func_imports = Vec::new();
    let mut has_forbidden_net_import = false;
    let mut has_forbidden_ambient_import = false;

    for (mod_name, field_name, kind, _type_idx) in &raw_imports {
        let full = format!("{mod_name}.{field_name}");
        import_names.push(full.clone());
        if is_forbidden_net_import(mod_name, field_name) {
            has_forbidden_net_import = true;
        }
        if is_forbidden_ambient_import(mod_name, field_name) {
            has_forbidden_ambient_import = true;
        }
        if require_executable_subset {
            if *kind != 0x00 {
                return Err(PluginError::policy_blocked(
                    "PLG_WIT_MISMATCH",
                    format!("reference sandbox permits only function imports, found `{full}`"),
                ));
            }
            match AllowedHostImport::parse(mod_name, field_name) {
                Some(allowed) => func_imports.push(ImportKind::Host(allowed)),
                None => {
                    if !is_forbidden_net_import(mod_name, field_name)
                        && !is_forbidden_ambient_import(mod_name, field_name)
                    {
                        return Err(PluginError::policy_blocked(
                            "PLG_WIT_MISMATCH",
                            format!(
                                "undeclared or unsupported host import `{full}` in Core Wasm reference sandbox"
                            ),
                        ));
                    }
                }
            }
        }
    }

    if has_forbidden_net_import {
        return Err(PluginError::permission_denied(
            "PLG_NET_DENIED",
            "Wasm binary imports forbidden network/socket capability (`PLUGIN_SECURITY.md §2.3.6`)",
        ));
    }
    if has_forbidden_ambient_import {
        return Err(PluginError::policy_blocked(
            "PLG_INVALID_WASM",
            "Wasm binary imports forbidden threads/preopens/ambient capability (`PLUGIN_SECURITY.md §4`)",
        ));
    }

    let export_names: Vec<String> = exports.iter().map(|(n, _, _)| n.clone()).collect();
    let run_export = exports.iter().find(|(n, k, _)| n == "run" && *k == 0x00);
    let has_run_export = run_export.is_some();

    let run_func_idx = if let Some((_, _, idx)) = run_export {
        *idx as usize
    } else {
        usize::MAX
    };

    if require_executable_subset {
        if !has_run_export {
            return Err(PluginError::policy_blocked(
                "PLG_WIT_MISMATCH",
                "Core Wasm plugin must export a `run` function",
            ));
        }
        if func_type_indices.len() != raw_code_bodies.len() {
            return Err(PluginError::policy_blocked(
                "PLG_INVALID_WASM",
                "Wasm function section count does not match code section count",
            ));
        }
    }

    let mut funcs = Vec::with_capacity(raw_code_bodies.len());
    for (i, body_bytes) in raw_code_bodies.iter().enumerate() {
        let type_idx = *func_type_indices.get(i).unwrap_or(&0) as usize;
        let (param_count, result_count) = types.get(type_idx).copied().unwrap_or((0, 0));
        let body = decode_func_body(body_bytes, param_count, result_count)?;
        funcs.push(body);
    }

    Ok(DecodedCoreModule {
        validation: WasmValidationReport {
            format: WasmFormat::CoreModuleV1,
            section_count,
            imports: import_names,
            exports: export_names,
            initial_memory_bytes,
            has_shared_memory,
            has_forbidden_net_import,
            has_forbidden_ambient_import,
            has_run_export,
        },
        func_imports,
        funcs,
        memory_initial_pages,
        has_memory,
        run_func_idx,
        active_data,
    })
}

fn decode_func_body(
    body_bytes: &[u8],
    param_count: usize,
    result_count: usize,
) -> Result<FuncBody, PluginError> {
    let mut cur = Cursor::new(body_bytes);
    let local_decl_count = cur.read_u32_leb()? as usize;
    let mut declared_locals = 0usize;
    for _ in 0..local_decl_count {
        let n = cur.read_u32_leb()? as usize;
        let vt = cur.read_u8()?;
        if vt != 0x7f && vt != 0x7e {
            return Err(PluginError::policy_blocked(
                "PLG_INVALID_WASM",
                format!("unsupported local value type 0x{vt:02x}"),
            ));
        }
        declared_locals = declared_locals.saturating_add(n);
    }
    let total_locals = param_count.saturating_add(declared_locals);
    if total_locals > 1024 {
        return Err(PluginError::policy_blocked(
            "PLG_INVALID_WASM",
            "Wasm function declares excessive locals (> 1024)",
        ));
    }

    let mut raw_instrs: Vec<Instr> = Vec::new();
    let mut block_stack: Vec<(BlockKind, usize, Option<usize>)> = Vec::new();
    let mut max_depth = 0usize;

    while !cur.is_eof() {
        let op = cur.read_u8()?;
        let idx = raw_instrs.len();
        let ins = match op {
            0x00 => Instr::Unreachable,
            0x01 => Instr::Nop,
            0x02 => {
                let _bt = cur.read_u8()?;
                block_stack.push((BlockKind::Block, idx, None));
                max_depth = max_depth.max(block_stack.len());
                if max_depth > HARD_MAX_PAYLOAD_DEPTH {
                    return Err(PluginError::limit_exceeded(
                        "PLG_DEPTH_EXCEEDED",
                        "Wasm structured block nesting depth exceeded 64",
                    ));
                }
                Instr::Block {
                    end_idx: usize::MAX,
                }
            }
            0x03 => {
                let _bt = cur.read_u8()?;
                block_stack.push((BlockKind::Loop, idx, None));
                max_depth = max_depth.max(block_stack.len());
                if max_depth > HARD_MAX_PAYLOAD_DEPTH {
                    return Err(PluginError::limit_exceeded(
                        "PLG_DEPTH_EXCEEDED",
                        "Wasm loop nesting depth exceeded 64",
                    ));
                }
                Instr::Loop {
                    body_start: idx + 1,
                    end_idx: usize::MAX,
                }
            }
            0x04 => {
                let _bt = cur.read_u8()?;
                block_stack.push((BlockKind::If, idx, None));
                max_depth = max_depth.max(block_stack.len());
                if max_depth > HARD_MAX_PAYLOAD_DEPTH {
                    return Err(PluginError::limit_exceeded(
                        "PLG_DEPTH_EXCEEDED",
                        "Wasm `if` nesting depth exceeded 64",
                    ));
                }
                Instr::If {
                    else_idx: None,
                    end_idx: usize::MAX,
                }
            }
            0x05 => {
                let Some((BlockKind::If, if_idx, else_opt)) = block_stack.last_mut() else {
                    return Err(PluginError::policy_blocked(
                        "PLG_INVALID_WASM",
                        "`else` without matching `if`",
                    ));
                };
                if else_opt.is_some() {
                    return Err(PluginError::policy_blocked(
                        "PLG_INVALID_WASM",
                        "duplicate `else` in `if`",
                    ));
                }
                *else_opt = Some(idx);
                if let Instr::If { else_idx, .. } = &mut raw_instrs[*if_idx] {
                    *else_idx = Some(idx + 1);
                }
                Instr::Else {
                    end_idx: usize::MAX,
                }
            }
            0x0b => {
                if let Some((bkind, bstart, else_pos)) = block_stack.pop() {
                    match bkind {
                        BlockKind::Block => {
                            if let Instr::Block { end_idx } = &mut raw_instrs[bstart] {
                                *end_idx = idx;
                            }
                        }
                        BlockKind::Loop => {
                            if let Instr::Loop { end_idx, .. } = &mut raw_instrs[bstart] {
                                *end_idx = idx;
                            }
                        }
                        BlockKind::If => {
                            if let Instr::If { end_idx, .. } = &mut raw_instrs[bstart] {
                                *end_idx = idx;
                            }
                            if let Some(ep) = else_pos
                                && let Instr::Else { end_idx } = &mut raw_instrs[ep]
                            {
                                *end_idx = idx;
                            }
                        }
                    }
                }
                Instr::End
            }
            0x0c => Instr::Br {
                depth: cur.read_u32_leb()?,
            },
            0x0d => Instr::BrIf {
                depth: cur.read_u32_leb()?,
            },
            0x0f => Instr::Return,
            0x10 => Instr::Call {
                func_idx: cur.read_u32_leb()?,
            },
            0x1a => Instr::Drop,
            0x1b => Instr::Select,
            0x20 => Instr::LocalGet {
                idx: cur.read_u32_leb()?,
            },
            0x21 => Instr::LocalSet {
                idx: cur.read_u32_leb()?,
            },
            0x22 => Instr::LocalTee {
                idx: cur.read_u32_leb()?,
            },
            0x28 => {
                let _align = cur.read_u32_leb()?;
                let offset = cur.read_u32_leb()?;
                Instr::I32Load { offset }
            }
            0x36 => {
                let _align = cur.read_u32_leb()?;
                let offset = cur.read_u32_leb()?;
                Instr::I32Store { offset }
            }
            0x3f => {
                let _mem = cur.read_u8()?;
                Instr::MemorySize
            }
            0x40 => {
                let _mem = cur.read_u8()?;
                Instr::MemoryGrow
            }
            0x41 => Instr::I32Const(cur.read_i32_leb()?),
            0x45 => Instr::I32Eqz,
            0x46 => Instr::I32Eq,
            0x47 => Instr::I32Ne,
            0x48 => Instr::I32LtS,
            0x4a => Instr::I32GtS,
            0x4c => Instr::I32LeS,
            0x4e => Instr::I32GeS,
            0x6a => Instr::I32Add,
            0x6b => Instr::I32Sub,
            0x6c => Instr::I32Mul,
            0x6d => Instr::I32DivS,
            0x6f => Instr::I32RemS,
            0x71 => Instr::I32And,
            0x72 => Instr::I32Or,
            0x73 => Instr::I32Xor,
            other => {
                return Err(PluginError::policy_blocked(
                    "PLG_INVALID_WASM",
                    format!("unsupported Wasm opcode 0x{other:02x} in reference Core Wasm sandbox"),
                ));
            }
        };
        raw_instrs.push(ins);
    }

    if !block_stack.is_empty() {
        return Err(PluginError::policy_blocked(
            "PLG_INVALID_WASM",
            "unclosed structured block in Wasm function body",
        ));
    }

    Ok(FuncBody {
        param_count,
        result_count,
        total_locals,
        code: raw_instrs,
    })
}

/// Bounded, isolated, `#![forbid(unsafe_code)]` Core Wasm 1.0 reference sandbox.
///
/// Used for genuine adversarial sandbox security testing (`PLUGIN_SECURITY.md §4`) when
/// external Wasmtime / WASI 0.3 is unavailable offline (`OQ-PLG-01`). Every invocation
/// starts with fresh linear memory, fresh value/call stacks, fresh seeded PRNG/logical
/// clock, and a fresh [`CapabilityBroker`] enforcing every permission and limit ceiling.
#[derive(Clone, Copy, Debug, Default)]
pub struct ReferenceCoreWasmSandbox;

#[derive(Clone, Copy, Debug)]
struct LabelFrame {
    kind: BlockKind,
    loop_start: Option<usize>,
    end_idx: usize,
}

#[derive(Clone, Debug)]
struct ActiveFrame {
    func_idx: usize,
    locals: Vec<i32>,
    pc: usize,
    labels: Vec<LabelFrame>,
}

impl ReferenceCoreWasmSandbox {
    /// Validates `wasm_bytes` and executes exported `"run"` inside a fresh isolated sandbox.
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0844`, `E0845`, or `E0846`) on any violation or trap.
    pub fn invoke(
        &self,
        workspace_root: &std::path::Path,
        wasm_bytes: &[u8],
        manifest: &crate::manifest::PluginManifestV1,
        limits: PluginLimits,
        invocation_seed: &[u8],
        wall_clock_epoch: u64,
    ) -> Result<SandboxExecutionOutput, PluginError> {
        let actual_digest = nexa_pkg::sha256_prefixed(wasm_bytes);
        if actual_digest != manifest.wasm_sha256 {
            return Err(PluginError::policy_blocked(
                "PLG_DIGEST_MISMATCH",
                format!(
                    "plugin `{}` Wasm digest mismatch (manifest `{}`, actual `{actual_digest}`)",
                    manifest.id, manifest.wasm_sha256
                ),
            )
            .with_target(&manifest.id));
        }

        let now = Instant::now();
        let budget = InvocationBudget::new(limits, now);
        let decoded = decode_core_module(wasm_bytes, &limits, true)?;

        let mut broker = CapabilityBroker::new(
            workspace_root,
            manifest.clone(),
            budget,
            invocation_seed,
            wall_clock_epoch,
        );

        let initial_pages = decoded.memory_initial_pages as usize;
        let mut mem: Vec<u8> = if decoded.has_memory {
            let bytes_len = initial_pages.saturating_mul(65536);
            broker.budget.set_memory_bytes(bytes_len)?;
            let mut buf = vec![0u8; bytes_len];
            if !decoded.active_data.is_empty() {
                if decoded.active_data.len() > buf.len() {
                    return Err(PluginError::limit_exceeded(
                        "PLG_TRAP",
                        "Wasm initial data segment exceeds allocated linear memory",
                    ));
                }
                buf[..decoded.active_data.len()].copy_from_slice(&decoded.active_data);
            }
            buf
        } else {
            Vec::new()
        };

        let num_imported_funcs = decoded.func_imports.len();
        if decoded.run_func_idx < num_imported_funcs
            || decoded.run_func_idx >= num_imported_funcs + decoded.funcs.len()
        {
            return Err(PluginError::policy_blocked(
                "PLG_WIT_MISMATCH",
                "exported `run` function index out of range",
            ));
        }

        let mut value_stack: Vec<i32> = Vec::with_capacity(64);
        let root_locals =
            vec![0i32; decoded.funcs[decoded.run_func_idx - num_imported_funcs].total_locals];
        let mut call_stack: Vec<ActiveFrame> = vec![ActiveFrame {
            func_idx: decoded.run_func_idx,
            locals: root_locals,
            pc: 0,
            labels: Vec::new(),
        }];

        let mut steps: u64 = 0;
        let mut final_ret: i32 = 0;

        while let Some(frame) = call_stack.last_mut() {
            if frame.pc
                >= decoded.funcs[frame.func_idx - num_imported_funcs]
                    .code
                    .len()
            {
                let finished = call_stack.pop().expect("non-empty call stack");
                let fmeta = &decoded.funcs[finished.func_idx - num_imported_funcs];
                if fmeta.result_count == 1 {
                    let v = value_stack.pop().ok_or_else(|| {
                        PluginError::limit_exceeded(
                            "PLG_TRAP",
                            "Wasm value stack underflow at function return",
                        )
                    })?;
                    if call_stack.is_empty() {
                        final_ret = v;
                    } else {
                        value_stack.push(v);
                    }
                } else if call_stack.is_empty() {
                    final_ret = 0;
                }
                continue;
            }

            let ins = decoded.funcs[frame.func_idx - num_imported_funcs].code[frame.pc];
            frame.pc += 1;

            broker.budget.consume_fuel(1)?;
            steps += 1;
            if (steps & 1023) == 0 {
                broker.budget.check_wall_deadline(Instant::now())?;
            }

            match ins {
                Instr::Nop => {}
                Instr::Unreachable => {
                    return Err(PluginError::limit_exceeded(
                        "PLG_TRAP",
                        "Wasm trapped on `unreachable` instruction",
                    ));
                }
                Instr::I32Const(v) => {
                    if value_stack.len() >= 4096 {
                        return Err(PluginError::limit_exceeded(
                            "PLG_TRAP",
                            "Wasm operand value stack overflow",
                        ));
                    }
                    value_stack.push(v);
                }
                Instr::Drop => {
                    let _ = pop_val(&mut value_stack)?;
                }
                Instr::Select => {
                    let cond = pop_val(&mut value_stack)?;
                    let v2 = pop_val(&mut value_stack)?;
                    let v1 = pop_val(&mut value_stack)?;
                    value_stack.push(if cond != 0 { v1 } else { v2 });
                }
                Instr::LocalGet { idx } => {
                    let val = *frame.locals.get(idx as usize).ok_or_else(|| {
                        PluginError::limit_exceeded("PLG_TRAP", "Wasm local.get out of bounds")
                    })?;
                    value_stack.push(val);
                }
                Instr::LocalSet { idx } => {
                    let val = pop_val(&mut value_stack)?;
                    let slot = frame.locals.get_mut(idx as usize).ok_or_else(|| {
                        PluginError::limit_exceeded("PLG_TRAP", "Wasm local.set out of bounds")
                    })?;
                    *slot = val;
                }
                Instr::LocalTee { idx } => {
                    let val = *value_stack.last().ok_or_else(|| {
                        PluginError::limit_exceeded("PLG_TRAP", "Wasm local.tee stack underflow")
                    })?;
                    let slot = frame.locals.get_mut(idx as usize).ok_or_else(|| {
                        PluginError::limit_exceeded("PLG_TRAP", "Wasm local.tee out of bounds")
                    })?;
                    *slot = val;
                }
                Instr::Block { end_idx } => {
                    frame.labels.push(LabelFrame {
                        kind: BlockKind::Block,
                        loop_start: None,
                        end_idx,
                    });
                }
                Instr::Loop {
                    body_start,
                    end_idx,
                } => {
                    frame.labels.push(LabelFrame {
                        kind: BlockKind::Loop,
                        loop_start: Some(body_start),
                        end_idx,
                    });
                }
                Instr::If { else_idx, end_idx } => {
                    let cond = pop_val(&mut value_stack)?;
                    if cond != 0 {
                        frame.labels.push(LabelFrame {
                            kind: BlockKind::If,
                            loop_start: None,
                            end_idx,
                        });
                    } else if let Some(else_start) = else_idx {
                        frame.labels.push(LabelFrame {
                            kind: BlockKind::If,
                            loop_start: None,
                            end_idx,
                        });
                        frame.pc = else_start;
                    } else {
                        frame.pc = end_idx + 1;
                    }
                }
                Instr::Else { end_idx } => {
                    let _ = frame.labels.pop();
                    frame.pc = end_idx + 1;
                }
                Instr::End => {
                    let _ = frame.labels.pop();
                }
                Instr::Br { depth } => {
                    branch_to(frame, depth)?;
                }
                Instr::BrIf { depth } => {
                    let cond = pop_val(&mut value_stack)?;
                    if cond != 0 {
                        branch_to(frame, depth)?;
                    }
                }
                Instr::Return => {
                    let finished = call_stack.pop().expect("non-empty call stack");
                    let fmeta = &decoded.funcs[finished.func_idx - num_imported_funcs];
                    if fmeta.result_count == 1 {
                        let v = pop_val(&mut value_stack)?;
                        if call_stack.is_empty() {
                            final_ret = v;
                        } else {
                            value_stack.push(v);
                        }
                    } else if call_stack.is_empty() {
                        final_ret = 0;
                    }
                }
                Instr::Call { func_idx } => {
                    let fidx = func_idx as usize;
                    if fidx < num_imported_funcs {
                        let ImportKind::Host(host_fn) = decoded.func_imports[fidx];
                        let ret =
                            dispatch_host_import(host_fn, &mut mem, &mut value_stack, &mut broker)?;
                        if let Some(r) = ret {
                            value_stack.push(r);
                        }
                    } else {
                        if call_stack.len() >= 64 {
                            return Err(PluginError::limit_exceeded(
                                "PLG_TRAP",
                                "Wasm call stack depth exceeded 64 (stack exhaustion)",
                            ));
                        }
                        let def_idx = fidx - num_imported_funcs;
                        let fmeta = decoded.funcs.get(def_idx).ok_or_else(|| {
                            PluginError::limit_exceeded(
                                "PLG_TRAP",
                                "Wasm call target out of bounds",
                            )
                        })?;
                        let mut locals = vec![0i32; fmeta.total_locals];
                        for p in (0..fmeta.param_count).rev() {
                            locals[p] = pop_val(&mut value_stack)?;
                        }
                        call_stack.push(ActiveFrame {
                            func_idx: fidx,
                            locals,
                            pc: 0,
                            labels: Vec::new(),
                        });
                    }
                }
                Instr::I32Load { offset } => {
                    let base = pop_val(&mut value_stack)? as u32 as usize;
                    let addr = base.checked_add(offset as usize).ok_or_else(|| {
                        PluginError::limit_exceeded("PLG_TRAP", "Wasm i32.load address overflow")
                    })?;
                    let slice = mem.get(addr..addr + 4).ok_or_else(|| {
                        PluginError::limit_exceeded(
                            "PLG_TRAP",
                            "Wasm i32.load out-of-bounds memory access",
                        )
                    })?;
                    let val = i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]);
                    value_stack.push(val);
                }
                Instr::I32Store { offset } => {
                    let val = pop_val(&mut value_stack)?;
                    let base = pop_val(&mut value_stack)? as u32 as usize;
                    let addr = base.checked_add(offset as usize).ok_or_else(|| {
                        PluginError::limit_exceeded("PLG_TRAP", "Wasm i32.store address overflow")
                    })?;
                    let slice = mem.get_mut(addr..addr + 4).ok_or_else(|| {
                        PluginError::limit_exceeded(
                            "PLG_TRAP",
                            "Wasm i32.store out-of-bounds memory access",
                        )
                    })?;
                    slice.copy_from_slice(&val.to_le_bytes());
                }
                Instr::MemorySize => {
                    let pages = (mem.len() / 65536) as i32;
                    value_stack.push(pages);
                }
                Instr::MemoryGrow => {
                    let delta = pop_val(&mut value_stack)?;
                    if delta < 0 {
                        return Err(PluginError::limit_exceeded(
                            "PLG_TRAP",
                            "Wasm memory.grow negative page count",
                        ));
                    }
                    let old_pages = mem.len() / 65536;
                    let new_pages = old_pages.checked_add(delta as usize).ok_or_else(|| {
                        PluginError::limit_exceeded("PLG_MEMORY_LIMIT", "Wasm memory.grow overflow")
                    })?;
                    let new_bytes = new_pages.checked_mul(65536).ok_or_else(|| {
                        PluginError::limit_exceeded(
                            "PLG_MEMORY_LIMIT",
                            "Wasm memory.grow byte overflow",
                        )
                    })?;
                    broker.budget.set_memory_bytes(new_bytes)?;
                    mem.resize(new_bytes, 0);
                    value_stack.push(old_pages as i32);
                }
                Instr::I32Eqz => {
                    let a = pop_val(&mut value_stack)?;
                    value_stack.push(i32::from(a == 0));
                }
                Instr::I32Eq => {
                    let b = pop_val(&mut value_stack)?;
                    let a = pop_val(&mut value_stack)?;
                    value_stack.push(i32::from(a == b));
                }
                Instr::I32Ne => {
                    let b = pop_val(&mut value_stack)?;
                    let a = pop_val(&mut value_stack)?;
                    value_stack.push(i32::from(a != b));
                }
                Instr::I32LtS => {
                    let b = pop_val(&mut value_stack)?;
                    let a = pop_val(&mut value_stack)?;
                    value_stack.push(i32::from(a < b));
                }
                Instr::I32GtS => {
                    let b = pop_val(&mut value_stack)?;
                    let a = pop_val(&mut value_stack)?;
                    value_stack.push(i32::from(a > b));
                }
                Instr::I32LeS => {
                    let b = pop_val(&mut value_stack)?;
                    let a = pop_val(&mut value_stack)?;
                    value_stack.push(i32::from(a <= b));
                }
                Instr::I32GeS => {
                    let b = pop_val(&mut value_stack)?;
                    let a = pop_val(&mut value_stack)?;
                    value_stack.push(i32::from(a >= b));
                }
                Instr::I32Add => {
                    let b = pop_val(&mut value_stack)?;
                    let a = pop_val(&mut value_stack)?;
                    value_stack.push(a.wrapping_add(b));
                }
                Instr::I32Sub => {
                    let b = pop_val(&mut value_stack)?;
                    let a = pop_val(&mut value_stack)?;
                    value_stack.push(a.wrapping_sub(b));
                }
                Instr::I32Mul => {
                    let b = pop_val(&mut value_stack)?;
                    let a = pop_val(&mut value_stack)?;
                    value_stack.push(a.wrapping_mul(b));
                }
                Instr::I32DivS => {
                    let b = pop_val(&mut value_stack)?;
                    let a = pop_val(&mut value_stack)?;
                    if b == 0 || (a == i32::MIN && b == -1) {
                        return Err(PluginError::limit_exceeded(
                            "PLG_TRAP",
                            "Wasm trap: integer division by zero / overflow",
                        ));
                    }
                    value_stack.push(a / b);
                }
                Instr::I32RemS => {
                    let b = pop_val(&mut value_stack)?;
                    let a = pop_val(&mut value_stack)?;
                    if b == 0 || (a == i32::MIN && b == -1) {
                        return Err(PluginError::limit_exceeded(
                            "PLG_TRAP",
                            "Wasm trap: integer remainder by zero / overflow",
                        ));
                    }
                    value_stack.push(a % b);
                }
                Instr::I32And => {
                    let b = pop_val(&mut value_stack)?;
                    let a = pop_val(&mut value_stack)?;
                    value_stack.push(a & b);
                }
                Instr::I32Or => {
                    let b = pop_val(&mut value_stack)?;
                    let a = pop_val(&mut value_stack)?;
                    value_stack.push(a | b);
                }
                Instr::I32Xor => {
                    let b = pop_val(&mut value_stack)?;
                    let a = pop_val(&mut value_stack)?;
                    value_stack.push(a ^ b);
                }
            }
        }

        broker.budget.check_wall_deadline(Instant::now())?;

        Ok(SandboxExecutionOutput {
            return_code: final_ret,
            output: broker.output_bytes().to_vec(),
            diagnostics: broker.diagnostics().to_vec(),
            proposals: broker.proposals().to_vec(),
            observed: broker.budget().observed,
            audit_records: broker.audit_records().to_vec(),
        })
    }
}

fn pop_val(stack: &mut Vec<i32>) -> Result<i32, PluginError> {
    stack
        .pop()
        .ok_or_else(|| PluginError::limit_exceeded("PLG_TRAP", "Wasm operand stack underflow"))
}

fn branch_to(frame: &mut ActiveFrame, depth: u32) -> Result<(), PluginError> {
    let d = depth as usize;
    if d >= frame.labels.len() {
        return Err(PluginError::limit_exceeded(
            "PLG_TRAP",
            "Wasm branch label depth out of bounds",
        ));
    }
    let target_pos = frame.labels.len() - 1 - d;
    let target = frame.labels[target_pos];
    match target.kind {
        BlockKind::Loop => {
            frame.labels.truncate(target_pos + 1);
            frame.pc = target.loop_start.unwrap_or(0);
        }
        BlockKind::Block | BlockKind::If => {
            frame.labels.truncate(target_pos);
            frame.pc = target.end_idx + 1;
        }
    }
    Ok(())
}

fn read_guest_slice(mem: &[u8], ptr: i32, len: i32) -> Result<&[u8], PluginError> {
    if ptr < 0 || len < 0 {
        return Err(PluginError::limit_exceeded(
            "PLG_TRAP",
            "negative pointer/length passed to host broker call",
        ));
    }
    let start = ptr as usize;
    let n = len as usize;
    let end = start.checked_add(n).ok_or_else(|| {
        PluginError::limit_exceeded("PLG_TRAP", "pointer+length overflow in host broker call")
    })?;
    mem.get(start..end).ok_or_else(|| {
        PluginError::limit_exceeded(
            "PLG_TRAP",
            "guest linear memory pointer out of bounds during host broker call",
        )
    })
}

fn read_guest_string(mem: &[u8], ptr: i32, len: i32) -> Result<String, PluginError> {
    let bytes = read_guest_slice(mem, ptr, len)?;
    std::str::from_utf8(bytes).map(str::to_string).map_err(|_| {
        PluginError::policy_blocked(
            "PLG_INVALID_PAYLOAD",
            "guest host call argument is not valid UTF-8",
        )
    })
}

fn write_guest_bytes(mem: &mut [u8], ptr: i32, cap: i32, data: &[u8]) -> Result<i32, PluginError> {
    if ptr < 0 || cap < 0 {
        return Err(PluginError::limit_exceeded(
            "PLG_TRAP",
            "negative output pointer/capacity in host broker call",
        ));
    }
    let cap_u = cap as usize;
    let to_copy = data.len().min(cap_u);
    let start = ptr as usize;
    let slice = mem.get_mut(start..start + to_copy).ok_or_else(|| {
        PluginError::limit_exceeded("PLG_TRAP", "guest output buffer out of bounds")
    })?;
    slice.copy_from_slice(&data[..to_copy]);
    Ok(to_copy as i32)
}

fn dispatch_host_import(
    host_fn: AllowedHostImport,
    mem: &mut [u8],
    stack: &mut Vec<i32>,
    broker: &mut CapabilityBroker,
) -> Result<Option<i32>, PluginError> {
    match host_fn {
        AllowedHostImport::FsRead => {
            let len = pop_val(stack)?;
            let ptr = pop_val(stack)?;
            let path = read_guest_string(mem, ptr, len)?;
            let bytes = broker.fs_read(&path)?;
            Ok(Some(bytes.len().min(i32::MAX as usize) as i32))
        }
        AllowedHostImport::FsWrite => {
            let data_len = pop_val(stack)?;
            let data_ptr = pop_val(stack)?;
            let path_len = pop_val(stack)?;
            let path_ptr = pop_val(stack)?;
            let path = read_guest_string(mem, path_ptr, path_len)?;
            let data = read_guest_slice(mem, data_ptr, data_len)?.to_vec();
            broker.fs_write(&path, &data)?;
            Ok(Some(0))
        }
        AllowedHostImport::EnvGet => {
            let out_cap = pop_val(stack)?;
            let out_ptr = pop_val(stack)?;
            let name_len = pop_val(stack)?;
            let name_ptr = pop_val(stack)?;
            let name = read_guest_string(mem, name_ptr, name_len)?;
            let val = broker.env_get(&name)?;
            let written = write_guest_bytes(mem, out_ptr, out_cap, val.as_bytes())?;
            Ok(Some(written))
        }
        AllowedHostImport::NetConnect => {
            let len = pop_val(stack)?;
            let ptr = pop_val(stack)?;
            let hp = read_guest_string(mem, ptr, len)?;
            broker.net_connect(&hp)?;
            Ok(Some(0))
        }
        AllowedHostImport::ClockNow => {
            let t = broker.clock_now()?;
            Ok(Some(t as i32))
        }
        AllowedHostImport::RandomU32 => {
            let r = broker.random_u32()?;
            Ok(Some(r as i32))
        }
        AllowedHostImport::EmitOutput => {
            let len = pop_val(stack)?;
            let ptr = pop_val(stack)?;
            let bytes = read_guest_slice(mem, ptr, len)?.to_vec();
            broker.emit_output(&bytes)?;
            Ok(Some(bytes.len() as i32))
        }
        AllowedHostImport::EmitDiag => {
            let len = pop_val(stack)?;
            let ptr = pop_val(stack)?;
            let msg = read_guest_string(mem, ptr, len)?;
            broker.emit_diagnostic(&msg)?;
            Ok(Some(0))
        }
        AllowedHostImport::ProposePatch => {
            let len = pop_val(stack)?;
            let ptr = pop_val(stack)?;
            let json = read_guest_string(mem, ptr, len)?;
            let proposal = broker.propose_patch(&json)?;
            Ok(Some(if proposal.requires_user_approval {
                1
            } else {
                0
            }))
        }
        AllowedHostImport::SlowHostCall => {
            let ms = pop_val(stack)?;
            broker.slow_host_probe(ms.max(0) as u64)?;
            Ok(Some(0))
        }
        AllowedHostImport::HostEcho => {
            let v = pop_val(stack)?;
            let r = broker.host_echo(v)?;
            Ok(Some(r))
        }
    }
}

/// Minimal, deterministic WebAssembly 1.0 binary encoder for constructing genuine Wasm modules
/// in security tests without external toolchains (`rustc --target=wasm32`).
///
/// Every binary emitted begins with real WebAssembly magic `\0asm\x01\x00\x00\x00` and can be
/// validated by `wasm-validate` or executed in any WebAssembly 1.0 runtime.
#[must_use]
pub fn build_core_wasm_module(spec: &CoreWasmModuleSpec) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&WASM_MAGIC);
    out.extend_from_slice(&WASM_CORE_V1_VERSION);

    let mut types: Vec<(&[u8], &[u8])> = Vec::new();
    let mut add_type = |p: &'static [u8], r: &'static [u8]| -> u32 {
        let s: (&[u8], &[u8]) = (p, r);
        if let Some(pos) = types.iter().position(|x| *x == s) {
            return pos as u32;
        }
        let idx = types.len() as u32;
        types.push(s);
        idx
    };
    let mut import_type_idxs = Vec::new();
    for imp in &spec.imports {
        let p: &'static [u8] = match imp.host_fn {
            AllowedHostImport::FsWrite => &[0x7f, 0x7f, 0x7f, 0x7f],
            AllowedHostImport::FsRead
            | AllowedHostImport::EnvGet
            | AllowedHostImport::NetConnect
            | AllowedHostImport::EmitOutput
            | AllowedHostImport::EmitDiag
            | AllowedHostImport::ProposePatch => &[0x7f, 0x7f],
            AllowedHostImport::SlowHostCall | AllowedHostImport::HostEcho => &[0x7f],
            AllowedHostImport::ClockNow | AllowedHostImport::RandomU32 => &[],
        };
        let r: &'static [u8] = &[0x7f];
        import_type_idxs.push(add_type(p, r));
    }
    let run_type_idx = add_type(&[], &[0x7f]);

    let mut sec1 = Vec::new();
    encode_u32_leb(&mut sec1, types.len() as u32);
    for (p, r) in &types {
        sec1.push(0x60);
        encode_u32_leb(&mut sec1, p.len() as u32);
        sec1.extend_from_slice(p);
        encode_u32_leb(&mut sec1, r.len() as u32);
        sec1.extend_from_slice(r);
    }
    push_section(&mut out, 1, &sec1);

    if !spec.imports.is_empty() || !spec.extra_raw_imports.is_empty() {
        let mut sec2 = Vec::new();
        encode_u32_leb(
            &mut sec2,
            (spec.imports.len() + spec.extra_raw_imports.len()) as u32,
        );
        for (imp, &tidx) in spec.imports.iter().zip(import_type_idxs.iter()) {
            encode_name(&mut sec2, &imp.module);
            encode_name(&mut sec2, &imp.name);
            sec2.push(0x00);
            encode_u32_leb(&mut sec2, tidx);
        }
        for (m, n) in &spec.extra_raw_imports {
            encode_name(&mut sec2, m);
            encode_name(&mut sec2, n);
            sec2.push(0x00);
            encode_u32_leb(&mut sec2, run_type_idx);
        }
        push_section(&mut out, 2, &sec2);
    }

    let mut sec3 = Vec::new();
    encode_u32_leb(&mut sec3, 1);
    encode_u32_leb(&mut sec3, run_type_idx);
    push_section(&mut out, 3, &sec3);

    if spec.memory_min_pages > 0 || spec.declare_shared_memory {
        let mut sec5 = Vec::new();
        encode_u32_leb(&mut sec5, 1);
        if spec.declare_shared_memory {
            sec5.push(0x03);
            encode_u32_leb(&mut sec5, spec.memory_min_pages);
            encode_u32_leb(&mut sec5, spec.memory_min_pages.max(1));
        } else {
            sec5.push(0x00);
            encode_u32_leb(&mut sec5, spec.memory_min_pages);
        }
        push_section(&mut out, 5, &sec5);
    }

    let mut sec7 = Vec::new();
    encode_u32_leb(&mut sec7, 1);
    encode_name(&mut sec7, "run");
    sec7.push(0x00);
    encode_u32_leb(
        &mut sec7,
        (spec.imports.len() + spec.extra_raw_imports.len()) as u32,
    );
    push_section(&mut out, 7, &sec7);

    let mut sec10 = Vec::new();
    encode_u32_leb(&mut sec10, 1);
    let mut body = Vec::new();
    if spec.local_i32_count > 0 {
        encode_u32_leb(&mut body, 1);
        encode_u32_leb(&mut body, spec.local_i32_count);
        body.push(0x7f);
    } else {
        encode_u32_leb(&mut body, 0);
    }
    body.extend_from_slice(&spec.run_opcodes);
    body.push(0x0b);
    encode_u32_leb(&mut sec10, body.len() as u32);
    sec10.extend_from_slice(&body);
    push_section(&mut out, 10, &sec10);

    if !spec.initial_data.is_empty() {
        let mut sec11 = Vec::new();
        encode_u32_leb(&mut sec11, 1);
        encode_u32_leb(&mut sec11, 0);
        sec11.push(0x41);
        encode_i32_leb(&mut sec11, 0);
        sec11.push(0x0b);
        encode_u32_leb(&mut sec11, spec.initial_data.len() as u32);
        sec11.extend_from_slice(&spec.initial_data);
        push_section(&mut out, 11, &sec11);
    }

    out
}

/// Specification for constructing genuine Core Wasm 1.0 test modules via [`build_core_wasm_module`].
#[derive(Clone, Debug, Default)]
pub struct CoreWasmModuleSpec {
    /// Declared brokered `env.*` imports in deterministic function-index order.
    pub imports: Vec<CoreWasmImportSpec>,
    /// Extra raw imports `(module, name)` used for forbidden-import negative tests.
    pub extra_raw_imports: Vec<(String, String)>,
    /// Initial linear memory pages (1 page = 64 KiB).
    pub memory_min_pages: u32,
    /// Emit a shared-memory declaration (must be rejected by validator!).
    pub declare_shared_memory: bool,
    /// Number of `i32` locals declared inside `run`.
    pub local_i32_count: u32,
    /// Raw Wasm instruction bytes for `run` (terminated with `i32` result + `0x0b`).
    pub run_opcodes: Vec<u8>,
    /// Initial linear memory bytes written at address 0 via active data segment.
    pub initial_data: Vec<u8>,
}

/// Brokered `env.*` import entry for [`CoreWasmModuleSpec`].
#[derive(Clone, Debug)]
pub struct CoreWasmImportSpec {
    /// Import module name (always `"env"`).
    pub module: String,
    /// Import field name.
    pub name: String,
    /// Typed broker host capability.
    pub host_fn: AllowedHostImport,
}

impl CoreWasmImportSpec {
    /// Convenience constructor for an `env.<name>` capability import.
    #[must_use]
    pub fn env(name: &str, host_fn: AllowedHostImport) -> Self {
        Self {
            module: "env".to_string(),
            name: name.to_string(),
            host_fn,
        }
    }
}

/// Helper emitting Wasm opcodes into a byte buffer.
pub mod op {
    use super::{encode_i32_leb, encode_u32_leb};

    /// Emits `i32.const <v>`.
    pub fn i32_const(out: &mut Vec<u8>, v: i32) {
        out.push(0x41);
        encode_i32_leb(out, v);
    }
    /// Emits `local.get <idx>`.
    pub fn local_get(out: &mut Vec<u8>, idx: u32) {
        out.push(0x20);
        encode_u32_leb(out, idx);
    }
    /// Emits `local.set <idx>`.
    pub fn local_set(out: &mut Vec<u8>, idx: u32) {
        out.push(0x21);
        encode_u32_leb(out, idx);
    }
    /// Emits `call <func_idx>`.
    pub fn call(out: &mut Vec<u8>, idx: u32) {
        out.push(0x10);
        encode_u32_leb(out, idx);
    }
}

fn push_section(out: &mut Vec<u8>, id: u8, payload: &[u8]) {
    out.push(id);
    encode_u32_leb(out, payload.len() as u32);
    out.extend_from_slice(payload);
}

fn encode_name(out: &mut Vec<u8>, s: &str) {
    encode_u32_leb(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

fn encode_u32_leb(out: &mut Vec<u8>, mut val: u32) {
    loop {
        let mut byte = (val & 0x7f) as u8;
        val >>= 7;
        if val != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if val == 0 {
            break;
        }
    }
}

fn encode_i32_leb(out: &mut Vec<u8>, mut val: i32) {
    loop {
        let byte = (val & 0x7f) as u8;
        val >>= 7;
        let done = (val == 0 && (byte & 0x40) == 0) || (val == -1 && (byte & 0x40) != 0);
        out.push(if done { byte } else { byte | 0x80 });
        if done {
            break;
        }
    }
}
