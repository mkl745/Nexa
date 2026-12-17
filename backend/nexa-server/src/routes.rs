//! HTTP layer of the notes service.
#![allow(clippy::result_large_err)]

use std::sync::Arc;
use std::time::Instant;

use nexa_http::{HttpError, Request, Response, Router, Status, Validator, Value};

use crate::repository::{NewNote, NoteUpdate, NotesRepository, UpdateOutcome};

/// Shared application state.
#[derive(Debug, Clone)]
pub struct NotesApp {
    /// Repository over the platform's pool.
    pub repository: NotesRepository,
    /// When the service started (uptime reporting).
    pub started_at: Instant,
    /// Service name reported by `/`.
    pub name: String,
}

const TITLE_MAX: usize = 120;
const BODY_MAX: usize = 10_000;
const PRIORITY_MAX: i64 = 5;
const PAGE_DEFAULT: i64 = 20;
const PAGE_MAX: i64 = 100;

impl NotesApp {
    /// Builds the app around a repository.
    pub fn new(repository: NotesRepository, name: impl Into<String>) -> NotesApp {
        NotesApp {
            repository,
            started_at: Instant::now(),
            name: name.into(),
        }
    }

    /// Router with every route registered.
    pub fn router(&self) -> Router {
        let app = Arc::new(self.clone());
        let mut router = Router::new();

        // Root: a machine-readable index, so the service is discoverable.
        let index_app = Arc::clone(&app);
        router.get("/", move |_| Response::json(&index_app.describe()));

        // Collection -----------------------------------------------------
        let list_app = Arc::clone(&app);
        router.get_result("/api/notes", move |request: Request| {
            let (limit, offset, search) = page_parameters(&request)?;
            let (notes, total) = list_app
                .repository
                .list(limit, offset, search.as_deref())
                .map_err(|error| {
                    log_internal("list_notes", &error.to_string());
                    NotesRepository::classify(&error)
                })?;
            let items: Vec<Value> = notes.iter().map(|note| note.to_json()).collect();
            Ok(Response::json(&Value::object([
                ("items", Value::array(items)),
                ("total", Value::from(total)),
                ("limit", Value::from(limit)),
                ("offset", Value::from(offset)),
            ])))
        });

        let create_app = Arc::clone(&app);
        router.post_result("/api/notes", move |request: Request| {
            let body: Value = request.json()?;
            let new = validated_new_note(&body)?;
            let note = create_app.repository.create(&new).map_err(|error| {
                log_internal("create_note", &error.to_string());
                NotesRepository::classify(&error)
            })?;
            Ok(Response::created(&note.to_json())
                .with_header("location", format!("/api/notes/{}", note.id)))
        });

        // Item -----------------------------------------------------------
        let get_app = Arc::clone(&app);
        router.get_result("/api/notes/{id}", move |request: Request| {
            let id = path_id(&request)?;
            match get_app.repository.get(id).map_err(classify("get_note"))? {
                Some(note) => Ok(Response::json(&note.to_json())),
                None => Err(not_found(id)),
            }
        });

        let update_app = Arc::clone(&app);
        router.put_result("/api/notes/{id}", move |request: Request| {
            let id = path_id(&request)?;
            let body: Value = request.json()?;
            let update = validated_update(&body)?;
            match update_app
                .repository
                .update(id, &update)
                .map_err(classify("update_note"))?
            {
                UpdateOutcome::Updated(note) => Ok(Response::json(&note.to_json())),
                UpdateOutcome::NotFound => Err(not_found(id)),
                UpdateOutcome::Conflict(current) => Ok(Response::json(&Value::object([
                    ("code", Value::from("version_conflict")),
                    (
                        "message",
                        Value::from("the note was modified; refetch and retry"),
                    ),
                    ("current", current.to_json()),
                ]))
                .with_status(Status::CONFLICT)),
            }
        });

        let delete_app = Arc::clone(&app);
        router.delete_result("/api/notes/{id}", move |request: Request| {
            let id = path_id(&request)?;
            match delete_app
                .repository
                .delete(id)
                .map_err(classify("delete_note"))?
            {
                true => Ok(Response::no_content()),
                false => Err(not_found(id)),
            }
        });

        let audit_app = Arc::clone(&app);
        router.get_result("/api/notes/{id}/audit", move |request: Request| {
            let id = path_id(&request)?;
            if audit_app
                .repository
                .get(id)
                .map_err(classify("audit_get"))?
                .is_none()
            {
                return Err(not_found(id));
            }
            let entries = audit_app
                .repository
                .audit_trail(id, 50)
                .map_err(classify("audit"))?;
            let items: Vec<Value> = entries
                .into_iter()
                .map(|(action, at)| {
                    Value::object([("action", Value::from(action)), ("at", Value::from(at))])
                })
                .collect();
            Ok(Response::json(&Value::object([(
                "items",
                Value::array(items),
            )])))
        });

        // Operations -----------------------------------------------------
        let stats_app = Arc::clone(&app);
        router.get_result("/api/stats", move |_| {
            let stats = stats_app.repository.stats().map_err(classify("stats"))?;
            let by_priority: Vec<Value> = stats
                .by_priority
                .iter()
                .map(|(priority, count)| {
                    Value::object([
                        ("priority", Value::from(*priority)),
                        ("count", Value::from(*count)),
                    ])
                })
                .collect();
            let pool = stats_app.repository.pool().stats();
            Ok(Response::json(&Value::object([
                ("notes", Value::from(stats.total)),
                ("audit_entries", Value::from(stats.audit_entries)),
                ("by_priority", Value::array(by_priority)),
                (
                    "uptime_seconds",
                    Value::from(stats_app.started_at.elapsed().as_secs() as i64),
                ),
                ("pool_opened", Value::from(pool.opened as i64)),
                ("pool_in_use", Value::from(pool.in_use as i64)),
            ])))
        });

        let purge_app = Arc::clone(&app);
        router.post_result("/api/maintenance/purge", move |request: Request| {
            let body: Value = request.json()?;
            let keep_days = body
                .get("older_than_days")
                .and_then(Value::as_i64)
                .unwrap_or(30);
            let mut validator = Validator::new();
            validator.range("older_than_days", keep_days, 0, 3650);
            validator.finish()?;
            let removed = purge_app
                .repository
                .purge_older_than(keep_days)
                .map_err(classify("purge"))?;
            Ok(Response::json(&Value::object([(
                "removed",
                Value::from(removed as i64),
            )])))
        });

        // Async runtime demonstration ------------------------------------
        let ping_app = Arc::clone(&app);
        router.get_async("/api/async/ping", move |_| {
            let app = Arc::clone(&ping_app);
            async move {
                // Two concurrent sleeps on the async runtime: this handler really
                // suspends the worker instead of blocking it.
                let started = Instant::now();
                let first = nexa_async::sleep(std::time::Duration::from_millis(5));
                let second = nexa_async::sleep(std::time::Duration::from_millis(5));
                futures_join(first, second).await;
                Ok(Response::json(&Value::object([
                    ("app", Value::from(app.name.clone())),
                    (
                        "elapsed_ms",
                        Value::from(started.elapsed().as_millis() as i64),
                    ),
                    ("engine", Value::from("nexa-async")),
                ])))
            }
        });

        router
    }

