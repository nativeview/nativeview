// GTK host Slice 4 parity tests: keyboard dispatch (GDK keyvals/modifiers, Tab/Shift+Tab focus
// traversal, Enter/Space activation respecting disabled/read_only), GtkIMContext IME preedit
// lifecycle (CompositionStart/Update/End, ControlledText guard while composing, focus-leave abort),
// GtkAccessible parity (AriaRelations, live_region, modal, focus sync), and ABI v6 Frame-0.
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#include <gdk/gdkkeysyms.h>

#include <nv/host/core_resources.hpp>
#include <nv/host/drag_events.hpp>

#include <chrono>
#include <filesystem>
#include <fstream>
#include <string>
#include <thread>
#include <vector>

namespace {

using namespace nv::gtk;
using namespace nv::gtk::test;
namespace h = nv::host;

void test_keyboard_focus_activation_and_readonly() {
  constexpr uint32_t kCol = 2u, kBtn1 = 3u, kDisabled = 4u, kReadOnly = 5u, kBtn2 = 6u;
  ScriptedApp app;
  auto& w = app.w;
  w.create(1u);
  w.create(kCol);
  w.set_events(kCol, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               NV_INTERACTION_EVENT_SET_KEY_DOWN | NV_INTERACTION_EVENT_SET_KEY_UP);

  w.create(kBtn1);
  w.set_bool(kBtn1, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  w.set_events(kBtn1, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               NV_INTERACTION_EVENT_SET_PRESS | NV_INTERACTION_EVENT_SET_FOCUS | NV_INTERACTION_EVENT_SET_BLUR |
                   NV_INTERACTION_EVENT_SET_KEY_DOWN | NV_INTERACTION_EVENT_SET_KEY_UP);

  w.create(kDisabled);
  w.set_bool(kDisabled, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  w.set_bool(kDisabled, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  w.set_events(kDisabled, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               NV_INTERACTION_EVENT_SET_PRESS | NV_INTERACTION_EVENT_SET_KEY_DOWN);

  w.create(kReadOnly);
  (void)w.set_str(kReadOnly, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "locked");
  w.set_bool(kReadOnly, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_READ_ONLY, true);
  // What makes a field a tab stop. A `Focus` listener alone does not.
  w.set_bool(kReadOnly, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CAPTURES_TEXT_KEYS, true);
  w.set_events(kReadOnly, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               NV_INTERACTION_EVENT_SET_FOCUS | NV_INTERACTION_EVENT_SET_BLUR | NV_INTERACTION_EVENT_SET_KEY_DOWN);

  w.create(kBtn2);
  w.set_bool(kBtn2, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  w.set_events(kBtn2, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               NV_INTERACTION_EVENT_SET_PRESS | NV_INTERACTION_EVENT_SET_FOCUS | NV_INTERACTION_EVENT_SET_BLUR);

  const uint32_t kids[] = {kBtn1, kDisabled, kReadOnly, kBtn2};
  w.set_children(kCol, kids);
  const uint32_t root_kids[] = {kCol};
  w.set_children(1u, root_kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  // `read_only` is decoupled from `disabled`: sensitive & focusable, but non-editable.
  GtkWidget* ro_widget = host.widget_for_node_id(kReadOnly);
  NV_CHECK(gtk_widget_get_sensitive(ro_widget));
  NV_CHECK(!host.accessibility_info_for_node_id(kReadOnly)->disabled);
#if NV_MOD_TEXT_INPUT
  NV_CHECK(GTK_IS_ENTRY(ro_widget));
  NV_CHECK(!gtk_editable_get_editable(GTK_EDITABLE(ro_widget)));
  NV_CHECK(host.accessibility_info_for_node_id(kReadOnly)->read_only);
#else
  NV_CHECK(!GTK_IS_ENTRY(ro_widget));
#endif
  NV_CHECK(!host.set_focused_node(kDisabled));

  // Tab traversal skips disabled nodes and wraps cleanly forward & backward.
  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_Tab, 0u, static_cast<GdkModifierType>(0)));
  NV_CHECK(host.focused_node_id() == kBtn1);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_FOCUS, kBtn1) == 1u);

  // Enter and Space activate focused pressable button + dispatch KeyDown/KeyUp with modifiers.
  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_Return, 0u, static_cast<GdkModifierType>(0)));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kBtn1) == 1u);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_KEY_DOWN, kBtn1) >= 1u);
  (void)host.handle_gdk_key(false, GDK_KEY_Return, 0u, static_cast<GdkModifierType>(0));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_KEY_UP, kBtn1) == 1u);

  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_space, 0u, static_cast<GdkModifierType>(0)));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kBtn1) == 2u);

  // Tab skips kDisabled -> focuses kReadOnly -> focuses kBtn2 -> Shift+Tab returns to kReadOnly.
  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_Tab, 0u, static_cast<GdkModifierType>(0)));
  NV_CHECK(host.focused_node_id() == kReadOnly);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_BLUR, kBtn1) == 1u);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_FOCUS, kReadOnly) == 1u);

  // Ctrl+C on read_only dispatches KeyDown with MOD_CTRL and does not mutate text.
  (void)host.handle_gdk_key(true, GDK_KEY_c, 0u, GDK_CONTROL_MASK);
  const auto* last_kd = app.last(NV_INTERACTION_EVENT_KEY_DOWN);
  NV_CHECK(last_kd != nullptr && last_kd->ev.node == kReadOnly && last_kd->key() == "c");
  NV_CHECK((last_kd->ev.flags & NV_EVENT_FLAG_MOD_CTRL) != 0u);

  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_Tab, 0u, static_cast<GdkModifierType>(0)));
  NV_CHECK(host.focused_node_id() == kBtn2);
  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_ISO_Left_Tab, 0u, GDK_SHIFT_MASK));
  NV_CHECK(host.focused_node_id() == kReadOnly);
}

