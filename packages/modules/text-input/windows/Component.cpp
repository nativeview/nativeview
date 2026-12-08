// Portable `nv.text_input` Windows `WinNativeViewComponent` + Direct2D offscreen `WinPaintComponent`.
#include "Internal.hpp"

#include <nv/text_input/hints.hpp>

#if defined(_WIN32)
#include <nv/windows/text_measurer.hpp>
#include <d2d1.h>
#endif

#include <memory>
#include <string>
#include <unordered_map>
#include <utility>

namespace nv::text_input_windows {

using nv::text_input::TextInputSnapshot;
using nv::win::NvWinVisualTree;
using nv::win::TextPaint;
using nv::win::WinNativeA11yAction;
using nv::win::WinNativeSyncContext;
using nv::win::WinNativeViewComponent;
using nv::win::WinNativeViewHandle;
using nv::win::WinPaintComponent;
using nv::win::WinPaintContext;

WinTextInputComponent::~WinTextInputComponent() {
  alive_->store(false, std::memory_order_release);
  detach_native_children();
  clear();
}

uint16_t WinTextInputComponent::subtag(const host::SceneReader& scene, const host::SceneTables&,
                                       uint32_t index) const noexcept {
  return nv::text_input::text_input_subtag(scene, index, true);
}

void WinTextInputComponent::prepare_batch(const host::SceneReader& scene, const host::SceneTables&,
                                          const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                                          std::span<const uint32_t> detached_owners,
                                          std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                                          host::ResourceLookup resources, bool full) {
  spans_cache_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                             full);
}

void WinTextInputComponent::mount_batch(WinNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                                        std::span<host::MountItem<WinNativeViewHandle>> items, host::ResourceLookup) {
  host_ = ctx.host;
  for (auto& it : items) {
    fields_[it.id];
    *it.handle = WinNativeViewHandle{nullptr};
  }
}

void WinTextInputComponent::sync_batch(WinNativeSyncContext& ctx, const host::SceneReader& scene,
                                       const host::SceneTables&, const host::TableReader& table,
                                       std::span<const host::SyncItem<WinNativeViewHandle>> items,
                                       std::span<const uint32_t> detached_owners) {
  host_ = ctx.host;
  for (const uint32_t id : detached_owners) erase_field(id);
  for (const auto& it : items) {
    Field& f = fields_[it.id];
    (void)nv::text_input::read_text_input_snapshot(scene, table, it.index, f.snap);
  }
}

void WinTextInputComponent::unmount_batch(WinNativeSyncContext&,
                                          std::span<host::UnmountItem<WinNativeViewHandle>> items) {
  for (const auto& it : items) erase_field(it.id);
}

void WinTextInputComponent::erase_field(uint32_t id) {
  spans_cache_.erase(id);
  const auto it = fields_.find(id);
  if (it == fields_.end()) return;
#if defined(_WIN32)
  destroy_hwnd(it->second);
#endif
  fields_.erase(it);
}

const TextInputSnapshot* WinTextInputComponent::snapshot_for(uint32_t node_id) const noexcept {
  const auto it = fields_.find(node_id);
  return it != fields_.end() ? &it->second.snap : nullptr;
}

const nv::text_input::DecodedTextInputSpans* WinTextInputComponent::spans_for(uint32_t node_id) const noexcept {
  return spans_cache_.find(node_id);
}

#if !defined(_WIN32)
bool WinTextInputComponent::focus(WinNativeSyncContext&, WinNativeViewHandle&) { return false; }
bool WinTextInputComponent::is_composing(const WinNativeViewHandle&) const noexcept { return false; }
void WinTextInputComponent::clear() noexcept {
  spans_cache_.clear();
  fields_.clear();
}
void WinTextInputComponent::sync_native_children(WinNativeSyncContext& ctx, NvWinVisualTree&) {
  host_ = ctx.host;
}
void WinTextInputComponent::detach_native_children() noexcept {}
bool WinTextInputComponent::handle_parent_message(WinNativeSyncContext&, uint32_t, uintptr_t, intptr_t, intptr_t*) {
  return false;
}
bool WinTextInputComponent::handle_a11y_action(WinNativeSyncContext&, uint32_t, const WinNativeA11yAction&) {
  return false;
}
#endif

