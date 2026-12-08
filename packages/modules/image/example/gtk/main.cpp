// Standalone GTK4 showcase for `nativeview-image` (`nv::image_gtk`).
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <iostream>
#include <memory>
#include <numbers>
#include <string>
#include <vector>

#include <cairo.h>
#include <gio/gio.h>
#include <glib-object.h>
#include <gtk/gtk.h>
#include <pango/pangocairo.h>

#include <nv/gtk/host.hpp>
#include <nv/host/testing/scripted_app.hpp>
#include <nv/host/testing/showcase_cairo.hpp>
#include <nv/host/testing/showcase_pixels.hpp>
#include <nv/image/gtk/component.hpp>
#include <nv/media_fit/placement.hpp>
#include "../scenes.hpp"

namespace {

namespace sc = nv::image::showcase;
namespace test = nv::host::testing;

struct GObjectUnref {
  void operator()(gpointer ptr) const noexcept {
    if (ptr != nullptr) g_object_unref(ptr);
  }
};
using GdkTexturePtr = std::unique_ptr<GdkTexture, GObjectUnref>;

struct TextureResult {
  GdkTexture* borrowed = nullptr;  // owned by cache when `owned` is null
  GdkTexturePtr owned;             // non-null when tinted copy was created

  [[nodiscard]] GdkTexture* get() const noexcept { return owned ? owned.get() : borrowed; }
};

TextureResult resolve_preset_texture(nv::image_gtk::GtkTextureLruCache& cache,
                                     sc::ImagePreset preset, sc::TintPreset tint,
                                     bool via_data_uri = false) {
  const sc::PresetAsset& asset = sc::preset_asset(preset);
  const nv::image::ImageSource src =
      via_data_uri ? nv::image::ImageSource::from_url(asset.data_uri)
                   : nv::image::ImageSource::from_encoded(asset.png_bytes);
  GdkTexture* base = cache.get(src);
  if (base == nullptr) return {};
  if (const auto rgba = sc::tint_rgba(tint)) {
    GdkTexture* tinted = nv::image_gtk::tint_texture(base, *rgba);
    if (tinted == nullptr) return {};
    return TextureResult{nullptr, GdkTexturePtr(tinted)};
  }
  return TextureResult{base, nullptr};
}

void add_rounded_rect_path(cairo_t* cr, double x, double y, double w, double h, double r) {
  const double rad = std::min({r, w * 0.5, h * 0.5});
  constexpr double kHalfPi = std::numbers::pi * 0.5;
  cairo_new_sub_path(cr);
  cairo_arc(cr, x + w - rad, y + rad, rad, -kHalfPi, 0.0);
  cairo_arc(cr, x + w - rad, y + h - rad, rad, 0.0, kHalfPi);
  cairo_arc(cr, x + rad, y + h - rad, rad, kHalfPi, std::numbers::pi);
  cairo_arc(cr, x + rad, y + rad, rad, std::numbers::pi, 3.0 * kHalfPi);
  cairo_close_path(cr);
}

bool paint_texture_to_cairo(cairo_t* cr, double bx, double by, double bw, double bh,
                            GdkTexture* tex, uint8_t fit, uint8_t sampling, bool rounded) {
  if (cr == nullptr || tex == nullptr || bw <= 0.0 || bh <= 0.0) return false;
  const int tw = gdk_texture_get_width(tex);
  const int th = gdk_texture_get_height(tex);
  if (tw <= 0 || th <= 0) return false;

  const auto placed = nv::media_fit::compute_placement(
      static_cast<float>(bx), static_cast<float>(by), static_cast<float>(bw),
      static_cast<float>(bh), static_cast<uint32_t>(tw), static_cast<uint32_t>(th), fit);
  if (!placed || placed->src_w <= 0.0f || placed->src_h <= 0.0f || placed->dst_w <= 0.0f ||
      placed->dst_h <= 0.0f) {
    return false;
  }

  // Download `GdkTexture` (B8G8R8A8 premultiplied on little-endian) into a Cairo ARGB32 surface.
  const int stride = cairo_format_stride_for_width(CAIRO_FORMAT_ARGB32, tw);
  if (stride < tw * 4) return false;
  std::vector<uint8_t> pixels(static_cast<size_t>(stride) * static_cast<size_t>(th), 0u);
  gdk_texture_download(tex, pixels.data(), static_cast<gsize>(stride));

  test::CairoSurfacePtr img_surf(
      cairo_image_surface_create_for_data(pixels.data(), CAIRO_FORMAT_ARGB32, tw, th, stride),
      &cairo_surface_destroy);
  if (!img_surf || cairo_surface_status(img_surf.get()) != CAIRO_STATUS_SUCCESS) return false;

  cairo_save(cr);
  if (rounded) {
    add_rounded_rect_path(cr, bx, by, bw, bh, 18.0);
  } else {
    cairo_rectangle(cr, bx, by, bw, bh);
  }
  cairo_clip(cr);

  const double sx = static_cast<double>(placed->dst_w) / static_cast<double>(placed->src_w);
  const double sy = static_cast<double>(placed->dst_h) / static_cast<double>(placed->src_h);
  cairo_rectangle(cr, placed->dst_x, placed->dst_y, placed->dst_w, placed->dst_h);
  cairo_clip(cr);
  cairo_translate(cr, placed->dst_x - placed->src_x * sx, placed->dst_y - placed->src_y * sy);
  cairo_scale(cr, sx, sy);
  cairo_set_source_surface(cr, img_surf.get(), 0.0, 0.0);
  cairo_pattern_t* pat = cairo_get_source(cr);
  cairo_pattern_set_extend(pat, CAIRO_EXTEND_PAD);
  cairo_pattern_set_filter(
      pat, sampling == NV_IMAGE_SAMPLING_NEAREST ? CAIRO_FILTER_NEAREST : CAIRO_FILTER_BILINEAR);
  cairo_paint(cr);
  cairo_restore(cr);
  return cairo_status(cr) == CAIRO_STATUS_SUCCESS;
}

void draw_caption(cairo_t* cr, double x, double y, const std::string& text, double px,
                  PangoWeight weight, double r, double g, double b) noexcept {
  if (cr == nullptr || text.empty()) return;
  PangoLayout* layout = pango_cairo_create_layout(cr);
  PangoFontDescription* desc = pango_font_description_new();
  pango_font_description_set_family(desc, "sans-serif");
  pango_font_description_set_weight(desc, weight);
  pango_font_description_set_absolute_size(desc, px * PANGO_SCALE);
  pango_layout_set_font_description(layout, desc);
  pango_layout_set_text(layout, text.data(), static_cast<int>(text.size()));
  cairo_set_source_rgb(cr, r, g, b);
  cairo_move_to(cr, x, y);
  pango_cairo_show_layout(cr, layout);
  pango_font_description_free(desc);
  g_object_unref(layout);
}

struct GuiState {
  GuiState() = default;
  GuiState(const GuiState&) = delete;
  GuiState& operator=(const GuiState&) = delete;

