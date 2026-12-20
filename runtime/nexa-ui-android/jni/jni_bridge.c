/* JNI glue for the Nexa UI Android verify app (Phase 09 9G-verify).
 *
 * Compiled against the NDK's real jni.h (never a hand-rolled binding) and
 * linked with libnexa_ui_android.a (crate `nexa-ui-android`) into
 * libnexa_ui_android.so, packaged into the APK's jniLibs.
 *
 * The Rust side is safe-only (workspace unsafe_code=forbid); all raw JNI
 * access lives here. The verify string is a process-life leak by design.
 */
#include <jni.h>

/* C ABI entry from the nexa-ui-android staticlib (safe Rust). */
const char *nexa_ui_verify_run(void);

JNIEXPORT jstring JNICALL
Java_dev_nexa_app_NexaActivity_verifyNative(JNIEnv *env, jclass clazz) {
    (void)clazz;
    return (*env)->NewStringUTF(env, nexa_ui_verify_run());
}

JNIEXPORT jint JNICALL JNI_OnLoad(JavaVM *vm, void *reserved) {
    (void)vm;
    (void)reserved;
    return JNI_VERSION_1_6;
}
