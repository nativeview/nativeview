// Test support shared by the native host suites (GTK, Qt Widgets, Qt Quick, Windows): one
// top-layer scene every host runs the same contract against (portal out of a clipped parent,
// modal inertness + focus trap / opener restore, scrim color from the item, keep-alive close /
// reopen, Escape as a plain key, pointer-down light dismiss with anchor exclusion).
//
//   ROOT(1) -> clip(2, 100x60, overflow hidden) -> [
//     trigger(3, 80x24, focusable, press, debug id "trigger"),
//     modal(4, closed, layer MODAL, 200x120) -> [modal_btn(5, focusable, press), field(6, focusable)],
//     popover(7, closed, layer POPOVER, 120x32 at (250, 240), anchored to "trigger"),
//   ]
//
// `mount_nested` (opt-in, after `mount`) adds inside the modal: inner modal(8, closed) ->
// inner_btn(9, focusable), and popover menu(10, closed) -> menu_btn(11, focusable).
// `modal_focus_contract` runs the modal focus rules (nested modals, a popover inside a modal, a
// removed opener) on it through three host callbacks.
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
    w.set_bool(kField, NVE_TABLE_INTERACTION_DESC, NVE_TABLE_INTERACTION_FOCUSABLE, true);
    w.set_events(kField, NVE_TABLE_INTERACTION_DESC, NVE_TABLE_INTERACTION_EVENTS_WORD,
                 NVE_INTERACTION_EVENT_SET_FOCUS | NVE_INTERACTION_EVENT_SET_BLUR);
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

  static constexpr uint32_t kInner = 8u, kInnerBtn = 9u, kMenu = 10u, kMenuBtn = 11u;
  static void mount_nested(Nve2Writer& w) {
    w.create(kInner);
    size(w, kInner, 160.0f, 80.0f);
    w.set(kInner, NVE_TABLE_OVERLAY_DESC, NVE_TABLE_OVERLAY_LAYER, NVE_OVERLAY_LAYER_MODAL);
    w.set(kInner, NVE_TABLE_OVERLAY_DESC, NVE_TABLE_OVERLAY_OPTIONS, 0u);
    focusable_button(w, kInnerBtn);
    const uint32_t inner_kids[] = {kInnerBtn};
    w.set_children(kInner, inner_kids);
    w.create(kMenu);
    size(w, kMenu, 100.0f, 40.0f);
    w.set(kMenu, NVE_TABLE_OVERLAY_DESC, NVE_TABLE_OVERLAY_LAYER, NVE_OVERLAY_LAYER_POPOVER);
    w.set(kMenu, NVE_TABLE_OVERLAY_DESC, NVE_TABLE_OVERLAY_OPTIONS, 0u);
    focusable_button(w, kMenuBtn);
    const uint32_t menu_kids[] = {kMenuBtn};
    w.set_children(kMenu, menu_kids);
    const uint32_t modal_kids[] = {kModalBtn, kField, kInner, kMenu};
    w.set_children(kModal, modal_kids);
  }
  static void set_overlay(Nve2Writer& w, uint32_t node, uint32_t options) {
    w.set(node, NVE_TABLE_OVERLAY_DESC, NVE_TABLE_OVERLAY_OPTIONS, options);
  }

  /// The modal focus contract on a `mount` + `mount_nested` scene: `flush()` syncs the host,
  /// `focused()` reads its focused node (0: none), `focus(node)` focuses a node. Returns the first
  /// failed step (`nullptr`: all held).
  template <class Flush, class Focused, class Focus>
  [[nodiscard]] static const char* modal_focus_contract(Nve2Writer& w, Flush&& flush, Focused&& focused,
                                                         Focus&& focus) {
    focus(kTrigger);
    if (focused() != kTrigger) return "the trigger takes focus";
    set_modal(w, kModalOpen);
    flush();
    if (focused() != kModalBtn) return "opening the modal traps focus into it";
    set_overlay(w, kInner, kModalOpen);
    flush();
    if (focused() != kInnerBtn) return "a nested modal traps focus into itself";
    set_overlay(w, kInner, 0u);
    flush();
    if (focused() != kModalBtn) return "closing the nested modal restores its opener in the outer modal";
    set_overlay(w, kMenu, NVE_OVERLAY_FLAGS_OPEN);
    flush();
    focus(kMenuBtn);
    flush();
    if (focused() != kMenuBtn) return "a popover inside the modal is in the active layer";
    set_overlay(w, kMenu, 0u);
    flush();
    if (focused() == kMenuBtn) return "focus never stays in a closed popover's hidden view";
    focus(kField);
    // The opener goes away together with the modal: focus must not stay in the hidden modal.
    w.remove(kTrigger);
    const uint32_t clip_kids[] = {kModal, kPopover};
    w.set_children(kClip, clip_kids);
    set_modal(w, 0u);
    flush();
    if (focused() != 0u) return "closing a modal whose opener was removed blurs";
    return nullptr;
  }
};

}  // namespace nve::host::testing
