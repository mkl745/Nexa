# Runtime profiles and packaging

Status: **implemented** (`runtime/nexa-platform`, crate `nexa-platform`, 20 lib +
11 integration tests). Profiles change real behaviour — worker counts, body
caps, deadlines, log format and start-up refusals — not just labels in a log.

## The four profiles

| | development | test | production | edge |
| --- | --- | --- | --- | --- |
| HTTP workers | 2 | 1 | `clamp(cpus, 2, 4)` | 1 |
| async runtime workers | 2 | 1 | `clamp(cpus, 2, 4)` | 1 |
| `http.max_body_bytes` | 8 MiB | 1 MiB | 1 MiB | 256 KiB |
| `http.max_connections` | 256 | 64 | 1024 | 32 |
| idle / read / write timeout | 60 s / 30 s / 30 s | 5 s each | 15 s each | 5 s / 10 s / 10 s |
| shutdown grace | 3 s | 1 s | 30 s | 5 s |
| db pool size | 2 | 1 | 4 | 1 |
| log level / format | debug / text | warn / text | info / json | info / json |
| access log | on | off | on | on |
| TLS mandatory | no | no | off-loopback only | always |
| default bind | `127.0.0.1:8080` | `127.0.0.1:0` | `127.0.0.1:8080` | `127.0.0.1:8080` |

`Profile::from_str` accepts `development|dev`, `test|testing`,
`production|prod`, `edge`; anything else is a configuration error that lists the
valid names. `Profile::ALL` and `Profile::description()` exist for `--help` and
diagnostics.

### Invariants that overrides cannot break

`PlatformConfig::validate()` runs *after* the file and the environment have been
applied, so these hold in every deployment:

1. `production` and `edge` refuse to serve plaintext HTTP on a non-loopback
   address (`profile 'production' refuses to serve plaintext HTTP on '0.0.0.0:8080'; enable tls or bind a loopback address`).
2. `edge` requires `tls.enabled` unconditionally.
3. `tls.enabled` requires `tls.cert` and `tls.key` to exist on disk.
4. At least one module must be enabled.
5. Workers 1..=512, pool size 1..=64, `max_body_bytes > 0`, `max_connections > 0`,
   bind in `host:port` form, log level in `debug|info|warn|error`.
6. `db.path` must be non-empty when the db module is enabled.

## Configuration layering

```text
profile defaults ──► JSON file ──► NEXA_* environment ──► command-line flags
```

Later layers win. Every applied environment override is recorded in
`config.sources.env_overrides`, so the startup log says exactly which values did
not come from the file.

```rust
let config = ConfigLoader::with_env(std::env::vars().filter(|(k, _)| k.starts_with("NEXA_")))
    .profile(Profile::Production)
    .file("config/production.json")?
    .build()?;                  // validate() runs here
```

### File schema (strict)

```json
{
  "profile": "production",
  "http": {
    "bind": "127.0.0.1:8080",
    "workers": 4,
    "max_body_bytes": 1048576,
    "max_connections": 1024,
    "idle_ms": 15000,
    "read_ms": 15000,
    "write_ms": 15000,
    "shutdown_ms": 30000,
    "access_log": true
  },
  "runtime": { "workers": 4 },
  "db": { "enabled": true, "path": "/var/lib/nexa/notes.db", "pool_size": 4, "wal": true },
  "log": { "level": "info", "format": "json" },
  "tls": { "enabled": false, "cert": null, "key": null },
  "modules": { "http": true, "db": true }
}
```

Unknown keys are errors at every level (`unknown configuration key
'http.worker'; allowed keys here: bind, workers, ...`). A credential-looking key
(`db.password`, `api.token`, `…secret…`) is rejected with a pointer to the
environment: **credentials are never read from the file**. The shipped examples
are `backend/nexa-server/config/development.json` and `production.json`, both
validated by `tests/api.rs`.

### Environment variables

`NEXA_PROFILE`, `NEXA_HTTP_BIND`, `NEXA_HTTP_WORKERS`,
`NEXA_HTTP_MAX_BODY_BYTES`, `NEXA_HTTP_ACCESS_LOG`, `NEXA_RUNTIME_WORKERS`,
`NEXA_DB_PATH`, `NEXA_DB_POOL_SIZE`, `NEXA_DB_ENABLED`, `NEXA_LOG_LEVEL`,
`NEXA_LOG_FORMAT`, `NEXA_TLS_ENABLED`, `NEXA_TLS_CERT`, `NEXA_TLS_KEY`.
Booleans accept `1/true/yes/on` and `0/false/no/off`; anything else is an error.

