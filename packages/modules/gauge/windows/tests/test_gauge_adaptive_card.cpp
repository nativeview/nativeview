// Tests for `packages/modules/gauge/windows` (Adaptive Cards 1.5 `Gauge` emitter).
#include <array>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <limits>
#include <string>
#include <string_view>
#include <utility>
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
      else if (c == '\b') out.append("\\b");
      else if (c == '\f') out.append("\\f");
      else if (c == '\n') out.append("\\n");
      else if (c == '\r') out.append("\\r");
      else if (c == '\t') out.append("\\t");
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

// Strict RFC 8259 JSON validator: escapes (+ 4 hex digits for `\uXXXX`), no leading zeros, no duplicate keys.
struct JsonValidator {
  std::string_view s;
  size_t i = 0u;

  static bool is_hex(char c) {
    return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f') || (c >= 'A' && c <= 'F');
  }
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
  bool parse_string(std::string* decoded = nullptr) {
    if (!consume('"')) return false;
    if (decoded != nullptr) decoded->clear();
    while (i < s.size()) {
      const unsigned char c = static_cast<unsigned char>(s[i++]);
      if (c == '"') return true;
      if (c < 0x20u) return false;
      if (c == '\\') {
        if (i >= s.size()) return false;
        const char e = s[i++];
        if (e == 'u') {
          if (i + 4u > s.size()) return false;
          for (size_t k = 0u; k < 4u; ++k) {
            if (!is_hex(s[i + k])) return false;
          }
          if (decoded != nullptr) {
            decoded->append("\\u");
            decoded->append(s.substr(i, 4u));
          }
          i += 4u;
        } else if (e == '"' || e == '\\' || e == '/' || e == 'b' || e == 'f' || e == 'n' || e == 'r' || e == 't') {
          if (decoded != nullptr) {
            decoded->push_back('\\');
            decoded->push_back(e);
          }
        } else {
          return false;
        }
      } else if (decoded != nullptr) {
        decoded->push_back(static_cast<char>(c));
      }
    }
    return false;
  }
  bool parse_number() {
    ws();
    if (i < s.size() && s[i] == '-') ++i;
    if (i >= s.size() || s[i] < '0' || s[i] > '9') return false;
    if (s[i] == '0') {
      ++i;
      if (i < s.size() && s[i] >= '0' && s[i] <= '9') return false;
    } else {
      while (i < s.size() && s[i] >= '0' && s[i] <= '9') ++i;
    }
    if (i < s.size() && s[i] == '.') {
      ++i;
      if (i >= s.size() || s[i] < '0' || s[i] > '9') return false;
      while (i < s.size() && s[i] >= '0' && s[i] <= '9') ++i;
    }
    if (i < s.size() && (s[i] == 'e' || s[i] == 'E')) {
      ++i;
      if (i < s.size() && (s[i] == '+' || s[i] == '-')) ++i;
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
      std::vector<std::string> seen;
      for (;;) {
        std::string key_str;
        if (!parse_string(&key_str)) return false;
        for (const std::string& prev : seen) {
          if (prev == key_str) return false;
        }
        seen.push_back(std::move(key_str));
        if (!consume(':') || !parse_value()) return false;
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

std::string decode_base64(std::string_view b64) {
  auto val = [](char c) -> int {
    if (c >= 'A' && c <= 'Z') return c - 'A';
    if (c >= 'a' && c <= 'z') return c - 'a' + 26;
    if (c >= '0' && c <= '9') return c - '0' + 52;
    if (c == '+') return 62;
    if (c == '/') return 63;
    return -1;
  };
  std::string out;
  if (b64.size() % 4u != 0u) return {};
  for (size_t i = 0u; i < b64.size(); i += 4u) {
    const int a = val(b64[i]);
    const int b = val(b64[i + 1u]);
    const int c = b64[i + 2u] == '=' ? 0 : val(b64[i + 2u]);
    const int d = b64[i + 3u] == '=' ? 0 : val(b64[i + 3u]);
    if (a < 0 || b < 0 || c < 0 || d < 0) return {};
    const uint32_t tri = (static_cast<uint32_t>(a) << 18u) | (static_cast<uint32_t>(b) << 12u) |
                         (static_cast<uint32_t>(c) << 6u) | static_cast<uint32_t>(d);
    out.push_back(static_cast<char>((tri >> 16u) & 0xFFu));
    if (b64[i + 2u] != '=') out.push_back(static_cast<char>((tri >> 8u) & 0xFFu));
    if (b64[i + 3u] != '=') out.push_back(static_cast<char>(tri & 0xFFu));
  }
  return out;
}

size_t count_occurrences(std::string_view haystack, std::string_view needle) {
  size_t count = 0u;
  size_t pos = 0u;
  while ((pos = haystack.find(needle, pos)) != std::string_view::npos) {
    ++count;
    pos += needle.size();
  }
  return count;
}

void test_json_validator_hardening() {
  CHECK(JsonValidator::valid("{\"a\":0,\"b\":\"\\u0041\"}"));
  CHECK(!JsonValidator::valid("{\"a\":1,\"a\":2}"));
  CHECK(!JsonValidator::valid("{\"a\":01}"));
  CHECK(!JsonValidator::valid("{\"a\":\"\\q\"}"));
  CHECK(!JsonValidator::valid("{\"a\":\"\\u12zz\"}"));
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

  CHECK(std::fabs(normalize_fraction(0.0f, -fmax, fmax) - 0.5f) < 1e-6f);
  const float nz = normalize_fraction(-0.0f, 0.0f, 1.0f);
  CHECK(nz == 0.0f && !std::signbit(nz));
}

void test_circular_ring_svg_decoding_and_clamping() {
  using namespace nve::gauge::windows;
  static constexpr std::string_view kPrefix = "data:image/svg+xml;base64,";

  // Translucent tint (a = 128 -> 0.502), r=0x34 g=0xc7 b=0x59 -> packed 0x8059C734.
  const std::string uri = build_circular_ring_data_uri(0.5f, GaugeStyle::CircularCapacity, nve::host::Rgba{0x8059C734u}, 64u);
  CHECK(uri.starts_with(kPrefix) && uri.size() < MAX_RING_DATA_URI_BYTES);
  const std::string xml = decode_base64(std::string_view(uri).substr(kPrefix.size()));
  CHECK(xml.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"64\" height=\"64\" viewBox=\"0 0 36 36\">"));
  CHECK(xml.ends_with("</svg>"));
  CHECK(count_occurrences(xml, "<circle ") == 2u);
  CHECK(xml.find("stroke=\"#34c759\"") != std::string::npos);
  CHECK(xml.find("stroke-opacity=\"0.502\"") != std::string::npos);
  CHECK(xml.find("stroke-width=\"4.5\"") != std::string::npos);

  // Opaque tint omits value-arc `stroke-opacity`; `100%` has `stroke-dashoffset="0.00"`.
  const std::string full_uri = build_circular_ring_data_uri(1.0f, GaugeStyle::Circular, nve::host::Rgba{0xFF59C734u}, 4u);
  const std::string full_xml = decode_base64(std::string_view(full_uri).substr(kPrefix.size()));
  CHECK(full_xml.find("width=\"16\" height=\"16\"") != std::string::npos);  // clamped min 16
  CHECK(count_occurrences(full_xml, "<circle ") == 2u);
  CHECK(count_occurrences(full_xml, "stroke-opacity=") == 1u);  // only track circle
  CHECK(full_xml.find("stroke-dashoffset=\"0.00\"") != std::string::npos);

  // `0%` omits the value arc circle completely; `ring_size_px > 256` clamps to 256.
  const std::string zero_uri = build_circular_ring_data_uri(0.0f, GaugeStyle::Circular, nve::host::Rgba{0xFF59C734u}, 999u);
  const std::string zero_xml = decode_base64(std::string_view(zero_uri).substr(kPrefix.size()));
  CHECK(zero_xml.find("width=\"256\" height=\"256\"") != std::string::npos);
  CHECK(count_occurrences(zero_xml, "<circle ") == 1u);
}

void test_all_four_styles_and_linear_bar_invariants() {
  using namespace nve::gauge::windows;

  for (const GaugeStyle style :
       {GaugeStyle::Circular, GaugeStyle::CircularCapacity, GaugeStyle::Linear, GaugeStyle::LinearCapacity}) {
    GaugeData data{};
    data.value = 72.0f;
    data.min_value = 0.0f;
    data.max_value = 100.0f;
    data.style = style;
    data.label = "Temp \"CPU\"\n\\C\t\x01";
    data.value_text = "72%";
    data.tint = nve::host::Rgba{0xFF59C734u};

    TestJsonWriter sink;
    write_adaptive_card_gauge(sink, data);
    CHECK(JsonValidator::valid(sink.out));

    const size_t tb_count = count_occurrences(sink.out, "\"type\":\"TextBlock\"");
    const size_t wrap_count = count_occurrences(sink.out, "\"wrap\":true");
    CHECK(tb_count >= 2u && tb_count == wrap_count);
    CHECK(sink.out.find("\"text\":\"Temp \\\"CPU\\\"\\n\\\\C\\t\\u0001\"") != std::string::npos);

    if (is_circular(style)) {
      CHECK(sink.out.find("\"type\":\"Image\"") != std::string::npos);
      CHECK(sink.out.find("\"url\":\"data:image/svg+xml;base64,") != std::string::npos);
    } else {
      CHECK(sink.out.find("\"width\":72") != std::string::npos);
      CHECK(sink.out.find("\"width\":28") != std::string::npos);
      CHECK(sink.out.find("\"spacing\":\"none\"") != std::string::npos);
      CHECK(sink.out.find(is_capacity(style) ? "\"minHeight\":\"10px\"" : "\"minHeight\":\"6px\"") != std::string::npos);
    }
  }

  // Ring size clamping in AC JSON `Image` width/height.
  {
    GaugeData g{};
    g.value = 0.5f;
    g.style = GaugeStyle::Circular;
    GaugeEmitOptions lo{};
    lo.ring_size_px = 4u;
    TestJsonWriter s_lo;
    write_adaptive_card_gauge(s_lo, g, lo);
    CHECK(JsonValidator::valid(s_lo.out) && s_lo.out.find("\"width\":\"16px\"") != std::string::npos);

    GaugeEmitOptions hi{};
    hi.ring_size_px = 512u;
    TestJsonWriter s_hi;
    write_adaptive_card_gauge(s_hi, g, hi);
    CHECK(JsonValidator::valid(s_hi.out) && s_hi.out.find("\"width\":\"256px\"") != std::string::npos);
  }

  // `0%` linear bar (and degenerate NaN/inverted bounds) emits a single `width: 100` track column.
  {
    GaugeData deg{};
    deg.value = std::numeric_limits<float>::quiet_NaN();
    deg.min_value = 10.0f;
    deg.max_value = 5.0f;
    deg.style = GaugeStyle::Linear;
    TestJsonWriter sink;
    write_adaptive_card_gauge(sink, deg);
    CHECK(JsonValidator::valid(sink.out));
    CHECK(sink.out.find("\"width\":0") == std::string::npos);
    CHECK(sink.out.find("\"width\":100") != std::string::npos);
    CHECK(count_occurrences(sink.out, "\"type\":\"Column\"") == 1u);
    CHECK(sink.out.find("\"style\":\"emphasis\"") != std::string::npos);
    CHECK(sink.out.find("\"style\":\"accent\"") == std::string::npos);
    CHECK(sink.out.find("\"spacing\":\"none\"") == std::string::npos);
    CHECK(sink.out.find("\"text\":\"0%\"") != std::string::npos);
  }

  // `100%` linear bar emits a single `width: 100` fill column (zero `0`-weight track stub).
  {
    GaugeData full{};
    full.value = 100.0f;
    full.min_value = 0.0f;
    full.max_value = 100.0f;
    full.style = GaugeStyle::Linear;
    TestJsonWriter sink;
    write_adaptive_card_gauge(sink, full);
    CHECK(JsonValidator::valid(sink.out));
    CHECK(sink.out.find("\"width\":0") == std::string::npos);
    CHECK(sink.out.find("\"width\":100") != std::string::npos);
    CHECK(count_occurrences(sink.out, "\"type\":\"Column\"") == 1u);
    CHECK(sink.out.find("\"style\":\"accent\"") != std::string::npos);
    CHECK(sink.out.find("\"style\":\"emphasis\"") == std::string::npos);
    CHECK(sink.out.find("\"spacing\":\"none\"") == std::string::npos);
  }
}

void test_scene_table_decode_roundtrip_and_missing_defaults() {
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
  std::array<uint32_t, 9> words{
      f32_bits(64.0f), f32_bits(0.0f), f32_bits(100.0f),
      static_cast<uint32_t>(NVE_GAUGE_STYLE_CIRCULAR_CAPACITY) | (1u << 2u),
      0u, 8u, 8u, 3u, 0xFF34C759u,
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

  // Missing row resolves cleanly to generated table defaults (`max = 1.0f`).
  const GaugeData def = gauge_table.at(*scene, 0u);
  CHECK(def.value == 0.0f && def.min_value == 0.0f && def.max_value == 1.0f);
  CHECK(def.style == GaugeStyle::Circular && def.label.empty() && def.value_text.empty() && !def.tint.has_value());

  TestJsonWriter sink;
  write_adaptive_card_gauge(sink, *scene, gauge_table, 1u);
  CHECK(JsonValidator::valid(sink.out));
  CHECK(sink.out.find("\"text\":\"CPU Load\"") != std::string::npos);
  CHECK(sink.out.find("\"text\":\"64%\"") != std::string::npos);
}

}  // namespace

int main() {
  test_json_validator_hardening();
  test_normalize_fraction_parity();
  test_circular_ring_svg_decoding_and_clamping();
  test_all_four_styles_and_linear_bar_invariants();
  test_scene_table_decode_roundtrip_and_missing_defaults();
  if (g_failures != 0) {
    std::fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("nve_gauge_windows: ok");
  return 0;
}
