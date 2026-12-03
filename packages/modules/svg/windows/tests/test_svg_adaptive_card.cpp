// Tests for `packages/modules/svg/windows` (Adaptive Cards 1.5 `Image` + SVG data-URI emitter).
#include <array>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <limits>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include <nve/host/scene_reader.hpp>
#include <nve/svg/windows/adaptive_card.hpp>
#include <nve_svg_native_fixture.hpp>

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

static_assert(nve::svg::windows::JsonSink<TestJsonWriter>);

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

std::string extract_svg_from_json(std::string_view json) {
  static constexpr std::string_view kNeedle = "\"url\":\"data:image/svg+xml;base64,";
  const size_t pos = json.find(kNeedle);
  if (pos == std::string_view::npos) return {};
  const size_t start = pos + kNeedle.size();
  const size_t end = json.find('"', start);
  if (end == std::string_view::npos) return {};
  return decode_base64(json.substr(start, end - start));
}

void push_u32(std::vector<uint8_t>& b, uint32_t v) {
  for (unsigned shift = 0u; shift < 32u; shift += 8u) b.push_back(static_cast<uint8_t>((v >> shift) & 0xFFu));
}

void push_f32(std::vector<uint8_t>& b, float v) {
  uint32_t bits = 0u;
  std::memcpy(&bits, &v, 4u);
  push_u32(b, bits);
}

std::vector<uint8_t> make_simple_picture(float vx, float vy, float vw, float vh) {
  std::vector<uint8_t> b;
  push_u32(b, 3u);
  push_u32(b, 0u);
  push_u32(b, 0u);
  for (const float v : {vx, vy, vw, vh}) push_f32(b, v);
  push_u32(b, 1u);  // MoveTo
  push_f32(b, vx);
  push_f32(b, vy);
  push_u32(b, 2u);  // LineTo
  push_f32(b, vx + 10.0f);
  push_f32(b, vy + 10.0f);
  push_u32(b, 6u);  // PaintPath (fill=currentColor)
  push_u32(b, nve::svg::kPaintFill | nve::svg::kPaintFillCurrentColor);
  push_u32(b, 0xFF000000u);
  push_u32(b, 0u);
  push_f32(b, 0.0f);
  return b;
}

void test_json_validator_hardening() {
  CHECK(JsonValidator::valid("{\"a\":0,\"b\":\"\\u0041\\n\"}"));
  CHECK(!JsonValidator::valid("{\"a\":1,\"a\":2}"));      // duplicate key
  CHECK(!JsonValidator::valid("{\"a\":00}"));             // leading zero
  CHECK(!JsonValidator::valid("{\"a\":0123}"));           // leading zero
  CHECK(!JsonValidator::valid("{\"a\":\"\\x\"}"));        // invalid escape
  CHECK(!JsonValidator::valid("{\"a\":\"\\u123g\"}"));    // non-hex unicode escape
  CHECK(!JsonValidator::valid("{\"a\":\"\\u12\"}"));      // truncated unicode escape
}

