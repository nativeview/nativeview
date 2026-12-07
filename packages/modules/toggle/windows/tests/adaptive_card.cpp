// Tests for `packages/modules/toggle/windows` (Adaptive Cards 1.5 `Toggle` emitter).
#include <array>
#include <charconv>
#include <cstdio>
#include <functional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include <nv/toggle/windows/adaptive_card.hpp>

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

static_assert(nv::toggle::windows::JsonSink<TestJsonWriter>);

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
  CHECK(!JsonValidator::valid("{\"a\":\"\\z\"}"));
  CHECK(!JsonValidator::valid("{\"a\":\"\\u123_\"}"));
}

void test_checked_unchecked_enabled_disabled_and_overloads() {
  using namespace nv::toggle::windows;

  // Enabled unchecked toggle -> passes `next_checked = true` to selectAction and emits Action.Execute.
  {
    TestJsonWriter sink;
    bool callback_called = false;
    bool received_next = false;
    ToggleData data{false, false, "Do Not \"Disturb\"\nMode", std::nullopt};
    write_adaptive_card_toggle(sink, data, ToggleEmitOptions{}, [&](TestJsonWriter& w, bool next_checked) {
      callback_called = true;
      received_next = next_checked;
      write_execute_select_action(w, "nv.action", data.label, [&](TestJsonWriter& dw) {
        dw.begin_object();
        dw.key("targetValue");
        dw.boolean(next_checked);
        dw.end_object();
      });
    });
    CHECK(callback_called && received_next == true);
    CHECK(JsonValidator::valid(sink.out));
    CHECK(sink.out.find("Input.Toggle") == std::string::npos);
    CHECK(sink.out.find("\"type\":\"Container\"") != std::string::npos);
    CHECK(sink.out.find("\"showBorder\":true") != std::string::npos);
    CHECK(sink.out.find("\"roundedCorners\":true") != std::string::npos);
    CHECK(sink.out.find("\"style\":\"default\"") != std::string::npos);
    CHECK(sink.out.find("\"selectAction\":{\"type\":\"Action.Execute\"") != std::string::npos);
    CHECK(sink.out.find("\"associatedInputs\":\"none\"") != std::string::npos);
    CHECK(sink.out.find("\"targetValue\":true") != std::string::npos);
    CHECK(sink.out.find("\"text\":\"Do Not \\\"Disturb\\\"\\nMode\"") != std::string::npos);
    CHECK(sink.out.find("\"wrap\":true") != std::string::npos);
  }

  // Enabled checked toggle -> `style: "accent"`, `next_checked = false`, checkmark indicator.
  {
    TestJsonWriter sink;
    bool received_next = true;
    ToggleData data{true, false, "Wi-Fi", std::nullopt};
    write_adaptive_card_toggle(sink, data, ToggleEmitOptions{}, [&](TestJsonWriter& w, bool next_checked) {
      received_next = next_checked;
      write_execute_select_action(w, "nv.action", "Toggle Wi-Fi");
    });
    CHECK(received_next == false);
    CHECK(JsonValidator::valid(sink.out));
    CHECK(sink.out.find("Input.Toggle") == std::string::npos);
    CHECK(sink.out.find("\"style\":\"accent\"") != std::string::npos);
    CHECK(sink.out.find("\xE2\x9C\x93") != std::string::npos);
    CHECK(sink.out.find("\"selectAction\":") != std::string::npos);
  }

  // Disabled toggle -> MUST omit `selectAction`, MUST NOT invoke callback, NEVER emits Input.Toggle.
  {
    TestJsonWriter sink;
    bool callback_called = false;
    ToggleData data{true, true, "Airplane Mode", std::nullopt};
    write_adaptive_card_toggle(sink, data, ToggleEmitOptions{}, [&](TestJsonWriter& w, bool) {
      callback_called = true;
      write_execute_select_action(w, "nv.action");
    });
    CHECK(!callback_called);
    CHECK(JsonValidator::valid(sink.out));
    CHECK(sink.out.find("Input.Toggle") == std::string::npos);
    CHECK(sink.out.find("selectAction") == std::string::npos);
    CHECK(sink.out.find("\"style\":\"emphasis\"") != std::string::npos);
    CHECK(sink.out.find("\"isSubtle\":true") != std::string::npos);
  }

  // Empty std::function callback on enabled toggle omits `selectAction` cleanly.
  {
    TestJsonWriter sink;
    std::function<void(TestJsonWriter&, bool)> empty_cb;
    write_adaptive_card_toggle(sink, ToggleData{false, false, "Inert", std::nullopt}, ToggleEmitOptions{}, empty_cb);
    CHECK(JsonValidator::valid(sink.out));
    CHECK(sink.out.find("selectAction") == std::string::npos);
    CHECK(sink.out.find("Input.Toggle") == std::string::npos);
  }

  // Empty label emits only the indicator column (1 Column, 1 TextBlock).
  {
    TestJsonWriter sink;
    write_adaptive_card_toggle(sink, ToggleData{true, false, "", std::nullopt}, ToggleEmitOptions{});
    CHECK(JsonValidator::valid(sink.out));
    CHECK(count_occurrences(sink.out, "\"type\":\"Column\"") == 1u);
    CHECK(count_occurrences(sink.out, "\"type\":\"TextBlock\"") == 1u);
    CHECK(sink.out.find("selectAction") == std::string::npos);
  }

  // 1-arg `selectAction(Sink&)` branch + empty `write_data` callback in `write_execute_select_action`.
  {
    TestJsonWriter sink;
    bool one_arg_called = false;
    std::function<void(TestJsonWriter&)> empty_data_fn;
    write_adaptive_card_toggle(sink, ToggleData{false, false, "Bluetooth", std::nullopt}, ToggleEmitOptions{},
                               [&](TestJsonWriter& w) {
                                 one_arg_called = true;
                                 write_execute_select_action(w, "nv.bt", "Toggle BT", empty_data_fn);
                               });
    CHECK(one_arg_called);
    CHECK(JsonValidator::valid(sink.out));
    CHECK(sink.out.find("\"verb\":\"nv.bt\"") != std::string::npos);
    CHECK(sink.out.find("\"associatedInputs\":\"none\"") != std::string::npos);
    CHECK(sink.out.find("\"data\":") == std::string::npos);
  }

  // Inert 3-arg overload emits no `selectAction`.
  {
    TestJsonWriter sink;
    ToggleEmitOptions custom{};
    custom.unchecked_style = "attention";
    write_adaptive_card_toggle(sink, ToggleData{false, false, "Read Only", std::nullopt}, custom);
    CHECK(JsonValidator::valid(sink.out));
    CHECK(sink.out.find("\"style\":\"attention\"") != std::string::npos);
    CHECK(sink.out.find("selectAction") == std::string::npos);
  }
}

