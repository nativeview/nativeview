// The GTK runner of the host conformance spec ([INV:host-conformance-single-source]): a
// `ScriptedApp` replays each case's `NV02` frames into a presented `NvGtkHost`; the probe reads
// widget geometry, `gtk_widget_pick`, the click-gesture path, GDK key handling, the widget's
// accessible semantics and a GSK render of the whole surface.
#include "helpers.hpp"
#include <nv/gtk/component.hpp>
#include <nv/gtk/internal.hpp>

#include <nv/host/testing/host_conformance.generated.hpp>

#include <gdk/gdkkeysyms.h>

namespace {

using namespace nv::gtk;
using namespace nv::gtk::test;
namespace conf = nv::host::conformance;

guint keyval_of(std::string_view key) {
  if (key.size() == 1u) return gdk_unicode_to_keyval(static_cast<guint32>(static_cast<unsigned char>(key[0])));
  if (key == "Enter") return GDK_KEY_Return;
  std::string name(key.starts_with("Arrow") ? key.substr(5) : key);
  return gdk_keyval_from_name(name.c_str());
}

/// Runs the main loop across a few frame-clock ticks, so a new frame's widgets are laid out
/// (allocated) and painted before the probe reads them.
void settle() {
  for (int i = 0; i < 40; ++i) {
    while (g_main_context_iteration(nullptr, FALSE)) {
    }
    g_usleep(2000);
  }
}

class GtkProbe final : public conf::Probe {
 public:
  explicit GtkProbe(const conf::Case& c) : width_(c.width), height_(c.height) {}
  ~GtkProbe() override {
    if (window_ != nullptr) gtk_window_destroy(GTK_WINDOW(window_));
    spin();
  }

  void deliver(std::span<const uint8_t> frame) override {
    app_.serve(frame);
    if (window_ == nullptr) {
      NV_CHECK(host_.attach_interface(&ScriptedApp::get_interface));
      window_ = present(host_, static_cast<int>(width_), static_cast<int>(height_));
      host_.set_surface_size(width_, height_, 1.0f);
    } else {
      flush(host_);
    }
    settle();
  }

  std::optional<conf::Rect> frame(uint32_t node) override {
    GtkWidget* w = host_.widget_for_node_id(node);
    if (w == nullptr || !gtk_widget_is_visible(w)) return std::nullopt;
    graphene_rect_t bounds{};
    if (!gtk_widget_compute_bounds(w, host_.host_widget(), &bounds)) return std::nullopt;
    return conf::Rect{bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height};
  }

  uint32_t hit(float x, float y) override {
    const GtkNodeView* v = gtk_internal::view_at_or_above(gtk_widget_pick(host_.host_widget(), x, y, GTK_PICK_DEFAULT));
    return v != nullptr ? v->id : 0u;
  }

  // The native path: the host's capture gesture (top layer), then the nearest click gesture
  // above the picked widget, releasing at the widget-local point.
  void click(float x, float y) override {
    (void)host_.press_top_layer(x, y);
    GtkWidget* picked = gtk_widget_pick(host_.host_widget(), x, y, GTK_PICK_DEFAULT);
    for (GtkNodeView* v = gtk_internal::view_at_or_above(picked); v != nullptr;
         v = gtk_internal::view_at_or_above(gtk_widget_get_parent(v->widget))) {
      if (v->click == nullptr) continue;
      graphene_point_t in = GRAPHENE_POINT_INIT(x, y), local{};
      (void)gtk_widget_compute_point(host_.host_widget(), v->widget, &in, &local);
      (void)host_.simulate_press(v->id, local.x, local.y);
      break;
    }
    settle();
  }

  void key(uint32_t node, std::string_view key) override {
    NV_CHECK(host_.set_focused_node(node));
    const guint kv = keyval_of(key);
    (void)host_.handle_gdk_key(true, kv, 0u, GdkModifierType{});
    (void)host_.handle_gdk_key(false, kv, 0u, GdkModifierType{});
    spin();
  }

  std::vector<conf::Event> take_events() override { return app_.take_interaction_events<conf::Event>(); }

