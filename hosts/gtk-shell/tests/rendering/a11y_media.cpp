// GTK host: accessibility (roles, construct-only role changes, states, properties), controlled
// text inputs (entry / multiline / secure / search, IME echo, submit, focus), images (data URL,
// inline bytes, file URL, invalid, LRU cache, fit), CSS (visual, shadows, inherited typography),
// visibility, cursors, and removal.
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/host/core_resources.hpp>
#include <nv/image/source.hpp>
#if NV_MOD_IMAGE
#include <nv/assets/file.hpp>
#include <nv/image/gtk/paintable.hpp>
#endif

#include <cmath>
#include <filesystem>
#include <fstream>
#include <vector>

namespace {

using namespace nv::gtk;
using namespace nv::gtk::test;
namespace h = nv::host;

constexpr uint32_t kColumn = 2u, kHeading = 3u, kCheck = 4u, kDisabled = 5u, kEntry = 6u, kSearch = 7u,
                   kNotes = 8u, kImgUrl = 9u, kImgBytes = 10u, kImgFile = 11u, kImgBad = 12u, kHidden = 13u,
                   kImgTint = 14u, kImgRoleTab = 15u;

std::vector<uint8_t> png(int w, int hgt, uint32_t rgba) {
  std::vector<uint8_t> px(static_cast<size_t>(w * hgt * 4));
  for (size_t i = 0; i < px.size(); i += 4) {
    for (size_t c = 0; c < 4; ++c) px[i + c] = static_cast<uint8_t>(rgba >> (8u * c));
  }
  GBytes* raw = g_bytes_new(px.data(), px.size());
  GdkTexture* tex = gdk_memory_texture_new(w, hgt, GDK_MEMORY_R8G8B8A8, raw, static_cast<gsize>(w) * 4u);
  GBytes* encoded = gdk_texture_save_to_png_bytes(tex);
  gsize len = 0;
  const auto* data = static_cast<const uint8_t*>(g_bytes_get_data(encoded, &len));
  std::vector<uint8_t> out(data, data + len);
  g_bytes_unref(encoded);
  g_object_unref(tex);
  g_bytes_unref(raw);
  return out;
}

std::string data_url(const std::vector<uint8_t>& bytes) {
  gchar* b64 = g_base64_encode(bytes.data(), bytes.size());
  std::string url = std::string("data:image/png;base64,") + b64;
  g_free(b64);
  return url;
}

void a11y(h::Nv02Writer& w, uint32_t id, uint32_t role, std::string_view label) {
  w.set(id, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, role);
  if (!label.empty()) (void)w.set_str(id, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LABEL, label);
}

void image(h::Nv02Writer& w, uint32_t id, uint32_t res, std::span<const uint8_t> src, std::string_view alt) {
  w.create(id);
  w.define_resource(res, nv::image::kImageSrcKind, src);
  w.set(id, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_SRC, res);
  if (!alt.empty()) (void)w.set_str(id, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_ALT, alt);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(32.0f));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(16.0f));
}

GtkAccessibleRole role_of(GtkWidget* w) { return gtk_accessible_get_accessible_role(GTK_ACCESSIBLE(w)); }