  sc::ImageShowcaseParams params{};
  nv::image_gtk::GtkTextureLruCache cache{16u};
  GtkWidget* window = nullptr;
  GtkWidget* drawing_area = nullptr;
  GtkWidget* status_label = nullptr;
  bool active = false;

  void sync_status() {
    if (!active || status_label == nullptr) return;
    const std::string text = sc::format_status(params);
    gtk_label_set_text(GTK_LABEL(status_label), text.c_str());
  }

  void queue_redraw() {
    sync_status();
    if (active && drawing_area != nullptr) gtk_widget_queue_draw(drawing_area);
  }

  void teardown() noexcept {
    active = false;
    if (drawing_area != nullptr) {
      gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(drawing_area), nullptr, nullptr, nullptr);
    }
    window = nullptr;
    drawing_area = nullptr;
    status_label = nullptr;
  }
};

void on_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active || cr == nullptr || width <= 0 || height <= 0) return;

  const double w = static_cast<double>(width);
  const double h = static_cast<double>(height);
  const double pad = 8.0;
  const double pw = std::max(1.0, w - pad * 2.0);
  const double ph = std::max(1.0, h - pad * 2.0);

  cairo_set_source_rgb(cr, sc::kPanelBgRgb[0] / 255.0, sc::kPanelBgRgb[1] / 255.0,
                       sc::kPanelBgRgb[2] / 255.0);
  cairo_rectangle(cr, pad, pad, pw, ph);
  cairo_fill(cr);

  const TextureResult tex = resolve_preset_texture(st->cache, st->params.preset, st->params.tint);

  // Primary card.
  const double card_x = pad + 14.0;
  const double card_y = pad + 14.0;
  const double card_w = std::max(160.0, pw - 28.0);
  const double card_h = 218.0;
  cairo_set_source_rgb(cr, sc::kCardBgRgb[0] / 255.0, sc::kCardBgRgb[1] / 255.0,
                       sc::kCardBgRgb[2] / 255.0);
  cairo_rectangle(cr, card_x, card_y, card_w, card_h);
  cairo_fill(cr);

  const auto [sw, sh] = sc::stage_size(st->params.stage);
  const double box_w = std::min<double>(sw, std::max(32.0, card_w - 28.0));
  const double box_h = std::min<double>(sh, std::max(32.0, card_h - 24.0));
  const double box_x = card_x + (card_w - box_w) * 0.5;
  const double box_y = card_y + (card_h - box_h) * 0.5;

  cairo_set_source_rgb(cr, sc::kStageBgRgb[0] / 255.0, sc::kStageBgRgb[1] / 255.0,
                       sc::kStageBgRgb[2] / 255.0);
  if (st->params.rounded) {
    add_rounded_rect_path(cr, box_x, box_y, box_w, box_h, 18.0);
  } else {
    cairo_rectangle(cr, box_x, box_y, box_w, box_h);
  }
  cairo_fill(cr);

  (void)paint_texture_to_cairo(cr, box_x, box_y, box_w, box_h, tex.get(), st->params.fit,
                               st->params.sampling, st->params.rounded);

  cairo_set_source_rgb(cr, 56.0 / 255.0, 189.0 / 255.0, 248.0 / 255.0);
  cairo_set_line_width(cr, 1.25);
  if (st->params.rounded) {
    add_rounded_rect_path(cr, box_x, box_y, box_w, box_h, 18.0);
  } else {
    cairo_rectangle(cr, box_x, box_y, box_w, box_h);
  }
  cairo_stroke(cr);

  // 5-fit live comparison strip.
  const double strip_y = card_y + card_h + 14.0;
  const double gap = 10.0;
  const double item_w = std::max(64.0, (card_w - gap * 4.0) / 5.0);
  const double item_h = std::max(84.0, pad + ph - 14.0 - strip_y);

  for (size_t i = 0u; i < sc::kAllFits.size(); ++i) {
    const uint8_t item_fit = sc::kAllFits[i];
    const bool selected = item_fit == st->params.fit;
    const double ix = card_x + static_cast<double>(i) * (item_w + gap);

    cairo_set_source_rgb(cr, sc::kCardBgRgb[0] / 255.0, sc::kCardBgRgb[1] / 255.0,
                         sc::kCardBgRgb[2] / 255.0);
    cairo_rectangle(cr, ix, strip_y, item_w, item_h);
    cairo_fill(cr);

    cairo_set_source_rgb(cr, selected ? 56.0 / 255.0 : 51.0 / 255.0,
                         selected ? 189.0 / 255.0 : 65.0 / 255.0,
                         selected ? 248.0 / 255.0 : 85.0 / 255.0);
    cairo_set_line_width(cr, selected ? 1.5 : 1.0);
    cairo_rectangle(cr, ix, strip_y, item_w, item_h);
    cairo_stroke(cr);

    draw_caption(cr, ix + 8.0, strip_y + 6.0, sc::fit_label(item_fit), 11.0, PANGO_WEIGHT_SEMIBOLD,
                 selected ? 56.0 / 255.0 : 148.0 / 255.0, selected ? 189.0 / 255.0 : 163.0 / 255.0,
                 selected ? 248.0 / 255.0 : 184.0 / 255.0);

    const double tx = ix + 8.0;
    const double ty = strip_y + 26.0;
    const double tw = std::max(24.0, item_w - 16.0);
    const double th = std::max(24.0, item_h - 34.0);
    cairo_set_source_rgb(cr, sc::kStageBgRgb[0] / 255.0, sc::kStageBgRgb[1] / 255.0,
                         sc::kStageBgRgb[2] / 255.0);
    cairo_rectangle(cr, tx, ty, tw, th);
    cairo_fill(cr);
    (void)paint_texture_to_cairo(cr, tx, ty, tw, th, tex.get(), item_fit, st->params.sampling,
                                 false);
  }
}

