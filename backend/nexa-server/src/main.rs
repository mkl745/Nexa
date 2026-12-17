//! Notes service: the Phase 8G sample application.
//!
//! Subcommands:
//!
//! * `serve` — start the platform (HTTP + SQLite) and block until a shutdown
//!   signal arrives.
//! * `migrate` — apply migrations and exit (no listener bound).
//! * `check-config` — validate the configuration and print the effective values.
//! * `pack` — write the systemd unit and environment file for this profile.
//!
//! Every command reads the same layered configuration (profile defaults → file →
//! `NEXA_*` environment), and command-line flags are applied last.

mod repository;
mod routes;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use nexa_http::{HttpClient, Router};
use nexa_platform::config::ConfigLoader;
use nexa_platform::packaging::Plan;
use nexa_platform::{Application, Platform, PlatformConfig, PlatformDeps, Profile};
use nexa_runtime_core::RuntimeError;

use repository::NotesRepository;

const SERVICE: &str = "nexa-notes";

#[derive(Debug, Default)]
struct Arguments {
    command: Command,
    config: Option<PathBuf>,
    profile: Option<Profile>,
    bind: Option<String>,
    db: Option<String>,
    log_format: Option<String>,
    output: Option<PathBuf>,
    binary: Option<PathBuf>,
}

#[derive(Debug, Default, PartialEq, Eq)]
enum Command {
    #[default]
    Serve,
    Migrate,
    CheckConfig,
    Pack,
    Help,
    Version,
}