void test_a11y_inputs_images_and_styles() {
  const ScratchDir scratch("nv-gtk-a11y-media");
  const std::string tmp = scratch.file("image.png");
  const std::vector<uint8_t> red = png(4, 3, h::rgba(255, 0, 0));
  { std::ofstream(tmp, std::ios::binary).write(reinterpret_cast<const char*>(red.data()), static_cast<std::streamsize>(red.size())); }

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kColumn);
  // Inherited typography from the column.
  w.set(kColumn, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_STYLE, NV_FONT_STYLE_ITALIC);
  (void)w.set_text_res(kColumn, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_FAMILY, 901u, "Inter\";}");
  w.set(kColumn, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION, NV_TEXT_DECORATION_UNDERLINE);

  text_node(w, kHeading, "Settings");
  a11y(w, kHeading, NV_ARIA_ROLE_HEADING, "");
  w.set(kHeading, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LEVEL, 2u);
  w.set(kHeading, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_MAX_LINES, 1u);
  w.set(kHeading, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_ALIGN, NV_TEXT_ALIGN_CENTER);

  w.create(kCheck);
  a11y(w, kCheck, NV_ARIA_ROLE_CHECKBOX, "Agree");
  (void)w.set_str(kCheck, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_HINT, "Accept the terms");
  (void)w.set_str(kCheck, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_KEY_SHORTCUTS, "Control+Alt+A");
  w.set(kCheck, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_CHECKED, NV_ARIA_TRI_STATE_TRUE);
  w.set_events(kCheck, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD, NV_INTERACTION_EVENT_SET_PRESS);
  w.set(kCheck, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CURSOR, NV_CURSOR_KIND_POINTER);
  w.set(kCheck, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_COLOR, h::rgba(1, 2, 3));
  w.set_f32(kCheck, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_WIDTH, 2.0f);
  w.set_f32(kCheck, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 6.0f);
  w.set_f32(kCheck, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 0.5f);
  const h::BoxShadow shadow[] = {{1.0f, 2.0f, 3.0f, 0.0f, h::rgba(0, 0, 0, 128), false}};
  w.define_resource(50u, h::kBoxShadowsKind, h::encode_box_shadows(shadow));
  w.set(kCheck, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_SHADOWS, 50u);
  w.set(kCheck, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(20.0f));

  w.create(kDisabled);
  a11y(w, kDisabled, NV_ARIA_ROLE_BUTTON, "Disabled");
  w.set_events(kDisabled, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD, NV_INTERACTION_EVENT_SET_PRESS);
  w.set_bool(kDisabled, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);

  w.create(kEntry);
  (void)w.set_str(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "hello");
  (void)w.set_str(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_PLACEHOLDER, "Name");
  w.set_bool(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SECURE, true);
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MAX_LENGTH, 12u);
  w.create(kSearch);
  w.set(kSearch, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_INPUT_KIND, NV_INPUT_KIND_SEARCH);
  w.create(kNotes);
  w.set_bool(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE, true);
  (void)w.set_str(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "a\nb");

  const std::string url = data_url(png(2, 2, h::rgba(0, 255, 0)));
  const std::string file_url = "file://" + tmp;
  image(w, kImgUrl, 60u, nv::image::encode_image_url(url), "Logo");
  w.set(kImgUrl, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_FIT, NV_IMAGE_FIT_CONTAIN);
  image(w, kImgBytes, 61u, nv::image::encode_image_bytes(red), "");
  image(w, kImgFile, 62u, nv::image::encode_image_url(file_url), "");
  image(w, kImgBad, 63u, nv::image::encode_image_url("data:image/png;base64,AAAA"), "");
  image(w, kImgTint, 65u, nv::image::encode_image_bytes(red), "Tinted");
  w.set(kImgTint, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_TINT, h::rgba(0, 0, 255));
  image(w, kImgRoleTab, 66u, nv::image::encode_image_bytes(red), "TabIcon");
  a11y(w, kImgRoleTab, NV_ARIA_ROLE_TAB, "TabIcon");
  text_node(w, kHidden, "hidden");
  w.set(kHidden, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_VISIBILITY, NV_VISIBILITY_HIDDEN);
  w.set_bool(kHidden, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_HIDDEN, true);

  const uint32_t kids[] = {kHeading, kCheck, kDisabled, kEntry, kSearch, kNotes, kImgUrl,
                           kImgBytes, kImgFile, kImgBad, kImgTint, kImgRoleTab, kHidden};
  w.set_children(kColumn, kids);
  const uint32_t root_kids[] = {kColumn};
  w.set_children(1u, root_kids);

  // Controlled inputs: echo every TextChange back as the new value.
  app.on_event = [](ScriptedApp& a, const nv::host::testing::RecordedEvent& e) {
    if (nv::text_input::is_text_input_event(e.ev, NV_TEXT_INPUT_EVENT_CHANGE)) {
      (void)a.w.set_str(e.ev.node, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, e.text);
    }
  };

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(host.view_count() == 14u);

  // --- Accessibility.
  GtkWidget* heading = host.widget_for_node_id(kHeading);
  NV_CHECK(role_of(heading) == GTK_ACCESSIBLE_ROLE_HEADING);
  auto sem = host.accessibility_info_for_node_id(kHeading);
  NV_CHECK(sem && sem->level == 2u && sem->label == "Settings");
  GtkWidget* check = host.widget_for_node_id(kCheck);
  NV_CHECK(role_of(check) == GTK_ACCESSIBLE_ROLE_CHECKBOX);
  sem = host.accessibility_info_for_node_id(kCheck);
  NV_CHECK(sem && sem->label == "Agree" && sem->hint == "Accept the terms" &&
            sem->key_shortcuts == "Control+Alt+A" &&
            sem->checked == uint8_t{NV_ARIA_TRI_STATE_TRUE});
  NV_CHECK(gtk_widget_get_sensitive(check) && !gtk_widget_get_sensitive(host.widget_for_node_id(kDisabled)));
  NV_CHECK(host.accessibility_info_for_node_id(kDisabled)->disabled);
  NV_CHECK(host.accessibility_info_for_node_id(kHidden)->hidden);
  NV_CHECK(!gtk_widget_get_visible(host.widget_for_node_id(kHidden)));
  NV_CHECK(gtk_widget_get_cursor(check) != nullptr &&
            std::string(gdk_cursor_get_name(gtk_widget_get_cursor(check))) == "pointer");
  NV_CHECK(approx(gtk_widget_get_opacity(check), 0.5, 0.01));
  NV_CHECK(!host.accessibility_info_for_node_id(999u));

  // --- Styles: visual, shadow resource, inherited + escaped typography, label layout props.
  const std::string& css = host.active_css();
  NV_CHECK(css.find("border: 2px solid rgba(1, 2, 3, 1)") != std::string::npos);
  NV_CHECK(css.find("border-radius: 6px") != std::string::npos);
  NV_CHECK(css.find("box-shadow: 1px 2px 3px 0px rgba(0, 0, 0, 0.502)") != std::string::npos);
  NV_CHECK(css.find("font-style: italic") != std::string::npos);
  NV_CHECK(css.find("font-family: \"Inter\"") != std::string::npos);  // quotes / braces stripped
  NV_CHECK(css.find("text-decoration-line: underline") != std::string::npos);
  NV_CHECK(gtk_label_get_lines(GTK_LABEL(heading)) == 1 && gtk_label_get_ellipsize(GTK_LABEL(heading)) == PANGO_ELLIPSIZE_END);
  NV_CHECK(approx(gtk_label_get_xalign(GTK_LABEL(heading)), 0.5, 0.01));

  // --- Text inputs (`nv::text_input_gtk` NativeViewComponent plugin).
