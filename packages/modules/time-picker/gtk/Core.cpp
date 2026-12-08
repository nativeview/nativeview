// `nv.time_picker` GTK4 `NativeViewComponent` plugin (horizontal `GtkBox` hosting native
// `GtkSpinButton` hour/minute/second editors + AM/PM `GtkToggleButton`, plus `GtkFixed`
// child-deferral container).
#include <nv/time_picker/gtk/component.hpp>

#include <nv/gtk_component_helpers.hpp>
#include <nv/time_picker/nv_time_picker_tables.generated.h>
#include <nv/time_picker/state.hpp>

#include <algorithm>
#include <array>
#include <atomic>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <memory>
#include <numeric>
#include <string>

namespace nv::time_picker_gtk {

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
using nv::time_picker::TimePickerResolvedState;

std::atomic<uint32_t> g_next_instance_id{1u};

std::string build_time_picker_css_rule(const std::string& selector, const TimePickerResolvedState& s,
                                       bool has_visual_children) {
  if (has_visual_children) return deferred_container_css(selector);

  std::string out;
  // Do NOT emit CSS `opacity:` here: `NvGtkHost::apply_chrome` already calls `gtk_widget_set_opacity`.
  const std::string box_props =
      visual_box_css_props(s.style.visual_background, s.style.has_visual_border(), s.style.visual_border_width,
                           s.style.visual_border_color, s.style.visual_border_radius);
  if (!box_props.empty()) {
    out += "box." + selector + " {\n" + box_props + "}\n";
  } else if (s.style.is_dark) {
    out += "box." + selector + " spinbutton, box." + selector + " togglebutton {\n  background-color: " +
           css_rgba(nv::time_picker::policy_surface_color(true)) + ";\n  background-image: none;\n  border-color: " +
           css_rgba(nv::time_picker::policy_border_color(true)) + ";\n  color: " +
           css_rgba(nv::time_picker::policy_text_color(true)) + ";\n}\n";
  }
  const std::string typo_props =
      typography_css_props(s.style.text_color, s.style.font_size, s.style.font_weight, s.style.font_family);
  if (!typo_props.empty()) {
    out += "box." + selector + " spinbutton, box." + selector + " label, box." + selector + " togglebutton {\n" +
           typo_props + "}\n";
  }
  if (s.tint.has_value()) {
    const std::string color = css_rgba(*s.tint);
    out += "box." + selector + " spinbutton, box." + selector + " togglebutton {\n  border-color: " + color + ";\n}\n";
    out += "box." + selector + " togglebutton:checked {\n  background-color: " + color +
           ";\n  background-image: none;\n  color: #ffffff;\n}\n";
  }
  return out;
}

class GtkTimePickerComponent final : public GtkNativeViewComponent {
 public:
  struct Entry {
    GtkTimePickerComponent* owner = nullptr;
    std::shared_ptr<std::atomic<bool>> alive;
    NvGtkHost* host = nullptr;
    uint32_t id = 0u;
    GtkWidget* widget = nullptr;
    GtkWidget* hour_spin = nullptr;
    GtkWidget* colon_hm = nullptr;
    GtkWidget* minute_spin = nullptr;
    GtkWidget* colon_ms = nullptr;
    GtkWidget* second_spin = nullptr;
    GtkWidget* meridiem_btn = nullptr;
    gulong hour_handler = 0u;
    gulong hour_output_handler = 0u;
    gulong minute_handler = 0u;
    gulong minute_output_handler = 0u;
    gulong second_handler = 0u;
    gulong second_output_handler = 0u;
    gulong meridiem_handler = 0u;
    bool has_visual_children = false;
    bool syncing = false;
    bool synced = false;
    int32_t last_reconciled_seconds = -1;
    std::string css_class;
    TimePickerResolvedState state;
  };

  GtkTimePickerComponent() : instance_id_(g_next_instance_id.fetch_add(1u, std::memory_order_relaxed)) {}

