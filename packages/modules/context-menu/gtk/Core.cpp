// `nv.context_menu` GTK4 `NativeViewComponent` plugin (`GtkPopoverMenu` + `GMenu` +
// `GSimpleActionGroup`, floating `GtkPopover` `MenuAccessory` overlays, and `dismiss_revision`).
#include <nv/context_menu/gtk/component.hpp>

#include <nv/context_menu/accessory_layout.hpp>
#include <nv/context_menu/nv_context_menu_tables.generated.h>
#include <nv/context_menu/state.hpp>
#include <nv/gtk_component_helpers.hpp>

#include <array>
#include <atomic>
#include <cmath>
#include <cstring>
#include <memory>
#include <string>
#include <unordered_set>
#include <vector>

namespace nv::context_menu_gtk {

namespace {

using nv::context_menu::AccessoryAlignment;
using nv::context_menu::AccessoryEdge;
using nv::context_menu::AccessoryRect;
using nv::context_menu::AccessorySize;
using nv::context_menu::AccessoryTransition;
using nv::context_menu::ContextMenuResolvedState;
using nv::context_menu::MenuAccessory;
using nv::context_menu::MenuElementSize;
using nv::context_menu::MenuItem;
using nv::context_menu::MenuItemState;
using nv::gtk::GtkNativeSyncContext;
using nv::gtk::GtkNativeViewComponent;
using nv::gtk::NvGtkHost;

class GtkContextMenuComponent final : public GtkNativeViewComponent {
 public:
  struct MountedAccessory {
    GtkWidget *popover = nullptr, *widget = nullptr, *orig_parent = nullptr;
    GtkEventController* scrub_ctrl = nullptr;
    gulong scrub_handler = 0u;
    double orig_x = 0.0, orig_y = 0.0, orig_opacity = 1.0;
    int orig_req_w = -1, orig_req_h = -1;
    guint anim_tick_id = 0u;
    bool orig_in_fixed = false, orig_can_target = true, orig_visible = true;
  };

  struct PopoverAnimState {
    gint64 start_us = 0, delay_us = 0, duration_us = 180000;
    int slide_dx = 0, slide_dy = 0;
  };

  static void destroy_popover_anim(gpointer data) noexcept { delete static_cast<PopoverAnimState*>(data); }

  static gboolean on_popover_anim_tick(GtkWidget* widget, GdkFrameClock* clock, gpointer data) {
    auto* st = static_cast<PopoverAnimState*>(data);
    if (st == nullptr || widget == nullptr || clock == nullptr) return G_SOURCE_REMOVE;
    const gint64 now_us = gdk_frame_clock_get_frame_time(clock);
    if (st->start_us == 0) st->start_us = now_us + st->delay_us;
    if (now_us < st->start_us) { gtk_widget_set_opacity(widget, 0.0); return G_SOURCE_CONTINUE; }
    const double t = std::clamp(static_cast<double>(now_us - st->start_us) / static_cast<double>(st->duration_us), 0.0, 1.0);
    const double inv = 1.0 - t, eased = 1.0 - inv * inv * inv;
    gtk_widget_set_opacity(widget, eased);
    if (st->slide_dx != 0 || st->slide_dy != 0) {
      gtk_popover_set_offset(GTK_POPOVER(widget), static_cast<int>(std::lround(st->slide_dx * (1.0 - eased))),
                             static_cast<int>(std::lround(st->slide_dy * (1.0 - eased))));
    }
    return t >= 1.0 ? G_SOURCE_REMOVE : G_SOURCE_CONTINUE;
  }

  struct Entry {
    GtkContextMenuComponent* owner = nullptr;
    std::shared_ptr<std::atomic<bool>> alive;
    NvGtkHost* host = nullptr;
    uint32_t id = 0u;
    GtkWidget* widget = nullptr;
    GtkWidget* popover = nullptr;
    GSimpleActionGroup* action_group = nullptr;
    GtkGesture* click_gesture = nullptr;
    GtkGesture* long_press_gesture = nullptr;
    GtkEventController* key_controller = nullptr;
    GtkEventController* scrub_ctrl = nullptr;
    gulong click_handler = 0u, long_press_handler = 0u, key_handler = 0u, popover_closed_handler = 0u, scrub_handler = 0u;
    bool popover_open = false, synced = false, scrub_active = false;
    uint8_t scrub_pointer_type = NV_POINTER_TYPE_MOUSE;
    uint32_t scrub_button = 0u;
    ContextMenuResolvedState state;
    std::vector<std::unique_ptr<MountedAccessory>> active_accessories;
  };

