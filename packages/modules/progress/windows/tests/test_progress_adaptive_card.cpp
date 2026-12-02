// Tests for `packages/modules/progress/windows` (Adaptive Cards 1.5 `Progress` emitter).
#include <array>
#include <charconv>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <limits>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include <nve/progress/windows/adaptive_card.hpp>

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

static_assert(nve::progress::windows::JsonSink<TestJsonWriter>);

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
  CHECK(!JsonValidator::valid("{\"a\":00}"));
  CHECK(!JsonValidator::valid("{\"a\":\"\\v\"}"));
  CHECK(!JsonValidator::valid("{\"a\":\"\\u123x\"}"));
}

void test_compute_fraction_parity() {
  using namespace nve::progress::windows;
  const float nan = std::numeric_limits<float>::quiet_NaN();
  const float inf = std::numeric_limits<float>::infinity();

  CHECK(!compute_fraction(ProgressData{50.0f, 100.0f, true, false, 100, 200, std::nullopt}, 150).has_value());
  CHECK(!compute_fraction(ProgressData{50.0f, 100.0f, true, true, 100, 200, std::nullopt}, 150).has_value());

  CHECK(compute_fraction(ProgressData{25.0f, 100.0f, false, false, 0, 0, std::nullopt}, 0) == 0.25f);
  CHECK(compute_fraction(ProgressData{-5.0f, 100.0f, false, false, 0, 0, std::nullopt}, 0) == 0.0f);
  CHECK(compute_fraction(ProgressData{250.0f, 100.0f, false, false, 0, 0, std::nullopt}, 0) == 1.0f);
  CHECK(compute_fraction(ProgressData{nan, 100.0f, false, false, 0, 0, std::nullopt}, 0) == 0.0f);
  CHECK(compute_fraction(ProgressData{inf, 100.0f, false, false, 0, 0, std::nullopt}, 0) == 0.0f);
  CHECK(compute_fraction(ProgressData{-inf, 100.0f, false, false, 0, 0, std::nullopt}, 0) == 0.0f);
  CHECK(compute_fraction(ProgressData{10.0f, 0.0f, false, false, 0, 0, std::nullopt}, 0) == 0.0f);
  CHECK(compute_fraction(ProgressData{10.0f, -4.0f, false, false, 0, 0, std::nullopt}, 0) == 0.0f);
  CHECK(compute_fraction(ProgressData{10.0f, inf, false, false, 0, 0, std::nullopt}, 0) == 0.0f);
  CHECK(compute_fraction(ProgressData{10.0f, -inf, false, false, 0, 0, std::nullopt}, 0) == 0.0f);

  // Degenerate bounds (including value = ±Inf) yield 0.0 even when counts_down is true.
  CHECK(compute_fraction(ProgressData{10.0f, 0.0f, false, true, 0, 0, std::nullopt}, 0) == 0.0f);
  CHECK(compute_fraction(ProgressData{10.0f, -4.0f, false, true, 0, 0, std::nullopt}, 0) == 0.0f);
  CHECK(compute_fraction(ProgressData{nan, 100.0f, false, true, 0, 0, std::nullopt}, 0) == 0.0f);
  CHECK(compute_fraction(ProgressData{inf, 100.0f, false, true, 0, 0, std::nullopt}, 0) == 0.0f);
  CHECK(compute_fraction(ProgressData{-inf, 100.0f, false, true, 0, 0, std::nullopt}, 0) == 0.0f);

  const std::optional<float> nz = compute_fraction(ProgressData{-0.0f, 100.0f, false, false, 0, 0, std::nullopt}, 0);
  CHECK(nz.has_value() && *nz == 0.0f && !std::signbit(*nz));

  CHECK(compute_fraction(ProgressData{25.0f, 100.0f, false, true, 0, 0, std::nullopt}, 0) == 0.75f);
  CHECK(compute_fraction(ProgressData{0.0f, 100.0f, false, true, 0, 0, std::nullopt}, 0) == 1.0f);
  CHECK(compute_fraction(ProgressData{100.0f, 100.0f, false, true, 0, 0, std::nullopt}, 0) == 0.0f);

  CHECK(compute_fraction(ProgressData{0.0f, 1.0f, false, false, 1000, 1100, std::nullopt}, 900) == 0.0f);
  CHECK(compute_fraction(ProgressData{0.0f, 1.0f, false, false, 1000, 1100, std::nullopt}, 1025) == 0.25f);
  CHECK(compute_fraction(ProgressData{0.0f, 1.0f, false, false, 1000, 1100, std::nullopt}, 1200) == 1.0f);
  CHECK(compute_fraction(ProgressData{0.0f, 1.0f, false, true, 1000, 1100, std::nullopt}, 900) == 1.0f);
  CHECK(compute_fraction(ProgressData{0.0f, 1.0f, false, true, 1000, 1100, std::nullopt}, 1025) == 0.75f);
  CHECK(compute_fraction(ProgressData{0.0f, 1.0f, false, true, 1000, 1100, std::nullopt}, 1200) == 0.0f);

  const std::optional<float> mid = compute_fraction(
      ProgressData{0.0f, 1.0f, false, false, std::numeric_limits<int64_t>::min(),
                   std::numeric_limits<int64_t>::max(), std::nullopt},
      0);
  CHECK(mid.has_value() && std::fabs(*mid - 0.5f) < 1e-6f);
}