#if NV_MOD_TEXT_INPUT
  GtkWidget* entry = host.widget_for_node_id(kEntry);
  NV_CHECK(GTK_IS_ENTRY(entry) && role_of(entry) == GTK_ACCESSIBLE_ROLE_TEXT_BOX);
  NV_CHECK(std::string(gtk_editable_get_text(GTK_EDITABLE(entry))) == "hello");
  NV_CHECK(!gtk_entry_get_visibility(GTK_ENTRY(entry)) && gtk_entry_get_max_length(GTK_ENTRY(entry)) == 12);
  NV_CHECK(std::string(gtk_entry_get_placeholder_text(GTK_ENTRY(entry))) == "Name");
  NV_CHECK(role_of(host.widget_for_node_id(kSearch)) == GTK_ACCESSIBLE_ROLE_SEARCH_BOX);
  GtkWidget* notes = host.widget_for_node_id(kNotes);
  NV_CHECK(GTK_IS_TEXT_VIEW(notes) && host.accessibility_info_for_node_id(kNotes)->multiline);

  // Replacing text is a native delete + insert: two TextChanges ("" then "Ada"), echoed stably.
  gtk_editable_set_text(GTK_EDITABLE(entry), "Ada");
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEntry) == 2u && app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "Ada");
  NV_CHECK(std::string(gtk_editable_get_text(GTK_EDITABLE(entry))) == "Ada");  // echo does not fight the user
  int at = 0;
  gtk_editable_insert_text(GTK_EDITABLE(entry), "!", 1, &at);  // typing one char: one event
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEntry) == 3u && app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "!Ada");
  (void)app.w.set_str(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "reset");  // app-driven value
  flush(host);
  NV_CHECK(std::string(gtk_editable_get_text(GTK_EDITABLE(entry))) == "reset");
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEntry) == 3u);  // programmatic sets never echo upstream
  // Shrinking the limit truncates natively: a host write, not a user edit.
  app.w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MAX_LENGTH, 3u);
  flush(host);
  NV_CHECK(std::string(gtk_editable_get_text(GTK_EDITABLE(entry))) == "res");
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEntry) == 3u);
  // Limits beyond GTK's range clamp to it instead of wrapping to a negative (unlimited) int.
  app.w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MAX_LENGTH, 0xFFFFFFFFu);
  flush(host);
  NV_CHECK(gtk_entry_get_max_length(GTK_ENTRY(entry)) == GTK_ENTRY_BUFFER_MAX_SIZE);
  (void)app.w.set_str(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "reset!");
  flush(host);
  g_signal_emit_by_name(entry, "activate");
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SUBMIT, kEntry) == 1u && app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SUBMIT)->text == "reset!");
  NV_CHECK(host.dispatch_focus(kEntry, true) || app.count(NV_INTERACTION_EVENT_FOCUS, kEntry) == 1u);
  (void)host.dispatch_focus(kEntry, false);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_FOCUS, kEntry) == 1u && app.count(NV_INTERACTION_EVENT_BLUR, kEntry) == 1u);
  gtk_text_buffer_set_text(gtk_text_view_get_buffer(GTK_TEXT_VIEW(notes)), "line1\nline2", -1);
  NV_CHECK(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "line1\nline2" &&
            app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->ev.node == kNotes);