  ~GtkContextMenuComponent() override {
    alive_->store(false, std::memory_order_release);
    clear();
  }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_CONTEXT_MENU_KEY; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] GtkWidget* child_container(GtkWidget* const& widget) const noexcept override {
    return widget;
  }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, bool full) override {
    cache_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources, full);
  }

  void mount_batch(GtkNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<GtkWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      GtkWidget* widget = gtk_fixed_new();
      auto entry = std::make_unique<Entry>();
      entry->owner = this;
      entry->alive = alive_;
      entry->host = ctx.host;
      entry->id = it.id;
      entry->widget = widget;
      g_object_add_weak_pointer(G_OBJECT(widget), reinterpret_cast<gpointer*>(&entry->widget));

      entry->action_group = g_simple_action_group_new();
      gtk_widget_insert_action_group(widget, "nvcm", G_ACTION_GROUP(entry->action_group));

      // Secondary click (button 3).
      entry->click_gesture = gtk_gesture_click_new();
      gtk_gesture_single_set_button(GTK_GESTURE_SINGLE(entry->click_gesture), GDK_BUTTON_SECONDARY);
      entry->click_handler = g_signal_connect(entry->click_gesture, "pressed",
                                              host::to_gcallback(&on_secondary_pressed), entry.get());
      gtk_widget_add_controller(widget, GTK_EVENT_CONTROLLER(entry->click_gesture));

      // Touch long-press.
      entry->long_press_gesture = gtk_gesture_long_press_new();
      entry->long_press_handler = g_signal_connect(entry->long_press_gesture, "pressed",
                                                   host::to_gcallback(&on_long_pressed), entry.get());
      gtk_widget_add_controller(widget, GTK_EVENT_CONTROLLER(entry->long_press_gesture));

      // Keyboard Menu / Shift+F10.
      entry->key_controller = gtk_event_controller_key_new();
      entry->key_handler =
          g_signal_connect(entry->key_controller, "key-pressed", host::to_gcallback(&on_key_pressed), entry.get());
      gtk_widget_add_controller(widget, entry->key_controller);

      entries_.insert(it.id, widget, std::move(entry));
      *it.handle = widget;
    }
  }

  void sync_batch(GtkNativeSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<GtkWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) {
      cache_.erase(id);
      entries_.teardown(id, css_, disconnect_entry);
    }

    ContextMenuResolvedState next;
    for (const auto& it : items) {
      Entry* ep = entries_.find(it.id);
      if (ep == nullptr || ep->widget == nullptr) continue;
      Entry& e = *ep;
      e.host = ctx.host;
      if (!nv::context_menu::resolve_state(scene, tables, table, it.index, cache_.find(it.id), next)) {
        continue;
      }
      const bool def_changed = !(e.state.deferred == next.deferred);
      const bool dismiss_bumped = e.synced && e.state.dismiss_revision != next.dismiss_revision;
      e.state = std::move(next);
      e.synced = true;

      if (e.popover_open && e.popover != nullptr) {
        if (e.state.effective_disabled() || dismiss_bumped) {
          dismiss_accessories(e);
          gtk_popover_popdown(GTK_POPOVER(e.popover));
        } else if (def_changed) {
          rebuild_popover_model(e, false);
        }
      }
    }
  }

  void unmount_batch(GtkNativeSyncContext&, std::span<host::UnmountItem<GtkWidget*>> items) override {
    for (const auto& it : items) cache_.erase(it.id);
    entries_.unmount_all(items, css_, disconnect_entry);
  }

  void clear() noexcept override {
    cache_.clear();
    entries_.clear(css_, disconnect_entry);
  }

 private:
  static void dispatch_event(Entry& e, uint32_t event_id, uint32_t w0 = 0u) {
    if (e.host == nullptr || !e.alive || !e.alive->load(std::memory_order_acquire)) return;
    const std::array<uint32_t, 6> words{w0, 0u, 0u, 0u, 0u, 0u};
    (void)e.host->dispatch_table_event(NV_TABLE_CONTEXT_MENU_KEY, e.id, event_id, words);
  }

  static bool event_to_widget_point(GtkWidget* src, GdkEvent* ev, GtkWidget* dst, graphene_point_t& out) noexcept {
    double sx = 0.0, sy = 0.0;
    if (src == nullptr || dst == nullptr || gdk_event_get_position(ev, &sx, &sy) == FALSE) return false;
    if (GtkNative* nat = gtk_widget_get_native(src)) {
      double nx = 0.0, ny = 0.0;
      gtk_native_get_surface_transform(nat, &nx, &ny);
      graphene_point_t np = GRAPHENE_POINT_INIT(static_cast<float>(sx - nx), static_cast<float>(sy - ny));
      if (gtk_widget_compute_point(GTK_WIDGET(nat), dst, &np, &out)) return true;
    }
    graphene_point_t sp = GRAPHENE_POINT_INIT(static_cast<float>(sx), static_cast<float>(sy));
    if (gtk_widget_compute_point(src, dst, &sp, &out)) return true;
    out = sp;
    return true;
  }

  static uint32_t accessory_node_at(Entry& e, GtkWidget* ref_w, const graphene_point_t& pt) noexcept {
    if (e.host == nullptr || ref_w == nullptr) return 0u;
    for (auto rit = e.active_accessories.rbegin(); rit != e.active_accessories.rend(); ++rit) {
      GtkWidget* acc = (*rit)->widget;
      if (acc == nullptr || !gtk_widget_get_can_target(acc) || !gtk_widget_get_visible(acc)) continue;
      graphene_point_t local{};
      if (!gtk_widget_compute_point(ref_w, acc, &pt, &local)) continue;
      if (GtkWidget* picked = gtk_widget_pick(acc, local.x, local.y, GTK_PICK_DEFAULT)) {
        if (const uint32_t nid = e.host->node_id_for_widget(picked); nid != 0u) return nid;
      }
    }
    return 0u;
  }

  static void cancel_scrub(Entry& e) noexcept {
    if (!e.scrub_active) return;
    e.scrub_active = false;
    if (e.host != nullptr && e.alive && e.alive->load(std::memory_order_acquire)) {
      (void)e.host->dispatch_pointer_scrub(NV_INTERACTION_EVENT_POINTER_CANCEL, 0.0f, 0.0f, 1u, e.scrub_pointer_type, 0u);
    }
  }

  static gboolean on_popover_scrub_event(GtkEventControllerLegacy* ctrl, GdkEvent* ev, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || !e->scrub_active || !e->alive || !e->alive->load(std::memory_order_acquire) || e->host == nullptr) return FALSE;
    const GdkEventType ty = gdk_event_get_event_type(ev);
    GtkWidget* src = gtk_event_controller_get_widget(GTK_EVENT_CONTROLLER(ctrl));
    GtkWidget* host_w = e->host->host_widget();
    graphene_point_t hpt = GRAPHENE_POINT_INIT_ZERO;
    const bool has_pos = event_to_widget_point(src, ev, host_w, hpt);
    const bool is_mouse = e->scrub_pointer_type == NV_POINTER_TYPE_MOUSE;
    if ((is_mouse && ty == GDK_MOTION_NOTIFY) || (!is_mouse && ty == GDK_TOUCH_UPDATE)) {
      if (is_mouse && (gdk_event_get_modifier_state(ev) & GDK_BUTTON3_MASK) == 0) { cancel_scrub(*e); return FALSE; }
      const uint32_t node = has_pos ? accessory_node_at(*e, host_w, hpt) : 0u;
      (void)e->host->dispatch_pointer_scrub(NV_INTERACTION_EVENT_POINTER_MOVE, hpt.x, hpt.y, 1u, e->scrub_pointer_type, node);
      return FALSE;
    }
    if ((is_mouse && ty == GDK_BUTTON_RELEASE && gdk_button_event_get_button(ev) == e->scrub_button) ||
        (!is_mouse && ty == GDK_TOUCH_END)) {
      const auto alive = e->alive;
      GtkWidget* pop = e->popover != nullptr ? GTK_WIDGET(g_object_ref(e->popover)) : nullptr;
      const uint32_t node = has_pos ? accessory_node_at(*e, host_w, hpt) : 0u;
      e->scrub_active = false;
      const uint32_t out = e->host->dispatch_pointer_scrub(NV_INTERACTION_EVENT_POINTER_UP, hpt.x, hpt.y, 1u, e->scrub_pointer_type, node);
      const bool pressed = (out & NV_POINTER_OUTCOME_PRESSED) != 0u;
      if (pressed && pop != nullptr && alive->load(std::memory_order_acquire)) gtk_popover_popdown(GTK_POPOVER(pop));
      if (pop != nullptr) g_object_unref(pop);
      return pressed ? TRUE : FALSE;
    }
    if (ty == GDK_TOUCH_CANCEL || ty == GDK_GRAB_BROKEN) cancel_scrub(*e);
    return FALSE;
  }

  static void dismiss_accessories(Entry& e) noexcept {
    cancel_scrub(e);
    for (auto rit = e.active_accessories.rbegin(); rit != e.active_accessories.rend(); ++rit) {
      MountedAccessory& m = **rit;
      GtkWidget* w = m.widget;
      if (w != nullptr) { g_object_ref(w); g_object_remove_weak_pointer(G_OBJECT(w), reinterpret_cast<gpointer*>(&m.widget)); }
      if (m.popover != nullptr) {
        GtkWidget* pop = m.popover;
        if (m.scrub_ctrl != nullptr && m.scrub_handler != 0u) { g_signal_handler_disconnect(m.scrub_ctrl, m.scrub_handler); m.scrub_handler = 0u; }
        if (m.scrub_ctrl != nullptr) { gtk_widget_remove_controller(pop, m.scrub_ctrl); m.scrub_ctrl = nullptr; }
        if (m.anim_tick_id != 0u) { gtk_widget_remove_tick_callback(pop, m.anim_tick_id); m.anim_tick_id = 0u; }
        g_object_remove_weak_pointer(G_OBJECT(pop), reinterpret_cast<gpointer*>(&m.popover));
        gtk_popover_popdown(GTK_POPOVER(pop)); gtk_popover_set_child(GTK_POPOVER(pop), nullptr); gtk_widget_unparent(pop); m.popover = nullptr;
      }
      GtkWidget* orig_parent = m.orig_parent;
      if (orig_parent != nullptr) g_object_remove_weak_pointer(G_OBJECT(orig_parent), reinterpret_cast<gpointer*>(&m.orig_parent));
      if (w != nullptr) {
        gtk_widget_set_size_request(w, m.orig_req_w, m.orig_req_h); gtk_widget_set_opacity(w, m.orig_opacity);
        gtk_widget_set_can_target(w, m.orig_can_target ? TRUE : FALSE); gtk_widget_set_visible(w, m.orig_visible ? TRUE : FALSE);
        if (orig_parent != nullptr && gtk_widget_get_parent(w) == nullptr) {
          if (m.orig_in_fixed && GTK_IS_FIXED(orig_parent)) gtk_fixed_put(GTK_FIXED(orig_parent), w, m.orig_x, m.orig_y);
          else if (GTK_IS_BOX(orig_parent)) gtk_box_append(GTK_BOX(orig_parent), w);
          else gtk_widget_set_parent(w, orig_parent);
        }
        g_object_unref(w);
      }
    }
    e.active_accessories.clear();
  }

  static void present_accessories(Entry& e, double menu_x, double menu_y) {
    dismiss_accessories(e);
    if (e.host == nullptr || e.widget == nullptr || e.state.spec.accessories.empty()) return;

    std::vector<MenuAccessory> valid;
    std::vector<GtkWidget*> widgets;
    std::vector<AccessorySize> sizes;
    std::unordered_set<GtkWidget*> seen;
    for (const auto& acc : e.state.spec.accessories) {
      GtkWidget* w = e.host->widget_for_node_id(acc.node_id);
      if (w == nullptr || w == e.widget || gtk_widget_is_ancestor(e.widget, w) || !seen.insert(w).second) {
        continue;
      }
      int nat_w = gtk_widget_get_width(w);
      int nat_h = gtk_widget_get_height(w);
      if (nat_w <= 0 || nat_h <= 0) {
        int mw = 0, nw = 0, mh = 0, nh = 0;
        gtk_widget_measure(w, GTK_ORIENTATION_HORIZONTAL, -1, &mw, &nw, nullptr, nullptr);
        gtk_widget_measure(w, GTK_ORIENTATION_VERTICAL, -1, &mh, &nh, nullptr, nullptr);
        nat_w = nw > 0 ? nw : mw;
        nat_h = nh > 0 ? nh : mh;
      }
      valid.push_back(acc);
      widgets.push_back(w);
      sizes.push_back(AccessorySize{static_cast<float>(nat_w), static_cast<float>(nat_h)});
    }
    if (valid.empty()) return;

    const float anchor_w = static_cast<float>(std::max(1, gtk_widget_get_width(e.widget)));
    const float anchor_h = static_cast<float>(std::max(1, gtk_widget_get_height(e.widget)));
    const AccessoryRect preview_rect{0.0f, 0.0f, anchor_w, anchor_h};
    const float menu_w = nv::context_menu::policy_min_width_px();
    const float menu_h = nv::context_menu::estimate_menu_height_px(e.state.spec.items, e.state.spec.title);
    const AccessoryRect menu_rect{static_cast<float>(menu_x), static_cast<float>(menu_y), menu_w, menu_h};

    AccessoryRect viewport{};
    if (GtkWidget* root_w = e.host->host_widget()) {
      const int rw = gtk_widget_get_width(root_w);
      const int rh = gtk_widget_get_height(root_w);
      if (rw > 0 && rh > 0) {
        const graphene_point_t zero = GRAPHENE_POINT_INIT(0.0f, 0.0f);
        graphene_point_t pt{};
        if (gtk_widget_compute_point(root_w, e.widget, &zero, &pt)) {
          viewport = AccessoryRect{pt.x, pt.y, static_cast<float>(rw), static_cast<float>(rh)};
        }
      }
    }

    const auto rects = nv::context_menu::compute_accessory_rects(
        valid, sizes, preview_rect, menu_rect, viewport, nv::context_menu::policy_viewport_margin_px(), e.state.rtl);

    for (size_t i = 0u; i < valid.size(); ++i) {
      const auto& acc = valid[i];
      GtkWidget* w = widgets[i];
      const auto& r = rects[i];

      auto m = std::make_unique<MountedAccessory>();
      m->widget = w;
      m->orig_parent = gtk_widget_get_parent(w);
      m->orig_opacity = gtk_widget_get_opacity(w);
      gtk_widget_get_size_request(w, &m->orig_req_w, &m->orig_req_h);
      m->orig_can_target = gtk_widget_get_can_target(w) != FALSE;
      m->orig_visible = gtk_widget_get_visible(w) != FALSE;
      if (m->orig_parent != nullptr && GTK_IS_FIXED(m->orig_parent)) {
        m->orig_in_fixed = true;
        gtk_fixed_get_child_position(GTK_FIXED(m->orig_parent), w, &m->orig_x, &m->orig_y);
      }

      g_object_ref(w);
      if (m->orig_parent != nullptr) {
        if (m->orig_in_fixed) gtk_fixed_remove(GTK_FIXED(m->orig_parent), w);
        else if (GTK_IS_BOX(m->orig_parent)) gtk_box_remove(GTK_BOX(m->orig_parent), w);
        else gtk_widget_unparent(w);
      }
      gtk_widget_set_opacity(w, 1.0);
      gtk_widget_set_can_target(w, acc.interactive ? TRUE : FALSE);
      gtk_widget_set_visible(w, TRUE);
      const int pw = std::max(1, static_cast<int>(std::lround(r.width)));
      const int ph = std::max(1, static_cast<int>(std::lround(r.height)));
      const bool stretched = acc.alignment == AccessoryAlignment::StretchTarget || acc.alignment == AccessoryAlignment::StretchScreen;
      if (stretched) gtk_widget_set_size_request(w, pw, ph);

      GtkWidget* pop = gtk_popover_new();
      gtk_popover_set_has_arrow(GTK_POPOVER(pop), FALSE);
      gtk_popover_set_autohide(GTK_POPOVER(pop), FALSE);
      gtk_widget_set_can_target(pop, acc.interactive ? TRUE : FALSE);
      if (stretched) gtk_widget_set_size_request(pop, pw, ph);
      gtk_popover_set_child(GTK_POPOVER(pop), w);
      g_object_unref(w);
      gtk_widget_set_parent(pop, e.widget);

      GdkRectangle pt{static_cast<int>(std::lround(r.x)), static_cast<int>(std::lround(r.y)), pw, 1};
      gtk_popover_set_pointing_to(GTK_POPOVER(pop), &pt);
      gtk_popover_set_position(GTK_POPOVER(pop), GTK_POS_BOTTOM);

      if (acc.transition == AccessoryTransition::None) {
        gtk_widget_set_opacity(pop, 1.0);
        gtk_popover_popup(GTK_POPOVER(pop));
      } else {
        const AccessoryRect& target_rect =
            (acc.location == nv::context_menu::AccessoryLocation::Preview && !preview_rect.empty()) ? preview_rect : menu_rect;
        const AccessoryEdge edge = nv::context_menu::resolve_accessory_edge(
            acc.edge, target_rect, viewport, nv::context_menu::policy_viewport_margin_px());
        auto* anim = new PopoverAnimState{};
        anim->delay_us = static_cast<gint64>(std::min<uint32_t>(acc.transition_delay_ms, nv::context_menu::kMaxTransitionDelayMs)) * 1000;
        anim->duration_us = (acc.transition == AccessoryTransition::Fade) ? 180000 : 200000;
        if (acc.transition == AccessoryTransition::Slide) {
          if (edge == AccessoryEdge::Bottom) anim->slide_dy = -10;
          else if (edge == AccessoryEdge::Leading) anim->slide_dx = e.state.rtl ? -10 : 10;
          else if (edge == AccessoryEdge::Trailing) anim->slide_dx = e.state.rtl ? 10 : -10;
          else anim->slide_dy = 10;
        } else if (acc.transition == AccessoryTransition::FadeScale) anim->slide_dy = 4;
        gtk_widget_set_opacity(pop, 0.0);
        if (anim->slide_dx != 0 || anim->slide_dy != 0) gtk_popover_set_offset(GTK_POPOVER(pop), anim->slide_dx, anim->slide_dy);
        gtk_popover_popup(GTK_POPOVER(pop));
        m->anim_tick_id = gtk_widget_add_tick_callback(pop, &on_popover_anim_tick, anim, &destroy_popover_anim);
      }

      m->popover = pop;
      if (acc.interactive) {
        m->scrub_ctrl = gtk_event_controller_legacy_new();
        gtk_event_controller_set_propagation_phase(m->scrub_ctrl, GTK_PHASE_CAPTURE);
        m->scrub_handler = g_signal_connect(m->scrub_ctrl, "event", host::to_gcallback(&on_popover_scrub_event), &e);
        gtk_widget_add_controller(pop, m->scrub_ctrl);
      }
      g_object_add_weak_pointer(G_OBJECT(m->popover), reinterpret_cast<gpointer*>(&m->popover));
      g_object_add_weak_pointer(G_OBJECT(m->widget), reinterpret_cast<gpointer*>(&m->widget));
      if (m->orig_parent != nullptr) g_object_add_weak_pointer(G_OBJECT(m->orig_parent), reinterpret_cast<gpointer*>(&m->orig_parent));
      e.active_accessories.push_back(std::move(m));
    }
  }

  static void on_action_activate(GSimpleAction* action, GVariant*, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || !e->alive || !e->alive->load(std::memory_order_acquire) || e->state.effective_disabled()) {
      return;
    }
    const char* name = g_action_get_name(G_ACTION(action));
    if (name == nullptr || std::strncmp(name, "act_", 4) != 0) return;
    char* end = nullptr;
    const unsigned long parsed = std::strtoul(name + 4, &end, 10);
    if (end == name + 4) return;
    dispatch_event(*e, NV_CONTEXT_MENU_EVENT_ACTION, static_cast<uint32_t>(parsed));
  }

  static void append_items_to_gmenu(Entry& e, GMenu* target, const std::vector<MenuItem>& items, bool emit_deferred,
                                    size_t depth, std::unordered_set<uint32_t>& visited, uint32_t& action_seq) {
    if (depth > nv::context_menu::kMaxDepth) return;
    GMenu* current_section = g_menu_new();
    auto flush_section = [&]() {
      if (g_menu_model_get_n_items(G_MENU_MODEL(current_section)) > 0) {
        g_menu_append_section(target, nullptr, G_MENU_MODEL(current_section));
        g_object_unref(current_section);
        current_section = g_menu_new();
      }
    };

    for (const auto& it : items) {
      if (it.kind == nv::context_menu::kElementSeparator) { flush_section(); }
      else if (it.kind == nv::context_menu::kElementDeferred) {
        if (visited.contains(it.id)) continue;
        if (const auto* resolved = e.state.deferred.find(it.id)) {
          visited.insert(it.id);
          append_items_to_gmenu(e, current_section, *resolved, false, depth + 1u, visited, action_seq);
          visited.erase(it.id);
        } else {
          g_menu_append(current_section, "Loading\u2026", nullptr);
          if (emit_deferred) dispatch_event(e, NV_CONTEXT_MENU_EVENT_DEFERRED_REQUEST, it.id);
        }
      } else if (it.kind == nv::context_menu::kElementAction) {
        if (it.is_hidden()) continue;
        const std::string act_name = "act_" + std::to_string(it.id) + "_" + std::to_string(action_seq++);
        GSimpleAction* act = (it.state != MenuItemState::Off)
            ? g_simple_action_new_stateful(act_name.c_str(), nullptr, g_variant_new_boolean(it.state == MenuItemState::On ? TRUE : FALSE))
            : g_simple_action_new(act_name.c_str(), nullptr);
        g_simple_action_set_enabled(act, it.is_disabled() ? FALSE : TRUE);
        g_signal_connect(act, "activate", host::to_gcallback(&on_action_activate), &e);
        g_action_map_add_action(G_ACTION_MAP(e.action_group), G_ACTION(act));
        g_object_unref(act);
        const std::string label = (it.state == MenuItemState::Mixed) ? ("\u2212 " + it.title) : it.title;
        GMenuItem* mi = g_menu_item_new(label.c_str(), ("nvcm." + act_name).c_str());
        if (!it.icon.empty()) { GIcon* gicon = g_themed_icon_new(it.icon.c_str()); g_menu_item_set_icon(mi, gicon); g_object_unref(gicon); }
        g_menu_append_item(current_section, mi); g_object_unref(mi);
      } else if (it.kind == nv::context_menu::kElementSubmenu) {
        if (it.is_display_inline()) {
          flush_section();
          GMenu* sec = g_menu_new();
          append_items_to_gmenu(e, sec, it.children, emit_deferred, depth + 1u, visited, action_seq);
          const char* title = it.title.empty() ? nullptr : it.title.c_str();
          if (it.preferred_element_size == MenuElementSize::Small) {
            GMenuItem* si = g_menu_item_new_section(title, G_MENU_MODEL(sec));
            g_menu_item_set_attribute(si, "display-hint", "s", "horizontal-buttons");
            g_menu_append_item(target, si); g_object_unref(si);
          } else g_menu_append_section(target, title, G_MENU_MODEL(sec));
          g_object_unref(sec);
        } else {
          GMenu* sub = g_menu_new();
          append_items_to_gmenu(e, sub, it.children, emit_deferred, depth + 1u, visited, action_seq);
          if (!it.icon.empty()) {
            GMenuItem* si = g_menu_item_new_submenu(it.title.c_str(), G_MENU_MODEL(sub));
            GIcon* gicon = g_themed_icon_new(it.icon.c_str()); g_menu_item_set_icon(si, gicon); g_object_unref(gicon);
            g_menu_append_item(current_section, si); g_object_unref(si);
          } else g_menu_append_submenu(current_section, it.title.c_str(), G_MENU_MODEL(sub));
          g_object_unref(sub);
        }
      }
    }
    flush_section(); g_object_unref(current_section);
  }

  static void rebuild_popover_model(Entry& e, bool emit_deferred) {
    if (e.action_group != nullptr) {
      if (e.widget != nullptr) gtk_widget_insert_action_group(e.widget, "nvcm", nullptr);
      g_object_unref(e.action_group);
    }
    e.action_group = g_simple_action_group_new();
    if (e.widget != nullptr) gtk_widget_insert_action_group(e.widget, "nvcm", G_ACTION_GROUP(e.action_group));
    GMenu* root = g_menu_new(); std::unordered_set<uint32_t> visited; uint32_t action_seq = 0u;
    const std::vector<MenuItem> items = e.state.spec.items;
    if (!e.state.spec.title.empty()) {
      GMenu* titled = g_menu_new();
      append_items_to_gmenu(e, titled, items, emit_deferred, 0u, visited, action_seq);
      g_menu_append_section(root, e.state.spec.title.c_str(), G_MENU_MODEL(titled));
      g_object_unref(titled);
    } else append_items_to_gmenu(e, root, items, emit_deferred, 0u, visited, action_seq);
    if (e.popover == nullptr) {
      e.popover = gtk_popover_menu_new_from_model(G_MENU_MODEL(root));
      gtk_widget_set_parent(e.popover, e.widget);
      gtk_popover_set_has_arrow(GTK_POPOVER(e.popover), FALSE);
      e.popover_closed_handler = g_signal_connect(e.popover, "closed", host::to_gcallback(&on_popover_closed), &e);
      e.scrub_ctrl = gtk_event_controller_legacy_new();
      gtk_event_controller_set_propagation_phase(e.scrub_ctrl, GTK_PHASE_CAPTURE);
      e.scrub_handler = g_signal_connect(e.scrub_ctrl, "event", host::to_gcallback(&on_popover_scrub_event), &e);
      gtk_widget_add_controller(e.popover, e.scrub_ctrl);
    } else {
      gtk_popover_menu_set_menu_model(GTK_POPOVER_MENU(e.popover), G_MENU_MODEL(root));
    }
    g_object_unref(root);
  }

  static void open_at(Entry& e, double x, double y, bool start_scrub = false, uint8_t pointer_type = NV_POINTER_TYPE_MOUSE) {
    if (e.widget == nullptr || e.state.effective_disabled() || e.state.spec.items.empty()) return;
    dispatch_event(e, NV_CONTEXT_MENU_EVENT_WILL_OPEN);
    rebuild_popover_model(e, true);
    GdkRectangle rect{static_cast<int>(x), static_cast<int>(y), 1, 1};
    gtk_popover_set_pointing_to(GTK_POPOVER(e.popover), &rect);
    e.popover_open = true;
    gtk_popover_popup(GTK_POPOVER(e.popover));
    present_accessories(e, x, y);
    if (start_scrub && !e.active_accessories.empty() && e.host != nullptr) {
      e.scrub_active = true; e.scrub_pointer_type = pointer_type;
      e.scrub_button = (pointer_type == NV_POINTER_TYPE_MOUSE) ? static_cast<uint32_t>(GDK_BUTTON_SECONDARY) : 0u;
      graphene_point_t src_pt = GRAPHENE_POINT_INIT(static_cast<float>(x), static_cast<float>(y)), hpt = src_pt;
      if (GtkWidget* hw = e.host->host_widget()) (void)gtk_widget_compute_point(e.widget, hw, &src_pt, &hpt);
      (void)e.host->dispatch_pointer_scrub(NV_INTERACTION_EVENT_POINTER_DOWN, hpt.x, hpt.y, 1u, pointer_type, 0u);
    }
    dispatch_event(e, NV_CONTEXT_MENU_EVENT_DID_OPEN);
  }

  static void open_if_alive(gpointer data, double x, double y, bool start_scrub, uint8_t pointer_type) {
    auto* e = static_cast<Entry*>(data);
    if (e != nullptr && e->alive && e->alive->load(std::memory_order_acquire)) open_at(*e, x, y, start_scrub, pointer_type);
  }

  static void on_secondary_pressed(GtkGestureClick*, int, double x, double y, gpointer data) {
    open_if_alive(data, x, y, true, NV_POINTER_TYPE_MOUSE);
  }

  static void on_long_pressed(GtkGestureLongPress*, double x, double y, gpointer data) {
    open_if_alive(data, x, y, true, NV_POINTER_TYPE_TOUCH);
  }

  static gboolean on_key_pressed(GtkEventControllerKey*, guint keyval, guint, GdkModifierType state, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || !e->alive || !e->alive->load(std::memory_order_acquire)) return FALSE;
    const bool shift = (state & GDK_SHIFT_MASK) != 0;
    if (keyval == GDK_KEY_Menu || (shift && keyval == GDK_KEY_F10)) {
      open_at(*e, 8.0, 8.0);
      return TRUE;
    }
    return FALSE;
  }

  static void on_popover_closed(GtkPopover*, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || !e->alive || !e->alive->load(std::memory_order_acquire) || !e->popover_open) return;
    e->popover_open = false;
    dismiss_accessories(*e);
    dispatch_event(*e, NV_CONTEXT_MENU_EVENT_WILL_CLOSE);
    dispatch_event(*e, NV_CONTEXT_MENU_EVENT_DID_CLOSE);
  }

  static void disconnect_entry(Entry& e) noexcept {
    e.owner = nullptr; e.host = nullptr;
    dismiss_accessories(e);
    if (e.click_gesture != nullptr && e.click_handler != 0u) { g_signal_handler_disconnect(e.click_gesture, e.click_handler); e.click_handler = 0u; }
    if (e.long_press_gesture != nullptr && e.long_press_handler != 0u) { g_signal_handler_disconnect(e.long_press_gesture, e.long_press_handler); e.long_press_handler = 0u; }
    if (e.key_controller != nullptr && e.key_handler != 0u) { g_signal_handler_disconnect(e.key_controller, e.key_handler); e.key_handler = 0u; }
    if (e.widget != nullptr) {
      if (e.click_gesture != nullptr) gtk_widget_remove_controller(e.widget, GTK_EVENT_CONTROLLER(e.click_gesture));
      if (e.long_press_gesture != nullptr) gtk_widget_remove_controller(e.widget, GTK_EVENT_CONTROLLER(e.long_press_gesture));
      if (e.key_controller != nullptr) gtk_widget_remove_controller(e.widget, e.key_controller);
      gtk_widget_insert_action_group(e.widget, "nvcm", nullptr);
    }
    e.click_gesture = e.long_press_gesture = nullptr; e.key_controller = nullptr;
    if (e.popover != nullptr) {
      if (e.scrub_ctrl != nullptr && e.scrub_handler != 0u) { g_signal_handler_disconnect(e.scrub_ctrl, e.scrub_handler); e.scrub_handler = 0u; }
      if (e.scrub_ctrl != nullptr) { gtk_widget_remove_controller(e.popover, e.scrub_ctrl); e.scrub_ctrl = nullptr; }
      if (e.popover_closed_handler != 0u) { g_signal_handler_disconnect(e.popover, e.popover_closed_handler); e.popover_closed_handler = 0u; }
      gtk_widget_unparent(e.popover);
      e.popover = nullptr;
    }
    if (e.action_group != nullptr) { g_object_unref(e.action_group); e.action_group = nullptr; }
    nv::gtk_util::release_weak_ref(e.widget);
  }

  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  nv::context_menu::ContextMenuCache cache_;
  nv::gtk_util::ScopedCssStore css_;
  nv::gtk_util::NativeWidgetMap<Entry> entries_;
};

}  // namespace

std::unique_ptr<GtkNativeViewComponent> make_context_menu_component() {
  return std::make_unique<GtkContextMenuComponent>();
}

}  // namespace nv::context_menu_gtk