namespace {

/// Offscreen / fallback Direct2D painter for `nv.text_input` nodes (renders value, placeholder,
/// or password bullets during headless screenshots or when no live `EDIT` HWND overlays the node).
class WinTextInputPaintComponent final : public WinPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_TEXT_INPUT_KEY; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) override {
    if (full) {
      std::unordered_map<uint32_t, PaintEntry> prev;
      prev.swap(entries_);
      for (const uint32_t nid : dirty_owners) {
        PaintEntry next;
        if (!decode_entry(scene, tables, table, nid, resources, binder, next)) continue;
        const auto pit = prev.find(nid);
        const bool changed = pit == prev.end() || !(pit->second == next);
        entries_.emplace(nid, std::move(next));
        if (changed) invalidator.invalidate(nid);
      }
      for (const auto& [nid, _] : prev) {
        if (!entries_.contains(nid)) binder.clear(nid);
      }
      return;
    }
    for (const uint32_t nid : detached_owners) {
      binder.clear(nid);
      entries_.erase(nid);
    }
    host::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, [&](uint32_t nid, bool) {
      PaintEntry next;
      if (!decode_entry(scene, tables, table, nid, resources, binder, next)) {
        binder.clear(nid);
        entries_.erase(nid);
        return;
      }
      auto [it, inserted] = entries_.try_emplace(nid, next);
      if (inserted || !(it->second == next)) {
        if (!inserted) it->second = std::move(next);
        invalidator.invalidate(nid);
      }
    });
  }

  bool paint(WinPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override {
#if defined(_WIN32)
    if (ctx.native_overlay_active || ctx.rt == nullptr || ctx.brush == nullptr || ctx.text == nullptr ||
        !(content_rect.width > 0.0f && content_rect.height > 0.0f)) {
      return false;
    }
    const auto it = entries_.find(node_id);
    if (it == entries_.end()) return false;
    const PaintEntry& entry = it->second;
    std::string shown;
    float alpha = 1.0f;
    bool show_spans = false;
    if (entry.snap.value.empty()) {
      shown = entry.snap.placeholder;
      alpha = 0.5f;
    } else if (entry.snap.effective_secure()) {
      for (const char c : entry.snap.value) {
        if ((static_cast<unsigned char>(c) & 0xC0u) != 0x80u) shown += "\xE2\x80\xA2";
      }
    } else {
      shown = entry.snap.value;
      show_spans = entry.spans.has_value() && !entry.spans->spans.empty();
    }
    TextPaint style = entry.style;
    if (!entry.snap.effective_multiline()) {
      style.white_space = NV_WHITE_SPACE_NO_WRAP;
    } else {
      style.overflow_wrap = NV_OVERFLOW_WRAP_ANYWHERE;
    }
    if (shown.empty() || (style.color >> 24u) == 0u) return false;
    IDWriteTextLayout* layout = ctx.text->create_layout(shown, style, content_rect.width, content_rect.height);
    if (layout == nullptr) return false;
    if (show_spans) {
      const std::vector<nv::text_input::Utf16SpanRange> ranges =
          nv::text_input::map_spans_to_utf16(shown, entry.spans->spans);
      paint_text_input_with_spans(ctx, layout, style, content_rect, alpha, ranges);
    } else {
      const auto ch = [](uint32_t rgba, uint32_t shift) noexcept {
        return static_cast<float>((rgba >> shift) & 0xFFu) / 255.0f;
      };
      ctx.brush->SetColor(D2D1::ColorF(ch(style.color, 0u), ch(style.color, 8u), ch(style.color, 16u),
                                       ch(style.color, 24u) * alpha));
      ctx.rt->DrawTextLayout(D2D1::Point2F(content_rect.x, content_rect.y), layout, ctx.brush,
                             D2D1_DRAW_TEXT_OPTIONS_CLIP);
    }
    layout->Release();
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
  struct PaintEntry {
    TextInputSnapshot snap;
    TextPaint style;
    std::optional<nv::text_input::DecodedTextInputSpans> spans;
    friend bool operator==(const PaintEntry&, const PaintEntry&) = default;
  };

  static bool decode_entry(const host::SceneReader& scene, const host::SceneTables& tables,
                           const host::TableReader& table, uint32_t nid, host::ResourceLookup resources,
                           host::ResourceBinder& binder, PaintEntry& out) {
    const uint32_t idx = host::node_index(nid);
    if (!nv::text_input::read_text_input_snapshot(scene, table, idx, out.snap)) return false;
    out.style = TextPaint::from(host::resolve_inherited_text_style(scene, tables.typography, idx));
    const uint32_t bind_id = out.snap.effective_secure() ? 0u : out.snap.spans_res;
    binder.set_one(nid, bind_id);
    out.spans = nv::text_input::resolve_text_input_spans(out.snap, resources);
    return true;
  }

  std::unordered_map<uint32_t, PaintEntry> entries_;
};

const WinTextInputComponent* find_component(const NvWinVisualTree& tree) noexcept {
  return dynamic_cast<const WinTextInputComponent*>(tree.components().find_native_by_key(NV_TABLE_TEXT_INPUT_KEY));
}

}  // namespace

std::unique_ptr<WinPaintComponent> make_text_input_paint_component() {
  return std::make_unique<WinTextInputPaintComponent>();
}

std::unique_ptr<WinNativeViewComponent> make_text_input_native_component() {
  return std::make_unique<WinTextInputComponent>();
}

size_t text_input_count(const NvWinVisualTree& tree) noexcept {
  const auto* comp = find_component(tree);
  return comp != nullptr ? comp->count() : 0u;
}

const TextInputSnapshot* text_input_snapshot(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_component(tree);
  return comp != nullptr ? comp->snapshot_for(node_id) : nullptr;
}

const nv::text_input::DecodedTextInputSpans* text_input_spans(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_component(tree);
  return comp != nullptr ? comp->spans_for(node_id) : nullptr;
}

#if defined(_WIN32)
HWND control_for_node(const NvWinVisualTree& tree, uint32_t node_id) noexcept {
  const auto* comp = find_component(tree);
  return comp != nullptr ? comp->hwnd_for(node_id) : nullptr;
}

std::string control_text(HWND control) { return read_control_text_win32(control); }
#endif

}  // namespace nv::text_input_windows
