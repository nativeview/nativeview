// Core GTK host suite: the built-in counter app mirrored into widgets, Pango measurement feeding
// layout, O(changed) reconciliation, press dispatch, outbound events, props, resize, `cdylib`
// loading errors, state-preserving hot reload, app-state files, and (opt-in) the live Rust
// kitchen-sink `cdylib`.
#include "helpers.hpp"
#include <nv/gtk/internal.hpp>

#include <nv/host/bin_codec.hpp>
#include <nv/host/demo_counter_app.hpp>

#include <algorithm>
#include <cstring>
#include <filesystem>
#include <utility>
#include <vector>

namespace {

using namespace nv::gtk;
using namespace nv::gtk::test;
using nv::host::demo::CounterApp;

/// The measurer sees the node's whole typography: family, style, letter spacing, line height,
/// white-space, and max lines change Pango's answer exactly as they change the painted label.
struct GtkMeasureSpec {
  std::string_view font_family{};
  float font_size = 16.0f;
  uint16_t font_weight = 400u;
  uint8_t font_style = NV_FONT_STYLE_NORMAL;
  float letter_spacing = 0.0f;
  float line_height = 0.0f;
  uint8_t line_height_unit = NV_LINE_HEIGHT_AUTO;
  uint8_t white_space = NV_WHITE_SPACE_NORMAL;
  uint8_t word_break = NV_WORD_BREAK_NORMAL;
  uint8_t overflow_wrap = NV_OVERFLOW_WRAP_NORMAL;
  uint32_t max_lines = 0u;
};

NvIntrinsicSize measure_single(const NvGtkHost& host, std::string_view text, const GtkMeasureSpec& spec,
                                float max_w = std::numeric_limits<float>::infinity()) {
  NvTextRun run = nv::host::make_text_run(0u, static_cast<uint32_t>(text.size()), spec.font_size, spec.font_weight);
  run.font_style = spec.font_style;
  run.letter_spacing = spec.letter_spacing;
  run.line_height = spec.line_height;
  run.line_height_unit = spec.line_height_unit;
  run.font_family_len = static_cast<uint32_t>(spec.font_family.size());
  NvTextParagraphView pv = nv::host::make_single_run_paragraph(text, &run, spec.font_family);
  pv.white_space = spec.white_space;
  pv.word_break = spec.word_break;
  pv.overflow_wrap = spec.overflow_wrap;
  pv.max_lines = spec.max_lines;
  return host.measure_paragraph(pv, max_w);
}

void test_measure_typography(const NvGtkHost& host) {
  const auto with = [](auto edit) {
    GtkMeasureSpec s{};
    edit(s);
    return s;
  };
  constexpr std::string_view kNarrow = "iiiiiiiiiiiiiiii";
  const GtkMeasureSpec sans = with([](GtkMeasureSpec& s) { s.font_family = "sans-serif"; });
  const GtkMeasureSpec mono = with([](GtkMeasureSpec& s) { s.font_family = "monospace"; });
  // Monospace gives `i` a full cell: far wider than a proportional `i`.
  NV_CHECK(measure_single(host, kNarrow, mono).width > measure_single(host, kNarrow, sans).width * 1.5f);
  // Painter and measurer share one normalized list: entries trimmed of spaces / quotes, unsafe
  // bytes dropped, empties skipped.
  NV_CHECK(gtk_internal::font_family_list(" 'Fira Code' , \"x;}\" ,, monospace ") == "Fira Code,x,monospace");
  NV_CHECK(gtk_internal::font_family_list("").empty() && gtk_internal::font_family_list(" , ").empty());
  // CSS: one quoted string per family, unquoted generics as keywords (ASCII case-insensitive);
  // a quoted "serif" is a family name; Pango cannot name a family containing `,`: skipped.
  NV_CHECK(gtk_internal::font_family_css("'Fira Code', MonoSpace, \"serif\", \"A, B\", Inter") ==
            "\"Fira Code\", monospace, \"serif\", \"Inter\"");
  NV_CHECK(gtk_internal::font_family_list("\"A, B\", SANS-SERIF") == "sans-serif");
  // A family list falls back past unknown names exactly like the label's CSS.
  const GtkMeasureSpec listed = with([](GtkMeasureSpec& s) { s.font_family = "NoSuchFontNv, monospace"; });
  NV_CHECK(approx(measure_single(host, kNarrow, listed).width, measure_single(host, kNarrow, mono).width, 0.5));

  const std::string_view sentence = "Hello wrapping text that is long";
  const NvIntrinsicSize one_line = measure_single(host, sentence, sans);
  // `nowrap` / `pre` ignore the width (no extra lines); `normal` / `pre-wrap` wrap.
  for (const uint8_t ws : {uint8_t{NV_WHITE_SPACE_NO_WRAP}, uint8_t{NV_WHITE_SPACE_PRE}}) {
    GtkMeasureSpec s = sans;
    s.white_space = ws;
    const NvIntrinsicSize m = measure_single(host, sentence, s, 60.0f);
    NV_CHECK(m.width == one_line.width && m.height == one_line.height);
    NV_CHECK(measure_single(host, sentence, s, 0.0f).width == one_line.width);  // min-content too
  }
  const float longest_word = measure_single(host, "wrapping", sans).width;
  const NvIntrinsicSize wrapped = measure_single(host, sentence, sans, 60.0f);
  NV_CHECK(wrapped.width <= std::max(61.0f, longest_word) && wrapped.height > one_line.height * 2.0f);
  const NvIntrinsicSize min_content = measure_single(host, sentence, sans, 0.0f);
  NV_CHECK(min_content.width == longest_word && min_content.height > wrapped.height);
  NV_CHECK(measure_single(host, "Supercalifragilistic", sans, 30.0f).width >
            measure_single(host, "Super", sans).width);  // an over-long word overflows
  constexpr std::string_view kPhrase = "considerably long";
  const NvIntrinsicSize phrase_full = measure_single(host, kPhrase, sans);
  const float phrase_word = measure_single(host, "considerably", sans).width;
  GtkMeasureSpec break_word = sans;
  break_word.overflow_wrap = NV_OVERFLOW_WRAP_BREAK_WORD;
  NV_CHECK(measure_single(host, kPhrase, sans, 0.0f).width == phrase_word);
  NV_CHECK(measure_single(host, kPhrase, break_word, 0.0f).width == phrase_word);
  NV_CHECK(measure_single(host, "considerably", break_word, 30.0f).width < phrase_word);
  for (const auto& [word_break, overflow_wrap] :
       {std::pair{uint8_t{NV_WORD_BREAK_BREAK_ALL}, uint8_t{NV_OVERFLOW_WRAP_NORMAL}},
        std::pair{uint8_t{NV_WORD_BREAK_BREAK_WORD}, uint8_t{NV_OVERFLOW_WRAP_NORMAL}},
        std::pair{uint8_t{NV_WORD_BREAK_NORMAL}, uint8_t{NV_OVERFLOW_WRAP_ANYWHERE}}}) {
    GtkMeasureSpec s = sans;
    s.word_break = word_break;
    s.overflow_wrap = overflow_wrap;
    NV_CHECK(measure_single(host, kPhrase, s, 0.0f).width < phrase_word);
  }
  for (const uint8_t ws : {uint8_t{NV_WHITE_SPACE_NO_WRAP}, uint8_t{NV_WHITE_SPACE_PRE}}) {
    GtkMeasureSpec s = sans;
    s.white_space = ws;
    NV_CHECK(measure_single(host, kPhrase, s, 0.0f).width == phrase_full.width &&
              measure_single(host, kPhrase, s, 0.0f).height == phrase_full.height);
  }

  const GtkMeasureSpec spaced = with([](GtkMeasureSpec& s) { s.letter_spacing = 3.0f; });
  NV_CHECK(approx(measure_single(host, kNarrow, spaced).width - measure_single(host, kNarrow, GtkMeasureSpec{}).width,
                   3.0 * kNarrow.size(), 4.0));
  const GtkMeasureSpec tall = with([](GtkMeasureSpec& s) {
    s.line_height = 40.0f;
    s.line_height_unit = NV_LINE_HEIGHT_POINTS;
  });
  const GtkMeasureSpec tall_pct = with([](GtkMeasureSpec& s) {
    s.line_height = 250.0f;
    s.line_height_unit = NV_LINE_HEIGHT_PERCENT;
  });
  NV_CHECK(approx(measure_single(host, "a\nb", tall).height, 80.0, 2.0));
  NV_CHECK(approx(measure_single(host, "a\nb", tall_pct).height, 80.0, 2.0));
  const GtkMeasureSpec two_lines = with([](GtkMeasureSpec& s) {
    s.line_height = 40.0f;
    s.line_height_unit = NV_LINE_HEIGHT_POINTS;
    s.max_lines = 2u;
  });
  NV_CHECK(approx(measure_single(host, sentence, two_lines, 60.0f).height, 80.0, 2.0));
  NV_CHECK(measure_single(host, sentence, two_lines, 60.0f).width <= 61.0f);
  GtkMeasureSpec italic = sans;
  italic.font_style = NV_FONT_STYLE_ITALIC;
  NV_CHECK(measure_single(host, sentence, italic).width > one_line.width * 0.8f);
}

/// GTK's own natural size of `label` (its CSS, wrap, lines, ellipsize) at `for_width`, with the
/// host's size request lifted for the measurement.
std::pair<int, int> painted_size(GtkWidget* label, int for_width) {
  int req_w = -1, req_h = -1;
  gtk_widget_get_size_request(label, &req_w, &req_h);
  gtk_widget_set_size_request(label, -1, -1);
  int nat_w = 0, nat_h = 0;
  gtk_widget_measure(label, GTK_ORIENTATION_HORIZONTAL, -1, nullptr, &nat_w, nullptr, nullptr);
  gtk_widget_measure(label, GTK_ORIENTATION_VERTICAL, for_width, nullptr, &nat_h, nullptr, nullptr);
  gtk_widget_set_size_request(label, req_w, req_h);
  return {nat_w, nat_h};
}

/// End to end, measure == paint: the runtime hands each label's resolved typography to Pango,
/// and GTK, measuring the label it painted (its CSS, wrap, lines), agrees with the box the
/// runtime laid out: a `nowrap` label in a narrow column keeps one line at full width, a
/// monospace / letter-spaced / line-height label gets its own metrics, wrapping text wraps
/// inside the column, and `max_lines` caps it.
void test_runtime_measures_labels_with_their_typography() {
  NvGtkHost host(GtkHostConfig{.width = 400.0f, .height = 600.0f});
  GtkWidget* window = present(host, 400, 600);  // CSS applies to realized, styled widgets
  ScriptedApp app;
  constexpr uint32_t kColumn = 2u, kNoWrap = 3u, kMono = 4u, kSpaced = 5u, kTall = 6u, kWraps = 7u, kCapped = 8u;
  constexpr std::string_view kText = "Hello wrapping text that is long";
  namespace h = nv::host;
  auto& w = app.w;
  w.create(1u);
  w.create(kColumn);
  w.set(kColumn, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(90.0f));
  w.set(kColumn, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_ALIGN_ITEMS, NV_ALIGN_ITEMS_FLEX_START);
  for (const uint32_t id : {kNoWrap, kMono, kSpaced, kTall, kWraps, kCapped}) text_node(w, id, kText);
  const auto field = [&](uint32_t id, NvFieldSpec f, uint32_t v) { w.set(id, NV_TABLE_TYPOGRAPHY_DESC, f, v); };
  field(kNoWrap, NV_TABLE_TYPOGRAPHY_WHITE_SPACE, NV_WHITE_SPACE_NO_WRAP);
  field(kMono, NV_TABLE_TYPOGRAPHY_WHITE_SPACE, NV_WHITE_SPACE_PRE);
  field(kMono, NV_TABLE_TYPOGRAPHY_FONT_STYLE, NV_FONT_STYLE_ITALIC);
  (void)w.set_text_res(kMono, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_FAMILY, 901u, "NoSuchFontNv, monospace");
  field(kSpaced, NV_TABLE_TYPOGRAPHY_WHITE_SPACE, NV_WHITE_SPACE_NO_WRAP);
  (void)w.set_f32(kSpaced, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_LETTER_SPACING, 2.5f);
  field(kTall, NV_TABLE_TYPOGRAPHY_LINE_HEIGHT, h::length_percent(180.0f));
  field(kCapped, NV_TABLE_TYPOGRAPHY_MAX_LINES, 2u);
  field(kCapped, NV_TABLE_TYPOGRAPHY_LINE_HEIGHT, h::length_points(30.0f));
  const uint32_t kids[] = {kNoWrap, kMono, kSpaced, kTall, kWraps, kCapped};
  w.set_children(kColumn, kids);
  const uint32_t root_kids[] = {kColumn};
  w.set_children(1u, root_kids);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  flush(host);
  spin();

  for (const uint32_t id : {kNoWrap, kMono, kSpaced, kTall, kWraps, kCapped}) {
    GtkWidget* label = host.widget_for_node_id(id);
    const int laid_w = request_width(label), laid_h = request_height(label);
    const auto [painted_w, painted_h] = painted_size(label, laid_w);
    if (!approx(laid_h, painted_h, 1.0) || (id != kWraps && id != kCapped && id != kTall && !approx(laid_w, painted_w, 1.0))) {
      std::cerr << "node " << id << ": laid out " << laid_w << "x" << laid_h << ", painted " << painted_w << "x"
                << painted_h << "\n";
      NV_CHECK(false);
    }
  }
  const int line = request_height(host.widget_for_node_id(kNoWrap));
  NV_CHECK(request_width(host.widget_for_node_id(kNoWrap)) > 90);  // one line, overflowing the column
  NV_CHECK(request_width(host.widget_for_node_id(kMono)) > request_width(host.widget_for_node_id(kNoWrap)));
  NV_CHECK(request_width(host.widget_for_node_id(kSpaced)) > request_width(host.widget_for_node_id(kNoWrap)));
  NV_CHECK(request_width(host.widget_for_node_id(kWraps)) <= 90 && request_height(host.widget_for_node_id(kWraps)) > 2 * line);
  NV_CHECK(approx(request_height(host.widget_for_node_id(kCapped)), 60.0, 1.0));  // 2 lines × 30pt
  NV_CHECK(request_height(host.widget_for_node_id(kTall)) > request_height(host.widget_for_node_id(kWraps)));
  gtk_window_destroy(GTK_WINDOW(window));
}

void test_counter_widgets_measurement_and_events() {
  NvGtkHost host(GtkHostConfig{.surface_id = 7u, .width = 480.0f, .height = 360.0f});
  NV_CHECK(!host.is_loaded() && host.view_count() == 0u);
  NV_CHECK(host.root_widget() != nullptr && GTK_IS_FIXED(host.root_widget()));
  NV_CHECK(GTK_IS_OVERLAY(host.host_widget()));
  NV_CHECK(GTK_IS_SCROLLED_WINDOW(host.viewport_widget()));

  // Pango measurement: monotonic in size and weight, wraps under a width constraint.
  const auto sized = [](float sz, uint16_t weight = 400u) {
    GtkMeasureSpec s{};
    s.font_size = sz;
    s.font_weight = weight;
    return s;
  };
  const NvIntrinsicSize small = measure_single(host, "Hello NV", sized(16.0f));
  const NvIntrinsicSize big = measure_single(host, "Hello NV", sized(32.0f));
  const NvIntrinsicSize bold = measure_single(host, "Hello NV", sized(16.0f, 800u));
  const NvIntrinsicSize wrapped = measure_single(host, "Hello NV wrapping text", sized(16.0f), 40.0f);
  NV_CHECK(small.width > 0.0f && small.height > 0.0f);
  NV_CHECK(big.width > small.width * 1.5f && big.height > small.height);
  NV_CHECK(bold.width >= small.width);
  // Wraps at words; "wrapping" alone is wider than 40px and overflows rather than splitting.
  const float wrapping = measure_single(host, "wrapping", sized(16.0f)).width;
  NV_CHECK(wrapping > 41.0f && wrapped.width == wrapping && wrapped.height > small.height * 1.5f);
  NV_CHECK(measure_single(host, "", sized(16.0f)).width == 0.0f);
  // Multi-run Pango hit-testing resolves per-run NodeIds, skips HIDDEN runs, and misses trailing space.
  {
    const std::string_view multi = "Hello hidden World";
    NvTextRun runs[3] = {
        nv::host::make_text_run(0u, 6u, 16.0f, 400u),
        nv::host::make_text_run(6u, 7u, 16.0f, 400u),
        nv::host::make_text_run(13u, 5u, 16.0f, 700u),
    };
    runs[0].node_id = 10u;
    runs[1].node_id = 11u;
    runs[1].run_flags = NV_TEXT_RUN_FLAG_HIDDEN;
    runs[2].node_id = 12u;
    NvTextParagraphView pv{};
    pv.text = NvStrSlice{reinterpret_cast<const uint8_t*>(multi.data()), multi.size()};
    pv.runs = runs;
    pv.run_count = 3u;
    const NvIntrinsicSize sz = host.measure_paragraph(pv, 400.0f);
    NV_CHECK(sz.width > 0.0f && sz.height > 0.0f);
    const float mid_y = sz.height * 0.5f;
    NV_CHECK(host.hit_test_paragraph(pv, 400.0f, 4.0f, mid_y) == 10u);
    NV_CHECK(host.hit_test_paragraph(pv, 400.0f, sz.width * 0.5f, mid_y) == 0u);  // HIDDEN run
    NV_CHECK(host.hit_test_paragraph(pv, 400.0f, sz.width - 4.0f, mid_y) == 12u);
    NV_CHECK(host.hit_test_paragraph(pv, 400.0f, sz.width + 40.0f, mid_y) == 0u);  // trailing whitespace
  }
  test_measure_typography(host);

  std::vector<int64_t> counts;
  host.set_event_callback([&counts](NvEventBatch batch) {
    for (const NvEvent& ev : nv::host::batch_events(batch)) {
      if (!nv::host::is_custom_event(ev) || nv::host::event_custom_name(ev, batch) != CounterApp::kCountEventName) {
        continue;
      }
      nv::host::BinReader reader(nv::host::event_custom_data(ev, batch));
      const int64_t value = reader.read_i64();
      if (reader.ok()) counts.push_back(value);
    }
  });

  NV_CHECK(host.attach_interface(&CounterApp::get_interface));
  NV_CHECK(host.is_loaded() && host.view_count() == 5u);
  GtkWidget* column = host.widget_for_node_id(CounterApp::kColumn);
  GtkWidget* title = host.widget_for_node_id(CounterApp::kTitle);
  GtkWidget* inc = host.widget_for_node_id(CounterApp::kIncrement);
  GtkWidget* count = host.widget_for_node_id(CounterApp::kCount);
  NV_CHECK(column != nullptr && gtk_internal::is_paint_fixed(column) && !GTK_IS_FIXED(column));
  NV_CHECK(gtk_widget_get_parent(column) == host.root_widget());
  NV_CHECK(gtk_widget_get_parent(title) == column && gtk_widget_get_parent(count) == column);
  NV_CHECK(label_text(title) == "NV native host" && label_text(count) == "Count: 0");
  NV_CHECK(host.widget_for_node_id(1u) == host.root_widget());
  NV_CHECK(host.widget_for_node_id(99u) == nullptr);

  // Children in scene order (paint order).
  std::vector<GtkWidget*> order;
  for (GtkWidget* c = gtk_widget_get_first_child(column); c != nullptr; c = gtk_widget_get_next_sibling(c)) {
    order.push_back(c);
  }
  NV_CHECK((order == std::vector<GtkWidget*>{title, inc, count, host.widget_for_node_id(CounterApp::kReset)}));

  // The runtime laid out text with Pango: the title's width is its measured width.
  const NvIntrinsicSize title_size = measure_single(host, "NV native host", sized(22.0f));
  NV_CHECK(approx(request_width(title), title_size.width, 2.0));
  // Column fills the surface; its padding offsets the first child.
  NV_CHECK(request_width(column) == 480);
  const auto [tx, ty] = child_position(column, title);
  NV_CHECK(approx(tx, 24.0, 0.5) && approx(ty, 24.0, 0.5));
  const auto [cx, cy] = child_position(column, count);
  NV_CHECK(approx(cx, 24.0, 0.5) && cy > ty + 40.0f);  // below title + button

  // Styles: button background + inherited white text; a11y roles.
  NV_CHECK(host.active_css().find("rgba(37, 99, 235, 1)") != std::string::npos);
  NV_CHECK(gtk_accessible_get_accessible_role(GTK_ACCESSIBLE(inc)) == GTK_ACCESSIBLE_ROLE_BUTTON);
  NV_CHECK(gtk_accessible_get_accessible_role(GTK_ACCESSIBLE(title)) == GTK_ACCESSIBLE_ROLE_HEADING);
  NV_CHECK(gtk_widget_get_can_target(inc) && !gtk_widget_get_can_target(count));  // text buttons take clicks
  const auto inc_sem = host.accessibility_info_for_node_id(CounterApp::kIncrement);
  NV_CHECK(inc_sem && inc_sem->label == "Increment" && inc_sem->role == GTK_ACCESSIBLE_ROLE_BUTTON);

  // Press -> app -> new frame: only the changed label is reconciled.
  const uint64_t before = host.reconcile_update_count();
  NV_CHECK(host.simulate_press(CounterApp::kIncrement, 4.0f, 4.0f));
  NV_CHECK(label_text(count) == "Count: 1");
  NV_CHECK(host.widget_for_node_id(CounterApp::kCount) == count);  // retained, not recreated
  const uint64_t delta = host.reconcile_update_count() - before;
  NV_CHECK(delta >= 1u && delta <= 3u);
  NV_CHECK(host.simulate_press(CounterApp::kIncrement));
  NV_CHECK(!host.simulate_press(CounterApp::kTitle));  // not subscribed: no change
  NV_CHECK(label_text(count) == "Count: 2");
  NV_CHECK((counts == std::vector<int64_t>{1, 2}));
  NV_CHECK(host.pump() == 0u);  // idle frame: nothing to reconcile

  // Component props.
  const std::string retitle = "Retitled";
  NvMapEntry prop{};
  prop.key = NvStrSlice{reinterpret_cast<const uint8_t*>("title"), 5u};
  prop.value.tag = NV_VAL_STR;
  prop.value.data.str_val = NvStrSlice{reinterpret_cast<const uint8_t*>(retitle.data()), retitle.size()};
  NV_CHECK(host.apply_props(std::span<const NvMapEntry>(&prop, 1u)));
  NV_CHECK(label_text(title) == "Retitled");
  // The demo has no templates: a hot patch is a no-op, not a failure mode.
  const uint8_t bogus_patch[] = {1, 2, 3};
  NV_CHECK(!host.apply_hot_patch(bogus_patch));
  NV_CHECK(label_text(count) == "Count: 2");

  // Resize relayouts retained widgets in place.
  host.set_surface_size(600.0f, 300.0f, 2.0f);
  NV_CHECK(request_width(column) == 600 && host.widget_for_node_id(CounterApp::kColumn) == column);
}

void test_modules_hot_reload_and_state() {
  NvGtkHost host;
  nv::host::ModuleError err = nv::host::ModuleError::None;
  std::string msg;
  NV_CHECK(!host.load_dylib("", &err, &msg) && err == nv::host::ModuleError::Open);
  NV_CHECK(!host.load_dylib("/nonexistent/libnope.so", &err, &msg) && err == nv::host::ModuleError::Open);
  NV_CHECK(!host.load_dylib(NV_TEST_NO_ENTRY_MODULE, &err, &msg) && err == nv::host::ModuleError::MissingEntry);
  NV_CHECK(!host.load_dylib(NV_TEST_NO_SURFACE_MODULE, &err, &msg) && err == nv::host::ModuleError::MissingSurface);
  NV_CHECK(!host.load_dylib(NV_TEST_PARTIAL_SURFACE_MODULE, &err, &msg) &&
            err == nv::host::ModuleError::MissingSurface);
  NV_CHECK(!host.is_loaded() && host.view_count() == 0u);

  // The dev loop: one app path, rebuilt in place between reloads.
  const ScratchDir scratch("nv-gtk-app-files");
  const std::filesystem::path& dir = scratch.path();
  const std::string app_path =
      (dir / ("app" + std::filesystem::path(NV_TEST_COUNTER_MODULE).extension().string())).string();
  const auto build = [&](const char* fixture) {
    std::filesystem::copy_file(fixture, app_path, std::filesystem::copy_options::overwrite_existing);
  };
  build(NV_TEST_COUNTER_MODULE);
  NV_CHECK(host.load_dylib(app_path, &err, &msg));
  NV_CHECK(host.is_loaded() && host.view_count() == 5u);
  NV_CHECK(host.simulate_press(CounterApp::kIncrement));
  NV_CHECK(host.simulate_press(CounterApp::kIncrement));
  NV_CHECK(label_text(host.widget_for_node_id(CounterApp::kCount)) == "Count: 2");

  // A failed reload keeps the running app.
  NV_CHECK(!host.reload_dylib(NV_TEST_NO_SURFACE_MODULE, &err, &msg));
  NV_CHECK(host.simulate_press(CounterApp::kIncrement));
  NV_CHECK(label_text(host.widget_for_node_id(CounterApp::kCount)) == "Count: 3");
  // Reloading the rebuilt file runs its NEW code (a press counts 2) and carries the state.
  GtkWidget* const count_label = host.widget_for_node_id(CounterApp::kCount);
  build(NV_TEST_COUNTER_DOUBLE_MODULE);
  NV_CHECK(host.reload_dylib(app_path, &err, &msg));
  NV_CHECK(label_text(host.widget_for_node_id(CounterApp::kCount)) == "Count: 3");
  NV_CHECK(host.widget_for_node_id(CounterApp::kCount) == count_label);  // widgets survive the reload
  NV_CHECK(host.simulate_press(CounterApp::kIncrement));
  NV_CHECK(label_text(host.widget_for_node_id(CounterApp::kCount)) == "Count: 5");
  NV_CHECK(host.view_count() == 5u);

  // App-state file (runtime `StateFile`): save, mutate, restore; other schema / missing refuse;
  // clearing is a cold start.
  const std::string path = (dir / "state.nvstate").string();
  NV_CHECK(host.save_state(path, 4u));
  NV_CHECK(host.simulate_press(CounterApp::kReset));
  NV_CHECK(label_text(host.widget_for_node_id(CounterApp::kCount)) == "Count: 0");
  NV_CHECK(!host.restore_state(path, 3u));  // newer file: kept
  NV_CHECK(!host.restore_state(path + ".missing", 4u));
  NV_CHECK(host.restore_state(path, 4u));
  NV_CHECK(label_text(host.widget_for_node_id(CounterApp::kCount)) == "Count: 5");
  NV_CHECK(host.clear_state(path) && !std::filesystem::exists(path) && !host.restore_state(path, 4u));

  // Switching apps drops the previous app's views.
  ScriptedApp app;
  app.w.create(1u);
  text_node(app.w, 2u, "scripted");
  const uint32_t kids[] = {2u};
  app.w.set_children(1u, kids);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(host.view_count() == 1u && label_text(host.widget_for_node_id(2u)) == "scripted");
  NV_CHECK(host.widget_for_node_id(CounterApp::kCount) == nullptr);
}

/// Live Rust kitchen-sink `cdylib` (opt-in via `NV_TEST_KITCHEN_SINK_DYLIB`): mirrors the real
/// app into widgets, measures every label, presses its counter buttons, and hot-reloads in place
/// keeping state.
void test_live_kitchen_sink_if_configured() {
  const char* path = std::getenv("NV_TEST_KITCHEN_SINK_DYLIB");
  if (path == nullptr || *path == '\0') return;
  NvGtkHost host(GtkHostConfig{.surface_id = 1u, .width = 1280.0f, .height = 800.0f});
  nv::host::ModuleError err = nv::host::ModuleError::None;
  std::string msg;
  NV_CHECK(host.load_dylib(path, &err, &msg) && err == nv::host::ModuleError::None);
  NV_CHECK(host.is_loaded() && host.view_count() > 10u);

  std::vector<GtkWidget*> labels;
  const auto collect = [&](auto& self, GtkWidget* w) -> void {
    if (!gtk_widget_get_visible(w)) return;
    if (GTK_IS_LABEL(w)) labels.push_back(w);
    for (GtkWidget* c = gtk_widget_get_first_child(w); c != nullptr; c = gtk_widget_get_next_sibling(c)) self(self, c);
  };
  const auto find_label = [&](std::string_view text) -> GtkWidget* {
    labels.clear();
    collect(collect, host.root_widget());
    for (GtkWidget* l : labels) {
      if (label_text(l) == text) return l;
    }
    return nullptr;
  };
  // The nearest ancestor view (or the label itself) subscribed to presses.
  const auto pressable = [](GtkWidget* w) -> uint32_t {
    for (; w != nullptr; w = gtk_widget_get_parent(w)) {
      const auto* v = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(w), kViewKey));
      if (v != nullptr && v->wants_press) return v->id;
    }
    return 0u;
  };

  NV_CHECK(find_label("NV Kitchen Sink") != nullptr && find_label("Count: 0") != nullptr);
  size_t measured = 0u;
  for (GtkWidget* l : labels) {
    // Our text views only (not GTK-internal labels such as an entry's placeholder), and only
    // effectively visible ones: a `display: none` ancestor (e.g. the `show_on`-hidden mobile nav at
    // desktop width) hides its subtree through its own widget, not each descendant's flag.
    if (g_object_get_data(G_OBJECT(l), kViewKey) == nullptr || !gtk_widget_is_visible(l) ||
        label_text(l).empty()) {
      continue;
    }
    NV_CHECK(request_width(l) > 0 && request_height(l) >= 10);  // Pango-measured layout
    ++measured;
  }
  NV_CHECK(measured > 10u);
  const uint32_t inc = pressable(find_label("Increment +"));
  const uint32_t reset = pressable(find_label("Reset"));
  NV_CHECK(inc != 0u && reset != 0u && inc != reset);
  NV_CHECK(host.simulate_press(inc) && find_label("Count: 1") != nullptr);
  NV_CHECK(host.simulate_press(inc) && find_label("Count: 2") != nullptr);
  NV_CHECK(host.simulate_press(reset) && find_label("Count: 0") != nullptr);
  for (int i = 0; i < 3; ++i) NV_CHECK(host.simulate_press(inc));
  NV_CHECK(find_label("Count: 3") != nullptr);

  const size_t views = host.view_count();
  NV_CHECK(host.reload_dylib(path, &err, &msg));
  NV_CHECK(find_label("Count: 3") != nullptr && host.view_count() == views);
}