    /// Service description served at `/`.
    fn describe(&self) -> Value {
        Value::object([
            ("service", Value::from(self.name.clone())),
            ("version", Value::from(env!("CARGO_PKG_VERSION"))),
            (
                "endpoints",
                Value::array(
                    [
                        "GET /healthz",
                        "GET /readyz",
                        "GET /api/stats",
                        "GET /api/notes?limit=&offset=&q=",
                        "POST /api/notes",
                        "GET /api/notes/{id}",
                        "PUT /api/notes/{id}",
                        "DELETE /api/notes/{id}",
                        "GET /api/notes/{id}/audit",
                        "POST /api/maintenance/purge",
                        "GET /api/async/ping",
                    ]
                    .into_iter()
                    .map(Value::from)
                    .collect(),
                ),
            ),
        ])
    }
}

/// Joins two futures, forwarding the outer waker to both, so the two timer
/// sleeps really overlap (the runtime is single-threaded per worker, so a
/// sequential `await` would take twice as long).
async fn futures_join<A, B>(a: A, b: B)
where
    A: std::future::Future<Output = ()>,
    B: std::future::Future<Output = ()>,
{
    let mut first = std::pin::pin!(a);
    let mut second = std::pin::pin!(b);
    let mut first_done = false;
    let mut second_done = false;
    std::future::poll_fn(move |cx| {
        if !first_done && first.as_mut().poll(cx).is_ready() {
            first_done = true;
        }
        if !second_done && second.as_mut().poll(cx).is_ready() {
            second_done = true;
        }
        if first_done && second_done {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    })
    .await
}

fn classify(operation: &'static str) -> impl Fn(nexa_db::DbError) -> HttpError {
    move |error| {
        log_internal(operation, &error.to_string());
        NotesRepository::classify(&error)
    }
}

fn log_internal(operation: &str, detail: &str) {
    // The detail stays in the process log; responses carry only the problem code.
    eprintln!("[nexa-server] {operation} failed: {detail}");
}

fn not_found(id: i64) -> HttpError {
    HttpError::new(
        Status::NOT_FOUND,
        "note_not_found",
        format!("note {id} does not exist"),
    )
}

fn path_id(request: &Request) -> Result<i64, HttpError> {
    let raw = request.param("id").unwrap_or_default();
    let mut validator = Validator::new();
    let parsed = raw.parse::<i64>().ok();
    if parsed.is_none() {
        validator.fail("id", "must be a positive integer");
    }
    validator.finish()?;
    match parsed {
        Some(id) if id > 0 => Ok(id),
        _ => Err(HttpError::new(
            Status::NOT_FOUND,
            "note_not_found",
            "no note with that identifier",
        )),
    }
}

fn page_parameters(request: &Request) -> Result<(i64, i64, Option<String>), HttpError> {
    let mut validator = Validator::new();
    let limit = request
        .query_param("limit")
        .map(|raw| raw.parse::<i64>().ok())
        .unwrap_or(Some(PAGE_DEFAULT));
    let offset = request
        .query_param("offset")
        .map(|raw| raw.parse::<i64>().ok())
        .unwrap_or(Some(0));
    let (limit, offset) = match (limit, offset) {
        (Some(limit), Some(offset)) => (limit, offset),
        (limit, _) if limit.is_none() => {
            validator.fail("limit", "must be an integer between 1 and 100");
            (0, 0)
        }
        _ => {
            validator.fail("offset", "must be a non-negative integer");
            (0, 0)
        }
    };
    validator.range("limit", limit, 1, PAGE_MAX);
    validator.check("offset", offset >= 0, "must be zero or greater");
    let search = request.query_param("q").map(|text| text.trim().to_string());
    if let Some(text) = &search {
        validator.check(
            "q",
            text.chars().count() <= TITLE_MAX,
            "search text is too long",
        );
    }
    validator.finish()?;
    Ok((limit, offset, search.filter(|text| !text.is_empty())))
}

fn validated_new_note(body: &Value) -> Result<NewNote, HttpError> {
    let title = body
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let body_text = body
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let priority = body.get("priority").and_then(Value::as_i64).unwrap_or(0);

    let mut validator = Validator::new();
    validator.required_text("title", &title, TITLE_MAX);
    validator.optional_text("body", &body_text, BODY_MAX);
    validator.range("priority", priority, 0, PRIORITY_MAX);
    validator.finish()?;
    Ok(NewNote {
        title: title.trim().to_string(),
        body: body_text,
        priority,
    })
}

fn validated_update(body: &Value) -> Result<NoteUpdate, HttpError> {
    let new = validated_new_note(body)?;
    let expected_version = body.get("version").and_then(Value::as_i64);
    let mut validator = Validator::new();
    if let Some(version) = expected_version {
        validator.check("version", version >= 1, "must be a positive integer");
        validator.finish()?;
    }
    Ok(NoteUpdate {
        title: new.title,
        body: new.body,
        priority: new.priority,
        expected_version,
    })
}
