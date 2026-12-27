// `nv.select` GTK4 `NativeViewComponent` plugin (`GtkDropDown` backed by `GtkStringList` +
// `GtkFixed` child-deferral container).
#include <nv/select/gtk/component.hpp>

#include <nv/gtk_component_helpers.hpp>
#include <nv/select/nv_select_tables.generated.h>
#include <nv/select/state.hpp>

#include <algorithm>
#include <array>
#include <atomic>
#include <memory>
#include <string>
#include <string_view>
#include <vector>

namespace nv::select_gtk {

namespace {

using nv::gtk::GtkNativeSyncContext;
using nv::gtk::GtkNativeViewComponent;
using nv::gtk::GtkNodeSemantics;
using nv::gtk::NvGtkHost;
using nv::gtk_util::css_rgba;
using nv::gtk_util::deferred_container_css;
using nv::gtk_util::has_explicit_a11y_label;
using nv::gtk_util::resolve_role;
using nv::gtk_util::typography_css_props;
using nv::gtk_util::visual_box_css_props;
using nv::select::SelectOption;
using nv::select::SelectResolvedState;

std::atomic<uint32_t> g_next_instance_id{1u};

std::string build_select_css_rule(const std::string& selector, const SelectResolvedState& s,
                                  bool has_visual_children) {
  if (has_visual_children) return deferred_container_css(selector);

  std::string out;
  // Do NOT emit CSS `opacity:` here: `NvGtkHost::apply_chrome` already calls `gtk_widget_set_opacity`.
  const std::string base =
      visual_box_css_props(s.style.visual_background, s.style.has_visual_border(), s.style.visual_border_width,
                           s.style.visual_border_color, s.style.visual_border_radius) +
      typography_css_props(s.style.text_color, s.style.font_size, s.style.font_weight, s.style.font_family);
  if (!base.empty()) {
    out += "dropdown." + selector + " > button {\n" + base + "}\n";
  }
  if (s.tint.has_value()) {
    const std::string color = css_rgba(*s.tint);
    out += "dropdown." + selector + " > button {\n  border-color: " + color + ";\n}\n";
  }
  return out;
}

class GtkSelectComponent final : public GtkNativeViewComponent {
 public:
  struct Entry {
    GtkSelectComponent* owner = nullptr;
    std::shared_ptr<std::atomic<bool>> alive;
    NvGtkHost* host = nullptr;
    uint32_t id = 0u;
    GtkWidget* widget = nullptr;
    GtkListItemFactory* list_factory = nullptr;
    gulong selected_handler = 0u;
    gulong factory_setup_handler = 0u;
    gulong factory_bind_handler = 0u;
    bool has_visual_children = false;
    bool has_placeholder_slot = false;
    bool syncing = false;
    bool in_selected_changed = false;
    bool restart_pending = false;
    bool synced = false;
    std::string css_class;
    std::string synced_placeholder;
    std::vector<SelectOption> synced_options;
    SelectResolvedState state;
  };

  GtkSelectComponent() : instance_id_(g_next_instance_id.fetch_add(1u, std::memory_order_relaxed)) {}

  ~GtkSelectComponent() override {
    alive_->store(false, std::memory_order_release);
    clear();
  }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SELECT_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  /// Sizes the trigger to a real `GtkDropDown` fitting its placeholder and longest option label, so
  /// the frame matches GTK's own control height. Off the GTK UI thread it falls back to the shared
  /// content measure at the last native height.
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::select::measure_native_select_leaf(
        input, native_h_, [&](float& w, float& h) { return probe_native_trigger(input, w, h); }, out_w, out_h);
  }
  [[nodiscard]] bool owns_press(GtkWidget* const& widget) const noexcept override {
    return widget != nullptr && GTK_IS_DROP_DOWN(widget);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                uint32_t index) const noexcept override {
    const uint16_t base = nv::select::select_subtag(scene, index);
    const GtkAccessibleRole role = resolve_role(scene, tables, index, GTK_ACCESSIBLE_ROLE_COMBO_BOX);
    return static_cast<uint16_t>(base | (static_cast<uint16_t>(role) << 8u));
  }

