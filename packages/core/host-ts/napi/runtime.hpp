// Dynamic library loader, process-wide runtime pin cache, zero-copy `NvOwnedBuf` -> external
// `ArrayBuffer` bridge (with Electron V8 sandbox fallback), and zero-copy TypedArray borrow helpers.
#pragma once

#ifndef NAPI_VERSION
#define NAPI_VERSION 8
#endif
#include <node_api.h>

#include <nv/generated/nv_runtime_abi.generated.h>

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <new>
#include <string>
#include <unordered_map>
#include <utility>

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#else
#include <dlfcn.h>
#endif

namespace nv::napi_host {

using RegisterWireBridgeFn = int32_t (*)(uint32_t interface_id, uint64_t schema_hash, const void* bridge_fn);
using ReleaseBufFn = void (*)(NvOwnedBuf buf);

/// Mirrors `NvOwnedCompleteCtx` / `NvOwnedEventCtx` exported by `libnv_runtime`.
struct OwnedTrampolineCtx {
  void* inner_cb = nullptr;
  void* inner_ctx = nullptr;
};

struct NapiStats {
  std::atomic<uint64_t> external_buffers_created{0};
  std::atomic<uint64_t> external_buffers_released{0};
  std::atomic<uint64_t> forced_copies{0};
  std::atomic<uint64_t> sync_buffer_retries{0};
  std::atomic<bool> force_copy_external_buffers{false};
};

inline NapiStats& global_stats() noexcept {
  static auto* const s = new NapiStats();
  return *s;
}

struct OwnedBufGuard {
  NvOwnedBuf buf{nullptr, 0u, nullptr, nullptr};

  OwnedBufGuard() noexcept = default;
  explicit OwnedBufGuard(NvOwnedBuf b) noexcept : buf(b) {}
  OwnedBufGuard(const OwnedBufGuard&) = delete;
  OwnedBufGuard& operator=(const OwnedBufGuard&) = delete;

  OwnedBufGuard(OwnedBufGuard&& other) noexcept : buf(other.release_ownership()) {}
  OwnedBufGuard& operator=(OwnedBufGuard&& other) noexcept {
    if (this != &other) {
      reset();
      buf = other.release_ownership();
    }
    return *this;
  }

  ~OwnedBufGuard() noexcept { reset(); }

  void reset() noexcept {
    if (buf.release != nullptr) {
      buf.release(buf.release_ctx);
    }
    buf = NvOwnedBuf{nullptr, 0u, nullptr, nullptr};
  }

  NvOwnedBuf release_ownership() noexcept {
    NvOwnedBuf out = buf;
    buf = NvOwnedBuf{nullptr, 0u, nullptr, nullptr};
    return out;
  }
};

inline void malloc_buf_release(void* token) noexcept { std::free(token); }

/// Bounded process-wide pool of resident large buffers (`> 4 KiB .. 4 MiB`) returned via
/// `NvOwnedBuf` external `ArrayBuffer` finalizers. Eliminates per-call kernel `mmap`/`munmap`
/// page faults and V8 `calloc` zero-fill on large replies without unbounded memory growth.
class LargeBufPool final {
 public:
  static constexpr size_t kMaxSlots = 8u;
  static constexpr size_t kMaxBlockBytes = 4u * 1024u * 1024u;
  static constexpr size_t kMaxTotalBytes = 16u * 1024u * 1024u;

  struct alignas(std::max_align_t) Block {
    size_t cap;
    uint8_t data[1];
  };

  static constexpr size_t kHeaderBytes = offsetof(Block, data);

  static LargeBufPool& global() noexcept {
    static auto* const inst = new LargeBufPool();
    return *inst;
  }

  Block* acquire(size_t min_cap) noexcept {
    if (min_cap <= kMaxBlockBytes) {
      std::lock_guard<std::mutex> lock(mu_);
      size_t best_idx = kMaxSlots;
      size_t best_cap = ~size_t{0};
      for (size_t i = 0u; i < count_; ++i) {
        const size_t c = slots_[i]->cap;
        if (c >= min_cap && c <= min_cap * 2u && c < best_cap) {
          best_idx = i;
          best_cap = c;
        }
      }
      if (best_idx < count_) {
        Block* b = slots_[best_idx];
        slots_[best_idx] = slots_[--count_];
        total_bytes_ -= b->cap;
        return b;
      }
    }
    const size_t alloc_size = kHeaderBytes + min_cap;
    if (alloc_size < min_cap) return nullptr;
    auto* b = static_cast<Block*>(std::malloc(alloc_size));
    if (b != nullptr) b->cap = min_cap;
    return b;
  }

