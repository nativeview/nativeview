// Tests for `packages/modules/date-text/windows` (Adaptive Cards 1.5 `DateText` emitter).
#include <array>
#include <charconv>
#include <cstdio>
#include <limits>
#include <string>
#include <string_view>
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

static_assert(nve::date_text::windows::JsonSink<TestJsonWriter>);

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

void test_all_modes_and_fallback_override() {
  using namespace nve::date_text::windows;

  // BoundedCountdown clamps at 0:00 and respects start_epoch_s.
  CHECK(format_at(DateTextData{1000, 1095, DateTextMode::BoundedCountdown, "--"}, 900) == "1:35");
  CHECK(format_at(DateTextData{1000, 1095, DateTextMode::BoundedCountdown, "--"}, 1030) == "1:05");
  CHECK(format_at(DateTextData{1000, 1095, DateTextMode::BoundedCountdown, "--"}, 1095) == "0:00");
  CHECK(format_at(DateTextData{1000, 1095, DateTextMode::BoundedCountdown, "--"}, 2000) == "0:00");
  CHECK(format_at(DateTextData{0, 0, DateTextMode::BoundedCountdown, "Done"}, 2000) == "Done");
  CHECK(format_at(DateTextData{0, 0, DateTextMode::BoundedCountdown, ""}, 2000) == "0:00");

  // Timer counts elapsed from start or distance to/from target.
  CHECK(format_at(DateTextData{1000, 0, DateTextMode::Timer, "--"}, 4665) == "1:01:05");
  CHECK(format_at(DateTextData{0, 1060, DateTextMode::Timer, "--"}, 1000) == "1:00");
  CHECK(format_at(DateTextData{0, 1060, DateTextMode::Timer, "--"}, 1075) == "0:15");
  CHECK(format_at(DateTextData{0, 0, DateTextMode::Timer, "Idle"}, 1000) == "Idle");
  CHECK(format_at(DateTextData{0, 0, DateTextMode::Timer, ""}, 1000) == "0:00");

  // Relative & Offset (including fallback when target == 0).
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

  // UTC Time & Date (leap day 2024-02-29T14:05:09Z = 1709215509).
  CHECK(format_at(DateTextData{0, 1709215509, DateTextMode::Time, ""}, 0) == "14:05");
  CHECK(format_at(DateTextData{0, 1709215509, DateTextMode::Date, ""}, 0) == "2024-02-29");
  CHECK(format_at(DateTextData{0, 0, DateTextMode::Time, "--:--"}, 0) == "--:--");
  CHECK(format_at(DateTextData{0, 0, DateTextMode::Date, "TBD"}, 0) == "TBD");
}

void test_negative_and_extreme_int64_epochs() {
  using namespace nve::date_text::windows;
  constexpr int64_t kMin = std::numeric_limits<int64_t>::min();
  constexpr int64_t kMax = std::numeric_limits<int64_t>::max();

  // Pre-1970 and negative year transitions matching `nve-date-text`.
  CHECK(format_at(DateTextData{0, -1, DateTextMode::Date, ""}, 0) == "1969-12-31");
  CHECK(format_at(DateTextData{0, -1, DateTextMode::Time, ""}, 0) == "23:59");
  CHECK(format_at(DateTextData{0, -62167219200LL, DateTextMode::Date, ""}, 0) == "0000-01-01");
  CHECK(format_at(DateTextData{0, -62167219201LL, DateTextMode::Date, ""}, 0) == "-0001-12-31");

  // INT64_MIN / INT64_MAX must never overflow or produce invalid components.
  for (const int64_t epoch : {kMin, kMax}) {
    const UtcComponents c = utc_components(epoch);
    CHECK(c.month >= 1u && c.month <= 12u);
    CHECK(c.day >= 1u && c.day <= 31u);
    CHECK(c.hour < 24u && c.minute < 60u && c.second < 60u);
    if (epoch == kMin) CHECK(c.year < 0);
    if (epoch == kMax) CHECK(c.year > 0);
    CHECK(!format_at(DateTextData{0, epoch, DateTextMode::Date, ""}, 0).empty());
    CHECK(format_at(DateTextData{0, epoch, DateTextMode::Time, ""}, 0).size() == 5u);
  }
  CHECK(!format_at(DateTextData{kMin, kMax, DateTextMode::Timer, ""}, 0).empty());
  CHECK(!format_at(DateTextData{kMin, kMax, DateTextMode::BoundedCountdown, ""}, kMin).empty());
  CHECK(format_at(DateTextData{kMin, kMax, DateTextMode::BoundedCountdown, ""}, kMax) == "0:00");
  CHECK(format_at(DateTextData{0, kMax, DateTextMode::Offset, ""}, kMin).starts_with('+'));
  CHECK(format_at(DateTextData{0, kMin, DateTextMode::Offset, ""}, kMax).starts_with('-'));
  CHECK(!format_at(DateTextData{0, kMax, DateTextMode::Relative, ""}, kMin).empty());
}