void test_fixture_all_6_opcodes_and_base64_svg() {
  using namespace nve::svg::windows;
  const std::vector<uint8_t> bytes = nve::svg::fixture::picture_bytes();
  CHECK(bytes.size() <= MAX_SVG_OP_BYTES);

  std::string uri;
  float w = 0.0f, h = 0.0f;
  SvgEmitOptions opts{};
  opts.width_px = 32.0f;
  opts.height_px = 40.0f;
  opts.tint = nve::svg::fixture::tint();  // 0xCCC06020 -> r=32 g=96 b=192 a=204
  CHECK(write_svg_data_uri(bytes, opts, uri, &w, &h));
  CHECK(w == 32.0f && h == 40.0f);
  static constexpr std::string_view kPrefix = "data:image/svg+xml;base64,";
  CHECK(uri.starts_with(kPrefix));

  const std::string xml = decode_base64(std::string_view(uri).substr(kPrefix.size()));
  CHECK(xml.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"32\" height=\"40\" viewBox=\"0 0 100 100\">"));
  CHECK(xml.ends_with("</svg>"));
  CHECK(xml.find('M') != std::string::npos);
  CHECK(xml.find('L') != std::string::npos);
  CHECK(xml.find('Q') != std::string::npos);
  CHECK(xml.find('C') != std::string::npos);
  CHECK(xml.find('Z') != std::string::npos);
  CHECK(xml.find("fill-rule=\"evenodd\"") != std::string::npos);
  CHECK(xml.find("stroke-linecap=\"round\" stroke-linejoin=\"round\"") != std::string::npos);
  CHECK(xml.find("fill=\"#ff0000\"") != std::string::npos);
  CHECK(xml.find("rgba(32,96,192,0.478)") != std::string::npos);

  // Streaming base64 matches `write_svg_markup` verbatim and respects exact budget boundaries.
  std::string direct_xml;
  CHECK(write_svg_markup(bytes, opts, direct_xml));
  CHECK(xml == direct_xml);
  SvgEmitOptions exact = opts;
  exact.max_data_uri_bytes = uri.size();
  std::string exact_uri;
  CHECK(write_svg_data_uri(bytes, exact, exact_uri) && exact_uri == uri);
  exact.max_data_uri_bytes = uri.size() - 1u;
  CHECK(!write_svg_data_uri(bytes, exact, exact_uri) && exact_uri.empty());

  // Mirror translation computed in `double` without the `1e6` float clamp.
  const std::vector<uint8_t> big_vb = make_simple_picture(600000.0f, 0.0f, 100000.0f, 100.0f);
  SvgEmitOptions mirror_opts{};
  mirror_opts.mirror_horizontal = true;
  std::string mirrored_xml;
  CHECK(write_svg_markup(big_vb, mirror_opts, mirrored_xml));
  CHECK(mirrored_xml.find("<g transform=\"translate(1300000 0) scale(-1 1)\">") != std::string::npos);
  CHECK(mirrored_xml.ends_with("</g></svg>"));
}

