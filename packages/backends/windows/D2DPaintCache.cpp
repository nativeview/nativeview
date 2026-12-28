// `D2DPaintCache`: one render target's device resources (DirectWrite layouts, brushes) and the
// Direct2D effect graphs of CSS `filter` / `backdrop-filter` stage chains. Box shadows live in
// `D2DShadow.cpp`.
//
// Filter stages (lowered in core, `nv/host/filter_stages.hpp`) map to built-in effects, chained
// input to output and cached per node until the stages change:
//   Blur             GaussianBlur (SOFT borders for content, HARD for backdrops)
//   Matrix           ColorMatrix (premultiplied mode un-premultiplies first; output clamped)
//   DropShadow       [Morphology spread] -> Shadow -> 2D affine offset, Composite under the input
//   Morphology       Morphology (kernel 2r + 1)
//   DirectionalBlur  DirectionalBlur
// A backdrop chain starts with a Crop to the node's box, so edge pixels clamp like Skia's.
#include <nv/windows/d2d_internal.hpp>

#include <d2d1effects.h>

#include <algorithm>
#include <bit>
#include <cmath>
#include <ranges>

namespace nv::win {

using d2d_internal::to_d2d;
using Microsoft::WRL::ComPtr;

namespace {

/// Direct2D's Gaussian deviation ends at 250 DIPs; the morphology kernel at 100.
constexpr float kMaxSigma = 250.0f;
/// Graphs per node and filter kind drawn in one frame (main pass plus nested backdrop replays).
constexpr size_t kMaxFilterUses = 8u;
constexpr float kMaxKernel = 100.0f;

/// `2r + 1` (a radius `r` window on each side), within Direct2D's kernel range.
UINT32 kernel(float radius) noexcept {
  return static_cast<UINT32>(std::clamp(2.0f * std::round(std::fabs(radius)) + 1.0f, 1.0f, kMaxKernel - 1.0f));
}

/// The 4x5 row-major stage matrix (`out = M * [r g b a 1]`) as Direct2D's 5x4 (`out = in * M`).
D2D1_MATRIX_5X4_F matrix_5x4(const host::FilterStage& s) noexcept {
  D2D1_MATRIX_5X4_F m{};
  for (int out = 0; out < 4; ++out) {
    for (int in = 0; in < 5; ++in) m.m[in][out] = s.f[static_cast<size_t>(out * 5 + in)];
  }
  return m;
}

}  // namespace

ID2D1DeviceContext* D2DPaintCache::begin_recording(ID2D1DeviceContext* dc, uint32_t depth) {
  if (dc == nullptr || depth >= 16u) return nullptr;
  if (recorders_.size() <= depth) {
    recorders_.resize(depth + 1u);
    recording_.resize(depth + 1u);
  }
  ComPtr<ID2D1DeviceContext>& rec = recorders_[depth];
  if (!rec) {
    ComPtr<ID2D1Device> device;
    dc->GetDevice(&device);
    if (!device || FAILED(device->CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE, &rec))) return nullptr;
  }
  ComPtr<ID2D1CommandList> list;
  if (FAILED(rec->CreateCommandList(&list))) return nullptr;
  FLOAT dpi_x = 96.0f, dpi_y = 96.0f;
  dc->GetDpi(&dpi_x, &dpi_y);
  rec->SetDpi(dpi_x, dpi_y);  // effects resolve DIPs to pixels like the target they land on
  rec->SetTarget(list.Get());
  rec->BeginDraw();
  rec->SetTransform(D2D1::Matrix3x2F::Identity());
  rec->SetAntialiasMode(dc->GetAntialiasMode());
  rec->SetTextAntialiasMode(dc->GetTextAntialiasMode());
  recording_[depth] = std::move(list);
  return rec.Get();
}

