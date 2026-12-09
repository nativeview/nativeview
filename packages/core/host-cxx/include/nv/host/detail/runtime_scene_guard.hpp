// NV host runtime: `RuntimeSceneGuard` RAII read guard and `NvRuntimeApi` slice/paragraph helpers.
//
// `RuntimeSceneGuard` pairs `scene_acquire` with automatic `scene_release` (and releases
// immediately if validation ever fails so reader locks can never leak). Borrowed resource bytes
// live until the guard releases.
#pragma once

#include <cmath>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>
#include <string_view>
#include <utility>

#include "../../generated/nv_runtime_abi.generated.h"
#include "../../generated/nv_tables.generated.h"
#include "../scene_reader.hpp"
#include "../xxh64.hpp"

namespace nv::host {

class RuntimeSession;

/// Canonical payload of one published resource (`Resource::encode` bytes; codec-less module
/// kinds are their exact wire bytes), borrowed from a `RuntimeSceneGuard`.
struct RuntimeResource {
  Key64 kind;
  std::span<const uint8_t> bytes;
};

/// `NvBufferSlice` as a span (empty for NULL / zero length).
[[nodiscard]] inline std::span<const uint8_t> buffer_span(NvBufferSlice s) noexcept {
  return s.ptr != nullptr && s.len > 0u ? std::span<const uint8_t>(s.ptr, s.len)
                                         : std::span<const uint8_t>();
}

/// Span as an `NvBufferSlice` (NULL pointer when empty).
[[nodiscard]] inline NvBufferSlice buffer_slice(std::span<const uint8_t> bytes) noexcept {
  return NvBufferSlice{bytes.empty() ? nullptr : bytes.data(), bytes.size()};
}

/// UTF-8 text as an `NvStrSlice` (NULL pointer when empty).
[[nodiscard]] inline NvStrSlice str_slice(std::string_view text) noexcept {
  return NvStrSlice{text.empty() ? nullptr : reinterpret_cast<const uint8_t*>(text.data()), text.size()};
}

/// `NvStrSlice` as UTF-8 text (empty for NULL).
[[nodiscard]] inline std::string_view str_view(NvStrSlice s) noexcept {
  return s.ptr != nullptr && s.len > 0u ? std::string_view(reinterpret_cast<const char*>(s.ptr), s.len)
                                        : std::string_view();
}

/// Extracts `run`'s UTF-8 slice from `paragraph` (empty if out of bounds).
[[nodiscard]] inline std::string_view run_text_view(const NvTextParagraphView& p, const NvTextRun& r) noexcept {
  const std::string_view full = str_view(p.text);
  if (r.text_off > full.size() || r.text_len > full.size() - r.text_off) return {};
  return full.substr(r.text_off, r.text_len);
}

/// Extracts `run`'s font-family list from `paragraph` (empty for host default UI font).
[[nodiscard]] inline std::string_view run_font_family_view(const NvTextParagraphView& p,
                                                           const NvTextRun& r) noexcept {
  const std::string_view slab = str_view(p.font_families_slab);
  if (r.font_family_off > slab.size() || r.font_family_len > slab.size() - r.font_family_off) return {};
  return slab.substr(r.font_family_off, r.font_family_len);
}

/// Builds a default single-run `NvTextRun` at `text_off`..`text_off + text_len` and `font_size` /
/// `font_weight` (host font, `normal` line height) for host measurer tests and single-run helpers.
[[nodiscard]] inline NvTextRun make_text_run(uint32_t text_off, uint32_t text_len, float font_size,
                                              uint16_t font_weight = 400u) noexcept {
  NvTextRun r{};
  r.text_off = text_off;
  r.text_len = text_len;
  r.color = 0xFF000000u;
  r.font_size = font_size;
  r.font_weight = font_weight;
  r.line_height_unit = NV_LINE_HEIGHT_AUTO;
  return r;
}

/// Builds a single-run `NvTextParagraphView` over `text`, caller-owned `run`, and optional
/// `font_family`. `run` is passed by pointer so temporary rvalues cannot dangle in `p.runs`.
[[nodiscard]] inline NvTextParagraphView make_single_run_paragraph(std::string_view text, const NvTextRun* run,
                                                                    std::string_view font_family = {}) noexcept {
  NvTextParagraphView p{};
  p.run_count = (text.empty() || run == nullptr) ? 0u : 1u;
  p.flags = NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB;
  p.text = str_slice(text);
  p.font_families_slab = str_slice(font_family);
  p.runs = p.run_count == 0u ? nullptr : run;
  return p;
}

/// Absolute line height in points (`0` for `normal`): points as is, percent as a multiplier of
/// `font_size` (CSS unit-less `line-height`). Hosts hand toolkits this absolute value: some
/// (GTK CSS) scale a unit-less factor by the font's natural line height instead of its size.
[[nodiscard]] inline double line_height_points(uint32_t unit, float value, float font_size) noexcept {
  if (!(value > 0.0f) || !std::isfinite(value)) return 0.0;
  if (unit == NV_LINE_HEIGHT_PERCENT) return static_cast<double>(value) / 100.0 * static_cast<double>(font_size);
  if (unit == NV_LINE_HEIGHT_POINTS) return static_cast<double>(value);
  return 0.0;
}

/// Move-only RAII read guard pairing `scene_acquire` with `scene_release`.
class RuntimeSceneGuard {
 public:
  RuntimeSceneGuard(const RuntimeSceneGuard&) = delete;
  RuntimeSceneGuard& operator=(const RuntimeSceneGuard&) = delete;