  static void release(void* token) noexcept {
    auto* b = static_cast<Block*>(token);
    if (b == nullptr) return;
    auto& self = global();
    if (b->cap <= kMaxBlockBytes) {
      std::lock_guard<std::mutex> lock(self.mu_);
      if (self.count_ < kMaxSlots && self.total_bytes_ + b->cap <= kMaxTotalBytes) {
        self.slots_[self.count_++] = b;
        self.total_bytes_ += b->cap;
        return;
      }
    }
    std::free(b);
  }

 private:
  std::mutex mu_;
  Block* slots_[kMaxSlots]{};
  size_t count_ = 0u;
  size_t total_bytes_ = 0u;
};

/// Ensures `buf` is owned (`release != nullptr` or empty) so it can safely cross threads into a
/// `napi_threadsafe_function`. Zero-copy identity when `buf.release != nullptr` or `buf.len == 0`.
inline bool promote_to_owned(NvOwnedBuf in, NvOwnedBuf* out) noexcept {
  if (in.len == 0u || in.ptr == nullptr) {
    if (in.release != nullptr) {
      in.release(in.release_ctx);
    }
    *out = NvOwnedBuf{nullptr, 0u, nullptr, nullptr};
    return true;
  }
  if (in.release != nullptr) {
    *out = in;
    return true;
  }
  void* mem = std::malloc(in.len);
  if (mem == nullptr) {
    return false;
  }
  std::memcpy(mem, in.ptr, in.len);
  *out = NvOwnedBuf{static_cast<const uint8_t*>(mem), in.len, &malloc_buf_release, mem};
  return true;
}

namespace detail {

struct OwnedBufBox {
  NvBufReleaseFn release;
  void* release_ctx;
};

inline void finalize_owned_buf_box(napi_env, void*, void* hint) noexcept {
  auto* box = static_cast<OwnedBufBox*>(hint);
  if (box != nullptr) {
    if (box->release != nullptr) {
      box->release(box->release_ctx);
    }
    delete box;
    global_stats().external_buffers_released.fetch_add(1u, std::memory_order_relaxed);
  }
}

template <size_t Slot>
struct ReleaseSlot {
  static inline std::atomic<NvBufReleaseFn> fn{nullptr};

