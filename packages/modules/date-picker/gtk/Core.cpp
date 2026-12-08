// `nv.date_picker` GTK4 `NativeViewComponent` plugin (`GtkMenuButton` + `GtkPopover` +
// `GtkCalendar`, plus `GtkFixed` child-deferral container).
#include <nv/date_picker/gtk/component.hpp>

#include <nv/date_picker/nv_date_picker_tables.generated.h>
#include <nv/date_picker/state.hpp>
#include <nv/gtk_component_helpers.hpp>

#include <array>
#include <atomic>
#include <memory>
#include <string>

namespace nv::date_picker_gtk {

namespace {

using nv::date_picker::DatePickerResolvedState;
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

std::atomic<uint32_t> g_next_instance_id{1u};

std::string build_date_picker_css_rule(const std::string& selector, const DatePickerResolvedState& s,
                                       bool has_visual_children) {
  if (has_visual_children) return deferred_container_css(selector);

  std::string out;
  // Do NOT emit CSS `opacity:` here: `NvGtkHost::apply_chrome` already calls `gtk_widget_set_opacity`.
  const std::string base =
      visual_box_css_props(s.style.visual_background, s.style.has_visual_border(), s.style.visual_border_width,
                           s.style.visual_border_color, s.style.visual_border_radius) +
      typography_css_props(s.style.text_color, s.style.font_size, s.style.font_weight, s.style.font_family);
  if (!base.empty()) {
    out += "menubutton." + selector + " > button {\n" + base + "}\n";
  }
  if (s.tint.has_value()) {
    const std::string color = css_rgba(*s.tint);
    out += "menubutton." + selector + " > button {\n  border-color: " + color + ";\n}\n";
  }
  return out;
}

void set_calendar_date(GtkCalendar* cal, GDateTime* dt) noexcept {
#if GTK_CHECK_VERSION(4, 20, 0)
  gtk_calendar_set_date(cal, dt);
#else
  gtk_calendar_select_day(cal, dt);
#endif
}

class GtkDatePickerComponent final : public GtkNativeViewComponent {
 public:
  struct Entry {
    GtkDatePickerComponent* owner = nullptr;
    std::shared_ptr<std::atomic<bool>> alive;
    NvGtkHost* host = nullptr;
    uint32_t id = 0u;
    GtkWidget* widget = nullptr;
    GtkWidget* popover = nullptr;
    GtkWidget* calendar = nullptr;
    gulong day_selected_handler = 0u;
    bool has_visual_children = false;
    bool syncing = false;
    bool synced = false;
    std::string css_class;
    DatePickerResolvedState state;
  };

  GtkDatePickerComponent() : instance_id_(g_next_instance_id.fetch_add(1u, std::memory_order_relaxed)) {}

  ~GtkDatePickerComponent() override {
    alive_->store(false, std::memory_order_release);
    clear();
  }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_DATE_PICKER_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::date_picker::measure_date_picker_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool owns_press(GtkWidget* const& widget) const noexcept override {
    return widget != nullptr && GTK_IS_MENU_BUTTON(widget);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                uint32_t index) const noexcept override {
    const uint16_t base = nv::date_picker::date_picker_subtag(scene, index);
    const GtkAccessibleRole role = resolve_role(scene, tables, index, GTK_ACCESSIBLE_ROLE_COMBO_BOX);
    return static_cast<uint16_t>(base | (static_cast<uint16_t>(role) << 8u));
  }

  [[nodiscard]] GtkWidget* child_container(GtkWidget* const& widget) const noexcept override {
    return entries_.deferred_container(widget);
  }

