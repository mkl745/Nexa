//! Android project scaffold generator (Phase 09 9G).
//!
//! Generates manifest and Gradle Kotlin DSL files for a Nexa UI Android app
//! with ABI configuration and declared permissions. Signing keys are never
//! stored in the repository; release signing reads from environment variables
//! / CI secrets only.

use std::fmt::Write as _;

/// Supported Android native ABIs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AndroidAbi {
    /// 64-bit ARM (primary Tier 2 device target).
    Arm64V8a,
    /// 64-bit x86 (emulator CI target).
    X86_64,
}

impl AndroidAbi {
    /// Gradle / NDK ABI filter string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Arm64V8a => "arm64-v8a",
            Self::X86_64 => "x86_64",
        }
    }

    /// Rust target triple for this ABI.
    #[must_use]
    pub const fn rust_target(self) -> &'static str {
        match self {
            Self::Arm64V8a => "aarch64-linux-android",
            Self::X86_64 => "x86_64-linux-android",
        }
    }
}

/// Initial declared Android permission subset (Phase 09 9G).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AndroidPermission {
    /// `android.permission.INTERNET`
    Internet,
    /// `android.permission.ACCESS_NETWORK_STATE`
    AccessNetworkState,
}

impl AndroidPermission {
    /// Android manifest permission string.
    #[must_use]
    pub const fn as_manifest_name(self) -> &'static str {
        match self {
            Self::Internet => "android.permission.INTERNET",
            Self::AccessNetworkState => "android.permission.ACCESS_NETWORK_STATE",
        }
    }
}

/// Configuration for generating an Android project wrapping a Nexa UI app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AndroidProjectConfig {
    /// Reverse-DNS application ID (e.g. `"com.example.nexaapp"`).
    pub application_id: String,
    /// Display name.
    pub app_name: String,
    /// `compileSdk` / `targetSdk` version (API 35+).
    pub compile_sdk: u32,
    /// `minSdk` version (default 26).
    pub min_sdk: u32,
    /// Native library name (loaded via `System.loadLibrary`).
    pub native_lib_name: String,
    /// Target ABIs.
    pub abis: Vec<AndroidAbi>,
    /// Declared permissions.
    pub permissions: Vec<AndroidPermission>,
}

impl Default for AndroidProjectConfig {
    fn default() -> Self {
        Self {
            application_id: "dev.nexa.app".to_string(),
            app_name: "NexaApp".to_string(),
            compile_sdk: 35,
            min_sdk: 26,
            native_lib_name: "nexa_ui_android".to_string(),
            abis: vec![AndroidAbi::Arm64V8a, AndroidAbi::X86_64],
            permissions: vec![AndroidPermission::Internet],
        }
    }
}

/// Generates `AndroidManifest.xml`.
#[must_use]
pub fn generate_android_manifest(cfg: &AndroidProjectConfig) -> String {
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    out.push_str("<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\n");
    for perm in &cfg.permissions {
        let _ = writeln!(
            out,
            "    <uses-permission android:name=\"{}\" />",
            perm.as_manifest_name()
        );
    }
    let _ = writeln!(
        out,
        "    <application\n        android:label=\"{}\"\n        android:supportsRtl=\"true\">",
        cfg.app_name
    );
    out.push_str(
        "        <activity\n\
         \x20           android:name=\".NexaActivity\"\n\
         \x20           android:exported=\"true\">\n\
         \x20           <intent-filter>\n\
         \x20               <action android:name=\"android.intent.action.MAIN\" />\n\
         \x20               <category android:name=\"android.intent.category.LAUNCHER\" />\n\
         \x20           </intent-filter>\n\
         \x20       </activity>\n\
         \x20   </application>\n\
         </manifest>\n",
    );
    out
}

/// Generates `app/build.gradle.kts` (signing reads CI env vars only — no keys in repo).
#[must_use]
pub fn generate_app_build_gradle(cfg: &AndroidProjectConfig) -> String {
    let abi_list = cfg
        .abis
        .iter()
        .map(|a| format!("\"{}\"", a.as_str()))
        .collect::<Vec<_>>()
        .join(", ");

    format!(
        "plugins {{\n\
         \x20   id(\"com.android.application\")\n\
         }}\n\n\
         android {{\n\
         \x20   namespace = \"{}\"\n\
         \x20   compileSdk = {}\n\n\
         \x20   defaultConfig {{\n\
         \x20       applicationId = \"{}\"\n\
         \x20       minSdk = {}\n\
         \x20       targetSdk = {}\n\
         \x20       versionCode = 1\n\
         \x20       versionName = \"0.1.0\"\n\
         \x20       ndk {{\n\
         \x20           abiFilters += listOf({})\n\
         \x20       }}\n\
         \x20   }}\n\n\
         \x20   signingConfigs {{\n\
         \x20       create(\"release\") {{\n\
         \x20           // Signing keys MUST come from CI secrets, never the repository.\n\
         \x20           storeFile = System.getenv(\"NEXA_KEYSTORE_PATH\")?.let {{ file(it) }}\n\
         \x20           storePassword = System.getenv(\"NEXA_KEYSTORE_PASSWORD\")\n\
         \x20           keyAlias = System.getenv(\"NEXA_KEY_ALIAS\")\n\
         \x20           keyPassword = System.getenv(\"NEXA_KEY_PASSWORD\")\n\
         \x20       }}\n\
         \x20   }}\n\
         }}\n",
        cfg.application_id,
        cfg.compile_sdk,
        cfg.application_id,
        cfg.min_sdk,
        cfg.compile_sdk,
        abi_list,
    )
}

/// Generates `settings.gradle.kts`.
#[must_use]
pub fn generate_settings_gradle(cfg: &AndroidProjectConfig) -> String {
    format!(
        "rootProject.name = \"{}\"\ninclude(\":app\")\n",
        cfg.app_name
    )
}
