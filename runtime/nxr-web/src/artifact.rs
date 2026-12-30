//! The frame artifact: the only bytes that cross the wasm/JS boundary
//! (ADR-0058, design §3.3/§6.5).
//!
//! Layout (canonical; integers only; no floats anywhere):
//!
//! ```json
//! {"artifact_version":1,"frame":N,
//!  "capabilities":{...capability_table...},
//!  "theme_id":"...","theme":{"TOKEN":"rrggbbaa",...},
//!  "faces":[{"index":0,"slot":"sans-latin","weight":400,"sha256":"...",
//!            "family":"Nexa Noto Sans","bytes":"<base64>"}, ...],
//!  "faces_license":"<OFL-1.1 text>",
//!  "list":{...DisplayList::to_json()...}}
//! ```
//!
//! The `list` sub-document is produced by the engine's canonical writer
//! (`DisplayList::to_json`) and spliced verbatim — no second implementation
//! of the command grammar exists in this crate, so the host-facing byte form
//! can only drift by changing the engine (which is exactly what the golden
//! fixtures detect). Validation (`parse_and_validate`) re-parses the whole
//! artifact and fails closed on any structural defect.

use std::fmt;

use nexa_ui::render::display_list::DisplayList;

use crate::capability::capability_table;
use crate::json::{Json, JsonError, parse, to_canonical, write_json_string};
use crate::theme::ThemeSnapshot;

/// Version of the artifact envelope itself (not `list_version`).
pub const ARTIFACT_VERSION: u32 = 1;

/// Error raised while building, parsing, or validating an artifact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtifactError {
    /// The JSON is not in the artifact subset (includes float tokens).
    Json(JsonError),
    /// The JSON parses but violates the artifact contract.
    Structural(String),
    /// The frame's metrics identity differs from the expected one
    /// (`RenderError::MetricsIdMismatch` posture, RA §7.1).
    MetricsIdMismatch {
        /// Identity the pipeline/theme advertise.
        expected: String,
        /// Identity carried by the artifact's viewport.
        actual: String,
    },
}

impl fmt::Display for ArtifactError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArtifactError::Json(e) => write!(f, "invalid artifact JSON: {e}"),
            ArtifactError::Structural(msg) => write!(f, "invalid frame artifact: {msg}"),
            ArtifactError::MetricsIdMismatch { expected, actual } => write!(
                f,
                "metrics_id mismatch (expected {expected:?}, actual {actual:?})"
            ),
        }
    }
}

impl std::error::Error for ArtifactError {}

impl From<JsonError> for ArtifactError {
    fn from(e: JsonError) -> Self {
        ArtifactError::Json(e)
    }
}

/// Summary of a validated artifact (what the host may rely on).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtifactView {
    /// Artifact envelope version (always [`ARTIFACT_VERSION`]).
    pub artifact_version: i64,
    /// Frame sequence number.
    pub frame: i64,
    /// Theme identity from the snapshot.
    pub theme_id: String,
    /// Number of theme tokens in the snapshot.
    pub theme_tokens: usize,
    /// `list_version` of the embedded display list (1 or 2).
    pub list_version: i64,
    /// `metrics_id` carried by the list viewport.
    pub metrics_id: String,
    /// Total number of commands.
    pub command_count: usize,
    /// Number of diagnostics carried by the list.
    pub diagnostics_count: usize,
    /// `draw_text` commands (subset-pending; painter fail-closes these in
    /// impl-1).
    pub draw_text_count: usize,
    /// `text_placeholder` commands.
    pub text_placeholder_count: usize,
    /// `present_native_leaf` commands (DOM proxy pending impl-3).
    pub native_leaf_count: usize,
    /// Faces carried by the artifact (always 10 in this version).
    pub face_count: usize,
}

const KNOWN_COMMANDS: [&str; 12] = [
    "fill_rect",
    "push_clip",
    "pop_clip",
    "draw_text",
    "text_placeholder",
    "draw_image_placeholder",
    "present_native_leaf",
    "focus_indicator",
    "push_transform",
    "pop_transform",
    "push_opacity",
    "pop_opacity",
];

const V2_COMMANDS: [&str; 4] = [
    "push_transform",
    "pop_transform",
    "push_opacity",
    "pop_opacity",
];