  void mount_batch(GtkNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<GtkWidget*>> items, host::ResourceLookup) override {
    css_.ensure_provider();
    for (auto& it : items) {
      const bool visual_kids = (host::tag_subtag(it.tag) & 1u) != 0u;
      const auto role = static_cast<GtkAccessibleRole>((host::tag_subtag(it.tag) >> 8u) & 0xFFu);
      GtkWidget* widget =
          visual_kids ? GTK_WIDGET(g_object_new(GTK_TYPE_FIXED, "accessible-role", role, nullptr))
                      : GTK_WIDGET(g_object_new(GTK_TYPE_MENU_BUTTON, "accessible-role", role, nullptr));

      auto entry = std::make_unique<Entry>();
      entry->owner = this;
      entry->alive = alive_;
      entry->host = ctx.host;
      entry->id = it.id;
      entry->widget = widget;
      entry->has_visual_children = visual_kids;
      entry->css_class = "nv-dp-" + std::to_string(instance_id_) + "-node-" + std::to_string(it.id);
      gtk_widget_add_css_class(widget, entry->css_class.c_str());

      g_object_add_weak_pointer(G_OBJECT(widget), reinterpret_cast<gpointer*>(&entry->widget));
      if (!visual_kids) {
        GtkWidget* pop = gtk_popover_new();
        GtkWidget* cal = gtk_calendar_new();
        gtk_popover_set_child(GTK_POPOVER(pop), cal);
        gtk_menu_button_set_popover(GTK_MENU_BUTTON(widget), pop);

        entry->popover = pop;
        entry->calendar = cal;
        g_object_add_weak_pointer(G_OBJECT(pop), reinterpret_cast<gpointer*>(&entry->popover));
        g_object_add_weak_pointer(G_OBJECT(cal), reinterpret_cast<gpointer*>(&entry->calendar));
        entry->day_selected_handler =
            g_signal_connect(cal, "day-selected", host::to_gcallback(&on_day_selected), entry.get());
      }
      entries_.insert(it.id, widget, std::move(entry));
      *it.handle = widget;
    }
  }

  void sync_batch(GtkNativeSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<GtkWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    css_.ensure_provider();
    for (const uint32_t id : detached_owners) entries_.teardown(id, css_, disconnect_entry);

    DatePickerResolvedState next;
    for (const auto& it : items) {
      Entry* ep = entries_.find(it.id);
      if (ep == nullptr || ep->widget == nullptr) continue;
      Entry& e = *ep;
      e.host = ctx.host;
      if (!nv::date_picker::resolve_date_picker_state(scene, tables, table, it.index, next)) continue;

      const bool changed = !e.synced || !(e.state == next);
      e.state = std::move(next);
      e.synced = true;

      reconcile_date_state(e);

      // Always enforce sensitivity outside `if (changed)` so accessibility-only updates cannot clear it.
      const gboolean sensitive = e.state.effective_disabled() ? FALSE : TRUE;
      if (gtk_widget_get_sensitive(e.widget) != sensitive) {
        gtk_widget_set_sensitive(e.widget, sensitive);
      }
      if (changed) {
        css_.set_rule(it.id, build_date_picker_css_rule(e.css_class, e.state, e.has_visual_children));
      }

      if (ctx.host != nullptr) {
        const GtkAccessibleRole role = resolve_role(scene, tables, it.index, GTK_ACCESSIBLE_ROLE_COMBO_BOX);
        const bool explicit_label = has_explicit_a11y_label(scene, tables, it.index);
        const std::string iso = nv::date_picker::format_iso_date_string(e.state.clamped_value());
        ctx.host->update_native_semantics(it.id, [&](GtkNodeSemantics& s) {
          s.role = role;
          if (!explicit_label) s.label = e.state.label;
          s.value_text = iso;
          s.placeholder = e.state.placeholder;
          s.disabled = e.state.effective_disabled();
        });
      }
    }
    css_.flush();
  }

  void unmount_batch(GtkNativeSyncContext&, std::span<host::UnmountItem<GtkWidget*>> items) override {
    entries_.unmount_all(items, css_, disconnect_entry);
  }

  bool focus(GtkNativeSyncContext&, GtkWidget*& widget) override {
    if (widget == nullptr) return false;
    (void)gtk_widget_grab_focus(widget);
    return true;
  }

  void clear() noexcept override { entries_.clear(css_, disconnect_entry); }

