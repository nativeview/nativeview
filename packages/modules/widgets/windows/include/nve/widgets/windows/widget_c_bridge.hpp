// Injectable C++20 bridge over the stateless widget provider & scoped batch C ABI
// (`packages/modules/widgets/include/nve_widgets_scene.h`).
//
// Enforces two ownership invariants by construction:
// 1. Owned buffers (`get_timeline`, `dispatch_action`, `complete_http_action`, `list_config_options`)
//    are wrapped in move-only `OwnedWidgetBuffer` and released via `free_buffer`.
// 2. Borrowed resource slices (`batch_resource_payload`) are returned as `BorrowedResource` spans
//    valid ONLY until the next `render()` or `ScopedWidgetBatch` destruction and are NEVER passed
//    to `free_buffer`.
#pragma once

#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include <nve_widgets_scene.h>
#include <nve/host/wire_codec.hpp>
#include <nve/widgets/windows/detail/table_adapters.hpp>
#include <nve/widgets/windows/widget_codec.hpp>

namespace nve::widgets_windows {

/// Function-pointer dispatch table mirroring the 10 C ABI functions in `nve_widgets_scene.h`.
struct WidgetCApi {
  int32_t (*configure_container)(const char* container_dir) = nullptr;
  int32_t (*get_timeline)(const char* kind, uint8_t family, const uint8_t* cfg, uint32_t cfg_len,
                          NveBufferSlice* out_meta) = nullptr;
  int32_t (*dispatch_action)(const uint8_t* req_ptr, uint32_t req_len, NveBufferSlice* out_result) = nullptr;
  int32_t (*complete_http_action)(const uint8_t* resp_ptr, uint32_t resp_len, NveBufferSlice* out_result) = nullptr;
  int32_t (*list_config_options)(const char* kind, const char* query, NveBufferSlice* out_options) = nullptr;
  void (*free_buffer)(NveBufferSlice buf) = nullptr;
  NveWidgetBatch* (*batch_begin)(const char* kind, uint8_t family, const uint8_t* cfg, uint32_t cfg_len,
                                 int32_t* out_status) = nullptr;
  const NveSceneView* (*batch_render)(NveWidgetBatch* batch, int64_t effective_epoch_s, const uint8_t* state_ptr,
                                      uint32_t state_len, int32_t* out_status) = nullptr;
  int32_t (*batch_resource_payload)(const NveWidgetBatch* batch, uint32_t resource_id, uint64_t* out_kind,
                                    NveBufferSlice* out_payload) = nullptr;
  void (*batch_end)(NveWidgetBatch* batch) = nullptr;
};

/// Returns a `WidgetCApi` bound directly to the linked `extern "C"` symbols from
/// `nve_widgets_scene.h`. Templated so translation units using mock APIs need not link Rust.
template <int = 0>
[[nodiscard]] inline WidgetCApi linked_widget_c_api() noexcept {
  return WidgetCApi{
      &::nve_widget_configure_container,
      &::nve_widget_get_timeline,
      &::nve_widget_dispatch_action,
      &::nve_widget_complete_http_action,
      &::nve_widget_list_config_options,
      &::nve_widget_free_buffer,
      &::nve_widget_batch_begin,
      &::nve_widget_batch_render,
      &::nve_widget_batch_resource_payload,
      &::nve_widget_batch_end,
  };
}

/// Move-only RAII guard for heap-owned `NveBufferSlice`s returned by the stateless provider C ABI.
class OwnedWidgetBuffer final {
 public:
  OwnedWidgetBuffer() noexcept = default;
  OwnedWidgetBuffer(NveBufferSlice slice, void (*free_fn)(NveBufferSlice)) noexcept
      : slice_(slice), free_fn_(free_fn) {}

  OwnedWidgetBuffer(const OwnedWidgetBuffer&) = delete;
  OwnedWidgetBuffer& operator=(const OwnedWidgetBuffer&) = delete;

  OwnedWidgetBuffer(OwnedWidgetBuffer&& other) noexcept : slice_(other.slice_), free_fn_(other.free_fn_) {
    other.slice_ = NveBufferSlice{nullptr, 0u};
    other.free_fn_ = nullptr;
  }

  OwnedWidgetBuffer& operator=(OwnedWidgetBuffer&& other) noexcept {
    if (this != &other) {
      reset();
      slice_ = other.slice_;
      free_fn_ = other.free_fn_;
      other.slice_ = NveBufferSlice{nullptr, 0u};
      other.free_fn_ = nullptr;
    }
    return *this;
  }

