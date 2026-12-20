//! Materializes the Nexa UI Android verify-app project from the 9G generators
//! (Phase 09 9G-verify).
//!
//! Usage:
//! ```sh
//! cargo run -p nexa-ui --example gen_android_app -- <output-dir>
//! ```
//!
//! Writes `settings.gradle.kts`, root `build.gradle.kts`, `gradle.properties`,
//! `app/build.gradle.kts`, `app/src/main/AndroidManifest.xml`, and
//! `app/src/main/java/<package>/NexaActivity.java`. The native library
//! (`libnexa_ui_android.so`) is built separately by the CI workflow from the
//! `nexa-ui-android` crate + `jni/jni_bridge.c` and dropped into
//! `app/src/main/jniLibs/<abi>/` before `gradle :app:assembleDebug`.

use std::fs;
use std::path::Path;

use nexa_ui::android::project::{
    AndroidProjectConfig, generate_activity_java, generate_android_manifest,
    generate_app_build_gradle, generate_gradle_properties, generate_root_build_gradle,
    generate_settings_gradle,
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
    write(
        &out.join(format!("app/src/main/java/{pkg_path}/NexaActivity.java")),
        &generate_activity_java(&cfg),
    );
}
