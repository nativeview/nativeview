// Shared C++20 heap-allocation counter for zero-alloc regression tests across `host-cxx`,
// `hosts/gtk-shell`, `hosts/qt-shell`, and `hosts/windows-shell`.
//
// - Under AddressSanitizer (`__SANITIZE_ADDRESS__` / `__has_feature(address_sanitizer)`), installs
//   `__sanitizer_install_malloc_and_free_hooks` once using an atomic gate (never `thread_local`,
//   which can recurse into TLS allocation on Apple Silicon), avoiding libasan `operator new`
//   symbol collisions on Linux and macOS.
// - Without AddressSanitizer, include with `#define NV_HOST_TEST_DEFINE_GLOBAL_ALLOC_HOOKS 1` in
//   exactly one translation unit of the test executable to install global C++20 `operator new`
//   / `operator delete` hooks.
#pragma once

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <new>

#if defined(__has_feature)
#if __has_feature(address_sanitizer)
#define NV_HOST_TEST_HAS_ASAN 1
#endif
#endif
#if !defined(NV_HOST_TEST_HAS_ASAN) && defined(__SANITIZE_ADDRESS__)
#define NV_HOST_TEST_HAS_ASAN 1
#endif
#if !defined(NV_HOST_TEST_HAS_ASAN)
#define NV_HOST_TEST_HAS_ASAN 0
#endif

#if NV_HOST_TEST_HAS_ASAN
#if defined(__has_include) && __has_include(<sanitizer/allocator_interface.h>)
#include <sanitizer/allocator_interface.h>
#else
// GCC's libsanitizer exports the hook symbol in libasan without installing allocator_interface.h.
extern "C" int __sanitizer_install_malloc_and_free_hooks(
    void (*malloc_hook)(const volatile void*, size_t),
    void (*free_hook)(const volatile void*));
#endif
#endif

namespace nv::host::testing {

struct AllocCounter {
  static std::atomic<bool>& active() noexcept {
    static std::atomic<bool> flag{false};
    return flag;
  }
  static std::atomic<uint64_t>& count() noexcept {
    static std::atomic<uint64_t> n{0u};
    return n;
  }
  static std::atomic<uint64_t>& bytes() noexcept {
    static std::atomic<uint64_t> n{0u};
    return n;
  }

  static void record(size_t sz) noexcept {
    if (active().load(std::memory_order_relaxed)) {
      count().fetch_add(1u, std::memory_order_relaxed);
      bytes().fetch_add(static_cast<uint64_t>(sz), std::memory_order_relaxed);
    }
  }

  static void ensure_installed() noexcept {
#if NV_HOST_TEST_HAS_ASAN
    static const bool kInstalled = []() noexcept {
      return __sanitizer_install_malloc_and_free_hooks(&asan_malloc_hook, &asan_free_hook) != 0;
    }();
    (void)kInstalled;
#endif
  }

 private:
#if NV_HOST_TEST_HAS_ASAN
  static void asan_malloc_hook(const volatile void*, size_t sz) { record(sz); }
  static void asan_free_hook(const volatile void*) {}
#endif
};

/// RAII scope tracking heap allocations (count and requested bytes) on the current test run.
class AllocScope {
 public:
  AllocScope() noexcept {
    AllocCounter::ensure_installed();
    prev_active_ = AllocCounter::active().exchange(true, std::memory_order_acq_rel);
    start_count_ = AllocCounter::count().load(std::memory_order_acquire);
    start_bytes_ = AllocCounter::bytes().load(std::memory_order_acquire);
  }
  ~AllocScope() noexcept { AllocCounter::active().store(prev_active_, std::memory_order_release); }
  AllocScope(const AllocScope&) = delete;
  AllocScope& operator=(const AllocScope&) = delete;

  [[nodiscard]] uint64_t allocs() const noexcept {
    return AllocCounter::count().load(std::memory_order_acquire) - start_count_;
  }
  [[nodiscard]] uint64_t bytes() const noexcept {
    return AllocCounter::bytes().load(std::memory_order_acquire) - start_bytes_;
  }

 private:
  bool prev_active_ = false;
  uint64_t start_count_ = 0u;
  uint64_t start_bytes_ = 0u;
};

namespace detail {

inline void* alloc_counted(size_t sz, size_t align) noexcept {
  AllocCounter::record(sz);
  const size_t n = sz == 0u ? 1u : sz;
  if (align <= alignof(std::max_align_t)) return std::malloc(n);
  const size_t rounded = (n + align - 1u) & ~(align - 1u);
#if defined(_MSC_VER)
  return _aligned_malloc(rounded, align);
#else
  void* ptr = nullptr;
  if (posix_memalign(&ptr, align, rounded) != 0) return nullptr;
  return ptr;
#endif
}

inline void free_counted(void* p, size_t align) noexcept {
  if (p == nullptr) return;
#if defined(_MSC_VER)
  if (align > alignof(std::max_align_t)) {
    _aligned_free(p);
    return;
  }
#else
  (void)align;
#endif
  std::free(p);
}

}  // namespace detail

}  // namespace nv::host::testing

#if defined(NV_HOST_TEST_DEFINE_GLOBAL_ALLOC_HOOKS) && NV_HOST_TEST_DEFINE_GLOBAL_ALLOC_HOOKS && !NV_HOST_TEST_HAS_ASAN
void* operator new(size_t sz) {
  void* p = nv::host::testing::detail::alloc_counted(sz, alignof(std::max_align_t));
  if (p == nullptr) throw std::bad_alloc();
  return p;
}
void* operator new[](size_t sz) { return ::operator new(sz); }
void* operator new(size_t sz, std::align_val_t al) {
  void* p = nv::host::testing::detail::alloc_counted(sz, static_cast<size_t>(al));
  if (p == nullptr) throw std::bad_alloc();
  return p;
}
void* operator new[](size_t sz, std::align_val_t al) { return ::operator new(sz, al); }
void operator delete(void* p) noexcept { nv::host::testing::detail::free_counted(p, alignof(std::max_align_t)); }
void operator delete[](void* p) noexcept { ::operator delete(p); }
void operator delete(void* p, size_t) noexcept { nv::host::testing::detail::free_counted(p, alignof(std::max_align_t)); }
void operator delete[](void* p, size_t) noexcept { ::operator delete(p); }
void operator delete(void* p, std::align_val_t al) noexcept {
  nv::host::testing::detail::free_counted(p, static_cast<size_t>(al));
}
void operator delete[](void* p, std::align_val_t al) noexcept { ::operator delete(p, al); }
void operator delete(void* p, size_t, std::align_val_t al) noexcept {
  nv::host::testing::detail::free_counted(p, static_cast<size_t>(al));
}
void operator delete[](void* p, size_t, std::align_val_t al) noexcept { ::operator delete(p, al); }
#endif