ComPtr<ID2D1CommandList> D2DPaintCache::end_recording(uint32_t depth) {
  if (depth >= recorders_.size() || !recorders_[depth] || !recording_[depth]) return nullptr;
  ID2D1DeviceContext* rec = recorders_[depth].Get();
  ComPtr<ID2D1CommandList> list = std::move(recording_[depth]);
  const HRESULT drawn = rec->EndDraw();
  rec->SetTarget(nullptr);
  if (FAILED(drawn) || FAILED(list->Close())) return nullptr;
  return list;
}

ID2D1Image* D2DPaintCache::filter_output(ID2D1DeviceContext* dc, uint32_t node, bool backdrop,
                                         std::span<const host::FilterStage> stages, ID2D1Image* input,
                                         const Rect* crop) {
  if (dc == nullptr || input == nullptr || stages.empty()) return nullptr;
  NodeFilters& nf = filters_[node];
  FilterUses& uses = backdrop ? nf.backdrop : nf.content;
  std::vector<FilterGraph>& pool = uses.graphs;
  // An unused graph: built for `dc` and these stages, else one on `dc` to rebuild, else a new one
  // (past the cap: the next unused one, rebuilt).
  const auto unused = std::views::iota(uses.used, pool.size());
  auto pick = std::ranges::find_if(unused, [&](size_t i) {
    return pool[i].owner == dc && pool[i].output && std::ranges::equal(pool[i].stages, stages);
  });
  if (pick == unused.end()) pick = std::ranges::find_if(unused, [&](size_t i) { return pool[i].owner == dc; });
  size_t at = pick != unused.end() ? *pick : pool.size();
  if (at == pool.size()) {
    if (pool.size() < kMaxFilterUses) {
      pool.emplace_back();
    } else if (uses.used < pool.size()) {
      at = uses.used;
    } else {
      return nullptr;  // drawn kMaxFilterUses times this frame already
    }
  }
  std::swap(pool[uses.used], pool[at]);
  FilterGraph& g = pool[uses.used++];
  if (g.owner != dc || !std::ranges::equal(g.stages, stages) || !g.output) {
    g = FilterGraph{};
    const D2D1_BORDER_MODE border = backdrop ? D2D1_BORDER_MODE_HARD : D2D1_BORDER_MODE_SOFT;
    ComPtr<ID2D1Effect> last;  // null: the chain's source
    bool ok = true;
    const auto make = [&](REFCLSID id) {
      ComPtr<ID2D1Effect> e;
      if (FAILED(dc->CreateEffect(id, &e))) ok = false;
      else g.effects.push_back(e);
      return e;
    };
    const auto feed = [&](ID2D1Effect* e, UINT32 slot, ID2D1Effect* from) {
      if (from != nullptr) e->SetInputEffect(slot, from);
      else g.inputs.emplace_back(e, slot);
    };
    if (backdrop) {
      if (const ComPtr<ID2D1Effect> c = make(CLSID_D2D1Crop)) {
        ok = ok && SUCCEEDED(c->SetValue(D2D1_CROP_PROP_BORDER_MODE, D2D1_BORDER_MODE_HARD));
        g.inputs.emplace_back(c.Get(), 0u);
        g.crop = c.Get();
        last = c;
      }
    }
    for (const host::FilterStage& s : stages) {
      if (!ok) break;
      ComPtr<ID2D1Effect> next;
      switch (s.kind) {
        case NV_FILTER_STAGE_BLUR:
          if ((next = make(CLSID_D2D1GaussianBlur))) {
            ok = SUCCEEDED(next->SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION, std::min(s.f[0], kMaxSigma))) &&
                 SUCCEEDED(next->SetValue(D2D1_GAUSSIANBLUR_PROP_BORDER_MODE, border));
            feed(next.Get(), 0u, last.Get());
          }
          break;
        case NV_FILTER_STAGE_MATRIX:
          if ((next = make(CLSID_D2D1ColorMatrix))) {
            ok = SUCCEEDED(next->SetValue(D2D1_COLORMATRIX_PROP_COLOR_MATRIX, matrix_5x4(s))) &&
                 SUCCEEDED(next->SetValue(D2D1_COLORMATRIX_PROP_ALPHA_MODE, D2D1_COLORMATRIX_ALPHA_MODE_PREMULTIPLIED)) &&
                 SUCCEEDED(next->SetValue(D2D1_COLORMATRIX_PROP_CLAMP_OUTPUT, TRUE));
            feed(next.Get(), 0u, last.Get());
          }
          break;
        case NV_FILTER_STAGE_MORPHOLOGY:
          if ((next = make(CLSID_D2D1Morphology))) {
            ok = SUCCEEDED(next->SetValue(D2D1_MORPHOLOGY_PROP_MODE, s.f[0] != 0.0f ? D2D1_MORPHOLOGY_MODE_ERODE
                                                                                     : D2D1_MORPHOLOGY_MODE_DILATE)) &&
                 SUCCEEDED(next->SetValue(D2D1_MORPHOLOGY_PROP_WIDTH, kernel(s.f[1]))) &&
                 SUCCEEDED(next->SetValue(D2D1_MORPHOLOGY_PROP_HEIGHT, kernel(s.f[2])));
            feed(next.Get(), 0u, last.Get());
          }
          break;
        case NV_FILTER_STAGE_DIRECTIONAL_BLUR:
          if ((next = make(CLSID_D2D1DirectionalBlur))) {
            // Direct2D measures the angle counterclockwise on screen; stages clockwise (y down).
            ok = SUCCEEDED(next->SetValue(D2D1_DIRECTIONALBLUR_PROP_STANDARD_DEVIATION, std::min(s.f[0], kMaxSigma))) &&
                 SUCCEEDED(next->SetValue(D2D1_DIRECTIONALBLUR_PROP_ANGLE, -s.f[1])) &&
                 SUCCEEDED(next->SetValue(D2D1_DIRECTIONALBLUR_PROP_BORDER_MODE, border));
            feed(next.Get(), 0u, last.Get());
          }
          break;
        case NV_FILTER_STAGE_DROP_SHADOW: {
          // The (spread) silhouette, blurred and tinted, offset, then the input over it.
          ComPtr<ID2D1Effect> silhouette;
          if (s.f[3] != 0.0f && (silhouette = make(CLSID_D2D1Morphology))) {
            ok = SUCCEEDED(silhouette->SetValue(D2D1_MORPHOLOGY_PROP_MODE, s.f[3] > 0.0f ? D2D1_MORPHOLOGY_MODE_DILATE
                                                                                          : D2D1_MORPHOLOGY_MODE_ERODE)) &&
                 SUCCEEDED(silhouette->SetValue(D2D1_MORPHOLOGY_PROP_WIDTH, kernel(s.f[3]))) &&
                 SUCCEEDED(silhouette->SetValue(D2D1_MORPHOLOGY_PROP_HEIGHT, kernel(s.f[3])));
            feed(silhouette.Get(), 0u, last.Get());
          }
          const ComPtr<ID2D1Effect> shadow = make(CLSID_D2D1Shadow);
          const ComPtr<ID2D1Effect> offset = make(CLSID_D2D12DAffineTransform);
          next = make(CLSID_D2D1Composite);
          const D2D1_COLOR_F color = to_d2d(s.color);
          if (!ok || !shadow || !offset || !next) break;
          ok = SUCCEEDED(shadow->SetValue(D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION, std::min(s.f[2], kMaxSigma))) &&
               SUCCEEDED(shadow->SetValue(D2D1_SHADOW_PROP_COLOR, D2D1::Vector4F(color.r, color.g, color.b, color.a))) &&
               SUCCEEDED(offset->SetValue(D2D1_2DAFFINETRANSFORM_PROP_TRANSFORM_MATRIX,
                                          D2D1::Matrix3x2F::Translation(s.f[0], s.f[1])));
          feed(shadow.Get(), 0u, silhouette ? silhouette.Get() : last.Get());
          offset->SetInputEffect(0, shadow.Get());
          next->SetInputEffect(0, offset.Get());  // Composite: input 0 is the destination (under)
          feed(next.Get(), 1u, last.Get());
          break;
        }
        default: break;
      }
      if (next) last = next;
    }
    if (!ok || !last || (g.inputs.empty() && !backdrop)) {
      g = FilterGraph{};
      return nullptr;
    }
    g.stages.assign(stages.begin(), stages.end());
    g.owner = dc;
    last->GetOutput(&g.output);
  }
  if (g.crop != nullptr && crop != nullptr) {
    (void)g.crop->SetValue(D2D1_CROP_PROP_RECT, D2D1::Vector4F(crop->x, crop->y, crop->right(), crop->bottom()));
  }
  for (const auto& [effect, slot] : g.inputs) effect->SetInput(slot, input);
  return g.output.Get();
}

