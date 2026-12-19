// Test-only per-thread C++ `operator new` counter compiled only into desktop CTest builds of
// `nv_android_shell` (never Android / production builds) to guard zero-allocation JNI paths.
#include <jni.h>

#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <new>

namespace {

thread_local uint64_t tl_cpp_alloc_count = 0u;
thread_local uint64_t tl_cpp_alloc_bytes = 0u;

void* counted_alloc(size_t size, size_t align) noexcept {
  ++tl_cpp_alloc_count;
  tl_cpp_alloc_bytes += size;
  const size_t n = size == 0u ? 1u : size;
  if (align <= alignof(std::max_align_t)) return std::malloc(n);
  const size_t rounded = (n + align - 1u) & ~(align - 1u);
#if defined(_WIN32)
  return _aligned_malloc(rounded, align);
#else
  return std::aligned_alloc(align, rounded);
#endif
}

void counted_free(void* p, size_t align) noexcept {
  if (p == nullptr) return;
#if defined(_WIN32)
  if (align > alignof(std::max_align_t)) {
    _aligned_free(p);
    return;
  }
#else
  (void)align;
#endif
  std::free(p);
}

}  // namespace

void* operator new(size_t size) {
  if (void* p = counted_alloc(size, alignof(std::max_align_t))) return p;
  throw std::bad_alloc();
}
void* operator new[](size_t size) { return ::operator new(size); }
void* operator new(size_t size, const std::nothrow_t&) noexcept {
  return counted_alloc(size, alignof(std::max_align_t));
}
void* operator new[](size_t size, const std::nothrow_t& nt) noexcept { return ::operator new(size, nt); }
void* operator new(size_t size, std::align_val_t al) {
  if (void* p = counted_alloc(size, static_cast<size_t>(al))) return p;
  throw std::bad_alloc();
}
void* operator new[](size_t size, std::align_val_t al) { return ::operator new(size, al); }
void* operator new(size_t size, std::align_val_t al, const std::nothrow_t&) noexcept {
  return counted_alloc(size, static_cast<size_t>(al));
}
void* operator new[](size_t size, std::align_val_t al, const std::nothrow_t& nt) noexcept {
  return ::operator new(size, al, nt);
}

void operator delete(void* p) noexcept { counted_free(p, alignof(std::max_align_t)); }
void operator delete[](void* p) noexcept { counted_free(p, alignof(std::max_align_t)); }
void operator delete(void* p, size_t) noexcept { counted_free(p, alignof(std::max_align_t)); }
void operator delete[](void* p, size_t) noexcept { counted_free(p, alignof(std::max_align_t)); }
void operator delete(void* p, std::align_val_t al) noexcept { counted_free(p, static_cast<size_t>(al)); }
void operator delete[](void* p, std::align_val_t al) noexcept { counted_free(p, static_cast<size_t>(al)); }
void operator delete(void* p, size_t, std::align_val_t al) noexcept { counted_free(p, static_cast<size_t>(al)); }
void operator delete[](void* p, size_t, std::align_val_t al) noexcept { counted_free(p, static_cast<size_t>(al)); }

extern "C" {

JNIEXPORT jlong JNICALL Java_io_github_nativeview_android_jni_NativeAllocCounter_threadCount(JNIEnv*, jclass) {
  return static_cast<jlong>(tl_cpp_alloc_count);
}

JNIEXPORT jlong JNICALL Java_io_github_nativeview_android_jni_NativeAllocCounter_threadBytes(JNIEnv*, jclass) {
  return static_cast<jlong>(tl_cpp_alloc_bytes);
}

}  // extern "C"
