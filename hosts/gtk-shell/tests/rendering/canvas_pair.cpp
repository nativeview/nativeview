// GTK host: cairo flat draw-list rendering (pixels, clips, corrupt payloads), `nv.canvas` nodes
// (`GtkDrawingArea`, resource bytes, generation-driven redraws, table detach), native scroll views
// (content extents, user scroll -> event + runtime offset, programmatic scroll, overflow views),
// and paired thin-client lifecycle.
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/canvas/canvas.hpp>
#include <nv/canvas/draw_list_encoder.hpp>
#include <nv/canvas/testing/parity_96x96.hpp>

#include <vector>

namespace {

using namespace nv::gtk;
using namespace nv::gtk::test;
using namespace nv::canvas;
namespace h = nv::host;

#if NV_MOD_CANVAS
uint32_t pixel(cairo_surface_t* s, int x, int y) {
  cairo_surface_flush(s);
  const unsigned char* data = cairo_image_surface_get_data(s);
  const int stride = cairo_image_surface_get_stride(s);
  return *reinterpret_cast<const uint32_t*>(data + y * stride + x * 4);  // premultiplied ARGB32
}
#endif

std::vector<uint8_t> solid_canvas(DrawColorRgba bg) {
  DrawListEncoder e;
  e.clear(bg).fill_rect(0.0f, 0.0f, 120.0f, 40.0f, bg);
  return e.finish();
}

void test_canvas_zero_plugin_noop() {
  constexpr uint32_t kCanvas = 2u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kCanvas);
  w.set(kCanvas, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(120.0f));
  w.set(kCanvas, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(40.0f));
  w.define_resource(5u, kDrawListKind, solid_canvas(DrawColorRgba::rgb(255, 0, 0)));
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_DRAW_LIST, 5u);
  const uint32_t kids[] = {kCanvas};
  w.set_children(1u, kids);

  NvGtkHost host;  // zero plugins registered
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkWidget* widget = host.widget_for_node_id(kCanvas);
  NV_CHECK(widget != nullptr && gtk_internal::is_paint_fixed(widget) && !GTK_IS_FIXED(widget) && !GTK_IS_DRAWING_AREA(widget));
  NV_CHECK(host.component_redraw_count_for_node_id(kCanvas) == 0u);
  cairo_surface_t* s = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 120, 40);
  cairo_t* cr = cairo_create(s);
  NV_CHECK(!host.paint_node_to_cairo(kCanvas, cr, 120.0, 40.0));
  cairo_destroy(cr);
  cairo_surface_destroy(s);
}