  ~OwnedWidgetBuffer() noexcept { reset(); }

  void reset() noexcept {
    if (slice_.ptr != nullptr && free_fn_ != nullptr) {
      free_fn_(slice_);
    }
    slice_ = NveBufferSlice{nullptr, 0u};
    free_fn_ = nullptr;
  }

  [[nodiscard]] std::span<const uint8_t> bytes() const noexcept {
    return (slice_.ptr != nullptr && slice_.len > 0u) ? std::span<const uint8_t>(slice_.ptr, slice_.len)
                                                      : std::span<const uint8_t>{};
  }

 private:
  NveBufferSlice slice_{nullptr, 0u};
  void (*free_fn_)(NveBufferSlice) = nullptr;
};

/// Move-only thread-confined RAII guard around `NveWidgetBatch*`.
/// Guarantees `batch_end` runs on the same thread and borrowed resource lookups NEVER free slices.
class ScopedWidgetBatch final {
 public:
  ScopedWidgetBatch() noexcept = default;
  ScopedWidgetBatch(NveWidgetBatch* batch, const WidgetCApi* api) noexcept : batch_(batch), api_(api) {}

  ScopedWidgetBatch(const ScopedWidgetBatch&) = delete;
  ScopedWidgetBatch& operator=(const ScopedWidgetBatch&) = delete;

  ScopedWidgetBatch(ScopedWidgetBatch&& other) noexcept : batch_(other.batch_), api_(other.api_) {
    other.batch_ = nullptr;
    other.api_ = nullptr;
  }

  ScopedWidgetBatch& operator=(ScopedWidgetBatch&& other) noexcept {
    if (this != &other) {
      close();
      batch_ = other.batch_;
      api_ = other.api_;
      other.batch_ = nullptr;
      other.api_ = nullptr;
    }
    return *this;
  }

  ~ScopedWidgetBatch() noexcept { close(); }

  void close() noexcept {
    if (batch_ != nullptr && api_ != nullptr && api_->batch_end != nullptr) {
      api_->batch_end(batch_);
    }
    batch_ = nullptr;
    api_ = nullptr;
  }

  [[nodiscard]] explicit operator bool() const noexcept { return batch_ != nullptr && api_ != nullptr; }

  /// Renders one entry; returned pointer is BORROWED until the next `render()` or `close()`.
  [[nodiscard]] const NveSceneView* render(int64_t effective_epoch_s, std::span<const uint8_t> state_bytes,
                                           int32_t* out_status = nullptr) noexcept {
    if (batch_ == nullptr || api_ == nullptr || api_->batch_render == nullptr || state_bytes.size() > UINT32_MAX) {
      if (out_status != nullptr) *out_status = -1;
      return nullptr;
    }
    return api_->batch_render(batch_, effective_epoch_s, state_bytes.empty() ? nullptr : state_bytes.data(),
                              static_cast<uint32_t>(state_bytes.size()), out_status);
  }

  /// Looks up a BORROWED flat resource payload valid ONLY until the next `render()` or `close()`.
  /// Structurally NEVER passed to `free_buffer`.
  [[nodiscard]] std::optional<BorrowedResource> lookup_borrowed_resource(uint32_t resource_id) const noexcept {
    if (batch_ == nullptr || api_ == nullptr || api_->batch_resource_payload == nullptr || resource_id == 0u) {
      return std::nullopt;
    }
    uint64_t kind = 0u;
    NveBufferSlice slice{nullptr, 0u};
    const int32_t rc = api_->batch_resource_payload(batch_, resource_id, &kind, &slice);
    if (rc != 0) return std::nullopt;
    if (slice.len > 0u && slice.ptr == nullptr) return std::nullopt;
    return BorrowedResource{
        kind, slice.len > 0u ? std::span<const uint8_t>(slice.ptr, slice.len) : std::span<const uint8_t>{}};
  }

 private:
  NveWidgetBatch* batch_ = nullptr;
  const WidgetCApi* api_ = nullptr;
};

/// Typed C++20 facade over `WidgetCApi` decoding all `nve-codec` wire structures.
class WidgetCBridge final {
 public:
  explicit WidgetCBridge(WidgetCApi api) noexcept : api_(api) {}

  [[nodiscard]] const WidgetCApi& api() const noexcept { return api_; }

  [[nodiscard]] int32_t configure_container(const std::string& dir) const noexcept {
    if (api_.configure_container == nullptr) return -1;
    return api_.configure_container(dir.c_str());
  }

