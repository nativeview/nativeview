// `nv.context_menu` GTK4 `NativeViewComponent` plugin (`GtkPopoverMenu` + `GMenu` + `GSimpleActionGroup`).
#include <nv/context_menu/gtk/component.hpp>

#include <nv/context_menu/nv_context_menu_tables.generated.h>
#include <nv/context_menu/state.hpp>
#include <nv/gtk_component_helpers.hpp>

#include <array>
#include <atomic>
#include <cstring>
#include <memory>
#include <string>
#include <unordered_set>
#include <vector>

namespace nv::context_menu_gtk {

namespace {

using nv::context_menu::ContextMenuResolvedState;
using nv::context_menu::MenuItem;
using nv::context_menu::MenuItemState;
using nv::gtk::GtkNativeSyncContext;
using nv::gtk::GtkNativeViewComponent;
using nv::gtk::NvGtkHost;

class GtkContextMenuComponent final : public GtkNativeViewComponent {
 public:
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
    gulong click_handler = 0u;
    gulong long_press_handler = 0u;
    gulong key_handler = 0u;
    gulong popover_closed_handler = 0u;
    bool popover_open = false;
    bool synced = false;
    ContextMenuResolvedState state;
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
      e.state = std::move(next);
      e.synced = true;

      if (e.popover_open && e.popover != nullptr) {
        if (e.state.effective_disabled()) {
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
      if (it.kind == nv::context_menu::kElementSeparator) {
        flush_section();
      } else if (it.kind == nv::context_menu::kElementDeferred) {
        if (visited.contains(it.id)) continue;
        const auto* resolved = e.state.deferred.find(it.id);
        if (resolved != nullptr) {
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
        const std::string detailed = "nvcm." + act_name;
        GSimpleAction* act = (it.state != MenuItemState::Off)
                                 ? g_simple_action_new_stateful(
                                       act_name.c_str(), nullptr,
                                       g_variant_new_boolean(it.state == MenuItemState::On ? TRUE : FALSE))
                                 : g_simple_action_new(act_name.c_str(), nullptr);
        g_simple_action_set_enabled(act, it.is_disabled() ? FALSE : TRUE);
        g_signal_connect(act, "activate", host::to_gcallback(&on_action_activate), &e);
        g_action_map_add_action(G_ACTION_MAP(e.action_group), G_ACTION(act));
        g_object_unref(act);

        std::string label = it.title;
        if (it.state == MenuItemState::Mixed) label = "\u2212 " + label;
        GMenuItem* mi = g_menu_item_new(label.c_str(), detailed.c_str());
        if (!it.icon.empty()) {
          GIcon* gicon = g_themed_icon_new(it.icon.c_str());
          g_menu_item_set_icon(mi, gicon);
          g_object_unref(gicon);
        }
        g_menu_append_item(current_section, mi);
        g_object_unref(mi);
      } else if (it.kind == nv::context_menu::kElementSubmenu) {
        if (it.is_display_inline()) {
          flush_section();
          GMenu* sec = g_menu_new();
          append_items_to_gmenu(e, sec, it.children, emit_deferred, depth + 1u, visited, action_seq);
          g_menu_append_section(target, it.title.empty() ? nullptr : it.title.c_str(), G_MENU_MODEL(sec));
          g_object_unref(sec);
        } else {
          GMenu* sub = g_menu_new();
          append_items_to_gmenu(e, sub, it.children, emit_deferred, depth + 1u, visited, action_seq);
          g_menu_append_submenu(current_section, it.title.c_str(), G_MENU_MODEL(sub));
          g_object_unref(sub);
        }
      }
    }
    flush_section();
    g_object_unref(current_section);
  }

  static void rebuild_popover_model(Entry& e, bool emit_deferred) {
    if (e.action_group != nullptr) {
      if (e.widget != nullptr) gtk_widget_insert_action_group(e.widget, "nvcm", nullptr);
      g_object_unref(e.action_group);
    }
    e.action_group = g_simple_action_group_new();
    if (e.widget != nullptr) {
      gtk_widget_insert_action_group(e.widget, "nvcm", G_ACTION_GROUP(e.action_group));
    }
    GMenu* root = g_menu_new();
    std::unordered_set<uint32_t> visited;
    uint32_t action_seq = 0u;
    if (!e.state.spec.title.empty()) {
      GMenu* titled = g_menu_new();
      append_items_to_gmenu(e, titled, e.state.spec.items, emit_deferred, 0u, visited, action_seq);
      g_menu_append_section(root, e.state.spec.title.c_str(), G_MENU_MODEL(titled));
      g_object_unref(titled);
    } else {
      append_items_to_gmenu(e, root, e.state.spec.items, emit_deferred, 0u, visited, action_seq);
    }
    if (e.popover == nullptr) {
      e.popover = gtk_popover_menu_new_from_model(G_MENU_MODEL(root));
      gtk_widget_set_parent(e.popover, e.widget);
      gtk_popover_set_has_arrow(GTK_POPOVER(e.popover), FALSE);
      e.popover_closed_handler =
          g_signal_connect(e.popover, "closed", host::to_gcallback(&on_popover_closed), &e);
    } else {
      gtk_popover_menu_set_menu_model(GTK_POPOVER_MENU(e.popover), G_MENU_MODEL(root));
    }
    g_object_unref(root);
  }

  static void open_at(Entry& e, double x, double y) {
    if (e.widget == nullptr || e.state.effective_disabled() || e.state.spec.items.empty()) return;
    dispatch_event(e, NV_CONTEXT_MENU_EVENT_WILL_OPEN);
    rebuild_popover_model(e, true);
    GdkRectangle rect{static_cast<int>(x), static_cast<int>(y), 1, 1};
    gtk_popover_set_pointing_to(GTK_POPOVER(e.popover), &rect);
    e.popover_open = true;
    gtk_popover_popup(GTK_POPOVER(e.popover));
    dispatch_event(e, NV_CONTEXT_MENU_EVENT_DID_OPEN);
  }

  static void on_secondary_pressed(GtkGestureClick*, int, double x, double y, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e != nullptr && e->alive && e->alive->load(std::memory_order_acquire)) open_at(*e, x, y);
  }