void test_scene_table_decode_roundtrip_and_missing_defaults() {
  using namespace nv::toggle::windows;

  const std::string text_slab = "Focus Assist";
  std::array<NvNodeRow, 2> rows{};
  rows[1].flags = NV_NODE_ROW_FLAG_LIVE;
  rows[1].table_set[0] = 1u;
  std::array<NvLayoutRect, 2> rects{};

  std::array<uint32_t, NV_TABLE_TOGGLE_WORDS> words{};
  words[NV_TABLE_TOGGLE_CHECKED.word] |= (1u << NV_TABLE_TOGGLE_CHECKED.shift);
  words[NV_TABLE_TOGGLE_LABEL.word] = 0u;
  words[NV_TABLE_TOGGLE_LABEL.word + 1u] = static_cast<uint32_t>(text_slab.size());
  words[NV_TABLE_TOGGLE_TINT.word] |= (1u << NV_TABLE_TOGGLE_TINT.shift);
  words[NV_TABLE_TOGGLE_TINT.val_word] = 0xFF59C734u;
  std::array<uint32_t, 1> owners{nv::host::make_node_id(1u, 0u)};
  std::array<uint32_t, 1> dir{0u};
  std::array<uint32_t, NV_ROW_INDEX_PAGE_LEN> page{};
  page[1] = 1u;

  NvTableView tbl{};
  tbl.key_lo = static_cast<uint32_t>(NV_TABLE_TOGGLE_KEY & 0xFFFFFFFFULL);
  tbl.key_hi = static_cast<uint32_t>(NV_TABLE_TOGGLE_KEY >> 32u);
  tbl.slot = 0u;
  tbl.words = NV_TABLE_TOGGLE_WORDS;
  tbl.row_count = 1u;
  tbl.rows = words.data();
  tbl.owners = owners.data();
  tbl.row_index_dir = dir.data();
  tbl.row_index_dir_len = 1u;
  tbl.row_index_pages = page.data();
  tbl.row_index_page_count = 1u;

  std::array<uint8_t, 2> box_kinds{NV_BOX_KIND_BOX, NV_BOX_KIND_BOX};
  std::array<uint8_t, 2> top_layer_states{NV_TOP_LAYER_STATE_NONE, NV_TOP_LAYER_STATE_NONE};
  std::array<uint8_t, 2> focusable{0u, 0u};
  std::array<uint8_t, 2> layout_direction{NV_LAYOUT_DIR_LTR, NV_LAYOUT_DIR_LTR};
  std::array<uint8_t, 4> zero_scalar{};
  std::array<NvSceneFact, 7> facts{{
      {nv::host::SCENE_FACT_TOP_LAYER_STATES_ID, 1u, 2u, top_layer_states.data()},
      {nv::host::SCENE_FACT_CLOSE_TARGET_ID, 4u, 1u, zero_scalar.data()},
      {nv::host::SCENE_FACT_TOPMOST_MODAL_ID, 4u, 1u, zero_scalar.data()},
      {nv::host::SCENE_FACT_BOX_KINDS_ID, 1u, 2u, box_kinds.data()},
      {nv::host::SCENE_FACT_FOCUSABLE_ID, 1u, 2u, focusable.data()},
      {nv::host::SCENE_FACT_LAYOUT_DIRECTION_ID, 1u, 2u, layout_direction.data()},
      {nv::host::SCENE_FACT_BACK_HANDLER_ID, 4u, 1u, zero_scalar.data()},
  }};

  NvSceneView view{};
  view.schema_hash = NV_RUNTIME_SCHEMA_HASH;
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

  const std::optional<nv::host::SceneReader> scene = nv::host::SceneReader::open(&view);
  CHECK(scene.has_value());
  if (!scene) return;

  ToggleTable tt;
  tt.bind(*scene);
  CHECK(tt.has(1u) && !tt.has(0u));
  const ToggleData decoded = tt.at(*scene, 1u);
  CHECK(decoded.checked && !decoded.disabled);
  CHECK(decoded.label == "Focus Assist");
  CHECK(decoded.tint && decoded.tint->packed == 0xFF59C734u);

  const ToggleData def = tt.at(*scene, 0u);
  CHECK(!def.checked && !def.disabled && def.label.empty() && !def.tint.has_value());

  TestJsonWriter sink;
  write_adaptive_card_toggle(sink, *scene, tt, 1u, ToggleEmitOptions{}, [](TestJsonWriter& w, bool next) {
    write_execute_select_action(w, "nv.toggle", "Focus Assist", [next](TestJsonWriter& dw) {
      dw.begin_object();
      dw.key("next");
      dw.boolean(next);
      dw.end_object();
    });
  });
  CHECK(JsonValidator::valid(sink.out));
  CHECK(sink.out.find("Input.Toggle") == std::string::npos);
  CHECK(sink.out.find("\"text\":\"Focus Assist\"") != std::string::npos);
  CHECK(sink.out.find("\"next\":false") != std::string::npos);
}

}  // namespace

int main() {
  test_json_validator_hardening();
  test_checked_unchecked_enabled_disabled_and_overloads();
  test_scene_table_decode_roundtrip_and_missing_defaults();
  if (g_failures != 0) {
    std::fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("nv_toggle_windows: ok");
  return 0;
}
