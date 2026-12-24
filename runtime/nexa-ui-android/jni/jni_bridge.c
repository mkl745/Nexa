/* JNI glue for the Nexa UI Android Canvas verify app (Phase 10.5i).
 *
 * Compiled against the NDK's real jni.h and linked with the nexa-ui-android
 * staticlib into libnexa_ui_android.so. Rust owns the retained 9B/9C/9D/9E
 * session and emits validated frame packets; this file only converts JNI
 * arguments/results and owns all raw JNI access.
 */
#include <jni.h>
#include <stdint.h>

/* Safe Rust C ABI entries from runtime/nexa-ui-android/src/lib.rs. */
const char *nexa_ui_verify_run(void);
const char *nexa_ui_render_frame(int32_t density_dpi);
const char *nexa_ui_pointer_click(int32_t x_px, int32_t y_px, int32_t density_dpi);
const char *nexa_ui_focus_step(int32_t backwards);
const char *nexa_ui_activate_focus(void);

JNIEXPORT jstring JNICALL
Java_dev_nexa_app_NexaActivity_verifyNative(JNIEnv *env, jclass clazz) {
    (void)clazz;
    return (*env)->NewStringUTF(env, nexa_ui_verify_run());
}

JNIEXPORT jstring JNICALL
Java_dev_nexa_app_NexaActivity_renderNative(JNIEnv *env, jclass clazz, jint density_dpi) {
    (void)clazz;
    return (*env)->NewStringUTF(env, nexa_ui_render_frame((int32_t)density_dpi));
}

JNIEXPORT jstring JNICALL
Java_dev_nexa_app_NexaActivity_clickNative(
        JNIEnv *env, jclass clazz, jint x_px, jint y_px, jint density_dpi) {
    (void)clazz;
    return (*env)->NewStringUTF(env, nexa_ui_pointer_click(
            (int32_t)x_px, (int32_t)y_px, (int32_t)density_dpi));
}

JNIEXPORT jstring JNICALL
Java_dev_nexa_app_NexaActivity_focusNative(JNIEnv *env, jclass clazz, jboolean backwards) {
    (void)clazz;
    return (*env)->NewStringUTF(env, nexa_ui_focus_step((int32_t)(backwards != JNI_FALSE)));
}

JNIEXPORT jstring JNICALL
Java_dev_nexa_app_NexaActivity_activateNative(JNIEnv *env, jclass clazz) {
    (void)clazz;
    return (*env)->NewStringUTF(env, nexa_ui_activate_focus());
}

JNIEXPORT jint JNICALL JNI_OnLoad(JavaVM *vm, void *reserved) {
    (void)vm;
    (void)reserved;
    return JNI_VERSION_1_6;
}
