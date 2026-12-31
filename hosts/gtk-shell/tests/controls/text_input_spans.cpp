// GTK4 `nv.res.text_input_spans` tests: single-line `GtkEntry` `PangoAttrList`, multiline
// `GtkTextView`/`GtkTextBuffer` managed `GtkTextTag`s, multibyte UTF-8/emoji clamping,
// cursor/selection preservation, in-place resource updates, password suppression, and clearing.
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#include <gdk/gdkkeysyms.h>
#include <nv/text_input/gtk/component.hpp>
#include <nv/text_input/spans.hpp>
#include <nv/text_input/state.hpp>

#include <cstring>
#include <string>
#include <vector>

namespace {

using namespace nv::gtk;
using namespace nv::gtk::test;
namespace h = nv::host;
namespace ti = nv::text_input;

#if NV_MOD_TEXT_INPUT

struct EntryAttrSummary {
  bool has_fg = false;
  guint16 fg_r = 0u, fg_g = 0u, fg_b = 0u;
  guint start_fg = 0u, end_fg = 0u;
  bool has_fg_alpha = false;
  bool has_bg = false;
  guint16 bg_r = 0u, bg_g = 0u, bg_b = 0u;
  bool has_weight = false;
  PangoWeight weight = PANGO_WEIGHT_NORMAL;
  bool has_italic = false;
  bool has_underline = false;
  bool has_strike = false;
  bool has_mono = false;
  guint start_mono = 0u, end_mono = 0u;
};

EntryAttrSummary inspect_entry_attrs(GtkEntry* entry) {
  EntryAttrSummary out;
  PangoAttrList* list = gtk_entry_get_attributes(entry);
  if (list == nullptr) return out;
  PangoAttrIterator* it = pango_attr_list_get_iterator(list);
  do {
    GSList* attrs = pango_attr_iterator_get_attrs(it);
    for (GSList* n = attrs; n != nullptr; n = n->next) {
      auto* a = static_cast<PangoAttribute*>(n->data);
      switch (a->klass->type) {
        case PANGO_ATTR_FOREGROUND: {
          auto* c = reinterpret_cast<PangoAttrColor*>(a);
          out.has_fg = true;
          out.fg_r = c->color.red;
          out.fg_g = c->color.green;
          out.fg_b = c->color.blue;
          out.start_fg = a->start_index;
          out.end_fg = a->end_index;
          break;
        }
        case PANGO_ATTR_FOREGROUND_ALPHA:
          out.has_fg_alpha = true;
          break;
        case PANGO_ATTR_BACKGROUND: {
          auto* c = reinterpret_cast<PangoAttrColor*>(a);
          out.has_bg = true;
          out.bg_r = c->color.red;
          out.bg_g = c->color.green;
          out.bg_b = c->color.blue;
          break;
        }
        case PANGO_ATTR_WEIGHT:
          out.has_weight = true;
          out.weight = static_cast<PangoWeight>(reinterpret_cast<PangoAttrInt*>(a)->value);
          break;
        case PANGO_ATTR_STYLE:
          if (reinterpret_cast<PangoAttrInt*>(a)->value == PANGO_STYLE_ITALIC) out.has_italic = true;
          break;
        case PANGO_ATTR_UNDERLINE:
          if (reinterpret_cast<PangoAttrInt*>(a)->value == PANGO_UNDERLINE_SINGLE) out.has_underline = true;
          break;
        case PANGO_ATTR_STRIKETHROUGH:
          if (reinterpret_cast<PangoAttrInt*>(a)->value != 0) out.has_strike = true;
          break;
        case PANGO_ATTR_FAMILY: {
          const char* fam = reinterpret_cast<PangoAttrString*>(a)->value;
          if (fam != nullptr && std::strcmp(fam, "monospace") == 0) {
            out.has_mono = true;
            out.start_mono = a->start_index;
            out.end_mono = a->end_index;
          }
          break;
        }
        default: break;
      }
      pango_attribute_destroy(a);
    }
    g_slist_free(attrs);
  } while (pango_attr_iterator_next(it));
  pango_attr_iterator_destroy(it);
  return out;
}

void test_single_line_entry_spans_clamping_selection_and_password() {
  constexpr uint32_t kEntry = 2u, kPass = 3u, kSpansRes = 500u;
  // "Hi 🚀 code": "Hi " = [0,3), "🚀" = [3,7), " " = [7,8), "code" = [8,12).
  const std::string kText = "Hi \xF0\x9F\x9A\x80 code";
  const ti::TextInputSpan initial_spans[2] = {
      ti::TextInputSpan{
          .start_byte = 0u,
          .end_byte = 5u,  // ends mid-emoji [3,7) -> clamps down to [0, 3)
          .color_rgba = h::rgba(220u, 40u, 60u, 200u),
          .background_rgba = h::rgba(255u, 240u, 120u, 255u),
          .font_weight = 700u,
          .flags = NV_TEXT_INPUT_SPAN_FLAG_ITALIC | NV_TEXT_INPUT_SPAN_FLAG_UNDERLINE,
      },
      ti::TextInputSpan{
          .start_byte = 8u,
          .end_byte = 99u,  // clamps to text end (12)
          .flags = NV_TEXT_INPUT_SPAN_FLAG_STRIKETHROUGH | NV_TEXT_INPUT_SPAN_FLAG_MONOSPACE,
      },
  };

  ScriptedApp app;
  auto& w = app.w;
  w.create(1u);
  w.create(kEntry);
  w.define_resource(kSpansRes, ti::kTextInputSpansKind, ti::encode_text_input_spans(initial_spans));
  (void)w.set_str(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, kText);
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, kSpansRes);