#if NV_MOD_CANVAS
void test_cairo_renderer() {
  const DrawPoint line[] = {{0.0f, 18.0f}, {39.0f, 18.0f}};
  DrawListEncoder e;
  e.clear(DrawColorRgba::rgb(255, 255, 255))
      .fill_rect(0.0f, 0.0f, 10.0f, 10.0f, DrawColorRgba::rgb(255, 0, 0))
      .clip_rect(20.0f, 0.0f, 10.0f, 10.0f)
      .fill_rect(15.0f, 0.0f, 20.0f, 10.0f, DrawColorRgba::rgb(0, 0, 255))
      .restore_clip()
      .fill_circle(35.0f, 5.0f, 3.0f, DrawColorRgba::rgb(0, 255, 0))
      .stroke_polyline(line, 2.0f, DrawColorRgba::rgb(0, 0, 0));
  const std::vector<uint8_t> bytes = e.finish();
  cairo_surface_t* s = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 40, 20);
  cairo_t* cr = cairo_create(s);
  const DrawListDecodeResult res = nv::canvas_gtk::render_draw_list_to_cairo(cr, 40.0, 20.0, bytes);
  NV_CHECK(res.ok() && res.ops_decoded == 7u);
  NV_CHECK(pixel(s, 5, 5) == 0xFFFF0000u);    // red rect
  NV_CHECK(pixel(s, 17, 5) == 0xFFFFFFFFu);   // blue clipped away
  NV_CHECK(pixel(s, 25, 5) == 0xFF0000FFu);   // blue inside the clip
  NV_CHECK(pixel(s, 35, 5) == 0xFF00FF00u);   // circle centre
  NV_CHECK(pixel(s, 20, 18) == 0xFF000000u);  // polyline

  // Corrupt payloads (truncated word stream & unaligned bytes): rejected before painting, cairo state stays balanced.
  std::vector<uint8_t> bad = bytes;
  bad.resize(bad.size() - 4u);
  std::vector<uint8_t> unaligned = bytes;
  unaligned.pop_back();
  cairo_save(cr);
  NV_CHECK(nv::canvas_gtk::render_draw_list_to_cairo(cr, 40.0, 20.0, bad).error == DrawListError::Truncated);
  NV_CHECK(nv::canvas_gtk::render_draw_list_to_cairo(cr, 40.0, 20.0, unaligned).error == DrawListError::Unaligned);
  cairo_restore(cr);
  NV_CHECK(cairo_status(cr) == CAIRO_STATUS_SUCCESS);
  // An unbalanced clip stack is unwound: drawing afterwards is unclipped.
  DrawListEncoder unbalanced;
  unbalanced.clip_rect(0.0f, 0.0f, 1.0f, 1.0f);
  NV_CHECK(nv::canvas_gtk::render_draw_list_to_cairo(cr, 40.0, 20.0, unbalanced.finish()).ok());
  cairo_set_source_rgb(cr, 0.0, 1.0, 0.0);
  cairo_paint(cr);
  NV_CHECK(pixel(s, 30, 15) == 0xFF00FF00u);
  NV_CHECK(nv::canvas_gtk::render_draw_list_to_cairo(cr, 0.0, 20.0, bytes).ok());  // zero-size: no-op

  // 66 nested clips + 2 restores: overflow absorbs clips #65/#66 so clip #64 stays active.
  DrawListEncoder deep;
  deep.clear(DrawColorRgba::rgb(0, 0, 0));
  for (uint32_t i = 0u; i < kMaxClipDepth - 1u; ++i) deep.clip_rect(0.0f, 0.0f, 40.0f, 20.0f);
  deep.clip_rect(0.0f, 0.0f, 10.0f, 10.0f)
      .clip_rect(0.0f, 0.0f, 2.0f, 2.0f)
      .clip_rect(0.0f, 0.0f, 1.0f, 1.0f)
      .restore_clip()
      .restore_clip()
      .fill_rect(0.0f, 0.0f, 40.0f, 20.0f, DrawColorRgba::rgb(255, 0, 0))
      .restore_clip()
      .fill_rect(20.0f, 5.0f, 10.0f, 10.0f, DrawColorRgba::rgb(0, 0, 255));
  NV_CHECK(nv::canvas_gtk::render_draw_list_to_cairo(cr, 40.0, 20.0, deep.finish()).ok());
  NV_CHECK(pixel(s, 5, 5) == 0xFFFF0000u);
  NV_CHECK(pixel(s, 35, 5) == 0xFF000000u);
  NV_CHECK(pixel(s, 25, 10) == 0xFF0000FFu);

  cairo_destroy(cr);
  cairo_surface_destroy(s);
}

uint32_t sample_canvas_node(const NvGtkHost& host, uint32_t node_id, bool* out_drawn = nullptr) {
  cairo_surface_t* s = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 120, 40);
  cairo_t* cr = cairo_create(s);
  const bool drawn = host.paint_node_to_cairo(node_id, cr, 120.0, 40.0);
  if (out_drawn != nullptr) *out_drawn = drawn;
  const uint32_t p = pixel(s, 10, 10);
  cairo_destroy(cr);
  cairo_surface_destroy(s);
  return p;
}

