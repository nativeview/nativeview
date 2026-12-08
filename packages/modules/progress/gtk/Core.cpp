// `nv.progress` GTK4 `NativeViewComponent` plugin (`GtkProgressBar` + `GtkFixed` child-deferral container).
#include <nv/progress/gtk/component.hpp>

#include <nv/gtk_component_helpers.hpp>
#include <nv/progress/nv_progress_tables.generated.h>
#include <nv/progress/state.hpp>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <memory>
#include <string>

namespace nv::progress_gtk {

namespace {

using nv::gtk::GtkNativeSyncContext;
using nv::gtk::GtkNativeViewComponent;
using nv::gtk::GtkNodeSemantics;
using nv::gtk::NvGtkHost;
using nv::gtk_util::ascii_float;
using nv::gtk_util::css_rgba;
using nv::gtk_util::resolve_role;
using nv::progress::ProgressResolvedState;

std::atomic<uint32_t> g_next_instance_id{1u};

std::string build_progress_css_rule(const std::string& selector, const ProgressResolvedState& s,
                                    bool has_visual_children) {
  if (has_visual_children) {
    return "." + selector +
           " {\n"
           "  background-color: transparent;\n"
           "  background-image: none;\n"
           "  border: 0px none transparent;\n"
           "  padding: 0px;\n"
           "  min-width: 0px;\n"
           "  min-height: 0px;\n"
           "}\n";
  }
  std::string out;
  std::string trough;
  // Do NOT emit CSS `opacity:` here: `NvGtkHost::apply_chrome` already calls `gtk_widget_set_opacity`.
  if (s.visual_background.has_value()) {
    trough += "  background-color: " + css_rgba(*s.visual_background) + ";\n";
    trough += "  background-image: none;\n";
  }
  if (s.has_visual_border()) {
    trough += "  border: " + ascii_float(std::max(0.0f, *s.visual_border_width), "%.2f") + "px solid " +
              css_rgba(*s.visual_border_color) + ";\n";
  }
  if (s.visual_border_radius.has_value()) {
    trough += "  border-radius: " + ascii_float(std::max(0.0f, *s.visual_border_radius), "%.2f") + "px;\n";
  }
  if (!trough.empty()) {
    out += "progressbar." + selector + " trough {\n" + trough + "}\n";
  }
  if (s.entry.tint.has_value()) {
    std::string bar = "  background-color: " + css_rgba(*s.entry.tint) + ";\n  background-image: none;\n";
    if (s.visual_border_radius.has_value()) {
      bar += "  border-radius: " + ascii_float(std::max(0.0f, *s.visual_border_radius), "%.2f") + "px;\n";
    }
    out += "progressbar." + selector + " progress {\n" + bar + "}\n";
  }
  return out;
}

class GtkProgressComponent final : public GtkNativeViewComponent {
 public:
  struct Entry {
    NvGtkHost* host = nullptr;
    uint32_t id = 0u;
    GtkWidget* widget = nullptr;
    GtkAccessibleRole role = GTK_ACCESSIBLE_ROLE_PROGRESS_BAR;
    bool has_visual_children = false;
    bool synced = false;
    std::optional<float> last_frac;
    std::string css_class;
    ProgressResolvedState state;
  };

  struct TickCtx {
    std::weak_ptr<std::atomic<bool>> alive;
    GtkProgressComponent* self = nullptr;
  };

  GtkProgressComponent() : instance_id_(g_next_instance_id.fetch_add(1u, std::memory_order_relaxed)) {}

  ~GtkProgressComponent() override {
    alive_->store(false, std::memory_order_release);
    clear();
  }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_PROGRESS_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::progress::measure_progress_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                uint32_t index) const noexcept override {
    const uint16_t base = nv::progress::progress_subtag(scene, index);
    const GtkAccessibleRole role = resolve_role(scene, tables, index, GTK_ACCESSIBLE_ROLE_PROGRESS_BAR);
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
                      : GTK_WIDGET(g_object_new(GTK_TYPE_PROGRESS_BAR, "accessible-role", role, nullptr));
      if (!visual_kids) {
        gtk_progress_bar_set_show_text(GTK_PROGRESS_BAR(widget), FALSE);
      }

      auto entry = std::make_unique<Entry>();
      entry->host = ctx.host;
      entry->id = it.id;
      entry->widget = widget;
      entry->role = role;
      entry->has_visual_children = visual_kids;
      entry->css_class = "nv-prog-" + std::to_string(instance_id_) + "-node-" + std::to_string(it.id);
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
    for (const uint32_t id : detached_owners) entries_.teardown(id, css_, disconnect_entry);

    const int64_t now_s = host::current_epoch_seconds();
    ProgressResolvedState next;
    for (const auto& it : items) {
      Entry* ep = entries_.find(it.id);
      if (ep == nullptr || ep->widget == nullptr) continue;
      Entry& e = *ep;
      e.host = ctx.host;
      if (!nv::progress::resolve_progress_state(scene, tables, table, it.index, next)) continue;

      const bool changed = !e.synced || !(e.state == next);
      e.state = next;
      e.synced = true;

      const std::optional<float> frac = e.state.fraction_at(now_s);
      e.last_frac = frac;
      if (!e.has_visual_children && GTK_IS_PROGRESS_BAR(e.widget)) {
        GtkProgressBar* bar = GTK_PROGRESS_BAR(e.widget);
        if (frac.has_value()) {
          gtk_progress_bar_set_fraction(bar, static_cast<double>(*frac));
        } else {
          gtk_progress_bar_pulse(bar);
        }
      }

      if (changed) {
        css_.set_rule(it.id, build_progress_css_rule(e.css_class, e.state, e.has_visual_children));
      }

      if (ctx.host != nullptr) {
        e.role = resolve_role(scene, tables, it.index, GTK_ACCESSIBLE_ROLE_PROGRESS_BAR);
        push_semantics(e, frac);
      }
    }
    css_.flush();
    update_live_timer(now_s);
  }