void test_adaptive_card_emission_and_scene_decode() {
  using namespace nve::progress::windows;

  // Determinate 2-column weighted ColumnSet emits `"spacing":"none"` on column 1.
  {
    TestJsonWriter sink;
    ProgressEmitOptions opts{};
    opts.accessible_label = "Syncing";
    write_adaptive_card_progress(sink, ProgressData{35.0f, 100.0f, false, false, 0, 0, std::nullopt}, 0, opts);
    CHECK(JsonValidator::valid(sink.out));
    CHECK(count_occurrences(sink.out, "\"type\":\"Column\"") == 2u);
    CHECK(count_occurrences(sink.out, "\"spacing\":\"none\"") == 1u);
    CHECK(sink.out.find("\"width\":35") != std::string::npos);
    CHECK(sink.out.find("\"width\":65") != std::string::npos);
    CHECK(sink.out.find("\"wrap\":true") != std::string::npos);
    CHECK(sink.out.find("\"text\":\"Syncing\"") != std::string::npos);
    CHECK(sink.out.find("\"style\":\"accent\"") != std::string::npos);
    CHECK(sink.out.find("\"style\":\"emphasis\"") != std::string::npos);
  }

  // `0%` emits a single full-width track column (zero `0`-weight stub, no `"spacing":"none"`).
  {
    TestJsonWriter sink;
    write_adaptive_card_progress(sink, ProgressData{0.0f, 100.0f, false, false, 0, 0, std::nullopt}, 0);
    CHECK(JsonValidator::valid(sink.out));
    CHECK(count_occurrences(sink.out, "\"type\":\"Column\"") == 1u);
    CHECK(sink.out.find("\"width\":100") != std::string::npos);
    CHECK(sink.out.find("\"width\":0") == std::string::npos);
    CHECK(sink.out.find("\"style\":\"emphasis\"") != std::string::npos);
    CHECK(sink.out.find("\"style\":\"accent\"") == std::string::npos);
    CHECK(sink.out.find("\"spacing\":\"none\"") == std::string::npos);
  }

  // `100%` emits a single full-width fill column (zero `0`-weight stub, no `"spacing":"none"`).
  {
    TestJsonWriter sink;
    write_adaptive_card_progress(sink, ProgressData{100.0f, 100.0f, false, false, 0, 0, std::nullopt}, 0);
    CHECK(JsonValidator::valid(sink.out));
    CHECK(count_occurrences(sink.out, "\"type\":\"Column\"") == 1u);
    CHECK(sink.out.find("\"width\":100") != std::string::npos);
    CHECK(sink.out.find("\"width\":0") == std::string::npos);
    CHECK(sink.out.find("\"style\":\"accent\"") != std::string::npos);
    CHECK(sink.out.find("\"style\":\"emphasis\"") == std::string::npos);
    CHECK(sink.out.find("\"spacing\":\"none\"") == std::string::npos);
  }

  // Indeterminate emits 3 columns (30/40/30) with `"spacing":"none"` on columns 1 and 2.
  {
    TestJsonWriter sink;
    write_adaptive_card_progress(sink, ProgressData{50.0f, 100.0f, true, false, 0, 0, std::nullopt}, 0);
    CHECK(JsonValidator::valid(sink.out));
    CHECK(count_occurrences(sink.out, "\"type\":\"Column\"") == 3u);
    CHECK(count_occurrences(sink.out, "\"spacing\":\"none\"") == 2u);
    CHECK(sink.out.find("\"width\":30") != std::string::npos);
    CHECK(sink.out.find("\"width\":40") != std::string::npos);
  }

  // End-to-end SceneReader + ProgressTable decode + missing-row defaults (`total = 1.0f`).
  std::array<NveNodeRow, 2> rows{};
  rows[1].flags = NVE_NODE_ROW_FLAG_LIVE;
  rows[1].table_set[0] = 1u;
  std::array<NveLayoutRect, 2> rects{};

  auto f32_bits = [](float v) {
    uint32_t bits = 0u;
    std::memcpy(&bits, &v, 4u);
    return bits;
  };
  const uint64_t t_start = 1700000000ULL;
  const uint64_t t_end = 1700000600ULL;
  std::array<uint32_t, 8> words{
      f32_bits(0.0f), f32_bits(1.0f), (1u << 1u) | (1u << 2u),
      static_cast<uint32_t>(t_start & 0xFFFFFFFFULL), static_cast<uint32_t>(t_start >> 32u),
      static_cast<uint32_t>(t_end & 0xFFFFFFFFULL), static_cast<uint32_t>(t_end >> 32u),
      0xFFFF7A00u,
  };
  std::array<uint32_t, 1> owners{nve::host::make_node_id(1u, 0u)};
  std::array<uint32_t, 1> dir{0u};
  std::array<uint32_t, NVE_ROW_INDEX_PAGE_LEN> page{};
  page[1] = 1u;

  NveTableView tbl{};
  tbl.key_lo = static_cast<uint32_t>(NVE_TABLE_PROGRESS_KEY & 0xFFFFFFFFULL);
  tbl.key_hi = static_cast<uint32_t>(NVE_TABLE_PROGRESS_KEY >> 32u);
  tbl.slot = 0u;
  tbl.words = NVE_TABLE_PROGRESS_WORDS;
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
  view.table_count = 1u;
  view.tables = &tbl;
  view.fact_count = static_cast<uint32_t>(facts.size());
  view.facts = facts.data();

  const std::optional<nve::host::SceneReader> scene = nve::host::SceneReader::open(&view);
  CHECK(scene.has_value());
  if (!scene) return;

  ProgressTable pt;
  pt.bind(*scene);
  CHECK(pt.has(1u) && !pt.has(0u));
  const ProgressData decoded = pt.at(1u);
  CHECK(decoded.has_timer_interval() && decoded.counts_down);
  CHECK(decoded.timer_start_s == 1700000000 && decoded.timer_end_s == 1700000600);
  CHECK(decoded.tint && decoded.tint->packed == 0xFFFF7A00u);

  const ProgressData def = pt.at(0u);
  CHECK(def.value == 0.0f && def.total == 1.0f && !def.indeterminate && !def.counts_down);
  CHECK(def.timer_start_s == 0 && def.timer_end_s == 0 && !def.tint.has_value());

  TestJsonWriter sink;
  write_adaptive_card_progress(sink, pt, 1u, 1700000150);  // 25% elapsed -> 75% remaining
  CHECK(JsonValidator::valid(sink.out));
  CHECK(sink.out.find("\"width\":75") != std::string::npos);
  CHECK(sink.out.find("\"width\":25") != std::string::npos);
  CHECK(count_occurrences(sink.out, "\"spacing\":\"none\"") == 1u);
}

}  // namespace

int main() {
  test_json_validator_hardening();
  test_compute_fraction_parity();
  test_adaptive_card_emission_and_scene_decode();
  if (g_failures != 0) {
    std::fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("nve_progress_windows: ok");
  return 0;
}