int run_self_test_impl(int&, char**) {
  nv::image_gtk::GtkTextureLruCache cache(16u);

  auto rasterize = [&](const sc::ImageShowcaseParams& params, int w, int h) -> std::vector<uint8_t> {
    if (w <= 0 || h <= 0) return {};
    const TextureResult tex = resolve_preset_texture(cache, params.preset, params.tint);
    if (tex.get() == nullptr) return {};
    return test::render_cairo_offscreen(w, h, [&](cairo_t* cr) {
      cairo_set_source_rgb(cr, sc::kStageBgRgb[0] / 255.0, sc::kStageBgRgb[1] / 255.0,
                           sc::kStageBgRgb[2] / 255.0);
      cairo_paint(cr);
      (void)paint_texture_to_cairo(cr, 0.0, 0.0, static_cast<double>(w), static_cast<double>(h),
                                   tex.get(), params.fit, params.sampling, params.rounded);
    });
  };

  // 1-5. Shared pixel assertions across presets, 5 fits, sampling, alpha+tints, rounded clip.
  if (!sc::run_shared_pixel_self_test(rasterize)) return 1;

  // 6. GtkTextureLruCache hit/miss, data:image/png;base64 URI decoding, and memory pressure trim.
  {
    const sc::PresetAsset& asset = sc::preset_asset(sc::ImagePreset::LandscapeBands);
    const nv::image::ImageSource uri_src = nv::image::ImageSource::from_url(asset.data_uri);
    const uint64_t misses_before = cache.misses();
    GdkTexture* first = cache.get(uri_src);
    const uint64_t hits_before = cache.hits();
    GdkTexture* second = cache.get(uri_src);
    if (first == nullptr || second != first || gdk_texture_get_width(first) != 64 ||
        gdk_texture_get_height(first) != 32 || cache.misses() != misses_before + 1u ||
        cache.hits() != hits_before + 1u) {
      std::cerr << "FAIL: GtkTextureLruCache data URI decode/hit check failed\n";
      return 1;
    }
    cache.trim_memory(NV_MEMORY_PRESSURE_CRITICAL);
    if (cache.size() != 0u) {
      std::cerr << "FAIL: GtkTextureLruCache did not clear on NV_MEMORY_PRESSURE_CRITICAL\n";
      return 1;
    }
  }

  // 7. tint_texture null guard and GtkImageComponent plugin lifecycle.
  if (nv::image_gtk::tint_texture(nullptr, 0xFFFF0000u) != nullptr) {
    std::cerr << "FAIL: tint_texture(nullptr) must return nullptr\n";
    return 1;
  }
  {
    auto comp = nv::image_gtk::make_image_component();
    if (!comp || comp->table_key() != NV_TABLE_IMAGE_KEY) {
      std::cerr << "FAIL: make_image_component() table_key mismatch\n";
      return 1;
    }
    comp->on_memory_pressure(NV_MEMORY_PRESSURE_MODERATE);
    comp->prune_resources();
    comp->clear();
  }

  // 8. When a GTK display is available, verify `GtkPicture` widget instantiation + paintable bind
  //    and live `NvGtkHost` mounting/unmounting of `nv::image_gtk::make_image_component()`.
  if (gtk_init_check() != FALSE) {
    const TextureResult tex =
        resolve_preset_texture(cache, sc::ImagePreset::AlphaBadge, sc::TintPreset::Cyan, true);
    if (tex.get() == nullptr) {
      std::cerr << "FAIL: failed to resolve tinted GdkTexture for GtkPicture check\n";
      return 1;
    }
    GtkWidget* pic = gtk_picture_new_for_paintable(GDK_PAINTABLE(tex.get()));
    if (pic == nullptr || gtk_picture_get_paintable(GTK_PICTURE(pic)) != GDK_PAINTABLE(tex.get())) {
      std::cerr << "FAIL: GtkPicture failed to bind GdkTexture paintable\n";
      if (pic != nullptr) g_object_ref_sink(pic), g_object_unref(pic);
      return 1;
    }
    g_object_ref_sink(pic);
    g_object_unref(pic);

    constexpr uint32_t kRootId = 1u;
    constexpr uint32_t kImageNodeId = 2u;
    constexpr uint32_t kImageResId = 101u;
    const sc::PresetAsset& asset = sc::preset_asset(sc::ImagePreset::LandscapeBands);
    test::ScriptedApp scripted;
    scripted.w.create(kRootId);
    scripted.w.create(kImageNodeId);
    const uint32_t kids[] = {kImageNodeId};
    scripted.w.set_children(kRootId, kids);
    scripted.w.set(kImageNodeId, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH,
                   nv::host::length_points(128.0f));
    scripted.w.set(kImageNodeId, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT,
                   nv::host::length_points(64.0f));
    scripted.w.define_resource(kImageResId, nv::image::kImageSrcKind,
                               nv::image::encode_image_bytes(asset.png_bytes));
    scripted.w.set(kImageNodeId, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_SRC, kImageResId);
    scripted.w.set(kImageNodeId, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_FIT, NV_IMAGE_FIT_CONTAIN);
    scripted.w.set(kImageNodeId, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_SAMPLING,
                   NV_IMAGE_SAMPLING_LINEAR);
    (void)scripted.w.set_str(kImageNodeId, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_ALT,
                             "LandscapeBands");

    nv::gtk::NvGtkHost host(nv::gtk::GtkHostConfig{.width = 256.0f, .height = 128.0f});
    if (!host.register_component(nv::image_gtk::make_image_component())) {
      std::cerr << "FAIL: register_component(make_image_component) returned false\n";
      return 1;
    }
    if (!host.attach_interface(&test::ScriptedApp::get_interface)) {
      std::cerr << "FAIL: NvGtkHost::attach_interface failed: " << host.last_error() << "\n";
      return 1;
    }
    while (g_main_context_pending(nullptr)) g_main_context_iteration(nullptr, FALSE);

    GtkWidget* mounted = host.widget_for_node_id(kImageNodeId);
    if (mounted == nullptr || !GTK_IS_PICTURE(mounted) ||
        gtk_picture_get_paintable(GTK_PICTURE(mounted)) == nullptr) {
      std::cerr << "FAIL: NvGtkHost did not mount GtkPicture with paintable for nv.image node\n";
      return 1;
    }

    scripted.w.set_children(kRootId, {});
    scripted.w.remove(kImageNodeId);
    (void)host.session().dispatch(test::ScriptedApp::flush_event(host.surface_id()));
    (void)host.pump();
    while (g_main_context_pending(nullptr)) g_main_context_iteration(nullptr, FALSE);
    if (host.widget_for_node_id(kImageNodeId) != nullptr) {
      std::cerr << "FAIL: NvGtkHost did not unmount nv.image GtkPicture cleanly\n";
      return 1;
    }
  }

  std::cout << "PASS: image GTK4 showcase self-test (4 presets, 5 fits, sampling, alpha+tint, rounded clip, cache, component lifecycle)\n";
  return 0;
}