void test_canvas_nodes() {
  constexpr uint32_t kCanvas = 2u;
  constexpr uint32_t kPlain = 3u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kCanvas);
  w.create(kPlain);
  w.set(kCanvas, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(120.0f));
  w.set(kCanvas, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(40.0f));
  w.define_resource(5u, kDrawListKind, solid_canvas(DrawColorRgba::rgb(255, 0, 0)));
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_DRAW_LIST, 5u);
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_GENERATION, 1u);
  const uint32_t kids[] = {kCanvas, kPlain};
  w.set_children(1u, kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(app.renders == 1u);  // module resource kinds (`nv.res.draw_list`) reach the replica
  GtkWidget* area = host.widget_for_node_id(kCanvas);
  NV_CHECK(area != nullptr && gtk_internal::is_paint_fixed(area) && !GTK_IS_FIXED(area) && !GTK_IS_DRAWING_AREA(area));
  NV_CHECK(request_width(area) == 120 && request_height(area) == 40);
  bool drawn = false;
  NV_CHECK(sample_canvas_node(host, kCanvas, &drawn) == 0xFFFF0000u && drawn);
  NV_CHECK(host.component_redraw_count_for_node_id(kCanvas) == 1u);
  // Plain node has zero active paint and zero redraws.
  NV_CHECK(!sample_canvas_node(host, kPlain, &drawn) || !drawn);
  NV_CHECK(!drawn && host.component_redraw_count_for_node_id(kPlain) == 0u);

  // New frame with an unrelated change: no redraw.
  w.set(kCanvas, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(1, 1, 1));
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kCanvas) == 1u);
  // New draw list + generation: one redraw with the new bytes.
  w.define_resource(6u, kDrawListKind, solid_canvas(DrawColorRgba::rgb(0, 255, 0)));
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_DRAW_LIST, 6u);
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_GENERATION, 2u);
  w.release_resource(5u);
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kCanvas) == 2u);
  NV_CHECK(sample_canvas_node(host, kCanvas, &drawn) == 0xFF00FF00u && drawn);
  NV_CHECK(host.widget_for_node_id(kCanvas) == area);
  // The same draw list id republished with new bytes (node row untouched): `dirty_resources`
  // re-applies the canvas, which redraws with the new bytes.
  w.define_resource(6u, kDrawListKind, solid_canvas(DrawColorRgba::rgb(0, 0, 255)));
  flush(host);
  NV_CHECK(host.component_redraw_count_for_node_id(kCanvas) == 3u);
  NV_CHECK(sample_canvas_node(host, kCanvas, &drawn) == 0xFF0000FFu && drawn);
  // Detaching the canvas row keeps the GtkFixed widget and clears active paint.
  w.detach(kCanvas, NV_TABLE_CANVAS_DESC);
  flush(host);
  NV_CHECK(host.widget_for_node_id(kCanvas) == area && gtk_internal::is_paint_fixed(area));
  (void)sample_canvas_node(host, kCanvas, &drawn);
  NV_CHECK(!drawn);
}

void test_canonical_96x96_parity() {
  using namespace nv::canvas::testing;
  const std::vector<uint8_t> dl = build_canonical_parity_96x96();
  NV_CHECK(dl.size() == kParityByteLen);

  auto sample_cairo = [](cairo_surface_t* surf, int x, int y) -> std::array<uint8_t, 4> {
    const uint32_t argb = pixel(surf, x, y);
    const uint8_t a = static_cast<uint8_t>((argb >> 24u) & 0xFFu);
    const uint8_t r = static_cast<uint8_t>((argb >> 16u) & 0xFFu);
    const uint8_t g = static_cast<uint8_t>((argb >> 8u) & 0xFFu);
    const uint8_t b = static_cast<uint8_t>(argb & 0xFFu);
    return unpremul_rgba(r, g, b, a);
  };

  // 1. Direct Cairo rasterization.
  cairo_surface_t* direct = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, kParityWidth, kParityHeight);
  cairo_t* dcr = cairo_create(direct);
  const DrawListDecodeResult res = nv::canvas_gtk::render_draw_list_to_cairo(
      dcr, static_cast<double>(kParityWidth), static_cast<double>(kParityHeight), dl);
  NV_CHECK(res.ok() && res.ops_decoded == kParityOpCount);
  std::string err;
  NV_CHECK(verify_canonical_parity_96x96([&](int x, int y) { return sample_cairo(direct, x, y); }, &err));
  cairo_destroy(dcr);
  cairo_surface_destroy(direct);

  // 2. Live `NvGtkHost` (`GtkCanvasPaintComponent`) scene-to-Cairo parity.
  constexpr uint32_t kCanvas = 2u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kCanvas);
  w.set(kCanvas, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(static_cast<float>(kParityWidth)));
  w.set(kCanvas, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(static_cast<float>(kParityHeight)));
  w.define_resource(9u, kDrawListKind, dl);
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_DRAW_LIST, 9u);
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_GENERATION, 1u);
  const uint32_t kids[] = {kCanvas};
  w.set_children(1u, kids);

  NvGtkHost host(GtkHostConfig{.width = static_cast<float>(kParityWidth), .height = static_cast<float>(kParityHeight)});
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  cairo_surface_t* live = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, kParityWidth, kParityHeight);
  cairo_t* lcr = cairo_create(live);
  NV_CHECK(host.paint_node_to_cairo(kCanvas, lcr, static_cast<double>(kParityWidth), static_cast<double>(kParityHeight)));
  NV_CHECK(verify_canonical_parity_96x96([&](int x, int y) { return sample_cairo(live, x, y); }, &err));
  cairo_destroy(lcr);
  cairo_surface_destroy(live);
}
#endif

