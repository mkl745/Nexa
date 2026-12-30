//! Event staging buffer + web event grammar (ADR-0058 amendment §1/§2; PD-44).
//!
//! The host never passes pointers across the boundary. It reserves `len`
//! bytes of the crate's `thread_local!` staging buffer via
//! `nxr_web_event_reserve`, writes the event JSON there, then calls
//! `nxr_web_dispatch_event(len)`. Rust parses exactly the staged bytes.
//!
//! Grammar (hand-rolled JSON subset; integers only, no floats):
//!
//! ```text
//! {"kind":"click","point":{"x_px":1,"y_px":2},"density":{"num":1,"den":1}}
//! {"kind":"text_edit","value":"…"}        // target = current engine focus
//! {"kind":"submit"}                      // target = current engine focus
//! {"kind":"focus","focused":true}        // see Session::dispatch_event_json
//! {"kind":"key","key":"tab"|"enter"|"space","shift":true|false}
//! ```
//!
//! Unknown keys are rejected (fail-closed, strict grammar). `Escape` and any
//! other unmapped key are *accepted transport* with outcome code 5 — they are
//! deliberately not a command kind of their own.

use std::cell::RefCell;

use nexa_ui::render::renderer::DensityRatio;

use crate::json::{Json, parse};

/// Capacity of the thread-local event staging buffer (64 KiB, fixed).
pub const EVENT_STAGE_CAPACITY: u32 = 64 * 1024;

/// Parsed web event (integers only; no floats anywhere on the engine side).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebEvent {
    /// Pointer activation at device-pixel coordinates.
    Click {
        /// Raw device-pixel point.
        point: PointPx,
        /// px→dp ratio (both fields must be ≥ 1).
        density: DensityRatio,
    },
    /// Text edit directed at the current engine focus (`TextField`).
    TextEdit {
        /// New value; any UTF-8, bounded by the staging capacity.
        value: String,
    },
    /// Submit directed at the current engine focus (`TextField`).
    Submit,
    /// Host focus notification for the current engine focus.
    Focus {
        /// Whether the target gained focus.
        focused: bool,
    },
    /// Keyboard activation.
    Key {
        /// Mapped key. `Escape` (and everything else) is `Unmapped` ⇒ code 5.
        key: WebKey,
        /// Shift modifier (default false).
        shift: bool,
    },
}

/// Device-pixel point (raw integers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointPx {
    /// x in device pixels.
    pub x_px: i64,
    /// y in device pixels.
    pub y_px: i64,
}

/// The mapped keys (impl-3 set). Escape is deliberately absent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebKey {
    /// Tab (Shift-Tab when `shift` is set).
    Tab,
    /// Enter.
    Enter,
    /// Space.
    Space,
    /// Anything else — accepted, outcome 5.
    Unmapped,
}

/// Event parse failure; carried to the host as outcome code 6 + message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventError {
    /// Human-readable failure.
    pub message: String,
}

impl EventError {
    fn new(message: String) -> EventError {
        EventError { message }
    }
}

fn expect_object<'a>(value: &'a Json, what: &str) -> Result<&'a [(String, Json)], EventError> {
    value
        .as_obj()
        .ok_or_else(|| EventError::new(format!("{what} must be a JSON object")))
}

fn reject_unknown_keys(
    obj: &[(String, Json)],
    allowed: &[&str],
    what: &str,
) -> Result<(), EventError> {
    for (key, _) in obj {
        if !allowed.contains(&key.as_str()) {
            return Err(EventError::new(format!("{what}: unknown key {key:?}")));
        }
    }
    Ok(())
}

fn get<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a Json> {
    obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn get_int(obj: &[(String, Json)], key: &str, what: &str) -> Result<i64, EventError> {
    get(obj, key)
        .and_then(Json::as_int)
        .ok_or_else(|| EventError::new(format!("{what}: missing or non-integer key {key:?}")))
}

fn get_str<'a>(obj: &'a [(String, Json)], key: &str, what: &str) -> Result<&'a str, EventError> {
    get(obj, key)
        .and_then(Json::as_str)
        .ok_or_else(|| EventError::new(format!("{what}: missing or non-string key {key:?}")))
}

fn get_bool(obj: &[(String, Json)], key: &str, what: &str) -> Result<bool, EventError> {
    match get(obj, key) {
        Some(Json::Bool(v)) => Ok(*v),
        _ => Err(EventError::new(format!(
            "{what}: missing or non-boolean key {key:?}"
        ))),
    }
}

