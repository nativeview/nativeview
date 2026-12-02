#include "NveDesktopMenuGtk.hpp"
#include "NveDesktopMenuGtkModel.hpp"
#include <linux/nve_desktop_menu_linux_sni_core.h>

#include <algorithm>
#include <cmath>
#include <mutex>
#include <optional>
#include <unordered_map>
#include <utility>
#include <vector>

#include <gio/gio.h>
#include <nve/desktop_menu/desktop_menu_common.hpp>
#include <nve/os_modules/ui_dispatch_gtk.hpp>

namespace nve::desktop_menu {
namespace {

using gtk_detail::ActionRecord;
using gtk_detail::BuiltGtkMenu;
using gtk_detail::WeakGtkWidget;
using gtk_detail::WindowAttachment;
using nve::hybrid::ContextMenuRequest;
using nve::hybrid::DesktopMenuCapabilities;
using nve::hybrid::MenuEventSource;
using nve::hybrid::MenuItemKind;
using nve::hybrid::MenuItemPatch;
using nve::hybrid::MenuItemSpec;
using nve::hybrid::TrayAnchorRect;
using nve::hybrid::TrayIconPatch;
using nve::hybrid::TrayIconSpec;

static_assert(sizeof(NveDmLinuxSniTrayAnchorRect) == sizeof(NveDmCTrayAnchorRect));

TrayAnchorRect sni_anchor_to_hybrid(const NveDmLinuxSniTrayAnchorRect* raw) noexcept {
  if (raw == nullptr) return TrayAnchorRect{};
  NveDmCTrayAnchorRect c{};
  c.x = raw->x;
  c.y = raw->y;
  c.width = raw->width;
  c.height = raw->height;
  c.scale_factor = raw->scale_factor;
  c.display_id = raw->display_id;
  c.bar_edge = raw->bar_edge;
  c.is_exact = raw->is_exact;
  return tray_anchor_from_c(c);
}

}  // namespace

struct GtkDesktopMenuHost::Impl {
  struct PopupBundle {
    Impl* owner = nullptr;
    uint32_t surface_id = 0u;
    std::shared_ptr<SinkGuard> sink_guard;
    NveSurfaceToken target{0u, 0u};
    uint64_t request_id = 0u;
    BuiltGtkMenu menu;
    WeakGtkWidget popover;
    gulong closed_handler_id = 0ul;
  };

  std::shared_ptr<nve::os_modules::UiDispatchGate> dispatch_gate;
  std::shared_ptr<SinkGuard> sink_guard;
  GtkApplication* app = nullptr;
  bool applied_app_menubar = false;
  mutable std::mutex mu;
  BuiltGtkMenu app_menu;
  std::unordered_map<uint32_t, WindowAttachment> windows;
  std::vector<PopupBundle*> active_popups;
  NveDmLinuxSni* sni = nullptr;

  static void on_sni_activated(void* ctx, uint32_t tray_id, uint8_t trigger,
                               const NveDmLinuxSniTrayAnchorRect* anchor) {
    auto* guard = static_cast<SinkGuard*>(ctx);
    if (guard != nullptr) {
      (void)guard->emit_tray_activated(tray_id, static_cast<nve::hybrid::TrayTrigger>(trigger),
                                       sni_anchor_to_hybrid(anchor));
    }
  }

  static void on_sni_menu_action(void* ctx, uint8_t source, uint32_t surface_id, uint32_t item_id) {
    auto* guard = static_cast<SinkGuard*>(ctx);
    if (guard != nullptr) {
      (void)guard->emit_menu_action(static_cast<MenuEventSource>(source), surface_id, item_id);
    }
  }

  static void on_sni_availability_changed(void* ctx, uint8_t available) {
    auto* guard = static_cast<SinkGuard*>(ctx);
    if (guard != nullptr) {
      (void)guard->emit_tray_availability_changed(available != 0u);
    }
  }

  NveDmLinuxSniCallbacks make_sni_callbacks() noexcept {
    return NveDmLinuxSniCallbacks{
        .ctx = sink_guard.get(),
        .on_activated = &Impl::on_sni_activated,
        .on_menu_action = &Impl::on_sni_menu_action,
        .on_availability_changed = &Impl::on_sni_availability_changed,
    };
  }