void test_ime_preedit_and_controlled_text_guard() {
  constexpr uint32_t kEntry = 2u;
  ScriptedApp app;
  auto& w = app.w;
  w.create(1u);
  w.create(kEntry);
  (void)w.set_str(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "hi");
  (void)w.set_bool(kEntry, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CAPTURES_TEXT_KEYS, true);
  w.set_events(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_EVENTS_WORD,
               NV_TEXT_INPUT_EVENT_SET_CHANGE | NV_TEXT_INPUT_EVENT_SET_COMPOSITION_START |
                   NV_TEXT_INPUT_EVENT_SET_COMPOSITION_UPDATE | NV_TEXT_INPUT_EVENT_SET_COMPOSITION_END);
  const uint32_t kids[] = {kEntry};
  w.set_children(1u, kids);

  app.on_event = [](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (nv::text_input::is_text_input_event(e.ev, NV_TEXT_INPUT_EVENT_CHANGE)) {
      (void)a.w.set_str(e.ev.node, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, e.text);
    }
  };

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
#if NV_MOD_TEXT_INPUT
  GtkWidget* entry = host.widget_for_node_id(kEntry);
  GtkIMContext* im = nv::text_input_gtk::im_context_for_node(host, kEntry);
  NV_CHECK(im != nullptr);
  NV_CHECK(host.set_focused_node(kEntry));
  gtk_editable_set_position(GTK_EDITABLE(entry), -1);

  // Start IME composition via real GtkIMContext signals.
  g_signal_emit_by_name(im, "preedit-start");
  NV_CHECK(host.is_composing_node(kEntry));
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_START, kEntry) == 1u);

  // While composing, app-side value updates MUST NOT clobber the editable widget.
  (void)app.w.set_str(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "stale-remote");
  flush(host);
  NV_CHECK(std::string(gtk_editable_get_text(GTK_EDITABLE(entry))) == "hi");

  // Commit ends composition and flushes TextChange cleanly.
  g_signal_emit_by_name(im, "commit", "漢");
  NV_CHECK(!host.is_composing_node(kEntry));
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END, kEntry) == 1u);
  NV_CHECK(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END)->text == "漢");
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEntry) == 1u);
  NV_CHECK(std::string(gtk_editable_get_text(GTK_EDITABLE(entry))) == "hi漢");

  // Second composition (IBus/Wayland order: `preedit-end` fires right before `commit`) must guard
  // against mid-handoff app clobbering AND emit `COMPOSITION_END(committed)` strictly before `CHANGE`.
  g_signal_emit_by_name(im, "preedit-start");
  g_signal_emit_by_name(im, "preedit-changed");
  NV_CHECK(host.is_composing_node(kEntry));
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, kEntry) >= 1u);
  const size_t ev_before_ibus = app.events.size();
  g_signal_emit_by_name(im, "preedit-end");
  // App update arriving between `preedit-end` and `commit` must NOT clobber the widget.
  (void)app.w.set_str(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "mid-handoff-stale");
  flush(host);
  NV_CHECK(std::string(gtk_editable_get_text(GTK_EDITABLE(entry))) == "hi漢");
  g_signal_emit_by_name(im, "commit", "字");
  while (g_main_context_iteration(nullptr, FALSE)) {}
  NV_CHECK(!host.is_composing_node(kEntry));
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END, kEntry) == 2u);
  NV_CHECK(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END)->text == "字");
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEntry) == 2u);
  NV_CHECK(std::string(gtk_editable_get_text(GTK_EDITABLE(entry))) == "hi漢字");
  size_t end_idx = app.events.size(), change_idx = app.events.size();
  for (size_t i = ev_before_ibus; i < app.events.size(); ++i) {
    if (nv::text_input::is_text_input_event(app.events[i].ev, NV_TEXT_INPUT_EVENT_COMPOSITION_END)) end_idx = i;
    if (nv::text_input::is_text_input_event(app.events[i].ev, NV_TEXT_INPUT_EVENT_CHANGE)) change_idx = i;
  }
  NV_CHECK(end_idx < change_idx && change_idx < app.events.size());

  // Third composition cancelled via `preedit-end` (no `commit`) emits empty `COMPOSITION_END`.
  g_signal_emit_by_name(im, "preedit-start");
  g_signal_emit_by_name(im, "preedit-end");
  while (g_main_context_iteration(nullptr, FALSE)) {}
  NV_CHECK(!host.is_composing_node(kEntry));
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END, kEntry) == 3u);
  NV_CHECK(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END)->text.empty());

  // Fourth composition aborted by blur emits `COMPOSITION_END` and never leaves composing stuck.
  g_signal_emit_by_name(im, "preedit-start");
  NV_CHECK(host.is_composing_node(kEntry));
  NV_CHECK(host.set_focused_node(0u));
  NV_CHECK(!host.is_composing_node(kEntry));
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END, kEntry) == 4u);

  // Disabling a focused/composing input clears focus + composing and flushes `COMPOSITION_END` + `BLUR`.
  NV_CHECK(host.set_focused_node(kEntry));
  g_signal_emit_by_name(im, "preedit-start");
  NV_CHECK(host.is_composing_node(kEntry));
  const size_t blurs_before = app.count(NV_INTERACTION_EVENT_BLUR, kEntry);
  w.set_bool(kEntry, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(host);
  NV_CHECK(host.focused_node_id() == 0u && !host.is_composing_node(kEntry));
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END, kEntry) == 5u);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_BLUR, kEntry) == blurs_before + 1u);
#else
  NV_CHECK(!GTK_IS_ENTRY(host.widget_for_node_id(kEntry)));