void D2DPaintCache::end_frame() noexcept {
  for (auto& [node, nf] : filters_) {
    for (FilterUses* uses : {&nf.content, &nf.backdrop}) {
      for (size_t i = 0; i < uses->used; ++i) {
        for (const auto& [effect, slot] : uses->graphs[i].inputs) effect->SetInput(slot, nullptr);
      }
      uses->used = 0u;
    }
  }
}

void D2DPaintCache::release() noexcept {
  for (auto& [key, br] : run_brushes_) {
    if (br != nullptr) br->Release();
  }
  run_brushes_.clear();
  for (auto& [id, l] : layouts_) l.layout->Release();
  layouts_.clear();
  shadows_.clear();
  filters_.clear();
  recording_.clear();
  recorders_.clear();
  recorder_brush_.Reset();
  recorder_.Reset();
  dot_stroke_.Reset();
  dash_stroke_.Reset();
  for (auto& s : border_strokes_) s.Reset();
  custom_strokes_.clear();
  mask_bitmaps_.clear();
  conic_wedge_opaque_.Reset();
  conic_wedge_alpha_.Reset();
  target_ = nullptr;
}

void D2DPaintCache::bind_target(ID2D1RenderTarget* rt) noexcept {
  if (rt == target_) return;  // target-owned resources belong to one render target
  for (auto& [key, br] : run_brushes_) {
    if (br != nullptr) br->Release();
  }
  run_brushes_.clear();
  mask_bitmaps_.clear();
  shadows_.clear();  // effects and command lists belong to the target's device
  filters_.clear();
  recording_.clear();
  recorders_.clear();
  recorder_brush_.Reset();
  recorder_.Reset();
  target_ = rt;
}

