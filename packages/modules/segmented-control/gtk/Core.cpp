// `nv.segmented_control` GTK4 `NativeViewComponent` plugin (`.linked` horizontal `GtkBox` of
// `GtkToggleButton`s + `GtkFixed` child-deferral container).
#include <nv/segmented_control/gtk/component.hpp>

#include <nv/gtk_component_helpers.hpp>
#include <nv/segmented_control/nv_segmented_control_tables.generated.h>
#include <nv/segmented_control/state.hpp>

#include <array>
#include <atomic>
#include <memory>
#include <string>
#include <string_view>
#include <vector>

namespace nv::segmented_control_gtk {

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
using nv::segmented_control::SegmentedControlResolvedState;

std::atomic<uint32_t> g_next_instance_id{1u};

std::string build_segmented_css_rule(const std::string& selector, const SegmentedControlResolvedState& s,
                                     bool has_visual_children) {
  if (has_visual_children) return deferred_container_css(selector);

  std::string out;
  // Do NOT emit CSS `opacity:` here: `NvGtkHost::apply_chrome` already calls `gtk_widget_set_opacity`.
  const std::string box_props =
      visual_box_css_props(s.style.visual_background, s.style.has_visual_border(), s.style.visual_border_width,
                           s.style.visual_border_color, s.style.visual_border_radius);
  if (!box_props.empty()) {
    out += "box." + selector + " {\n" + box_props + "}\n";
  }
  const std::string typo_props =
      typography_css_props(s.style.text_color, s.style.font_size, s.style.font_weight, s.style.font_family);
  if (!typo_props.empty()) {
    out += "box." + selector + " > togglebutton {\n" + typo_props + "}\n";
  }
  if (s.tint.has_value()) {
    const std::string bg = css_rgba(*s.tint);
    const std::string fg = css_rgba(nv::segmented_control::contrasting_text_on(*s.tint));
    out += "box." + selector + " > togglebutton:checked {\n  background-color: " + bg +
           ";\n  background-image: none;\n  color: " + fg + ";\n}\n";
  }
  return out;
}

/// The `.linked` homogeneous horizontal `GtkBox` holding a segmented control's buttons.
GtkWidget* make_segment_box(GtkAccessibleRole role) {
  GtkWidget* box = GTK_WIDGET(g_object_new(GTK_TYPE_BOX, "orientation", GTK_ORIENTATION_HORIZONTAL, "spacing", 0,
                                           "homogeneous", TRUE, "accessible-role", role, nullptr));
  gtk_widget_add_css_class(box, "linked");
  return box;
}

/// One segment's `GtkToggleButton` showing `label`.
GtkWidget* make_segment_button(const char* label) {
  GtkWidget* btn = GTK_WIDGET(
      g_object_new(GTK_TYPE_TOGGLE_BUTTON, "label", label, "accessible-role", GTK_ACCESSIBLE_ROLE_RADIO, nullptr));
  gtk_widget_set_hexpand(btn, TRUE);
  gtk_widget_set_vexpand(btn, TRUE);
  return btn;
}

class GtkSegmentedControlComponent final : public GtkNativeViewComponent {
 public:
  struct Entry;

  struct SegmentSlot {
    Entry* entry = nullptr;
    size_t index = 0u;
    GtkWidget* button = nullptr;
    gulong active_handler = 0u;
    bool in_active_changed = false;
    bool restart_pending = false;
  };

  struct Entry {
    GtkSegmentedControlComponent* owner = nullptr;
    std::shared_ptr<std::atomic<bool>> alive;
    NvGtkHost* host = nullptr;
    uint32_t id = 0u;
    GtkWidget* widget = nullptr;
    std::vector<std::unique_ptr<SegmentSlot>> slots;
    bool has_visual_children = false;
    bool syncing = false;
    bool synced = false;
    std::string css_class;
    SegmentedControlResolvedState state;
  };

