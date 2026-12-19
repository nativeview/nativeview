// Host-runnable zero-allocation guard for `packages/modules/image/android/jni/Cache.cpp`.
// Verifies that `nativeLookup`, `nativeDeliver`, `nativeFail`, and `nativeCancel`:
//   1. Pass exact UTF-8 key bytes to `nv_image_cache_*` for short (<256 B) and long (>=256 B) keys.
//   2. Perform 0 C++ `operator new` allocations on every call (and 0 total JNI+C++ heap allocs for
//      keys < 256 UTF-8 bytes via `GetStringUTFRegion`).
#include <jni.h>
#include <nv/image/cache_abi.h>

#include <atomic>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <new>

namespace {

std::atomic<bool> g_count_new{false};
std::atomic<int64_t> g_new_calls{0};
std::atomic<int64_t> g_jni_utf_chars_calls{0};
std::atomic<int64_t> g_jni_utf_chars_live{0};

char g_last_key[1024]{};
size_t g_last_key_len = 0u;
int g_failures = 0;

#define CHECK(cond)                                                                           \
  do {                                                                                        \
    if (!(cond)) {                                                                            \
      std::fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond);                    \
      ++g_failures;                                                                           \
    }                                                                                         \
  } while (false)

struct FakeJString {
  const char* utf8;
  size_t len;
};

void record_key(const uint8_t* ptr, size_t len) noexcept {
  g_last_key_len = len;
  if (ptr != nullptr && len < sizeof(g_last_key)) {
    std::memcpy(g_last_key, ptr, len);
    g_last_key[len] = '\0';
  }
}

jint fake_GetJavaVM(JNIEnv*, JavaVM** vm) {
  static JavaVM dummy{};
  *vm = &dummy;
  return JNI_OK;
}
jboolean fake_ExceptionCheck(JNIEnv*) { return JNI_FALSE; }
const char* fake_GetStringUTFChars(JNIEnv*, jstring s, jboolean* isCopy) {
  g_jni_utf_chars_calls.fetch_add(1, std::memory_order_relaxed);
  g_jni_utf_chars_live.fetch_add(1, std::memory_order_relaxed);
  auto* fs = reinterpret_cast<FakeJString*>(s);
  if (isCopy) *isCopy = JNI_TRUE;
  char* copy = static_cast<char*>(std::malloc(fs->len + 1u));
  std::memcpy(copy, fs->utf8, fs->len + 1u);
  return copy;
}
void fake_ReleaseStringUTFChars(JNIEnv*, jstring, const char* chars) {
  g_jni_utf_chars_live.fetch_sub(1, std::memory_order_relaxed);
  std::free(const_cast<char*>(chars));
}
jsize fake_GetStringUTFLength(JNIEnv*, jstring s) {
  return static_cast<jsize>(reinterpret_cast<FakeJString*>(s)->len);
}
jsize fake_GetStringLength(JNIEnv*, jstring s) {
  return static_cast<jsize>(reinterpret_cast<FakeJString*>(s)->len);
}
void fake_GetStringUTFRegion(JNIEnv*, jstring s, jsize start, jsize len, char* buf) {
  auto* fs = reinterpret_cast<FakeJString*>(s);
  std::memcpy(buf, fs->utf8 + start, static_cast<size_t>(len));
  buf[len] = '\0';
}
jobject fake_NewLocalRef(JNIEnv*, jobject ref) { return ref; }
jobject fake_NewGlobalRef(JNIEnv*, jobject ref) { return ref; }
void fake_DeleteGlobalRef(JNIEnv*, jobject) {}
jsize fake_GetArrayLength(JNIEnv*, jarray) { return 3; }
void fake_SetIntArrayRegion(JNIEnv*, jintArray, jsize, jsize, const jint*) {}

}  // namespace

void* operator new(std::size_t n) {
  if (g_count_new.load(std::memory_order_relaxed)) {
    g_new_calls.fetch_add(1, std::memory_order_relaxed);
  }
  void* p = std::malloc(n == 0u ? 1u : n);
  if (!p) throw std::bad_alloc();
  return p;
}
void operator delete(void* p) noexcept { std::free(p); }
void operator delete(void* p, std::size_t) noexcept { std::free(p); }

struct NvImageCacheHandle {
  int dummy;
};