IDWriteTextLayout* D2DPaintCache::layout(const DirectWriteTextMeasurer& m, uint32_t node, std::string_view text,
                                         const TextPaint& style, float width, float height,
                                         std::span<const WinTextRun> runs) {
  auto it = layouts_.find(node);
  if (it != layouts_.end() && it->second.width == width && it->second.height == height && it->second.text == text &&
      it->second.style == style && std::ranges::equal(it->second.runs, runs)) {
    return it->second.layout;
  }
  IDWriteTextLayout* fresh = m.create_layout(text, style, width, height);
  if (fresh != nullptr && !runs.empty()) m.apply_owned_runs(fresh, text, runs);
  if (it != layouts_.end()) {
    it->second.layout->Release();
    layouts_.erase(it);
  }
  if (fresh == nullptr) return nullptr;
  layouts_.emplace(node, Layout{fresh, std::string(text), style, std::vector<WinTextRun>(runs.begin(), runs.end()),
                                width, height});
  return fresh;
}

ID2D1SolidColorBrush* D2DPaintCache::solid_brush(ID2D1RenderTarget* rt, uint32_t rgba, float alpha) {
  if (rt == nullptr) return nullptr;
  bind_target(rt);
  const float clamped_alpha = std::clamp(alpha, 0.0f, 1.0f);
  const uint32_t scaled_a =
      static_cast<uint32_t>(std::lround(static_cast<float>((rgba >> 24u) & 0xFFu) * clamped_alpha)) & 0xFFu;
  const uint32_t key = (rgba & 0x00FFFFFFu) | (scaled_a << 24u);
  if (const auto it = run_brushes_.find(key); it != run_brushes_.end()) return it->second;
  if (run_brushes_.size() >= 256u) {
    for (auto& [k, br] : run_brushes_) {
      if (br != nullptr) br->Release();
    }
    run_brushes_.clear();
  }
  ID2D1SolidColorBrush* br = nullptr;
  if (FAILED(rt->CreateSolidColorBrush(d2d_internal::to_d2d(rgba, clamped_alpha), &br)) || br == nullptr) {
    return nullptr;
  }
  run_brushes_.emplace(key, br);
  return br;
}

