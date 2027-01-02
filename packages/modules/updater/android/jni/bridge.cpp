#include <jni.h>
#include <nv/updater/policy.h>
#include <atomic>
#include <cstdint>
#include <mutex>
#if defined(_WIN32)
#include <windows.h>
#else
#include <dlfcn.h>
#endif
namespace {
struct JniBridgeCtx { JavaVM* vm; jclass cls; jmethodID check_mid; jmethodID present_mid; };
std::mutex g_reg_mu; std::atomic<uint64_t> g_bridge_gen{0u};
template <typename Fn> Fn resolve_sym(const char* name) noexcept {
#if defined(_WIN32)
  if (auto* p = reinterpret_cast<Fn>(::GetProcAddress(::GetModuleHandleW(nullptr), name))) return p;
  HMODULE dll = ::GetModuleHandleW(L"nativeview_updater.dll"); return dll ? reinterpret_cast<Fn>(::GetProcAddress(dll, name)) : nullptr;
#else
  if (void* p = dlsym(RTLD_DEFAULT, name)) return reinterpret_cast<Fn>(p);
#if defined(__APPLE__)
  constexpr const char* kLib = "libnativeview_updater.dylib";
#else
  constexpr const char* kLib = "libnativeview_updater.so";
#endif
  if (void* h = dlopen(kLib, RTLD_LAZY | RTLD_NOLOAD)) if (void* p = dlsym(h, name)) return reinterpret_cast<Fn>(p);
  return nullptr;
#endif
}
bool attach_env(JavaVM* vm, JNIEnv*& env, bool& attached) noexcept {
  const jint st = vm->GetEnv(reinterpret_cast<void**>(&env), JNI_VERSION_1_6);
  if (st == JNI_OK && env) return true;
  if (st != JNI_EDETACHED) return false;
#if defined(__ANDROID__)
  const jint rc = vm->AttachCurrentThread(&env, nullptr);
#else
  const jint rc = vm->AttachCurrentThread(reinterpret_cast<void**>(&env), nullptr);
#endif
  if (rc != JNI_OK || !env) return false;
  attached = true; return true;
}
void destroy_jni_ctx(void* raw) noexcept {
  auto* ctx = static_cast<JniBridgeCtx*>(raw); if (!ctx) return;
  if (ctx->vm && ctx->cls) { JNIEnv* e = nullptr; bool a = false; if (attach_env(ctx->vm, e, a)) { e->DeleteGlobalRef(ctx->cls); if (a) ctx->vm->DetachCurrentThread(); } }
  delete ctx;
}
int32_t call_kotlin_int(void* raw, jmethodID JniBridgeCtx::*mid_ptr) noexcept {
  auto* ctx = static_cast<JniBridgeCtx*>(raw); if (!ctx || !ctx->vm || !ctx->cls || !(ctx->*mid_ptr)) return -1;
  JNIEnv* e = nullptr; bool a = false; if (!attach_env(ctx->vm, e, a)) return -1;
  const jint rc = e->CallStaticIntMethod(ctx->cls, ctx->*mid_ptr);
  if (e->ExceptionCheck()) e->ExceptionClear();
  if (a) ctx->vm->DetachCurrentThread();
  return static_cast<int32_t>(rc);
}
int32_t jni_check(void* ctx) { return call_kotlin_int(ctx, &JniBridgeCtx::check_mid); }
int32_t jni_present(void* ctx) { return call_kotlin_int(ctx, &JniBridgeCtx::present_mid); }
}  // namespace
extern "C" JNIEXPORT jint JNICALL Java_io_github_nativeview_updater_UpdaterNativeBridge_nativeRegisterBridge(JNIEnv* env, jobject) {
  std::lock_guard<std::mutex> lk(g_reg_mu);
  auto* reg_fn = resolve_sym<uint64_t (*)(const NvUpdatePlatformBridge*, NvUpdaterDestroyCtxFn)>("nv_updater_register_platform_bridge_with_destructor");
  if (!reg_fn) return -2;
  JavaVM* vm = nullptr; if (env->GetJavaVM(&vm) != JNI_OK || !vm) return -1;
  jclass local = env->FindClass("io/github/nativeview/updater/UpdaterNativeBridge");
  if (!local || env->ExceptionCheck()) { env->ExceptionClear(); return -1; }
  auto global = static_cast<jclass>(env->NewGlobalRef(local)); env->DeleteLocalRef(local);
  if (!global || env->ExceptionCheck()) { env->ExceptionClear(); return -1; }
  jmethodID check_mid = env->GetStaticMethodID(global, "onNativeCheckStoreUpdate", "()I");
  jmethodID present_mid = (!check_mid || env->ExceptionCheck()) ? nullptr : env->GetStaticMethodID(global, "onNativePresentStoreSheet", "()I");
  if (!check_mid || !present_mid || env->ExceptionCheck()) { env->ExceptionClear(); env->DeleteGlobalRef(global); return -1; }
  auto* ctx = new JniBridgeCtx{vm, global, check_mid, present_mid};
  NvUpdatePlatformBridge bridge{ctx, &jni_check, &jni_present, nullptr};
  const uint64_t gen = reg_fn(&bridge, &destroy_jni_ctx);
  if (gen == 0u) { env->DeleteGlobalRef(global); delete ctx; return -1; }
  g_bridge_gen.store(gen, std::memory_order_release); return 0;
}
extern "C" JNIEXPORT jint JNICALL Java_io_github_nativeview_updater_UpdaterNativeBridge_nativeUnregisterBridge(JNIEnv*, jobject) {
  std::lock_guard<std::mutex> lk(g_reg_mu);
  const uint64_t gen = g_bridge_gen.exchange(0u, std::memory_order_acq_rel); if (gen == 0u) return 0;
  auto* unreg_fn = resolve_sym<bool (*)(uint64_t)>("nv_updater_unregister_platform_bridge_gen");
  return !unreg_fn ? -2 : (unreg_fn(gen) ? 0 : 1);
}
extern "C" JNIEXPORT jint JNICALL Java_io_github_nativeview_updater_UpdaterNativeBridge_nativeReportProgress(JNIEnv* env, jobject, jstring id, jlong dl, jlong tot, jboolean has_tot, jboolean is_delta) {
  auto* fn = resolve_sym<int32_t (*)(const uint8_t*, size_t, uint64_t, uint64_t, uint8_t, uint8_t)>("nv_updater_report_platform_progress"); if (!fn) return -2;
  const char* u = id ? env->GetStringUTFChars(id, nullptr) : nullptr; const size_t n = id ? static_cast<size_t>(env->GetStringUTFLength(id)) : 0u;
  const int32_t rc = fn(reinterpret_cast<const uint8_t*>(u), n, static_cast<uint64_t>(dl), static_cast<uint64_t>(tot), has_tot ? 1u : 0u, is_delta ? 1u : 0u);
  if (u) env->ReleaseStringUTFChars(id, u);
  return rc;
}
extern "C" JNIEXPORT jint JNICALL Java_io_github_nativeview_updater_UpdaterNativeBridge_nativeSetEmbeddedConfigJson(JNIEnv* env, jobject, jbyteArray b) {
  auto* fn = resolve_sym<int32_t (*)(const uint8_t*, size_t)>("nv_updater_set_embedded_config_json"); if (!fn) return -2;
  if (!b) return fn(nullptr, 0u);
  const jsize n = env->GetArrayLength(b); jbyte* p = n > 0 ? env->GetByteArrayElements(b, nullptr) : nullptr;
  const int32_t rc = fn(reinterpret_cast<const uint8_t*>(p), n > 0 ? static_cast<size_t>(n) : 0u);
  if (p) env->ReleaseByteArrayElements(b, p, JNI_ABORT);
  return rc;
}
extern "C" JNIEXPORT jint JNICALL Java_io_github_nativeview_updater_UpdaterNativeBridge_nativeSetDefaultDataDir(JNIEnv* env, jobject, jstring path) {
  auto* fn = resolve_sym<int32_t (*)(const uint8_t*, size_t)>("nv_updater_set_default_data_dir"); if (!fn) return -2;
  const char* u = path ? env->GetStringUTFChars(path, nullptr) : nullptr; const size_t n = path ? static_cast<size_t>(env->GetStringUTFLength(path)) : 0u;
  const int32_t rc = fn(reinterpret_cast<const uint8_t*>(u), n);
  if (u) env->ReleaseStringUTFChars(path, u);
  return rc;
}
