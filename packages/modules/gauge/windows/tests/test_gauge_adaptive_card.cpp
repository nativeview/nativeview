// Tests for `packages/modules/gauge/windows` (Adaptive Cards 1.5 `Gauge` emitter).
#include <array>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <limits>
#include <string>
#include <string_view>
#include <vector>

#include <nve/gauge/windows/adaptive_card.hpp>

namespace {

int g_failures = 0;
#define CHECK(cond)                                                               \
  do {                                                                            \
    if (!(cond)) {                                                                \
      std::fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #cond); \
      ++g_failures;                                                               \
    }                                                                             \
  } while (0)

struct TestJsonWriter {
  std::string out;
  struct Frame {
    bool is_object = false;
    bool need_comma = false;
  };
  std::vector<Frame> stack;

  void before_value() {
    if (stack.empty()) return;
    Frame& top = stack.back();
    if (top.is_object) {
      top.need_comma = true;
    } else {
      if (top.need_comma) out.push_back(',');
      top.need_comma = true;
    }
  }
  void write_escaped(std::string_view s) {
    out.push_back('"');
    for (const char ch : s) {
      const auto c = static_cast<unsigned char>(ch);
      if (c == '"') out.append("\\\"");
      else if (c == '\\') out.append("\\\\");
      else if (c == '\n') out.append("\\n");
      else if (c < 0x20u) {
        char esc[7]{};
        std::snprintf(esc, sizeof(esc), "\\u%04x", static_cast<unsigned>(c));
        out.append(esc);
      } else {
        out.push_back(static_cast<char>(c));
      }
    }
    out.push_back('"');
  }
  void begin_object() {
    before_value();
    out.push_back('{');
    stack.push_back({true, false});
  }
  void end_object() {
    out.push_back('}');
    stack.pop_back();
  }
  void begin_array() {
    before_value();
    out.push_back('[');
    stack.push_back({false, false});
  }
  void end_array() {
    out.push_back(']');
    stack.pop_back();
  }
  void key(std::string_view k) {
    if (stack.back().need_comma) out.push_back(',');
    write_escaped(k);
    out.push_back(':');
  }
  void str(std::string_view v) {
    before_value();
    write_escaped(v);
  }
  void integer(int64_t v) {
    before_value();
    out.append(std::to_string(v));
  }
  void number(double v) {
    before_value();
    char buf[32]{};
    const auto r = std::to_chars(buf, buf + sizeof(buf), v);
    out.append(buf, static_cast<size_t>(r.ptr - buf));
  }
  void boolean(bool v) {
    before_value();
    out.append(v ? "true" : "false");
  }
};

static_assert(nve::gauge::windows::JsonSink<TestJsonWriter>);

struct JsonValidator {
  std::string_view s;
  size_t i = 0u;
  void ws() {
    while (i < s.size() && (s[i] == ' ' || s[i] == '\t' || s[i] == '\n' || s[i] == '\r')) ++i;
  }
  bool consume(char c) {
    ws();
    if (i < s.size() && s[i] == c) {
      ++i;
      return true;
    }
    return false;
  }
  bool parse_string() {
    if (!consume('"')) return false;
    while (i < s.size()) {
      const unsigned char c = static_cast<unsigned char>(s[i++]);
      if (c == '"') return true;
      if (c < 0x20u) return false;
      if (c == '\\') {
        if (i >= s.size()) return false;
        const char e = s[i++];
        if (e == 'u') {
          if (i + 4u > s.size()) return false;
          i += 4u;
        }
      }
    }
    return false;
  }
  bool parse_number() {
    ws();
    if (i < s.size() && s[i] == '-') ++i;
    if (i >= s.size() || s[i] < '0' || s[i] > '9') return false;
    while (i < s.size() && s[i] >= '0' && s[i] <= '9') ++i;
    if (i < s.size() && s[i] == '.') {
      ++i;
      if (i >= s.size() || s[i] < '0' || s[i] > '9') return false;
      while (i < s.size() && s[i] >= '0' && s[i] <= '9') ++i;
    }
    return true;
  }
  bool parse_value() {
    ws();
    if (i >= s.size()) return false;
    if (s[i] == '{') {
      ++i;
      if (consume('}')) return true;
      for (;;) {
        if (!parse_string() || !consume(':') || !parse_value()) return false;
        if (consume('}')) return true;
        if (!consume(',')) return false;
      }
    }
    if (s[i] == '[') {
      ++i;
      if (consume(']')) return true;
      for (;;) {
        if (!parse_value()) return false;
        if (consume(']')) return true;
        if (!consume(',')) return false;
      }
    }
    if (s[i] == '"') return parse_string();
    if (s.substr(i).starts_with("true")) {
      i += 4u;
      return true;
    }
    if (s.substr(i).starts_with("false")) {
      i += 5u;
      return true;
    }
    if (s.substr(i).starts_with("null")) {
      i += 4u;
      return true;
    }
    return parse_number();
  }
  static bool valid(std::string_view json) {
    JsonValidator v{json, 0u};
    if (!v.parse_value()) return false;
    v.ws();
    return v.i == v.s.size();
  }
};

size_t count_occurrences(std::string_view haystack, std::string_view needle) {
  size_t count = 0u;
  size_t pos = 0u;
  while ((pos = haystack.find(needle, pos)) != std::string_view::npos) {
    ++count;
    pos += needle.size();
  }
  return count;
}

void test_normalize_fraction_parity() {
  using nve::gauge::windows::normalize_fraction;
  const float nan = std::numeric_limits<float>::quiet_NaN();
  const float inf = std::numeric_limits<float>::infinity();
  const float fmax = std::numeric_limits<float>::max();

  CHECK(normalize_fraction(50.0f, 0.0f, 100.0f) == 0.5f);
  CHECK(normalize_fraction(-10.0f, 0.0f, 100.0f) == 0.0f);
  CHECK(normalize_fraction(150.0f, 0.0f, 100.0f) == 1.0f);
  CHECK(normalize_fraction(0.0f, -50.0f, 50.0f) == 0.5f);

  // Degenerate bounds & non-finite values always clamp to +0.0f.
  CHECK(normalize_fraction(5.0f, 10.0f, 10.0f) == 0.0f);
  CHECK(normalize_fraction(5.0f, 20.0f, 10.0f) == 0.0f);
  CHECK(normalize_fraction(nan, 0.0f, 1.0f) == 0.0f);
  CHECK(normalize_fraction(0.5f, nan, 1.0f) == 0.0f);
  CHECK(normalize_fraction(0.5f, 0.0f, nan) == 0.0f);
  CHECK(normalize_fraction(inf, 0.0f, 1.0f) == 0.0f);
  CHECK(normalize_fraction(-inf, 0.0f, 1.0f) == 0.0f);
  CHECK(normalize_fraction(0.5f, -inf, 1.0f) == 0.0f);
  CHECK(normalize_fraction(0.5f, 0.0f, inf) == 0.0f);
  CHECK(normalize_fraction(0.5f, 0.0f, -inf) == 0.0f);

  // Extreme finite span must not overflow.
  CHECK(std::fabs(normalize_fraction(0.0f, -fmax, fmax) - 0.5f) < 1e-6f);

  // -0.0f normalizes to +0.0f (no negative zero sign bit).
  const float nz = normalize_fraction(-0.0f, 0.0f, 1.0f);
  CHECK(nz == 0.0f && !std::signbit(nz));
}

void test_all_four_styles_emit_valid_ac15() {
  using namespace nve::gauge::windows;

  for (const GaugeStyle style :
       {GaugeStyle::Circular, GaugeStyle::CircularCapacity, GaugeStyle::Linear, GaugeStyle::LinearCapacity}) {
    GaugeData data{};
    data.value = 72.0f;
    data.min_value = 0.0f;
    data.max_value = 100.0f;
    data.style = style;
    data.label = "Battery";
    data.value_text = "72%";
    data.tint = nve::host::Rgba{0xFF59C734u};

    TestJsonWriter sink;
    write_adaptive_card_gauge(sink, data);
    CHECK(JsonValidator::valid(sink.out));

    // Every emitted TextBlock MUST carry `"wrap":true`.
    const size_t tb_count = count_occurrences(sink.out, "\"type\":\"TextBlock\"");
    const size_t wrap_count = count_occurrences(sink.out, "\"wrap\":true");
    CHECK(tb_count >= 2u && tb_count == wrap_count);
    CHECK(sink.out.find("\"text\":\"Battery\"") != std::string::npos);
    CHECK(sink.out.find("\"text\":\"72%\"") != std::string::npos);

    if (is_circular(style)) {
      CHECK(sink.out.find("\"type\":\"Image\"") != std::string::npos);
      CHECK(sink.out.find("\"url\":\"data:image/svg+xml;base64,") != std::string::npos);
      const std::string uri = build_circular_ring_data_uri(0.72f, style, *data.tint, 48u);
      CHECK(uri.size() < MAX_RING_DATA_URI_BYTES);
    } else {
      CHECK(sink.out.find("\"type\":\"ColumnSet\"") != std::string::npos);
      CHECK(sink.out.find("\"width\":72") != std::string::npos);
      CHECK(sink.out.find("\"width\":28") != std::string::npos);
      CHECK(sink.out.find(is_capacity(style) ? "\"minHeight\":\"10px\"" : "\"minHeight\":\"6px\"") != std::string::npos);
    }
  }

  // Degenerate bounds (max <= min, NaN, -0.0) produce valid JSON at 0%.
  GaugeData deg{};
  deg.value = std::numeric_limits<float>::quiet_NaN();
  deg.min_value = 10.0f;
  deg.max_value = 5.0f;
  deg.style = GaugeStyle::Linear;
  TestJsonWriter deg_sink;
  write_adaptive_card_gauge(deg_sink, deg);
  CHECK(JsonValidator::valid(deg_sink.out));
  CHECK(deg_sink.out.find("\"width\":0") != std::string::npos);
  CHECK(deg_sink.out.find("\"width\":100") != std::string::npos);
  CHECK(deg_sink.out.find("\"text\":\"0%\"") != std::string::npos);
}

void test_scene_table_decode_roundtrip() {
  using namespace nve::gauge::windows;

  const std::string text_slab = "CPU Load64%";
  std::array<NveNodeRow, 2> rows{};
  rows[1].flags = NVE_NODE_ROW_FLAG_LIVE;
  rows[1].table_set[0] = 1u;
  std::array<NveLayoutRect, 2> rects{};

  auto f32_bits = [](float v) {
    uint32_t bits = 0u;
    std::memcpy(&bits, &v, 4u);
    return bits;
  };
  // `nve.gauge` (9 words): value, min, max, (style:2 | tint_bit:1), label(off,len), value_text(off,len), tint_val.
  std::array<uint32_t, 9> words{
      f32_bits(64.0f),
      f32_bits(0.0f),
      f32_bits(100.0f),
      static_cast<uint32_t>(NVE_GAUGE_STYLE_CIRCULAR_CAPACITY) | (1u << 2u),
      0u,
      8u,   // "CPU Load"
      8u,
      3u,   // "64%"
      0xFF34C759u,
  };
  std::array<uint32_t, 1> owners{nve::host::make_node_id(1u, 0u)};
  std::array<uint32_t, 1> dir{0u};
  std::array<uint32_t, NVE_ROW_INDEX_PAGE_LEN> page{};
  page[1] = 1u;

  NveTableView tbl{};
  tbl.key_lo = static_cast<uint32_t>(NVE_TABLE_GAUGE_KEY & 0xFFFFFFFFULL);
  tbl.key_hi = static_cast<uint32_t>(NVE_TABLE_GAUGE_KEY >> 32u);
  tbl.slot = 0u;
  tbl.words = NVE_TABLE_GAUGE_WORDS;
  tbl.row_count = 1u;
  tbl.rows = words.data();
  tbl.owners = owners.data();
  tbl.row_index_dir = dir.data();
  tbl.row_index_dir_len = 1u;
  tbl.row_index_pages = page.data();
  tbl.row_index_page_count = 1u;

  std::array<uint8_t, 2> box_kinds{NVE_BOX_KIND_BOX, NVE_BOX_KIND_BOX};
  std::array<uint8_t, 2> top_layer_states{NVE_TOP_LAYER_STATE_NONE, NVE_TOP_LAYER_STATE_NONE};
  std::array<uint8_t, 2> focusable{0u, 0u};
  std::array<uint8_t, 32> image_dest{};
  std::array<uint8_t, 8> value_gen{};
  std::array<uint8_t, 4> zero_scalar{};
  std::array<NveSceneFact, 7> facts{{
      {nve::host::SCENE_FACT_TOP_LAYER_STATES_ID, 1u, 2u, top_layer_states.data()},
      {nve::host::SCENE_FACT_CLOSE_TARGET_ID, 4u, 1u, zero_scalar.data()},
      {nve::host::SCENE_FACT_TOPMOST_MODAL_ID, 4u, 1u, zero_scalar.data()},
      {nve::host::SCENE_FACT_BOX_KINDS_ID, 1u, 2u, box_kinds.data()},
      {nve::host::SCENE_FACT_FOCUSABLE_ID, 1u, 2u, focusable.data()},
      {nve::host::SCENE_FACT_IMAGE_DEST_RECT_ID, 16u, 2u, image_dest.data()},
      {nve::host::SCENE_FACT_VALUE_GENERATION_ID, 4u, 2u, value_gen.data()},
  }};

  NveSceneView view{};
  view.schema_hash = NVE_RUNTIME_SCHEMA_HASH;
  view.frame_id = 1u;
  view.scene_epoch = 1u;
  view.node_capacity = 2u;
  view.rows = rows.data();
  view.rects = rects.data();
  view.text_slab = reinterpret_cast<const uint8_t*>(text_slab.data());
  view.text_slab_len = static_cast<uint32_t>(text_slab.size());
  view.table_count = 1u;
  view.tables = &tbl;
  view.fact_count = static_cast<uint32_t>(facts.size());
  view.facts = facts.data();

  const std::optional<nve::host::SceneReader> scene = nve::host::SceneReader::open(&view);
  CHECK(scene.has_value());
  if (!scene) return;

  GaugeTable gauge_table;
  gauge_table.bind(*scene);
  CHECK(gauge_table.has(1u) && !gauge_table.has(0u));
  const GaugeData d = gauge_table.at(*scene, 1u);
  CHECK(d.value == 64.0f && d.min_value == 0.0f && d.max_value == 100.0f);
  CHECK(d.style == GaugeStyle::CircularCapacity);
  CHECK(d.label == "CPU Load" && d.value_text == "64%");
  CHECK(d.tint && d.tint->packed == 0xFF34C759u);

  TestJsonWriter sink;
  write_adaptive_card_gauge(sink, *scene, gauge_table, 1u);
  CHECK(JsonValidator::valid(sink.out));
  CHECK(sink.out.find("\"text\":\"CPU Load\"") != std::string::npos);
  CHECK(sink.out.find("\"text\":\"64%\"") != std::string::npos);
}

}  // namespace

int main() {
  test_normalize_fraction_parity();
  test_all_four_styles_emit_valid_ac15();
  test_scene_table_decode_roundtrip();
  if (g_failures != 0) {
    std::fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("nve_gauge_windows: ok");
  return 0;
}
