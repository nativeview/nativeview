// Portable Windows `nv.res.text_input_spans` tests: resource binding, in-place dirty-resource
// invalidation, UTF-16 multibyte emoji/CJK span mapping, password suppression, and span clearing
// across `WinTextInputComponent` + `WinTextInputPaintComponent`.
#include "helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/text_input/spans.hpp>
#include <nv/text_input/state.hpp>

#if NV_MOD_TEXT_INPUT
#include <nv/text_input/windows/component.hpp>
#endif

#include <string>
#include <vector>

namespace {

using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;
namespace ti = nv::text_input;

#if NV_MOD_TEXT_INPUT

void test_windows_text_input_spans_binding_updates_and_password() {
  constexpr uint32_t kInput = 2u, kPass = 3u, kSpansRes = 700u;
  // "Hi 🚀 漢": "Hi " = [0,3) u16 [0,3), "🚀" = [3,7) u16 [3,5), " " = [7,8) u16 [5,6), "漢" = [8,11) u16 [6,7)
  const std::string kText = "Hi \xF0\x9F\x9A\x80 \xE6\xBC\xA2";
  const ti::TextInputSpan initial[2] = {
      ti::TextInputSpan{
          .start_byte = 0u,
          .end_byte = 5u,  // mid-emoji -> clamps to [0,3)
          .color_rgba = h::rgba(220u, 20u, 30u, 255u),
          .background_rgba = h::rgba(255u, 235u, 80u, 255u),
          .font_weight = 700u,
          .flags = NV_TEXT_INPUT_SPAN_FLAG_ITALIC | NV_TEXT_INPUT_SPAN_FLAG_UNDERLINE,
      },
      ti::TextInputSpan{
          .start_byte = 8u,
          .end_byte = 11u,
          .flags = NV_TEXT_INPUT_SPAN_FLAG_STRIKETHROUGH | NV_TEXT_INPUT_SPAN_FLAG_MONOSPACE,
      },
  };

  ScriptedApp app;
  auto& w = app.w;
  w.create(1u);
  w.define_resource(kSpansRes, ti::kTextInputSpansKind, ti::encode_text_input_spans(initial));

  w.create(kInput);
  sized(w, kInput, 240.0f, 36.0f);
  (void)w.set_str(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, kText);
  w.set(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, kSpansRes);

  w.create(kPass);
  sized(w, kPass, 240.0f, 36.0f);
  w.set_bool(kPass, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SECURE, true);
  (void)w.set_str(kPass, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "secret");
  w.set(kPass, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, kSpansRes);

  const uint32_t kids[] = {kInput, kPass};
  w.set_children(1u, kids);

  auto host_ptr = make_host(WinHostConfig{.width = 320.0f, .height = 120.0f});
  NvWinHost& host = *host_ptr;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  const NvWinVisualTree& tree = host.visual_tree();
  const auto* snap = nv::text_input_windows::text_input_snapshot(tree, kInput);
  NV_CHECK(snap != nullptr && snap->spans_res == kSpansRes && !snap->effective_secure());

  // Decoded spans are bound for normal input and strictly suppressed for password input.
  const auto* spans1 = nv::text_input_windows::text_input_spans(tree, kInput);
  NV_CHECK(spans1 != nullptr && spans1->spans.size() == 2u);
  NV_CHECK(nv::text_input_windows::text_input_spans(tree, kPass) == nullptr);

  // Verify UTF-16 mapping on emoji + CJK text.
  const std::vector<ti::Utf16SpanRange> mapped = ti::map_spans_to_utf16(snap->value, spans1->spans);
  NV_CHECK(mapped.size() == 2u);
  NV_CHECK(mapped[0].start_u16 == 0u && mapped[0].end_u16 == 3u && mapped[0].style.font_weight == 700u);
  NV_CHECK(mapped[1].start_u16 == 6u && mapped[1].end_u16 == 7u && mapped[1].style.monospace());

  // In-place resource mutation updates decoded spans AND marks paint damage on the input node.
  const ti::TextInputSpan updated[1] = {
      ti::TextInputSpan{
          .start_byte = 3u,
          .end_byte = 7u,  // rocket emoji -> UTF-16 [3, 5)
          .color_rgba = h::rgba(10u, 140u, 250u, 255u),
      },
  };
  w.define_resource(kSpansRes, ti::kTextInputSpansKind, ti::encode_text_input_spans(updated));
  flush(host);
  const auto* spans2 = nv::text_input_windows::text_input_spans(tree, kInput);
  NV_CHECK(spans2 != nullptr && spans2->spans.size() == 1u && spans2->spans[0].start_byte == 3u);
  const std::vector<ti::Utf16SpanRange> mapped2 = ti::map_spans_to_utf16(snap->value, spans2->spans);
  NV_CHECK(mapped2.size() == 1u && mapped2[0].start_u16 == 3u && mapped2[0].end_u16 == 5u);

  // Toggling `InputKind::Password` suppresses spans immediately; toggling back restores them.
  w.set(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_INPUT_KIND, NV_INPUT_KIND_PASSWORD);
  flush(host);
  NV_CHECK(nv::text_input_windows::text_input_spans(tree, kInput) == nullptr);

  w.set(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_INPUT_KIND, NV_INPUT_KIND_TEXT);
  flush(host);
  NV_CHECK(nv::text_input_windows::text_input_spans(tree, kInput) != nullptr);

  // Clearing `spans_res` drops cached spans cleanly.
  w.set(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SPANS, 0u);
  flush(host);
  NV_CHECK(nv::text_input_windows::text_input_spans(tree, kInput) == nullptr);
}

#endif  // NV_MOD_TEXT_INPUT

}  // namespace

void nv_test_win_text_input_spans() {
#if NV_MOD_TEXT_INPUT
  test_windows_text_input_spans_binding_updates_and_password();
#endif
}
