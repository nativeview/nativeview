// JNI bridge for `io.github.nativeview.modules.image.NvNativeImageCache` backed by `nv_image_cache_*` (`libnativeview_image`).
// Stored handles are JNI `jobject` global references (`NewGlobalRef` on deliver, `DeleteGlobalRef`
// in `evict_cb`, `NewLocalRef` inside `nv_image_cache_lookup_retained` under the Rust mutex).
#include <jni.h>
#include <nv/image/image_cache_abi.h>

#include <cstdint>
#include <string>

namespace {

struct JniCacheCtx {
  JavaVM* vm = nullptr;
};

struct JniCacheHandle {
  NvImageCache* cache = nullptr;
  JniCacheCtx* ctx = nullptr;
};

struct RetainCtx {
  JNIEnv* env = nullptr;
  jobject local = nullptr;
};

void evict_jobject(uintptr_t handle, void* raw_ctx) noexcept {
  auto* ref = reinterpret_cast<jobject>(handle);
  auto* ctx = static_cast<JniCacheCtx*>(raw_ctx);
  if (ref == nullptr || ctx == nullptr || ctx->vm == nullptr) return;
  JNIEnv* env = nullptr;
  const jint st = ctx->vm->GetEnv(reinterpret_cast<void**>(&env), JNI_VERSION_1_6);
  if (st == JNI_OK && env != nullptr) {
    env->DeleteGlobalRef(ref);
  } else if (st == JNI_EDETACHED) {
#if defined(__ANDROID__)
    if (ctx->vm->AttachCurrentThread(&env, nullptr) == JNI_OK && env != nullptr) {
#else
    if (ctx->vm->AttachCurrentThread(reinterpret_cast<void**>(&env), nullptr) == JNI_OK && env != nullptr) {
#endif
      env->DeleteGlobalRef(ref);
      ctx->vm->DetachCurrentThread();
    }
  }
}

void retain_jobject(uintptr_t handle, void* raw_ctx) noexcept {
  auto* ref = reinterpret_cast<jobject>(handle);
  auto* ctx = static_cast<RetainCtx*>(raw_ctx);
  if (ref != nullptr && ctx != nullptr && ctx->env != nullptr) {
    ctx->local = ctx->env->NewLocalRef(ref);
  }
}

bool jstring_utf8(JNIEnv* env, jstring s, std::string& out) {
  if (s == nullptr) return false;
  const char* chars = env->GetStringUTFChars(s, nullptr);
  if (chars == nullptr || env->ExceptionCheck()) {
    if (chars != nullptr) env->ReleaseStringUTFChars(s, chars);
    return false;
  }
  out.assign(chars);
  env->ReleaseStringUTFChars(s, chars);
  return !env->ExceptionCheck();
}

NvImageCache* cache_of(jlong handle) noexcept {
  if (handle == 0) return nullptr;
  auto* h = reinterpret_cast<JniCacheHandle*>(handle);
  return h->cache;
}

}  // namespace

extern "C" {

JNIEXPORT jlong JNICALL Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeCreate(
    JNIEnv* env, jclass, jint max_entries, jlong max_bytes) {
  JavaVM* vm = nullptr;
  if (env->GetJavaVM(&vm) != JNI_OK || vm == nullptr) return 0;
  auto* ctx = new JniCacheCtx{vm};
  NvImageCache* cache = nv_image_cache_create(
      max_entries > 0 ? static_cast<uint32_t>(max_entries) : 0u,
      max_bytes > 0 ? static_cast<size_t>(max_bytes) : 0u,
      &evict_jobject,
      ctx);
  if (cache == nullptr) {
    delete ctx;
    return 0;
  }
  return reinterpret_cast<jlong>(new JniCacheHandle{cache, ctx});
}

JNIEXPORT void JNICALL Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeDestroy(
    JNIEnv*, jclass, jlong handle) {
  if (handle != 0) {
    auto* h = reinterpret_cast<JniCacheHandle*>(handle);
    if (h->cache != nullptr) nv_image_cache_destroy(h->cache);
    delete h->ctx;
    delete h;
  }
}

JNIEXPORT jobject JNICALL Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeLookup(
    JNIEnv* env, jclass, jlong handle, jstring key, jfloat target_w, jfloat target_h,
    jlong now_ms, jintArray out_meta) {
  NvImageCache* c = cache_of(handle);
  if (c == nullptr || key == nullptr || now_ms < 0) return nullptr;
  std::string utf8;
  if (!jstring_utf8(env, key, utf8)) return nullptr;
  NvImageLookupResult res{};
  RetainCtx rctx{env, nullptr};
  const uint8_t status = nv_image_cache_lookup_retained(
      c,
      reinterpret_cast<const uint8_t*>(utf8.data()),
      utf8.size(),
      target_w,
      target_h,
      static_cast<uint64_t>(now_ms),
      &retain_jobject,
      &rctx,
      &res);
  if (out_meta != nullptr && env->GetArrayLength(out_meta) >= 3) {
    jint meta[3] = {static_cast<jint>(status), static_cast<jint>(res.bucket), static_cast<jint>(res.generation)};
    env->SetIntArrayRegion(out_meta, 0, 3, meta);
  }
  return status == NV_IMAGE_LOOKUP_HIT ? rctx.local : nullptr;
}

JNIEXPORT jboolean JNICALL Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeDeliver(
    JNIEnv* env, jclass, jlong handle, jstring key, jint bucket, jint generation,
    jint width, jint height, jlong byte_cost, jobject bitmap, jlong now_ms) {
  NvImageCache* c = cache_of(handle);
  if (c == nullptr || key == nullptr || bitmap == nullptr || bucket < 0 || bucket > 65535 ||
      width < 0 || height < 0 || now_ms < 0) {
    return JNI_FALSE;
  }
  std::string utf8;
  if (!jstring_utf8(env, key, utf8)) return JNI_FALSE;
  jobject global = env->NewGlobalRef(bitmap);
  if (global == nullptr) return JNI_FALSE;
  const uint8_t ok = nv_image_cache_deliver(
      c,
      reinterpret_cast<const uint8_t*>(utf8.data()),
      utf8.size(),
      static_cast<uint16_t>(bucket),
      static_cast<uint32_t>(generation),
      static_cast<uint32_t>(width),
      static_cast<uint32_t>(height),
      byte_cost > 0 ? static_cast<size_t>(byte_cost) : 1u,
      reinterpret_cast<uintptr_t>(global),
      static_cast<uint64_t>(now_ms));
  if (ok == 0u) {
    env->DeleteGlobalRef(global);
    return JNI_FALSE;
  }
  return JNI_TRUE;
}

JNIEXPORT void JNICALL Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeFail(
    JNIEnv* env, jclass, jlong handle, jstring key, jint bucket, jint generation, jlong now_ms) {
  NvImageCache* c = cache_of(handle);
  if (c == nullptr || key == nullptr || bucket < 0 || bucket > 65535 || now_ms < 0) return;
  std::string utf8;
  if (!jstring_utf8(env, key, utf8)) return;
  nv_image_cache_fail(
      c,
      reinterpret_cast<const uint8_t*>(utf8.data()),
      utf8.size(),
      static_cast<uint16_t>(bucket),
      static_cast<uint32_t>(generation),
      static_cast<uint64_t>(now_ms));
}

JNIEXPORT void JNICALL Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeCancel(
    JNIEnv* env, jclass, jlong handle, jstring key, jint bucket, jint generation) {
  NvImageCache* c = cache_of(handle);
  if (c == nullptr || key == nullptr || bucket < 0 || bucket > 65535) return;
  std::string utf8;
  if (!jstring_utf8(env, key, utf8)) return;
  nv_image_cache_cancel(
      c,
      reinterpret_cast<const uint8_t*>(utf8.data()),
      utf8.size(),
      static_cast<uint16_t>(bucket),
      static_cast<uint32_t>(generation));
}

JNIEXPORT jboolean JNICALL Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeTrim(
    JNIEnv*, jclass, jlong handle, jint level) {
  NvImageCache* c = cache_of(handle);
  if (c == nullptr || level < 0 || level > 255) return JNI_FALSE;
  return nv_image_cache_trim(c, static_cast<uint8_t>(level)) != 0u
             ? JNI_TRUE
             : JNI_FALSE;
}

JNIEXPORT jlongArray JNICALL Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeStats(
    JNIEnv* env, jclass, jlong handle) {
  jlongArray arr = env->NewLongArray(2);
  if (arr == nullptr) return nullptr;
  size_t entries = 0u, bytes = 0u;
  if (NvImageCache* c = cache_of(handle); c != nullptr) {
    nv_image_cache_stats(c, &entries, &bytes);
  }
  jlong out[2] = {static_cast<jlong>(entries), static_cast<jlong>(bytes)};
  env->SetLongArrayRegion(arr, 0, 2, out);
  return arr;
}

}  // extern "C"