  Impl(NveDirectEventSink sink, GtkApplication* application,
       std::shared_ptr<nve::os_modules::UiDispatchGate> gate)
      : dispatch_gate(gate ? std::move(gate) : std::make_shared<nve::os_modules::UiDispatchGate>()),
        sink_guard(std::make_shared<SinkGuard>(sink)),
        app(application),
        sni(nve_dm_linux_sni_create(/*own_main_loop=*/0u, make_sni_callbacks())) {
    if (nve::os_modules::is_on_gtk_main_thread(*dispatch_gate)) {
      nve_dm_linux_sni_start_watch(sni);
    }
  }

  ~Impl() {
    shutdown_all();
    NveDmLinuxSni* dead_sni = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu);
      dead_sni = sni;
      sni = nullptr;
    }
    if (dead_sni != nullptr) {
      nve_dm_linux_sni_destroy(dead_sni);
    }
  }

  static void on_simple_action_activate(GSimpleAction* action, GVariant*, gpointer user_data) {
    auto* rec = static_cast<ActionRecord*>(user_data);
    if (!rec || !rec->sink_guard) return;
    if (rec->kind == MenuItemKind::Checkbox) {
      rec->checked = !rec->checked;
      g_simple_action_set_state(action, g_variant_new_boolean(rec->checked ? TRUE : FALSE));
    } else if (rec->kind == MenuItemKind::Radio) {
      if (rec->owner_menu && rec->radio_group != 0u) {
        for (const auto& sib : rec->owner_menu->records) {
          if (sib && sib->kind == MenuItemKind::Radio && sib->parent_id == rec->parent_id &&
              sib->radio_group == rec->radio_group) {
            const bool is_target = (sib.get() == rec);
            sib->checked = is_target;
            if (sib->action) {
              g_simple_action_set_state(sib->action, g_variant_new_boolean(is_target ? TRUE : FALSE));
            }
          }
        }
      } else {
        rec->checked = true;
        g_simple_action_set_state(action, g_variant_new_boolean(TRUE));
      }
    }
    (void)rec->sink_guard->emit_menu_action(rec->source, rec->surface_id, rec->item_id,
                                            rec->surface_override);
  }

  void build_into_on_main(BuiltGtkMenu& out, const std::vector<MenuItemSpec>& items,
                          MenuEventSource source, uint32_t surface_id, const char* action_prefix,
                          NveSurfaceToken surface_override = NveSurfaceToken{0u, 0u}) {
    out.clear(source == MenuEventSource::AppMenuBar ? app : nullptr);
    out.root = g_menu_new();
    out.group = g_simple_action_group_new();

    struct Container {
      GMenu* outer = nullptr;
      GMenu* current_section = nullptr;
    };
    std::unordered_map<uint32_t, Container> containers;
    containers.emplace(0u, Container{out.root, out.root});
    std::vector<GMenu*> temp_unrefs;

    for (const auto& spec : items) {
      auto cit = containers.find(spec.parentId);
      if (cit == containers.end()) {
        for (GMenu* m : temp_unrefs) g_object_unref(m);
        out.clear(source == MenuEventSource::AppMenuBar ? app : nullptr);
        throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "missing parent submenu");
      }
      auto& container = cit->second;
      if (spec.kind == MenuItemKind::Separator) {
        GMenu* sec = g_menu_new();
        g_menu_append_section(container.outer, nullptr, G_MENU_MODEL(sec));
        container.current_section = sec;
        temp_unrefs.push_back(sec);
        continue;
      }

      const std::string raw_label =
          spec.label.empty() && spec.kind == MenuItemKind::Predefined
              ? predefined_role_default_label(spec.role)
              : spec.label;
      const std::string escaped_label = escape_mnemonic_underscore(raw_label);

      if (spec.kind == MenuItemKind::Submenu) {
        GMenu* sub = g_menu_new();
        const int pos = g_menu_model_get_n_items(G_MENU_MODEL(container.current_section));
        g_menu_append_submenu(container.current_section, escaped_label.c_str(), G_MENU_MODEL(sub));
        containers.emplace(spec.id, Container{sub, sub});

        auto rec = std::make_unique<ActionRecord>();
        rec->sink_guard = sink_guard;
        rec->surface_override = surface_override;
        rec->owner_menu = &out;
        rec->source = source;
        rec->surface_id = surface_id;
        rec->item_id = spec.id;
        rec->parent_id = spec.parentId;
        rec->kind = MenuItemKind::Submenu;
        rec->parent_menu = G_MENU(g_object_ref(container.current_section));
        rec->submenu_model = G_MENU(g_object_ref(sub));
        rec->menu_position = pos;
        rec->label = raw_label;
        rec->enabled = spec.enabled;
        out.by_id.emplace(spec.id, rec.get());
        out.records.push_back(std::move(rec));

        temp_unrefs.push_back(sub);
        continue;
      }

      const std::string short_name = "item_" + std::to_string(spec.id);
      const std::string full_name = std::string(action_prefix) + "." + short_name;

      GSimpleAction* action =
          (spec.kind == MenuItemKind::Checkbox || spec.kind == MenuItemKind::Radio)
              ? g_simple_action_new_stateful(short_name.c_str(), nullptr,
                                             g_variant_new_boolean(spec.checked ? TRUE : FALSE))
              : g_simple_action_new(short_name.c_str(), nullptr);
      g_simple_action_set_enabled(action, spec.enabled ? TRUE : FALSE);

      auto rec = std::make_unique<ActionRecord>();
      rec->sink_guard = sink_guard;
      rec->surface_override = surface_override;
      rec->owner_menu = &out;
      rec->source = source;
      rec->surface_id = surface_id;
      rec->item_id = spec.id;
      rec->parent_id = spec.parentId;
      rec->kind = spec.kind;
      rec->radio_group = spec.radioGroup;
      rec->action = action;
      rec->parent_menu = G_MENU(g_object_ref(container.current_section));
      rec->menu_position = g_menu_model_get_n_items(G_MENU_MODEL(container.current_section));
      rec->action_name = full_name;
      rec->label = raw_label;
      rec->enabled = spec.enabled;
      rec->checked = spec.checked;

      g_signal_connect(action, "activate", G_CALLBACK(on_simple_action_activate), rec.get());
      g_action_map_add_action(G_ACTION_MAP(out.group), G_ACTION(action));
      g_object_unref(action);

      GMenuItem* mitem = g_menu_item_new(escaped_label.c_str(), full_name.c_str());
      if (!spec.accelerator.empty()) {
        if (const auto parsed = parse_accelerator(spec.accelerator); parsed.has_value()) {
          rec->gtk_accel = format_accelerator_gtk(*parsed);
          g_menu_item_set_attribute(mitem, "accel", "s", rec->gtk_accel.c_str());
          if (app != nullptr && source == MenuEventSource::AppMenuBar) {
            const char* accels[] = {rec->gtk_accel.c_str(), nullptr};
            gtk_application_set_accels_for_action(app, full_name.c_str(), accels);
            out.registered_app_accels.push_back(full_name);
          }
        }
      }
      g_menu_append_item(container.current_section, mitem);
      g_object_unref(mitem);

      out.by_id.emplace(spec.id, rec.get());
      out.records.push_back(std::move(rec));
    }

    for (GMenu* m : temp_unrefs) g_object_unref(m);
  }

  void sync_window_menu_bar_on_main(WindowAttachment& att, bool has_items) {
    GtkWidget* box = att.menu_bar_box.lock();
    if (box == nullptr) return;
    if (GTK_IS_BOX(box)) {
      GtkWidget* bar = att.menu_bar.lock();
      if (bar == nullptr && has_items) {
        GtkWidget* created = gtk_popover_menu_bar_new_from_model(G_MENU_MODEL(att.menu.root));
        gtk_box_prepend(GTK_BOX(box), created);
        att.menu_bar.reset(created);
      } else if (bar != nullptr) {
        gtk_popover_menu_bar_set_menu_model(GTK_POPOVER_MENU_BAR(bar),
                                            has_items ? G_MENU_MODEL(att.menu.root) : nullptr);
        gtk_widget_set_visible(bar, has_items ? TRUE : FALSE);
        g_object_unref(bar);
      }
    }
    g_object_unref(box);
  }

  std::vector<ActionRecord*> find_all_records_locked(uint32_t item_id) const {
    std::vector<ActionRecord*> out;
    if (const auto it = app_menu.by_id.find(item_id); it != app_menu.by_id.end()) {
      out.push_back(it->second);
    }
    for (const auto& [_, win] : windows) {
      if (const auto it = win.menu.by_id.find(item_id); it != win.menu.by_id.end()) {
        out.push_back(it->second);
      }
    }
    return out;
  }

  ActionRecord* find_first_record_locked(uint32_t item_id) const {
    if (const auto it = app_menu.by_id.find(item_id); it != app_menu.by_id.end()) {
      return it->second;
    }
    for (const auto& [_, win] : windows) {
      if (const auto it = win.menu.by_id.find(item_id); it != win.menu.by_id.end()) {
        return it->second;
      }
    }
    return nullptr;
  }

  static void detach_window_widgets_on_main(WindowAttachment& win) noexcept {
    if (GtkWidget* w = win.window.lock()) {
      if (GTK_IS_WIDGET(w)) {
        gtk_widget_insert_action_group(w, "nve", nullptr);
        gtk_widget_insert_action_group(w, "nvewin", nullptr);
      }
      g_object_unref(w);
    }
    GtkWidget* bar = win.menu_bar.lock();
    GtkWidget* box = win.menu_bar_box.lock();
    if (bar != nullptr && box != nullptr && GTK_IS_BOX(box) && gtk_widget_get_parent(bar) == box) {
      gtk_box_remove(GTK_BOX(box), bar);
    }
    if (bar != nullptr) g_object_unref(bar);
    if (box != nullptr) g_object_unref(box);
    win.menu_bar.reset();
    win.menu_bar_box.reset();
    win.popover_parent.reset();
    win.window.reset();
  }

  void dismiss_popups_on_main(std::optional<uint32_t> only_surface_id) noexcept {
    std::vector<PopupBundle*> to_close;
    for (auto it = active_popups.begin(); it != active_popups.end();) {
      PopupBundle* b = *it;
      if (b == nullptr || !only_surface_id.has_value() || b->surface_id == *only_surface_id) {
        to_close.push_back(b);
        it = active_popups.erase(it);
      } else {
        ++it;
      }
    }
    for (PopupBundle* b : to_close) {
      if (b == nullptr) continue;
      b->owner = nullptr;
      if (GtkWidget* pop = b->popover.lock()) {
        if (b->closed_handler_id != 0ul && g_signal_handler_is_connected(pop, b->closed_handler_id)) {
          g_signal_handler_disconnect(pop, b->closed_handler_id);
        }
        b->closed_handler_id = 0ul;
        b->popover.reset();
        gtk_popover_popdown(GTK_POPOVER(pop));
        if (gtk_widget_get_parent(pop) != nullptr) gtk_widget_unparent(pop);
        g_object_unref(pop);
      } else {
        b->closed_handler_id = 0ul;
        b->popover.reset();
      }
      delete b;
    }
  }

  void teardown_on_main() noexcept {
    dismiss_popups_on_main(std::nullopt);
    NveDmLinuxSni* sni_ptr = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu);
      sni_ptr = sni;
    }
    if (sni_ptr != nullptr) {
      /* Stop watchers/exports here but keep `sni` allocated until `~Impl()` so concurrent
       * `capabilities`/`set_event_sink`/`getTrayAnchorRect` calls never UAF `impl_->sni`. */
      nve_dm_linux_sni_stop(sni_ptr);
    }
    std::lock_guard<std::mutex> lock(mu);
    for (auto& [_, win] : windows) {
      detach_window_widgets_on_main(win);
      win.menu.clear(nullptr);
    }
    windows.clear();
    if (app != nullptr && applied_app_menubar) {
      gtk_application_set_menubar(app, nullptr);
      applied_app_menubar = false;
    }
    app_menu.clear(app);
  }

  void shutdown_all() noexcept {
    sink_guard->invalidate();
    if (nve::os_modules::is_on_gtk_main_thread(*dispatch_gate)) {
      teardown_on_main();
    } else if (!dispatch_gate->is_closed()) {
      try {
        nve::os_modules::run_sync_on_gtk_main(dispatch_gate, [this] { teardown_on_main(); });
      } catch (...) {
      }
    }
  }
};

