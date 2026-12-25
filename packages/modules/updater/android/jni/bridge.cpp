#include <jni.h>
#include <nv/updater/policy.h>

#include <atomic>
#include <cstdint>
#include <mutex>

namespace {

std::mutex g_reg_mu;
std::atomic<JavaVM*> g_vm{nullptr};
std::atomic<jclass> g_bridge_cls{nullptr};
std::atomic<jmethodID> g_check_mid{nullptr};
std::atomic<jmethodID> g_present_mid{nullptr};

int32_t call_kotlin_int(const std::atomic<jmethodID>& mid_slot) noexcept {
  JavaVM* vm = g_vm.load(std::memory_order_acquire);
  jclass cls = g_bridge_cls.load(std::memory_order_acquire);
  jmethodID mid = mid_slot.load(std::memory_order_acquire);
  if (vm == nullptr || cls == nullptr || mid == nullptr) return -1;
  JNIEnv* env = nullptr;
  bool attached = false;
  if (vm->GetEnv(reinterpret_cast<void**>(&env), JNI_VERSION_1_6) == JNI_EDETACHED) {
    if (vm->AttachCurrentThread(&env, nullptr) != JNI_OK) return -1;
    attached = true;
  }
  const jint rc = env != nullptr ? env->CallStaticIntMethod(cls, mid) : -1;
  if (env != nullptr && env->ExceptionCheck()) env->ExceptionClear();
  if (attached) vm->DetachCurrentThread();
  return static_cast<int32_t>(rc);
}

int32_t jni_check_store_update(void* /*ctx*/) { return call_kotlin_int(g_check_mid); }
int32_t jni_present_store_sheet(void* /*ctx*/) { return call_kotlin_int(g_present_mid); }

}  // namespace

extern "C" JNIEXPORT jint JNICALL
Java_io_github_nativeview_updater_UpdaterNativeBridge_nativeRegisterBridge(JNIEnv* env, jobject /*thiz*/) {
  std::lock_guard<std::mutex> lk(g_reg_mu);
  JavaVM* vm = nullptr;
  if (env->GetJavaVM(&vm) != JNI_OK) return -1;
  jclass local = env->FindClass("io/github/nativeview/updater/UpdaterNativeBridge");
  if (local == nullptr) return -1;
  auto global = static_cast<jclass>(env->NewGlobalRef(local));
  env->DeleteLocalRef(local);
  // Drain any in-flight Rust callbacks before replacing the global class reference.
  if (g_bridge_cls.load(std::memory_order_acquire) != nullptr) {
    (void)nv_updater_unregister_platform_bridge();
  }
  g_check_mid.store(env->GetStaticMethodID(global, "onNativeCheckStoreUpdate", "()I"), std::memory_order_release);
  g_present_mid.store(env->GetStaticMethodID(global, "onNativePresentStoreSheet", "()I"), std::memory_order_release);
  g_vm.store(vm, std::memory_order_release);
  if (jclass old = g_bridge_cls.exchange(global, std::memory_order_acq_rel); old != nullptr) {
    env->DeleteGlobalRef(old);
  }
  NvUpdatePlatformBridge bridge{};
  bridge.check_store_update = &jni_check_store_update;
  bridge.present_store_sheet = &jni_present_store_sheet;
  return nv_updater_register_platform_bridge(&bridge);
}

extern "C" JNIEXPORT jint JNICALL
Java_io_github_nativeview_updater_UpdaterNativeBridge_nativeUnregisterBridge(JNIEnv* env, jobject /*thiz*/) {
  std::lock_guard<std::mutex> lk(g_reg_mu);
  // Unregister FIRST so Rust's RwLock write guard drains all in-flight calls while `g_bridge_cls` is valid.
  const int32_t rc = nv_updater_unregister_platform_bridge();
  g_check_mid.store(nullptr, std::memory_order_release);
  g_present_mid.store(nullptr, std::memory_order_release);
  if (jclass old = g_bridge_cls.exchange(nullptr, std::memory_order_acq_rel); old != nullptr) {
    env->DeleteGlobalRef(old);
  }
  return rc;
}

extern "C" JNIEXPORT jint JNICALL
Java_io_github_nativeview_updater_UpdaterNativeBridge_nativeReportProgress(
    JNIEnv* env, jobject /*thiz*/, jstring update_id, jlong downloaded, jlong total,
    jboolean has_total, jboolean is_delta) {
  const char* utf = update_id != nullptr ? env->GetStringUTFChars(update_id, nullptr) : nullptr;
  const size_t len = update_id != nullptr ? static_cast<size_t>(env->GetStringUTFLength(update_id)) : 0u;
  const int32_t rc = nv_updater_report_platform_progress(
      reinterpret_cast<const uint8_t*>(utf), len, static_cast<uint64_t>(downloaded),
      static_cast<uint64_t>(total), has_total ? 1u : 0u, is_delta ? 1u : 0u);
  if (utf != nullptr) env->ReleaseStringUTFChars(update_id, utf);
  return rc;
}