/// Encode a frame artifact by splicing the engine's canonical list JSON.
#[must_use]
pub fn encode_artifact(list: &DisplayList, theme: &ThemeSnapshot, frame_sequence: u64) -> String {
    let mut out = String::from("{\"artifact_version\":1,\"frame\":");
    out.push_str(&frame_sequence.to_string());
    out.push_str(",\"capabilities\":");
    out.push_str(&to_canonical(&capability_table()));
    out.push_str(",\"theme_id\":");
    write_json_string(&theme.theme_id, &mut out);
    out.push_str(",\"theme\":{");
    for (index, (token, rgba)) in theme.tokens.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write_json_string(token, &mut out);
        out.push(':');
        write_json_string(rgba, &mut out);
    }
    out.push_str("},\"faces\":");
    // Additive (ADR-0060 amendment §1): the artifact ships the bundled
    // faces and the OFL-1.1 text. Same bytes the engine shaped with.
    out.push_str(crate::faces::faces_json());
    out.push_str(",\"faces_license\":");
    write_json_string(crate::faces::faces_license(), &mut out);
    out.push_str(",\"list\":");
    out.push_str(&list.to_json());
    out.push('}');
    out
}

fn structural(msg: impl Into<String>) -> ArtifactError {
    ArtifactError::Structural(msg.into())
}

fn expect_int(value: &Json, what: &str) -> Result<i64, ArtifactError> {
    value
        .as_int()
        .ok_or_else(|| structural(format!("{what} must be an integer")))
}

fn expect_str<'j>(value: &'j Json, what: &str) -> Result<&'j str, ArtifactError> {
    value
        .as_str()
        .ok_or_else(|| structural(format!("{what} must be a string")))
}

fn expect_obj<'j>(value: &'j Json, what: &str) -> Result<&'j [(String, Json)], ArtifactError> {
    value
        .as_obj()
        .ok_or_else(|| structural(format!("{what} must be an object")))
}

fn expect_arr<'j>(value: &'j Json, what: &str) -> Result<&'j [Json], ArtifactError> {
    value
        .as_arr()
        .ok_or_else(|| structural(format!("{what} must be an array")))
}

fn check_rect(value: &Json, what: &str) -> Result<(), ArtifactError> {
    let rect = expect_obj(value, what)?;
    let find = |key: &str| -> Result<i64, ArtifactError> {
        rect.iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| expect_int(v, &format!("{what}.{key}")))
            .ok_or_else(|| structural(format!("{what} missing `{key}`")))?
    };
    let x = find("x")?;
    let y = find("y")?;
    let w = find("w")?;
    let h = find("h")?;
    if w < 0 || h < 0 {
        return Err(structural(format!("{what} has negative size ({w}x{h})")));
    }
    let _ = (x, y);
    Ok(())
}

fn cmd_name(cmd: &Json) -> Result<&str, ArtifactError> {
    let cmd_obj = expect_obj(cmd, "command")?;
    let name = cmd_obj
        .iter()
        .find(|(k, _)| k == "cmd")
        .map(|(_, v)| expect_str(v, "command.cmd"))
        .ok_or_else(|| structural("command missing `cmd`"))??;
    if !KNOWN_COMMANDS.contains(&name) {
        return Err(structural(format!("unknown command `{name}`")));
    }
    Ok(name)
}