GtkDesktopMenuHost::GtkDesktopMenuHost(NveDirectEventSink event_sink, GtkApplication* app,
                                       std::shared_ptr<nve::os_modules::UiDispatchGate> dispatch_gate)
    : impl_(std::make_unique<Impl>(event_sink, app, std::move(dispatch_gate))) {}

GtkDesktopMenuHost::~GtkDesktopMenuHost() = default;

void GtkDesktopMenuHost::shutdown() noexcept {
  if (impl_) impl_->shutdown_all();
}

void GtkDesktopMenuHost::set_event_sink(NveDirectEventSink sink) noexcept {
  if (!impl_) return;
  impl_->sink_guard->set_sink(sink);
  NveDmLinuxSni* sni_ptr = nullptr;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    sni_ptr = impl_->sni;
  }
  if (sni_ptr != nullptr) {
    nve_dm_linux_sni_set_callbacks(sni_ptr, impl_->make_sni_callbacks());
  }
}

void GtkDesktopMenuHost::set_target_surface(NveSurfaceToken token) noexcept {
  if (impl_) impl_->sink_guard->set_target_surface(token);
}

void GtkDesktopMenuHost::set_application(GtkApplication* app) noexcept {
  if (!impl_) return;
  try {
    nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [this, app] {
      std::lock_guard<std::mutex> lock(impl_->mu);
      impl_->app = app;
      nve_dm_linux_sni_start_watch(impl_->sni);
      if (app != nullptr && impl_->app_menu.root != nullptr) {
        gtk_application_set_menubar(app, G_MENU_MODEL(impl_->app_menu.root));
        impl_->applied_app_menubar = true;
      }
    });
  } catch (...) {
  }
}