#else
  NV_CHECK(!GTK_IS_ENTRY(host.widget_for_node_id(kEntry)));
  NV_CHECK(!GTK_IS_TEXT_VIEW(host.widget_for_node_id(kNotes)));
#endif

  // --- Images (`nv::image_gtk` NativeViewComponent plugin).
#if NV_MOD_IMAGE
  NV_CHECK(host.accessibility_info_for_node_id(kImgUrl)->label == "Logo");
  auto* img_comp = dynamic_cast<const nv::image_gtk::GtkImageComponent*>(
      host.components().find_native_by_key(NV_TABLE_IMAGE_KEY));
  NV_CHECK(img_comp != nullptr);
  const auto paintable = [&](uint32_t id) { return gtk_picture_get_paintable(GTK_PICTURE(host.widget_for_node_id(id))); };
  NV_CHECK(paintable(kImgUrl) != nullptr && gdk_paintable_get_intrinsic_width(paintable(kImgUrl)) == 2);
  NV_CHECK(paintable(kImgBytes) != nullptr && gdk_paintable_get_intrinsic_width(paintable(kImgBytes)) == 4);
  NV_CHECK(paintable(kImgFile) != nullptr && gdk_paintable_get_intrinsic_height(paintable(kImgFile)) == 3);
  NV_CHECK(paintable(kImgBad) == nullptr);
  // `framing.fit` is placed by the framed paintable (fit + position + view box), not by GtkPicture:
  // the picture hands it the whole widget box (`FILL`) and the paintable paints only the fitted rect.
  NV_CHECK(nv::image_gtk::is_framed_paintable(paintable(kImgUrl)));
  NV_CHECK(gtk_picture_get_content_fit(GTK_PICTURE(host.widget_for_node_id(kImgUrl))) == GTK_CONTENT_FIT_FILL);
  const auto painted_rect = [&](uint32_t id, double w, double h) {
    GtkSnapshot* snap = gtk_snapshot_new();
    gdk_paintable_snapshot(paintable(id), GDK_SNAPSHOT(snap), w, h);
    GskRenderNode* node = gtk_snapshot_free_to_node(snap);
    // Painted area (a clip node, or the texture node itself when the clip is redundant).
    graphene_rect_t painted = GRAPHENE_RECT_INIT(-1.0f, -1.0f, 0.0f, 0.0f);
    if (node != nullptr) {
      gsk_render_node_get_bounds(node, &painted);
      gsk_render_node_unref(node);
    }
    return painted;
  };
  const auto rect_is = [](const graphene_rect_t& r, float x, float y, float w, float h) {
    return std::abs(r.origin.x - x) < 1e-3f && std::abs(r.origin.y - y) < 1e-3f &&
           std::abs(r.size.width - w) < 1e-3f && std::abs(r.size.height - h) < 1e-3f;
  };
  // CONTAIN: the 2x2 image letterboxes to a centered 10x10 square inside a 20x10 box.
  NV_CHECK(rect_is(painted_rect(kImgUrl, 20.0, 10.0), 5.0f, 0.0f, 10.0f, 10.0f));
  // Default COVER: the 4x3 image fills the whole 20x10 box (cropped vertically).
  NV_CHECK(rect_is(painted_rect(kImgBytes, 20.0, 10.0), 0.0f, 0.0f, 20.0f, 10.0f));
  NV_CHECK(rect_is(painted_rect(kImgBytes, 10.0, 20.0), 0.0f, 0.0f, 10.0f, 20.0f));
  // Explicit non-default ARIA role on an Image matches both AT-SPI widget role and host semantics.
  NV_CHECK(role_of(host.widget_for_node_id(kImgUrl)) == GTK_ACCESSIBLE_ROLE_IMG);
  NV_CHECK(role_of(host.widget_for_node_id(kImgRoleTab)) == GTK_ACCESSIBLE_ROLE_TAB);
  NV_CHECK(host.accessibility_info_for_node_id(kImgRoleTab)->role == GTK_ACCESSIBLE_ROLE_TAB);
  // CPU tinting: red 4x3 PNG tinted solid blue produces B=255, G=0, R=0, A=255 pixels.
  // The picture shows a framed paintable; sample the (tinted) texture it frames.
  const auto sample_bgra = [](GdkPaintable* p) {
    GdkTexture* t = nv::image_gtk::framed_paintable_texture(p);
    NV_CHECK(t != nullptr);
    const int tw = gdk_texture_get_width(t);
    const int th = gdk_texture_get_height(t);
    NV_CHECK(tw > 0 && th > 0);
    std::vector<uint8_t> buf(static_cast<size_t>(tw) * static_cast<size_t>(th) * 4u);
    gdk_texture_download(t, buf.data(), static_cast<gsize>(tw) * 4u);
    return buf;
  };
  {
    const auto px = sample_bgra(paintable(kImgTint));
    NV_CHECK(px[0] == 255u && px[1] == 0u && px[2] == 0u && px[3] == 255u);
  }
  // Cache: url, red bytes (shared by kImgBytes/kImgTint/kImgRoleTab -> 2 hits), file, bad (miss).
  NV_CHECK(img_comp->cache().size() == 3u && img_comp->cache().hits() == 2u && img_comp->cache().misses() == 4u);
  // Tint-only update re-tints via cache hit (no new decode miss) and updates pixels to green.
  const uint64_t misses_before_tint = img_comp->cache().misses();
  app.w.set(kImgTint, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_TINT, h::rgba(0, 255, 0));
  flush(host);
  NV_CHECK(img_comp->cache().misses() == misses_before_tint);
  {
    const auto px = sample_bgra(paintable(kImgTint));
    NV_CHECK(px[0] == 0u && px[1] == 255u && px[2] == 0u && px[3] == 255u);
  }
  // The same bytes under another resource id hit the cache.
  const uint64_t hits_before_reuse = img_comp->cache().hits();
  app.w.define_resource(64u, nv::image::kImageSrcKind, nv::image::encode_image_bytes(red));
  app.w.set(kImgBad, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_SRC, 64u);
  flush(host);
  // Each picture owns its framed paintable; the cached texture inside is what is shared.
  const auto texture = [&](uint32_t id) { return nv::image_gtk::framed_paintable_texture(paintable(id)); };
  NV_CHECK(texture(kImgBad) != nullptr && texture(kImgBad) == texture(kImgBytes) && img_comp->cache().hits() == hits_before_reuse + 1u);
  // Re-decode contract: an unrelated update keeps the applied texture without a cache lookup;
  // the same id republished with new bytes (node row untouched) re-resolves it.
  const uint64_t lookups = img_comp->cache().hits() + img_comp->cache().misses();
  (void)app.w.set_str(kImgBytes, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_ALT, "red");
  flush(host);
  NV_CHECK(img_comp->cache().hits() + img_comp->cache().misses() == lookups);
  NV_CHECK(gdk_paintable_get_intrinsic_width(paintable(kImgBytes)) == 4);
  app.w.define_resource(61u, nv::image::kImageSrcKind, nv::image::encode_image_bytes(png(5, 2, h::rgba(0, 0, 255))));
  flush(host);
  NV_CHECK(paintable(kImgBytes) != nullptr && gdk_paintable_get_intrinsic_width(paintable(kImgBytes)) == 5);
  NV_CHECK(gdk_paintable_get_intrinsic_width(paintable(kImgBad)) == 4);  // id 64 kept its bytes
  // `asset://` resolves `<exe dir>/assets` under the shared nativeview-assets path policy.
  {
    const std::filesystem::path icons = nv::assets::default_root() / "icons";
    std::filesystem::create_directories(icons);
    { std::ofstream(icons / "nv gtk asset.png", std::ios::binary).write(reinterpret_cast<const char*>(red.data()), static_cast<std::streamsize>(red.size())); }
    nv::image_gtk::GtkTextureLruCache assets_cache(8u);
    const auto get = [&](const std::string& u) { return assets_cache.get(nv::image::ImageSource::from_url(u)); };
    GdkTexture* asset = get(" ASSET://icons/nv%20gtk%20asset.png");
    NV_CHECK(asset != nullptr && gdk_texture_get_width(asset) == 4 && gdk_texture_get_height(asset) == 3);
    for (const char* refused : {"asset://../nv%20gtk%20asset.png", "asset://%2e%2e/icons/nv%20gtk%20asset.png",
                                "asset:///etc/passwd", "asset://icons", "asset://icons/missing.png",
                                "asset://icons%00/nv%20gtk%20asset.png", "asset://icons\\nv%20gtk%20asset.png"}) {
      NV_CHECK(get(refused) == nullptr);
    }
    std::error_code ec;
    std::filesystem::remove(icons / "nv gtk asset.png", ec);
    std::filesystem::remove(icons, ec);
    std::filesystem::remove(icons.parent_path(), ec);
  }