void D2DPaintCache::prune(const NvWinVisualTree& tree) {
  for (auto it = layouts_.begin(); it != layouts_.end();) {
    if (tree.find(it->first) == nullptr) {
      it->second.layout->Release();
      it = layouts_.erase(it);
    } else {
      ++it;
    }
  }
  const auto gone = [&tree](const auto& entry) { return tree.find(entry.first) == nullptr; };
  std::erase_if(shadows_, gone);
  std::erase_if(filters_, gone);
}

ID2D1StrokeStyle* D2DPaintCache::decoration_stroke(ID2D1Factory* factory, bool dotted) noexcept {
  auto& slot = dotted ? dot_stroke_ : dash_stroke_;
  if (slot || factory == nullptr) return slot.Get();
  const D2D1_DASH_STYLE ds = dotted ? D2D1_DASH_STYLE_DOT : D2D1_DASH_STYLE_DASH;
  if (FAILED(factory->CreateStrokeStyle(
          D2D1::StrokeStyleProperties(D2D1_CAP_STYLE_FLAT, D2D1_CAP_STYLE_FLAT, D2D1_CAP_STYLE_ROUND,
                                      D2D1_LINE_JOIN_MITER, 10.0f, ds, 0.0f),
          nullptr, 0u, &slot))) {
    slot.Reset();
  }
  return slot.Get();
}

ID2D1StrokeStyle* D2DPaintCache::border_stroke(ID2D1Factory* factory, uint8_t style, bool round_join) noexcept {
  if (factory == nullptr) return nullptr;
  const bool is_dashed = style == NV_BORDER_STYLE_DASHED;
  const bool is_dotted = style == NV_BORDER_STYLE_DOTTED;
  if (!is_dashed && !is_dotted && !round_join) return nullptr;
  const size_t idx = (round_join ? 3u : 0u) + (is_dashed ? 1u : (is_dotted ? 2u : 0u));
  auto& slot = border_strokes_[idx];
  if (slot) return slot.Get();
  const D2D1_LINE_JOIN join = round_join ? D2D1_LINE_JOIN_ROUND : D2D1_LINE_JOIN_MITER;
  if (is_dashed || is_dotted) {
    // D2D scales custom dashes by strokeWidth: `{3, 2}` for dashed, `{0.002, 2}` + Round cap for dotted.
    const float dashes[2] = {is_dotted ? 0.002f : 3.0f, 2.0f};
    const D2D1_CAP_STYLE cap = is_dotted ? D2D1_CAP_STYLE_ROUND : D2D1_CAP_STYLE_FLAT;
    const D2D1_STROKE_STYLE_PROPERTIES props =
        D2D1::StrokeStyleProperties(cap, cap, cap, join, 10.0f, D2D1_DASH_STYLE_CUSTOM, 0.0f);
    if (FAILED(factory->CreateStrokeStyle(props, dashes, 2u, &slot))) slot.Reset();
  } else {
    const D2D1_STROKE_STYLE_PROPERTIES props =
        D2D1::StrokeStyleProperties(D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, join);
    if (FAILED(factory->CreateStrokeStyle(props, nullptr, 0u, &slot))) slot.Reset();
  }
  return slot.Get();
}