void GtkDesktopMenuHost::attach_window(uint32_t surface_id, GtkWidget* window,
                                       GtkWidget* popover_parent, GtkWidget* menu_bar_box) {
  nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    nve_dm_linux_sni_start_watch(impl_->sni);
    auto& att = impl_->windows[surface_id];
    att.window.reset(window);
    att.popover_parent.reset(popover_parent ? popover_parent : window);
    att.menu_bar_box.reset(menu_bar_box);
    if (window != nullptr) {
      if (impl_->app_menu.group != nullptr) {
        gtk_widget_insert_action_group(window, "nve", G_ACTION_GROUP(impl_->app_menu.group));
        if (GTK_IS_APPLICATION_WINDOW(window)) {
          gtk_application_window_set_show_menubar(GTK_APPLICATION_WINDOW(window), TRUE);
        }
      }
      if (att.menu.group != nullptr) {
        gtk_widget_insert_action_group(window, "nvewin", G_ACTION_GROUP(att.menu.group));
        impl_->sync_window_menu_bar_on_main(att, !att.menu.records.empty());
      }
    }
  });
}

void GtkDesktopMenuHost::detach_window(uint32_t surface_id) {
  try {
    nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
      impl_->dismiss_popups_on_main(surface_id);
      std::lock_guard<std::mutex> lock(impl_->mu);
      if (auto it = impl_->windows.find(surface_id); it != impl_->windows.end()) {
        Impl::detach_window_widgets_on_main(it->second);
        impl_->windows.erase(it);
      }
    });
  } catch (...) {
  }
}

