//! Packaging: what a deployment needs, derived from the effective configuration.
//!
//! The plan is data, and the writer produces real files that can be inspected:
//! a systemd unit and an environment file. Nothing here imagines a container
//! registry or an artifact store that this environment cannot verify.

use std::path::{Path, PathBuf};

use nexa_runtime_core::{ErrorKind, RuntimeError};

use crate::config::PlatformConfig;

/// Deployment artifacts for one profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Absolute path of the server binary.
    pub binary: PathBuf,
    /// Configuration file the service reads.
    pub config: Option<PathBuf>,
    /// Working directory (also where a relative `db.path` resolves).
    pub working_directory: PathBuf,
    /// Directory holding the unit and environment files.
    pub output_dir: PathBuf,
    /// Unix user the service runs as.
    pub user: String,
    /// Profile name recorded in the unit.
    pub profile: String,
    /// Variables written to the environment file, sorted by name.
    pub environment: Vec<(String, String)>,
    /// Warnings the operator must see (e.g. plaintext loopback only).
    pub notes: Vec<String>,
}

impl Plan {
    /// Derives a plan from the effective configuration.
    pub fn from_config(config: &PlatformConfig, binary: impl Into<PathBuf>) -> Plan {
        let binary = binary.into();
        let working_directory = PathBuf::from("/var/lib/nexa");
        let mut environment = vec![
            ("NEXA_PROFILE".to_string(), config.profile.to_string()),
            ("NEXA_HTTP_BIND".to_string(), config.http.bind.clone()),
            (
                "NEXA_HTTP_WORKERS".to_string(),
                config.http.workers.to_string(),
            ),
            (
                "NEXA_HTTP_MAX_BODY_BYTES".to_string(),
                config.http.max_body_bytes.to_string(),
            ),
            (
                "NEXA_RUNTIME_WORKERS".to_string(),
                config.runtime.workers.to_string(),
            ),
            (
                "NEXA_DB_POOL_SIZE".to_string(),
                config.db.pool_size.to_string(),
            ),
            ("NEXA_LOG_LEVEL".to_string(), config.log.level.clone()),
            (
                "NEXA_LOG_FORMAT".to_string(),
                config.log.format.as_str().to_string(),
            ),
            (
                "NEXA_TLS_ENABLED".to_string(),
                config.tls.enabled.to_string(),
            ),
            ("NEXA_DB_PATH".to_string(), config.db.path.clone()),
        ];
        environment.sort_by(|a, b| a.0.cmp(&b.0));

        let mut notes = Vec::new();
        if !config.tls.enabled {
            notes.push(format!(
                "no TLS configured: the listener on {} must stay behind a TLS-terminating proxy",
                config.http.bind
            ));
        }
        if config.db.path != ":memory:" && !config.db.path.starts_with('/') {
            notes.push(format!(
                "db.path `{}` is relative and resolves against the working directory",
                config.db.path
            ));
        }
        if config.log.format == crate::profile::LogFormat::Text {
            notes.push("log.format is text; production log shipping expects json".to_string());
        }

        Plan {
            binary,
            config: None,
            working_directory,
            output_dir: PathBuf::from("/etc/nexa"),
            user: "nexa".to_string(),
            profile: config.profile.to_string(),
            environment,
            notes,
        }
    }

    /// Renders the systemd unit. Secrets are never inlined here: they belong in
    /// the environment file, which is `0600` on the target host (this writer
    /// documents the requirement and writes the file itself with `0600`).
    pub fn systemd_unit(&self) -> String {
        let exec = match &self.config {
            Some(path) => format!(
                "{} serve --config {}",
                self.binary.display(),
                path.display()
            ),
            None => format!("{} serve", self.binary.display()),
        };
        let mut unit = String::new();
        unit.push_str("[Unit]\n");
        unit.push_str("Description=Nexa application server\n");
        unit.push_str("Documentation=file:///usr/share/doc/nexa\n");
        unit.push_str("After=network-online.target\n");
        unit.push_str("Wants=network-online.target\n");
        unit.push_str("StartLimitIntervalSec=60\n");
        unit.push_str("StartLimitBurst=5\n\n");
        unit.push_str("[Service]\n");
        unit.push_str("Type=simple\n");
        unit.push_str(&format!("User={}\n", self.user));
        unit.push_str(&format!(
            "WorkingDirectory={}\n",
            self.working_directory.display()
        ));
        unit.push_str(&format!("ExecStart={exec}\n"));
        unit.push_str("Restart=on-failure\n");
        unit.push_str("RestartSec=2\n");
        unit.push_str(&format!(
            "EnvironmentFile={}\n",
            self.output_dir.join("nexa.env").display()
        ));
        unit.push_str(&format!("Environment=NEXA_PROFILE={}\n", self.profile));
        // SIGTERM is handled by the server (cooperative drain, bounded by
        // `http.shutdown_ms`); SIGKILL after the budget is a hard stop.
        unit.push_str(&format!("TimeoutStopSec={}\n", stop_seconds(self)));
        unit.push_str("KillSignal=SIGTERM\n");
        unit.push_str("LimitNOFILE=65536\n");
        unit.push_str("NoNewPrivileges=true\n");
        unit.push_str("PrivateTmp=true\n");
        unit.push_str("ProtectSystem=strict\n");
        unit.push_str(&format!(
            "ReadWritePaths={}\n",
            self.working_directory.display()
        ));
        unit.push_str("ProtectHome=true\n");
        unit.push_str("RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX\n\n");
        unit.push_str("[Install]\n");
        unit.push_str("WantedBy=multi-user.target\n");
        unit
    }