fn main() -> ExitCode {
    let args = match parse_arguments(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("error: {message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };

    match args.command {
        Command::Help => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Command::Version => {
            println!(
                "{SERVICE} {} (nexa-http {}, nexa-platform {})",
                env!("CARGO_PKG_VERSION"),
                nexa_http::VERSION,
                nexa_platform::VERSION
            );
            ExitCode::SUCCESS
        }
        Command::CheckConfig => match prepare(&args) {
            Ok(config) => {
                let platform = match Platform::try_new(config.clone(), NotesService) {
                    Ok(platform) => platform,
                    Err(error) => {
                        eprintln!("error: {error}");
                        return ExitCode::FAILURE;
                    }
                };
                let description = platform.describe();
                println!("service: {}", description.service);
                println!("profile: {}", description.profile);
                println!("modules: {}", description.modules.join(", "));
                println!("fingerprint: {}", description.fingerprint);
                for source in &description.sources {
                    println!("source: {source}");
                }
                println!();
                print!("{}", description.canonical);
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("error: {error}");
                ExitCode::FAILURE
            }
        },
        Command::Migrate => match prepare(&args) {
            Ok(mut config) => {
                config.modules.http = false;
                run(config, true)
            }
            Err(error) => {
                eprintln!("error: {error}");
                ExitCode::FAILURE
            }
        },
        Command::Pack => match prepare(&args) {
            Ok(config) => {
                let mut plan = Plan::from_config(
                    &config,
                    args.binary
                        .clone()
                        .unwrap_or_else(|| PathBuf::from("nexa-server")),
                );
                if let Some(output) = &args.output {
                    plan.output_dir = output.clone();
                }
                plan.config = args.config.clone();
                for note in &plan.notes {
                    eprintln!("note: {note}");
                }
                let artifacts = nexa_platform::packaging::write(&plan);
                let _ = artifacts;
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("error: {error}");
                ExitCode::FAILURE
            }
        },
        Command::Serve => match prepare(&args) {
            Ok(config) => run(config, false),
            Err(error) => {
                eprintln!("error: {error}");
                ExitCode::FAILURE
            }
        },
    }
}

const USAGE: &str = "\
nexa-server — Nexa notes service

USAGE:
    nexa-server [COMMAND] [OPTIONS]

COMMANDS:
    serve           Start HTTP + SQLite (default)
    migrate         Apply migrations and exit (no listener)
    check-config    Validate configuration and print the effective values
    pack            Write the systemd unit and env file for this profile
    help            Show this help
    version         Show versions

OPTIONS:
    --config <PATH>      JSON configuration file
    --profile <NAME>     development | test | production | edge
    --bind <ADDR>        HTTP bind address (host:port)
    --db <PATH>          SQLite file (or :memory:)
    --log-format <FMT>   json | text
    --out <DIR>          Output directory for `pack`
    --binary <PATH>      Binary path recorded in the unit file

ENVIRONMENT:
    NEXA_PROFILE, NEXA_HTTP_BIND, NEXA_HTTP_WORKERS, NEXA_HTTP_MAX_BODY_BYTES,
    NEXA_RUNTIME_WORKERS, NEXA_DB_PATH, NEXA_DB_POOL_SIZE, NEXA_LOG_LEVEL,
    NEXA_LOG_FORMAT, NEXA_TLS_ENABLED, NEXA_TLS_CERT, NEXA_TLS_KEY
";

fn parse_arguments(arguments: impl Iterator<Item = String>) -> Result<Arguments, String> {
    // Accept both `--flag value` and `--flag=value` by normalising first.
    let mut tokens: Vec<String> = Vec::new();
    for argument in arguments {
        if let Some((flag, value)) = argument.split_once('=')
            && flag.starts_with("--")
        {
            tokens.push(flag.to_string());
            tokens.push(value.to_string());
            continue;
        }
        tokens.push(argument);
    }

    let mut parsed = Arguments::default();
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index].clone();
        index += 1;
        let value = |flag: &str, index: &mut usize| -> Result<String, String> {
            let value = tokens
                .get(*index)
                .ok_or_else(|| format!("{flag} requires a value"))?
                .clone();
            *index += 1;
            Ok(value)
        };
        match token.as_str() {
            "serve" => parsed.command = Command::Serve,
            "migrate" => parsed.command = Command::Migrate,
            "check-config" => parsed.command = Command::CheckConfig,
            "pack" => parsed.command = Command::Pack,
            "help" | "--help" | "-h" => parsed.command = Command::Help,
            "version" | "--version" | "-V" => parsed.command = Command::Version,
            "--config" => parsed.config = Some(value("--config", &mut index)?.into()),
            "--profile" => {
                let raw = value("--profile", &mut index)?;
                parsed.profile = Some(raw.parse::<Profile>().map_err(|error| error.to_string())?);
            }
            "--bind" => parsed.bind = Some(value("--bind", &mut index)?),
            "--db" => parsed.db = Some(value("--db", &mut index)?),
            "--log-format" => parsed.log_format = Some(value("--log-format", &mut index)?),
            "--out" => parsed.output = Some(value("--out", &mut index)?.into()),
            "--binary" => parsed.binary = Some(value("--binary", &mut index)?.into()),
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    Ok(parsed)
}

fn prepare(args: &Arguments) -> Result<PlatformConfig, RuntimeError> {
    let env: Vec<(String, String)> = std::env::vars()
        .filter(|(key, _)| key.starts_with("NEXA_"))
        .collect();
    let mut loader = ConfigLoader::with_env(env);
    if let Some(profile) = args.profile {
        loader = loader.profile(profile);
    }
    if let Some(path) = &args.config {
        loader = loader.file(path)?;
    }
    let mut config = loader.build()?;
    // Command-line flags win over everything.
    if let Some(bind) = &args.bind {
        config.http.bind = bind.clone();
    }
    if let Some(db) = &args.db {
        config.db.path = db.clone();
    }
    if let Some(format) = &args.log_format {
        config.log.format = nexa_platform::LogFormat::parse(format)?;
    }
    if args.command == Command::Migrate {
        config.modules.http = false;
    }
    config.validate()?;
    Ok(config)
}

/// The platform application: builds the repository and router from the pool.
#[derive(Debug, Default)]
struct NotesService;

impl Application for NotesService {
    fn name(&self) -> &str {
        SERVICE
    }

    fn migrations(&self) -> Vec<nexa_db::Migration> {
        repository::migrations()
    }

    fn router(&self, deps: &PlatformDeps) -> Result<Router, RuntimeError> {
        let Some(pool) = deps.db.clone() else {
            return Err(RuntimeError::new(
                nexa_runtime_core::ErrorKind::ModuleInit,
                "the notes service requires the db module (set modules.db = true)",
            ));
        };
        let app = routes::NotesApp::new(NotesRepository::new(pool), SERVICE);
        Ok(app.router())
    }
}

fn run(config: PlatformConfig, migrate_only: bool) -> ExitCode {
    let handle = match Platform::try_new(config.clone(), NotesService) {
        Ok(platform) => match platform.start() {
            Ok(handle) => handle,
            Err(error) => {
                eprintln!("error: startup failed: {error}");
                return ExitCode::FAILURE;
            }
        },
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };

    if let Some(addr) = handle.local_addr() {
        // Machine-readable line: the integration tests and probes read this.
        println!("listening {} (profile {})", addr, config.profile);
        if let Some(base) = handle.local_addr() {
            println!("base_url http://{base}");
        }
    }
    if migrate_only {
        let report = handle.shutdown();
        println!("migrations applied; {}", report.render());
        return ExitCode::SUCCESS;
    }

    // Health probe from inside the process: proves the listener answers before
    // the service is declared up (and gives supervisors a self-check).
    if let Some(addr) = handle.local_addr() {
        let client = HttpClient::new(Duration::from_secs(2));
        match client.get(addr, "/healthz") {
            Ok(response) if response.status == nexa_http::Status::OK => {
                println!("self_check ok");
            }
            Ok(response) => eprintln!("warning: self check returned {}", response.status.as_u16()),
            Err(error) => eprintln!("warning: self check failed: {error}"),
        }
    }

    // Cooperate with supervisors: SIGTERM/SIGINT (and SIGUSR1) drain and exit.
    while !handle.shutdown_signal_received() {
        std::thread::sleep(Duration::from_millis(25));
    }
    let report = handle.shutdown();
    println!("stopped {}", report.render());
    if report.drained {
        ExitCode::SUCCESS
    } else {
        eprintln!(
            "warning: {} request(s) did not finish in time",
            report.in_flight
        );
        ExitCode::SUCCESS
    }
}