### Fingerprint

`PlatformConfig::fingerprint()` is FNV-1a over the canonical
`key=value` rendering (`canonical()`), 16 hex characters. Two deployments with
the same fingerprint are configured identically for every non-secret value; a
diff in the fingerprint plus the `canonical()` block is a complete deployment
diff. Secrets are not part of it by construction (the file cannot contain any).

## Modules are real

| Configuration | What happens |
| --- | --- |
| `modules.http = true, modules.db = true` | Pool opened (migrations applied), router built with `PlatformDeps::db = Some(pool)`, listener bound. |
| `modules.db = false` | No pool is opened and no file is created; `PlatformDeps::db = None`; `/readyz` has no database probe. |
| `modules.http = false` | Migrations run, no port is bound (`local_addr() == None`). This is what `nexa-server migrate` uses. |
| both false | Configuration error at validation time. |

Startup order is fixed: **async runtime → db (pool, `verify_not_ahead`,
migrations) → router → http**. A failure at any step closes what was already
opened and returns the original error; `tests/platform.rs` asserts that a failing
application aborts startup and that migrations are visible *before* the router is
built.

In-memory databases are forced to a one-slot pool: two `:memory:` connections
would be two disjoint databases, and silently serving reads from an empty one is
worse than a smaller pool.

## Health and readiness

`/healthz` and `/readyz` are owned by the platform, not by the application, so a
service cannot forget them or lie:

* `/healthz` → `{"status":"ok"}` as soon as the listener answers.
* `/readyz` → 200 with `{"status":"ready","modules":"db,http"}` only when the
  listener is alive **and** `SELECT 1` succeeds on a pooled connection; 503
  otherwise. The probe uses the real pool, so an exhausted or locked database
  shows up as not-ready instead of 500s in the request path.

## Lifecycle and shutdown

```rust
let platform = Platform::try_new(config, app)?.without_signal_handlers();
let handle = platform.start()?;              // PlatformHandle
handle.is_ready();
let report = handle.shutdown();              // PlatformReport
```

`PlatformReport` carries `profile`, `modules`, `requests`, `drained`,
`in_flight`, `uptime`, `shutdown_elapsed` and the pool counters;
`render()` produces the single line the sample service prints.

Signals: `nexa_platform::signals::install()` registers SIGTERM (15), SIGINT (2)
and SIGUSR1 (10). The handler only stores an atomic flag (async-signal-safe);
`PlatformHandle::shutdown_signal_received()` reports it, and
`send_signal(pid, signum)` exists for supervisors and tests. Verified with a real
`SIGTERM` against the sample binary: exit code 0, `drained=true`,
`platform_stopped` in the log.

## Packaging

`Plan::from_config(&config, binary)` derives a deployment plan from the
*effective* configuration:

* `nexa.service` — `ExecStart=<binary> serve [--config …]`, `User=nexa`,
  `WorkingDirectory=/var/lib/nexa`, `EnvironmentFile=/etc/nexa/nexa.env`,
  `Restart=on-failure`, `KillSignal=SIGTERM`, `TimeoutStopSec=30`,
  `NoNewPrivileges=true`, `PrivateTmp=true`, `ProtectSystem=strict`,
  `ProtectHome=true`, `ReadWritePaths=/var/lib/nexa`,
  `RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX`, `LimitNOFILE=65536`.
* `nexa.env` — sorted `KEY=value` lines, written with mode `0600`; no secret is
  ever inlined into the unit.
* `notes` — operator warnings the generator refuses to hide: no TLS configured,
  relative `db.path`, text logs in production.

`packaging::write(&plan)` writes both files and returns their paths;
`tests/platform.rs` and `tests/api.rs` assert the contents and the `0600` mode.

What packaging does **not** do: build containers, sign artifacts, manage a
registry, or vendor the SQLite/OpenSSL shared libraries. The unit assumes the
host provides them (`-l:libsqlite3.so.0`, `-l:libssl.so.3`).

## What a profile cannot do

* It cannot add TLS termination: `tls.*` only validates configuration today; the
  listener is plaintext HTTP and the plan says so (`no TLS configured: the
  listener on … must stay behind a TLS-terminating proxy`).
* It cannot change code paths at compile time — there are no Cargo features per
  profile. Profiles are runtime configuration with validated invariants.
* It cannot hot-reload: changing the file requires a restart.