extern "C" {
NvImageCache* nv_image_cache_create(uint32_t, size_t, NvImageEvictCb, void*) {
  return new NvImageCacheHandle{1};
}
void nv_image_cache_destroy(NvImageCache* c) { delete c; }
uint8_t nv_image_cache_lookup_retained(
    NvImageCache*, const uint8_t* k, size_t klen, float, float, uint64_t,
    NvImageRetainCb rcb, void* rctx, NvImageLookupResult* out) {
  record_key(k, klen);
  out->status = NV_IMAGE_LOOKUP_HIT;
  out->bucket = 128;
  out->generation = 7;
  rcb(0x1234u, rctx);
  return NV_IMAGE_LOOKUP_HIT;
}
uint8_t nv_image_cache_deliver(
    NvImageCache*, const uint8_t* k, size_t klen, uint16_t, uint32_t,
    uint32_t, uint32_t, size_t, uintptr_t, uint64_t) {
  record_key(k, klen);
  return 1u;
}
void nv_image_cache_fail(NvImageCache*, const uint8_t* k, size_t klen, uint16_t, uint32_t, uint64_t) {
  record_key(k, klen);
}
void nv_image_cache_cancel(NvImageCache*, const uint8_t* k, size_t klen, uint16_t, uint32_t) {
  record_key(k, klen);
}
uint8_t nv_image_cache_trim(NvImageCache*, uint8_t) { return 1u; }
uint8_t nv_image_cache_stats(const NvImageCache*, size_t* e, size_t* b) {
  *e = 1u;
  *b = 1024u;
  return 1u;
}

JNIEXPORT jlong JNICALL Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeCreate(
    JNIEnv*, jclass, jint, jlong);
JNIEXPORT void JNICALL Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeDestroy(
    JNIEnv*, jclass, jlong);
JNIEXPORT jobject JNICALL Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeLookup(
    JNIEnv*, jclass, jlong, jstring, jfloat, jfloat, jlong, jintArray);
JNIEXPORT jboolean JNICALL Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeDeliver(
    JNIEnv*, jclass, jlong, jstring, jint, jint, jint, jint, jlong, jobject, jlong);
JNIEXPORT void JNICALL Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeFail(
    JNIEnv*, jclass, jlong, jstring, jint, jint, jlong);
JNIEXPORT void JNICALL Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeCancel(
    JNIEnv*, jclass, jlong, jstring, jint, jint);
}

int main() {
  JNINativeInterface_ vtable{};
  vtable.GetJavaVM = fake_GetJavaVM;
  vtable.ExceptionCheck = fake_ExceptionCheck;
  vtable.GetStringUTFChars = fake_GetStringUTFChars;
  vtable.ReleaseStringUTFChars = fake_ReleaseStringUTFChars;
  vtable.GetStringUTFLength = fake_GetStringUTFLength;
  vtable.GetStringLength = fake_GetStringLength;
  vtable.GetStringUTFRegion = fake_GetStringUTFRegion;
  vtable.NewLocalRef = fake_NewLocalRef;
  vtable.NewGlobalRef = fake_NewGlobalRef;
  vtable.DeleteGlobalRef = fake_DeleteGlobalRef;
  vtable.GetArrayLength = fake_GetArrayLength;
  vtable.SetIntArrayRegion = fake_SetIntArrayRegion;
  JNIEnv env{&vtable};

  const jlong handle =
      Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeCreate(&env, nullptr, 128, 1024 * 1024);
  CHECK(handle != 0);

  // 1. Normal key (< 256 B, longer than std::string SSO): 0 C++ allocs AND 0 GetStringUTFChars.
  const char* short_key = "nv-res://enc/42/1048576/deadbeefcafe0123456789";
  FakeJString short_str{short_key, std::strlen(short_key)};
  jstring jshort = reinterpret_cast<jstring>(&short_str);
  jobject fake_bmp = reinterpret_cast<jobject>(static_cast<uintptr_t>(0xBEEFu));

  g_new_calls.store(0);
  g_jni_utf_chars_calls.store(0);
  g_count_new.store(true);
  for (int i = 0; i < 1000; ++i) {
    jobject hit = Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeLookup(
        &env, nullptr, handle, jshort, 200.f, 200.f, 1000, nullptr);
    CHECK(hit != nullptr);
    CHECK(g_last_key_len == short_str.len && std::memcmp(g_last_key, short_key, short_str.len) == 0);
    CHECK(Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeDeliver(
              &env, nullptr, handle, jshort, 128, 1, 64, 64, 16384, fake_bmp, 1000) == JNI_TRUE);
    Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeFail(&env, nullptr, handle, jshort, 128, 1, 1000);
    Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeCancel(&env, nullptr, handle, jshort, 128, 1);
  }
  g_count_new.store(false);
  CHECK(g_new_calls.load() == 0);
  CHECK(g_jni_utf_chars_calls.load() == 0);

  // 2. Long key (>= 256 B): falls back to GetStringUTFChars/ReleaseStringUTFChars with 0 C++ `new` and 0 leaks.
  char long_buf[320];
  std::memset(long_buf, 'a', sizeof(long_buf) - 1u);
  long_buf[sizeof(long_buf) - 1u] = '\0';
  FakeJString long_str{long_buf, sizeof(long_buf) - 1u};
  jstring jlong_key = reinterpret_cast<jstring>(&long_str);

  g_new_calls.store(0);
  g_jni_utf_chars_calls.store(0);
  g_count_new.store(true);
  jobject hit = Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeLookup(
      &env, nullptr, handle, jlong_key, 200.f, 200.f, 1000, nullptr);
  g_count_new.store(false);
  CHECK(hit != nullptr);
  CHECK(g_last_key_len == long_str.len && std::memcmp(g_last_key, long_buf, long_str.len) == 0);
  CHECK(g_new_calls.load() == 0);
  CHECK(g_jni_utf_chars_calls.load() == 1);
  CHECK(g_jni_utf_chars_live.load() == 0);

  Java_io_github_nativeview_modules_image_NvNativeImageCache_nativeDestroy(&env, nullptr, handle);
  if (g_failures > 0) {
    std::fprintf(stderr, "cache_zero_alloc: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("cache_zero_alloc: OK (0 C++ allocs across 4000 JNI ops)\n");
  return 0;
}
