// Tests for `packages/modules/date-text/windows` (Adaptive Cards 1.5 `DateText` emitter).
#include <array>
#include <charconv>
#include <cstdio>
#include <limits>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include <nve/date_text/windows/adaptive_card.hpp>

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

static_assert(nve::date_text::windows::JsonSink<TestJsonWriter>);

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

void test_json_validator_hardening() {
  CHECK(JsonValidator::valid("{\"a\":0,\"b\":\"\\u0041\"}"));
  CHECK(!JsonValidator::valid("{\"a\":1,\"a\":2}"));
  CHECK(!JsonValidator::valid("{\"a\":0123}"));
  CHECK(!JsonValidator::valid("{\"a\":\"\\a\"}"));
  CHECK(!JsonValidator::valid("{\"a\":\"\\u123G\"}"));
}

void test_all_modes_and_resolve_view_borrowing() {
  using namespace nve::date_text::windows;

  CHECK(format_at(DateTextData{1000, 1095, DateTextMode::BoundedCountdown, "--"}, 900) == "1:35");
  CHECK(format_at(DateTextData{1000, 1095, DateTextMode::BoundedCountdown, "--"}, 1030) == "1:05");
  CHECK(format_at(DateTextData{1000, 1095, DateTextMode::BoundedCountdown, "--"}, 1095) == "0:00");
  CHECK(format_at(DateTextData{1000, 1095, DateTextMode::BoundedCountdown, "--"}, 2000) == "0:00");
  CHECK(format_at(DateTextData{0, 0, DateTextMode::BoundedCountdown, "Done"}, 2000) == "Done");
  CHECK(format_at(DateTextData{0, 0, DateTextMode::BoundedCountdown, ""}, 2000) == "0:00");

  CHECK(format_at(DateTextData{1000, 0, DateTextMode::Timer, "--"}, 4665) == "1:01:05");
  CHECK(format_at(DateTextData{0, 1060, DateTextMode::Timer, "--"}, 1000) == "1:00");
  CHECK(format_at(DateTextData{0, 1060, DateTextMode::Timer, "--"}, 1075) == "0:15");
  CHECK(format_at(DateTextData{0, 0, DateTextMode::Timer, "Idle"}, 1000) == "Idle");
  CHECK(format_at(DateTextData{0, 0, DateTextMode::Timer, ""}, 1000) == "0:00");

  CHECK(format_at(DateTextData{0, 1000, DateTextMode::Relative, ""}, 1000) == "0s");
  CHECK(format_at(DateTextData{0, 1045, DateTextMode::Relative, ""}, 1000) == "45s");
  CHECK(format_at(DateTextData{0, 1300, DateTextMode::Relative, ""}, 1000) == "5m");
  CHECK(format_at(DateTextData{0, 1325, DateTextMode::Relative, ""}, 1000) == "5m 25s");
  CHECK(format_at(DateTextData{0, 9100, DateTextMode::Relative, ""}, 1000) == "2h 15m");
  CHECK(format_at(DateTextData{0, 1000 + 3 * 86400, DateTextMode::Relative, ""}, 1000) == "3d");
  CHECK(format_at(DateTextData{0, 1000 + 3 * 86400 + 7200, DateTextMode::Relative, ""}, 1000) == "3d 2h");
  CHECK(format_at(DateTextData{0, 0, DateTextMode::Relative, "N/A"}, 1000) == "N/A");

  CHECK(format_at(DateTextData{0, 1000, DateTextMode::Offset, ""}, 1000) == "now");
  CHECK(format_at(DateTextData{0, 1300, DateTextMode::Offset, ""}, 1000) == "+5m");
  CHECK(format_at(DateTextData{0, 700, DateTextMode::Offset, ""}, 1000) == "-5m");
  CHECK(format_at(DateTextData{0, 0, DateTextMode::Offset, "Pending"}, 1000) == "Pending");

  CHECK(format_at(DateTextData{0, 1709215509, DateTextMode::Time, ""}, 0) == "14:05");
  CHECK(format_at(DateTextData{0, 1709215509, DateTextMode::Date, ""}, 0) == "2024-02-29");
  CHECK(format_at(DateTextData{0, 0, DateTextMode::Time, "--:--"}, 0) == "--:--");
  CHECK(format_at(DateTextData{0, 0, DateTextMode::Date, "TBD"}, 0) == "TBD");

  // Long (>64 B) and JSON-special fallback is borrowed verbatim by `resolve_view` (zero copy / zero alloc).
  const std::string long_fb =
      "Waiting for \"upstream\"\n\\schedule\\ confirmation across distributed widget nodes (fallback > 64 bytes)\t!";
  CHECK(long_fb.size() > 64u);
  char buf[64]{};
  const DateTextData fb_row{0, 0, DateTextMode::Relative, long_fb};
  const std::string_view borrowed = resolve_view(fb_row, 1000, buf);
  CHECK(borrowed == long_fb && borrowed.data() == fb_row.fallback.data());

  TestJsonWriter sink;
  DateTextEmitOptions opts{};
  opts.wrap = false;
  opts.is_subtle = true;
  opts.horizontal_alignment = "right";
  write_adaptive_card_date_text(sink, fb_row, 1000, opts);
  CHECK(JsonValidator::valid(sink.out));
  CHECK(sink.out.find("\"wrap\":false") != std::string::npos);
  CHECK(sink.out.find("\"isSubtle\":true") != std::string::npos);
  CHECK(sink.out.find("\"horizontalAlignment\":\"right\"") != std::string::npos);
  CHECK(sink.out.find("\\\"upstream\\\"\\n\\\\schedule\\\\") != std::string::npos);
}