  static void finalize(napi_env, void*, void* hint) noexcept {
    if (const auto rel = fn.load(std::memory_order_acquire); rel != nullptr) {
      rel(hint);
    }
    global_stats().external_buffers_released.fetch_add(1u, std::memory_order_relaxed);
  }
};

template <size_t I>
inline bool try_bind_release_slot(NvBufReleaseFn target, napi_finalize* out_cb) noexcept {
  auto& slot = ReleaseSlot<I>::fn;
  NvBufReleaseFn cur = slot.load(std::memory_order_acquire);
  if (cur == target) {
    *out_cb = &ReleaseSlot<I>::finalize;
    return true;
  }
  if (cur == nullptr) {
    NvBufReleaseFn expected = nullptr;
    if (slot.compare_exchange_strong(expected, target, std::memory_order_acq_rel,
                                     std::memory_order_acquire) ||
        expected == target) {
      *out_cb = &ReleaseSlot<I>::finalize;
      return true;
    }
  }
  return false;
}

inline napi_finalize lookup_static_finalizer(NvBufReleaseFn target) noexcept {
  napi_finalize cb = nullptr;
  if (try_bind_release_slot<0>(target, &cb)) return cb;
  if (try_bind_release_slot<1>(target, &cb)) return cb;
  if (try_bind_release_slot<2>(target, &cb)) return cb;
  if (try_bind_release_slot<3>(target, &cb)) return cb;
  if (try_bind_release_slot<4>(target, &cb)) return cb;
  if (try_bind_release_slot<5>(target, &cb)) return cb;
  if (try_bind_release_slot<6>(target, &cb)) return cb;
  if (try_bind_release_slot<7>(target, &cb)) return cb;
  return nullptr;
}

}  // namespace detail

inline void clear_pending_exception(napi_env env) noexcept {
  bool pending = false;
  if (napi_is_exception_pending(env, &pending) == napi_ok && pending) {
    napi_value ignored = nullptr;
    (void)napi_get_and_clear_last_exception(env, &ignored);
  }
}

/// Returns a JS `Uint8Array` wrapping `buf` with zero copies when `buf` is owned and the host JS
/// engine permits external `ArrayBuffer`s. Falls back cleanly to a single documented copy (and
/// deterministic `buf.release`) when V8's sandbox forbids external buffers (Electron).
inline napi_value owned_buf_to_uint8array(napi_env env, NvOwnedBuf buf,
                                          napi_ref empty_u8_ref) noexcept {
  if (buf.len == 0u || buf.ptr == nullptr) {
    if (buf.release != nullptr) {
      buf.release(buf.release_ctx);
    }
    napi_value empty = nullptr;
    if (empty_u8_ref != nullptr && napi_get_reference_value(env, empty_u8_ref, &empty) == napi_ok &&
        empty != nullptr) {
      return empty;
    }
    napi_value ab = nullptr;
    void* unused = nullptr;
    if (napi_create_arraybuffer(env, 0u, &unused, &ab) != napi_ok) return nullptr;
    napi_value u8 = nullptr;
    if (napi_create_typedarray(env, napi_uint8_array, 0u, ab, 0u, &u8) != napi_ok) return nullptr;
    return u8;
  }

  const bool force_copy =
      global_stats().force_copy_external_buffers.load(std::memory_order_relaxed);
  if (buf.release != nullptr && !force_copy) {
    napi_finalize fin_cb = detail::lookup_static_finalizer(buf.release);
    void* fin_hint = buf.release_ctx;
    detail::OwnedBufBox* fallback_box = nullptr;
    if (fin_cb == nullptr) {
      fallback_box = new (std::nothrow) detail::OwnedBufBox{buf.release, buf.release_ctx};
      if (fallback_box != nullptr) {
        fin_cb = &detail::finalize_owned_buf_box;
        fin_hint = fallback_box;
      }
    }
    if (fin_cb != nullptr) {
      napi_value ab = nullptr;
      const napi_status st = napi_create_external_arraybuffer(
          env, const_cast<uint8_t*>(buf.ptr), buf.len, fin_cb, fin_hint, &ab);
      if (st == napi_ok) {
        napi_value u8 = nullptr;
        if (napi_create_typedarray(env, napi_uint8_array, buf.len, ab, 0u, &u8) == napi_ok) {
          global_stats().external_buffers_created.fetch_add(1u, std::memory_order_relaxed);
          return u8;
        }
        // `ab` already owns the finalizer; let GC release `buf`.
        global_stats().external_buffers_created.fetch_add(1u, std::memory_order_relaxed);
        return nullptr;
      }
      delete fallback_box;
      // Electron V8 sandbox (`napi_no_external_buffers_allowed`) or unsupported external buffer:
      // clear any exception and fall through to the single documented copy below.
      clear_pending_exception(env);
    }
  }

  // Fallback path (Electron V8 sandbox, forced-copy test mode, or borrowed slice):
  // single copy into a V8-owned ArrayBuffer, then release the native buffer immediately.
  OwnedBufGuard guard(buf);
  void* dst = nullptr;
  napi_value ab = nullptr;
  if (napi_create_arraybuffer(env, buf.len, &dst, &ab) != napi_ok) {
    return nullptr;
  }
  if (dst != nullptr && buf.len > 0u) {
    std::memcpy(dst, buf.ptr, buf.len);
  }
  napi_value u8 = nullptr;
  if (napi_create_typedarray(env, napi_uint8_array, buf.len, ab, 0u, &u8) != napi_ok) {
    return nullptr;
  }
  if (buf.release != nullptr) {
    global_stats().forced_copies.fetch_add(1u, std::memory_order_relaxed);
  }
  return u8;
}

/// Borrows raw bytes from any JS `TypedArray` (honoring `byteOffset`), `DataView`, or `ArrayBuffer`
/// with zero copies and zero allocations.
inline bool borrow_input_bytes(napi_env env, napi_value val, const uint8_t** out_ptr,
                               size_t* out_len) noexcept {
  bool is_typed = false;
  if (napi_is_typedarray(env, val, &is_typed) == napi_ok && is_typed) {
    napi_typedarray_type ta_type = napi_uint8_array;
    size_t elem_len = 0u;
    void* data = nullptr;
    if (napi_get_typedarray_info(env, val, &ta_type, &elem_len, &data, nullptr, nullptr) !=
        napi_ok) {
      return false;
    }
    size_t elem_size = 1u;
    switch (ta_type) {
      case napi_int8_array:
      case napi_uint8_array:
      case napi_uint8_clamped_array:
        elem_size = 1u;
        break;
      case napi_int16_array:
      case napi_uint16_array:
        elem_size = 2u;
        break;
      case napi_int32_array:
      case napi_uint32_array:
      case napi_float32_array:
        elem_size = 4u;
        break;
      case napi_float64_array:
      case napi_bigint64_array:
      case napi_biguint64_array:
        elem_size = 8u;
        break;
      default:
        // `napi_float16_array` (Node 24+) is 2 bytes per element.
        elem_size = 2u;
        break;
    }
    const size_t byte_len = elem_len * elem_size;
    *out_ptr = byte_len > 0u ? static_cast<const uint8_t*>(data) : nullptr;
    *out_len = byte_len;
    return true;
  }

  bool is_ab = false;
  if (napi_is_arraybuffer(env, val, &is_ab) == napi_ok && is_ab) {
    void* data = nullptr;
    size_t byte_len = 0u;
    if (napi_get_arraybuffer_info(env, val, &data, &byte_len) != napi_ok) {
      return false;
    }
    *out_ptr = byte_len > 0u ? static_cast<const uint8_t*>(data) : nullptr;
    *out_len = byte_len;
    return true;
  }

  bool is_dv = false;
  if (napi_is_dataview(env, val, &is_dv) == napi_ok && is_dv) {
    size_t byte_len = 0u;
    void* data = nullptr;
    if (napi_get_dataview_info(env, val, &byte_len, &data, nullptr, nullptr) != napi_ok) {
      return false;
    }
    *out_ptr = byte_len > 0u ? static_cast<const uint8_t*>(data) : nullptr;
    *out_len = byte_len;
    return true;
  }

  napi_throw_type_error(env, "ERR_INVALID_ARG_TYPE",
                        "Expected Uint8Array, TypedArray, DataView, or ArrayBuffer");
  return false;
}

inline bool get_u64_arg(napi_env env, napi_value val, uint64_t* out) noexcept {
  napi_valuetype ty = napi_undefined;
  if (napi_typeof(env, val, &ty) != napi_ok) return false;
  if (ty == napi_bigint) {
    bool lossless = false;
    if (napi_get_value_bigint_uint64(env, val, out, &lossless) != napi_ok) return false;
    return true;
  }
  if (ty == napi_number) {
    int64_t signed_val = 0;
    if (napi_get_value_int64(env, val, &signed_val) != napi_ok || signed_val < 0) return false;
    *out = static_cast<uint64_t>(signed_val);
    return true;
  }
  return false;
}

inline bool get_utf8_string(napi_env env, napi_value val, std::string* out) {
  size_t len = 0u;
  if (napi_get_value_string_utf8(env, val, nullptr, 0u, &len) != napi_ok) {
    return false;
  }
  out->assign(len, '\0');
  if (len > 0u) {
    size_t written = 0u;
    if (napi_get_value_string_utf8(env, val, out->data(), len + 1u, &written) != napi_ok) {
      return false;
    }
    out->resize(written);
  }
  return true;
}

inline void* open_dylib(const char* path, bool global_symbols, std::string* err_out) {
#if defined(_WIN32)
  (void)global_symbols;
  HMODULE mod = LoadLibraryA(path);
  if (mod == nullptr && err_out != nullptr) {
    *err_out = "LoadLibraryA failed with error " + std::to_string(GetLastError());
  }
  return static_cast<void*>(mod);
#else
  const int flags = RTLD_NOW | (global_symbols ? RTLD_GLOBAL : RTLD_LOCAL);
  void* mod = dlopen(path, flags);
  if (mod == nullptr && err_out != nullptr) {
    const char* msg = dlerror();
    *err_out = msg != nullptr ? std::string(msg) : std::string("dlopen failed");
  }
  return mod;
#endif
}

inline void* lookup_symbol(void* lib, const char* name) noexcept {
  if (lib == nullptr || name == nullptr) return nullptr;
#if defined(_WIN32)
  return reinterpret_cast<void*>(GetProcAddress(static_cast<HMODULE>(lib), name));
#else
  return dlsym(lib, name);
#endif
}

inline void close_dylib(void* lib) noexcept {
  if (lib == nullptr) return;
#if defined(_WIN32)
  FreeLibrary(static_cast<HMODULE>(lib));
#else
  dlclose(lib);
#endif
}

struct LoadedRuntime {
  void* lib = nullptr;
  const NvRuntimeApi* api = nullptr;
  RegisterWireBridgeFn register_wire_bridge = nullptr;
  NvHostInvokeCompleteFn owned_complete_trampoline = nullptr;
  NvHostEventCallbackFn owned_event_trampoline = nullptr;
  ReleaseBufFn release_buf = nullptr;
};

/// Process-wide cache of pinned `libnv_runtime` handles. Keeps `libnv_runtime` mapped for the
/// lifetime of the process so V8/JSC GC finalizers on external `ArrayBuffer`s (`NvOwnedBuf`) can
/// never invoke an unmapped release function after a session is disposed.
class RuntimeLibCache final {
 public:
  static RuntimeLibCache& global() noexcept {
    static auto* const inst = new RuntimeLibCache();
    return *inst;
  }

