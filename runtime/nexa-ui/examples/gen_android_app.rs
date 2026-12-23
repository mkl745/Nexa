//! Materializes the Nexa UI Android verify-app project from the 9G generators
//! (Phase 09 9G-verify).
//!
//! Usage:
//! ```sh
//! cargo run -p nexa-ui --example gen_android_app -- <output-dir>
//! ```
//!
//! Writes the Gradle/manifest files, all generated Java sources under
//! `app/src/main/java/<package>/`, and exact copies of the 9E bundled font faces
//! under `app/src/main/assets/fonts/`. The native library
//! (`libnexa_ui_android.so`) is built separately by the CI workflow from the
//! `nexa-ui-android` crate + `jni/jni_bridge.c` and dropped into
//! `app/src/main/jniLibs/<abi>/` before `gradle :app:assembleDebug`.

use std::fs;
use std::path::Path;

use nexa_ui::android::project::{
    ANDROID_BUNDLED_FONT_ASSETS, AndroidProjectConfig, generate_android_java_sources,
    generate_android_manifest, generate_app_build_gradle, generate_gradle_properties,
    generate_root_build_gradle, generate_settings_gradle,
};

fn write(path: &Path, contents: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent dirs");
    }
    fs::write(path, contents).expect("write file");
    println!("wrote {}", path.display());
}

fn main() {
    let out = std::env::args()
        .nth(1)
        .expect("usage: gen_android_app <output-dir>");
    let out = Path::new(&out);
    let cfg = AndroidProjectConfig::default();

    write(
        &out.join("settings.gradle.kts"),
        &generate_settings_gradle(&cfg),
    );
    write(&out.join("build.gradle.kts"), &generate_root_build_gradle());
    write(
        &out.join("gradle.properties"),
        &generate_gradle_properties(),
    );
    write(
        &out.join("app/build.gradle.kts"),
        &generate_app_build_gradle(&cfg),
    );
    write(
        &out.join("app/src/main/AndroidManifest.xml"),
        &generate_android_manifest(&cfg),
    );

    let pkg_path = cfg.application_id.replace('.', "/");
    for (file_name, source) in generate_android_java_sources(&cfg) {
        write(
            &out.join(format!("app/src/main/java/{pkg_path}/{file_name}")),
            &source,
        );
    }

    // These are the same committed font files embedded by 9E's FontStack;
    // the Android API 31 glyph sink verifies each SHA-256 before creating Font.
    let font_source_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/fonts/noto");
    for (source_name, asset_name) in ANDROID_BUNDLED_FONT_ASSETS {
        let source = font_source_dir.join(source_name);
        let target = out.join("app/src/main/assets").join(asset_name);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).expect("create font asset directory");
        }
        fs::copy(&source, &target).unwrap_or_else(|error| {
            panic!(
                "copy bundled font {} to {}: {error}",
                source.display(),
                target.display()
            )
        });
        println!("copied {} -> {}", source.display(), target.display());
    }
}