  w.create(kPass);
  (void)w.set_str(kPass, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "secret");
  w.set_bool(kPass, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SECURE, true);
  w.set(kPass, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, kSpansRes);

  const uint32_t kids[] = {kEntry, kPass};
  w.set_children(1u, kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  GtkEntry* entry = GTK_ENTRY(host.widget_for_node_id(kEntry));
  GtkEntry* pass = GTK_ENTRY(host.widget_for_node_id(kPass));
  NV_CHECK(GTK_IS_ENTRY(entry) && GTK_IS_ENTRY(pass));

  // Password field strictly suppresses styled spans.
  NV_CHECK(gtk_entry_get_attributes(pass) == nullptr);

  // Single-line entry received all Pango attributes at exact clamped UTF-8 byte offsets.
  const EntryAttrSummary s1 = inspect_entry_attrs(entry);
  NV_CHECK(s1.has_fg && s1.fg_r == 220u * 257u && s1.fg_g == 40u * 257u && s1.fg_b == 60u * 257u);
  NV_CHECK(s1.has_fg_alpha);
  NV_CHECK(s1.start_fg == 0u && s1.end_fg == 3u);  // clamped off mid-emoji!
  NV_CHECK(s1.has_bg && s1.bg_r == 255u * 257u && s1.bg_g == 240u * 257u && s1.bg_b == 120u * 257u);
  NV_CHECK(s1.has_weight && s1.weight == PANGO_WEIGHT_BOLD);
  NV_CHECK(s1.has_italic && s1.has_underline && s1.has_strike);
  NV_CHECK(s1.has_mono && s1.start_mono == 8u && s1.end_mono == 12u);

  // Selection & cursor position are preserved across in-place resource updates.
  gtk_editable_select_region(GTK_EDITABLE(entry), 1, 5);
  const ti::TextInputSpan updated_spans[1] = {
      ti::TextInputSpan{
          .start_byte = 3u,
          .end_byte = 7u,  // rocket emoji itself
          .color_rgba = h::rgba(10u, 120u, 240u, 255u),
      },
  };
  w.define_resource(kSpansRes, ti::kTextInputSpansKind, ti::encode_text_input_spans(updated_spans));
  flush(host);
  int sel_start = -1, sel_end = -1;
  NV_CHECK(gtk_editable_get_selection_bounds(GTK_EDITABLE(entry), &sel_start, &sel_end));
  NV_CHECK(sel_start == 1 && sel_end == 5);
  const EntryAttrSummary s2 = inspect_entry_attrs(entry);
  NV_CHECK(s2.has_fg && s2.start_fg == 3u && s2.end_fg == 7u && s2.fg_b == 240u * 257u);
  NV_CHECK(!s2.has_mono && !s2.has_italic);

  // Toggling `InputKind::Password` clears attributes; toggling back restores them.
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_INPUT_KIND, NV_INPUT_KIND_PASSWORD);
  flush(host);
  NV_CHECK(gtk_entry_get_attributes(entry) == nullptr);
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_INPUT_KIND, NV_INPUT_KIND_TEXT);
  flush(host);
  NV_CHECK(inspect_entry_attrs(entry).has_fg);

  // Clearing `spans_res` removes `PangoAttrList` completely.
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, 0u);
  flush(host);
  NV_CHECK(gtk_entry_get_attributes(entry) == nullptr);
}