void test_typography_bucket_boundaries_and_scene_decode() {
  using namespace nve::date_text::windows;

  // Font size boundaries: <=12 small, 13..15 default, 16..18 medium, 19..24 large, >=25 extraLarge.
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
  CHECK(map_font_size_bucket(std::numeric_limits<float>::quiet_NaN()) == "default");
  CHECK(map_font_size_bucket(-4.0f) == "default");

  // Font weight boundaries: <=300 lighter, 301..599 default, >=600 bolder.
  CHECK(map_font_weight_bucket(100u) == "lighter");
  CHECK(map_font_weight_bucket(300u) == "lighter");
  CHECK(map_font_weight_bucket(301u) == "default");
  CHECK(map_font_weight_bucket(400u) == "default");
  CHECK(map_font_weight_bucket(599u) == "default");
  CHECK(map_font_weight_bucket(600u) == "bolder");
  CHECK(map_font_weight_bucket(900u) == "bolder");

  // End-to-end SceneReader + DateTextTable decode + AC 1.5 TextBlock emission.
  const std::string text_slab = "0:00";
  std::array<NveNodeRow, 2> rows{};
  rows[1].flags = NVE_NODE_ROW_FLAG_LIVE;
  rows[1].table_set[0] = 1u;
  std::array<NveLayoutRect, 2> rects{};

  const uint64_t start_s = 1700000000ULL;
  const uint64_t target_s = 1700000125ULL;
  // `nve.date_text` (7 words): start(lo,hi), target(lo,hi), mode, fallback(off,len).
  std::array<uint32_t, 7> words{
      static_cast<uint32_t>(start_s & 0xFFFFFFFFULL),
      static_cast<uint32_t>(start_s >> 32u),
      static_cast<uint32_t>(target_s & 0xFFFFFFFFULL),
      static_cast<uint32_t>(target_s >> 32u),
      NVE_DATE_TEXT_MODE_BOUNDED_COUNTDOWN,
      0u,
      4u,
  };
  std::array<uint32_t, 1> owners{nve::host::make_node_id(1u, 0u)};
  std::array<uint32_t, 1> dir{0u};
  std::array<uint32_t, NVE_ROW_INDEX_PAGE_LEN> page{};
  page[1] = 1u;

  NveTableView tbl{};
  tbl.key_lo = static_cast<uint32_t>(NVE_TABLE_DATE_TEXT_KEY & 0xFFFFFFFFULL);
  tbl.key_hi = static_cast<uint32_t>(NVE_TABLE_DATE_TEXT_KEY >> 32u);
  tbl.slot = 0u;
  tbl.words = NVE_TABLE_DATE_TEXT_WORDS;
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

  DateTextTable dt;
  dt.bind(*scene);
  CHECK(dt.has(1u) && !dt.has(0u));
  const DateTextData decoded = dt.at(*scene, 1u);
  CHECK(decoded.start_epoch_s == 1700000000);
  CHECK(decoded.target_epoch_s == 1700000125);
  CHECK(decoded.mode == DateTextMode::BoundedCountdown);
  CHECK(decoded.fallback == "0:00");

  TestJsonWriter sink;
  DateTextEmitOptions opts{};
  opts.font_size_px = 20.0f;
  opts.font_weight = 700u;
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
  test_all_modes_and_fallback_override();
  test_negative_and_extreme_int64_epochs();
  test_typography_bucket_boundaries_and_scene_decode();
  if (g_failures != 0) {
    std::fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("nve_date_text_windows: ok");
  return 0;
}
