// Portable `nv.button` Windows `WinNativeViewComponent` + Direct2D fallback `WinPaintComponent`.
#include "Internal.hpp"

#include <nv/paint_helpers.hpp>

#if defined(_WIN32)
#include <nv/windows/text_measurer.hpp>
#include <d2d1.h>
#include <dwrite.h>
#endif

#include <algorithm>
#include <cmath>
#include <memory>
#include <unordered_map>
#include <utility>

namespace nv::button_windows {

using nv::button::ButtonResolvedState;
using nv::button::PressableState;
using nv::win::NvWinVisualTree;
using nv::win::TextPaint;
using nv::win::WinA11yActionKind;
using nv::win::WinNativeA11yAction;
using nv::win::WinNativeChildHook;
using nv::win::WinNativeSemantics;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewComponent;
using nv::win::WinNativeViewHandle;
using nv::win::WinPaintComponent;
using nv::win::WinPaintContext;

WinButtonComponent::~WinButtonComponent() {
  alive_->store(false, std::memory_order_release);
  detach_native_children();
  clear();
}

uint16_t WinButtonComponent::subtag(const host::SceneReader& scene, const host::SceneTables&,
                                    uint32_t index) const noexcept {
  return nv::button::button_subtag(scene, index, false);
}

void WinButtonComponent::mount_batch(WinNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                                     std::span<host::MountItem<WinNativeViewHandle>> items, host::ResourceLookup) {
  host_ = ctx.host;
  nv::win_child::mount_entries(entries_, items);
}

void WinButtonComponent::sync_batch(WinNativeSyncContext& ctx, const host::SceneReader& scene,
                                    const host::SceneTables& tables, const host::TableReader& table,
                                    std::span<const host::SyncItem<WinNativeViewHandle>> items,
                                    std::span<const uint32_t> detached_owners) {
  host_ = ctx.host;
  for (const uint32_t id : detached_owners) erase_entry(id);
  for (const auto& it : items) {
    Entry& e = entries_[it.id];
    (void)nv::button::resolve_button_state(scene, tables, table, it.index, e.state);
  }
}

void WinButtonComponent::unmount_batch(WinNativeSyncContext&,
                                       std::span<host::UnmountItem<WinNativeViewHandle>> items) {
  for (const auto& it : items) erase_entry(it.id);
}

void WinButtonComponent::erase_entry(uint32_t id) { nv::win_child::erase_entry(entries_, id, *this); }

const ButtonResolvedState* WinButtonComponent::state_for(uint32_t node_id) const noexcept {
  return nv::win_child::state_for_node(entries_, node_id);
}

#if !defined(_WIN32)
bool WinButtonComponent::focus(WinNativeSyncContext&, WinNativeViewHandle&) { return false; }
void WinButtonComponent::clear() noexcept { entries_.clear(); }
void WinButtonComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree&) { host_ = ctx.host; }
void WinButtonComponent::detach_native_children() noexcept {}
bool WinButtonComponent::handle_parent_message(WinNativeSyncContext&, uint32_t, uintptr_t, intptr_t, intptr_t*) {
  return false;
}
bool WinButtonComponent::handle_a11y_action(WinNativeSyncContext&, uint32_t, const WinNativeA11yAction&) {
  return false;
}
#endif