/// Parse one event JSON document, strictly (ADR-0058 amendment §1).
///
/// # Errors
///
/// [`EventError`] on any structural or grammatical defect (the FFI boundary
/// maps this to outcome code 6 with the message in the error exports).
pub fn parse_event(input: &str) -> Result<WebEvent, EventError> {
    let value = parse(input).map_err(|e| EventError::new(format!("event JSON: {e}")))?;
    let root = expect_object(&value, "event")?;
    let kind = get_str(root, "kind", "event")?;
    match kind {
        "click" => {
            reject_unknown_keys(root, &["kind", "point", "density"], "click")?;
            let point = expect_object(
                get(root, "point")
                    .ok_or_else(|| EventError::new("click: missing \"point\"".to_string()))?,
                "click.point",
            )?;
            reject_unknown_keys(point, &["x_px", "y_px"], "click.point")?;
            let x_px = get_int(point, "x_px", "click.point")?;
            let y_px = get_int(point, "y_px", "click.point")?;
            let density = expect_object(
                get(root, "density")
                    .ok_or_else(|| EventError::new("click: missing \"density\"".to_string()))?,
                "click.density",
            )?;
            reject_unknown_keys(density, &["num", "den"], "click.density")?;
            let num = get_int(density, "num", "click.density")?;
            let den = get_int(density, "den", "click.density")?;
            if num < 1 || den < 1 || num > 10_000 || den > 10_000 {
                return Err(EventError::new(format!(
                    "click.density out of range ({num}/{den}); expected 1..=10000"
                )));
            }
            Ok(WebEvent::Click {
                point: PointPx { x_px, y_px },
                density: DensityRatio { num, den },
            })
        }
        "text_edit" => {
            reject_unknown_keys(root, &["kind", "value"], "text_edit")?;
            let value = get_str(root, "value", "text_edit")?;
            Ok(WebEvent::TextEdit {
                value: value.to_string(),
            })
        }
        "submit" => {
            reject_unknown_keys(root, &["kind"], "submit")?;
            Ok(WebEvent::Submit)
        }
        "focus" => {
            reject_unknown_keys(root, &["kind", "focused"], "focus")?;
            Ok(WebEvent::Focus {
                focused: get_bool(root, "focused", "focus")?,
            })
        }
        "key" => {
            reject_unknown_keys(root, &["kind", "key", "shift"], "key")?;
            let raw = get_str(root, "key", "key")?;
            let key = match raw {
                "tab" => WebKey::Tab,
                "enter" => WebKey::Enter,
                "space" => WebKey::Space,
                _ => WebKey::Unmapped,
            };
            let shift = match get(root, "shift") {
                Some(Json::Bool(v)) => *v,
                None => false,
                Some(_) => {
                    return Err(EventError::new(
                        "key: \"shift\" must be a boolean".to_string(),
                    ));
                }
            };
            Ok(WebEvent::Key { key, shift })
        }
        other => Err(EventError::new(format!(
            "unknown event kind {other:?}; expected one of click|text_edit|submit|focus|key"
        ))),
    }
}

thread_local! {
    /// Fixed 64 KiB staging buffer, allocated on first use. Never resized
    /// afterwards, so the base pointer handed to the host stays stable.
    static STAGE: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
    /// Live verify session (set by `frame::set_scenario`); the dispatch
    /// export drives it (ADR-0058 amendment §2).
    static SESSION: RefCell<Option<crate::fixtures::Session>> = const { RefCell::new(None) };
}

fn stage_base() -> *const u8 {
    STAGE.with(|stage| {
        let mut stage = stage.borrow_mut();
        if stage.is_none() {
            *stage = Some(vec![0u8; EVENT_STAGE_CAPACITY as usize]);
        }
        stage.as_ref().expect("stage initialized").as_ptr()
    })
}

/// Reserve `len` bytes of the staging buffer for the host's event write.
/// Returns the buffer offset (wasm: into linear memory) or `0` when the
/// event does not fit — the host MUST refuse to send the event in that case
/// (fail-visible; outcome code 6 if it sends anyway).
#[must_use]
pub fn event_reserve(len: u32) -> u32 {
    if len == 0 || len > EVENT_STAGE_CAPACITY {
        return 0;
    }
    stage_base() as usize as u32
}

/// Consume the staged event (called by the `nxr_web_dispatch_event` export).
/// Returns the outcome code; transport/parse/dispatch failures are code 6
/// with the message in the existing error exports (never a trap).
#[must_use]
pub fn dispatch_event(len: u32) -> u32 {
    if len == 0 || len > EVENT_STAGE_CAPACITY {
        crate::frame::set_last_error(format!(
            "nxr_web_dispatch_event: invalid length {len} (capacity {EVENT_STAGE_CAPACITY})"
        ));
        return 6;
    }
    let bytes = STAGE.with(|stage| match &*stage.borrow() {
        Some(stage) => stage[..len as usize].to_vec(),
        None => Vec::new(),
    });
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text.to_string(),
        Err(_) => {
            crate::frame::set_last_error("event payload is not valid UTF-8".to_string());
            return 6;
        }
    };
    SESSION.with(|cell| match cell.borrow_mut().as_mut() {
        Some(session) => match session.dispatch_event_json(&text) {
            Ok(code) => {
                crate::frame::clear_last_error();
                code
            }
            Err(message) => {
                crate::frame::set_last_error(message);
                6
            }
        },
        None => {
            crate::frame::set_last_error(
                "no session (call nxr_web_set_scenario first)".to_string(),
            );
            6
        }
    })
}

/// Install the live session (replacing any previous one).
pub fn set_session(session: crate::fixtures::Session) {
    SESSION.with(|cell| {
        *cell.borrow_mut() = Some(session);
    });
}

/// Borrow the live session (frame path).
pub(crate) fn with_session<R>(f: impl FnOnce(&crate::fixtures::Session) -> R) -> Option<R> {
    SESSION.with(|cell| cell.borrow().as_ref().map(f))
}