  static void on_long_pressed(GtkGestureLongPress*, double x, double y, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e != nullptr && e->alive && e->alive->load(std::memory_order_acquire)) open_at(*e, x, y);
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
    dispatch_event(*e, NV_CONTEXT_MENU_EVENT_WILL_CLOSE);
    dispatch_event(*e, NV_CONTEXT_MENU_EVENT_DID_CLOSE);
  }

  static void disconnect_entry(Entry& e) noexcept {
    e.owner = nullptr;
    e.host = nullptr;
    if (e.click_gesture != nullptr && e.click_handler != 0u) {
      g_signal_handler_disconnect(e.click_gesture, e.click_handler);
      e.click_handler = 0u;
    }
    if (e.long_press_gesture != nullptr && e.long_press_handler != 0u) {
      g_signal_handler_disconnect(e.long_press_gesture, e.long_press_handler);
      e.long_press_handler = 0u;
    }
    if (e.key_controller != nullptr && e.key_handler != 0u) {
      g_signal_handler_disconnect(e.key_controller, e.key_handler);
      e.key_handler = 0u;
    }
    if (e.widget != nullptr) {
      if (e.click_gesture != nullptr) gtk_widget_remove_controller(e.widget, GTK_EVENT_CONTROLLER(e.click_gesture));
      if (e.long_press_gesture != nullptr) {
        gtk_widget_remove_controller(e.widget, GTK_EVENT_CONTROLLER(e.long_press_gesture));
      }
      if (e.key_controller != nullptr) gtk_widget_remove_controller(e.widget, e.key_controller);
      gtk_widget_insert_action_group(e.widget, "nvcm", nullptr);
    }
    e.click_gesture = nullptr;
    e.long_press_gesture = nullptr;
    e.key_controller = nullptr;
    if (e.popover != nullptr) {
      if (e.popover_closed_handler != 0u) {
        g_signal_handler_disconnect(e.popover, e.popover_closed_handler);
        e.popover_closed_handler = 0u;
      }
      gtk_widget_unparent(e.popover);
      e.popover = nullptr;
    }
    if (e.action_group != nullptr) {
      g_object_unref(e.action_group);
      e.action_group = nullptr;
    }
    if (e.widget != nullptr) {
      g_object_remove_weak_pointer(G_OBJECT(e.widget), reinterpret_cast<gpointer*>(&e.widget));
      e.widget = nullptr;
    }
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