/// Parse and structurally validate a complete artifact.
///
/// # Errors
///
/// [`ArtifactError::Json`] on malformed input (including floats),
/// [`ArtifactError::Structural`] on any contract violation.
pub fn parse_and_validate(input: &str) -> Result<ArtifactView, ArtifactError> {
    let root = parse(input)?;
    let root_obj = expect_obj(&root, "artifact")?;
    let get = |key: &str| -> Result<&Json, ArtifactError> {
        root_obj
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
            .ok_or_else(|| structural(format!("artifact missing `{key}`")))
    };

    let artifact_version = expect_int(get("artifact_version")?, "artifact_version")?;
    if artifact_version != i64::from(ARTIFACT_VERSION) {
        return Err(structural(format!(
            "unsupported artifact_version {artifact_version}"
        )));
    }
    let frame = expect_int(get("frame")?, "frame")?;
    if frame < 0 {
        return Err(structural("frame sequence must be >= 0"));
    }

    // Capabilities: every advertised command must be known (the table is
    // written by this crate; strictness catches tampered or stale artifacts
    // before a host ever dereferences them).
    let capabilities = expect_obj(get("capabilities")?, "capabilities")?;
    let cap_str = |key: &str| -> Result<&str, ArtifactError> {
        capabilities
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| expect_str(v, &format!("capabilities.{key}")))
            .ok_or_else(|| structural(format!("capabilities missing `{key}`")))?
    };
    if cap_str("renderer")? != "nxr-web" {
        return Err(structural("capabilities.renderer must be `nxr-web`"));
    }
    let commands_cap = capabilities
        .iter()
        .find(|(k, _)| k == "commands")
        .map(|(_, v)| expect_arr(v, "capabilities.commands"))
        .ok_or_else(|| structural("capabilities missing `commands`"))??;
    for entry in commands_cap {
        let name = expect_str(entry, "capabilities.commands[]")?;
        if !KNOWN_COMMANDS.contains(&name) {
            return Err(structural(format!(
                "capabilities advertise unknown command `{name}`"
            )));
        }
    }

    let theme_id = expect_str(get("theme_id")?, "theme_id")?.to_owned();
    if theme_id.is_empty() {
        return Err(structural("theme_id must not be empty"));
    }
    // Faces payload (ADR-0060 amendment §1): exactly FONT_COUNT entries in
    // fallback order; format-validated fail-closed (the host re-verifies
    // bytes against these digests with Web Crypto before painting).
    let faces = expect_arr(get("faces")?, "faces")?;
    if faces.len() != 10 {
        return Err(structural(format!(
            "faces must carry exactly 10 entries, got {}",
            faces.len()
        )));
    }
    let mut face_sha256s: Vec<String> = Vec::with_capacity(faces.len());
    for (index, entry) in faces.iter().enumerate() {
        let entry_what = format!("faces[{index}]");
        let obj = expect_obj(entry, &entry_what)?;
        let field = |key: &str| obj.iter().find(|(k, _)| k == key).map(|(_, v)| v);
        let entry_index = expect_int(
            field("index").ok_or_else(|| structural(format!("{entry_what} missing `index`")))?,
            &format!("{entry_what}.index"),
        )?;
        if entry_index != index as i64 {
            return Err(structural(format!(
                "{entry_what}.index {entry_index} != position {index}"
            )));
        }
        let _slot = expect_str(
            field("slot").ok_or_else(|| structural(format!("{entry_what} missing `slot`")))?,
            &format!("{entry_what}.slot"),
        )?;
        let weight = expect_int(
            field("weight").ok_or_else(|| structural(format!("{entry_what} missing `weight`")))?,
            &format!("{entry_what}.weight"),
        )?;
        if !(100..=900).contains(&weight) {
            return Err(structural(format!("{entry_what}.weight out of range")));
        }
        let sha256 = expect_str(
            field("sha256").ok_or_else(|| structural(format!("{entry_what} missing `sha256`")))?,
            &format!("{entry_what}.sha256"),
        )?;
        if sha256.len() != 64
            || !sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(structural(format!(
                "{entry_what}.sha256 must be lowercase hex64"
            )));
        }
        let _family = expect_str(
            field("family").ok_or_else(|| structural(format!("{entry_what} missing `family`")))?,
            &format!("{entry_what}.family"),
        )?;
        let bytes_b64 = expect_str(
            field("bytes").ok_or_else(|| structural(format!("{entry_what} missing `bytes`")))?,
            &format!("{entry_what}.bytes"),
        )?;
        if bytes_b64.is_empty() || !crate::faces::base64_decode_ok(bytes_b64) {
            return Err(structural(format!(
                "{entry_what}.bytes is not valid base64"
            )));
        }
        face_sha256s.push(sha256.to_owned());
    }
    let faces_license = expect_str(get("faces_license")?, "faces_license")?;
    if faces_license.is_empty() {
        return Err(structural("faces_license must not be empty"));
    }

    let theme = expect_obj(get("theme")?, "theme")?;
    for (token, value) in theme {
        let rgba = expect_str(value, "theme[]")?;
        let hex_digit = |b: u8| b.is_ascii_hexdigit() && !b.is_ascii_uppercase();
        if rgba.len() != 8 || !rgba.bytes().all(hex_digit) {
            return Err(structural(format!(
                "theme token `{token}` must be lowercase rrggbbaa hex"
            )));
        }
    }

    let list = expect_obj(get("list")?, "list")?;
    let list_get = |key: &str| -> Result<&Json, ArtifactError> {
        list.iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
            .ok_or_else(|| structural(format!("list missing `{key}`")))
    };
    let list_version = expect_int(list_get("list_version")?, "list.list_version")?;
    if !(1..=2).contains(&list_version) {
        return Err(structural(format!(
            "unsupported list_version {list_version}"
        )));
    }
    let viewport = expect_obj(list_get("viewport")?, "list.viewport")?;
    let viewport_get = |key: &str| -> Result<&Json, ArtifactError> {
        viewport
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
            .ok_or_else(|| structural(format!("viewport missing `{key}`")))
    };
    let width = expect_int(viewport_get("width")?, "viewport.width")?;
    let height = expect_int(viewport_get("height")?, "viewport.height")?;
    if width < 0 || height < 0 {
        return Err(structural("viewport dimensions must be >= 0"));
    }
    let dir = expect_str(viewport_get("dir")?, "viewport.dir")?;
    if dir != "ltr" && dir != "rtl" {
        return Err(structural(format!("viewport.dir `{dir}` is not ltr|rtl")));
    }
    let metrics_id = expect_str(viewport_get("metrics_id")?, "viewport.metrics_id")?.to_owned();
    if !metrics_id.starts_with("nexa-hb/1:") {
        return Err(structural(
            "viewport.metrics_id does not carry the `nexa-hb/1:` identity",
        ));
    }

    let commands = expect_arr(list_get("commands")?, "list.commands")?;
    let diagnostics = expect_arr(list_get("diagnostics")?, "list.diagnostics")?;

    let mut clip_stack: Vec<String> = Vec::new();
    let mut transform_stack: Vec<String> = Vec::new();
    let mut opacity_stack: Vec<String> = Vec::new();
    let mut draw_text_count = 0usize;
    let mut text_placeholder_count = 0usize;
    let mut native_leaf_count = 0usize;

    for (index, cmd) in commands.iter().enumerate() {
        let name = cmd_name(cmd).map_err(|e| match e {
            ArtifactError::Structural(m) => structural(format!("commands[{index}]: {m}")),
            other => other,
        })?;
        let obj = expect_obj(cmd, "command")?;
        let field = |key: &str| obj.iter().find(|(k, _)| k == key).map(|(_, v)| v);

        if list_version == 1 && V2_COMMANDS.contains(&name) {
            return Err(structural(format!(
                "commands[{index}]: v2 command `{name}` in list_version 1"
            )));
        }

        match name {
            "fill_rect"
            | "push_clip"
            | "present_native_leaf"
            | "focus_indicator"
            | "text_placeholder" => {
                // All five carry a `rect` (x/y/w/h integers).
                check_rect(
                    field("rect")
                        .ok_or_else(|| structural(format!("commands[{index}] missing `rect`")))?,
                    &format!("commands[{index}].rect"),
                )?;
            }
            "draw_text" => {
                check_rect(
                    field("frame")
                        .ok_or_else(|| structural(format!("commands[{index}] missing `frame`")))?,
                    &format!("commands[{index}].frame"),
                )?;
                // Artifact-internal metrics gate (ADR-0060 amendment §4(ii)):
                // a draw_text whose identity differs from the viewport's is
                // refused here, in addition to the painter's own gate.
                let cmd_metrics = expect_str(
                    field("metrics_id").ok_or_else(|| {
                        structural(format!("commands[{index}] missing `metrics_id`"))
                    })?,
                    &format!("commands[{index}].metrics_id"),
                )?;
                if cmd_metrics != metrics_id {
                    return Err(structural(format!(
                        "commands[{index}]: draw_text metrics_id does not match viewport"
                    )));
                }
                let size_lu = expect_int(
                    field("size_lu").ok_or_else(|| {
                        structural(format!("commands[{index}] missing `size_lu`"))
                    })?,
                    &format!("commands[{index}].size_lu"),
                )?;
                if !(0..=1_000_000).contains(&size_lu) {
                    return Err(structural(format!(
                        "commands[{index}].size_lu out of range"
                    )));
                }
                let text = expect_str(
                    field("text")
                        .ok_or_else(|| structural(format!("commands[{index}] missing `text`")))?,
                    &format!("commands[{index}].text"),
                )?;
                let text_len = text.len() as i64;
                let line_count = expect_int(
                    field("line_count").ok_or_else(|| {
                        structural(format!("commands[{index}] missing `line_count`"))
                    })?,
                    &format!("commands[{index}].line_count"),
                )?;
                // Additive §6.5 payload (impl-1 requirement): the glyph
                // payload must be present so no host re-derives geometry.
                let lines = expect_arr(
                    field("lines").ok_or_else(|| {
                        structural(format!("commands[{index}] missing `lines` payload"))
                    })?,
                    &format!("commands[{index}].lines"),
                )?;
                if line_count >= 0 && (lines.len() as i64) != line_count {
                    return Err(structural(format!(
                        "commands[{index}]: line_count {line_count} != lines payload length {}",
                        lines.len()
                    )));
                }
                // Span/cluster sanity (ADR-0060 amendment §2): each run's
                // span must be ordered, lie inside the text, and non-empty
                // when it contains glyphs. The painter re-checks per glyph.
                for (line_index, line) in lines.iter().enumerate() {
                    let line_what = format!("commands[{index}].lines[{line_index}]");
                    let line_obj = expect_obj(line, &line_what)?;
                    let runs = line_obj
                        .iter()
                        .find(|(k, _)| k == "runs")
                        .map(|(_, v)| v)
                        .ok_or_else(|| structural(format!("{line_what} missing `runs`")))?;
                    let runs = expect_arr(runs, &format!("{line_what}.runs"))?;
                    for (run_index, run) in runs.iter().enumerate() {
                        let run_obj = expect_obj(
                            run,
                            &format!("commands[{index}].lines[{line_index}].runs[{run_index}]"),
                        )?;
                        let span = run_obj
                            .iter()
                            .find(|(k, _)| k == "span")
                            .map(|(_, v)| v)
                            .ok_or_else(|| {
                                structural(format!(
                                    "commands[{index}].lines[{line_index}].runs[{run_index}] missing `span`"
                                ))
                            })?;
                        let span = expect_arr(
                            span,
                            &format!(
                                "commands[{index}].lines[{line_index}].runs[{run_index}].span"
                            ),
                        )?;
                        if span.len() != 2 {
                            return Err(structural(format!(
                                "commands[{index}].lines[{line_index}].runs[{run_index}].span must be [start,end]"
                            )));
                        }
                        let span_start = expect_int(
                            &span[0],
                            &format!(
                                "commands[{index}].lines[{line_index}].runs[{run_index}].span[0]"
                            ),
                        )?;
                        let span_end = expect_int(
                            &span[1],
                            &format!(
                                "commands[{index}].lines[{line_index}].runs[{run_index}].span[1]"
                            ),
                        )?;
                        if span_start < 0 || span_end < span_start || span_end > text_len {
                            return Err(structural(format!(
                                "commands[{index}].lines[{line_index}].runs[{run_index}].span out of bounds"
                            )));
                        }
                    }
                }
                draw_text_count += 1;
            }
            "draw_image_placeholder" => {
                check_rect(
                    field("rect")
                        .ok_or_else(|| structural(format!("commands[{index}] missing `rect`")))?,
                    &format!("commands[{index}].rect"),
                )?;
                let _ = expect_str(
                    field("source")
                        .ok_or_else(|| structural(format!("commands[{index}] missing `source`")))?,
                    &format!("commands[{index}].source"),
                )?;
            }
            "push_transform" | "push_opacity" => {
                let node = expect_str(
                    field("node")
                        .ok_or_else(|| structural(format!("commands[{index}] missing `node`")))?,
                    &format!("commands[{index}].node"),
                )?
                .to_owned();
                if name == "push_transform" {
                    let _ = expect_int(
                        field("dx")
                            .ok_or_else(|| structural(format!("commands[{index}] missing `dx`")))?,
                        &format!("commands[{index}].dx"),
                    )?;
                    let _ = expect_int(
                        field("dy")
                            .ok_or_else(|| structural(format!("commands[{index}] missing `dy`")))?,
                        &format!("commands[{index}].dy"),
                    )?;
                    transform_stack.push(node);
                } else {
                    let permille = expect_int(
                        field("opacity_permille").ok_or_else(|| {
                            structural(format!("commands[{index}] missing `opacity_permille`"))
                        })?,
                        &format!("commands[{index}].opacity_permille"),
                    )?;
                    if !(0..=1000).contains(&permille) {
                        return Err(structural(format!(
                            "commands[{index}]: opacity_permille {permille} out of range"
                        )));
                    }
                    opacity_stack.push(node);
                }
            }
            "pop_transform" | "pop_opacity" | "pop_clip" => {
                let node = expect_str(
                    field("node")
                        .ok_or_else(|| structural(format!("commands[{index}] missing `node`")))?,
                    &format!("commands[{index}].node"),
                )?;
                let stack = if name == "pop_transform" {
                    &mut transform_stack
                } else if name == "pop_opacity" {
                    &mut opacity_stack
                } else {
                    &mut clip_stack
                };
                let Some(top) = stack.pop() else {
                    return Err(structural(format!(
                        "commands[{index}]: `{name}` with no matching push"
                    )));
                };
                if top != node {
                    return Err(structural(format!(
                        "commands[{index}]: `{name}` pops node `{node}` but innermost scope is `{top}`"
                    )));
                }
            }
            _ => {
                // fill_rect/push_clip handled below for clip push tracking.
            }
        }

        if name == "push_clip" {
            let node = expect_str(
                field("node")
                    .ok_or_else(|| structural(format!("commands[{index}] missing `node`")))?,
                &format!("commands[{index}].node"),
            )?;
            clip_stack.push(node.to_owned());
        }
        if name == "present_native_leaf" {
            let _ = expect_str(
                field("slot_kind")
                    .ok_or_else(|| structural(format!("commands[{index}] missing `slot_kind`")))?,
                &format!("commands[{index}].slot_kind"),
            )?;
            native_leaf_count += 1;
        }
        if name == "text_placeholder" {
            let reason = expect_str(
                field("reason")
                    .ok_or_else(|| structural(format!("commands[{index}] missing `reason`")))?,
                &format!("commands[{index}].reason"),
            )?;
            if reason.is_empty() {
                return Err(structural(format!(
                    "commands[{index}]: empty placeholder reason"
                )));
            }
            text_placeholder_count += 1;
        }
    }

    if !clip_stack.is_empty() {
        return Err(structural(format!(
            "unbalanced clip scopes at end of list ({} open)",
            clip_stack.len()
        )));
    }
    if !transform_stack.is_empty() {
        return Err(structural(format!(
            "unbalanced transform scopes at end of list ({} open)",
            transform_stack.len()
        )));
    }
    if !opacity_stack.is_empty() {
        return Err(structural(format!(
            "unbalanced opacity scopes at end of list ({} open)",
            opacity_stack.len()
        )));
    }

    Ok(ArtifactView {
        artifact_version,
        frame,
        theme_id,
        theme_tokens: theme.len(),
        list_version,
        metrics_id,
        command_count: commands.len(),
        diagnostics_count: diagnostics.len(),
        draw_text_count,
        text_placeholder_count,
        native_leaf_count,
        face_count: faces.len(),
    })
}

/// Fail-closed metrics-identity gate (RA §7.1 `MetricsIdMismatch` posture).
///
/// # Errors
///
/// [`ArtifactError::MetricsIdMismatch`] when the artifact's viewport metrics
/// identity differs from `expected`.
pub fn check_metrics_id(
    expected: &str,
    artifact_json: &str,
) -> Result<ArtifactView, ArtifactError> {
    let view = parse_and_validate(artifact_json)?;
    if view.metrics_id != expected {
        return Err(ArtifactError::MetricsIdMismatch {
            expected: expected.to_owned(),
            actual: view.metrics_id,
        });
    }
    Ok(view)
}
