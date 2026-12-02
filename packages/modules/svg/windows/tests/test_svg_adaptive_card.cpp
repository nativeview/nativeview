// Tests for `packages/modules/svg/windows` (Adaptive Cards 1.5 `Image` + SVG data-URI emitter).
#include <array>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <limits>
#include <string>
#include <string_view>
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
    bool expect_value = false;
  };
  std::vector<Frame> stack;

  void before_value() {
    if (stack.empty()) return;
    Frame& top = stack.back();
    if (top.is_object) {
      top.expect_value = false;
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
    stack.push_back({true, false, false});
  }
  void end_object() {
    out.push_back('}');
    stack.pop_back();
  }
  void begin_array() {
    before_value();
    out.push_back('[');
    stack.push_back({false, false, false});
  }
  void end_array() {
    out.push_back(']');
    stack.pop_back();
  }
  void key(std::string_view k) {
    Frame& top = stack.back();
    if (top.need_comma) out.push_back(',');
    write_escaped(k);
    out.push_back(':');
    top.expect_value = true;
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

// Minimal strict RFC 8259 JSON syntax validator.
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
        } else if (e != '"' && e != '\\' && e != '/' && e != 'b' && e != 'f' && e != 'n' && e != 'r' && e != 't') {
          return false;
        }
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
    } else {
      while (i < s.size() && s[i] >= '0' && s[i] <= '9') ++i;
    }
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

void push_u32(std::vector<uint8_t>& b, uint32_t v) {
  for (unsigned shift = 0u; shift < 32u; shift += 8u) b.push_back(static_cast<uint8_t>((v >> shift) & 0xFFu));
}

void push_f32(std::vector<uint8_t>& b, float v) {
  uint32_t bits = 0u;
  std::memcpy(&bits, &v, 4u);
  push_u32(b, bits);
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
  // Fixture exercises all 6 opcodes (MoveTo, LineTo, QuadTo, CubicTo, Close, PaintPath).
  CHECK(xml.find('M') != std::string::npos);
  CHECK(xml.find('L') != std::string::npos);
  CHECK(xml.find('Q') != std::string::npos);
  CHECK(xml.find('C') != std::string::npos);
  CHECK(xml.find('Z') != std::string::npos);
  CHECK(xml.find("fill-rule=\"evenodd\"") != std::string::npos);
  CHECK(xml.find("stroke-linecap=\"round\" stroke-linejoin=\"round\"") != std::string::npos);
  // Fixed red fill stays #ff0000; tinted currentColor stroke (204*153+127)/255 = 122 -> 122*1000+127/255 = 478 -> 0.478.
  CHECK(xml.find("fill=\"#ff0000\"") != std::string::npos);
  CHECK(xml.find("rgba(32,96,192,0.478)") != std::string::npos);

  // Mirror directional wraps paths in horizontal flip <g>.
  opts.mirror_horizontal = true;
  std::string mirrored_xml;
  CHECK(write_svg_markup(bytes, opts, mirrored_xml));
  CHECK(mirrored_xml.find("<g transform=\"translate(100 0) scale(-1 1)\">") != std::string::npos);
  CHECK(mirrored_xml.ends_with("</g></svg>"));
}