void test_display_corners_push_and_dedup() {
  NvGtkHost host(GtkHostConfig{.width = 400.0f, .height = 300.0f});
  struct Capture {
    int count = 0;
    uint32_t last_svc = 0u;
    uint32_t last_ev = 0u;
    std::vector<uint8_t> last_payload;
  } cap;
  auto on_event = [](void* ctx, NvHostServiceId svc, uint32_t ev, uint32_t, NvOwnedBuf payload) {
    auto* c = static_cast<Capture*>(ctx);
    ++c->count;
    c->last_svc = svc;
    c->last_ev = ev;
    c->last_payload.assign(payload.ptr, payload.ptr + payload.len);
    if (payload.release != nullptr) payload.release(payload.release_ctx);
  };
  NV_CHECK(host.session().runtime().set_host_event_callback(on_event, &cap) == NV_RUNTIME_OK);

  // Initial zero matches default latch: deduplicated.
  NV_CHECK(!host.set_display_corners(NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u}));
  NV_CHECK(cap.count == 0);

  // Explicit push delivers exact 20-byte LE payload on NV_SERVICE_WINDOW and deduplicates repeats.
  NV_CHECK(host.set_display_corners(NvDisplayCornerRadii{0.0f, 0.0f, 12.0f, 12.0f, 0u}));
  NV_CHECK(cap.count == 1 && cap.last_svc == NV_SERVICE_WINDOW && cap.last_ev == NV_EVENT_WINDOW_DISPLAY_CORNERS &&
           cap.last_payload.size() == NV_WINDOW_DISPLAY_CORNERS_BYTES);
  float tl = 0.0f, tr = 0.0f, br = 0.0f, bl = 0.0f;
  uint32_t cont = 99u;
  std::memcpy(&tl, cap.last_payload.data() + 0u, 4u);
  std::memcpy(&tr, cap.last_payload.data() + 4u, 4u);
  std::memcpy(&br, cap.last_payload.data() + 8u, 4u);
  std::memcpy(&bl, cap.last_payload.data() + 12u, 4u);
  std::memcpy(&cont, cap.last_payload.data() + 16u, 4u);
  NV_CHECK(tl == 0.0f && tr == 0.0f && br == 12.0f && bl == 12.0f && cont == 0u);
  NV_CHECK(!host.set_display_corners(NvDisplayCornerRadii{0.0f, 0.0f, 12.0f, 12.0f, 0u}));
  NV_CHECK(cap.count == 1);

  const auto read_corners = [&]() {
    std::memcpy(&tl, cap.last_payload.data() + 0u, 4u);
    std::memcpy(&tr, cap.last_payload.data() + 4u, 4u);
    std::memcpy(&br, cap.last_payload.data() + 8u, 4u);
    std::memcpy(&bl, cap.last_payload.data() + 12u, 4u);
    std::memcpy(&cont, cap.last_payload.data() + 16u, 4u);
  };

  // Non-CSD (X11/SSD/tiling WM) decorated GtkWindow must emit all-zero corners.
  GtkWidget* window = gtk_window_new();
  gtk_window_set_decorated(GTK_WINDOW(window), TRUE);
  gtk_widget_remove_css_class(window, "csd");
  gtk_window_set_default_size(GTK_WINDOW(window), 400, 300);
  host.attach_window_resize(GTK_WINDOW(window));
  read_corners();
  NV_CHECK(cap.count == 2 && tl == 0.0f && tr == 0.0f && br == 0.0f && bl == 0.0f && cont == 0u);
  NV_CHECK(!host.sync_window_display_corners());

  // Decorated CSD window emits bottom-only 12 px corners pre-layout (automatic header bar masks top).
  gtk_widget_add_css_class(window, "csd");
  NV_CHECK(host.sync_window_display_corners());
  read_corners();
  NV_CHECK(cap.count == 3 && tl == 0.0f && tr == 0.0f && br == 12.0f && bl == 12.0f && cont == 0u);
  NV_CHECK(!host.sync_window_display_corners());

  // `notify::decorated` automatically syncs corners on toggle without manual re-sync calls.
  gtk_window_set_decorated(GTK_WINDOW(window), FALSE);
  read_corners();
  NV_CHECK(cap.count == 4 && tl == 0.0f && tr == 0.0f && br == 0.0f && bl == 0.0f && cont == 0u);
  NV_CHECK(!host.sync_window_display_corners());
  gtk_widget_add_css_class(window, "csd");
  gtk_window_set_decorated(GTK_WINDOW(window), TRUE);
  read_corners();
  NV_CHECK(cap.count == 5 && tl == 0.0f && tr == 0.0f && br == 12.0f && bl == 12.0f && cont == 0u);
  gtk_window_destroy(GTK_WINDOW(window));

  NV_CHECK(host.session().runtime().clear_host_event_callback() == NV_RUNTIME_OK);
}

}  // namespace