void test_multiline_text_view_tags_emoji_selection_and_cleanup() {
  constexpr uint32_t kNotes = 2u, kSpansRes = 501u;
  // "Bold 🚀\n漢 code"
  // "Bold" = bytes [0,4), chars [0,4)
  // " " = [4,5), char 4
  // "🚀" = [5,9), char 5
  // "\n" = [9,10), char 6
  // "漢" = [10,13), char 7
  // " " = [13,14), char 8
  // "code" = [14,18), chars [9,13)
  const std::string kText = "Bold \xF0\x9F\x9A\x80\n\xE6\xBC\xA2 code";
  const ti::TextInputSpan spans[2] = {
      ti::TextInputSpan{
          .start_byte = 0u,
          .end_byte = 4u,
          .color_rgba = h::rgba(200u, 30u, 30u, 255u),
          .font_weight = 700u,
      },
      ti::TextInputSpan{
          .start_byte = 14u,
          .end_byte = 18u,
          .background_rgba = h::rgba(30u, 40u, 50u, 255u),
          .flags = NV_TEXT_INPUT_SPAN_FLAG_MONOSPACE | NV_TEXT_INPUT_SPAN_FLAG_UNDERLINE,
      },
  };

  ScriptedApp app;
  auto& w = app.w;
  w.create(1u);
  w.create(kNotes);
  w.define_resource(kSpansRes, ti::kTextInputSpansKind, ti::encode_text_input_spans(spans));
  w.set_bool(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE, true);
  (void)w.set_str(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, kText);
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, kSpansRes);
  const uint32_t kids[] = {kNotes};
  w.set_children(1u, kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  GtkTextView* view = GTK_TEXT_VIEW(host.widget_for_node_id(kNotes));
  NV_CHECK(GTK_IS_TEXT_VIEW(view));
  GtkTextBuffer* buf = gtk_text_view_get_buffer(view);
  GtkTextTagTable* tag_table = gtk_text_buffer_get_tag_table(buf);
  NV_CHECK(gtk_text_tag_table_get_size(tag_table) == 2);

  // Verify char offset 1 ("o" in "Bold") carries weight=700 tag; char offset 5 ("🚀") has none;
  // char offset 10 ("o" in "code") carries monospace + underline tag.
  auto inspect_char = [&](int offset) {
    GtkTextIter it;
    gtk_text_buffer_get_iter_at_offset(buf, &it, offset);
    GSList* tags = gtk_text_iter_get_tags(&it);
    struct Info {
      int count = 0;
      int weight = 0;
      int underline = 0;
      std::string family;
    } info;
    for (GSList* n = tags; n != nullptr; n = n->next) {
      ++info.count;
      int w_val = 0, u_val = 0;
      gchar* fam = nullptr;
      g_object_get(n->data, "weight", &w_val, "underline", &u_val, "family", &fam, nullptr);
      if (w_val != 0) info.weight = w_val;
      if (u_val != 0) info.underline = u_val;
      if (fam != nullptr) {
        info.family = fam;
        g_free(fam);
      }
    }
    g_slist_free(tags);
    return info;
  };

  const auto c1 = inspect_char(1);
  NV_CHECK(c1.count == 1 && c1.weight == 700);
  NV_CHECK(inspect_char(5).count == 0);
  const auto c10 = inspect_char(10);
  NV_CHECK(c10.count == 1 && c10.family == "monospace" && c10.underline == PANGO_UNDERLINE_SINGLE);

  // Preserve cursor & selection across span update.
  GtkTextIter sel0, sel1;
  gtk_text_buffer_get_iter_at_offset(buf, &sel0, 2);
  gtk_text_buffer_get_iter_at_offset(buf, &sel1, 8);
  gtk_text_buffer_select_range(buf, &sel0, &sel1);

  const ti::TextInputSpan one_span[1] = {
      ti::TextInputSpan{.start_byte = 10u, .end_byte = 13u, .flags = NV_TEXT_INPUT_SPAN_FLAG_ITALIC}};
  w.define_resource(kSpansRes, ti::kTextInputSpansKind, ti::encode_text_input_spans(one_span));
  flush(host);
  GtkTextIter cur0, cur1;
  NV_CHECK(gtk_text_buffer_get_selection_bounds(buf, &cur0, &cur1));
  NV_CHECK(gtk_text_iter_get_offset(&cur0) == 2 && gtk_text_iter_get_offset(&cur1) == 8);
  NV_CHECK(gtk_text_tag_table_get_size(tag_table) == 1);  // old unused tags pruned cleanly!
  NV_CHECK(inspect_char(1).count == 0 && inspect_char(7).count == 1 && inspect_char(10).count == 0);

  // Removing spans clears all managed tags from both buffer and tag table.
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, 0u);
  flush(host);
  NV_CHECK(gtk_text_tag_table_get_size(tag_table) == 0);
  NV_CHECK(inspect_char(7).count == 0);
}