DesktopMenuCapabilities GtkDesktopMenuHost::capabilities(NveSurfaceToken) {
  NveDmLinuxSni* sni_ptr = nullptr;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    sni_ptr = impl_->sni;
  }
  const bool has_tray = sni_ptr != nullptr && nve_dm_linux_sni_watcher_present(sni_ptr) != 0u;
  return DesktopMenuCapabilities{
      .hasAppMenuBar = true,
      .hasWindowMenuBar = true,
      .hasNativeContextMenu = true,
      .hasSystemTray = has_tray,
      .hasTrayTitle = has_tray,
      .hasTrayAnchorRect = false,
      .hasTraySplitClicks = has_tray,
      .reserved = 0u,
  };
}

void GtkDesktopMenuHost::setAppMenu(NveSurfaceToken, const std::vector<MenuItemSpec>& items) {
  validate_menu_items(items);
  nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    impl_->build_into_on_main(impl_->app_menu, items, MenuEventSource::AppMenuBar, 0u, "nve");
    const bool has_items = !items.empty();
    if (impl_->app != nullptr) {
      gtk_application_set_menubar(impl_->app, has_items ? G_MENU_MODEL(impl_->app_menu.root) : nullptr);
      impl_->applied_app_menubar = has_items;
    }
    for (auto& [_, win] : impl_->windows) {
      if (GtkWidget* w = win.window.lock()) {
        gtk_widget_insert_action_group(w, "nve", G_ACTION_GROUP(impl_->app_menu.group));
        if (GTK_IS_APPLICATION_WINDOW(w)) {
          gtk_application_window_set_show_menubar(GTK_APPLICATION_WINDOW(w), has_items ? TRUE : FALSE);
        }
        g_object_unref(w);
      }
    }
  });
}

void GtkDesktopMenuHost::setWindowMenu(NveSurfaceToken, uint32_t surfaceId,
                                       const std::vector<MenuItemSpec>& items) {
  validate_menu_items(items);
  nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    auto& att = impl_->windows[surfaceId];
    impl_->build_into_on_main(att.menu, items, MenuEventSource::WindowMenuBar, surfaceId, "nvewin");
    if (GtkWidget* w = att.window.lock()) {
      gtk_widget_insert_action_group(w, "nvewin", G_ACTION_GROUP(att.menu.group));
      g_object_unref(w);
    }
    impl_->sync_window_menu_bar_on_main(att, !items.empty());
  });
}