  RuntimeSceneGuard(RuntimeSceneGuard&& other) noexcept
      : api_(std::exchange(other.api_, nullptr)),
        handle_(std::exchange(other.handle_, nullptr)),
        raw_(std::exchange(other.raw_, NvSceneView{})),
        reader_(std::exchange(other.reader_, SceneReader{})) {}

  RuntimeSceneGuard& operator=(RuntimeSceneGuard&& other) noexcept {
    if (this != &other) {
      release();
      api_ = std::exchange(other.api_, nullptr);
      handle_ = std::exchange(other.handle_, nullptr);
      raw_ = std::exchange(other.raw_, NvSceneView{});
      reader_ = std::exchange(other.reader_, SceneReader{});
    }
    return *this;
  }

  ~RuntimeSceneGuard() noexcept { release(); }

  void release() noexcept {
    if (api_ != nullptr && handle_ != nullptr) {
      (void)api_->scene_release(handle_);
      api_ = nullptr;
      handle_ = nullptr;
    }
    raw_ = NvSceneView{};
    reader_ = SceneReader{};
  }

  [[nodiscard]] bool active() const noexcept { return handle_ != nullptr; }
  [[nodiscard]] const SceneReader& reader() const noexcept { return reader_; }
  [[nodiscard]] const SceneReader* operator->() const noexcept { return &reader_; }
  [[nodiscard]] const NvSceneView& raw() const noexcept { return raw_; }

  /// Published resource `id`, borrowed until this guard releases. `out_status` (optional) gets
  /// `NV_RUNTIME_NOT_FOUND` for stale / NONE ids and `NV_RUNTIME_INVALID_ARG` when inactive.
  [[nodiscard]] std::optional<RuntimeResource> resource(uint32_t id,
                                                        NvRuntimeStatus* out_status = nullptr) const noexcept {
    NvRuntimeStatus st = NV_RUNTIME_INVALID_ARG;
    uint64_t kind = 0u;
    NvBufferSlice payload{nullptr, 0u};
    if (active()) st = static_cast<NvRuntimeStatus>(api_->resource_payload(handle_, id, &kind, &payload));
    if (out_status != nullptr) *out_status = st;
    if (st != NV_RUNTIME_OK) return std::nullopt;
    return RuntimeResource{Key64{kind}, buffer_span(payload)};
  }

 private:
  friend class RuntimeSession;

  RuntimeSceneGuard(const NvRuntimeApi* api, NvRuntimeHandle handle,
                    const NvSceneView& raw, SceneReader reader) noexcept
      : api_(api), handle_(handle), raw_(raw), reader_(reader) {}

  const NvRuntimeApi* api_ = nullptr;
  NvRuntimeHandle handle_ = nullptr;
  NvSceneView raw_{};
  SceneReader reader_;
};

}  // namespace nv::host