void test_rejects_over_2kib_and_malformed_streams() {
  using namespace nve::svg::windows;
  const std::vector<uint8_t> fixture_bytes = nve::svg::fixture::picture_bytes();

  // Build a valid op stream whose total size exceeds MAX_SVG_OP_BYTES (2048).
  // Header = 28 B. Each MoveTo = 12 B. 170 MoveTo ops = 2040 B + 28 B + PaintPath (20 B) = 2088 B > 2048 B.
  std::vector<uint8_t> huge;
  const uint32_t move_count = 170u;
  push_u32(huge, move_count + 1u);
  push_u32(huge, 0u);
  push_u32(huge, 0u);
  for (const float v : {0.0f, 0.0f, 24.0f, 24.0f}) push_f32(huge, v);
  for (uint32_t i = 0u; i < move_count; ++i) {
    push_u32(huge, 1u);  // MoveTo
    push_f32(huge, static_cast<float>(i % 24u));
    push_f32(huge, 1.0f);
  }
  push_u32(huge, 6u);  // PaintPath
  push_u32(huge, 1u);
  push_u32(huge, 0xFF000000u);
  push_u32(huge, 0u);
  push_f32(huge, 0.0f);
  CHECK(huge.size() > MAX_SVG_OP_BYTES);
  CHECK(nve::svg::picture::validate(huge).ok());  // structurally valid, must still fail 2 KiB widget cap!

  std::string uri = "stale";
  CHECK(!write_svg_data_uri(huge, SvgEmitOptions{}, uri));
  CHECK(uri.empty());

  // Empty, truncated, unknown opcode, trailing bytes, and tight output budget all fail with zero JSON output.
  TestJsonWriter sink;
  CHECK(!write_adaptive_card_image(sink, {}));
  CHECK(sink.out.empty());
  for (size_t cut = 0u; cut < fixture_bytes.size(); cut += 7u) {
    CHECK(!write_adaptive_card_image(sink, std::span<const uint8_t>(fixture_bytes.data(), cut)));
    CHECK(sink.out.empty());
  }
  std::vector<uint8_t> bad_op = fixture_bytes;
  bad_op[28] = 99u;
  CHECK(!write_adaptive_card_image(sink, bad_op));
  CHECK(sink.out.empty());

  AdaptiveCardImageOptions tight{};
  tight.svg.max_data_uri_bytes = 64u;
  CHECK(!write_adaptive_card_image(sink, fixture_bytes, tight));
  CHECK(sink.out.empty());

#ifndef _WIN32
  std::string png_uri = "stale";
  CHECK(!try_rasterize_svg_png_data_uri(fixture_bytes, SvgEmitOptions{}, png_uri));
  CHECK(png_uri.empty());
#endif
}

void test_scene_table_decode_and_adaptive_card_json() {
  using namespace nve::svg::windows;
  const std::vector<uint8_t> bytes = nve::svg::fixture::picture_bytes();

  // Build a minimal valid NveSceneView containing a sparse `nve.svg` row on node index 1.
  std::array<NveNodeRow, 2> rows{};
  rows[1].flags = NVE_NODE_ROW_FLAG_LIVE;
  rows[1].table_set[0] = 1u;  // slot 0
  std::array<NveLayoutRect, 2> rects{};

  // `nve.svg` sparse row (3 words): picture=42, tint=Some(0xFF112233), mirror_directional=true.
  std::array<uint32_t, 3> svg_words{42u, 0x3u, 0xFF112233u};  // bit0=tint present, bit1=mirror_directional
  std::array<uint32_t, 1> owners{nve::host::make_node_id(1u, 0u)};
  std::array<uint32_t, 1> dir{0u};
  std::array<uint32_t, NVE_ROW_INDEX_PAGE_LEN> page{};
  page[1] = 1u;  // row 0 + 1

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
  const std::optional<nve::host::SceneReader> scene = nve::host::SceneReader::open(&view, nve::host::Key64{NVE_RUNTIME_SCHEMA_HASH}, &err);
  CHECK(scene.has_value() && err == nve::host::SceneError::None);
  if (!scene) return;

  SvgNodeTable table;
  table.bind(*scene);
  CHECK(table.has(1u) && !table.has(0u));
  const SvgNodeData decoded = table.at(1u);
  CHECK(decoded.picture == 42u);
  CHECK(decoded.tint == 0xFF112233u);
  CHECK(decoded.mirror_directional);

  TestJsonWriter sink;
  AdaptiveCardImageOptions opts{};
  opts.svg.width_px = 24.0f;
  opts.svg.height_px = 24.0f;
  opts.alt_text = "Weather \"Sun\" Icon";
  opts.horizontal_alignment = "center";
  CHECK(write_adaptive_card_image(sink, table, 1u, bytes, opts));
  CHECK(JsonValidator::valid(sink.out));
  CHECK(sink.out.find("\"type\":\"Image\"") != std::string::npos);
  CHECK(sink.out.find("\"url\":\"data:image/svg+xml;base64,") != std::string::npos);
  CHECK(sink.out.find("\"width\":\"24px\"") != std::string::npos);
  CHECK(sink.out.find("\"height\":\"24px\"") != std::string::npos);
  CHECK(sink.out.find("\"altText\":\"Weather \\\"Sun\\\" Icon\"") != std::string::npos);
  CHECK(sink.out.find("\"horizontalAlignment\":\"center\"") != std::string::npos);
}

}  // namespace

int main() {
  test_fixture_all_6_opcodes_and_base64_svg();
  test_rejects_over_2kib_and_malformed_streams();
  test_scene_table_decode_and_adaptive_card_json();
  if (g_failures != 0) {
    std::fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("nve_svg_windows: ok");
  return 0;
}
