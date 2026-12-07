// Built-in demo NV app for the Apple shells (launched without `--dylib`) and their tests: a counter
// card exporting every interface `libnv_runtime` forwards (surface, layout, component, dev).
//
// ROOT(1) -> card(2) -> [title(3) text, button(4) pressable -> label(5) "Clicks: N"]
#pragma once

#include <nv/host/bin_codec.hpp>
#include <nv/host/nv02_builder.hpp>
#include <nv/host/owned_events.hpp>
#include <nv/host/runtime_session.hpp>
#include <nv/generated/nv_abi.generated.h>

#include <array>
#include <cstdint>
#include <cstdlib>
#include <string>
#include <string_view>
#include <vector>

namespace nv::apple {

class DemoApp {
 public:
  static constexpr uint32_t kCard = 2u, kTitle = 3u, kButton = 4u, kLabel = 5u;

  explicit DemoApp(uint32_t surface) : surface_(surface) {}

  uint32_t count() const noexcept { return count_; }
  const std::string &title() const noexcept { return title_; }

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch_events, nullptr, nullptr};
    static const NvLayoutApi kLayout{&measure, &hit_test};
    static const NvComponentApi kComponent{&set_props, &drain_emitted_events};
    static const NvDevApi kDev{&apply_hot_patch, &snapshot_state, &restore_state};
    switch (id) {
      case NV_IFACE_SURFACE: return &kSurface;
      case NV_IFACE_LAYOUT: return &kLayout;
      case NV_IFACE_COMPONENT: return &kComponent;
      case NV_IFACE_DEV: return &kDev;
      default: return nullptr;
    }
  }

 private:
  static DemoApp *self(NvAppHandle h) { return static_cast<DemoApp *>(h); }
  static NvAppHandle create(uint32_t surface) { return new DemoApp(surface); }
  static void destroy(NvAppHandle h) { delete self(h); }

  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    DemoApp *app = self(h);
    if (!app->dirty_) return NvBufferSlice{nullptr, 0u};
    app->dirty_ = false;
    app->frame_ = app->built_ ? app->delta(frame_id) : app->keyframe();
    app->built_ = true;
    return NvBufferSlice{app->frame_.data(), app->frame_.size()};
  }

  static uint32_t dispatch_events(NvAppHandle h, NvEventBatch batch) {
    DemoApp *app = self(h);
    uint32_t changed = 0u;
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (nv::host::is_interaction_event(ev, NV_INTERACTION_EVENT_PRESS) && (ev.node & 0x00FFFFFFu) == kButton) {
        ++app->count_;
        app->dirty_ = true;
        app->emit_count();
        changed = 1u;
      }
    }
    return changed;
  }

  static NvIntrinsicSize measure(NvAppHandle, NvSizeConstraints c) {
    const float w = c.max_w < 320.0f ? c.max_w : 320.0f;
    return NvIntrinsicSize{w > c.min_w ? w : c.min_w, 200.0f};
  }

  static uint8_t hit_test(NvAppHandle, float, float, uint8_t) { return 0u; }

  static uint32_t set_props(NvAppHandle h, const NvMapEntry *entries, uint32_t count) {
    DemoApp *app = self(h);
    for (uint32_t i = 0; entries != nullptr && i < count; ++i) {
      const NvMapEntry &e = entries[i];
      if (nv::host::str_view(e.key) == "title" && e.value.tag == NV_VAL_STR) {
        std::string next(nv::host::str_view(e.value.data.str_val));
        if (next != app->title_) {
          app->title_ = std::move(next);
          app->dirty_ = true;
        }
      } else if (nv::host::str_view(e.key) == "accent" && e.value.tag == NV_VAL_I64) {
        const uint32_t next = static_cast<uint32_t>(e.value.data.i64_val);
        if (next != app->accent_) {
          app->accent_ = next;
          app->dirty_ = true;
        }
      }
    }
    return app->dirty_ ? 1u : 0u;
  }

  static NvEventBatch drain_emitted_events(NvAppHandle h) {
    DemoApp *app = self(h);
    app->drained_.swap(app->emitted_);
    app->emitted_.clear();
    return app->drained_.batch();
  }

  static uint32_t apply_hot_patch(NvAppHandle, NvBufferSlice) { return 0u; }

  static NvBufferSlice snapshot_state(NvAppHandle h) {
    DemoApp *app = self(h);
    app->state_ = std::to_string(app->count_);
    return NvBufferSlice{reinterpret_cast<const uint8_t *>(app->state_.data()), app->state_.size()};
  }

  static void restore_state(NvAppHandle h, NvBufferSlice state) {
    DemoApp *app = self(h);
    if (state.ptr == nullptr || state.len == 0u) return;
    const std::string text(reinterpret_cast<const char *>(state.ptr), state.len);  // ptr checked above
    app->count_ = static_cast<uint32_t>(std::strtoul(text.c_str(), nullptr, 10));
    app->dirty_ = true;
  }

  void emit_count() {
    bin_.clear();
    bin_.write_i64(static_cast<int64_t>(count_));
    (void)emitted_.push_custom(surface_, kButton, 0u, "countChanged", bin_.bytes());
  }

  std::string label() const { return "Clicks: " + std::to_string(count_); }

  template <class Row>
  static void defaults(Row &row, const uint32_t *values) {
    for (size_t i = 0; i < row.size(); ++i) row[i] = values[i];
  }

  std::vector<uint8_t> keyframe() const {
    using nv::host::Key64;
    using nv::host::Nv02FrameBuilder;
    using nv::host::set_field;
    const uint8_t layout = Nv02FrameBuilder::core_slot(Key64{NV_TABLE_LAYOUT_KEY});
    const uint8_t visual = Nv02FrameBuilder::core_slot(Key64{NV_TABLE_VISUAL_KEY});
    const uint8_t text = Nv02FrameBuilder::core_slot(Key64{NV_TABLE_TEXT_KEY});
    const uint8_t interaction = Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY});
    Nv02FrameBuilder b(1u);
    b.declare_core_tables().create_nodes({1u, kCard, kTitle, kButton, kLabel});

    std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
    defaults(lay, NV_TABLE_LAYOUT_DEFAULTS);
    uint32_t mask = 0u;
    for (const NvFieldSpec f : {NV_TABLE_LAYOUT_PADDING_TOP, NV_TABLE_LAYOUT_PADDING_RIGHT, NV_TABLE_LAYOUT_PADDING_BOTTOM, NV_TABLE_LAYOUT_PADDING_LEFT}) {
      mask |= set_field(lay, f, 0x41800000u);  // 16pt
    }
    b.patch(layout, kCard, mask, lay);
    defaults(lay, NV_TABLE_LAYOUT_DEFAULTS);
    b.patch(layout, kButton, set_field(lay, NV_TABLE_LAYOUT_HEIGHT, 0x42300000u), lay);  // 44pt

    std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis{};
    defaults(vis, NV_TABLE_VISUAL_DEFAULTS);
    b.patch(visual, kCard, set_field(vis, NV_TABLE_VISUAL_BACKGROUND, 0xFF3B291Eu) | set_field(vis, NV_TABLE_VISUAL_BORDER_RADIUS, 0x41400000u), vis);
    defaults(vis, NV_TABLE_VISUAL_DEFAULTS);
    b.patch(visual, kButton, set_field(vis, NV_TABLE_VISUAL_BACKGROUND, 0xFFEB6325u) | set_field(vis, NV_TABLE_VISUAL_BORDER_RADIUS, 0x41000000u), vis);

    patch_card_typography(b);

    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> in{};
    defaults(in, NV_TABLE_INTERACTION_DEFAULTS);
    in[NV_TABLE_INTERACTION_EVENTS_WORD] = NV_INTERACTION_EVENT_SET_PRESS;
    b.patch(interaction, kButton, uint32_t{1} << NV_TABLE_INTERACTION_EVENTS_WORD, in);

    b.set_string(text, kTitle, NV_TABLE_TEXT_TEXT.word, title_);
    b.set_string(text, kLabel, NV_TABLE_TEXT_TEXT.word, label());
    b.set_children(1u, {kCard});
    b.set_children(kCard, {kTitle, kButton});
    b.set_children(kButton, {kLabel});
    return b.finish();
  }

  std::vector<uint8_t> delta(uint64_t frame_id) const {
    const uint8_t text = nv::host::Nv02FrameBuilder::core_slot(nv::host::Key64{NV_TABLE_TEXT_KEY});
    nv::host::Nv02FrameBuilder b(frame_id < 2u ? 2u : frame_id);
    patch_card_typography(b);
    b.set_string(text, kTitle, NV_TABLE_TEXT_TEXT.word, title_);
    b.set_string(text, kLabel, NV_TABLE_TEXT_TEXT.word, label());
    return b.finish();
  }

  uint32_t surface_;
  /// Card typography: the title and label inherit color + size from it.
  void patch_card_typography(nv::host::Nv02FrameBuilder &b) const {
    using nv::host::set_field;
    const uint8_t typo = nv::host::Nv02FrameBuilder::core_slot(nv::host::Key64{NV_TABLE_TYPOGRAPHY_KEY});
    std::array<uint32_t, NV_TABLE_TYPOGRAPHY_WORDS> ty{};
    defaults(ty, NV_TABLE_TYPOGRAPHY_DEFAULTS);
    b.patch(typo, kCard,
            set_field(ty, NV_TABLE_TYPOGRAPHY_COLOR, accent_) |
                set_field(ty, NV_TABLE_TYPOGRAPHY_FONT_SIZE, 0x41900000u),
            ty);
  }

  uint32_t count_ = 0u;
  uint32_t accent_ = 0xFFF9F5F1u;
  std::string title_ = "NV Apple Host";
  bool dirty_ = true;
  bool built_ = false;
  std::vector<uint8_t> frame_;
  nv::host::OwnedEvents emitted_;
  nv::host::OwnedEvents drained_;
  nv::host::BinWriter bin_;
  std::string state_;
};

}  // namespace nv::apple