#else
  NV_CHECK(!GTK_IS_PICTURE(host.widget_for_node_id(kImgUrl)));
#endif

  // --- Construct-only role change recreates the widget cleanly (both while promoted via
  // `opacity < 1` stacking context and unpromoted in-place inside `column`).
  GtkWidget* column = host.widget_for_node_id(kColumn);
  g_object_add_weak_pointer(G_OBJECT(check), reinterpret_cast<gpointer*>(&check));
  app.w.set(kCheck, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_SWITCH);
  flush(host);
  GtkWidget* sw = host.widget_for_node_id(kCheck);
  NV_CHECK(check == nullptr);  // the old widget was destroyed (its address may be reused)
  NV_CHECK(role_of(sw) == GTK_ACCESSIBLE_ROLE_SWITCH);
  NV_CHECK(gtk_widget_get_parent(sw) == gtk_widget_get_parent(column));  // promoted to root SC

  g_object_add_weak_pointer(G_OBJECT(sw), reinterpret_cast<gpointer*>(&sw));
  app.w.set_f32(kCheck, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 1.0f);
  app.w.set(kCheck, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_CHECKBOX);
  (void)app.w.set_str(kCheck, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_KEY_SHORTCUTS, "");
  flush(host);
  GtkWidget* restored = host.widget_for_node_id(kCheck);
  NV_CHECK(sw == nullptr);
  NV_CHECK(role_of(restored) == GTK_ACCESSIBLE_ROLE_CHECKBOX);
  NV_CHECK(host.accessibility_info_for_node_id(kCheck)->key_shortcuts.empty());
  NV_CHECK(gtk_widget_get_parent(restored) == column && gtk_widget_get_prev_sibling(restored) == heading);

  // --- Removal drops the widget and its CSS rule.
  const std::string cls = "-node-" + std::to_string(kImgFile) + " {";
  NV_CHECK(host.active_css().find(cls) != std::string::npos);
  app.w.remove(kImgFile);
  const uint32_t fewer[] = {kHeading, kCheck, kDisabled, kEntry, kSearch, kNotes,
                            kImgUrl, kImgBytes, kImgBad, kImgTint, kImgRoleTab, kHidden};
  app.w.set_children(kColumn, fewer);
  flush(host);
  NV_CHECK(host.widget_for_node_id(kImgFile) == nullptr && host.view_count() == 13u);
  NV_CHECK(host.active_css().find(cls) == std::string::npos);
}