#endif
}

void test_tab_index_order_and_modal_trap() {
  constexpr uint32_t kBtnA = 2u, kBtnB = 3u, kSkip = 4u, kModal = 5u, kModalBtn = 6u;
  ScriptedApp app;
  auto& w = app.w;
  w.create(1u);
  w.create(kBtnA);
  w.set_bool(kBtnA, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  w.set(kBtnA, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_TAB_INDEX, 0u);
  w.create(kBtnB);
  w.set_bool(kBtnB, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  w.set(kBtnB, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_TAB_INDEX, 1u);
  w.create(kSkip);
  w.set_bool(kSkip, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  w.set(kSkip, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_TAB_INDEX,
        static_cast<uint32_t>(static_cast<uint16_t>(static_cast<int16_t>(-1))));
  const uint32_t kids[] = {kBtnA, kBtnB, kSkip};
  w.set_children(1u, kids);

  NvGtkHost host;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_Tab, 0u, static_cast<GdkModifierType>(0)));
  NV_CHECK(host.focused_node_id() == kBtnB);  // positive tab_index first
  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_Tab, 0u, static_cast<GdkModifierType>(0)));
  NV_CHECK(host.focused_node_id() == kBtnA);  // negative tab_index skipped
  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_Tab, 0u, static_cast<GdkModifierType>(0)));
  NV_CHECK(host.focused_node_id() == kBtnB);

  // Empty modal traps & consumes Tab without escaping to background buttons.
  w.create(kModal);
  // An open modal overlay: the runtime publishes it as the `topmost_modal` fact (the only modal scope).
  w.set(kModal, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_LAYER, NV_OVERLAY_LAYER_MODAL);
  w.set(kModal, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS, NV_OVERLAY_FLAGS_OPEN);
  const uint32_t with_empty_modal[] = {kBtnA, kBtnB, kSkip, kModal};
  w.set_children(1u, with_empty_modal);
  flush(host);
  // Opening the modal takes focus off the inert background; Tab is consumed and never leaves it.
  const uint32_t modal_focus = host.focused_node_id();
  NV_CHECK(modal_focus != kBtnA && modal_focus != kBtnB);
  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_Tab, 0u, static_cast<GdkModifierType>(0)));
  NV_CHECK(host.focused_node_id() == modal_focus);

  // Populated modal scopes Tab strictly inside the modal subtree.
  w.create(kModalBtn);
  w.set_bool(kModalBtn, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  const uint32_t mkids[] = {kModalBtn};
  w.set_children(kModal, mkids);
  flush(host);
  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_Tab, 0u, static_cast<GdkModifierType>(0)));
  NV_CHECK(host.focused_node_id() == kModalBtn);
  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_Tab, 0u, static_cast<GdkModifierType>(0)));
  NV_CHECK(host.focused_node_id() == kModalBtn);
}