ID2D1StrokeStyle* D2DPaintCache::border_stroke(ID2D1Factory* factory, uint8_t style, float stroke_width,
                                               float perimeter, bool has_dash, const host::DashPattern& dash,
                                               bool round_join, float render_stroke_width) noexcept {
  if (factory == nullptr) return nullptr;
  if (style != NV_BORDER_STYLE_DASHED && style != NV_BORDER_STYLE_DOTTED) {
    return round_join ? border_stroke(factory, style, true) : nullptr;
  }
  const auto resolved = host::resolve_dash_with_dot_eps(style, stroke_width, perimeter, has_dash, dash);
  if (!resolved) return round_join ? border_stroke(factory, NV_BORDER_STYLE_SOLID, true) : nullptr;
  const float rw = render_stroke_width > 0.0f ? render_stroke_width : stroke_width;
  const float denom = std::max(rw, 1e-3f);
  // Direct2D multiplies custom `dashes[]` entries by the actual `DrawGeometry` strokeWidth (`rw`).
  const float dashes[2] = {resolved->on / denom, resolved->off / denom};
  const CustomStrokeKey key{std::bit_cast<uint32_t>(dashes[0]), std::bit_cast<uint32_t>(dashes[1]),
                            resolved->cap, round_join};
  for (size_t i = 0u; i < custom_strokes_.size(); ++i) {
    if (custom_strokes_[i].key == key) {
      if (i != 0u) {
        std::rotate(custom_strokes_.begin(), custom_strokes_.begin() + static_cast<ptrdiff_t>(i),
                    custom_strokes_.begin() + static_cast<ptrdiff_t>(i + 1u));
      }
      return custom_strokes_[0].stroke.Get();
    }
  }
  const D2D1_CAP_STYLE cap = resolved->cap == NV_STROKE_CAP_ROUND    ? D2D1_CAP_STYLE_ROUND
                             : resolved->cap == NV_STROKE_CAP_SQUARE ? D2D1_CAP_STYLE_SQUARE
                                                                     : D2D1_CAP_STYLE_FLAT;
  const D2D1_LINE_JOIN join = round_join ? D2D1_LINE_JOIN_ROUND : D2D1_LINE_JOIN_MITER;
  const D2D1_STROKE_STYLE_PROPERTIES props =
      D2D1::StrokeStyleProperties(cap, cap, cap, join, 10.0f, D2D1_DASH_STYLE_CUSTOM, 0.0f);
  ComPtr<ID2D1StrokeStyle> created;
  if (FAILED(factory->CreateStrokeStyle(props, dashes, 2u, &created)) || !created) return nullptr;
  constexpr size_t kMaxCustomStrokes = 64u;
  if (custom_strokes_.size() >= kMaxCustomStrokes) custom_strokes_.pop_back();
  custom_strokes_.insert(custom_strokes_.begin(), CustomStrokeEntry{key, created});
  return created.Get();
}

ID2D1Bitmap* D2DPaintCache::cached_mask_bitmap(ID2D1RenderTarget* rt, std::string_view uri, bool& hit) noexcept {
  bind_target(rt);
  for (size_t i = 0u; i < mask_bitmaps_.size(); ++i) {
    if (mask_bitmaps_[i].uri == uri) {
      if (i != 0u) {
        std::rotate(mask_bitmaps_.begin(), mask_bitmaps_.begin() + static_cast<ptrdiff_t>(i),
                    mask_bitmaps_.begin() + static_cast<ptrdiff_t>(i + 1u));
      }
      hit = true;
      return mask_bitmaps_[0].bitmap.Get();
    }
  }
  hit = false;
  return nullptr;
}