  [[nodiscard]] GtkWidget* child_container(GtkWidget* const& widget) const noexcept override {
    return entries_.deferred_container(widget);
  }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, bool full) override {
    options_cache_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                                 full);
  }

  void mount_batch(GtkNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<GtkWidget*>> items, host::ResourceLookup) override {
    css_.ensure_provider();
    for (auto& it : items) {
      const bool visual_kids = (host::tag_subtag(it.tag) & 1u) != 0u;
      const auto role = static_cast<GtkAccessibleRole>((host::tag_subtag(it.tag) >> 8u) & 0xFFu);
      GtkWidget* widget =
          visual_kids ? GTK_WIDGET(g_object_new(GTK_TYPE_FIXED, "accessible-role", role, nullptr))
                      : GTK_WIDGET(g_object_new(GTK_TYPE_DROP_DOWN, "accessible-role", role, nullptr));

      auto entry = std::make_unique<Entry>();
      entry->owner = this;
      entry->alive = alive_;
      entry->host = ctx.host;
      entry->id = it.id;
      entry->widget = widget;
      entry->has_visual_children = visual_kids;
      entry->css_class = "nv-sel-" + std::to_string(instance_id_) + "-node-" + std::to_string(it.id);
      gtk_widget_add_css_class(widget, entry->css_class.c_str());

      g_object_add_weak_pointer(G_OBJECT(widget), reinterpret_cast<gpointer*>(&entry->widget));
      if (!visual_kids) {
        GtkListItemFactory* factory = gtk_signal_list_item_factory_new();
        entry->list_factory = factory;
        entry->factory_setup_handler =
            g_signal_connect(factory, "setup", host::to_gcallback(&on_item_setup), nullptr);
        entry->factory_bind_handler =
            g_signal_connect(factory, "bind", host::to_gcallback(&on_item_bind), entry.get());
        gtk_drop_down_set_list_factory(GTK_DROP_DOWN(widget), factory);
        g_object_unref(factory);
        g_object_add_weak_pointer(G_OBJECT(entry->list_factory), reinterpret_cast<gpointer*>(&entry->list_factory));

        entry->selected_handler =
            g_signal_connect(widget, "notify::selected", host::to_gcallback(&on_selected_changed), entry.get());
      }
      entries_.insert(it.id, widget, std::move(entry));
      *it.handle = widget;
    }
  }

  void sync_batch(GtkNativeSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<GtkWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    css_.ensure_provider();
    for (const uint32_t id : detached_owners) {
      options_cache_.erase(id);
      entries_.teardown(id, css_, disconnect_entry);
    }

    SelectResolvedState next;
    for (const auto& it : items) {
      Entry* ep = entries_.find(it.id);
      if (ep == nullptr || ep->widget == nullptr) continue;
      Entry& e = *ep;
      e.host = ctx.host;
      if (!nv::select::resolve_select_state(scene, tables, table, it.index, options_cache_.find(it.id), next)) {
        continue;
      }

      const bool changed = !e.synced || !(e.state == next);
      e.state = std::move(next);
      e.synced = true;

      reconcile_select_state(e);

      // Always enforce sensitivity outside `if (changed)` so accessibility-only updates cannot clear it.
      const gboolean sensitive = e.state.effective_disabled() ? FALSE : TRUE;
      if (gtk_widget_get_sensitive(e.widget) != sensitive) {
        gtk_widget_set_sensitive(e.widget, sensitive);
      }
      const GtkTextDirection want_dir = e.state.rtl ? GTK_TEXT_DIR_RTL : GTK_TEXT_DIR_LTR;
      if (gtk_widget_get_direction(e.widget) != want_dir) {
        gtk_widget_set_direction(e.widget, want_dir);
      }
      if (changed) {
        css_.set_rule(it.id, build_select_css_rule(e.css_class, e.state, e.has_visual_children));
      }

      if (ctx.host != nullptr) {
        const GtkAccessibleRole role = resolve_role(scene, tables, it.index, GTK_ACCESSIBLE_ROLE_COMBO_BOX);
        const bool explicit_label = has_explicit_a11y_label(scene, tables, it.index);
        const std::string val_text(e.state.selected_label());
        ctx.host->update_native_semantics(it.id, [&](GtkNodeSemantics& s) {
          s.role = role;
          if (!explicit_label) s.label = e.state.label;
          s.value_text = val_text;
          s.placeholder = e.state.placeholder;
          s.disabled = e.state.effective_disabled();
        });
      }
    }
    css_.flush();
  }

  void unmount_batch(GtkNativeSyncContext&, std::span<host::UnmountItem<GtkWidget*>> items) override {
    options_cache_.erase_unmounted(items);
    entries_.unmount_all(items, css_, disconnect_entry);
  }

  bool focus(GtkNativeSyncContext&, GtkWidget*& widget) override {
    if (widget == nullptr) return false;
    (void)gtk_widget_grab_focus(widget);
    return true;
  }

  void clear() noexcept override {
    options_cache_.clear();
    entries_.clear(css_, disconnect_entry);
  }

 private:
  /// Border-box size of the probe `GtkDropDown` showing each trigger label in turn (it sizes its
  /// button to the selected item): the widest and tallest. `false` off the GTK UI thread.
  bool probe_native_trigger(const NvLeafMeasureInput& input, float& out_w, float& out_h) const {
    GtkWidget* probe = probe_.get([] { return gtk_drop_down_new_from_strings(nullptr); });
    if (probe == nullptr) return false;
    probe_.apply_font(input);
    GtkDropDown* dd = GTK_DROP_DOWN(probe);
    GtkStringList* list = GTK_STRING_LIST(gtk_drop_down_get_model(dd));
    out_w = 0.0f;
    out_h = 0.0f;
    const auto fit = [&](std::string_view label) {
      const std::string text(label);
      const char* const strs[] = {text.c_str(), nullptr};
      gtk_string_list_splice(list, 0u, g_list_model_get_n_items(G_LIST_MODEL(list)), strs);
      gtk_drop_down_set_selected(dd, 0u);
      float w = 0.0f;
      float h = 0.0f;
      nv::gtk_util::natural_size(probe, w, h);
      out_w = std::max(out_w, w);
      out_h = std::max(out_h, h);
    };
    bool any = false;
    nv::select::for_each_trigger_label(input, [&](std::string_view label) {
      any = true;
      fit(label);
    });
    if (!any) fit({});
    return true;
  }

  static guint expected_widget_pos(const Entry& e) noexcept {
    if (const auto idx = e.state.valid_selected_index()) {
      return static_cast<guint>(*idx + (e.has_placeholder_slot ? 1u : 0u));
    }
    return e.has_placeholder_slot ? 0u : GTK_INVALID_LIST_POSITION;
  }

  static void reconcile_select_state(Entry& e) noexcept {
    if (e.has_visual_children || e.widget == nullptr || !GTK_IS_DROP_DOWN(e.widget)) return;
    GtkDropDown* dd = GTK_DROP_DOWN(e.widget);
    const bool want_ph = !e.state.valid_selected_index().has_value() && !e.state.placeholder.empty();
    const bool model_dirty = (gtk_drop_down_get_model(dd) == nullptr) || (want_ph != e.has_placeholder_slot) ||
                             (want_ph && e.synced_placeholder != e.state.placeholder) ||
                             (e.synced_options != e.state.options);

    const guint before_pos = gtk_drop_down_get_selected(dd);
    bool emitted = false;
    e.syncing = true;
    if (model_dirty) {
      std::vector<const char*> strs;
      strs.reserve(e.state.options.size() + (want_ph ? 2u : 1u));
      if (want_ph) strs.push_back(e.state.placeholder.c_str());
      for (const auto& opt : e.state.options) strs.push_back(opt.label.c_str());
      strs.push_back(nullptr);

      e.has_placeholder_slot = want_ph;
      e.synced_placeholder = e.state.placeholder;
      e.synced_options = e.state.options;

      // Mutate the existing `GtkStringList` in place rather than calling `gtk_drop_down_set_model`
      // so GTK4 never unrefs the active `GtkSingleSelection` mid-`notify::selected` emission.
      GListModel* existing = gtk_drop_down_get_model(dd);
      if (existing != nullptr && GTK_IS_STRING_LIST(existing)) {
        gtk_string_list_splice(GTK_STRING_LIST(existing), 0u, g_list_model_get_n_items(existing), strs.data());
      } else {
        GtkStringList* list = gtk_string_list_new(strs.data());
        gtk_drop_down_set_model(dd, G_LIST_MODEL(list));
        g_object_unref(list);
      }
      if (gtk_drop_down_get_selected(dd) != before_pos) emitted = true;
    }
    const guint want_pos = expected_widget_pos(e);
    if (gtk_drop_down_get_selected(dd) != want_pos) {
      gtk_drop_down_set_selected(dd, want_pos);
      emitted = true;
    }
    // `GObject::notify::selected` is `G_SIGNAL_NO_RECURSE`: changing selection while
    // `on_selected_changed` is on the stack schedules `EMISSION_RESTART` after `e.syncing` clears.
    if (e.in_selected_changed && emitted) {
      e.restart_pending = true;
    }
    e.syncing = false;
  }

  static void disconnect_entry(Entry& e) noexcept {
    e.owner = nullptr;
    if (e.list_factory != nullptr) {
      if (e.factory_setup_handler != 0u) {
        g_signal_handler_disconnect(e.list_factory, e.factory_setup_handler);
      }
      if (e.factory_bind_handler != 0u) {
        g_signal_handler_disconnect(e.list_factory, e.factory_bind_handler);
      }
      g_object_remove_weak_pointer(G_OBJECT(e.list_factory), reinterpret_cast<gpointer*>(&e.list_factory));
      e.list_factory = nullptr;
    }
    e.factory_setup_handler = 0u;
    e.factory_bind_handler = 0u;

    if (e.widget != nullptr) {
      if (e.selected_handler != 0u) {
        g_signal_handler_disconnect(e.widget, e.selected_handler);
        e.selected_handler = 0u;
      }
      if (GTK_IS_DROP_DOWN(e.widget)) {
        gtk_drop_down_set_list_factory(GTK_DROP_DOWN(e.widget), nullptr);
      }
      g_object_remove_weak_pointer(G_OBJECT(e.widget), reinterpret_cast<gpointer*>(&e.widget));
      e.widget = nullptr;
    } else {
      e.selected_handler = 0u;
    }
  }

  static void on_item_setup(GtkSignalListItemFactory*, GtkListItem* item, gpointer) {
    GtkWidget* lbl = gtk_label_new(nullptr);
    gtk_label_set_xalign(GTK_LABEL(lbl), 0.0f);
    gtk_list_item_set_child(item, lbl);
  }

  static void on_item_bind(GtkSignalListItemFactory*, GtkListItem* item, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    GtkWidget* child = gtk_list_item_get_child(item);
    gpointer obj = gtk_list_item_get_item(item);
    if (!GTK_IS_LABEL(child) || !GTK_IS_STRING_OBJECT(obj)) return;
    const char* text = gtk_string_object_get_string(GTK_STRING_OBJECT(obj));
    gtk_label_set_label(GTK_LABEL(child), text != nullptr ? text : "");
    bool disabled = false;
    if (e != nullptr) {
      const guint pos = gtk_list_item_get_position(item);
      if (e->has_placeholder_slot) {
        disabled = (pos == 0u) || e->state.is_option_disabled(static_cast<size_t>(pos - 1u));
      } else {
        disabled = e->state.is_option_disabled(static_cast<size_t>(pos));
      }
    }
    gtk_widget_set_sensitive(child, disabled ? FALSE : TRUE);
    gtk_list_item_set_selectable(item, disabled ? FALSE : TRUE);
  }

  static void on_selected_changed(GObject* obj, GParamSpec*, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || e->syncing || !GTK_IS_DROP_DOWN(obj)) return;
    if (e->restart_pending) {
      e->restart_pending = false;
      return;
    }
    const auto comp_alive = e->alive;
    GtkSelectComponent* const owner = e->owner;
    NvGtkHost* const host = e->host;
    const uint32_t id = e->id;
    e->in_selected_changed = true;
    const auto finish = [&]() noexcept {
      if (comp_alive && comp_alive->load(std::memory_order_acquire) && owner != nullptr) {
        if (Entry* cur = owner->entries_.find(id); cur != nullptr) cur->in_selected_changed = false;
      }
    };

    if (e->state.effective_disabled()) {
      reconcile_select_state(*e);
      finish();
      return;
    }

    const guint pos = gtk_drop_down_get_selected(GTK_DROP_DOWN(obj));
    std::optional<size_t> next_opt;
    if (pos == GTK_INVALID_LIST_POSITION) {
      if (!e->has_placeholder_slot && e->state.valid_selected_index().has_value()) {
        next_opt = std::nullopt;
      } else {
        reconcile_select_state(*e);
        finish();
        return;
      }
    } else if (e->has_placeholder_slot) {
      if (pos == 0u) {
        reconcile_select_state(*e);
        finish();
        return;
      }
      const size_t opt_idx = static_cast<size_t>(pos - 1u);
      if (opt_idx >= e->state.options.size() || e->state.is_option_disabled(opt_idx)) {
        reconcile_select_state(*e);
        finish();
        return;
      }
      next_opt = opt_idx;
    } else {
      const size_t opt_idx = static_cast<size_t>(pos);
      if (opt_idx >= e->state.options.size() || e->state.is_option_disabled(opt_idx)) {
        reconcile_select_state(*e);
        finish();
        return;
      }
      next_opt = opt_idx;
    }

    if (host != nullptr) {
      const std::array<uint32_t, 6> words{nv::select::encode_select_index(next_opt), 0u, 0u, 0u, 0u, 0u};
      (void)host->dispatch_table_event(NV_TABLE_SELECT_KEY, id, NV_SELECT_EVENT_CHANGE, words);
    }
    if (comp_alive && comp_alive->load(std::memory_order_acquire) && owner != nullptr) {
      if (Entry* cur = owner->entries_.find(id); cur != nullptr) {
        reconcile_select_state(*cur);
      }
    }
    finish();
  }

  uint32_t instance_id_ = 0u;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  nv::select::SelectOptionsCache options_cache_;
  nv::gtk_util::ScopedCssStore css_;
  nv::gtk_util::NativeWidgetMap<Entry> entries_;
  mutable nv::gtk_util::ProbeWidget probe_;
  mutable host::LeafNativeHeight native_h_;
};

}  // namespace

std::unique_ptr<GtkNativeViewComponent> make_select_component() { return std::make_unique<GtkSelectComponent>(); }

}  // namespace nv::select_gtk