namespace {

/// Offscreen / fallback Direct2D painter for `nv.button` nodes (renders rounded button fill,
/// border, and centered label or loading dots when no live `BUTTON` HWND overlays the node).
class WinButtonPaintComponent final : public WinPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_BUTTON_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::button::measure_button_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t>, host::ResourceBinder&, host::ResourceLookup,
                     host::PaintInvalidator invalidator, bool full) override {
    const auto drop_owner = [&](uint32_t nid) {
      if (entries_.erase(nid) > 0u) invalidator.invalidate(nid);
    };
    host::prune_detached_owners(scene, table, entries_, detached_owners, full, drop_owner);

    for (const uint32_t nid : dirty_owners) {
      const uint32_t idx = host::node_index(nid);
      ButtonResolvedState next;
      if (!scene.is_live(idx) || scene.node_id(idx) != nid ||
          !nv::button::resolve_button_state(scene, tables, table, idx, next)) {
        drop_owner(nid);
        continue;
      }
      auto [it, inserted] = entries_.try_emplace(nid);
      if (inserted || !(it->second == next)) {
        it->second = std::move(next);
        invalidator.invalidate(nid);
      }
    }
  }

  bool paint(WinPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override {
#if defined(_WIN32)
    if (ctx.native_overlay_active || ctx.rt == nullptr || ctx.brush == nullptr ||
        !(content_rect.width > 0.0f && content_rect.height > 0.0f)) {
      return false;
    }
    const auto it = entries_.find(node_id);
    if (it == entries_.end()) return false;
    const ButtonResolvedState& s = it->second;
    if (s.defer_to_children()) return false;

    const auto to_d2d = [](host::Rgba c) noexcept {
      return D2D1::ColorF(c.r() / 255.0f, c.g() / 255.0f, c.b() / 255.0f, c.a() / 255.0f);
    };

    const float x = content_rect.x;
    const float y = content_rect.y;
    const float w = content_rect.width;
    const float h = content_rect.height;
    const float radius = std::min({s.border_radius, w * 0.5f, h * 0.5f});
    // `D2DRenderer` already applies `Visual.opacity` via `ID2D1Layer`; only apply disabled dim here.
    const float dim = s.disabled_alpha_scale();

    // Avoid double-painting when `D2DRenderer::enter` already painted explicit `Visual.background`.
    if (!s.overrides.background_color.has_value()) {
      const host::Rgba fill = nv::button::scale_alpha(s.background_color, dim);
      if (fill.a() > 0u) {
        ctx.brush->SetColor(to_d2d(fill));
        ctx.rt->FillRoundedRectangle(D2D1::RoundedRect(D2D1::RectF(x, y, x + w, y + h), radius, radius), ctx.brush);
      }
    }

    // Avoid double-painting when `D2DRenderer::leave` already paints explicit `Visual` border.
    if (!(s.overrides.border_width.has_value() && s.overrides.border_color.has_value())) {
      const host::Rgba border = nv::button::scale_alpha(s.border_color, dim);
      if (s.border_width > 0.0f && border.a() > 0u) {
        const float half = s.border_width * 0.5f;
        const float bw = std::max(0.0f, w - s.border_width);
        const float bh = std::max(0.0f, h - s.border_width);
        const float br = std::max(0.0f, radius - half);
        ctx.brush->SetColor(to_d2d(border));
        ctx.rt->DrawRoundedRectangle(
            D2D1::RoundedRect(D2D1::RectF(x + half, y + half, x + half + bw, y + half + bh), br, br), ctx.brush,
            s.border_width);
      }
    }

    const host::Rgba fg = nv::button::scale_alpha(s.foreground_color, dim);
    if (s.loading) {
      if (fg.a() > 0u) {
        const auto dots = nv::button::compute_loading_dots(x, y, w, h);
        ctx.brush->SetColor(to_d2d(fg));
        for (const float dx : {-dots.spacing, 0.0f, dots.spacing}) {
          ctx.rt->FillEllipse(D2D1::Ellipse(D2D1::Point2F(dots.cx + dx, dots.cy), dots.radius, dots.radius), ctx.brush);
        }
      }
    } else if (!s.label.empty() && fg.a() > 0u && ctx.text != nullptr) {
      TextPaint style{};
      style.color = fg.packed;
      style.font_size = s.font_size;
      style.font_weight = s.font_weight;
      style.font_family = s.font_family;
      style.text_align = NV_TEXT_ALIGN_CENTER;
      style.white_space = NV_WHITE_SPACE_NO_WRAP;
      IDWriteTextLayout* layout = ctx.text->create_layout(s.label, style, w, h);
      if (layout != nullptr) {
        layout->SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
        layout->SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        ctx.brush->SetColor(to_d2d(fg));
        ctx.rt->DrawTextLayout(D2D1::Point2F(x, y), layout, ctx.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        layout->Release();
      }
    }
    return true;
#else
    (void)ctx;
    (void)node_id;
    (void)content_rect;
    return false;
#endif
  }

  void clear() noexcept override { entries_.clear(); }

 private:
  std::unordered_map<uint32_t, ButtonResolvedState> entries_;
};

const WinButtonComponent* find_component(const NvWinVisualTree& tree) noexcept {
  return dynamic_cast<const WinButtonComponent*>(tree.components().find_native_by_key(NV_TABLE_BUTTON_KEY));
}

/// Portable `nv.pressable` Windows `WinNativeViewComponent`: preserves full Direct2D box painting
/// and arbitrary children (no opaque Win32 `BUTTON` HWND overlay) while enforcing `PressableState`
/// disabled/loading semantics, default button role, focusability, disabled pointer suppression,
/// and UIA `Click` activation.
class WinPressableComponent final : public WinNativeViewComponent, public WinNativeChildHook {
 public:
  struct Entry {
    PressableState state;
  };

  ~WinPressableComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_PRESSABLE_KEY; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] bool owns_native_pointer(uint32_t node_id, const WinNativeViewHandle&) const noexcept override {
    const auto it = entries_.find(node_id);
    return it != entries_.end() && it->second.state.effective_disabled();
  }

  void mount_batch(WinNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<WinNativeViewHandle>> items, host::ResourceLookup) override {
    host_ = ctx.host;
    nv::win_child::mount_entries(entries_, items);
  }

  void sync_batch(WinNativeSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<WinNativeViewHandle>> items,
                  std::span<const uint32_t> detached_owners) override {
    host_ = ctx.host;
    for (const uint32_t id : detached_owners) entries_.erase(id);
    for (const auto& it : items) {
      Entry& e = entries_[it.id];
      if (!nv::button::resolve_pressable_state(scene, tables, table, it.index, e.state)) continue;
      if (ctx.host != nullptr) {
        const bool enabled = !e.state.effective_disabled();
        ctx.host->visual_tree().set_native_semantics(
            it.id, WinNativeSemantics{!enabled, e.state.loading, static_cast<uint8_t>(NV_ARIA_ROLE_BUTTON), enabled});
      }
    }
  }

  void unmount_batch(WinNativeSyncContext&, std::span<host::UnmountItem<WinNativeViewHandle>> items) override {
    for (const auto& it : items) entries_.erase(it.id);
  }

  void clear() noexcept override { entries_.clear(); }

  void sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree&) override { host_ = ctx.host; }
  void detach_native_children() noexcept override {}

  bool handle_a11y_action(WinNativeSyncContext& ctx, uint32_t node_id, const WinNativeA11yAction& action) override {
    host_ = ctx.host;
    if (host_ == nullptr || action.kind != WinA11yActionKind::Click) return false;
    const auto it = entries_.find(node_id);
    if (it == entries_.end()) return false;
    if (!it->second.state.effective_disabled()) {
      (void)host_->simulate_press(node_id);
    }
    return true;
  }

  [[nodiscard]] size_t count() const noexcept { return entries_.size(); }
  [[nodiscard]] const PressableState* state_for(uint32_t node_id) const noexcept {
    return nv::win_child::state_for_node(entries_, node_id);
  }

 private:
  nv::win::NvWinHost* host_ = nullptr;
  std::unordered_map<uint32_t, Entry> entries_;
};

