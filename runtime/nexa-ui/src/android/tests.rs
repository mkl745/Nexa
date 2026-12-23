use crate::android::lifecycle::{ActivityEvent, AndroidLifecycleAction, map_activity_event};
use crate::android::project::{
    ANDROID_BUNDLED_FONT_ASSETS, ANDROID_GRADLE_PLUGIN_VERSION, AndroidAbi, AndroidPermission,
    AndroidProjectConfig, generate_activity_java, generate_android_java_sources,
    generate_android_manifest, generate_app_build_gradle, generate_gradle_properties,
    generate_root_build_gradle, generate_settings_gradle,
};

#[test]
fn activity_lifecycle_maps_to_nexa_actions() {
    assert_eq!(
        map_activity_event(ActivityEvent::Create),
        AndroidLifecycleAction::MountRoot
    );
    assert_eq!(
        map_activity_event(ActivityEvent::Start),
        AndroidLifecycleAction::SurfaceStart
    );
    assert_eq!(
        map_activity_event(ActivityEvent::Resume),
        AndroidLifecycleAction::ResumeFrames
    );
    assert_eq!(
        map_activity_event(ActivityEvent::Pause),
        AndroidLifecycleAction::PauseFrames
    );
    assert_eq!(
        map_activity_event(ActivityEvent::Stop),
        AndroidLifecycleAction::SuspendPresentation
    );
    assert_eq!(
        map_activity_event(ActivityEvent::Destroy),
        AndroidLifecycleAction::ShutdownTree
    );
    assert_eq!(
        map_activity_event(ActivityEvent::BackPressed),
        AndroidLifecycleAction::NavigateBack
    );
}

#[test]
fn project_generation_emits_manifest_gradle_and_abis() {
    let cfg = AndroidProjectConfig {
        application_id: "dev.nexa.sample".into(),
        app_name: "SampleApp".into(),
        compile_sdk: 35,
        min_sdk: 26,
        native_lib_name: "nexa_ui_android".into(),
        abis: vec![AndroidAbi::Arm64V8a, AndroidAbi::X86_64],
        permissions: vec![
            AndroidPermission::Internet,
            AndroidPermission::AccessNetworkState,
        ],
    };

    let manifest = generate_android_manifest(&cfg);
    assert!(manifest.contains("android.permission.INTERNET"));
    assert!(manifest.contains("android.permission.ACCESS_NETWORK_STATE"));
    assert!(manifest.contains("android:supportsRtl=\"true\""));
    assert!(manifest.contains("android:name=\".NexaActivity\""));

    let gradle = generate_app_build_gradle(&cfg);
    assert!(gradle.contains("compileSdk = 35"));
    assert!(gradle.contains("minSdk = 26"));
    assert!(gradle.contains("\"arm64-v8a\", \"x86_64\""));
    assert!(gradle.contains("NEXA_KEYSTORE_PATH"));
    assert!(!gradle.contains("storePassword = \""));

    let settings = generate_settings_gradle(&cfg);
    assert!(settings.contains("rootProject.name = \"SampleApp\""));
}

#[test]
fn abi_rust_targets_match_ndk_triples() {
    assert_eq!(AndroidAbi::Arm64V8a.rust_target(), "aarch64-linux-android");
    assert_eq!(AndroidAbi::X86_64.rust_target(), "x86_64-linux-android");
}

#[test]
fn project_generation_emits_build_files_and_activity() {
    let cfg = AndroidProjectConfig::default();

    let settings = generate_settings_gradle(&cfg);
    assert!(settings.contains("pluginManagement {"));
    assert!(settings.contains("google()"));
    assert!(settings.contains("dependencyResolutionManagement {"));
    assert!(settings.contains("rootProject.name = \"NexaApp\""));
    assert!(settings.contains("include(\":app\")"));

    let root = generate_root_build_gradle();
    assert!(root.contains("com.android.application"));
    assert!(root.contains(ANDROID_GRADLE_PLUGIN_VERSION));
    assert!(root.contains("apply false"));

    let props = generate_gradle_properties();
    assert!(props.contains("org.gradle.jvmargs="));
    assert!(!props.contains("storePassword"));

    let activity = generate_activity_java(&cfg);
    assert!(activity.contains("package dev.nexa.app;"));
    assert!(activity.contains("public final class NexaActivity extends Activity"));
    assert!(activity.contains("System.loadLibrary(\"nexa_ui_android\");"));
    assert!(activity.contains("static native String verifyNative();"));
    assert!(activity.contains("static native String renderNative(int densityDpi);"));
    assert!(activity.contains("NexaCanvasView"));
    assert!(activity.contains("Log.i(\"NexaVerify\", summary);"));
    assert!(!activity.contains("import android.widget.TextView;"));
    assert!(!activity.contains("new TextView"));
    assert!(!activity.contains("view.setText("));
    assert!(!activity.contains("NEXA_KEYSTORE"));

    let sources = generate_android_java_sources(&cfg);
    assert_eq!(sources.len(), 4);
    let source = |name: &str| {
        sources
            .iter()
            .find(|(file, _)| *file == name)
            .map(|(_, source)| source.as_str())
            .expect("generated Android Java source")
    };
    let renderer = source("NexaCanvasRenderer.java");
    assert!(renderer.contains("canvas.drawRect"));
    assert!(renderer.contains("Build.VERSION.SDK_INT >= 31"));
    assert!(renderer.contains("NEXA_PIXEL_INCOMPLETE"));
    assert!(renderer.contains("software Bitmap pixels"));
    assert!(!renderer.contains("drawText("));
    let glyph = source("Api31GlyphRenderer.java");
    assert!(glyph.contains("canvas.drawGlyphs"));
    assert!(glyph.contains("MessageDigest.getInstance(\"SHA-256\")"));
    assert_eq!(ANDROID_BUNDLED_FONT_ASSETS.len(), 10);
    for (_, asset) in ANDROID_BUNDLED_FONT_ASSETS {
        assert!(glyph.contains(asset), "API 31 face catalog lacks {asset}");
    }
    assert!(
        ANDROID_BUNDLED_FONT_ASSETS
            .iter()
            .all(|(_, asset)| asset.starts_with("fonts/nexa-"))
    );
}