template <class Fn>
void connect_toggle(GtkWidget* btn, Fn&& on_active) {
  auto* fn = new std::decay_t<Fn>(std::forward<Fn>(on_active));
  g_signal_connect_data(
      btn, "toggled",
      G_CALLBACK(+[](GtkToggleButton* b, gpointer data) {
        if (gtk_toggle_button_get_active(b) != FALSE) {
          (*static_cast<std::decay_t<Fn>*>(data))();
        }
      }),
      fn, +[](gpointer data, GClosure*) { delete static_cast<std::decay_t<Fn>*>(data); },
      G_CONNECT_DEFAULT);
}

void on_activate(GtkApplication* app, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr) return;
  if (st->window != nullptr) {
    gtk_window_present(GTK_WINDOW(st->window));
    return;
  }

  GtkWidget* win = gtk_application_window_new(app);
  st->window = win;
  gtk_window_set_title(GTK_WINDOW(win), "nativeview-image · GTK4 Showcase");
  gtk_window_set_default_size(GTK_WINDOW(win), 900, 620);

  GtkWidget* root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
  gtk_widget_set_margin_start(root, 14);
  gtk_widget_set_margin_end(root, 14);
  gtk_widget_set_margin_top(root, 14);
  gtk_widget_set_margin_bottom(root, 10);
  gtk_window_set_child(GTK_WINDOW(win), root);

  GtkWidget* title = gtk_label_new("nativeview-image (GTK4)");
  gtk_widget_set_halign(title, GTK_ALIGN_START);
  gtk_box_append(GTK_BOX(root), title);

  auto add_row = [&](const char* name, auto&& fill) {
    GtkWidget* row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
    GtkWidget* lbl = gtk_label_new(name);
    gtk_widget_set_size_request(lbl, 74, -1);
    gtk_widget_set_halign(lbl, GTK_ALIGN_START);
    gtk_box_append(GTK_BOX(row), lbl);
    fill(row);
    gtk_box_append(GTK_BOX(root), row);
  };

  add_row("Preset:", [&](GtkWidget* row) {
    GtkWidget* first = nullptr;
    for (const sc::ImagePreset p : sc::kAllPresets) {
      GtkWidget* btn = gtk_toggle_button_new_with_label(sc::preset_label(p));
      if (first != nullptr) gtk_toggle_button_set_group(GTK_TOGGLE_BUTTON(btn), GTK_TOGGLE_BUTTON(first));
      else first = btn;
      gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(btn), p == st->params.preset);
      connect_toggle(btn, [st, p]() {
        st->params.preset = p;
        st->queue_redraw();
      });
      gtk_box_append(GTK_BOX(row), btn);
    }
  });

  add_row("Fit:", [&](GtkWidget* row) {
    GtkWidget* first = nullptr;
    for (const uint8_t f : sc::kAllFits) {
      GtkWidget* btn = gtk_toggle_button_new_with_label(sc::fit_label(f));
      if (first != nullptr) gtk_toggle_button_set_group(GTK_TOGGLE_BUTTON(btn), GTK_TOGGLE_BUTTON(first));
      else first = btn;
      gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(btn), f == st->params.fit);
      connect_toggle(btn, [st, f]() {
        st->params.fit = f;
        st->queue_redraw();
      });
      gtk_box_append(GTK_BOX(row), btn);
    }
  });

  add_row("Sampling:", [&](GtkWidget* row) {
    GtkWidget* first = nullptr;
    for (const uint8_t s : sc::kAllSamplings) {
      GtkWidget* btn = gtk_toggle_button_new_with_label(sc::sampling_label(s));
      if (first != nullptr) gtk_toggle_button_set_group(GTK_TOGGLE_BUTTON(btn), GTK_TOGGLE_BUTTON(first));
      else first = btn;
      gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(btn), s == st->params.sampling);
      connect_toggle(btn, [st, s]() {
        st->params.sampling = s;
        st->queue_redraw();
      });
      gtk_box_append(GTK_BOX(row), btn);
    }
  });

  add_row("Tint:", [&](GtkWidget* row) {
    GtkWidget* first = nullptr;
    for (const sc::TintPreset t : sc::kAllTints) {
      GtkWidget* btn = gtk_toggle_button_new_with_label(sc::tint_label(t));
      if (first != nullptr) gtk_toggle_button_set_group(GTK_TOGGLE_BUTTON(btn), GTK_TOGGLE_BUTTON(first));
      else first = btn;
      gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(btn), t == st->params.tint);
      connect_toggle(btn, [st, t]() {
        st->params.tint = t;
        st->queue_redraw();
      });
      gtk_box_append(GTK_BOX(row), btn);
    }
  });

  add_row("Stage:", [&](GtkWidget* row) {
    GtkWidget* first = nullptr;
    for (const sc::StageShape sh : sc::kAllStages) {
      GtkWidget* btn = gtk_toggle_button_new_with_label(sc::stage_label(sh));
      if (first != nullptr) gtk_toggle_button_set_group(GTK_TOGGLE_BUTTON(btn), GTK_TOGGLE_BUTTON(first));
      else first = btn;
      gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(btn), sh == st->params.stage);
      connect_toggle(btn, [st, sh]() {
        st->params.stage = sh;
        st->queue_redraw();
      });
      gtk_box_append(GTK_BOX(row), btn);
    }
    GtkWidget* round_btn = gtk_toggle_button_new_with_label("Rounded 18px");
    gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(round_btn), st->params.rounded);
    g_signal_connect(
        round_btn, "toggled",
        G_CALLBACK(+[](GtkToggleButton* b, gpointer data) {
          auto* s = static_cast<GuiState*>(data);
          s->params.rounded = gtk_toggle_button_get_active(b) != FALSE;
          s->queue_redraw();
        }),
        st);
    gtk_box_append(GTK_BOX(row), round_btn);
  });

  GtkWidget* area = gtk_drawing_area_new();
  gtk_widget_set_hexpand(area, TRUE);
  gtk_widget_set_vexpand(area, TRUE);
  gtk_drawing_area_set_content_width(GTK_DRAWING_AREA(area), static_cast<int>(sc::kCanvasWidth));
  gtk_drawing_area_set_content_height(GTK_DRAWING_AREA(area), static_cast<int>(sc::kCanvasHeight));
  gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area), on_draw, st, nullptr);
  gtk_box_append(GTK_BOX(root), area);

  GtkWidget* status = gtk_label_new("");
  gtk_widget_set_halign(status, GTK_ALIGN_START);
  gtk_box_append(GTK_BOX(root), status);

  st->drawing_area = area;
  st->status_label = status;
  st->active = true;
  st->sync_status();

  g_signal_connect(
      win, "destroy",
      G_CALLBACK(+[](GtkWidget*, gpointer data) { static_cast<GuiState*>(data)->teardown(); }),
      st);
  g_signal_connect(
      status, "destroy",
      G_CALLBACK(+[](GtkWidget*, gpointer data) { static_cast<GuiState*>(data)->status_label = nullptr; }),
      st);
  g_signal_connect(
      area, "destroy",
      G_CALLBACK(+[](GtkWidget*, gpointer data) { static_cast<GuiState*>(data)->drawing_area = nullptr; }),
      st);

  gtk_window_present(GTK_WINDOW(win));
}

int run_gui(int& argc, char** argv) {
  GuiState st{};
  GtkApplication* app = gtk_application_new("io.github.nativeview.image.gtk_showcase",
                                            G_APPLICATION_DEFAULT_FLAGS);
  g_signal_connect(app, "activate", G_CALLBACK(on_activate), &st);
  const int rc = g_application_run(G_APPLICATION(app), argc, argv);
  st.teardown();
  g_object_unref(app);
  return rc;
}

}  // namespace

int main(int argc, char** argv) {
  return test::run_showcase_entry(argc, argv, run_self_test_impl, run_gui);
}
