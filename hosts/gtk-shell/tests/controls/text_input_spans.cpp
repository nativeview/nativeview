// GTK4 `nv.res.text_input_spans` tests: single-line `GtkEntry` `PangoAttrList`, multiline
// `GtkTextView`/`GtkTextBuffer` managed `GtkTextTag`s, multibyte UTF-8/emoji clamping,
// cursor/selection preservation, in-place resource updates, password suppression, and clearing.
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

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

void test_text_input_selection_entry_and_text_view() {
  constexpr uint32_t kEntry = 2u, kNotes = 3u, kQuiet = 4u;
  // "Hi 🚀 code": "Hi " = [0,3) chars 0..3, "🚀" = [3,7) char 3..4, " " = [7,8) char 4..5, "code" = [8,12) chars 5..9.
  const std::string kSingle = "Hi \xF0\x9F\x9A\x80 code";
  // "Bold 🚀\n漢 code": "Bold "=[0,5) chars 0..5, "🚀"=[5,9) char 5..6, "\n"=[9,10) char 6..7,
  // "漢"=[10,13) char 7..8, " "=[13,14) char 8..9, "code"=[14,18) chars 9..13.
  const std::string kMulti = "Bold \xF0\x9F\x9A\x80\n\xE6\xBC\xA2 code";

  ScriptedApp app;
  auto& w = app.w;
  w.create(1u);

  w.create(kEntry);
  (void)w.set_str(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, kSingle);
  w.set_events(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_EVENTS_WORD,
               NV_TEXT_INPUT_EVENT_SET_CHANGE | NV_TEXT_INPUT_EVENT_SET_SELECTION_CHANGE);

  w.create(kNotes);
  w.set_bool(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE, true);
  (void)w.set_str(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, kMulti);
  w.set_events(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_EVENTS_WORD,
               NV_TEXT_INPUT_EVENT_SET_CHANGE | NV_TEXT_INPUT_EVENT_SET_SELECTION_CHANGE);

  w.create(kQuiet);
  (void)w.set_str(kQuiet, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "silent");
  w.set_events(kQuiet, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_EVENTS_WORD, NV_TEXT_INPUT_EVENT_SET_CHANGE);

  const uint32_t kids[] = {kEntry, kNotes, kQuiet};
  w.set_children(1u, kids);

  app.on_event = [](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (ti::is_text_input_event(e.ev, NV_TEXT_INPUT_EVENT_CHANGE)) {
      (void)a.w.set_str(e.ev.node, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, e.text);
    }
  };

  NvGtkHost host;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  GtkEntry* entry = GTK_ENTRY(host.widget_for_node_id(kEntry));
  GtkTextView* view = GTK_TEXT_VIEW(host.widget_for_node_id(kNotes));
  GtkEntry* quiet = GTK_ENTRY(host.widget_for_node_id(kQuiet));
  NV_CHECK(GTK_IS_ENTRY(entry) && GTK_IS_TEXT_VIEW(view) && GTK_IS_ENTRY(quiet));
  GtkTextBuffer* buf = gtk_text_view_get_buffer(view);

  const auto read_entry_pos = [](GtkEntry* e) -> std::pair<int, int> {
    int bound = -1, cursor = -1;
    g_object_get(G_OBJECT(e), "selection-bound", &bound, "cursor-position", &cursor, nullptr);
    return {bound, cursor};
  };

  // 1. Controlled `selection_gen` on `GtkEntry`: through emoji, backward & mid-emoji clamp, zero echo.
  // (GTK4 `gtk_editable_select_region` normalizes programmatic ranges to `[min, max]`.)
  app.events.clear();
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, 0u);
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, 7u);
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 1u);
  flush(host);
  int es0 = -1, es1 = -1;
  NV_CHECK(gtk_editable_get_selection_bounds(GTK_EDITABLE(entry), &es0, &es1));
  NV_CHECK(es0 == 0 && es1 == 4);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kEntry) == 0u);

  // Backward selection: anchor=12 (char 9), focus=3 (char 3) -> bounds [3, 9].
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, 12u);
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, 3u);
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 2u);
  flush(host);
  NV_CHECK(gtk_editable_get_selection_bounds(GTK_EDITABLE(entry), &es0, &es1));
  NV_CHECK(es0 == 3 && es1 == 9);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kEntry) == 0u);

  // 2. Mid-emoji byte clamp `(5, 99)` -> `(3, 12)` (chars [3, 9]), zero echo.
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, 5u);
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, 99u);
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 3u);
  flush(host);
  NV_CHECK(gtk_editable_get_selection_bounds(GTK_EDITABLE(entry), &es0, &es1));
  NV_CHECK(es0 == 3 && es1 == 9);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kEntry) == 0u);

  // 2b. Collapsed caret `(7, 7)` (char 4, after 🚀), zero echo.
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, 7u);
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, 7u);
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 4u);
  flush(host);
  auto [eb_col, ec_col] = read_entry_pos(entry);
  NV_CHECK(eb_col == 4 && ec_col == 4);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kEntry) == 0u);

  // 3. User caret/selection change on `GtkEntry` emits directional `SelectionChange` in UTF-8 bytes.
  // GTK4 `select_region(3, 5)` sets cursor=3 (byte 3), bound=5 (byte 8) -> anchor=8, focus=3.
  gtk_editable_select_region(GTK_EDITABLE(entry), 3, 5);
  const auto* sel_ev = app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE);
  NV_CHECK(sel_ev != nullptr && sel_ev->ev.node == kEntry);
  NV_CHECK(sel_ev->ev.payload[0] == 8u && sel_ev->ev.payload[1] == 3u &&
           sel_ev->ev.payload[2] == ti::kTextInputEventSelectionPresent);
  // Repeating identical selection is deduplicated.
  const size_t sc_before = app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kEntry);
  gtk_editable_select_region(GTK_EDITABLE(entry), 3, 5);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kEntry) == sc_before);

  // 4. Non-listening entry emits zero `SelectionChange`.
  gtk_editable_select_region(GTK_EDITABLE(quiet), 1, 4);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kQuiet) == 0u);

  // 5. User edit on `GtkEntry` (`insert_text` + `set_position`, matching `gtk_text_enter_text`):
  // `Change` attaches inline selection payload and caret advance updates `SelectionChange` to byte 13.
  gtk_editable_set_position(GTK_EDITABLE(entry), 9);
  int pos = 9;
  gtk_editable_insert_text(GTK_EDITABLE(entry), "!", 1, &pos);
  gtk_editable_set_position(GTK_EDITABLE(entry), pos);
  const auto* ch_ev = app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE);
  NV_CHECK(ch_ev != nullptr && ch_ev->ev.node == kEntry && ch_ev->text == (kSingle + "!"));
  NV_CHECK(ch_ev->ev.payload[2] == ti::kTextInputEventSelectionPresent);
  const auto* post_sel = app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE);
  NV_CHECK(post_sel != nullptr && post_sel->ev.node == kEntry);
  NV_CHECK(post_sel->ev.payload[0] == 13u && post_sel->ev.payload[1] == 13u &&
           post_sel->ev.payload[2] == ti::kTextInputEventSelectionPresent);

  // 6. Multiline `GtkTextView`: controlled directional forward & backward selection_gen, zero echo.
  app.events.clear();
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, 14u);  // backward: anchor=14 (char 9)
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, 5u);     // focus=5 (char 5, before 🚀)
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 1u);
  flush(host);
  GtkTextIter ins_it, bnd_it;
  gtk_text_buffer_get_iter_at_mark(buf, &ins_it, gtk_text_buffer_get_insert(buf));
  gtk_text_buffer_get_iter_at_mark(buf, &bnd_it, gtk_text_buffer_get_selection_bound(buf));
  NV_CHECK(gtk_text_iter_get_offset(&bnd_it) == 9 && gtk_text_iter_get_offset(&ins_it) == 5);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kNotes) == 0u);

  // 7. User `gtk_text_buffer_select_range` emits directional `SelectionChange` in UTF-8 bytes.
  GtkTextIter u_ins, u_bnd;
  gtk_text_buffer_get_iter_at_offset(buf, &u_bnd, 5);   // byte 5 (🚀)
  gtk_text_buffer_get_iter_at_offset(buf, &u_ins, 8);   // byte 13 (after 漢)
  gtk_text_buffer_select_range(buf, &u_ins, &u_bnd);
  const auto* m_sel = app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE);
  NV_CHECK(m_sel != nullptr && m_sel->ev.node == kNotes);
  NV_CHECK(m_sel->ev.payload[0] == 5u && m_sel->ev.payload[1] == 13u &&
           m_sel->ev.payload[2] == ti::kTextInputEventSelectionPresent);

  // 7b. User edit on `GtkTextBuffer` attaches exact post-edit caret atomically on `Change`.
  GtkTextIter end_it;
  gtk_text_buffer_get_end_iter(buf, &end_it);
  gtk_text_buffer_place_cursor(buf, &end_it);
  gtk_text_buffer_insert_at_cursor(buf, "!", 1);
  const auto* m_ch = app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE);
  NV_CHECK(m_ch != nullptr && m_ch->ev.node == kNotes && m_ch->text == (kMulti + "!"));
  NV_CHECK(m_ch->ev.payload[0] == 19u && m_ch->ev.payload[1] == 19u &&
           m_ch->ev.payload[2] == ti::kTextInputEventSelectionPresent);

  // 8. Atomic `value` + `value_gen` + `selection_gen` applies selection AFTER value sync.
  app.events.clear();
  (void)w.set_str(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "ab\xF0\x9F\x9A\x80" "cd");
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE_GEN, 1u);
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, 2u);
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, 6u);
  w.set(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 2u);
  flush(host);
  gtk_text_buffer_get_iter_at_mark(buf, &ins_it, gtk_text_buffer_get_insert(buf));
  gtk_text_buffer_get_iter_at_mark(buf, &bnd_it, gtk_text_buffer_get_selection_bound(buf));
  NV_CHECK(gtk_text_iter_get_offset(&bnd_it) == 2 && gtk_text_iter_get_offset(&ins_it) == 3);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE, kNotes) == 0u);
}

#endif  // NV_MOD_TEXT_INPUT

}  // namespace

void nv_test_gtk_text_input_spans() {
#if NV_MOD_TEXT_INPUT
  test_single_line_entry_spans_clamping_selection_and_password();
  test_multiline_text_view_tags_emoji_selection_and_cleanup();
  test_text_input_selection_entry_and_text_view();
#endif
}