void test_a11y_relations_live_modal_and_frame0() {
  constexpr uint32_t kDialog = 2u, kTitle = 3u, kDesc = 4u, kList = 5u, kOpt1 = 6u, kLive = 7u;
  ScriptedApp app;
  auto& w = app.w;
  w.create(1u);
  w.create(kDialog);
  w.set(kDialog, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_DIALOG);
  w.set_bool(kDialog, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_MODAL, true);
  w.define_resource(90u, h::kAriaRelationsKind,
                    h::encode_aria_relations(h::AriaRelations{"opts-list", "dlg-title", "dlg-desc", ""}));
  w.set(kDialog, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_RELATIONS, 90u);

  text_node(w, kTitle, "Confirm");
  (void)w.set_str(kTitle, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_ID, "dlg-title");

  text_node(w, kDesc, "Are you sure?");
  (void)w.set_str(kDesc, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_ID, "dlg-desc");

  w.create(kList);
  (void)w.set_str(kList, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_ID, "opts-list");
  w.set(kList, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_LIST_BOX);
  w.define_resource(91u, h::kAriaRelationsKind, h::encode_aria_relations(h::AriaRelations{"", "", "", "opt-1"}));
  w.set(kList, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_RELATIONS, 91u);

  text_node(w, kOpt1, "Yes");
  (void)w.set_str(kOpt1, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_ID, "opt-1");
  w.set(kOpt1, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_OPTION);

  text_node(w, kLive, "Ready");
  w.set(kLive, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LIVE, NV_ARIA_LIVE_POLITE);

  const uint32_t list_kids[] = {kOpt1};
  w.set_children(kList, list_kids);
  const uint32_t dlg_kids[] = {kTitle, kDesc, kList, kLive};
  w.set_children(kDialog, dlg_kids);
  const uint32_t root_kids[] = {kDialog};
  w.set_children(1u, root_kids);

  NvGtkHost host;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  const auto dlg_sem = host.accessibility_info_for_node_id(kDialog);
  NV_CHECK(dlg_sem && dlg_sem->modal);
  NV_CHECK(dlg_sem->labelled_by == "dlg-title" && dlg_sem->described_by == "dlg-desc" &&
            dlg_sem->controls == "opts-list");
  NV_CHECK((host.accessible_relation_targets(kDialog, GTK_ACCESSIBLE_RELATION_LABELLED_BY) ==
             std::vector<GtkWidget*>{host.widget_for_node_id(kTitle)}));
  NV_CHECK((host.accessible_relation_targets(kDialog, GTK_ACCESSIBLE_RELATION_DESCRIBED_BY) ==
             std::vector<GtkWidget*>{host.widget_for_node_id(kDesc)}));
  NV_CHECK((host.accessible_relation_targets(kDialog, GTK_ACCESSIBLE_RELATION_CONTROLS) ==
             std::vector<GtkWidget*>{host.widget_for_node_id(kList)}));
  NV_CHECK((host.accessible_relation_targets(kList, GTK_ACCESSIBLE_RELATION_ACTIVE_DESCENDANT) ==
             std::vector<GtkWidget*>{host.widget_for_node_id(kOpt1)}));

  // Live region announces initial non-empty message and subsequent updates.
  NV_CHECK(host.live_announcement_count() == 1u && host.last_live_announcement() == "Ready");
  (void)app.w.set_str(kLive, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "Saved!");
  flush(host);
  NV_CHECK(host.live_announcement_count() == 2u && host.last_live_announcement() == "Saved!");

  // ABI v6 Frame-0 file save + instant boot (file & bytes) + mismatch/corrupt refusal.
  const ScratchDir scratch("nv-gtk-frame0");
  const std::string f0_path = scratch.file("frame0.nv02");
  NV_CHECK(host.save_frame0_file(f0_path, 42u, 99u));
  NV_CHECK(std::filesystem::exists(f0_path));

  std::ifstream in(f0_path, std::ios::binary);
  std::vector<uint8_t> raw((std::istreambuf_iterator<char>(in)), std::istreambuf_iterator<char>());
  NV_CHECK(!raw.empty());

  NvGtkHost cold_file;
  NV_CHECK(cold_file.boot_frame0_file(f0_path, 42u, 99u));
  NV_CHECK(cold_file.view_count() == host.view_count());
  NV_CHECK(label_text(cold_file.widget_for_node_id(kLive)) == "Saved!");
  NV_CHECK(cold_file.accessibility_info_for_node_id(kDialog)->modal);

  NvGtkHost cold_bytes;
  const uint8_t corrupt[] = {0x4E, 0x56, 0x00, 0xFF};
  NV_CHECK(!cold_bytes.boot_frame0_bytes(corrupt, 42u, 99u));
  NV_CHECK(!cold_bytes.boot_frame0_bytes(raw, 41u, 99u));
  NV_CHECK(cold_bytes.boot_frame0_bytes(raw, 42u, 99u));
  NV_CHECK(cold_bytes.view_count() == host.view_count());
  NV_CHECK(label_text(cold_bytes.widget_for_node_id(kTitle)) == "Confirm");

  NvGtkHost mismatch_file;
  NV_CHECK(!mismatch_file.boot_frame0_file(f0_path, 41u, 99u));
}