    /// Renders the environment file (`KEY=value`, no secrets in this plan).
    pub fn environment_file(&self) -> String {
        let mut file = String::from(
            "# Generated by nexa-platform. Mode 0600: credentials belong here, never in the unit.\n",
        );
        for (key, value) in &self.environment {
            file.push_str(&format!("{key}={value}\n"));
        }
        file
    }
}

fn stop_seconds(plan: &Plan) -> u64 {
    // The unit gives the process a little more than the configured drain budget;
    // the budget itself is not in the plan, so a conservative default is used.
    let _ = plan;
    30
}

/// Files written by [`write`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artifacts {
    /// `nexa.service`.
    pub unit: PathBuf,
    /// `nexa.env`.
    pub environment: PathBuf,
}

/// Writes the unit and environment files into `plan.output_dir`.
pub fn write(plan: &Plan) -> Result<Artifacts, RuntimeError> {
    std::fs::create_dir_all(&plan.output_dir).map_err(|error| {
        RuntimeError::new(
            ErrorKind::Io,
            format!("create {}: {error}", plan.output_dir.display()),
        )
    })?;
    let unit = plan.output_dir.join("nexa.service");
    let environment = plan.output_dir.join("nexa.env");
    write_file(&unit, &plan.systemd_unit(), false)?;
    write_file(&environment, &plan.environment_file(), true)?;
    Ok(Artifacts { unit, environment })
}

fn write_file(path: &Path, contents: &str, private: bool) -> Result<(), RuntimeError> {
    std::fs::write(path, contents).map_err(|error| {
        RuntimeError::new(ErrorKind::Io, format!("write {}: {error}", path.display()))
    })?;
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(path, mode).map_err(|error| {
            RuntimeError::new(ErrorKind::Io, format!("chmod {}: {error}", path.display()))
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConfigLoader;

    fn config() -> PlatformConfig {
        ConfigLoader::from_json(
            r#"{"profile":"test","http":{"bind":"127.0.0.1:0","workers":2},"db":{"path":":memory:"}}"#,
        )
        .build()
        .expect("config")
    }

    #[test]
    fn the_unit_pins_the_binary_profile_and_stop_behaviour() {
        let plan = Plan::from_config(&config(), "/usr/local/bin/nexa-server");
        let unit = plan.systemd_unit();
        assert!(unit.contains("ExecStart=/usr/local/bin/nexa-server serve"));
        assert!(unit.contains("Environment=NEXA_PROFILE=test"));
        assert!(unit.contains("KillSignal=SIGTERM"));
        assert!(unit.contains("TimeoutStopSec=30"));
        assert!(unit.contains("NoNewPrivileges=true"));
        assert!(unit.contains("ProtectSystem=strict"));
        assert!(unit.contains("WantedBy=multi-user.target"));
        assert!(!unit.contains("Password"), "no secrets in the unit");
    }

    #[test]
    fn the_environment_file_is_sorted_and_secret_free() {
        let plan = Plan::from_config(&config(), "/bin/nexa-server");
        let env = plan.environment_file();
        let keys: Vec<&str> = env
            .lines()
            .filter(|line| !line.starts_with('#') && !line.is_empty())
            .map(|line| line.split('=').next().unwrap_or(""))
            .collect();
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        assert_eq!(keys, sorted, "keys must be stable for diffs");
        assert!(env.contains("NEXA_PROFILE=test"));
        assert!(env.contains("NEXA_HTTP_WORKERS=2"));
        for key in &keys {
            let lower = key.to_ascii_lowercase();
            for forbidden in ["password", "secret", "token", "private_key"] {
                assert!(!lower.contains(forbidden), "{key} looks like a credential");
            }
        }
    }

    #[test]
    fn notes_warn_about_plaintext_and_relative_paths() {
        let plan = Plan::from_config(&config(), "/bin/nexa-server");
        assert!(plan.notes.iter().any(|note| note.contains("no TLS")));
        let relative = ConfigLoader::from_json(r#"{"profile":"test","db":{"path":"data/app.db"}}"#)
            .build()
            .unwrap();
        let plan = Plan::from_config(&relative, "/bin/nexa-server");
        assert!(plan.notes.iter().any(|note| note.contains("relative")));
    }

    #[test]
    fn writing_produces_readable_files_and_a_private_env() {
        let dir = std::env::temp_dir().join(format!("nexa-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut plan = Plan::from_config(&config(), "/bin/nexa-server");
        plan.output_dir = dir.clone();
        plan.config = Some(PathBuf::from("/etc/nexa/nexa.json"));
        let artifacts = write(&plan).expect("write");
        assert!(artifacts.unit.exists());
        assert!(artifacts.environment.exists());
        let unit = std::fs::read_to_string(&artifacts.unit).unwrap();
        assert!(unit.contains("--config /etc/nexa/nexa.json"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&artifacts.environment)
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "environment file must be private");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
