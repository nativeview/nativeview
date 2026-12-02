#include <jni.h>
#include <stdint.h>

extern "C" int32_t nve_widgets_demo_init(void);

extern "C" JNIEXPORT jint JNICALL JNI_OnLoad(JavaVM* /*vm*/, void* /*reserved*/) {
    (void)nve_widgets_demo_init();
    return JNI_VERSION_1_6;
}