/// A controlled numeric field: the app keeps digits only. Rejecting an edit republishes nothing,
/// so the host must write the app's value back after the (synchronous) dispatch.
void test_rejecting_controlled_input() {
  constexpr uint32_t kNumber = 2u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kNumber);
  (void)w.set_str(kNumber, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "1");
  w.set_events(kNumber, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_EVENTS_WORD, NV_TEXT_INPUT_EVENT_SET_CHANGE);
  const uint32_t kids[] = {kNumber};
  w.set_children(1u, kids);
  std::string value = "1";
  app.on_event = [&value](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (!nv::text_input::is_text_input_event(e.ev, NV_TEXT_INPUT_EVENT_CHANGE)) return;
    std::string digits;
    for (const char c : e.text) {
      if (c >= '0' && c <= '9') digits.push_back(c);
    }
    if (digits == value) return;  // rejected: nothing changes, nothing is republished
    value = digits;
    (void)a.w.set_str(kNumber, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, value);
  };
  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
#if NV_MOD_TEXT_INPUT
  GtkWidget* entry = host.widget_for_node_id(kNumber);
  NV_CHECK(GTK_IS_ENTRY(entry) && std::string(gtk_editable_get_text(GTK_EDITABLE(entry))) == "1");
  int at = 1;
  gtk_editable_insert_text(GTK_EDITABLE(entry), "a", 1, &at);  // rejected
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kNumber) == 1u && app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "1a");
  NV_CHECK(std::string(gtk_editable_get_text(GTK_EDITABLE(entry))) == "1");
  at = 1;
  gtk_editable_insert_text(GTK_EDITABLE(entry), "2", 1, &at);  // accepted
  NV_CHECK(std::string(gtk_editable_get_text(GTK_EDITABLE(entry))) == "12" && value == "12");
  at = 0;
  gtk_editable_insert_text(GTK_EDITABLE(entry), "x9", 2, &at);  // transformed: "x912" -> "912"
  NV_CHECK(std::string(gtk_editable_get_text(GTK_EDITABLE(entry))) == "912" && value == "912");
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kNumber) == 3u);  // write-backs never echo upstream
#else
  NV_CHECK(!GTK_IS_ENTRY(host.widget_for_node_id(kNumber)));