void nv_test_gtk_a11y_and_media();
void nv_test_gtk_canvas_scroll_and_pair();
void nv_test_gtk_box_shadow();
void nv_test_gtk_svg();
void nv_test_gtk_components();
void nv_test_gtk_button();
void nv_test_gtk_toggle_progress();
void nv_test_gtk_checkbox_slider();
void nv_test_gtk_select_date_picker();
void nv_test_gtk_segmented_color_picker();
void nv_test_gtk_time_picker_stepper();
void nv_test_gtk_leaf_measure_pointer_parity();
void nv_test_gtk_input_parity();
void nv_test_gtk_press_focus();
void nv_test_gtk_text_input_spans();
void nv_test_gtk_text_input_selection();
void nv_test_gtk_top_layer();
void nv_test_gtk_window_manager();
void nv_test_gtk_reconcile();
void nv_test_gtk_direct_modules();
void nv_test_gtk_webview_video();
void nv_test_gtk_desktop_menu();
void nv_test_gtk_conformance();

int main(int argc, char** argv) {
  gtk_init();
  if (argc == 3 && std::string_view(argv[1]) == "--only" && std::string_view(argv[2]) == "components") {
    nv_test_gtk_components();
    nv_test_gtk_button();
    nv_test_gtk_toggle_progress();
    nv_test_gtk_checkbox_slider();
    nv_test_gtk_select_date_picker();
    nv_test_gtk_segmented_color_picker();
    nv_test_gtk_time_picker_stepper();
    nv_test_gtk_leaf_measure_pointer_parity();
    std::cout << "nv_gtk_shell_test (--only components): ok\n";
    return 0;
  }
  if (argc == 3 && std::string_view(argv[1]) == "--only" && std::string_view(argv[2]) == "direct_modules") {
    nv_test_gtk_direct_modules();
    std::cout << "nv_gtk_shell_test (--only direct_modules): ok\n";
    return 0;
  }
  if (argc == 3 && std::string_view(argv[1]) == "--only" && std::string_view(argv[2]) == "text_input_spans") {
    nv_test_gtk_text_input_spans();
    nv_test_gtk_text_input_selection();
    std::cout << "nv_gtk_shell_test (--only text_input_spans): ok\n";
    return 0;
  }
  if (argc == 3 && std::string_view(argv[1]) == "--only" && std::string_view(argv[2]) == "press_focus") {
    nv_test_gtk_press_focus();
    std::cout << "nv_gtk_shell_test (--only press_focus): ok\n";
    return 0;
  }
  if (argc == 3 && std::string_view(argv[1]) == "--only" && std::string_view(argv[2]) == "shadows") {
    nv_test_gtk_box_shadow();
    std::cout << "nv_gtk_shell_test (--only shadows): ok\n";
    return 0;
  }
  if (argc == 3 && std::string_view(argv[1]) == "--only" && std::string_view(argv[2]) == "reconcile") {
    nv_test_gtk_reconcile();
    std::cout << "nv_gtk_shell_test (--only reconcile): ok\n";
    return 0;
  }
  test_counter_widgets_measurement_and_events();
  test_runtime_measures_labels_with_their_typography();
  test_modules_hot_reload_and_state();
  test_live_kitchen_sink_if_configured();
  test_display_corners_push_and_dedup();
  nv_test_gtk_a11y_and_media();
  nv_test_gtk_canvas_scroll_and_pair();
  nv_test_gtk_box_shadow();
  nv_test_gtk_svg();
  nv_test_gtk_components();
  nv_test_gtk_button();
  nv_test_gtk_toggle_progress();
  nv_test_gtk_checkbox_slider();
  nv_test_gtk_select_date_picker();
  nv_test_gtk_segmented_color_picker();
  nv_test_gtk_time_picker_stepper();
  nv_test_gtk_leaf_measure_pointer_parity();
  nv_test_gtk_input_parity();
  nv_test_gtk_press_focus();
  nv_test_gtk_text_input_spans();
  nv_test_gtk_text_input_selection();
  nv_test_gtk_top_layer();
  nv_test_gtk_window_manager();
  nv_test_gtk_reconcile();
  nv_test_gtk_direct_modules();
  nv_test_gtk_webview_video();
  nv_test_gtk_desktop_menu();
  nv_test_gtk_conformance();
  std::cout << "nv_gtk_shell_test: ok\n";
  return 0;
}