 private:
  static void reconcile_date_state(Entry& e) noexcept {
    if (e.widget == nullptr) return;
    const GtkTextDirection want_dir = e.state.rtl ? GTK_TEXT_DIR_RTL : GTK_TEXT_DIR_LTR;
    if (gtk_widget_get_direction(e.widget) != want_dir) {
      gtk_widget_set_direction(e.widget, want_dir);
    }
    if (e.has_visual_children || !GTK_IS_MENU_BUTTON(e.widget)) return;

    e.syncing = true;
    char iso_buf[10]{};
    const auto [disp_sv, is_placeholder] = e.state.display_text(iso_buf);
    (void)is_placeholder;
    const std::string disp(disp_sv);
    const char* cur = gtk_menu_button_get_label(GTK_MENU_BUTTON(e.widget));
    const std::string cur_s = cur != nullptr ? cur : "";
    if (cur_s != disp) {
      gtk_menu_button_set_label(GTK_MENU_BUTTON(e.widget), disp.c_str());
    }

    if (e.popover != nullptr && gtk_widget_get_direction(e.popover) != want_dir) {
      gtk_widget_set_direction(e.popover, want_dir);
    }
    if (e.calendar != nullptr && GTK_IS_CALENDAR(e.calendar)) {
      if (gtk_widget_get_direction(e.calendar) != want_dir) {
        gtk_widget_set_direction(e.calendar, want_dir);
      }
      if (const auto civil = nv::date_picker::unpack_date(e.state.clamped_value())) {
        GDateTime* cur_dt = gtk_calendar_get_date(GTK_CALENDAR(e.calendar));
        const bool same = cur_dt != nullptr && g_date_time_get_year(cur_dt) == civil->year &&
                          g_date_time_get_month(cur_dt) == static_cast<gint>(civil->month) &&
                          g_date_time_get_day_of_month(cur_dt) == static_cast<gint>(civil->day);
        if (cur_dt != nullptr) g_date_time_unref(cur_dt);
        if (!same) {
          if (GDateTime* target = g_date_time_new_utc(civil->year, civil->month, civil->day, 12, 0, 0.0)) {
            set_calendar_date(GTK_CALENDAR(e.calendar), target);
            g_date_time_unref(target);
          }
        }
      }
    }
    e.syncing = false;
  }

  static void disconnect_entry(Entry& e) noexcept {
    e.owner = nullptr;
    if (e.calendar != nullptr) {
      if (e.day_selected_handler != 0u) {
        g_signal_handler_disconnect(e.calendar, e.day_selected_handler);
        e.day_selected_handler = 0u;
      }
      g_object_remove_weak_pointer(G_OBJECT(e.calendar), reinterpret_cast<gpointer*>(&e.calendar));
      e.calendar = nullptr;
    } else {
      e.day_selected_handler = 0u;
    }
    if (e.popover != nullptr) {
      g_object_remove_weak_pointer(G_OBJECT(e.popover), reinterpret_cast<gpointer*>(&e.popover));
      e.popover = nullptr;
    }
    if (e.widget != nullptr) {
      g_object_remove_weak_pointer(G_OBJECT(e.widget), reinterpret_cast<gpointer*>(&e.widget));
      e.widget = nullptr;
    }
  }

  static void on_day_selected(GtkCalendar* cal, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || e->syncing || cal == nullptr) return;
    const auto comp_alive = e->alive;
    GtkDatePickerComponent* const owner = e->owner;
    NvGtkHost* const host = e->host;
    const uint32_t id = e->id;

    if (e->state.effective_disabled()) {
      reconcile_date_state(*e);
      return;
    }

    GDateTime* dt = gtk_calendar_get_date(cal);
    if (dt == nullptr) return;
    const int32_t y = g_date_time_get_year(dt);
    const int32_t m = g_date_time_get_month(dt);
    const int32_t d = g_date_time_get_day_of_month(dt);
    g_date_time_unref(dt);

    const auto packed = (m >= 1 && m <= 12 && d >= 1 && d <= 31)
                            ? nv::date_picker::pack_date(y, static_cast<uint8_t>(m), static_cast<uint8_t>(d))
                            : std::nullopt;
    if (!packed) {
      reconcile_date_state(*e);
      return;
    }
    const auto [lo, hi] = e->state.normalized_bounds();
    const int32_t clamped = nv::date_picker::clamp_date(*packed, lo, hi);

    if (e->popover != nullptr && GTK_IS_POPOVER(e->popover)) {
      gtk_popover_popdown(GTK_POPOVER(e->popover));
    }
    if (host != nullptr) {
      const std::array<uint32_t, 6> words{nv::date_picker::encode_date_payload(clamped), 0u, 0u, 0u, 0u, 0u};
      (void)host->dispatch_table_event(NV_TABLE_DATE_PICKER_KEY, id, NV_DATE_PICKER_EVENT_CHANGE, words);
    }
    if (comp_alive && comp_alive->load(std::memory_order_acquire) && owner != nullptr) {
      if (Entry* cur = owner->entries_.find(id); cur != nullptr) {
        reconcile_date_state(*cur);
      }
    }
  }

  uint32_t instance_id_ = 0u;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  nv::gtk_util::ScopedCssStore css_;
  nv::gtk_util::NativeWidgetMap<Entry> entries_;
};

}  // namespace

std::unique_ptr<GtkNativeViewComponent> make_date_picker_component() {
  return std::make_unique<GtkDatePickerComponent>();
}

}  // namespace nv::date_picker_gtk
