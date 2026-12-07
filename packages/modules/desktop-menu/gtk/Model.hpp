// Internal GTK4 menu model & `GWeakRef` widget-lifetime wrappers for `Core.cpp`.
#pragma once

#include <cstdint>
#include <memory>
#include <string>
#include <unordered_map>
#include <vector>

#include <gio/gio.h>
#include <gtk/gtk.h>
#include <nv/desktop_menu/common.hpp>
#include <nv/desktop_menu/linux/sni_core.h>

namespace nv::desktop_menu::gtk_detail {

struct BuiltGtkMenu;

struct ActionRecord {
  std::shared_ptr<SinkGuard> sink_guard;
  NvSurfaceToken surface_override{0u, 0u};
  BuiltGtkMenu* owner_menu = nullptr;
  nv::hybrid::MenuEventSource source = nv::hybrid::MenuEventSource::AppMenuBar;
  uint32_t surface_id = 0u;
  uint32_t item_id = 0u;
  uint32_t parent_id = 0u;
  nv::hybrid::MenuItemKind kind = nv::hybrid::MenuItemKind::Action;
  uint16_t radio_group = 0u;
  GSimpleAction* action = nullptr;  // borrowed while owned by `owner_menu->group`
  GMenu* parent_menu = nullptr;     // reffed while alive
  GMenu* submenu_model = nullptr;   // reffed for MenuItemKind::Submenu
  int menu_position = -1;
  std::string action_name;
  std::string label;      // raw unescaped label
  std::string gtk_accel;  // formatted GTK accel string (preserved across updateItem)
  bool enabled = true;
  bool checked = false;

  ~ActionRecord() {
    if (submenu_model != nullptr) {
      g_object_unref(submenu_model);
      submenu_model = nullptr;
    }
    if (parent_menu != nullptr) {
      g_object_unref(parent_menu);
      parent_menu = nullptr;
    }
  }
};

struct BuiltGtkMenu {
  GMenu* root = nullptr;
  GSimpleActionGroup* group = nullptr;
  std::vector<std::unique_ptr<ActionRecord>> records;
  std::unordered_map<uint32_t, ActionRecord*> by_id;
  std::vector<std::string> registered_app_accels;

  ~BuiltGtkMenu() { clear(nullptr); }

  void clear(GtkApplication* app) {
    if (app != nullptr) {
      const char* empty[] = {nullptr};
      for (const std::string& full_name : registered_app_accels) {
        gtk_application_set_accels_for_action(app, full_name.c_str(), empty);
      }
    }
    registered_app_accels.clear();
    by_id.clear();
    records.clear();
    if (group != nullptr) {
      g_object_unref(group);
      group = nullptr;
    }
    if (root != nullptr) {
      g_object_unref(root);
      root = nullptr;
    }
  }
};

/// Movable RAII `GWeakRef` wrapper so GTK4 widget finalization automatically nulls borrowed pointers.
struct WeakGtkWidget {
  GWeakRef ref{};
  WeakGtkWidget() noexcept { g_weak_ref_init(&ref, nullptr); }
  ~WeakGtkWidget() { g_weak_ref_clear(&ref); }
  WeakGtkWidget(const WeakGtkWidget&) = delete;
  WeakGtkWidget& operator=(const WeakGtkWidget&) = delete;
  WeakGtkWidget(WeakGtkWidget&& o) noexcept {
    gpointer p = g_weak_ref_get(&o.ref);
    g_weak_ref_init(&ref, p);
    if (p) g_object_unref(p);
    g_weak_ref_set(&o.ref, nullptr);
  }
  WeakGtkWidget& operator=(WeakGtkWidget&& o) noexcept {
    if (this != &o) {
      gpointer p = g_weak_ref_get(&o.ref);
      g_weak_ref_set(&ref, p);
      if (p) g_object_unref(p);
      g_weak_ref_set(&o.ref, nullptr);
    }
    return *this;
  }
  void reset(GtkWidget* w = nullptr) noexcept { g_weak_ref_set(&ref, w); }
  [[nodiscard]] GtkWidget* lock() const noexcept {
    return static_cast<GtkWidget*>(g_weak_ref_get(const_cast<GWeakRef*>(&ref)));
  }
};

struct WindowAttachment {
  WeakGtkWidget window;
  WeakGtkWidget popover_parent;
  WeakGtkWidget menu_bar_box;
  WeakGtkWidget menu_bar;
  BuiltGtkMenu menu;
};

static_assert(sizeof(NvDmLinuxSniTrayAnchorRect) == sizeof(NvDmCTrayAnchorRect));

inline nv::hybrid::TrayAnchorRect sni_anchor_to_hybrid(const NvDmLinuxSniTrayAnchorRect* raw) noexcept {
  if (raw == nullptr) return nv::hybrid::TrayAnchorRect{};
  NvDmCTrayAnchorRect c{};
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

inline void on_simple_action_activate(GSimpleAction* action, GVariant*, gpointer user_data) {
  auto* rec = static_cast<ActionRecord*>(user_data);
  if (!rec || !rec->sink_guard) return;
  if (rec->kind == nv::hybrid::MenuItemKind::Checkbox) {
    rec->checked = !rec->checked;
    g_simple_action_set_state(action, g_variant_new_boolean(rec->checked ? TRUE : FALSE));
  } else if (rec->kind == nv::hybrid::MenuItemKind::Radio) {
    if (rec->owner_menu && rec->radio_group != 0u) {
      for (const auto& sib : rec->owner_menu->records) {
        if (sib && sib->kind == nv::hybrid::MenuItemKind::Radio && sib->parent_id == rec->parent_id &&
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

inline void build_gtk_menu(BuiltGtkMenu& out, GtkApplication* app,
                           const std::shared_ptr<SinkGuard>& sink_guard,
                           const std::vector<nv::hybrid::MenuItemSpec>& items,
                           nv::hybrid::MenuEventSource source, uint32_t surface_id,
                           const char* action_prefix,
                           NvSurfaceToken surface_override = NvSurfaceToken{0u, 0u}) {
  using nv::hybrid::MenuEventSource;
  using nv::hybrid::MenuItemKind;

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
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "missing parent submenu");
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

inline void apply_item_patch_to_record(ActionRecord* rec, const nv::hybrid::MenuItemPatch& patch) {
  using nv::hybrid::MenuItemKind;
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

}  // namespace nv::desktop_menu::gtk_detail