void GtkDesktopMenuHost::updateItem(NveSurfaceToken, const MenuItemPatch& patch) {
  validate_menu_item_patch(patch);
  nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
    bool found_gtk = false;
    {
      std::lock_guard<std::mutex> lock(impl_->mu);
      auto records = impl_->find_all_records_locked(patch.itemId);
      found_gtk = !records.empty();
      for (ActionRecord* rec : records) {
        if (patch.enabled.has_value()) {
          rec->enabled = *patch.enabled;
          if (rec->action != nullptr) {
            g_simple_action_set_enabled(rec->action, *patch.enabled ? TRUE : FALSE);
          }
        }
        if (patch.checked.has_value()) {
          rec->checked = *patch.checked;
          if (rec->action != nullptr &&
              (rec->kind == MenuItemKind::Checkbox || rec->kind == MenuItemKind::Radio)) {
            g_simple_action_set_state(rec->action, g_variant_new_boolean(rec->checked ? TRUE : FALSE));
          }
        }
        if (patch.label.has_value()) {
          rec->label = *patch.label;
          if (rec->parent_menu != nullptr && rec->menu_position >= 0 &&
              rec->menu_position < g_menu_model_get_n_items(G_MENU_MODEL(rec->parent_menu))) {
            const std::string escaped = escape_mnemonic_underscore(rec->label);
            GMenuItem* mitem =
                (rec->kind == MenuItemKind::Submenu && rec->submenu_model != nullptr)
                    ? g_menu_item_new_submenu(escaped.c_str(), G_MENU_MODEL(rec->submenu_model))
                    : g_menu_item_new(escaped.c_str(), rec->action_name.c_str());
            if (rec->kind != MenuItemKind::Submenu && !rec->gtk_accel.empty()) {
              g_menu_item_set_attribute(mitem, "accel", "s", rec->gtk_accel.c_str());
            }
            g_menu_remove(rec->parent_menu, rec->menu_position);
            g_menu_insert_item(rec->parent_menu, rec->menu_position, mitem);
            g_object_unref(mitem);
          }
        }
      }
    }
    const NveDmLinuxSniItemPatch sni_patch{
        .item_id = patch.itemId,
        .has_label = static_cast<uint8_t>(patch.label.has_value() ? 1u : 0u),
        .has_enabled = static_cast<uint8_t>(patch.enabled.has_value() ? 1u : 0u),
        .has_checked = static_cast<uint8_t>(patch.checked.has_value() ? 1u : 0u),
        .enabled = static_cast<uint8_t>(patch.enabled.value_or(false) ? 1u : 0u),
        .checked = static_cast<uint8_t>(patch.checked.value_or(false) ? 1u : 0u),
        .label = patch.label.has_value()
                     ? reinterpret_cast<const uint8_t*>(patch.label->data())
                     : nullptr,
        .label_len = patch.label.has_value() ? patch.label->size() : 0u,
    };
    const int32_t sni_rc = nve_dm_linux_sni_update_menu_item(impl_->sni, &sni_patch);
    if (!found_gtk && sni_rc != NVE_DM_LINUX_OK) {
      throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "menu item id not found");
    }
  });
}

void GtkDesktopMenuHost::showContextMenu(NveSurfaceToken surface, const ContextMenuRequest& req) {
  validate_context_menu_request(req);
  nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
    GtkWidget* parent = nullptr;
    auto* bundle = new Impl::PopupBundle();
    bundle->owner = impl_.get();
    bundle->surface_id = req.surfaceId;
    bundle->sink_guard = impl_->sink_guard;
    bundle->target = surface;
    bundle->request_id = req.requestId;
    {
      std::lock_guard<std::mutex> lock(impl_->mu);
      /* GTK4 popovers require a parent widget; when `req.surfaceId == 0`, fall back only to the
       * caller's `surface.surface_id` (never to an arbitrary unrelated background window). */
      const uint32_t lookup_sid = req.surfaceId != 0u ? req.surfaceId : surface.surface_id;
      if (lookup_sid != 0u) {
        if (auto it = impl_->windows.find(lookup_sid); it != impl_->windows.end()) {
          parent = it->second.popover_parent.lock();
          if (parent == nullptr) parent = it->second.window.lock();
        }
      }
      impl_->build_into_on_main(bundle->menu, req.items, MenuEventSource::ContextMenu,
                                req.surfaceId, "nvectx", surface);
    }

    if (parent == nullptr) {
      (void)bundle->sink_guard->emit_context_menu_closed(req.requestId, surface);
      delete bundle;
      return;
    }

    GtkWidget* popover = gtk_popover_menu_new_from_model(G_MENU_MODEL(bundle->menu.root));
    gtk_widget_set_parent(popover, parent);
    g_object_unref(parent);
    gtk_widget_insert_action_group(popover, "nvectx", G_ACTION_GROUP(bundle->menu.group));
    gtk_popover_set_has_arrow(GTK_POPOVER(popover), FALSE);
    GdkRectangle rect{static_cast<int>(std::lround(req.x)), static_cast<int>(std::lround(req.y)), 1, 1};
    gtk_popover_set_pointing_to(GTK_POPOVER(popover), &rect);
    bundle->popover.reset(popover);

    impl_->active_popups.push_back(bundle);
    bundle->closed_handler_id = g_signal_connect(
        popover,
        "closed",
        G_CALLBACK(+[](GtkPopover* pop, gpointer data) {
          auto* b = static_cast<Impl::PopupBundle*>(data);
          if (!b) return;
          if (b->owner != nullptr) {
            auto& list = b->owner->active_popups;
            list.erase(std::remove(list.begin(), list.end(), b), list.end());
          }
          b->popover.reset();
          (void)b->sink_guard->emit_context_menu_closed(b->request_id, b->target);
          if (gtk_widget_get_parent(GTK_WIDGET(pop)) != nullptr) gtk_widget_unparent(GTK_WIDGET(pop));
          delete b;
        }),
        bundle);
    gtk_popover_popup(GTK_POPOVER(popover));
  });
}