  ~GtkTimePickerComponent() override {
    alive_->store(false, std::memory_order_release);
    clear();
  }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_TIME_PICKER_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::time_picker::measure_time_picker_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool owns_press(GtkWidget* const& widget) const noexcept override {
    const Entry* e = entries_.find_by_widget(widget);
    return e != nullptr && !e->has_visual_children && GTK_IS_BOX(widget);
  }
  [[nodiscard]] bool owns_native_pointer(uint32_t node_id, GtkWidget* const&) const noexcept override {
    const Entry* e = entries_.find(node_id);
    return e != nullptr && e->widget != nullptr && !e->has_visual_children && !e->state.effective_disabled();
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                uint32_t index) const noexcept override {
    const uint16_t base = nv::time_picker::time_picker_subtag(scene, index);
    const GtkAccessibleRole role = resolve_role(scene, tables, index, GTK_ACCESSIBLE_ROLE_GROUP);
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
                      : GTK_WIDGET(g_object_new(GTK_TYPE_BOX, "orientation", GTK_ORIENTATION_HORIZONTAL, "spacing", 2,
                                                "accessible-role", role, nullptr));

      auto entry = std::make_unique<Entry>();
      entry->owner = this;
      entry->alive = alive_;
      entry->host = ctx.host;
      entry->id = it.id;
      entry->widget = widget;
      entry->has_visual_children = visual_kids;
      entry->css_class = "nv-tp-" + std::to_string(instance_id_) + "-node-" + std::to_string(it.id);
      gtk_widget_add_css_class(widget, entry->css_class.c_str());
      g_object_add_weak_pointer(G_OBJECT(widget), reinterpret_cast<gpointer*>(&entry->widget));

      if (!visual_kids) {
        const auto make_spin = [](double lo, double hi) {
          GtkWidget* sp = gtk_spin_button_new_with_range(lo, hi, 1.0);
          gtk_spin_button_set_digits(GTK_SPIN_BUTTON(sp), 0u);
          gtk_spin_button_set_numeric(GTK_SPIN_BUTTON(sp), TRUE);
          gtk_spin_button_set_wrap(GTK_SPIN_BUTTON(sp), TRUE);
          gtk_editable_set_width_chars(GTK_EDITABLE(sp), 2);
          gtk_widget_set_hexpand(sp, TRUE);
          gtk_widget_set_vexpand(sp, TRUE);
          return sp;
        };

        entry->hour_spin = make_spin(1.0, 12.0);
        entry->colon_hm = gtk_label_new(":");
        entry->minute_spin = make_spin(0.0, 59.0);
        entry->colon_ms = gtk_label_new(":");
        entry->second_spin = make_spin(0.0, 59.0);
        entry->meridiem_btn = gtk_toggle_button_new_with_label("AM");
        gtk_widget_set_vexpand(entry->meridiem_btn, TRUE);

        gtk_box_append(GTK_BOX(widget), entry->hour_spin);
        gtk_box_append(GTK_BOX(widget), entry->colon_hm);
        gtk_box_append(GTK_BOX(widget), entry->minute_spin);
        gtk_box_append(GTK_BOX(widget), entry->colon_ms);
        gtk_box_append(GTK_BOX(widget), entry->second_spin);
        gtk_box_append(GTK_BOX(widget), entry->meridiem_btn);

        g_object_add_weak_pointer(G_OBJECT(entry->hour_spin), reinterpret_cast<gpointer*>(&entry->hour_spin));
        g_object_add_weak_pointer(G_OBJECT(entry->colon_hm), reinterpret_cast<gpointer*>(&entry->colon_hm));
        g_object_add_weak_pointer(G_OBJECT(entry->minute_spin), reinterpret_cast<gpointer*>(&entry->minute_spin));
        g_object_add_weak_pointer(G_OBJECT(entry->colon_ms), reinterpret_cast<gpointer*>(&entry->colon_ms));
        g_object_add_weak_pointer(G_OBJECT(entry->second_spin), reinterpret_cast<gpointer*>(&entry->second_spin));
        g_object_add_weak_pointer(G_OBJECT(entry->meridiem_btn), reinterpret_cast<gpointer*>(&entry->meridiem_btn));

        entry->hour_output_handler =
            g_signal_connect(entry->hour_spin, "output", host::to_gcallback(&on_hour_output), entry.get());
        entry->minute_output_handler =
            g_signal_connect(entry->minute_spin, "output", host::to_gcallback(&on_two_digit_output), nullptr);
        entry->second_output_handler =
            g_signal_connect(entry->second_spin, "output", host::to_gcallback(&on_two_digit_output), nullptr);

        entry->hour_handler =
            g_signal_connect(entry->hour_spin, "value-changed", host::to_gcallback(&on_spin_changed), entry.get());
        entry->minute_handler =
            g_signal_connect(entry->minute_spin, "value-changed", host::to_gcallback(&on_spin_changed), entry.get());
        entry->second_handler =
            g_signal_connect(entry->second_spin, "value-changed", host::to_gcallback(&on_spin_changed), entry.get());
        entry->meridiem_handler =
            g_signal_connect(entry->meridiem_btn, "toggled", host::to_gcallback(&on_meridiem_toggled), entry.get());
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

    TimePickerResolvedState next;
    for (const auto& it : items) {
      Entry* ep = entries_.find(it.id);
      if (ep == nullptr || ep->widget == nullptr) continue;
      Entry& e = *ep;
      e.host = ctx.host;
      if (!nv::time_picker::resolve_time_picker_state(scene, tables, table, it.index, next)) continue;

      const bool changed = !e.synced || !(e.state == next);
      e.state = std::move(next);
      e.synced = true;

      reconcile_time_state(e);

      // Always enforce sensitivity outside `if (changed)` so accessibility-only updates cannot clear it.
      const gboolean sensitive = e.state.effective_disabled() ? FALSE : TRUE;
      if (gtk_widget_get_sensitive(e.widget) != sensitive) {
        gtk_widget_set_sensitive(e.widget, sensitive);
      }
      if (changed) {
        css_.set_rule(it.id, build_time_picker_css_rule(e.css_class, e.state, e.has_visual_children));
      }

      if (ctx.host != nullptr) {
        const GtkAccessibleRole role = resolve_role(scene, tables, it.index, GTK_ACCESSIBLE_ROLE_GROUP);
        const bool explicit_label = has_explicit_a11y_label(scene, tables, it.index);
        const std::string disp =
            nv::time_picker::format_display_time_string(e.state.clamped_value(), e.state.use_24h, e.state.include_seconds());
        ctx.host->update_native_semantics(it.id, [&](GtkNodeSemantics& s) {
          s.role = role;
          if (!explicit_label) s.label = e.state.label;
          s.value_text = disp;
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
    if (Entry* e = entries_.find_by_widget(widget); e != nullptr && !e->has_visual_children) {
      if (e->hour_spin != nullptr && gtk_widget_get_sensitive(e->hour_spin)) {
        (void)gtk_widget_grab_focus(e->hour_spin);
        return true;
      }
    }
    (void)gtk_widget_grab_focus(widget);
    return true;
  }

  void clear() noexcept override { entries_.clear(css_, disconnect_entry); }

 private:
  static gboolean on_two_digit_output(GtkSpinButton* spin, gpointer) {
    GtkAdjustment* adj = gtk_spin_button_get_adjustment(spin);
    if (adj == nullptr) return FALSE;
    const int val = static_cast<int>(std::lround(gtk_adjustment_get_value(adj)));
    char buf[8]{};
    std::snprintf(buf, sizeof(buf), "%02d", val);
    const char* cur = gtk_editable_get_text(GTK_EDITABLE(spin));
    if (cur == nullptr || std::strcmp(cur, buf) != 0) {
      gtk_editable_set_text(GTK_EDITABLE(spin), buf);
    }
    return TRUE;
  }

  static gboolean on_hour_output(GtkSpinButton* spin, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr) return FALSE;
    GtkAdjustment* adj = gtk_spin_button_get_adjustment(spin);
    if (adj == nullptr) return FALSE;
    const int val = static_cast<int>(std::lround(gtk_adjustment_get_value(adj)));
    char buf[8]{};
    std::snprintf(buf, sizeof(buf), e->state.use_24h ? "%02d" : "%d", val);
    const char* cur = gtk_editable_get_text(GTK_EDITABLE(spin));
    if (cur == nullptr || std::strcmp(cur, buf) != 0) {
      gtk_editable_set_text(GTK_EDITABLE(spin), buf);
    }
    return TRUE;
  }

  static void reconcile_time_state(Entry& e) noexcept {
    if (e.widget == nullptr) return;
    const GtkTextDirection want_dir = e.state.rtl ? GTK_TEXT_DIR_RTL : GTK_TEXT_DIR_LTR;
    if (gtk_widget_get_direction(e.widget) != want_dir) {
      gtk_widget_set_direction(e.widget, want_dir);
    }
    if (e.has_visual_children || !GTK_IS_BOX(e.widget)) return;

    e.syncing = true;
    const bool show_secs = e.state.include_seconds();
    const bool use_24h = e.state.use_24h;
    const int32_t val = e.state.clamped_value();
    const auto [lo, hi] = e.state.normalized_bounds();
    const int32_t fallback_secs = (lo != nv::time_picker::kTimeNone)
                                      ? lo
                                      : ((hi != nv::time_picker::kTimeNone) ? hi : 0);
    const int32_t display_secs = (val != nv::time_picker::kTimeNone) ? val : fallback_secs;
    const auto wt = nv::time_picker::unpack_time(display_secs).value_or(nv::time_picker::WallTime{0u, 0u, 0u});
    e.last_reconciled_seconds =
        nv::time_picker::pack_time(wt.hour, wt.minute, show_secs ? wt.second : 0u).value_or(0);

    if (e.colon_ms != nullptr) gtk_widget_set_visible(e.colon_ms, show_secs ? TRUE : FALSE);
    if (e.second_spin != nullptr) gtk_widget_set_visible(e.second_spin, show_secs ? TRUE : FALSE);
    if (e.meridiem_btn != nullptr) gtk_widget_set_visible(e.meridiem_btn, use_24h ? FALSE : TRUE);

    if (e.hour_spin != nullptr && GTK_IS_SPIN_BUTTON(e.hour_spin)) {
      GtkSpinButton* sp = GTK_SPIN_BUTTON(e.hour_spin);
      GtkAdjustment* adj = gtk_spin_button_get_adjustment(sp);
      const double lo = use_24h ? 0.0 : 1.0;
      const double hi = use_24h ? 23.0 : 12.0;
      if (adj == nullptr || gtk_adjustment_get_lower(adj) != lo || gtk_adjustment_get_upper(adj) != hi) {
        gtk_spin_button_set_range(sp, lo, hi);
      }
      const uint8_t rem = static_cast<uint8_t>(wt.hour % 12u);
      const double want_h = static_cast<double>(use_24h ? static_cast<int>(wt.hour)
                                                        : static_cast<int>(rem == 0u ? 12u : rem));
      if (std::abs(gtk_spin_button_get_value(sp) - want_h) > 1e-6) {
        gtk_spin_button_set_value(sp, want_h);
      }
      (void)on_hour_output(sp, &e);
    }
    if (e.minute_spin != nullptr && GTK_IS_SPIN_BUTTON(e.minute_spin)) {
      GtkSpinButton* sp = GTK_SPIN_BUTTON(e.minute_spin);
      GtkAdjustment* adj = gtk_spin_button_get_adjustment(sp);
      const uint32_t step_s = e.state.normalized_step_seconds();
      const double min_step = (!show_secs && step_s >= 60u && step_s < 3600u && (step_s % 60u) == 0u)
                                  ? static_cast<double>(step_s / 60u)
                                  : 1.0;
      const double min_page = std::max(min_step, 10.0);
      if (adj == nullptr || gtk_adjustment_get_step_increment(adj) != min_step ||
          gtk_adjustment_get_page_increment(adj) != min_page) {
        gtk_spin_button_set_increments(sp, min_step, min_page);
      }
      const double want_m = static_cast<double>(wt.minute);
      if (std::abs(gtk_spin_button_get_value(sp) - want_m) > 1e-6) {
        gtk_spin_button_set_value(sp, want_m);
      }
      (void)on_two_digit_output(sp, nullptr);
    }
    if (e.second_spin != nullptr && GTK_IS_SPIN_BUTTON(e.second_spin)) {
      GtkSpinButton* sp = GTK_SPIN_BUTTON(e.second_spin);
      GtkAdjustment* adj = gtk_spin_button_get_adjustment(sp);
      const uint32_t step_s = e.state.normalized_step_seconds();
      const double sec_step =
          show_secs ? static_cast<double>(step_s < 60u ? step_s : std::gcd(step_s, 60u)) : 1.0;
      const double sec_page = std::max(sec_step, 10.0);
      if (adj == nullptr || gtk_adjustment_get_step_increment(adj) != sec_step ||
          gtk_adjustment_get_page_increment(adj) != sec_page) {
        gtk_spin_button_set_increments(sp, sec_step, sec_page);
      }
      const double want_s = static_cast<double>(wt.second);
      if (std::abs(gtk_spin_button_get_value(sp) - want_s) > 1e-6) {
        gtk_spin_button_set_value(sp, want_s);
      }
      (void)on_two_digit_output(sp, nullptr);
    }
    if (e.meridiem_btn != nullptr && GTK_IS_TOGGLE_BUTTON(e.meridiem_btn)) {
      const bool is_pm = wt.hour >= 12u;
      const gboolean want_active = is_pm ? TRUE : FALSE;
      if (gtk_toggle_button_get_active(GTK_TOGGLE_BUTTON(e.meridiem_btn)) != want_active) {
        gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(e.meridiem_btn), want_active);
      }
      const char* want_lbl = is_pm ? "PM" : "AM";
      const char* cur_lbl = gtk_button_get_label(GTK_BUTTON(e.meridiem_btn));
      if (cur_lbl == nullptr || std::strcmp(cur_lbl, want_lbl) != 0) {
        gtk_button_set_label(GTK_BUTTON(e.meridiem_btn), want_lbl);
      }
    }
    e.syncing = false;
  }

  static void disconnect_widget(GtkWidget*& slot, gulong& h1, gulong& h2) noexcept {
    if (slot != nullptr) {
      if (h1 != 0u) g_signal_handler_disconnect(slot, h1);
      if (h2 != 0u) g_signal_handler_disconnect(slot, h2);
      g_object_remove_weak_pointer(G_OBJECT(slot), reinterpret_cast<gpointer*>(&slot));
      slot = nullptr;
    }
    h1 = 0u;
    h2 = 0u;
  }

  static void disconnect_entry(Entry& e) noexcept {
    e.owner = nullptr;
    gulong zero = 0u;
    disconnect_widget(e.hour_spin, e.hour_handler, e.hour_output_handler);
    disconnect_widget(e.minute_spin, e.minute_handler, e.minute_output_handler);
    disconnect_widget(e.second_spin, e.second_handler, e.second_output_handler);
    disconnect_widget(e.meridiem_btn, e.meridiem_handler, zero);
    disconnect_widget(e.colon_hm, zero, zero);
    disconnect_widget(e.colon_ms, zero, zero);
    disconnect_widget(e.widget, zero, zero);
  }

  static void dispatch_current_time(Entry* e) {
    if (e == nullptr || e->syncing) return;
    const auto comp_alive = e->alive;
    GtkTimePickerComponent* const owner = e->owner;
    NvGtkHost* const host = e->host;
    const uint32_t id = e->id;

    if (e->state.effective_disabled() || e->hour_spin == nullptr || e->minute_spin == nullptr) {
      reconcile_time_state(*e);
      return;
    }

    const int raw_h = gtk_spin_button_get_value_as_int(GTK_SPIN_BUTTON(e->hour_spin));
    const int raw_m = gtk_spin_button_get_value_as_int(GTK_SPIN_BUTTON(e->minute_spin));
    const int raw_s = (e->state.include_seconds() && e->second_spin != nullptr)
                          ? gtk_spin_button_get_value_as_int(GTK_SPIN_BUTTON(e->second_spin))
                          : 0;
    uint8_t hour24 = 0u;
    if (e->state.use_24h) {
      hour24 = static_cast<uint8_t>(std::clamp(raw_h, 0, 23));
    } else {
      const int h12 = std::clamp(raw_h, 1, 12);
      const bool is_pm = e->meridiem_btn != nullptr &&
                         gtk_toggle_button_get_active(GTK_TOGGLE_BUTTON(e->meridiem_btn)) != FALSE;
      hour24 = static_cast<uint8_t>((h12 % 12) + (is_pm ? 12 : 0));
    }
    const auto packed = nv::time_picker::pack_time(hour24, static_cast<uint8_t>(std::clamp(raw_m, 0, 59)),
                                                   static_cast<uint8_t>(std::clamp(raw_s, 0, 59)));
    if (!packed) {
      reconcile_time_state(*e);
      return;
    }
    // `GtkAdjustment::value-changed` carries `G_SIGNAL_NO_RECURSE`: snapping a spin button back
    // inside `reconcile_time_state` triggers an `EMISSION_RESTART` after `syncing` resets. Short-
    // circuit when the widget already matches the last reconciled value so snapback stays O(1).
    if (*packed == e->last_reconciled_seconds) {
      return;
    }
    const auto [lo, hi] = e->state.normalized_bounds();
    const int32_t clamped = nv::time_picker::clamp_time(*packed, lo, hi);

    if (host != nullptr) {
      const std::array<uint32_t, 6> words{nv::time_picker::encode_time_payload(clamped), 0u, 0u, 0u, 0u, 0u};
      (void)host->dispatch_table_event(NV_TABLE_TIME_PICKER_KEY, id, NV_TIME_PICKER_EVENT_CHANGE, words);
    }
    if (comp_alive && comp_alive->load(std::memory_order_acquire) && owner != nullptr) {
      if (Entry* cur = owner->entries_.find(id); cur != nullptr) {
        reconcile_time_state(*cur);
      }
    }
  }

  static void on_spin_changed(GtkSpinButton*, gpointer data) { dispatch_current_time(static_cast<Entry*>(data)); }

  static void on_meridiem_toggled(GtkToggleButton* btn, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || e->syncing || btn == nullptr) return;
    const bool is_pm = gtk_toggle_button_get_active(btn) != FALSE;
    gtk_button_set_label(GTK_BUTTON(btn), is_pm ? "PM" : "AM");
    dispatch_current_time(e);
  }

  uint32_t instance_id_ = 0u;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  nv::gtk_util::ScopedCssStore css_;
  nv::gtk_util::NativeWidgetMap<Entry> entries_;
};

}  // namespace

std::unique_ptr<GtkNativeViewComponent> make_time_picker_component() {
  return std::make_unique<GtkTimePickerComponent>();
}

}  // namespace nv::time_picker_gtk