void test_key_down_prevent_default_and_ime_composing() {
  constexpr uint32_t kEntry = 2u, kNext = 3u;
  ScriptedApp app;
  auto& w = app.w;
  w.create(1u);
  w.create(kEntry);
  (void)w.set_str(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "hello");
  (void)w.set_bool(kEntry, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CAPTURES_TEXT_KEYS, true);
  w.set_events(kEntry, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               NV_INTERACTION_EVENT_SET_KEY_DOWN | NV_INTERACTION_EVENT_SET_KEY_UP);
  w.set_events(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_EVENTS_WORD,
               NV_TEXT_INPUT_EVENT_SET_CHANGE | NV_TEXT_INPUT_EVENT_SET_SUBMIT |
                   NV_TEXT_INPUT_EVENT_SET_COMPOSITION_START | NV_TEXT_INPUT_EVENT_SET_COMPOSITION_END);
  w.create(kNext);
  w.set_bool(kNext, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  const uint32_t kids[] = {kEntry, kNext};
  w.set_children(1u, kids);

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(host.set_focused_node(kEntry));

  // 1. Prevented Tab / Shift+Tab / Enter / Ctrl+Z return TRUE and keep focus + avoid submit.
  app.prevent_default_keys = true;
  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_Tab, 0u, static_cast<GdkModifierType>(0)));
  NV_CHECK(host.focused_node_id() == kEntry);
  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_ISO_Left_Tab, 0u, GDK_SHIFT_MASK));
  NV_CHECK(host.focused_node_id() == kEntry);
  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_Return, 0u, static_cast<GdkModifierType>(0)));
  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_z, 0u, GDK_CONTROL_MASK));
  const auto* last_kd = app.last(NV_INTERACTION_EVENT_KEY_DOWN);
  NV_CHECK(last_kd != nullptr && last_kd->key() == "z" &&
           (last_kd->ev.flags & (NV_EVENT_FLAG_IN_TEXT_INPUT | NV_EVENT_FLAG_MOD_CTRL)) ==
               (NV_EVENT_FLAG_IN_TEXT_INPUT | NV_EVENT_FLAG_MOD_CTRL));
  // Direct widget capture controller also honors prevent_default and passes IN_TEXT_INPUT.
  NV_CHECK(host.dispatch_native_text_key(kEntry, true, GDK_KEY_Return, 0u, static_cast<GdkModifierType>(0), false, nullptr));
  NV_CHECK(!host.dispatch_native_text_key(kEntry, false, GDK_KEY_Return, 0u, static_cast<GdkModifierType>(0), false, nullptr));

  // 2. While IME composition is active, keys are NEVER swallowed even when prevent_default is set.
  GtkIMContext* im = nv::text_input_gtk::im_context_for_node(host, kEntry);
  NV_CHECK(im != nullptr);
  g_signal_emit_by_name(im, "preedit-start");
  NV_CHECK(host.is_composing_node(kEntry));
  NV_CHECK(!host.handle_gdk_key(true, GDK_KEY_Return, 0u, static_cast<GdkModifierType>(0)));
  NV_CHECK(!host.dispatch_native_text_key(kEntry, true, GDK_KEY_Return, 0u, static_cast<GdkModifierType>(0), true, nullptr));
  g_signal_emit_by_name(im, "commit", "a");
  NV_CHECK(!host.is_composing_node(kEntry));

  // 3. Unprevented keys return FALSE for text editing and allow Tab traversal.
  app.prevent_default_keys = false;
  NV_CHECK(!host.handle_gdk_key(true, GDK_KEY_Return, 0u, static_cast<GdkModifierType>(0)));
  NV_CHECK(!host.dispatch_native_text_key(kEntry, true, GDK_KEY_z, 0u, GDK_CONTROL_MASK, false, nullptr));
  NV_CHECK(host.handle_gdk_key(true, GDK_KEY_Tab, 0u, static_cast<GdkModifierType>(0)));
  NV_CHECK(host.focused_node_id() == kNext);

  // 4. Disabled ancestor subtree suppresses key dispatch for focused child entry.
  NV_CHECK(host.set_focused_node(kEntry));
  w.set_bool(1u, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(host);
  app.events.clear();
  app.prevent_default_keys = true;
  NV_CHECK(!host.dispatch_native_text_key(kEntry, true, GDK_KEY_Return, 0u, static_cast<GdkModifierType>(0), false, nullptr));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_KEY_DOWN) == 0u);
  w.set_bool(1u, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, false);
  flush(host);
  NV_CHECK(host.dispatch_native_text_key(kEntry, true, GDK_KEY_Return, 0u, static_cast<GdkModifierType>(0), false, nullptr));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_KEY_DOWN) == 1u);
}

#endif  // NV_MOD_TEXT_INPUT

}  // namespace

void nv_test_gtk_text_input_spans() {
#if NV_MOD_TEXT_INPUT
  test_single_line_entry_spans_clamping_selection_and_password();
  test_multiline_text_view_tags_emoji_selection_and_cleanup();
  test_key_down_prevent_default_and_ime_composing();
#endif
}