void GtkDesktopMenuHost::setTrayIcon(NveSurfaceToken, const TrayIconSpec& spec) {
  validate_tray_icon_spec(spec);
  nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
    std::vector<NveDmLinuxSniTrayFrame> frames;
    frames.reserve(spec.iconFrames.size());
    for (const auto& f : spec.iconFrames) {
      frames.push_back(NveDmLinuxSniTrayFrame{
          .width = f.width,
          .height = f.height,
          .scale_x100 = f.scaleX100,
          .rgba = f.rgba.empty() ? nullptr : f.rgba.data(),
          .rgba_len = f.rgba.size(),
      });
    }
    std::vector<NveDmLinuxSniItem> items;
    items.reserve(spec.menuItems.size());
    for (const auto& it : spec.menuItems) {
      items.push_back(NveDmLinuxSniItem{
          .id = it.id,
          .parent_id = it.parentId,
          .kind = static_cast<uint8_t>(it.kind),
          .role = static_cast<uint8_t>(it.role),
          .enabled = static_cast<uint8_t>(it.enabled ? 1u : 0u),
          .checked = static_cast<uint8_t>(it.checked ? 1u : 0u),
          .radio_group = it.radioGroup,
          .label = reinterpret_cast<const uint8_t*>(it.label.data()),
          .label_len = it.label.size(),
          .accelerator = reinterpret_cast<const uint8_t*>(it.accelerator.data()),
          .accelerator_len = it.accelerator.size(),
      });
    }
    const NveDmLinuxSniTraySpec raw{
        .tray_id = spec.trayId,
        .title = reinterpret_cast<const uint8_t*>(spec.title.data()),
        .title_len = spec.title.size(),
        .tooltip = reinterpret_cast<const uint8_t*>(spec.tooltip.data()),
        .tooltip_len = spec.tooltip.size(),
        .accessible_label = reinterpret_cast<const uint8_t*>(spec.accessibleLabel.data()),
        .accessible_label_len = spec.accessibleLabel.size(),
        .frames = frames.empty() ? nullptr : frames.data(),
        .frame_count = frames.size(),
        .is_template = static_cast<uint8_t>(spec.isTemplate ? 1u : 0u),
        .visible = static_cast<uint8_t>(spec.visible ? 1u : 0u),
        .menu_on_left_click = static_cast<uint8_t>(spec.menuOnLeftClick ? 1u : 0u),
        .menu_items = items.empty() ? nullptr : items.data(),
        .menu_item_count = items.size(),
    };
    const int32_t rc = nve_dm_linux_sni_set_tray_icon(impl_->sni, &raw);
    if (rc != NVE_DM_LINUX_OK) {
      throw nve::host::DirectError(rc, "StatusNotifierItem setTrayIcon failed");
    }
  });
}