void test_external_drag_and_drop() {
  constexpr uint32_t kPlain = 2u, kDrop = 3u;
  ScriptedApp app;
  auto& w = app.w;
  w.create(1u);
  w.create(kPlain);
  w.create(kDrop);
  w.set(kDrop, NV_TABLE_DRAG_DROP_DESC, NV_TABLE_DRAG_DROP_ACCEPT, NV_DRAG_ACCEPT_MASK_FILES);
  w.set(kDrop, NV_TABLE_DRAG_DROP_DESC, NV_TABLE_DRAG_DROP_DROP_EFFECT, NV_DROP_EFFECT_COPY);
  w.set_events(kDrop, NV_TABLE_DRAG_DROP_DESC, NV_TABLE_DRAG_DROP_EVENTS_WORD,
               NV_DRAG_DROP_EVENT_SET_DRAG_ENTER | NV_DRAG_DROP_EVENT_SET_DRAG_OVER |
                   NV_DRAG_DROP_EVENT_SET_DRAG_LEAVE | NV_DRAG_DROP_EVENT_SET_DROP);
  const uint32_t kids[] = {kPlain, kDrop};
  w.set_children(1u, kids);

  NvGtkHost host;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  // Lazy GtkDropTarget attachment: plain node has no drop controller; drop zone has one.
  NV_CHECK(!host.has_drop_target_for_node_id(kPlain));
  NV_CHECK(host.has_drop_target_for_node_id(kDrop));

  const ScratchDir scratch("nv-gtk-dnd");
  const std::string f1 = scratch.file("report.txt");
  const std::string f2 = scratch.file("spec.json");
  {
    std::ofstream(f1, std::ios::binary) << "alpha";
    std::ofstream(f2, std::ios::binary) << "{\"ok\":1}";
  }
  const std::vector<std::string> files{f1, f2};
  NV_CHECK(!host.simulate_external_file_drop(kPlain, files, 10.0f, 10.0f));
  NV_CHECK(host.simulate_external_file_drop(kDrop, files, 24.0f, 36.0f));

  NV_CHECK(app.count(NV_DRAG_DROP_EVENT_DRAG_ENTER, kDrop) == 1u);
  NV_CHECK(app.count(NV_DRAG_DROP_EVENT_DRAG_OVER, kDrop) == 1u);
  NV_CHECK(app.count(NV_DRAG_DROP_EVENT_DROP, kDrop) == 1u);
  NV_CHECK(app.last(NV_DRAG_DROP_EVENT_DRAG_OVER)->bytes.empty());

  const auto* drop_ev = app.last(NV_DRAG_DROP_EVENT_DROP);
  NV_CHECK(drop_ev != nullptr);
  const auto payload = h::decode_drag_payload(drop_ev->bytes);
  NV_CHECK(payload.has_value() && payload->files.size() == 2u);
  NV_CHECK(payload->files[0].name == "report.txt" && payload->files[0].size_bytes == 5u &&
            payload->files[0].mime == "text/plain");
  NV_CHECK(payload->files[1].name == "spec.json" && payload->files[1].size_bytes == 8u &&
            payload->files[1].mime == "application/json");

  // Disabling or detaching DragDrop removes the GtkDropTarget controller cleanly.
  w.set_bool(kDrop, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(host);
  NV_CHECK(!host.has_drop_target_for_node_id(kDrop));
  NV_CHECK(!host.simulate_external_file_drop(kDrop, files, 24.0f, 36.0f));
}

#if NV_MOD_TEXT_INPUT
void test_text_input_chrome_only_updates_and_preedit_end_key_flush() {
  constexpr uint32_t kWrap = 2u, kEntry = 3u;
  ScriptedApp app;
  auto& w = app.w;
  w.create(1u);
  w.create(kWrap);
  w.set(kWrap, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(10, 20, 30));
  w.create(kEntry);
  (void)w.set_str(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "hi");
  (void)w.set_bool(kEntry, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CAPTURES_TEXT_KEYS, true);
  (void)w.set_str(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_PLACEHOLDER, "Search");
  w.set_bool(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SECURE, true);
  w.set_events(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_EVENTS_WORD,
               NV_TEXT_INPUT_EVENT_SET_CHANGE | NV_TEXT_INPUT_EVENT_SET_COMPOSITION_START |
                   NV_TEXT_INPUT_EVENT_SET_COMPOSITION_END);
  w.set_events(kEntry, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               NV_INTERACTION_EVENT_SET_KEY_DOWN);
  const uint32_t w_kids[] = {kEntry};
  w.set_children(kWrap, w_kids);
  const uint32_t r_kids[] = {kWrap};
  w.set_children(1u, r_kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkWidget* entry = host.widget_for_node_id(kEntry);
  GtkIMContext* im = nv::text_input_gtk::im_context_for_node(host, kEntry);
  NV_CHECK(GTK_IS_ENTRY(entry) && im != nullptr && gtk_widget_get_sensitive(entry));

  const auto check_semantics = [&](const char* expected_label, bool expected_disabled) {
    const auto sem = host.accessibility_info_for_node_id(kEntry);
    NV_CHECK(sem.has_value());
    NV_CHECK(sem->role == GTK_ACCESSIBLE_ROLE_TEXT_BOX && sem->placeholder == "Search");
    NV_CHECK(sem->secure && !sem->multiline && !sem->read_only);
    NV_CHECK(sem->disabled == expected_disabled && sem->label == expected_label);
  };
  check_semantics("", false);

  // 1. Chrome-only `interaction.disabled` while composing aborts IME, flips sensitivity, preserves semantics.
  NV_CHECK(host.set_focused_node(kEntry));
  g_signal_emit_by_name(im, "preedit-start");
  NV_CHECK(host.is_composing_node(kEntry));
  w.set_bool(kEntry, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(host);
  NV_CHECK(!gtk_widget_get_sensitive(entry) && !host.is_composing_node(kEntry));
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END, kEntry) == 1u);
  check_semantics("", true);

  w.set_bool(kEntry, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, false);
  flush(host);
  NV_CHECK(gtk_widget_get_sensitive(entry));
  check_semantics("", false);

  // 2. Chrome-only `visual.background`, `accessibility.label`, direct & inherited `nv.typography`.
  w.set(kEntry, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(11, 22, 33));
  (void)w.set_str(kEntry, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LABEL, "Pass");
  flush(host);
  NV_CHECK(host.active_css().find("rgba(11, 22, 33, 1)") != std::string::npos);
  check_semantics("Pass", false);

  w.set_f32(kEntry, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_SIZE, 21.0f);
  flush(host);
  NV_CHECK(host.active_css().find("21px") != std::string::npos);
  check_semantics("Pass", false);

  w.set(kWrap, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(200, 40, 50));
  flush(host);
  NV_CHECK(host.active_css().find("rgba(200, 40, 50, 1)") != std::string::npos);
  check_semantics("Pass", false);

  // 3. Finding #7: `preedit-end` (no `commit`, no idle drain) followed immediately by `handle_gdk_key`
  //    flushes `COMPOSITION_END` strictly BEFORE `KeyDown`.
  NV_CHECK(host.set_focused_node(kEntry));
  g_signal_emit_by_name(im, "preedit-start");
  const size_t ev_before = app.events.size();
  g_signal_emit_by_name(im, "preedit-end");
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END, kEntry) == 1u);  // awaiting commit until key or idle
  (void)host.handle_gdk_key(true, GDK_KEY_a, 0u, static_cast<GdkModifierType>(0));
  NV_CHECK(!host.is_composing_node(kEntry) && app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END, kEntry) == 2u);
  size_t comp_end_idx = app.events.size(), key_down_idx = app.events.size();
  for (size_t i = ev_before; i < app.events.size(); ++i) {
    if (nv::text_input::is_text_input_event(app.events[i].ev, NV_TEXT_INPUT_EVENT_COMPOSITION_END)) comp_end_idx = i;
    if (h::is_interaction_event(app.events[i].ev, NV_INTERACTION_EVENT_KEY_DOWN)) key_down_idx = i;
  }
  NV_CHECK(comp_end_idx < key_down_idx && key_down_idx < app.events.size());
}
#endif

