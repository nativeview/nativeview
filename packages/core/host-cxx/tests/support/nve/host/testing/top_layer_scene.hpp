// Test support shared by the native host suites (GTK, Qt Widgets, Qt Quick, Windows): one
// top-layer scene every host runs the same contract against (portal out of a clipped parent,
// modal inertness + focus trap / opener restore, scrim color from the item, keep-alive close /
// reopen, Escape as a plain key, pointer-down light dismiss with anchor exclusion).
//
//   ROOT(1) -> clip(2, 100x60, overflow hidden) -> [
//     trigger(3, 80x24, focusable, press, debug id "trigger"),
//     modal(4, closed, layer MODAL, 200x120) -> [modal_btn(5, focusable, press), field(6, text input "draft")],
//     popover(7, closed, layer POPOVER, 120x32 at (250, 240), anchored to "trigger"),
//   ]
#pragma once

#include <cstdint>

#include <nve/host/nve2_writer.hpp>
#include <nve/host/scene_nodes.hpp>

namespace nve::host::testing {

struct TopLayerScene {
  static constexpr uint32_t kClip = 2u, kTrigger = 3u, kModal = 4u, kModalBtn = 5u, kField = 6u, kPopover = 7u;
  static constexpr uint32_t kModalOpen =
      NVE_OVERLAY_FLAGS_OPEN | NVE_OVERLAY_FLAGS_BACKDROP_SCRIM | NVE_OVERLAY_FLAGS_LIGHT_DISMISS;
  static constexpr uint32_t kScrimColor = 0x80FF0000u;  // rgba(0, 0, 255, 128): never the table default

  static void size(Nve2Writer& w, uint32_t id, float width, float height) {
    w.set(id, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_WIDTH, length_points(width));
    w.set(id, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_HEIGHT, length_points(height));
  }
  static void focusable_button(Nve2Writer& w, uint32_t id) {
    w.create(id);
    size(w, id, 80.0f, 24.0f);
    w.set_bool(id, NVE_TABLE_INTERACTION_DESC, NVE_TABLE_INTERACTION_FOCUSABLE, true);
    w.set_events(id, NVE_TABLE_INTERACTION_DESC, NVE_TABLE_INTERACTION_EVENTS_WORD,
                 NVE_INTERACTION_EVENT_SET_PRESS | NVE_INTERACTION_EVENT_SET_FOCUS | NVE_INTERACTION_EVENT_SET_BLUR);
  }

  static void mount(Nve2Writer& w) {
    w.create(1u);
    w.create(kClip);
    size(w, kClip, 100.0f, 60.0f);
    w.set(kClip, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_OVERFLOW_X, NVE_OVERFLOW_HIDDEN);
    w.set(kClip, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_OVERFLOW_Y, NVE_OVERFLOW_HIDDEN);
    focusable_button(w, kTrigger);
    w.set_str(kTrigger, NVE_TABLE_DEBUG_ID_DESC, NVE_TABLE_DEBUG_ID_ID, "trigger");

    w.create(kModal);
    size(w, kModal, 200.0f, 120.0f);
    w.set(kModal, NVE_TABLE_OVERLAY_DESC, NVE_TABLE_OVERLAY_LAYER, NVE_OVERLAY_LAYER_MODAL);
    w.set(kModal, NVE_TABLE_OVERLAY_DESC, NVE_TABLE_OVERLAY_OPTIONS, 0u);
    w.set(kModal, NVE_TABLE_OVERLAY_DESC, NVE_TABLE_OVERLAY_BACKDROP_COLOR, kScrimColor);
    focusable_button(w, kModalBtn);
    w.create(kField);
    size(w, kField, 120.0f, 28.0f);
    w.set_str(kField, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, "draft");
    const uint32_t modal_kids[] = {kModalBtn, kField};
    w.set_children(kModal, modal_kids);

    w.create(kPopover);
    size(w, kPopover, 120.0f, 32.0f);
    w.set(kPopover, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_INSET_LEFT, length_points(250.0f));
    w.set(kPopover, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_INSET_TOP, length_points(240.0f));
    w.set(kPopover, NVE_TABLE_OVERLAY_DESC, NVE_TABLE_OVERLAY_LAYER, NVE_OVERLAY_LAYER_POPOVER);
    w.set_str(kPopover, NVE_TABLE_OVERLAY_DESC, NVE_TABLE_OVERLAY_ANCHOR_ID, "trigger");
    w.set(kPopover, NVE_TABLE_OVERLAY_DESC, NVE_TABLE_OVERLAY_OPTIONS, 0u);

    const uint32_t clip_kids[] = {kTrigger, kModal, kPopover};
    w.set_children(kClip, clip_kids);
    const uint32_t root_kids[] = {kClip};
    w.set_children(1u, root_kids);
  }

  static void set_modal(Nve2Writer& w, uint32_t options) {
    w.set(kModal, NVE_TABLE_OVERLAY_DESC, NVE_TABLE_OVERLAY_OPTIONS, options);
  }
  static void set_popover(Nve2Writer& w, uint32_t options) {
    w.set(kPopover, NVE_TABLE_OVERLAY_DESC, NVE_TABLE_OVERLAY_OPTIONS, options);
  }
};

}  // namespace nve::host::testing