const WinPressableComponent* find_pressable_component(const NvWinVisualTree& tree) noexcept {
  return dynamic_cast<const WinPressableComponent*>(tree.components().find_native_by_key(NV_TABLE_PRESSABLE_KEY));
}

}  // namespace

std::unique_ptr<WinPaintComponent> make_button_paint_component() { return std::make_unique<WinButtonPaintComponent>(); }

std::unique_ptr<WinNativeViewComponent> make_button_native_component() {
  return std::make_unique<WinButtonComponent>();
}

std::unique_ptr<WinNativeViewComponent> make_pressable_native_component() {
  return std::make_unique<WinPressableComponent>();
}

size_t button_count(const NvWinVisualTree& tree) noexcept {
  const auto* comp = find_component(tree);
  return comp != nullptr ? comp->count() : 0u;
}

const ButtonResolvedState* button_state(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_component(tree);
  return comp != nullptr ? comp->state_for(node_id) : nullptr;
}

size_t pressable_count(const NvWinVisualTree& tree) noexcept {
  const auto* comp = find_pressable_component(tree);
  return comp != nullptr ? comp->count() : 0u;
}

const PressableState* pressable_state(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_pressable_component(tree);
  return comp != nullptr ? comp->state_for(node_id) : nullptr;
}

#if defined(_WIN32)
HWND button_hwnd(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_component(tree);
  return comp != nullptr ? comp->hwnd_for(node_id) : nullptr;
}
#endif

}  // namespace nv::button_windows