void test_scroll_paging_and_snap() {
  constexpr uint32_t kScroll = 2u, kContent = 3u;
  ScriptedApp app;
  auto& w = app.w;
  w.create(1u);
  w.create(kScroll);
  w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(300.0f));
  w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(100.0f));
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_HORIZONTAL);
  w.set_bool(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_PAGING, true);
  w.set_events(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_EVENTS_WORD,
               NV_SCROLL_EVENT_SET_SCROLL | NV_SCROLL_EVENT_SET_SNAP);
  w.create(kContent);
  w.set(kContent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(900.0f));
  w.set(kContent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(100.0f));
  const uint32_t sc_kids[] = {kContent};
  w.set_children(kScroll, sc_kids);
  const uint32_t root_kids[] = {kScroll};
  w.set_children(1u, root_kids);

  NvGtkHost host(GtkHostConfig{.surface_id = 1u, .width = 300.0f, .height = 100.0f});
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkWidget* sw_w = host.widget_for_node_id(kScroll);
  NV_CHECK(sw_w != nullptr && GTK_IS_SCROLLED_WINDOW(sw_w));
  GtkAdjustment* hadj = gtk_scrolled_window_get_hadjustment(GTK_SCROLLED_WINDOW(sw_w));
  gtk_adjustment_configure(hadj, 0.0, 0.0, 900.0, 10.0, 100.0, 300.0);

  const auto drain_settle = []() {
    for (int i = 0; i < 12; ++i) {
      while (g_main_context_iteration(nullptr, FALSE)) {}
      std::this_thread::sleep_for(std::chrono::milliseconds(10));
    }
    while (g_main_context_iteration(nullptr, FALSE)) {}
  };

  // 1. Paging + Snap listener: user scroll to 180 snaps to 300 and emits SCROLL_EVENT_SNAP.
  app.events.clear();
  gtk_adjustment_set_value(hadj, 180.0);
  drain_settle();
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 300.0, 1.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 1u);
  const auto* snap_ev = app.last(NV_SCROLL_EVENT_SNAP);
  NV_CHECK(snap_ev != nullptr && approx(h::event_payload_f32(snap_ev->ev, 0u), 300.0, 1.0) &&
           approx(h::event_payload_f32(snap_ev->ev, 2u), 900.0, 1.0));

  // 2. Programmatic scroll (`requested_scroll_seq`) emits zero snap events.
  app.events.clear();
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, 600.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 1u);
  flush(host);
  drain_settle();
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 600.0, 1.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // 3. Paging without SNAP listener snaps visually, emits zero snap events.
  w.set_events(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_EVENTS_WORD, NV_SCROLL_EVENT_SET_SCROLL);
  flush(host);
  app.events.clear();
  gtk_adjustment_set_value(hadj, 180.0);
  drain_settle();
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 300.0, 1.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // 4. Non-paging with SNAP listener neither snaps nor emits snap events.
  w.set_bool(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_PAGING, false);
  w.set_events(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_EVENTS_WORD,
               NV_SCROLL_EVENT_SET_SCROLL | NV_SCROLL_EVENT_SET_SNAP);
  flush(host);
  app.events.clear();
  gtk_adjustment_set_value(hadj, 180.0);
  drain_settle();
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 180.0, 1.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // 5. Disabled paging container with SNAP listener emits zero snap events.
  w.set_bool(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_PAGING, true);
  w.set_bool(kScroll, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(host);
  app.events.clear();
  gtk_adjustment_set_value(hadj, 180.0);
  drain_settle();
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // 6. Programmatic `requested_scroll_seq` targeting CURRENT offset cancels an armed settle timer.
  w.set_bool(kScroll, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, false);
  flush(host);
  app.events.clear();
  gtk_adjustment_set_value(hadj, 180.0);
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, 180.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 2u);
  flush(host);
  drain_settle();
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 180.0, 1.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // 7. Root node `Interaction::disabled = true` suppresses snap on descendants.
  w.set_bool(1u, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(host);
  app.events.clear();
  gtk_adjustment_set_value(hadj, 180.0);
  drain_settle();
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 180.0, 1.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);
  w.set_bool(1u, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, false);
  flush(host);

  // 8. `hibernate()` cancels any armed scroll settle timer cleanly.
  app.events.clear();
  gtk_adjustment_set_value(hadj, 180.0);
  host.hibernate();
  drain_settle();
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 180.0, 1.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);
}

}  // namespace

void nv_test_gtk_input_parity() {
  test_keyboard_focus_activation_and_readonly();
  test_ime_preedit_and_controlled_text_guard();
#if NV_MOD_TEXT_INPUT
  test_text_input_chrome_only_updates_and_preedit_end_key_flush();
#endif
  test_tab_index_order_and_modal_trap();
  test_a11y_relations_live_modal_and_frame0();
  test_external_drag_and_drop();
  test_scroll_paging_and_snap();
}
