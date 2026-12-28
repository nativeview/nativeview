#pragma once

#include <dwrite.h>

#include <atomic>
#include <cmath>
#include <cstdint>

namespace nv::win {

/// Invisible DirectWrite `IDWriteInlineObject` reserving exact `(width, height, baseline)` for
/// an inline embedded widget box (`Display::InlineBlock` / `Display::InlineFlex`,
/// `NV_TEXT_RUN_FLAG_PLACEHOLDER`) inside a wrapping paragraph. `Draw` is a no-op because the
/// embedded widget node paints at its laid-out visual-tree coordinates.
class NvPlaceholderInlineObject final : public IDWriteInlineObject {
 public:
  NvPlaceholderInlineObject(float raw_w, float raw_h, uint8_t vertical_align) noexcept
      : width_(std::isfinite(raw_w) && raw_w > 0.0f ? raw_w : 0.0f),
        height_(std::isfinite(raw_h) && raw_h > 0.0f ? raw_h : 0.0f),
        baseline_(compute_baseline(height_, vertical_align)) {}

  HRESULT STDMETHODCALLTYPE QueryInterface(REFIID riid, void** ppv) override {
    if (ppv == nullptr) return E_POINTER;
    if (riid == __uuidof(IUnknown) || riid == __uuidof(IDWriteInlineObject)) {
      *ppv = static_cast<IDWriteInlineObject*>(this);
      AddRef();
      return S_OK;
    }
    *ppv = nullptr;
    return E_NOINTERFACE;
  }

  ULONG STDMETHODCALLTYPE AddRef() override { return refs_.fetch_add(1u, std::memory_order_relaxed) + 1u; }

  ULONG STDMETHODCALLTYPE Release() override {
    const ULONG next = refs_.fetch_sub(1u, std::memory_order_acq_rel) - 1u;
    if (next == 0u) delete this;
    return next;
  }

  HRESULT STDMETHODCALLTYPE Draw(void*, IDWriteTextRenderer*, FLOAT, FLOAT, BOOL, BOOL, IUnknown*) override {
    return S_OK;
  }

  HRESULT STDMETHODCALLTYPE GetMetrics(DWRITE_INLINE_OBJECT_METRICS* metrics) override {
    if (metrics == nullptr) return E_POINTER;
    metrics->width = width_;
    metrics->height = height_;
    metrics->baseline = baseline_;
    metrics->supportsSideways = FALSE;
    return S_OK;
  }

  HRESULT STDMETHODCALLTYPE GetOverhangMetrics(DWRITE_OVERHANG_METRICS* overhangs) override {
    if (overhangs == nullptr) return E_POINTER;
    *overhangs = DWRITE_OVERHANG_METRICS{0.0f, 0.0f, 0.0f, 0.0f};
    return S_OK;
  }

  HRESULT STDMETHODCALLTYPE GetBreakConditions(DWRITE_BREAK_CONDITION* before, DWRITE_BREAK_CONDITION* after) override {
    if (before != nullptr) *before = DWRITE_BREAK_CONDITION_NEUTRAL;
    if (after != nullptr) *after = DWRITE_BREAK_CONDITION_NEUTRAL;
    return S_OK;
  }

  static float compute_baseline(float h, uint8_t va) noexcept {
    switch (va) {
      case 2u: return h * 0.65f;                    // Middle
      case 3u: case 4u: case 7u: return h * 0.80f;  // Bottom / Sub / TextBottom
      case 1u: case 5u: case 6u: return h * 0.85f;  // Top / Super / TextTop
      default: return h;                            // Baseline
    }
  }

 private:
  std::atomic<ULONG> refs_{1u};
  float width_;
  float height_;
  float baseline_;
};

}  // namespace nv::win