void test_negative_and_extreme_int64_epochs() {
  using namespace nve::date_text::windows;
  constexpr int64_t kMin = std::numeric_limits<int64_t>::min();
  constexpr int64_t kMax = std::numeric_limits<int64_t>::max();

  CHECK(format_at(DateTextData{0, -1, DateTextMode::Date, ""}, 0) == "1969-12-31");
  CHECK(format_at(DateTextData{0, -1, DateTextMode::Time, ""}, 0) == "23:59");
  CHECK(format_at(DateTextData{0, -62167219200LL, DateTextMode::Date, ""}, 0) == "0000-01-01");
  CHECK(format_at(DateTextData{0, -62167219201LL, DateTextMode::Date, ""}, 0) == "-0001-12-31");

  // Exact expected strings for INT64_MIN and INT64_MAX across every mode.
  const UtcComponents c_min = utc_components(kMin);
  CHECK(c_min.year == -292277022657LL && c_min.month == 1u && c_min.day == 27u);
  CHECK(c_min.hour == 8u && c_min.minute == 29u && c_min.second == 52u);
  const UtcComponents c_max = utc_components(kMax);
  CHECK(c_max.year == 292277026596LL && c_max.month == 12u && c_max.day == 4u);
  CHECK(c_max.hour == 15u && c_max.minute == 30u && c_max.second == 7u);

  CHECK(format_at(DateTextData{0, kMin, DateTextMode::Date, ""}, 0) == "-292277022657-01-27");
  CHECK(format_at(DateTextData{0, kMin, DateTextMode::Time, ""}, 0) == "08:29");
  CHECK(format_at(DateTextData{0, kMax, DateTextMode::Date, ""}, 0) == "292277026596-12-04");
  CHECK(format_at(DateTextData{0, kMax, DateTextMode::Time, ""}, 0) == "15:30");
  CHECK(format_at(DateTextData{kMin, kMax, DateTextMode::Timer, ""}, 0) == "2562047788015215:30:07");
  CHECK(format_at(DateTextData{kMin, kMax, DateTextMode::BoundedCountdown, ""}, kMin) == "5124095576030431:00:15");
  CHECK(format_at(DateTextData{kMin, kMax, DateTextMode::BoundedCountdown, ""}, kMax) == "0:00");
  CHECK(format_at(DateTextData{0, kMax, DateTextMode::Relative, ""}, kMin) == "213503982334601d 7h");
  CHECK(format_at(DateTextData{0, kMax, DateTextMode::Offset, ""}, kMin) == "+213503982334601d 7h");
  CHECK(format_at(DateTextData{0, kMin, DateTextMode::Offset, ""}, kMax) == "-213503982334601d 7h");
}

