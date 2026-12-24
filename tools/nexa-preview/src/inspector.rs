//! Read-only UI state inspection (`nexa.ui.state-inspector/v1`).
//!
//! PREVIEW_ARCHITECTURE §5: the preview exposes a **read-only** view of the
//! component tree and state values for debugging. The transport is
//! in-process/CLI-local (OQ-UI-22 stays OPEN — this surface does not resolve
//! it). Snapshot values use the STATE_MODEL §16 JSON v1 codec; arbitrary-type
//! codec values report `"not-fixtureable"` rather than inventing a shape
//! (OQ-UI-23 OPEN).

use nexa_http::Value as Json;

use crate::interp::Value;

/// One inspected component instance.
#[derive(Clone, Debug, PartialEq)]
pub struct ComponentSnapshot {
    /// Component name (from the AST).
    pub name: String,
    /// Context path as `slot:key` segments.
    pub path: String,
    /// State members in declaration order with their JSON v1 values.
    pub states: Vec<(String, Json)>,
}

/// A full read-only snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct StateSnapshot {
    /// Component instances in deterministic (path) order.
    pub components: Vec<ComponentSnapshot>,
}

impl StateSnapshot {
    /// Serialize as the `nexa.ui.state-inspector/v1` JSON document.
    #[must_use]
    pub fn to_value(&self) -> Json {
        let components = self
            .components
            .iter()
            .map(|c| {
                let states = c
                    .states
                    .iter()
                    .map(|(member, value)| {
                        Json::Object(
                            [
                                ("member".to_string(), Json::String(member.clone())),
                                ("value".to_string(), value.clone()),
                            ]
                            .into_iter()
                            .collect(),
                        )
                    })
                    .collect();
                Json::Object(
                    [
                        ("name".to_string(), Json::String(c.name.clone())),
                        ("path".to_string(), Json::String(c.path.clone())),
                        ("states".to_string(), Json::Array(states)),
                    ]
                    .into_iter()
                    .collect(),
                )
            })
            .collect();
        Json::Object(
            [
                (
                    "schema".to_string(),
                    Json::String("nexa.ui.state-inspector/v1".to_string()),
                ),
                ("access".to_string(), Json::String("read-only".to_string())),
                ("components".to_string(), Json::Array(components)),
            ]
            .into_iter()
            .collect(),
        )
    }
}

/// Encode an interpreter value in the JSON v1 codec (the deterministic
/// encoding the preview uses everywhere).
#[must_use]
pub fn value_to_json(value: &Value) -> Json {
    match value {
        Value::Unit | Value::Never => Json::Null,
        Value::Bool(b) => Json::Bool(*b),
        Value::I64(i) => Json::Number(*i as f64),
        Value::I128(i) => Json::Number(*i as f64),
        Value::U64(u) => Json::Number(*u as f64),
        Value::U128(u) => Json::Number(*u as f64),
        Value::F32(f) => Json::Number(f64::from(*f)),
        Value::F64(f) => Json::Number(*f),
        Value::Char(c) => Json::String(c.to_string()),
        Value::Str(s) => Json::String(s.to_string()),
        Value::String(s) => Json::String(s.borrow().clone()),
        Value::Vec(items) => Json::Array(items.borrow().iter().map(value_to_json).collect()),
        Value::Tuple(items) => Json::Array(items.borrow().iter().map(value_to_json).collect()),
        Value::Enum { discr, fields } => {
            if fields.borrow().is_empty() {
                Json::Number(*discr as f64)
            } else {
                Json::Object(
                    [
                        ("tag".to_string(), Json::Number(*discr as f64)),
                        (
                            "fields".to_string(),
                            Json::Array(fields.borrow().iter().map(value_to_json).collect()),
                        ),
                    ]
                    .into_iter()
                    .collect(),
                )
            }
        }
        // OQ-UI-23: opaque shapes are not expressed in the JSON v1 codec.
        _ => Json::String("not-fixtureable".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn snapshots_serialize_as_the_state_inspector_v1_document() {
        let snapshot = StateSnapshot {
            components: vec![ComponentSnapshot {
                name: "Counter".to_string(),
                path: "0:0".to_string(),
                states: vec![("count".to_string(), Json::Number(10.0))],
            }],
        };
        let json = snapshot.to_value().to_json_string();
        assert!(json.contains("nexa.ui.state-inspector/v1"));
        assert!(json.contains("read-only"));
        assert!(json.contains("\"count\""));
        // Byte-stable across calls.
        assert_eq!(json, snapshot.to_value().to_json_string());
    }

    #[test]
    fn values_use_the_json_v1_codec_and_mark_opaque_shapes() {
        assert_eq!(value_to_json(&Value::I64(7)), Json::Number(7.0));
        assert_eq!(
            value_to_json(&Value::Str(Rc::from("hi"))),
            Json::String("hi".to_string())
        );
        assert_eq!(
            value_to_json(&Value::Handler(3)),
            Json::String("not-fixtureable".to_string())
        );
    }
}