  void unmount_batch(GtkNativeSyncContext&, std::span<host::UnmountItem<GtkWidget*>> items) override {
    entries_.unmount_all(items, css_, disconnect_entry);
    update_live_timer(host::current_epoch_seconds());
  }

  void clear() noexcept override {
    stop_live_timer();
    entries_.clear(css_, disconnect_entry);
  }

 private:
  static void push_semantics(const Entry& e, std::optional<float> frac) {
    if (e.host == nullptr) return;
    e.host->update_native_semantics(e.id, [&](GtkNodeSemantics& s) {
      s.role = e.role;
      if (frac.has_value()) {
        s.value_min = 0.0f;
        s.value_max = 1.0f;
        s.value_now = *frac;
        s.busy = false;
      } else {
        s.value_min = NAN;
        s.value_max = NAN;
        s.value_now = NAN;
        s.busy = true;
      }
    });
  }

  static void disconnect_entry(Entry& e) noexcept {
    if (e.widget != nullptr) {
      g_object_remove_weak_pointer(G_OBJECT(e.widget), reinterpret_cast<gpointer*>(&e.widget));
      e.widget = nullptr;
    }
  }

  [[nodiscard]] static bool entry_wants_tick(const Entry& e, int64_t now_s) noexcept {
    if (e.has_visual_children || e.widget == nullptr || !GTK_IS_PROGRESS_BAR(e.widget)) return false;
    if (gtk_widget_get_visible(e.widget) == FALSE) return false;
    if (e.host != nullptr && e.host->is_hibernated()) return false;
    return e.state.indeterminate() || e.state.is_timer_active_at(now_s);
  }

  [[nodiscard]] bool needs_live_timer(int64_t now_s) const noexcept {
    for (const auto& [_, e] : entries_) {
      if (e && entry_wants_tick(*e, now_s)) return true;
    }
    return false;
  }

  void stop_live_timer() noexcept {
    if (live_timer_id_ != 0u) {
      g_source_remove(live_timer_id_);
      live_timer_id_ = 0u;
    }
  }

  static void free_tick_ctx(gpointer data) { delete static_cast<TickCtx*>(data); }

  void update_live_timer(int64_t now_s) noexcept {
    const bool want = needs_live_timer(now_s);
    if (want && live_timer_id_ == 0u) {
      auto* ctx = new TickCtx{alive_, this};
      live_timer_id_ = g_timeout_add_full(G_PRIORITY_DEFAULT, 200u, &on_live_tick, ctx, &free_tick_ctx);
    } else if (!want) {
      stop_live_timer();
    }
  }

  static gboolean on_live_tick(gpointer data) {
    auto* ctx = static_cast<TickCtx*>(data);
    if (ctx == nullptr) return G_SOURCE_REMOVE;
    const auto alive = ctx->alive.lock();
    if (!alive || !alive->load(std::memory_order_acquire) || ctx->self == nullptr) return G_SOURCE_REMOVE;
    GtkProgressComponent* const self = ctx->self;
    const int64_t now_s = host::current_epoch_seconds();
    bool any = false;
    for (auto& [_, e] : self->entries_) {
      if (!e || e->has_visual_children || e->widget == nullptr || !GTK_IS_PROGRESS_BAR(e->widget)) continue;
      if (gtk_widget_get_visible(e->widget) == FALSE || (e->host != nullptr && e->host->is_hibernated())) continue;
      if (e->state.indeterminate()) {
        gtk_progress_bar_pulse(GTK_PROGRESS_BAR(e->widget));
        any = true;
      } else if (e->state.has_timer_interval()) {
        const std::optional<float> frac = e->state.fraction_at(now_s);
        if (frac.has_value() && (!e->last_frac.has_value() || *e->last_frac != *frac)) {
          gtk_progress_bar_set_fraction(GTK_PROGRESS_BAR(e->widget), static_cast<double>(*frac));
          e->last_frac = frac;
          push_semantics(*e, frac);
        }
        if (e->state.is_timer_active_at(now_s)) any = true;
      }
    }
    if (!any) {
      self->live_timer_id_ = 0u;
      return G_SOURCE_REMOVE;
    }
    return G_SOURCE_CONTINUE;
  }

  uint32_t instance_id_ = 0u;
  guint live_timer_id_ = 0u;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  nv::gtk_util::ScopedCssStore css_;
  nv::gtk_util::NativeWidgetMap<Entry> entries_;
};

}  // namespace

std::unique_ptr<GtkNativeViewComponent> make_progress_component() { return std::make_unique<GtkProgressComponent>(); }

}  // namespace nv::progress_gtk