  GtkSegmentedControlComponent() : instance_id_(g_next_instance_id.fetch_add(1u, std::memory_order_relaxed)) {}

  ~GtkSegmentedControlComponent() override {
    alive_->store(false, std::memory_order_release);
    clear();
  }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SEGMENTED_CONTROL_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  /// Sizes the control to a real `.linked` box of `GtkToggleButton`s holding every segment label, so
  /// segments never truncate and the frame matches GTK's own button height. Off the GTK UI thread it
  /// falls back to the shared content measure at the last native height.
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::segmented_control::measure_native_segmented_control_leaf(
        input, native_h_, [&](float& w, float& h) { return probe_native_segments(input, w, h); }, out_w, out_h);
  }
  [[nodiscard]] bool owns_press(GtkWidget* const& widget) const noexcept override {
    const Entry* e = entries_.find_by_widget(widget);
    return e != nullptr && !e->has_visual_children && GTK_IS_BOX(widget);
  }
  [[nodiscard]] bool owns_native_pointer(uint32_t node_id, GtkWidget* const&) const noexcept override {
    return entries_.pointer_owner(node_id) != nullptr;
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                uint32_t index) const noexcept override {
    const uint16_t base = nv::segmented_control::segmented_control_subtag(scene, index);
    const GtkAccessibleRole role = resolve_role(scene, tables, index, GTK_ACCESSIBLE_ROLE_RADIO_GROUP);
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
      GtkWidget* widget = visual_kids ? GTK_WIDGET(g_object_new(GTK_TYPE_FIXED, "accessible-role", role, nullptr))
                                      : make_segment_box(role);

      auto entry = std::make_unique<Entry>();
      entry->owner = this;
      entry->alive = alive_;
      entry->host = ctx.host;
      entry->id = it.id;
      entry->widget = widget;
      entry->has_visual_children = visual_kids;
      entry->css_class = "nv-seg-" + std::to_string(instance_id_) + "-node-" + std::to_string(it.id);
      gtk_widget_add_css_class(widget, entry->css_class.c_str());

      g_object_add_weak_pointer(G_OBJECT(widget), reinterpret_cast<gpointer*>(&entry->widget));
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

    SegmentedControlResolvedState next;
    for (const auto& it : items) {
      Entry* ep = entries_.find(it.id);
      if (ep == nullptr || ep->widget == nullptr) continue;
      Entry& e = *ep;
      e.host = ctx.host;
      if (!nv::segmented_control::resolve_segmented_control_state(scene, tables, table, it.index,
                                                                  options_cache_.find(it.id), next)) {
        continue;
      }

      const bool changed = !e.synced || !(e.state == next);
      e.state = std::move(next);
      e.synced = true;

      reconcile_segments(e);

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
        css_.set_rule(it.id, build_segmented_css_rule(e.css_class, e.state, e.has_visual_children));
      }

      if (ctx.host != nullptr) {
        const GtkAccessibleRole role = resolve_role(scene, tables, it.index, GTK_ACCESSIBLE_ROLE_RADIO_GROUP);
        const bool explicit_label = has_explicit_a11y_label(scene, tables, it.index);
        const std::string val_text(e.state.selected_label());
        ctx.host->update_native_semantics(it.id, [&](GtkNodeSemantics& s) {
          s.role = role;
          if (!explicit_label) s.label = e.state.label;
          s.value_text = val_text;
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
    if (Entry* e = entries_.find_by_widget(widget); e != nullptr && !e->has_visual_children && !e->slots.empty()) {
      if (const auto sel = e->state.valid_selected_index(); sel.has_value() && *sel < e->slots.size()) {
        if (GtkWidget* btn = e->slots[*sel]->button; btn != nullptr && gtk_widget_get_sensitive(btn)) {
          (void)gtk_widget_grab_focus(btn);
          return true;
        }
      }
      for (const auto& slot : e->slots) {
        if (slot->button != nullptr && gtk_widget_get_sensitive(slot->button)) {
          (void)gtk_widget_grab_focus(slot->button);
          return true;
        }
      }
    }
    (void)gtk_widget_grab_focus(widget);
    return true;
  }

  void clear() noexcept override {
    options_cache_.clear();
    entries_.clear(css_, disconnect_entry);
  }

 private:
  /// Border-box size of the probe segment box holding one button per segment label. `false` off the
  /// GTK UI thread.
  bool probe_native_segments(const NvLeafMeasureInput& input, float& out_w, float& out_h) const {
    GtkWidget* box = probe_.get([] { return make_segment_box(GTK_ACCESSIBLE_ROLE_RADIO_GROUP); });
    if (box == nullptr) return false;
    probe_.apply_font(input);
    while (GtkWidget* child = gtk_widget_get_first_child(box)) gtk_box_remove(GTK_BOX(box), child);
    bool any = false;
    nv::segmented_control::for_each_segment_label(input, [&](std::string_view label) {
      any = true;
      gtk_box_append(GTK_BOX(box), make_segment_button(std::string(label).c_str()));
    });
    if (!any) gtk_box_append(GTK_BOX(box), make_segment_button(""));
    nv::gtk_util::natural_size(box, out_w, out_h);
    return true;
  }

  static void clear_slots(Entry& e) noexcept {
    for (auto& slot : e.slots) {
      if (!slot) continue;
      slot->entry = nullptr;
      if (slot->button != nullptr) {
        if (slot->active_handler != 0u) {
          g_signal_handler_disconnect(slot->button, slot->active_handler);
          slot->active_handler = 0u;
        }
        g_object_remove_weak_pointer(G_OBJECT(slot->button), reinterpret_cast<gpointer*>(&slot->button));
        if (e.widget != nullptr && GTK_IS_BOX(e.widget) && gtk_widget_get_parent(slot->button) == e.widget) {
          gtk_box_remove(GTK_BOX(e.widget), slot->button);
        }
        slot->button = nullptr;
      } else {
        slot->active_handler = 0u;
      }
    }
    e.slots.clear();
  }

  static void reconcile_segments(Entry& e) noexcept {
    if (e.has_visual_children || e.widget == nullptr || !GTK_IS_BOX(e.widget)) return;
    const size_t count = std::min(e.state.options.size(), nv::segmented_control::kMaxSegments);
    const bool rebuild = (e.slots.size() != count);

    e.syncing = true;
    if (rebuild) {
      clear_slots(e);
      e.slots.reserve(count);
      for (size_t i = 0u; i < count; ++i) {
        const auto& opt = e.state.options[i];
        GtkWidget* btn = make_segment_button(opt.label.c_str());
        auto slot = std::make_unique<SegmentSlot>();
        slot->entry = &e;
        slot->index = i;
        slot->button = btn;
        g_object_add_weak_pointer(G_OBJECT(btn), reinterpret_cast<gpointer*>(&slot->button));
        slot->active_handler =
            g_signal_connect(btn, "notify::active", host::to_gcallback(&on_segment_active_changed), slot.get());
        gtk_box_append(GTK_BOX(e.widget), btn);
        e.slots.push_back(std::move(slot));
      }
    }

    const auto sel = e.state.valid_selected_index();
    const bool parent_dis = e.state.effective_disabled();
    const GtkTextDirection want_dir = e.state.rtl ? GTK_TEXT_DIR_RTL : GTK_TEXT_DIR_LTR;
    for (size_t i = 0u; i < count; ++i) {
      SegmentSlot& slot = *e.slots[i];
      if (slot.button == nullptr || !GTK_IS_TOGGLE_BUTTON(slot.button)) continue;
      const auto& opt = e.state.options[i];
      const char* cur_lbl = gtk_button_get_label(GTK_BUTTON(slot.button));
      if ((cur_lbl == nullptr && !opt.label.empty()) || (cur_lbl != nullptr && opt.label != cur_lbl)) {
        gtk_button_set_label(GTK_BUTTON(slot.button), opt.label.c_str());
      }
      const gboolean seg_sens = (!parent_dis && !opt.disabled) ? TRUE : FALSE;
      if (gtk_widget_get_sensitive(slot.button) != seg_sens) {
        gtk_widget_set_sensitive(slot.button, seg_sens);
      }
      if (gtk_widget_get_direction(slot.button) != want_dir) {
        gtk_widget_set_direction(slot.button, want_dir);
      }
      const gboolean want_active = (sel.has_value() && *sel == i) ? TRUE : FALSE;
      if (gtk_toggle_button_get_active(GTK_TOGGLE_BUTTON(slot.button)) != want_active) {
        gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(slot.button), want_active);
        // `GObject::notify::active` is `G_SIGNAL_NO_RECURSE`: mutating active state on the button
        // currently emitting `notify::active` schedules `EMISSION_RESTART` after `e.syncing` clears.
        if (slot.in_active_changed) {
          slot.restart_pending = true;
        }
      }
    }
    e.syncing = false;
  }

  static void disconnect_entry(Entry& e) noexcept {
    e.owner = nullptr;
    clear_slots(e);
    nv::gtk_util::release_weak_ref(e.widget);
  }

  static void on_segment_active_changed(GObject* obj, GParamSpec*, gpointer data) {
    auto* slot = static_cast<SegmentSlot*>(data);
    if (slot == nullptr || slot->entry == nullptr || !GTK_IS_TOGGLE_BUTTON(obj)) return;
    Entry* e = slot->entry;
    if (e->syncing) return;
    if (slot->restart_pending) {
      slot->restart_pending = false;
      return;
    }

    const auto comp_alive = e->alive;
    GtkSegmentedControlComponent* const owner = e->owner;
    NvGtkHost* const host = e->host;
    const uint32_t id = e->id;
    const size_t seg_idx = slot->index;
    slot->in_active_changed = true;
    const auto finish = [&]() noexcept {
      if (comp_alive && comp_alive->load(std::memory_order_acquire) && owner != nullptr) {
        if (Entry* cur = owner->entries_.find(id); cur != nullptr && seg_idx < cur->slots.size()) {
          cur->slots[seg_idx]->in_active_changed = false;
        }
      }
    };

    const gboolean is_active = gtk_toggle_button_get_active(GTK_TOGGLE_BUTTON(obj));
    if (!is_active || e->state.effective_disabled() || seg_idx >= e->state.options.size() ||
        e->state.is_option_disabled(seg_idx) || e->state.valid_selected_index() == seg_idx) {
      reconcile_segments(*e);
      finish();
      return;
    }

    if (host != nullptr) {
      const std::array<uint32_t, 6> words{nv::segmented_control::encode_segment_index(seg_idx), 0u, 0u, 0u, 0u, 0u};
      (void)host->dispatch_table_event(NV_TABLE_SEGMENTED_CONTROL_KEY, id, NV_SEGMENTED_CONTROL_EVENT_CHANGE, words);
    }
    if (comp_alive && comp_alive->load(std::memory_order_acquire) && owner != nullptr) {
      if (Entry* cur = owner->entries_.find(id); cur != nullptr) {
        reconcile_segments(*cur);
      }
    }
    finish();
  }

  uint32_t instance_id_ = 0u;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  nv::segmented_control::SegmentedOptionsCache options_cache_;
  nv::gtk_util::ScopedCssStore css_;
  nv::gtk_util::NativeWidgetMap<Entry> entries_;
  mutable nv::gtk_util::ProbeWidget probe_;
  mutable host::LeafNativeHeight native_h_;
};

}  // namespace

std::unique_ptr<GtkNativeViewComponent> make_segmented_control_component() {
  return std::make_unique<GtkSegmentedControlComponent>();
}

}  // namespace nv::segmented_control_gtk