#endif
}

// Every `nv.accessibility.role` value (including unknown ones) maps to a concrete GTK role:
// `gtk_widget_set_accessible_role` / the `accessible-role` property reject GTK's abstract roles
// (`gtk_accessible_role_is_abstract`, not public API, mirrored here).
void test_aria_roles_map_to_concrete_gtk_roles() {
  const auto is_abstract = [](GtkAccessibleRole r) {
    switch (r) {
      case GTK_ACCESSIBLE_ROLE_COMMAND:
      case GTK_ACCESSIBLE_ROLE_COMPOSITE:
      case GTK_ACCESSIBLE_ROLE_INPUT:
      case GTK_ACCESSIBLE_ROLE_LANDMARK:
      case GTK_ACCESSIBLE_ROLE_RANGE:
      case GTK_ACCESSIBLE_ROLE_SECTION:
      case GTK_ACCESSIBLE_ROLE_SECTION_HEAD:
      case GTK_ACCESSIBLE_ROLE_SELECT:
      case GTK_ACCESSIBLE_ROLE_STRUCTURE:
      case GTK_ACCESSIBLE_ROLE_WIDGET: return true;
      default: return false;
    }
  };
  for (unsigned role = 0u; role <= 0xFFu; ++role) {
    NV_CHECK(!is_abstract(aria_role_to_gtk(static_cast<uint8_t>(role))));
  }
  NV_CHECK(aria_role_to_gtk(NV_ARIA_ROLE_COMPLEMENTARY) == GTK_ACCESSIBLE_ROLE_REGION);
  NV_CHECK(aria_role_to_gtk(NV_ARIA_ROLE_CONTENT_INFO) == GTK_ACCESSIBLE_ROLE_REGION);
  // The concrete role is accepted by a real widget (an abstract one would log a critical).
  GtkWidget* aside = GTK_WIDGET(g_object_new(GTK_TYPE_BOX, "accessible-role",
                                             aria_role_to_gtk(NV_ARIA_ROLE_COMPLEMENTARY), nullptr));
  NV_CHECK(gtk_accessible_get_accessible_role(GTK_ACCESSIBLE(aside)) == GTK_ACCESSIBLE_ROLE_REGION);
  g_object_ref_sink(aside);
  g_object_unref(aside);
}