void D2DPaintCache::store_mask_bitmap(ID2D1RenderTarget* rt, std::string_view uri, ID2D1Bitmap* bmp) {
  bind_target(rt);
  constexpr size_t kMaxMaskBitmaps = 32u;
  if (mask_bitmaps_.size() >= kMaxMaskBitmaps) mask_bitmaps_.pop_back();
  mask_bitmaps_.insert(mask_bitmaps_.begin(), MaskBitmapEntry{std::string(uri), bmp});
}

ID2D1PathGeometry* D2DPaintCache::conic_wedge(ID2D1Factory* factory, bool opaque) noexcept {
  auto& slot = opaque ? conic_wedge_opaque_ : conic_wedge_alpha_;
  if (slot || factory == nullptr) return slot.Get();
  constexpr float kStep = (2.0f * 3.14159265358979323846f) / 72.0f;
  const float angle = opaque ? (kStep + 0.004f) : kStep;
  Microsoft::WRL::ComPtr<ID2D1PathGeometry> g;
  Microsoft::WRL::ComPtr<ID2D1GeometrySink> sink;
  if (SUCCEEDED(factory->CreatePathGeometry(&g)) && SUCCEEDED(g->Open(&sink))) {
    sink->BeginFigure(D2D1::Point2F(0.0f, 0.0f), D2D1_FIGURE_BEGIN_FILLED);
    sink->AddLine(D2D1::Point2F(1.0f, 0.0f));
    sink->AddLine(D2D1::Point2F(std::cos(angle), std::sin(angle)));
    sink->EndFigure(D2D1_FIGURE_END_CLOSED);
    if (SUCCEEDED(sink->Close())) slot = std::move(g);
  }
  return slot.Get();
}

