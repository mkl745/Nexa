//! Capability table exported inside every frame artifact (ADR-0058/0059).
//!
//! The table is static for this crate version: the host reads it to decide
//! which legal-but-absent features to fail closed on (never to "optimistically"
//! enable one). The `draw_text` entry documents the impl-2 posture: the
//! per-cluster subset text port is implemented (ADR-0060 amendment) — the
//! JS painter draws admitted runs (Latin/Greek/Cyrillic, ltr, level 0) per
//! cluster via `fillText` and fail-closes everything else as a visible
//! labelled placeholder plus a diagnostics counter.

use crate::json::Json;

/// Static capability object embedded in the artifact.
#[must_use]
pub fn capability_table() -> Json {
    Json::Obj(vec![
        ("renderer".into(), Json::Str("nxr-web".into())),
        (
            "renderer_version".into(),
            Json::Str(env!("CARGO_PKG_VERSION").into()),
        ),
        ("boundary".into(), Json::Str("pull".into())),
        ("list_version_max".into(), Json::Int(2)),
        (
            "commands".into(),
            Json::Arr(
                [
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
                ]
                .into_iter()
                .map(|c| Json::Str(c.into()))
                .collect(),
            ),
        ),
        (
            "draw_text".into(),
            Json::Str("per-cluster-filltext-subset".into()),
        ),
        ("native_slots".into(), Json::Bool(false)),
        ("v2_commands".into(), Json::Bool(true)),
        ("a11y".into(), Json::Bool(false)),
    ])
}