void test_rejects_malformed_and_extreme_dimensions() {
  using namespace nve::svg::windows;
  const std::vector<uint8_t> fixture_bytes = nve::svg::fixture::picture_bytes();

  // Structurally valid stream exceeding MAX_SVG_OP_BYTES (2048 B) is rejected.
  std::vector<uint8_t> huge;
  const uint32_t move_count = 170u;
  push_u32(huge, move_count + 1u);
  push_u32(huge, 0u);
  push_u32(huge, 0u);
  for (const float v : {0.0f, 0.0f, 24.0f, 24.0f}) push_f32(huge, v);
  for (uint32_t i = 0u; i < move_count; ++i) {
    push_u32(huge, 1u);
    push_f32(huge, static_cast<float>(i % 24u));
    push_f32(huge, 1.0f);
  }
  push_u32(huge, 6u);
  push_u32(huge, 1u);
  push_u32(huge, 0xFF000000u);
  push_u32(huge, 0u);
  push_f32(huge, 0.0f);
  CHECK(huge.size() > MAX_SVG_OP_BYTES && nve::svg::picture::validate(huge).ok());
  std::string uri = "stale";
  CHECK(!write_svg_data_uri(huge, SvgEmitOptions{}, uri) && uri.empty());

  TestJsonWriter sink;
  CHECK(!write_adaptive_card_image(sink, {}) && sink.out.empty());
  for (size_t cut = 0u; cut < fixture_bytes.size(); cut += 7u) {
    CHECK(!write_adaptive_card_image(sink, std::span<const uint8_t>(fixture_bytes.data(), cut)) && sink.out.empty());
  }
  // Trailing bytes, unaligned length, unknown opcode, non-finite floats, tiny viewBox <= 1e-6f.
  std::vector<uint8_t> trailing = fixture_bytes;
  trailing.insert(trailing.end(), {0u, 0u, 0u, 0u});
  CHECK(!write_adaptive_card_image(sink, trailing) && sink.out.empty());
  std::vector<uint8_t> unaligned = fixture_bytes;
  unaligned.push_back(0u);
  CHECK(!write_adaptive_card_image(sink, unaligned) && sink.out.empty());
  std::vector<uint8_t> bad_op = fixture_bytes;
  bad_op[28] = 99u;
  CHECK(!write_adaptive_card_image(sink, bad_op) && sink.out.empty());
  std::vector<uint8_t> nan_coord = fixture_bytes;
  const float nan = std::numeric_limits<float>::quiet_NaN();
  const float inf = std::numeric_limits<float>::infinity();
  std::memcpy(&nan_coord[32], &nan, 4u);
  CHECK(!write_adaptive_card_image(sink, nan_coord) && sink.out.empty());
  std::vector<uint8_t> inf_vb = fixture_bytes;
  std::memcpy(&inf_vb[20], &inf, 4u);
  CHECK(!write_adaptive_card_image(sink, inf_vb) && sink.out.empty());
  const std::vector<uint8_t> tiny_vb = make_simple_picture(0.0f, 0.0f, 1e-7f, 10.0f);
  CHECK(!write_adaptive_card_image(sink, tiny_vb) && sink.out.empty());

  AdaptiveCardImageOptions tight{};
  tight.svg.max_data_uri_bytes = 64u;
  CHECK(!write_adaptive_card_image(sink, fixture_bytes, tight) && sink.out.empty());
  tight.svg.max_data_uri_bytes = 10u;  // shorter than prefix
  CHECK(!write_adaptive_card_image(sink, fixture_bytes, tight) && sink.out.empty());

  // Extreme width_px = 1e20f clamps to 4096px (never overflows lround to 1px); NaN/<=0 falls back to viewBox.
  {
    TestJsonWriter dim_sink;
    AdaptiveCardImageOptions extreme{};
    extreme.svg.width_px = 1e20f;
    extreme.svg.height_px = nan;
    CHECK(write_adaptive_card_image(dim_sink, fixture_bytes, extreme));
    CHECK(JsonValidator::valid(dim_sink.out));
    CHECK(dim_sink.out.find("\"width\":\"4096px\"") != std::string::npos);
    CHECK(dim_sink.out.find("\"height\":\"100px\"") != std::string::npos);
  }
  {
    TestJsonWriter neg_sink;
    AdaptiveCardImageOptions neg{};
    neg.svg.width_px = -5.0f;
    neg.svg.height_px = 0.0f;
    CHECK(write_adaptive_card_image(neg_sink, fixture_bytes, neg));
    CHECK(JsonValidator::valid(neg_sink.out));
    CHECK(neg_sink.out.find("\"width\":\"100px\"") != std::string::npos);
    CHECK(neg_sink.out.find("\"height\":\"100px\"") != std::string::npos);
  }
  // `prefer_png_fallback = true` falls back cleanly to inline SVG data-URI on non-Windows hosts.
  {
    TestJsonWriter png_sink;
    AdaptiveCardImageOptions png_opts{};
    png_opts.prefer_png_fallback = true;
    png_opts.svg.width_px = 24.0f;
    png_opts.svg.height_px = 24.0f;
    CHECK(write_adaptive_card_image(png_sink, fixture_bytes, png_opts));
    CHECK(JsonValidator::valid(png_sink.out));
#ifndef _WIN32
    CHECK(png_sink.out.find("\"url\":\"data:image/svg+xml;base64,") != std::string::npos);
    std::string png_uri = "stale";
    CHECK(!try_rasterize_svg_png_data_uri(fixture_bytes, SvgEmitOptions{}, png_uri) && png_uri.empty());
#endif
  }
}