void D2DPaintCache::draw_3d_transform(ID2D1DeviceContext* dc, ID2D1CommandList* list, const host::Mat4& mat) {
  if (dc == nullptr || list == nullptr) return;
  ComPtr<ID2D1Effect> fx;
  if (FAILED(dc->CreateEffect(CLSID_D2D13DTransform, &fx)) || !fx) return;
  fx->SetInput(0, list);
  D2D1_MATRIX_4X4_F m{};
  std::memcpy(m.m, mat.m.data(), sizeof(m.m));
  // Windows SDK `d2d1effects.h` ordinals (missing in MinGW headers):
  // D2D1_3DTRANSFORM_PROP_INTERPOLATION_MODE = 0, D2D1_3DTRANSFORM_PROP_TRANSFORM_MATRIX = 2,
  // D2D1_3DTRANSFORM_INTERPOLATION_MODE_LINEAR = 1.
  constexpr UINT32 kPropInterpolationMode = 0u;
  constexpr UINT32 kPropTransformMatrix = 2u;
  constexpr UINT32 kInterpLinear = 1u;
  (void)fx->SetValue(kPropTransformMatrix, m);
  (void)fx->SetValue(kPropInterpolationMode, kInterpLinear);
  dc->DrawImage(fx.Get(), nullptr, nullptr, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
}

namespace d2d_internal {

void draw_text_highlights(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, IDWriteTextLayout* layout,
                          const WinNodeVisual& n, const Rect& r, bool clip,
                          std::vector<std::pair<host::SelectionHandleGeom, uint32_t>>& handles) {
  if (rt == nullptr || brush == nullptr || layout == nullptr ||
      (n.highlights.empty() && !n.live_selection.has_value())) {
    return;
  }
  thread_local std::vector<DWRITE_HIT_TEST_METRICS> metrics;
  thread_local std::vector<host::HighlightRect> rects;
  metrics.clear();
  rects.clear();
  bool clipped = false;
  auto emit_span = [&](const host::TextHighlightSpan& hl) {
    if (hl.start_byte >= hl.end_byte) return;
    const UINT32 u16_s = host::utf8_byte_to_utf16_index(n.text, hl.start_byte);
    const UINT32 u16_e = host::utf8_byte_to_utf16_index(n.text, hl.end_byte);
    if (u16_s >= u16_e) return;
    UINT32 count = 0u;
    const HRESULT probe = layout->HitTestTextRange(u16_s, u16_e - u16_s, r.x, r.y, nullptr, 0u, &count);
    if (!((probe == HRESULT_FROM_WIN32(ERROR_INSUFFICIENT_BUFFER) || SUCCEEDED(probe)) && count > 0u)) return;
    metrics.resize(count);
    if (FAILED(layout->HitTestTextRange(u16_s, u16_e - u16_s, r.x, r.y, metrics.data(), count, &count)) || count == 0u) {
      return;
    }
    metrics.resize(count);
    if (!clipped && clip) {
      rt->PushAxisAlignedClip(to_d2d(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
      clipped = true;
    }
    const bool dark = n.dark_scheme || hl.is_dark();
    brush->SetColor(to_d2d(host::resolve_highlight_color(hl.kind, hl.color, dark)));
    rects.clear();
    for (const auto& hm : metrics) {
      const float w = hm.width > 0.0f ? hm.width : std::max(1.0f, hm.height * 0.25f);
      if (hm.height > 0.0f) {
        rt->FillRectangle(D2D1::RectF(hm.left, hm.top, hm.left + w, hm.top + hm.height), brush);
        rects.push_back(host::HighlightRect{hm.left, hm.top, w, hm.height});
      }
    }
    FLOAT sx = 0.0f, sy = 0.0f, ex = 0.0f, ey = 0.0f;
    DWRITE_HIT_TEST_METRICS shm{}, ehm{};
    const bool got_s = hl.show_start_handle() && SUCCEEDED(layout->HitTestTextPosition(u16_s, FALSE, &sx, &sy, &shm));
    const bool got_e = hl.show_end_handle() && u16_e > 0u && SUCCEEDED(layout->HitTestTextPosition(u16_e - 1u, TRUE, &ex, &ey, &ehm));
    const host::SelectionHandles sh =
        (got_s || got_e)
            ? host::compute_selection_handles_at(r.x + sx, r.y + shm.top, r.y + shm.top + shm.height,
                                                 (shm.bidiLevel & 1u) != 0u, r.x + ex, r.y + ehm.top,
                                                 r.y + ehm.top + ehm.height, (ehm.bidiLevel & 1u) != 0u, got_s, got_e)
            : host::compute_selection_handles(rects, (metrics.front().bidiLevel & 1u) != 0u,
                                              (metrics.back().bidiLevel & 1u) != 0u, hl.show_start_handle(),
                                              hl.show_end_handle());
    const uint32_t hcol = host::selection_handle_color(dark);
    if (sh.has_start) handles.emplace_back(sh.start, hcol);
    if (sh.has_end) handles.emplace_back(sh.end, hcol);
  };
  for (const uint8_t pass : {host::kTextHighlightKindFindPassive, host::kTextHighlightKindFindActive,
                             host::kTextHighlightKindSelection}) {
    for (const host::TextHighlightSpan& hl : n.highlights) {
      if (hl.kind == pass) emit_span(hl);
    }
    if (n.live_selection.has_value() && n.live_selection->kind == pass) emit_span(*n.live_selection);
  }
  if (clipped) rt->PopAxisAlignedClip();
}

void draw_selection_handles(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush,
                            std::span<const std::pair<host::SelectionHandleGeom, uint32_t>> handles) {
  if (rt == nullptr || brush == nullptr) return;
  for (const auto& [h, col] : handles) {
    brush->SetColor(to_d2d(col));
    rt->FillRectangle(D2D1::RectF(h.x - h.stem_width * 0.5f, h.top_y, h.x + h.stem_width * 0.5f,
                                  std::max(h.top_y + 1.0f, h.bottom_y)),
                      brush);
    rt->FillEllipse(D2D1::Ellipse(D2D1::Point2F(h.knob_cx, h.knob_cy), h.knob_radius, h.knob_radius), brush);
  }
}

}  // namespace d2d_internal

}  // namespace nv::win