void test_list_item_set_position_excludes_hidden_items() {
  constexpr uint32_t kList = 2u, kA = 3u, kB = 4u, kC = 5u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kList);
  a11y(w, kList, NV_ARIA_ROLE_LIST, "Items");
  for (auto [id, lbl] : std::array<std::pair<uint32_t, const char*>, 3>{{{kA, "One"}, {kB, "Two"}, {kC, "Three"}}}) {
    w.create(id);
    a11y(w, id, NV_ARIA_ROLE_LIST_ITEM, lbl);
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(20.0f));
  }
  w.set(kB, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  const uint32_t list_kids[] = {kA, kB, kC};
  const uint32_t root_kids[] = {kList};
  w.set_children(kList, list_kids);
  w.set_children(1u, root_kids);

  NvGtkHost host;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  const auto sa = host.accessibility_info_for_node_id(kA);
  const auto sc = host.accessibility_info_for_node_id(kC);
  NV_CHECK(sa.has_value() && sa->role == GTK_ACCESSIBLE_ROLE_LIST_ITEM && sa->pos_in_set == 1u && sa->set_size == 2u);
  NV_CHECK(sc.has_value() && sc->role == GTK_ACCESSIBLE_ROLE_LIST_ITEM && sc->pos_in_set == 2u && sc->set_size == 2u);

  // Unhiding item B renumbers A/B/C to 1/3, 2/3, 3/3 via runtime list sibling delta dirtying.
  w.set(kB, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_FLEX);
  flush(host);
  const auto sa2 = host.accessibility_info_for_node_id(kA);
  const auto sb2 = host.accessibility_info_for_node_id(kB);
  const auto sc2 = host.accessibility_info_for_node_id(kC);
  NV_CHECK(sa2.has_value() && sa2->pos_in_set == 1u && sa2->set_size == 3u);
  NV_CHECK(sb2.has_value() && sb2->pos_in_set == 2u && sb2->set_size == 3u);
  NV_CHECK(sc2.has_value() && sc2->pos_in_set == 3u && sc2->set_size == 3u);
}

}  // namespace

void nv_test_gtk_a11y_and_media() {
  test_a11y_inputs_images_and_styles();
  test_rejecting_controlled_input();
  test_aria_roles_map_to_concrete_gtk_roles();
  test_list_item_set_position_excludes_hidden_items();
}