void test_scroll_views() {
  constexpr uint32_t kScroll = 2u, kTall = 3u, kOverflow = 4u, kWide = 5u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kScroll);
  w.attach(kScroll, NV_TABLE_SCROLL_DESC);
  w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(100.0f));
  w.set_f32(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_SHRINK, 0.0f);
  w.set_events(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_EVENTS_WORD, NV_SCROLL_EVENT_SET_SCROLL);
  w.create(kTall);
  w.set(kTall, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(300.0f));
  w.set_f32(kTall, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_SHRINK, 0.0f);
  const uint32_t tall[] = {kTall};
  w.set_children(kScroll, tall);
  w.create(kOverflow);  // a plain view with overflow: scroll is a scroll view too
  w.set(kOverflow, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_SCROLL);
  w.set(kOverflow, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(40.0f));
  w.create(kWide);
  w.set(kWide, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(900.0f));
  w.set(kWide, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(10.0f));
  const uint32_t wide[] = {kWide};
  w.set_children(kOverflow, wide);
  const uint32_t kids[] = {kScroll, kOverflow};
  w.set_children(1u, kids);

  NvGtkHost host(GtkHostConfig{.width = 320.0f, .height = 240.0f});
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkWidget* window = present(host, 320, 240);
  GtkWidget* scroll = host.widget_for_node_id(kScroll);
  NV_CHECK(GTK_IS_SCROLLED_WINDOW(scroll) && GTK_IS_SCROLLED_WINDOW(host.widget_for_node_id(kOverflow)));
  GtkWidget* content = scroll_content(scroll);
  NV_CHECK(content != nullptr && GTK_IS_FIXED(content));
  NV_CHECK(gtk_widget_get_parent(host.widget_for_node_id(kTall)) == content);
  NV_CHECK(request_height(content) == 300);  // content extent = tallest child
  GtkPolicyType hp, vp;
  gtk_scrolled_window_get_policy(GTK_SCROLLED_WINDOW(scroll), &hp, &vp);
  NV_CHECK(hp == GTK_POLICY_NEVER && vp == GTK_POLICY_AUTOMATIC);
  gtk_scrolled_window_get_policy(GTK_SCROLLED_WINDOW(host.widget_for_node_id(kOverflow)), &hp, &vp);
  NV_CHECK(hp == GTK_POLICY_AUTOMATIC && vp == GTK_POLICY_NEVER);
  spin();

  // User scroll -> Scroll event with offset + content size, and the runtime offset follows.
  GtkAdjustment* vadj = gtk_scrolled_window_get_vadjustment(GTK_SCROLLED_WINDOW(scroll));
  NV_CHECK(gtk_adjustment_get_upper(vadj) >= 299.0);
  gtk_adjustment_set_value(vadj, 50.0);
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) >= 1u);
  const auto* ev = app.last(NV_SCROLL_EVENT_SCROLL);
  NV_CHECK(approx(h::event_payload_f32(ev->ev, 1u), 50.0, 0.5) &&
            approx(h::event_payload_f32(ev->ev, 3u), 300.0, 1.0));
  float rx = -1.0f, ry = -1.0f;
  NV_CHECK(host.session().runtime().scroll_by(kScroll, 0.0f, 0.0f, &rx, &ry) == NV_RUNTIME_OK);
  NV_CHECK(approx(ry, 50.0, 0.5) && approx(rx, 0.0, 0.01));

  // Programmatic scroll is sequence-gated, applied once, supports repeat-jump & 1->0->1 reset,
  // and is not echoed back as a user scroll.
  const size_t scrolls = app.count(NV_SCROLL_EVENT_SCROLL, kScroll);
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_Y, 120.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 1u);
  flush(host);
  NV_CHECK(approx(gtk_adjustment_get_value(vadj), 120.0, 0.5));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == scrolls);
  gtk_adjustment_set_value(vadj, 10.0);  // the user scrolls away; an unrelated frame keeps it
  w.set(kTall, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(9, 9, 9));
  flush(host);
  NV_CHECK(approx(gtk_adjustment_get_value(vadj), 10.0, 0.5));
  // Repeat jump to same value via new seq (`2`), then reset `0 -> 1` re-triggers jump again.
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 2u);
  flush(host);
  NV_CHECK(approx(gtk_adjustment_get_value(vadj), 120.0, 0.5));
  gtk_adjustment_set_value(vadj, 15.0);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 0u);
  flush(host);
  NV_CHECK(approx(gtk_adjustment_get_value(vadj), 15.0, 0.5));
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 1u);
  flush(host);
  NV_CHECK(approx(gtk_adjustment_get_value(vadj), 120.0, 0.5));

  // A growing child grows the scroll extent without touching the scroll node.
  w.set(kTall, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(500.0f));
  flush(host);
  NV_CHECK(request_height(content) == 500);

  // ScrollEvent::Prepare: unsubscribed returns false; subscribed dispatches without mutating offset.
  NV_CHECK(!host.dispatch_scroll_prepare(kScroll, 0.0f, 200.0f, 320.0f, 100.0f));
  w.set_events(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_EVENTS_WORD,
               NV_SCROLL_EVENT_SET_SCROLL | NV_SCROLL_EVENT_SET_PREPARE);
  flush(host);
  NV_CHECK(!host.dispatch_scroll_prepare(kScroll, NAN, 0.0f, 100.0f, 100.0f));
  NV_CHECK(!host.dispatch_scroll_prepare(kScroll, 0.0f, 0.0f, -1.0f, 100.0f));
  float before_px = 0.0f, before_py = 0.0f;
  NV_CHECK(host.session().runtime().scroll_by(kScroll, 0.0f, 0.0f, &before_px, &before_py) == NV_RUNTIME_OK);
  NV_CHECK(host.dispatch_scroll_prepare(kScroll, 0.0f, 220.0f, 320.0f, 100.0f));
  NV_CHECK(app.count(NV_SCROLL_EVENT_PREPARE, kScroll) == 1u);
  const auto* pev = app.last(NV_SCROLL_EVENT_PREPARE);
  NV_CHECK(approx(h::event_payload_f32(pev->ev, 1u), 220.0, 0.5) &&
            approx(h::event_payload_f32(pev->ev, 2u), 320.0, 0.5) &&
            approx(h::event_payload_f32(pev->ev, 3u), 100.0, 0.5));
  float after_px = 0.0f, after_py = 0.0f;
  NV_CHECK(host.session().runtime().scroll_by(kScroll, 0.0f, 0.0f, &after_px, &after_py) == NV_RUNTIME_OK);
  NV_CHECK(approx(after_py, before_py, 0.01));

  // Non-programmatic user scroll arriving during `syncing_` coalesces and drains synchronously.
  struct MidSyncScrollCtx {
    NvGtkHost* host;
    GtkAdjustment* vadj;
    bool fired = false;
  } mid_ctx{&host, vadj, false};
  GtkWidget* tall_w = host.widget_for_node_id(kTall);
  const gulong mid_sig = g_signal_connect(
      tall_w, "notify::opacity",
      G_CALLBACK(+[](GObject*, GParamSpec*, gpointer data) {
        auto* c = static_cast<MidSyncScrollCtx*>(data);
        if (c->fired || !c->host->is_syncing()) return;
        c->fired = true;
        gtk_adjustment_set_value(c->vadj, 75.0);
        gtk_adjustment_set_value(c->vadj, 95.0);
      }),
      &mid_ctx);
  const size_t scrolls_before_mid = app.count(NV_SCROLL_EVENT_SCROLL, kScroll);
  w.set_f32(kTall, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 0.75f);
  flush(host);
  g_signal_handler_disconnect(tall_w, mid_sig);
  NV_CHECK(mid_ctx.fired);
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == scrolls_before_mid + 1u);
  NV_CHECK(approx(h::event_payload_f32(app.last(NV_SCROLL_EVENT_SCROLL)->ev, 1u), 95.0, 0.5));
  NV_CHECK(host.session().runtime().scroll_by(kScroll, 0.0f, 0.0f, &after_px, &after_py) == NV_RUNTIME_OK);
  NV_CHECK(approx(after_py, 95.0, 0.5));

  // Disabled-subtree guard rejects dispatch_scroll_prepare for disabled target and disabled root.
  w.set_bool(kScroll, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(host);
  NV_CHECK(!host.dispatch_scroll_prepare(kScroll, 0.0f, 220.0f, 320.0f, 100.0f));
  w.set_bool(kScroll, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, false);
  w.set_bool(1u, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(host);
  NV_CHECK(!host.dispatch_scroll_prepare(kScroll, 0.0f, 220.0f, 320.0f, 100.0f));
  w.set_bool(1u, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, false);
  flush(host);

  // Programmatic requested_scroll_seq seek during sync erases stale mid-sync pending_scrolls_.
  mid_ctx.fired = false;
  const gulong seek_sig = g_signal_connect(
      tall_w, "notify::opacity",
      G_CALLBACK(+[](GObject*, GParamSpec*, gpointer data) {
        auto* c = static_cast<MidSyncScrollCtx*>(data);
        if (c->fired || !c->host->is_syncing()) return;
        c->fired = true;
        gtk_adjustment_set_value(c->vadj, 40.0);
      }),
      &mid_ctx);
  const size_t scrolls_before_seek = app.count(NV_SCROLL_EVENT_SCROLL, kScroll);
  w.set_f32(kTall, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 0.9f);
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_Y, 180.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 9u);
  flush(host);
  g_signal_handler_disconnect(tall_w, seek_sig);
  NV_CHECK(mid_ctx.fired);
  NV_CHECK(approx(gtk_adjustment_get_value(vadj), 180.0, 0.5));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == scrolls_before_seek);

  gtk_window_destroy(GTK_WINDOW(window));
  spin();
}

void test_paired_lifecycle() {
  NvGtkHost host;
  std::string error;
  NV_CHECK(!host.connect_paired("not a uri", "token", &error) && !error.empty());
  NV_CHECK(!host.is_paired() && !host.is_loaded());
  // A well-formed endpoint connects in the background; nothing listens, so it never pairs.
  error.clear();
  if (host.connect_paired("nv://127.0.0.1:9", "token", &error)) {
    NV_CHECK(!host.is_paired());
    host.disconnect_paired();
  }
  NV_CHECK(!host.is_paired());
  ScriptedApp app;
  app.w.create(1u);
  text_node(app.w, 2u, "local again");
  const uint32_t kids[] = {2u};
  app.w.set_children(1u, kids);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(label_text(host.widget_for_node_id(2u)) == "local again");
}

}  // namespace

void nv_test_gtk_canvas_scroll_and_pair() {
  test_canvas_zero_plugin_noop();
#if NV_MOD_CANVAS
  test_cairo_renderer();
  test_canvas_nodes();
  test_canonical_96x96_parity();
#endif
  test_scroll_views();
  test_paired_lifecycle();
}