void test_typography_bucket_boundaries_and_scene_decode() {
  using namespace nve::date_text::windows;
  const float inf = std::numeric_limits<float>::infinity();

  CHECK(map_font_size_bucket(8.0f) == "small");
  CHECK(map_font_size_bucket(12.0f) == "small");
  CHECK(map_font_size_bucket(13.0f) == "default");
  CHECK(map_font_size_bucket(15.0f) == "default");
  CHECK(map_font_size_bucket(16.0f) == "medium");
  CHECK(map_font_size_bucket(18.0f) == "medium");
  CHECK(map_font_size_bucket(19.0f) == "large");
  CHECK(map_font_size_bucket(24.0f) == "large");
  CHECK(map_font_size_bucket(25.0f) == "extraLarge");
  CHECK(map_font_size_bucket(48.0f) == "extraLarge");
  CHECK(map_font_size_bucket(0.0f) == "default");
  CHECK(map_font_size_bucket(-4.0f) == "default");
  CHECK(map_font_size_bucket(std::numeric_limits<float>::quiet_NaN()) == "default");
  CHECK(map_font_size_bucket(inf) == "default");
  CHECK(map_font_size_bucket(-inf) == "default");

  CHECK(map_font_weight_bucket(100u) == "lighter");
  CHECK(map_font_weight_bucket(300u) == "lighter");
  CHECK(map_font_weight_bucket(301u) == "default");
  CHECK(map_font_weight_bucket(400u) == "default");
  CHECK(map_font_weight_bucket(599u) == "default");
  CHECK(map_font_weight_bucket(600u) == "bolder");
  CHECK(map_font_weight_bucket(900u) == "bolder");

  // Scene with 3 rows: node 1 = valid BoundedCountdown, node 2 = out-of-range wire mode 6, node 3 = mode 7.
  const std::string text_slab = "0:00";
  std::array<NveNodeRow, 4> rows{};
  for (size_t idx : {1u, 2u, 3u}) {
    rows[idx].flags = NVE_NODE_ROW_FLAG_LIVE;
    rows[idx].table_set[0] = 1u;
  }
  std::array<NveLayoutRect, 4> rects{};

  const uint64_t start_s = 1700000000ULL;
  const uint64_t target_s = 1700000125ULL;
  std::array<uint32_t, 21> words{
      static_cast<uint32_t>(start_s & 0xFFFFFFFFULL), static_cast<uint32_t>(start_s >> 32u),
      static_cast<uint32_t>(target_s & 0xFFFFFFFFULL), static_cast<uint32_t>(target_s >> 32u),
      NVE_DATE_TEXT_MODE_BOUNDED_COUNTDOWN, 0u, 4u,
      0u, 0u, 0u, 0u, 6u, 0u, 0u,  // out-of-range wire DateTextMode = 6 -> Timer
      0u, 0u, 0u, 0u, 7u, 0u, 0u,  // out-of-range wire DateTextMode = 7 -> Timer
  };
  std::array<uint32_t, 3> owners{
      nve::host::make_node_id(1u, 0u),
      nve::host::make_node_id(2u, 0u),
      nve::host::make_node_id(3u, 0u),
  };
  std::array<uint32_t, 1> dir{0u};
  std::array<uint32_t, NVE_ROW_INDEX_PAGE_LEN> page{};
  page[1] = 1u;
  page[2] = 2u;
  page[3] = 3u;

  NveTableView tbl{};
  tbl.key_lo = static_cast<uint32_t>(NVE_TABLE_DATE_TEXT_KEY & 0xFFFFFFFFULL);
  tbl.key_hi = static_cast<uint32_t>(NVE_TABLE_DATE_TEXT_KEY >> 32u);
  tbl.slot = 0u;
  tbl.words = NVE_TABLE_DATE_TEXT_WORDS;
  tbl.row_count = 3u;
  tbl.rows = words.data();
  tbl.owners = owners.data();
  tbl.row_index_dir = dir.data();
  tbl.row_index_dir_len = 1u;
  tbl.row_index_pages = page.data();
  tbl.row_index_page_count = 1u;

  std::array<uint8_t, 4> box_kinds{NVE_BOX_KIND_BOX, NVE_BOX_KIND_BOX, NVE_BOX_KIND_BOX, NVE_BOX_KIND_BOX};
  std::array<uint8_t, 4> top_layer_states{NVE_TOP_LAYER_STATE_NONE, NVE_TOP_LAYER_STATE_NONE, NVE_TOP_LAYER_STATE_NONE,
                                          NVE_TOP_LAYER_STATE_NONE};
  std::array<uint8_t, 4> focusable{};
  std::array<uint8_t, 64> image_dest{};
  std::array<uint8_t, 16> value_gen{};
  std::array<uint8_t, 4> zero_scalar{};
  std::array<NveSceneFact, 7> facts{{
      {nve::host::SCENE_FACT_TOP_LAYER_STATES_ID, 1u, 4u, top_layer_states.data()},
      {nve::host::SCENE_FACT_CLOSE_TARGET_ID, 4u, 1u, zero_scalar.data()},
      {nve::host::SCENE_FACT_TOPMOST_MODAL_ID, 4u, 1u, zero_scalar.data()},
      {nve::host::SCENE_FACT_BOX_KINDS_ID, 1u, 4u, box_kinds.data()},
      {nve::host::SCENE_FACT_FOCUSABLE_ID, 1u, 4u, focusable.data()},
      {nve::host::SCENE_FACT_IMAGE_DEST_RECT_ID, 16u, 4u, image_dest.data()},
      {nve::host::SCENE_FACT_VALUE_GENERATION_ID, 4u, 4u, value_gen.data()},
  }};

  NveSceneView view{};
  view.schema_hash = NVE_RUNTIME_SCHEMA_HASH;
  view.frame_id = 1u;
  view.scene_epoch = 1u;
  view.node_capacity = 4u;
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

  DateTextTable dt;
  dt.bind(*scene);
  CHECK(dt.has(1u) && !dt.has(0u));
  const DateTextData decoded = dt.at(*scene, 1u);
  CHECK(decoded.start_epoch_s == 1700000000 && decoded.target_epoch_s == 1700000125);
  CHECK(decoded.mode == DateTextMode::BoundedCountdown && decoded.fallback == "0:00");
  // Out-of-range wire enum values (6 and 7) clamp safely to DateTextMode::Timer.
  CHECK(dt.at(*scene, 2u).mode == DateTextMode::Timer);
  CHECK(dt.at(*scene, 3u).mode == DateTextMode::Timer);

  TestJsonWriter sink;
  DateTextEmitOptions opts{};
  opts.font_size_px = 20.0f;
  opts.font_weight = uint16_t{700u};
  opts.color = "accent";
  write_adaptive_card_date_text(sink, *scene, dt, 1u, 1700000060, opts);
  CHECK(JsonValidator::valid(sink.out));
  CHECK(sink.out.find("\"type\":\"TextBlock\"") != std::string::npos);
  CHECK(sink.out.find("\"text\":\"1:05\"") != std::string::npos);
  CHECK(sink.out.find("\"wrap\":true") != std::string::npos);
  CHECK(sink.out.find("\"size\":\"large\"") != std::string::npos);
  CHECK(sink.out.find("\"weight\":\"bolder\"") != std::string::npos);
  CHECK(sink.out.find("\"color\":\"accent\"") != std::string::npos);
}

}  // namespace

int main() {
  test_json_validator_hardening();
  test_all_modes_and_resolve_view_borrowing();
  test_negative_and_extreme_int64_epochs();
  test_typography_bucket_boundaries_and_scene_decode();
  if (g_failures != 0) {
    std::fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("nve_date_text_windows: ok");
  return 0;
}