void test_scene_table_decode_tint_and_ltr_vs_rtl_mirroring() {
  using namespace nve::svg::windows;
  const std::vector<uint8_t> bytes = nve::svg::fixture::picture_bytes();

  std::array<NveNodeRow, 2> rows{};
  rows[1].flags = NVE_NODE_ROW_FLAG_LIVE;
  rows[1].table_set[0] = 1u;
  std::array<NveLayoutRect, 2> rects{};

  // `nve.svg` sparse row (3 words): picture=42, tint=Some(0xFF332211 -> r=0x11,g=0x22,b=0x33), mirror_directional=true.
  std::array<uint32_t, 3> svg_words{42u, 0x3u, 0xFF332211u};
  std::array<uint32_t, 1> owners{nve::host::make_node_id(1u, 0u)};
  std::array<uint32_t, 1> dir{0u};
  std::array<uint32_t, NVE_ROW_INDEX_PAGE_LEN> page{};
  page[1] = 1u;

  NveTableView svg_table{};
  svg_table.key_lo = static_cast<uint32_t>(NVE_TABLE_SVG_KEY & 0xFFFFFFFFULL);
  svg_table.key_hi = static_cast<uint32_t>(NVE_TABLE_SVG_KEY >> 32u);
  svg_table.slot = 0u;
  svg_table.words = NVE_TABLE_SVG_WORDS;
  svg_table.row_count = 1u;
  svg_table.rows = svg_words.data();
  svg_table.owners = owners.data();
  svg_table.row_index_dir = dir.data();
  svg_table.row_index_dir_len = 1u;
  svg_table.row_index_pages = page.data();
  svg_table.row_index_page_count = 1u;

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
  view.tables = &svg_table;
  view.fact_count = static_cast<uint32_t>(facts.size());
  view.facts = facts.data();

  nve::host::SceneError err = nve::host::SceneError::None;
  const std::optional<nve::host::SceneReader> scene =
      nve::host::SceneReader::open(&view, nve::host::Key64{NVE_RUNTIME_SCHEMA_HASH}, &err);
  CHECK(scene.has_value() && err == nve::host::SceneError::None);
  if (!scene) return;

  nve::svg::SvgTable table;
  table.bind(*scene);
  CHECK(table.has(1u) && !table.has(0u));
  const nve::svg::SvgData decoded = table.at(1u);
  CHECK(decoded.picture == 42u && decoded.tint == 0xFF332211u && decoded.mirror_directional);

  // LTR (`is_rtl = false`): tint is applied, MUST NOT mirror even though `mirror_directional == true`.
  {
    TestJsonWriter sink;
    AdaptiveCardImageOptions opts{};
    opts.svg.width_px = 24.0f;
    opts.svg.height_px = 24.0f;
    opts.alt_text = "Weather \"Sun\" Icon";
    opts.horizontal_alignment = "center";
    opts.is_rtl = false;
    CHECK(write_adaptive_card_image(sink, table, 1u, bytes, opts));
    CHECK(JsonValidator::valid(sink.out));
    CHECK(sink.out.find("\"type\":\"Image\"") != std::string::npos);
    CHECK(sink.out.find("\"width\":\"24px\"") != std::string::npos);
    CHECK(sink.out.find("\"height\":\"24px\"") != std::string::npos);
    CHECK(sink.out.find("\"altText\":\"Weather \\\"Sun\\\" Icon\"") != std::string::npos);
    CHECK(sink.out.find("\"horizontalAlignment\":\"center\"") != std::string::npos);

    const std::string xml = extract_svg_from_json(sink.out);
    CHECK(xml.find("fill=\"#112233\"") != std::string::npos);
    CHECK(xml.find("scale(-1 1)") == std::string::npos);
  }

  // RTL (`is_rtl = true`): tint is applied AND directional icon IS horizontally mirrored.
  {
    TestJsonWriter sink;
    AdaptiveCardImageOptions opts{};
    opts.svg.width_px = 24.0f;
    opts.svg.height_px = 24.0f;
    opts.is_rtl = true;
    CHECK(write_adaptive_card_image(sink, table, 1u, bytes, opts));
    CHECK(JsonValidator::valid(sink.out));

    const std::string xml = extract_svg_from_json(sink.out);
    CHECK(xml.find("fill=\"#112233\"") != std::string::npos);
    CHECK(xml.find("<g transform=\"translate(100 0) scale(-1 1)\">") != std::string::npos);
    CHECK(xml.ends_with("</g></svg>"));
  }
}

}  // namespace

int main() {
  test_json_validator_hardening();
  test_fixture_all_6_opcodes_and_base64_svg();
  test_rejects_malformed_and_extreme_dimensions();
  test_scene_table_decode_tint_and_ltr_vs_rtl_mirroring();
  if (g_failures != 0) {
    std::fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("nve_svg_windows: ok");
  return 0;
}