  bool open(const std::string& path, LoadedRuntime* out, std::string* err_out) {
    std::lock_guard<std::mutex> lock(mu_);
    if (const auto it = by_path_.find(path); it != by_path_.end()) {
      *out = it->second;
      return true;
    }
    void* lib = open_dylib(path.c_str(), /*global_symbols=*/true, err_out);
    if (lib == nullptr) return false;
    auto get_iface = reinterpret_cast<NvRuntimeGetInterfaceFn>(
        lookup_symbol(lib, "nv_runtime_get_interface"));
    if (get_iface == nullptr) {
      close_dylib(lib);
      if (err_out != nullptr) *err_out = "missing symbol nv_runtime_get_interface";
      return false;
    }
    const NvRuntimeApi* api = get_iface(NV_RUNTIME_ABI_VERSION);
    if (api == nullptr || nv_runtime_api_slots_complete(api) == 0 ||
        api->abi_version != NV_RUNTIME_ABI_VERSION ||
        api->struct_size != sizeof(NvRuntimeApi) ||
        api->schema_hash != NV_RUNTIME_SCHEMA_HASH) {
      close_dylib(lib);
      if (err_out != nullptr) *err_out = "NvRuntimeApi ABI version or schema hash mismatch";
      return false;
    }
    LoadedRuntime loaded{};
    loaded.lib = lib;
    loaded.api = api;
    loaded.register_wire_bridge = reinterpret_cast<RegisterWireBridgeFn>(
        lookup_symbol(lib, "nv_runtime_register_wire_bridge"));
    loaded.owned_complete_trampoline = reinterpret_cast<NvHostInvokeCompleteFn>(
        lookup_symbol(lib, "nv_runtime_owned_complete_trampoline"));
    loaded.owned_event_trampoline = reinterpret_cast<NvHostEventCallbackFn>(
        lookup_symbol(lib, "nv_runtime_owned_event_trampoline"));
    loaded.release_buf =
        reinterpret_cast<ReleaseBufFn>(lookup_symbol(lib, "nv_runtime_release_buf"));
    by_path_.emplace(path, loaded);
    *out = loaded;
    return true;
  }

 private:
  std::mutex mu_;
  std::unordered_map<std::string, LoadedRuntime> by_path_;
};

}  // namespace nv::napi_host
