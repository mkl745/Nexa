use crate::android::lifecycle::{ActivityEvent, AndroidLifecycleAction, map_activity_event};
use crate::android::project::{
    AndroidAbi, AndroidPermission, AndroidProjectConfig, generate_android_manifest,
    generate_app_build_gradle, generate_settings_gradle,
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