  std::optional<conf::A11y> a11y(uint32_t node) override {
    const auto sem = host_.accessibility_info_for_node_id(node);
    if (!sem || sem->hidden) return std::nullopt;
    const std::optional<float> value_now = std::isfinite(sem->value_now) ? std::optional<float>(sem->value_now) : std::nullopt;
    for (uint32_t role = 0u; role < 256u; ++role) {
      if (aria_role_to_gtk(static_cast<uint8_t>(role)) == sem->role && sem->role != GTK_ACCESSIBLE_ROLE_GENERIC) {
        return conf::A11y{static_cast<uint8_t>(role), sem->label, sem->checked, value_now};
      }
    }
    return conf::A11y{0xFFu, sem->label, sem->checked, value_now};
  }

  std::optional<uint32_t> pixel(float x, float y) override {
    const int w = static_cast<int>(width_), h = static_cast<int>(height_);
    GdkPaintable* paintable = gtk_widget_paintable_new(host_.host_widget());
    GtkSnapshot* snap = gtk_snapshot_new();
    gdk_paintable_snapshot(paintable, snap, w, h);
    GskRenderNode* node = gtk_snapshot_free_to_node(snap);
    g_object_unref(paintable);
    if (node == nullptr) return std::nullopt;
    cairo_surface_t* s = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, w, h);
    cairo_t* cr = cairo_create(s);
    gsk_render_node_draw(node, cr);
    cairo_destroy(cr);
    cairo_surface_flush(s);
    gsk_render_node_unref(node);
    const auto* row = cairo_image_surface_get_data(s) + int(y) * cairo_image_surface_get_stride(s);
    const uint32_t argb = *reinterpret_cast<const uint32_t*>(row + int(x) * 4);
    cairo_surface_destroy(s);
    const uint32_t a = argb >> 24u;
    const auto un = [a](uint32_t c) { return a == 0u ? 0u : c * 255u / a; };
    return un((argb >> 16u) & 0xFFu) << 24u | un((argb >> 8u) & 0xFFu) << 16u | un(argb & 0xFFu) << 8u | a;
  }

  void focus(uint32_t node) override {
    const bool ok = host_.set_focused_node(node);
    if (node != 0u) NV_CHECK(ok);
    settle();
  }

  uint32_t focused() override { return host_.focused_node_id(); }

  std::vector<uint32_t> take_close_events() override { return app_.take_close_events(); }

  void scroll(uint32_t node, float dx, float dy) override {
    GtkWidget* w = host_.widget_for_node_id(node);
    if (w == nullptr || !GTK_IS_SCROLLED_WINDOW(w)) return;
    if (GtkAdjustment* hadj = gtk_scrolled_window_get_hadjustment(GTK_SCROLLED_WINDOW(w))) {
      gtk_adjustment_set_value(hadj, gtk_adjustment_get_value(hadj) + dx);
    }
    if (GtkAdjustment* vadj = gtk_scrolled_window_get_vadjustment(GTK_SCROLLED_WINDOW(w))) {
      gtk_adjustment_set_value(vadj, gtk_adjustment_get_value(vadj) + dy);
    }
    settle();
  }

  std::optional<std::pair<float, float>> scroll_offset(uint32_t node) override {
    GtkWidget* w = host_.widget_for_node_id(node);
    if (w == nullptr || !GTK_IS_SCROLLED_WINDOW(w)) return std::nullopt;
    GtkAdjustment* hadj = gtk_scrolled_window_get_hadjustment(GTK_SCROLLED_WINDOW(w));
    GtkAdjustment* vadj = gtk_scrolled_window_get_vadjustment(GTK_SCROLLED_WINDOW(w));
    return std::pair<float, float>{hadj ? float(gtk_adjustment_get_value(hadj)) : 0.0f,
                                   vadj ? float(gtk_adjustment_get_value(vadj)) : 0.0f};
  }

 private:
  float width_, height_;
  ScriptedApp app_;  // outlives the host's runtime surface
  NvGtkHost host_;
  GtkWidget* window_ = nullptr;
};

}  // namespace

void nv_test_gtk_conformance() {
  const conf::Report report = nv::host::conformance::run("gtk", [](const conf::Case& c) { return std::make_unique<GtkProbe>(c); });
  NV_CHECK(report.print("gtk"));
}