  [[nodiscard]] std::optional<WidgetTimelineMeta> get_timeline(const std::string& kind, WidgetFamily family,
                                                               std::span<const uint8_t> cfg,
                                                               int32_t* out_status = nullptr) const {
    if (api_.get_timeline == nullptr || cfg.size() > UINT32_MAX) {
      if (out_status != nullptr) *out_status = -1;
      return std::nullopt;
    }
    NveBufferSlice raw{nullptr, 0u};
    const int32_t rc = api_.get_timeline(kind.c_str(), static_cast<uint8_t>(family),
                                         cfg.empty() ? nullptr : cfg.data(), static_cast<uint32_t>(cfg.size()), &raw);
    OwnedWidgetBuffer guard(raw, api_.free_buffer);
    if (out_status != nullptr) *out_status = rc;
    if (rc != 0) return std::nullopt;
    return WidgetTimelineMeta::decode_exact(guard.bytes());
  }

  [[nodiscard]] std::optional<WidgetActionResult> dispatch_action(const WidgetActionRequest& req,
                                                                  int32_t* out_status = nullptr) const {
    if (api_.dispatch_action == nullptr) {
      if (out_status != nullptr) *out_status = -1;
      return std::nullopt;
    }
    host::WireWriter w;
    req.encode_wire(w);
    const auto bytes = w.bytes();
    if (!w.ok() || bytes.size() > UINT32_MAX) {
      if (out_status != nullptr) *out_status = -1;
      return std::nullopt;
    }
    NveBufferSlice raw{nullptr, 0u};
    const int32_t rc =
        api_.dispatch_action(bytes.empty() ? nullptr : bytes.data(), static_cast<uint32_t>(bytes.size()), &raw);
    OwnedWidgetBuffer guard(raw, api_.free_buffer);
    if (out_status != nullptr) *out_status = rc;
    if (rc != 0) return std::nullopt;
    return WidgetActionResult::decode_exact(guard.bytes());
  }

  [[nodiscard]] std::optional<WidgetActionResult> complete_http_action(const HttpActionCompletion& comp,
                                                                       int32_t* out_status = nullptr) const {
    if (api_.complete_http_action == nullptr) {
      if (out_status != nullptr) *out_status = -1;
      return std::nullopt;
    }
    host::WireWriter w;
    comp.encode_wire(w);
    const auto bytes = w.bytes();
    if (!w.ok() || bytes.size() > UINT32_MAX) {
      if (out_status != nullptr) *out_status = -1;
      return std::nullopt;
    }
    NveBufferSlice raw{nullptr, 0u};
    const int32_t rc = api_.complete_http_action(bytes.empty() ? nullptr : bytes.data(),
                                                 static_cast<uint32_t>(bytes.size()), &raw);
    OwnedWidgetBuffer guard(raw, api_.free_buffer);
    if (out_status != nullptr) *out_status = rc;
    if (rc != 0) return std::nullopt;
    return WidgetActionResult::decode_exact(guard.bytes());
  }

  [[nodiscard]] std::optional<std::vector<WidgetConfigOption>> list_config_options(
      const std::string& kind, const std::string& query = {}, int32_t* out_status = nullptr) const {
    if (api_.list_config_options == nullptr) {
      if (out_status != nullptr) *out_status = -1;
      return std::nullopt;
    }
    NveBufferSlice raw{nullptr, 0u};
    const int32_t rc =
        api_.list_config_options(kind.c_str(), query.empty() ? nullptr : query.c_str(), &raw);
    OwnedWidgetBuffer guard(raw, api_.free_buffer);
    if (out_status != nullptr) *out_status = rc;
    if (rc != 0) return std::nullopt;
    return decode_config_options_exact(guard.bytes());
  }

  [[nodiscard]] ScopedWidgetBatch begin_batch(const std::string& kind, WidgetFamily family,
                                              std::span<const uint8_t> cfg,
                                              int32_t* out_status = nullptr) const noexcept {
    if (api_.batch_begin == nullptr || cfg.size() > UINT32_MAX) {
      if (out_status != nullptr) *out_status = -1;
      return {};
    }
    NveWidgetBatch* batch =
        api_.batch_begin(kind.c_str(), static_cast<uint8_t>(family), cfg.empty() ? nullptr : cfg.data(),
                         static_cast<uint32_t>(cfg.size()), out_status);
    return ScopedWidgetBatch(batch, &api_);
  }

 private:
  WidgetCApi api_{};
};

}  // namespace nve::widgets_windows
