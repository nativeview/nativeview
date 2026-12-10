// Comprehensive tests for `JsonWriter`, `color_map`, `customization_card`, and
// `AdaptiveCardEmitter` (`packages/modules/widgets/windows`).
#include <bit>
#include <cmath>
#include <cstdio>
#include <limits>
#include <string>
#include <string_view>
#include <vector>

#include <nv/widgets/windows/adaptive_card_emitter.hpp>
#include <nv/widgets/windows/customization_card.hpp>
#include "scene_builder.hpp"

namespace {

using namespace nv::widgets_windows;
using namespace nv::widgets_windows::test_support;

int g_failures = 0;
#define CHECK(cond)                                                               \
  do {                                                                            \
    if (!(cond)) {                                                                \
      std::fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #cond); \
      ++g_failures;                                                               \
    }                                                                             \
  } while (0)

void test_json_writer_rfc8259_and_bounds() {
  // Control char escaping, quotes, backslashes, numbers, booleans.
  JsonWriter w;
  w.begin_object();
  w.key("esc");
  std::string tricky("a\"b\\c\b\f\n\r\t");
  tricky.push_back('\0');
  tricky.push_back('\x1f');
  w.str(tricky);
  w.key("negZero");
  w.number(-0.0);
  w.key("int");
  w.integer(-42);
  w.key("flag");
  w.boolean(true);
  w.end_object();
  CHECK(w.finished());
  const std::string out = w.take_string();
  CHECK(JsonValidator::valid(out));
  CHECK(out.find("\\u0000\\u001f") != std::string::npos);
  CHECK(out.find("\"negZero\":0") != std::string::npos);

  // Non-finite numbers rejected cleanly.
  JsonWriter bad_num;
  bad_num.begin_object();
  bad_num.key("x");
  bad_num.number(std::numeric_limits<double>::quiet_NaN());
  CHECK(!bad_num.ok() && bad_num.error() == JsonWriteError::NonFiniteNumber);

  // Bounded max size guard.
  JsonWriter capped(24u);
  capped.begin_object();
  capped.key("longKey");
  capped.str("0123456789abcdefghijklmnopqrstuvwxyz");
  CHECK(!capped.ok() && capped.error() == JsonWriteError::CapacityExceeded);
  CHECK(capped.size() <= 24u);
  CHECK(capped.take_string().empty());

  // Negative JSON flat parser, base64, and hex checks.
  CHECK(!detail::JsonFlatObjectParser::parse("{\"k\":\"\xFF\"}").has_value());
  CHECK(!detail::JsonFlatObjectParser::parse("{\"k\":\"\\uD800\"}").has_value());
  CHECK(!detail::JsonFlatObjectParser::parse("{\"k\":01}").has_value());
  CHECK(!detail::base64_decode("!!!", 64u).has_value());
  CHECK(!detail::base64_decode("A", 64u).has_value());
  CHECK(!detail::parse_u64_hex("").has_value());
  CHECK(!detail::parse_u64_hex("1234567890abcdef0").has_value());
  CHECK(!detail::parse_u64_hex("zzzz").has_value());
}

void test_family_mapping_and_degradation() {
  CHECK(widget_family_from_windows_size(WindowsWidgetSize::Small) == WidgetFamily::SystemSmall);
  CHECK(widget_family_from_windows_size(WindowsWidgetSize::Medium) == WidgetFamily::SystemMedium);
  CHECK(widget_family_from_windows_size(WindowsWidgetSize::Large) == WidgetFamily::SystemLarge);
  CHECK(windows_size_from_widget_family(WidgetFamily::SystemSmall) == WindowsWidgetSize::Small);
  CHECK(windows_size_from_widget_family(WidgetFamily::SystemMedium) == WindowsWidgetSize::Medium);
  CHECK(windows_size_from_widget_family(WidgetFamily::SystemLarge) == WindowsWidgetSize::Large);
  CHECK(!windows_size_from_widget_family(WidgetFamily::SystemExtraLarge).has_value());
  CHECK(!windows_size_from_widget_family(WidgetFamily::AccessoryCircular).has_value());
  CHECK(!windows_size_from_widget_family(WidgetFamily::AccessoryInline).has_value());
  CHECK(!windows_size_from_widget_family(WidgetFamily::LiveActivityLockScreen).has_value());
  CHECK(!windows_size_from_widget_family(WidgetFamily::LiveActivityDynamicIslandCompactLeading).has_value());
  CHECK(!windows_size_from_widget_family(WidgetFamily::LiveActivityDynamicIslandCompactTrailing).has_value());
  CHECK(!windows_size_from_widget_family(WidgetFamily::LiveActivityDynamicIslandMinimal).has_value());
  CHECK(!windows_size_from_widget_family(WidgetFamily::LiveActivityDynamicIslandExpandedLeading).has_value());
  CHECK(!windows_size_from_widget_family(WidgetFamily::LiveActivityDynamicIslandExpandedTrailing).has_value());
  CHECK(!windows_size_from_widget_family(WidgetFamily::LiveActivityDynamicIslandExpandedCenter).has_value());
  CHECK(!windows_size_from_widget_family(WidgetFamily::LiveActivityDynamicIslandExpandedBottom).has_value());
  CHECK(degraded_windows_size_from_family(WidgetFamily::LiveActivityDynamicIslandExpandedBottom) ==
        WindowsWidgetSize::Small);

  TestSceneBuilder b;
  const uint32_t txt = b.add_node(1u);
  b.set_str_field(b.edit_sparse(NV_TABLE_TEXT_DESC, txt), NV_TABLE_TEXT_TEXT, "Hi");
  const auto scene = nv::host::SceneReader::open(b.build_view());
  CHECK(scene.has_value());

  AdaptiveCardEmitter emitter;
  EmitOptions reject_opts{};
  reject_opts.family = WidgetFamily::SystemExtraLarge;
  const EmitResult rejected = emitter.emit(*scene, b.resource_lookup(), reject_opts);
  CHECK(!rejected.ok() && rejected.error == EmitError::UnsupportedFamily);

  EmitOptions degrade_opts{};
  degrade_opts.family = WidgetFamily::AccessoryRectangular;
  degrade_opts.allow_degraded_family = true;
  const EmitResult degraded = emitter.emit(*scene, b.resource_lookup(), degrade_opts);
  CHECK(degraded.ok() && degraded.degraded_family && degraded.resolved_size == WindowsWidgetSize::Small);
  CHECK(JsonValidator::valid(degraded.json));
}

void test_layout_row_col_spacer_zstack_and_card() {
  TestSceneBuilder b;
  // Root Col -> Card (bordered + rounded) -> Row(Text + Spacer + Text) + ZStack(bg img + overlay text)
  //          + ZStack fallback (non-image child 0) + Col with leading Spacer.
  const uint32_t card = b.add_node(1u);
  {
    uint32_t* vr = b.edit_sparse(NV_TABLE_VISUAL_DESC, card);
    set_field(vr, NV_TABLE_VISUAL_BORDER_WIDTH, std::bit_cast<uint32_t>(1.0f));
    set_field(vr, NV_TABLE_VISUAL_BORDER_COLOR, 0xFFCCCCCCu);
    set_field(vr, NV_TABLE_VISUAL_BORDER_RADIUS, std::bit_cast<uint32_t>(8.0f));
  }

  const uint32_t row = b.add_node(card);
  set_field(b.edit_sparse(NV_TABLE_LAYOUT_DESC, row), NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_ROW);
  const uint32_t left_txt = b.add_node(row);
  b.set_str_field(b.edit_sparse(NV_TABLE_TEXT_DESC, left_txt), NV_TABLE_TEXT_TEXT, "Left");
  const uint32_t spacer = b.add_node(row);
  set_field(b.edit_sparse(NV_TABLE_LAYOUT_DESC, spacer), NV_TABLE_LAYOUT_FLEX_GROW, std::bit_cast<uint32_t>(1.0f));
  const uint32_t right_txt = b.add_node(row);
  b.set_str_field(b.edit_sparse(NV_TABLE_TEXT_DESC, right_txt), NV_TABLE_TEXT_TEXT, "Right");

  // ZStack with Image child 0 -> Container.backgroundImage
  const uint32_t zstack = b.add_node(card);
  const uint32_t bg_img = b.add_node(zstack);
  const uint32_t img_res =
      b.add_resource(nv::image::kImageSrcKind.value, nv::image::encode_image_url("https://cdn.example.com/bg.png"));
  set_field(b.edit_sparse(NV_TABLE_IMAGE_DESC, bg_img), NV_TABLE_IMAGE_SRC, img_res);
  const uint32_t badge = b.add_node(zstack);
  set_field(b.edit_sparse(NV_TABLE_LAYOUT_DESC, badge), NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  b.set_str_field(b.edit_sparse(NV_TABLE_TEXT_DESC, badge), NV_TABLE_TEXT_TEXT, "Live");

  // ZStack without Image child 0 -> degrades cleanly to vertical Container
  const uint32_t z_fallback = b.add_node(card);
  const uint32_t zf0 = b.add_node(z_fallback);
  b.set_str_field(b.edit_sparse(NV_TABLE_TEXT_DESC, zf0), NV_TABLE_TEXT_TEXT, "Base");
  const uint32_t zf1 = b.add_node(z_fallback);
  set_field(b.edit_sparse(NV_TABLE_LAYOUT_DESC, zf1), NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  b.set_str_field(b.edit_sparse(NV_TABLE_TEXT_DESC, zf1), NV_TABLE_TEXT_TEXT, "Top");

  // Col with leading Spacer -> verticalContentAlignment: "bottom"
  const uint32_t bottom_col = b.add_node(card);
  const uint32_t col_spacer = b.add_node(bottom_col);
  set_field(b.edit_sparse(NV_TABLE_LAYOUT_DESC, col_spacer), NV_TABLE_LAYOUT_FLEX_GROW,
            std::bit_cast<uint32_t>(1.0f));
  const uint32_t footer = b.add_node(bottom_col);
  b.set_str_field(b.edit_sparse(NV_TABLE_TEXT_DESC, footer), NV_TABLE_TEXT_TEXT, "Footer");

  const auto scene = nv::host::SceneReader::open(b.build_view());
  CHECK(scene.has_value());
  AdaptiveCardEmitter emitter;
  const EmitResult res = emitter.emit(*scene, b.resource_lookup());
  CHECK(res.ok());
  CHECK(JsonValidator::valid(res.json));
  CHECK(res.json.find("\"version\":\"1.5\"") != std::string::npos);
  CHECK(res.json.find("\"style\":\"default\",\"showBorder\":true") != std::string::npos);
  CHECK(res.json.find("\"roundedCorners\":true") != std::string::npos);
  CHECK(res.json.find("\"type\":\"ColumnSet\"") != std::string::npos);
  CHECK(res.json.find("\"width\":\"stretch\"") != std::string::npos);
  CHECK(res.json.find("\"backgroundImage\":{\"url\":\"https://cdn.example.com/bg.png\",\"fillMode\":\"cover\"}") !=
        std::string::npos);
  CHECK(res.json.find("\"text\":\"Base\"") != std::string::npos);
  CHECK(res.json.find("\"text\":\"Top\"") != std::string::npos);
  CHECK(res.json.find("\"verticalContentAlignment\":\"bottom\"") != std::string::npos);
}

void test_text_typography_wrap_and_color_precedence() {
  TestSceneBuilder b;
  // 1) SystemColor beats SemanticTone beats RGBA; NoWrap -> wrap: false; 22px -> large; 700 -> bolder.
  const uint32_t t1 = b.add_node(1u);
  b.set_str_field(b.edit_sparse(NV_TABLE_TEXT_DESC, t1), NV_TABLE_TEXT_TEXT, "Danger Heading");
  {
    uint32_t* tr = b.edit_sparse(NV_TABLE_TYPOGRAPHY_DESC, t1);
    set_field(tr, NV_TABLE_TYPOGRAPHY_FONT_SIZE, std::bit_cast<uint32_t>(22.0f));
    set_field(tr, NV_TABLE_TYPOGRAPHY_FONT_WEIGHT, 700u);
    set_field(tr, NV_TABLE_TYPOGRAPHY_WHITE_SPACE, NV_WHITE_SPACE_NO_WRAP);
    set_field(tr, NV_TABLE_TYPOGRAPHY_COLOR, 0xFF00AA00u);  // green RGBA (overridden)
    uint32_t* ap = b.edit_sparse(NV_TABLE_ADAPTIVE_PAINT_DESC, t1);
    set_field(ap, NV_TABLE_ADAPTIVE_PAINT_FG_SYSTEM, NV_SYSTEM_COLOR_DANGER);
    set_field(ap, NV_TABLE_ADAPTIVE_PAINT_FG_TONE, NV_SEMANTIC_TONE_GOOD);
  }

  // 2) SemanticTone beats RGBA; default wrap: true; 11px -> small; 200 -> lighter.
  const uint32_t t2 = b.add_node(1u);
  b.set_str_field(b.edit_sparse(NV_TABLE_TEXT_DESC, t2), NV_TABLE_TEXT_TEXT, "Tone Warning");
  {
    uint32_t* tr = b.edit_sparse(NV_TABLE_TYPOGRAPHY_DESC, t2);
    set_field(tr, NV_TABLE_TYPOGRAPHY_FONT_SIZE, std::bit_cast<uint32_t>(11.0f));
    set_field(tr, NV_TABLE_TYPOGRAPHY_FONT_WEIGHT, 200u);
    set_field(tr, NV_TABLE_TYPOGRAPHY_COLOR, 0xFF0000FFu);  // blue RGBA (overridden by tone)
    uint32_t* ap = b.edit_sparse(NV_TABLE_ADAPTIVE_PAINT_DESC, t2);
    set_field(ap, NV_TABLE_ADAPTIVE_PAINT_FG_TONE, NV_SEMANTIC_TONE_WARNING);
  }

  // 3) Fixed RGBA luminance/hue fallback (bright green -> good); 28px -> extraLarge.
  const uint32_t t3 = b.add_node(1u);
  b.set_str_field(b.edit_sparse(NV_TABLE_TEXT_DESC, t3), NV_TABLE_TEXT_TEXT, "Fixed Green");
  {
    uint32_t* tr = b.edit_sparse(NV_TABLE_TYPOGRAPHY_DESC, t3);
    set_field(tr, NV_TABLE_TYPOGRAPHY_FONT_SIZE, std::bit_cast<uint32_t>(28.0f));
    set_field(tr, NV_TABLE_TYPOGRAPHY_COLOR, 0xFF20C820u);  // r=32, g=200, b=32, a=255
  }

  // 4) WidgetStyle ACCENTABLE + PRIVACY_SENSITIVE (explicit no-op).
  const uint32_t t4 = b.add_node(1u);
  b.set_str_field(b.edit_sparse(NV_TABLE_TEXT_DESC, t4), NV_TABLE_TEXT_TEXT, "Accented Secret");
  set_field(b.edit_sparse(NV_TABLE_WIDGET_STYLE_DESC, t4), NV_TABLE_WIDGET_STYLE_STYLE_FLAGS,
            static_cast<uint32_t>(WIDGET_STYLE_ACCENTABLE | WIDGET_STYLE_PRIVACY_SENSITIVE));

  // 5) Text wrapper with `nv.typography` + dark-neutral `#0F172A` color ->
  //    cascades typography down to child text node(s) and maps `#0F172A` to adaptive `"default"`.
  const uint32_t text_wrapper_el = b.add_node(1u);
  {
    uint32_t* tr = b.edit_sparse(NV_TABLE_TYPOGRAPHY_DESC, text_wrapper_el);
    set_field(tr, NV_TABLE_TYPOGRAPHY_FONT_SIZE, std::bit_cast<uint32_t>(22.0f));
    set_field(tr, NV_TABLE_TYPOGRAPHY_FONT_WEIGHT, 700u);
    set_field(tr, NV_TABLE_TYPOGRAPHY_COLOR, 0xFF2A170Fu);  // r=0x0F, g=0x17, b=0x2A, a=0xFF (#0F172A)
    const uint32_t seg1 = b.add_node(text_wrapper_el);
    b.set_str_field(b.edit_sparse(NV_TABLE_TEXT_DESC, seg1), NV_TABLE_TEXT_TEXT, "Hello ");
    const uint32_t seg2 = b.add_node(text_wrapper_el);
    b.set_str_field(b.edit_sparse(NV_TABLE_TEXT_DESC, seg2), NV_TABLE_TEXT_TEXT, "World");
  }

  const auto scene = nv::host::SceneReader::open(b.build_view());
  CHECK(scene.has_value());
  AdaptiveCardEmitter emitter;
  const EmitResult res = emitter.emit(*scene, b.resource_lookup());
  CHECK(res.ok());
  CHECK(JsonValidator::valid(res.json));
  CHECK(res.json.find("\"text\":\"Danger Heading\",\"wrap\":false,\"size\":\"large\",\"weight\":\"bolder\",\"color\":\"attention\"") !=
        std::string::npos);
  CHECK(res.json.find("\"text\":\"Tone Warning\",\"wrap\":true,\"size\":\"small\",\"weight\":\"lighter\",\"color\":\"warning\"") !=
        std::string::npos);
  CHECK(res.json.find("\"text\":\"Fixed Green\",\"wrap\":true,\"size\":\"extraLarge\",\"color\":\"good\"") !=
        std::string::npos);
  CHECK(res.json.find("\"text\":\"Accented Secret\",\"wrap\":true,\"color\":\"accent\"") != std::string::npos);
  CHECK(res.json.find("\"text\":\"Hello World\",\"wrap\":true,\"size\":\"large\",\"weight\":\"bolder\",\"color\":\"default\"") !=
        std::string::npos);
  CHECK(res.json.find("\"color\":\"dark\"") == std::string::npos);
}

void test_all_five_module_adapters_button_link_and_toggle_pruning() {
  TestSceneBuilder b;

  // 1) SVG adapter
  const uint32_t svg_node = b.add_node(1u);
  const uint32_t svg_res = b.add_resource(nv::svg::kSvgPictureKind.value, encode_sample_svg_picture());
  set_field(b.edit_sparse(NV_TABLE_SVG_DESC, svg_node), NV_TABLE_SVG_PICTURE, svg_res);

  // 2) Gauge adapter
  const uint32_t gauge_node = b.add_node(1u);
  {
    uint32_t* gr = b.edit_sparse(NV_TABLE_GAUGE_DESC, gauge_node);
    set_field(gr, NV_TABLE_GAUGE_VALUE, std::bit_cast<uint32_t>(0.75f));
    set_field(gr, NV_TABLE_GAUGE_MIN, std::bit_cast<uint32_t>(0.0f));
    set_field(gr, NV_TABLE_GAUGE_MAX, std::bit_cast<uint32_t>(1.0f));
    set_field(gr, NV_TABLE_GAUGE_STYLE, NV_GAUGE_STYLE_CIRCULAR);
    b.set_str_field(gr, NV_TABLE_GAUGE_LABEL, "Battery");
  }

  // 3) Progress adapter
  const uint32_t prog_node = b.add_node(1u);
  {
    uint32_t* pr = b.edit_sparse(NV_TABLE_PROGRESS_DESC, prog_node);
    set_field(pr, NV_TABLE_PROGRESS_VALUE, std::bit_cast<uint32_t>(3.0f));
    set_field(pr, NV_TABLE_PROGRESS_TOTAL, std::bit_cast<uint32_t>(10.0f));
  }

  // 4) DateText adapter
  const uint32_t dt_node = b.add_node(1u);
  {
    uint32_t* dr = b.edit_sparse(NV_TABLE_DATE_TEXT_DESC, dt_node);
    set_u64_field(dr, NV_TABLE_DATE_TEXT_TARGET_EPOCH_S, 1700000125ULL);
    set_field(dr, NV_TABLE_DATE_TEXT_MODE, NV_DATE_TEXT_MODE_TIMER);
  }

  // 5) Toggle adapter + WidgetAction + deeply nested fallback children (> depth 8!) that MUST be pruned.
  const uint32_t tog_node = b.add_node(1u);
  {
    uint32_t* tr = b.edit_sparse(NV_TABLE_TOGGLE_DESC, tog_node);
    set_field(tr, NV_TABLE_TOGGLE_CHECKED, 0u);
    set_field(tr, NV_TABLE_TOGGLE_DISABLED, 0u);
    b.set_str_field(tr, NV_TABLE_TOGGLE_LABEL, "Ship Release");

    const std::array<uint8_t, 3> raw_payload{0x10u, 0x20u, 0x30u};
    const uint32_t pay_res =
        b.add_resource(NV_TABLE_WIDGET_ACTION_PAYLOAD_RESOURCE_KIND, encode_action_payload_resource(raw_payload));
    uint32_t* ar = b.edit_sparse(NV_TABLE_WIDGET_ACTION_DESC, tog_node);
    set_u64_field(ar, NV_TABLE_WIDGET_ACTION_ACTION_ID, 0xFEDCBA9876543210ULL);
    set_u64_field(ar, NV_TABLE_WIDGET_ACTION_ACTION_SCHEMA_HASH, 0x1122334455667788ULL);
    set_field(ar, NV_TABLE_WIDGET_ACTION_ACTION_FLAGS, WIDGET_ACTION_TAKES_TOGGLE_BOOL);
    set_field(ar, NV_TABLE_WIDGET_ACTION_PAYLOAD, pay_res);
  }
  uint32_t deep_parent = tog_node;
  for (int i = 0; i < 12; ++i) {
    deep_parent = b.add_node(deep_parent);
  }
  b.set_str_field(b.edit_sparse(NV_TABLE_TEXT_DESC, deep_parent), NV_TABLE_TEXT_TEXT, "MUST_BE_PRUNED");

  // 6) Real `nativeview-ui::Button` shape: `btn_node -> <text> wrapper -> child text node` -> Action.Execute
  const uint32_t btn_node = b.add_node(1u);
  {
    const std::array<uint8_t, 2> raw_payload{0xAAu, 0xBBu};
    const uint32_t pay_res =
        b.add_resource(NV_TABLE_WIDGET_ACTION_PAYLOAD_RESOURCE_KIND, encode_action_payload_resource(raw_payload));
    uint32_t* ar = b.edit_sparse(NV_TABLE_WIDGET_ACTION_DESC, btn_node);
    set_u64_field(ar, NV_TABLE_WIDGET_ACTION_ACTION_ID, 0x000000000000CAFEULL);
    set_u64_field(ar, NV_TABLE_WIDGET_ACTION_ACTION_SCHEMA_HASH, 0x000000000000BEEFULL);
    set_field(ar, NV_TABLE_WIDGET_ACTION_PAYLOAD, pay_res);
    const uint32_t btn_text_wrapper = b.add_node(btn_node);
    const uint32_t btn_txt = b.add_node(btn_text_wrapper);
    b.set_str_field(b.edit_sparse(NV_TABLE_TEXT_DESC, btn_txt), NV_TABLE_TEXT_TEXT, "Complete");
  }

  // 7) Link (`nv.link`) -> Action.OpenUrl
  const uint32_t link_node = b.add_node(1u);
  b.set_str_field(b.edit_sparse(NV_TABLE_LINK_DESC, link_node), NV_TABLE_LINK_HREF, "https://example.com/tasks");
  b.set_str_field(b.edit_sparse(NV_TABLE_ACCESSIBILITY_DESC, link_node), NV_TABLE_ACCESSIBILITY_LABEL, "Open Tasks");

  const auto scene = nv::host::SceneReader::open(b.build_view());
  CHECK(scene.has_value());
  AdaptiveCardEmitter emitter;
  EmitOptions opts{};
  opts.effective_epoch_s = 1700000000;
  const EmitResult res = emitter.emit(*scene, b.resource_lookup(), opts);
  CHECK(res.ok());
  CHECK(JsonValidator::valid(res.json));
  CHECK(res.json.find("Input.Toggle") == std::string::npos);
  CHECK(res.json.find("MUST_BE_PRUNED") == std::string::npos);
  CHECK(res.json.find("data:image/svg+xml;base64,") != std::string::npos);
  CHECK(res.json.find("\"text\":\"Battery\"") != std::string::npos);
  CHECK(res.json.find("\"width\":30") != std::string::npos);
  CHECK(res.json.find("\"text\":\"2:05\"") != std::string::npos);
  CHECK(res.json.find("\"text\":\"Ship Release\"") != std::string::npos);
  CHECK(res.json.find("\"actionId\":\"fedcba9876543210\"") != std::string::npos);
  CHECK(res.json.find("\"hasToggleValue\":true,\"toggleValue\":true") != std::string::npos);
  CHECK(res.json.find("\"title\":\"Complete\"") != std::string::npos);
  CHECK(res.json.find("\"hasToggleValue\":false,\"toggleValue\":false") != std::string::npos);
  CHECK(res.json.find("\"type\":\"Action.OpenUrl\"") != std::string::npos);
  CHECK(res.json.find("\"url\":\"https://example.com/tasks\"") != std::string::npos);
}

void test_image_rejection_depth_cap_and_24kib_cap() {
  AdaptiveCardEmitter emitter;

  // 1) Reject `ms-appx:///`
  {
    TestSceneBuilder b;
    const uint32_t img = b.add_node(1u);
    const uint32_t rid =
        b.add_resource(nv::image::kImageSrcKind.value, nv::image::encode_image_url("ms-appx:///Assets/Logo.png"));
    set_field(b.edit_sparse(NV_TABLE_IMAGE_DESC, img), NV_TABLE_IMAGE_SRC, rid);
    const auto scene = nv::host::SceneReader::open(b.build_view());
    const EmitResult res = emitter.emit(*scene, b.resource_lookup());
    CHECK(!res.ok() && res.error == EmitError::ForbiddenImageUri);
    CHECK(res.json.find("ms-appx") == std::string::npos);
  }

  // 2) Reject inline raw raster bytes (`EncodedBytes`) and raster `data:image/png`
  {
    TestSceneBuilder b;
    const uint32_t img = b.add_node(1u);
    const std::array<uint8_t, 8> png{0x89u, 'P', 'N', 'G', 0x0Du, 0x0Au, 0x1Au, 0x0Au};
    const uint32_t rid = b.add_resource(nv::image::kImageSrcKind.value, nv::image::encode_image_bytes(png));
    set_field(b.edit_sparse(NV_TABLE_IMAGE_DESC, img), NV_TABLE_IMAGE_SRC, rid);
    const auto scene = nv::host::SceneReader::open(b.build_view());
    const EmitResult res = emitter.emit(*scene, b.resource_lookup());
    CHECK(!res.ok() && res.error == EmitError::InlineRasterForbidden);
  }
  {
    TestSceneBuilder b;
    const uint32_t img = b.add_node(1u);
    const uint32_t rid =
        b.add_resource(nv::image::kImageSrcKind.value, nv::image::encode_image_url("data:image/png;base64,AAAA"));
    set_field(b.edit_sparse(NV_TABLE_IMAGE_DESC, img), NV_TABLE_IMAGE_SRC, rid);
    const auto scene = nv::host::SceneReader::open(b.build_view());
    const EmitResult res = emitter.emit(*scene, b.resource_lookup());
    CHECK(!res.ok() && res.error == EmitError::InlineRasterForbidden);
  }

  // 3) Accept `<8 KiB` SVG data-URI and reject `>= 8 KiB` SVG data-URI
  {
    TestSceneBuilder b;
    const uint32_t img = b.add_node(1u);
    const uint32_t rid = b.add_resource(nv::image::kImageSrcKind.value,
                                        nv::image::encode_image_url("data:image/svg+xml;base64,PHN2Zy8+"));
    set_field(b.edit_sparse(NV_TABLE_IMAGE_DESC, img), NV_TABLE_IMAGE_SRC, rid);
    const auto scene = nv::host::SceneReader::open(b.build_view());
    const EmitResult res = emitter.emit(*scene, b.resource_lookup());
    CHECK(res.ok() && JsonValidator::valid(res.json));
  }
  {
    TestSceneBuilder b;
    const uint32_t img = b.add_node(1u);
    std::string huge = "data:image/svg+xml;base64,";
    huge.append(8200u, 'A');
    const uint32_t rid = b.add_resource(nv::image::kImageSrcKind.value, nv::image::encode_image_url(huge));
    set_field(b.edit_sparse(NV_TABLE_IMAGE_DESC, img), NV_TABLE_IMAGE_SRC, rid);
    const auto scene = nv::host::SceneReader::open(b.build_view());
    const EmitResult res = emitter.emit(*scene, b.resource_lookup());
    CHECK(!res.ok() && res.error == EmitError::ImageUriTooLarge);
  }

  // 4) Redundant single-child wrapper skipping: 10 plain wrappers around Text collapse to depth 0.
  {
    TestSceneBuilder b;
    uint32_t p = 1u;
    for (int i = 0; i < 10; ++i) p = b.add_node(p);
    b.set_str_field(b.edit_sparse(NV_TABLE_TEXT_DESC, p), NV_TABLE_TEXT_TEXT, "Unwrapped");
    const auto scene = nv::host::SceneReader::open(b.build_view());
    const EmitResult res = emitter.emit(*scene, b.resource_lookup());
    CHECK(res.ok() && JsonValidator::valid(res.json));
    CHECK(res.json.find("\"text\":\"Unwrapped\"") != std::string::npos);
  }

  // 5) Non-redundant nesting depth 8 succeeds; depth 9 fails with DepthExceeded.
  const auto make_nested = [](int depth_levels) {
    TestSceneBuilder b;
    uint32_t p = 1u;
    for (int d = 0; d < depth_levels; ++d) {
      // Give each level a styled border so it is NOT unwrapped as redundant.
      uint32_t* vr = b.edit_sparse(NV_TABLE_VISUAL_DESC, p);
      set_field(vr, NV_TABLE_VISUAL_BORDER_WIDTH, std::bit_cast<uint32_t>(1.0f));
      set_field(vr, NV_TABLE_VISUAL_BORDER_COLOR, 0xFF888888u);
      p = b.add_node(p);
    }
    b.set_str_field(b.edit_sparse(NV_TABLE_TEXT_DESC, p), NV_TABLE_TEXT_TEXT, "Leaf");
    return b;
  };
  {
    auto b8 = make_nested(8);
    const auto s8 = nv::host::SceneReader::open(b8.build_view());
    const EmitResult r8 = emitter.emit(*s8, b8.resource_lookup());
    CHECK(r8.ok() && JsonValidator::valid(r8.json));
  }
  {
    auto b9 = make_nested(9);
    const auto s9 = nv::host::SceneReader::open(b9.build_view());
    const EmitResult r9 = emitter.emit(*s9, b9.resource_lookup());
    CHECK(!r9.ok() && r9.error == EmitError::DepthExceeded);
  }

  // 6) 24 KiB Adaptive Card payload cap enforced cleanly.
  {
    TestSceneBuilder b;
    const std::string big(4096u, 'Z');
    for (int i = 0; i < 8; ++i) {
      const uint32_t n = b.add_node(1u);
      b.set_str_field(b.edit_sparse(NV_TABLE_TEXT_DESC, n), NV_TABLE_TEXT_TEXT, big);
    }
    const auto scene = nv::host::SceneReader::open(b.build_view());
    const EmitResult res = emitter.emit(*scene, b.resource_lookup());
    CHECK(!res.ok() && res.error == EmitError::PayloadTooLarge);
    CHECK(res.json.empty());
  }
}

void test_customization_card_json() {
  const std::vector<WidgetConfigOption> opts{
      {"inbox", "Inbox", std::string("All tasks")},
      {"work", "Work \"Urgent\"", std::nullopt},
  };
  CustomizationCardOptions card_opts{};
  card_opts.selected_id = "work";
  const auto json = build_customization_card_json(opts, card_opts);
  CHECK(json.has_value());
  CHECK(JsonValidator::valid(*json));
  CHECK(json->find("\"type\":\"Input.ChoiceSet\"") != std::string::npos);
  CHECK(json->find("\"id\":\"nv_config_id\"") != std::string::npos);
  CHECK(json->find("\"value\":\"work\"") != std::string::npos);
  CHECK(json->find("\"verb\":\"nv.config.save\"") != std::string::npos);
  CHECK(json->find("\"associatedInputs\":\"auto\"") != std::string::npos);
  CHECK(json->find("\"verb\":\"nv.config.cancel\"") != std::string::npos);
  CHECK(json->find("\"associatedInputs\":\"none\"") != std::string::npos);

  const auto empty_json = build_customization_card_json({});
  CHECK(empty_json.has_value() && JsonValidator::valid(*empty_json));
  CHECK(empty_json->find("Input.ChoiceSet") == std::string::npos);
  CHECK(empty_json->find("\"verb\":\"nv.config.cancel\"") != std::string::npos);
  CHECK(empty_json->find("\"title\":\"Close\"") != std::string::npos);
}

}  // namespace

int main() {
  test_json_writer_rfc8259_and_bounds();
  test_family_mapping_and_degradation();
  test_layout_row_col_spacer_zstack_and_card();
  test_text_typography_wrap_and_color_precedence();
  test_all_five_module_adapters_button_link_and_toggle_pruning();
  test_image_rejection_depth_cap_and_24kib_cap();
  test_customization_card_json();
  if (g_failures != 0) {
    std::fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("nv_widgets_windows_emitter: ok");
  return 0;
}
