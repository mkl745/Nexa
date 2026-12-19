//! Android platform integration layer (Phase 09 9G).
//!
//! Pure-Rust, SDK-free representation of:
//! - [`lifecycle`]: Android Activity lifecycle ↔ Nexa component lifecycle and
//!   [`crate::nav::NavStack`] back handling.
//! - [`project`]: Android project generation (`AndroidManifest.xml`,
//!   `build.gradle.kts`, `settings.gradle.kts`), ABI configuration, and
//!   declared permission subset (no signing keys stored in repo).
//!
//! Actual Android compilation and APK/AAB packaging run in CI
//! (`.github/workflows/android-9g.yml`); see `reports/PHASE_09_9G_REPORT.md`.

pub mod lifecycle;
pub mod project;

pub use lifecycle::{
    ActivityEvent, AndroidLifecycleAction, map_activity_event,
};
pub use project::{
    AndroidAbi, AndroidPermission, AndroidProjectConfig,
    generate_android_manifest, generate_app_build_gradle,
    generate_settings_gradle,
};

#[cfg(test)]
mod tests;
