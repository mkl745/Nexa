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

/// Generates `settings.gradle.kts` with the repository wiring AGP needs
/// (Hygiene note: the 9G-verify extension adds `pluginManagement` /
/// `dependencyResolutionManagement` — without them a real `assembleDebug`
/// cannot resolve the Android Gradle plugin from google()).
#[must_use]
pub fn generate_settings_gradle(cfg: &AndroidProjectConfig) -> String {
    format!(
        "pluginManagement {{\n\
         \x20   repositories {{\n\
         \x20       google()\n\
         \x20       mavenCentral()\n\
         \x20       gradlePluginPortal()\n\
         \x20   }}\n\
         }}\n\
         dependencyResolutionManagement {{\n\
         \x20   repositories {{\n\
         \x20       google()\n\
         \x20       mavenCentral()\n\
         \x20   }}\n\
         }}\n\
         rootProject.name = \"{}\"\n\
         include(\":app\")\n",
        cfg.app_name
    )
}

/// Android Gradle Plugin version used by [`generate_root_build_gradle`].
pub const ANDROID_GRADLE_PLUGIN_VERSION: &str = "8.7.3";

/// Generates the root `build.gradle.kts` (plugin versions only; the app
/// module applies `com.android.application` without a version).
#[must_use]
pub fn generate_root_build_gradle() -> String {
    format!(
        "plugins {{\n\
         \x20   id(\"com.android.application\") version \"{ANDROID_GRADLE_PLUGIN_VERSION}\" apply false\n\
         }}\n"
    )
}

/// Generates `gradle.properties` (JVM headroom for AGP; no secrets).
#[must_use]
pub fn generate_gradle_properties() -> String {
    "org.gradle.jvmargs=-Xmx2048m -Dfile.encoding=UTF-8\norg.gradle.caching=true\n".to_string()
}

/// Asset names copied into `app/src/main/assets` by `gen_android_app`.
///
/// The basename order mirrors 9E's bundled `FontStack` order exactly; Android
/// also verifies each copied asset's SHA-256 against the face used by 9E.
pub const ANDROID_BUNDLED_FONT_ASSETS: [(&str, &str); 10] = [
    ("NotoSans-Regular.ttf", "fonts/nexa-sans-latin-400.ttf"),
    ("NotoSans-SemiBold.ttf", "fonts/nexa-sans-latin-600.ttf"),
    (
        "NotoNaskhArabic-Regular.ttf",
        "fonts/nexa-sans-arabic-400.ttf",
    ),
    (
        "NotoNaskhArabic-SemiBold.ttf",
        "fonts/nexa-sans-arabic-600.ttf",
    ),
    (
        "NotoSansHebrew-Regular.ttf",
        "fonts/nexa-sans-hebrew-400.ttf",
    ),
    (
        "NotoSansHebrew-SemiBold.ttf",
        "fonts/nexa-sans-hebrew-600.ttf",
    ),
    (
        "NotoSansDevanagari-Regular.ttf",
        "fonts/nexa-sans-devanagari-400.ttf",
    ),
    (
        "NotoSansDevanagari-SemiBold.ttf",
        "fonts/nexa-sans-devanagari-600.ttf",
    ),
    ("NotoSansThai-Regular.ttf", "fonts/nexa-sans-thai-400.ttf"),
    ("NotoSansThai-SemiBold.ttf", "fonts/nexa-sans-thai-600.ttf"),
];

const NEXA_ACTIVITY_TEMPLATE: &str = include_str!("templates/NexaActivity.java.template");
const NEXA_CANVAS_VIEW_TEMPLATE: &str = include_str!("templates/NexaCanvasView.java.template");
const NEXA_CANVAS_RENDERER_TEMPLATE: &str =
    include_str!("templates/NexaCanvasRenderer.java.template");
const API31_GLYPH_RENDERER_TEMPLATE: &str =
    include_str!("templates/Api31GlyphRenderer.java.template");

fn render_java_template(template: &str, cfg: &AndroidProjectConfig) -> String {
    template
        .replace("__PACKAGE__", &cfg.application_id)
        .replace("__LIB__", &cfg.native_lib_name)
}

/// Generates every Java source required by the renderer-backed verification app.
#[must_use]
pub fn generate_android_java_sources(cfg: &AndroidProjectConfig) -> Vec<(&'static str, String)> {
    vec![
        (
            "NexaActivity.java",
            render_java_template(NEXA_ACTIVITY_TEMPLATE, cfg),
        ),
        (
            "NexaCanvasView.java",
            render_java_template(NEXA_CANVAS_VIEW_TEMPLATE, cfg),
        ),
        (
            "NexaCanvasRenderer.java",
            render_java_template(NEXA_CANVAS_RENDERER_TEMPLATE, cfg),
        ),
        (
            "Api31GlyphRenderer.java",
            render_java_template(API31_GLYPH_RENDERER_TEMPLATE, cfg),
        ),
    ]
}

/// Generates the Android launcher Activity. It displays the real Canvas frame
/// and retains the verification/input log markers; it does not use a marker
/// `TextView` as the app's content.
#[must_use]
pub fn generate_activity_java(cfg: &AndroidProjectConfig) -> String {
    render_java_template(NEXA_ACTIVITY_TEMPLATE, cfg)
}