void GtkDesktopMenuHost::updateTrayIcon(NveSurfaceToken, const TrayIconPatch& patch) {
  validate_tray_icon_patch(patch);
  nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
    const NveDmLinuxSniTrayPatch raw{
        .tray_id = patch.trayId,
        .has_title = static_cast<uint8_t>(patch.title.has_value() ? 1u : 0u),
        .has_tooltip = static_cast<uint8_t>(patch.tooltip.has_value() ? 1u : 0u),
        .has_visible = static_cast<uint8_t>(patch.visible.has_value() ? 1u : 0u),
        .visible = static_cast<uint8_t>(patch.visible.value_or(true) ? 1u : 0u),
        .title = patch.title.has_value()
                     ? reinterpret_cast<const uint8_t*>(patch.title->data())
                     : nullptr,
        .title_len = patch.title.has_value() ? patch.title->size() : 0u,
        .tooltip = patch.tooltip.has_value()
                       ? reinterpret_cast<const uint8_t*>(patch.tooltip->data())
                       : nullptr,
        .tooltip_len = patch.tooltip.has_value() ? patch.tooltip->size() : 0u,
    };
    const int32_t rc = nve_dm_linux_sni_update_tray_icon(impl_->sni, &raw);
    if (rc != NVE_DM_LINUX_OK) {
      throw nve::host::DirectError(rc, "StatusNotifierItem updateTrayIcon failed");
    }
  });
}

void GtkDesktopMenuHost::removeTrayIcon(NveSurfaceToken, uint32_t trayId) {
  validate_tray_id(trayId);
  nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
    const int32_t rc = nve_dm_linux_sni_remove_tray_icon(impl_->sni, trayId);
    if (rc != NVE_DM_LINUX_OK) {
      throw nve::host::DirectError(rc, "StatusNotifierItem removeTrayIcon failed");
    }
  });
}

std::optional<TrayAnchorRect> GtkDesktopMenuHost::getTrayAnchorRect(NveSurfaceToken,
                                                                    uint32_t trayId) {
  validate_tray_id(trayId);
  NveDmLinuxSni* sni_ptr = nullptr;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    sni_ptr = impl_->sni;
  }
  if (sni_ptr == nullptr) return std::nullopt;
  NveDmLinuxSniTrayAnchorRect raw{};
  const int32_t rc = nve_dm_linux_sni_get_tray_anchor_rect(sni_ptr, trayId, &raw);
  if (rc == NVE_DM_LINUX_OK_NONE) return std::nullopt;
  if (rc != NVE_DM_LINUX_OK) {
    throw nve::host::DirectError(rc, "StatusNotifierItem getTrayAnchorRect failed");
  }
  return sni_anchor_to_hybrid(&raw);
}

GMenuModel* GtkDesktopMenuHost::app_menu_model() const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->app_menu.root ? G_MENU_MODEL(impl_->app_menu.root) : nullptr;
}
GMenuModel* GtkDesktopMenuHost::window_menu_model(uint32_t surface_id) const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  const auto it = impl_->windows.find(surface_id);
  return (it != impl_->windows.end() && it->second.menu.root) ? G_MENU_MODEL(it->second.menu.root) : nullptr;
}
GSimpleAction* GtkDesktopMenuHost::action_for_item(uint32_t item_id) const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  ActionRecord* rec = impl_->find_first_record_locked(item_id);
  return rec ? rec->action : nullptr;
}
bool GtkDesktopMenuHost::activate_item_action(uint32_t item_id) {
  return nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
    GSimpleAction* action = action_for_item(item_id);
    if (!action || !g_action_get_enabled(G_ACTION(action))) return false;
    g_action_activate(G_ACTION(action), nullptr);
    return true;
  });
}
bool GtkDesktopMenuHost::item_enabled(uint32_t item_id) const {
  return nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    ActionRecord* rec = impl_->find_first_record_locked(item_id);
    if (!rec) return false;
    return rec->action != nullptr ? g_action_get_enabled(G_ACTION(rec->action)) != FALSE : rec->enabled;
  });
}
bool GtkDesktopMenuHost::item_checked(uint32_t item_id) const {
  std::lock_guard<std::mutex> lock(impl_->mu);
  ActionRecord* rec = impl_->find_first_record_locked(item_id);
  return rec && rec->checked;
}
std::string GtkDesktopMenuHost::item_label(uint32_t item_id) const {
  std::lock_guard<std::mutex> lock(impl_->mu);
  ActionRecord* rec = impl_->find_first_record_locked(item_id);
  return rec ? rec->label : std::string();
}
std::string GtkDesktopMenuHost::item_accel(uint32_t item_id) const {
  std::lock_guard<std::mutex> lock(impl_->mu);
  ActionRecord* rec = impl_->find_first_record_locked(item_id);
  return rec ? rec->gtk_accel : std::string();
}

}  // namespace nve::desktop_menu
