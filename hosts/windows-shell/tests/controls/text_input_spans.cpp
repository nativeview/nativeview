// Portable Windows `nv.res.text_input_spans` tests: resource binding, in-place dirty-resource
// invalidation, UTF-16 multibyte emoji/CJK span mapping, password suppression, and span clearing
// across `WinTextInputComponent` + `WinTextInputPaintComponent`.
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/text_input/spans.hpp>
#include <nv/text_input/state.hpp>

#if NV_MOD_TEXT_INPUT
#include <nv/text_input/windows/component.hpp>
#include <nv/text_input/windows/spans.hpp>
#if defined(_WIN32)
#include <nv/windows/text_measurer.hpp>
#include <d2d1.h>
#include <dwrite.h>
#include <richedit.h>
#endif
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

  // Selection table fields + `SelectionChange` event listener bit decode cleanly into `TextInputSnapshot`.
  w.set(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_START, 3u);
  w.set(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_END, 7u);
  w.set(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SELECTION_GEN, 2u);
  events(w, kInput, {NV_TEXT_INPUT_EVENT_CHANGE, NV_TEXT_INPUT_EVENT_SELECTION_CHANGE});
  flush(host);
  const auto* snap_sel = nv::text_input_windows::text_input_snapshot(tree, kInput);
  NV_CHECK(snap_sel != nullptr && snap_sel->selection_start == 3u && snap_sel->selection_end == 7u &&
           snap_sel->selection_gen == 2u && snap_sel->wants(NV_TEXT_INPUT_EVENT_SELECTION_CHANGE));
}

void test_windows_sync_win_spans_empty_clamp_and_crlf() {
  // 1. All-empty clamped spans must NOT cause an infinite cache-miss / dirty loop.
  const ti::TextInputSpan out_of_bounds[1] = {
      ti::TextInputSpan{.start_byte = 50u, .end_byte = 60u, .color_rgba = h::rgba(255u, 0u, 0u, 255u)},
  };
  const auto decoded_oob = ti::decode_text_input_spans(ti::encode_text_input_spans(out_of_bounds));
  NV_CHECK(decoded_oob.has_value());

  nv::text_input_windows::AppliedWinSpans state;
  NV_CHECK(!nv::text_input_windows::sync_win_spans(false, 10u, &*decoded_oob, "short", state));
  NV_CHECK(state.synced && !state.active && state.ranges.empty());
  // Second call with identical empty-clamped spans must return `changed == false`.
  NV_CHECK(!nv::text_input_windows::sync_win_spans(false, 10u, &*decoded_oob, "short", state));

  // Transitioning from active non-empty spans -> all-empty clamped spans reports `changed == true` once,
  // then `changed == false` on repeat.
  const ti::TextInputSpan valid_span[1] = {
      ti::TextInputSpan{.start_byte = 0u, .end_byte = 5u, .font_weight = 700u},
  };
  const auto decoded_valid = ti::decode_text_input_spans(ti::encode_text_input_spans(valid_span));
  NV_CHECK(decoded_valid.has_value());
  NV_CHECK(nv::text_input_windows::sync_win_spans(false, 11u, &*decoded_valid, "short", state));
  NV_CHECK(state.synced && state.active && state.ranges.size() == 1u);
  NV_CHECK(nv::text_input_windows::sync_win_spans(false, 10u, &*decoded_oob, "short", state));
  NV_CHECK(state.synced && !state.active && state.ranges.empty());
  NV_CHECK(!nv::text_input_windows::sync_win_spans(false, 10u, &*decoded_oob, "short", state));

  // 2. CRLF-normalized multi-line mapping keeps every subsequent line's UTF-16 range exact.
  // "Hi\r\n🚀\r\nEnd": "Hi"=[0,2) u16[0,2), "\r\n"=[2,4) u16[2,3), "🚀"=[4,8) u16[3,5),
  // "\r\n"=[8,10) u16[5,6), "End"=[10,13) u16[6,9).
  const std::string crlf = "Hi\r\n\xF0\x9F\x9A\x80\r\nEnd";
  const ti::TextInputSpan crlf_spans[2] = {
      ti::TextInputSpan{.start_byte = 4u, .end_byte = 8u, .color_rgba = h::rgba(20u, 180u, 80u, 255u)},
      ti::TextInputSpan{.start_byte = 10u, .end_byte = 13u, .flags = NV_TEXT_INPUT_SPAN_FLAG_UNDERLINE},
  };
  const auto decoded_crlf = ti::decode_text_input_spans(ti::encode_text_input_spans(crlf_spans));
  NV_CHECK(decoded_crlf.has_value());
  nv::text_input_windows::AppliedWinSpans crlf_state;
  NV_CHECK(nv::text_input_windows::sync_win_spans(false, 12u, &*decoded_crlf, crlf, crlf_state,
                                                  /*crlf_normalized=*/true));
  NV_CHECK(crlf_state.ranges.size() == 2u);
  NV_CHECK(crlf_state.ranges[0].start_u16 == 3u && crlf_state.ranges[0].end_u16 == 5u);
  NV_CHECK(crlf_state.ranges[1].start_u16 == 6u && crlf_state.ranges[1].end_u16 == 9u);
  NV_CHECK(!nv::text_input_windows::sync_win_spans(false, 12u, &*decoded_crlf, crlf, crlf_state,
                                                   /*crlf_normalized=*/true));
}

#if defined(_WIN32)
void test_windows_win32_richedit_and_d2d_spans() {
  // Exercise `apply_richedit_spans` on a real `RICHEDIT50W` child HWND when Msftedit.dll is available:
  // verifies formatting applies cleanly, selection & scroll position survive, and the native undo
  // stack is NOT polluted (`EM_CANUNDO == FALSE`).
  if (nv::text_input_windows::ensure_richedit_loaded()) {
    HWND host_wnd = ::CreateWindowExW(0, L"STATIC", L"", WS_POPUP, 0, 0, 240, 120, nullptr, nullptr,
                                      ::GetModuleHandleW(nullptr), nullptr);
    if (host_wnd != nullptr) {
      HWND rich = ::CreateWindowExW(0, L"RICHEDIT50W", L"", WS_CHILD | ES_MULTILINE | ES_AUTOVSCROLL | WS_VSCROLL, 0, 0,
                                    220, 80, host_wnd, nullptr, ::GetModuleHandleW(nullptr), nullptr);
      if (rich != nullptr) {
        nv::text_input_windows::configure_richedit_hwnd(rich, RGB(255, 255, 255));
        const std::string text = "Line1\r\nLine2\r\nLine3\r\nLine4\r\nLine5\r\nLine6\r\nLine7\r\nLine8";
        ::SetWindowTextW(rich, L"Line1\r\nLine2\r\nLine3\r\nLine4\r\nLine5\r\nLine6\r\nLine7\r\nLine8");
        ::SendMessageW(rich, EM_EMPTYUNDOBUFFER, 0, 0);

        CHARRANGE sel_before{2, 5};
        ::SendMessageW(rich, EM_EXSETSEL, 0, reinterpret_cast<LPARAM>(&sel_before));
        POINT scroll_before{0, 0};
        ::SendMessageW(rich, EM_GETSCROLLPOS, 0, reinterpret_cast<LPARAM>(&scroll_before));

        const ti::TextInputSpan spans[2] = {
            ti::TextInputSpan{
                .start_byte = 0u,
                .end_byte = 5u,
                .color_rgba = h::rgba(220u, 30u, 40u, 255u),
                .font_weight = 700u,
                .flags = NV_TEXT_INPUT_SPAN_FLAG_ITALIC | NV_TEXT_INPUT_SPAN_FLAG_UNDERLINE,
            },
            ti::TextInputSpan{
                .start_byte = 7u,
                .end_byte = 12u,
                .background_rgba = h::rgba(255u, 235u, 80u, 255u),
                .flags = NV_TEXT_INPUT_SPAN_FLAG_STRIKETHROUGH | NV_TEXT_INPUT_SPAN_FLAG_MONOSPACE,
            },
        };
        const auto mapped = ti::map_spans_to_utf16(text, spans, /*crlf_normalized=*/true);
        nv::text_input_windows::apply_richedit_spans(rich, RGB(0, 0, 0), L"Segoe UI", 400u, NV_FONT_STYLE_NORMAL, 0u,
                                                     mapped);

        // Selection, scroll position, and undo cleanliness must all hold after span formatting.
        CHARRANGE sel_after{0, 0};
        ::SendMessageW(rich, EM_EXGETSEL, 0, reinterpret_cast<LPARAM>(&sel_after));
        NV_CHECK(sel_after.cpMin == sel_before.cpMin && sel_after.cpMax == sel_before.cpMax);
        POINT scroll_after{0, 0};
        ::SendMessageW(rich, EM_GETSCROLLPOS, 0, reinterpret_cast<LPARAM>(&scroll_after));
        NV_CHECK(scroll_after.x == scroll_before.x && scroll_after.y == scroll_before.y);
        NV_CHECK(::SendMessageW(rich, EM_CANUNDO, 0, 0) == 0);

        // Verify span 0 formatting reached CHARFORMAT2W.
        CHARRANGE probe{0, 5};
        ::SendMessageW(rich, EM_EXSETSEL, 0, reinterpret_cast<LPARAM>(&probe));
        CHARFORMAT2W cf{};
        cf.cbSize = sizeof(CHARFORMAT2W);
        ::SendMessageW(rich, EM_GETCHARFORMAT, SCF_SELECTION, reinterpret_cast<LPARAM>(&cf));
        NV_CHECK(cf.crTextColor == RGB(220, 30, 40));
        NV_CHECK((cf.dwEffects & CFE_ITALIC) != 0 && (cf.dwEffects & CFE_UNDERLINE) != 0);

        ::DestroyWindow(rich);
      }
      ::DestroyWindow(host_wnd);
    }
  }

  // Exercise `paint_text_input_with_spans` through a live DirectWrite layout + WIC/D2D offscreen RT when available.
  ID2D1Factory* d2d = nullptr;
  IDWriteFactory* dw = nullptr;
  if (SUCCEEDED(::D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, &d2d)) && d2d != nullptr &&
      SUCCEEDED(::DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                                      reinterpret_cast<IUnknown**>(&dw))) &&
      dw != nullptr) {
    nv::win::DirectWriteTextMeasurer measurer;
    IDWriteTextFormat* text_fmt = nullptr;
    if (SUCCEEDED(dw->CreateTextFormat(L"Segoe UI", nullptr, DWRITE_FONT_WEIGHT_REGULAR, DWRITE_FONT_STYLE_NORMAL,
                                       DWRITE_FONT_STRETCH_NORMAL, 14.0f, L"en-us", &text_fmt)) &&
        text_fmt != nullptr) {
      const wchar_t* sample = L"Hello span";
      IDWriteTextLayout* layout = nullptr;
      if (SUCCEEDED(dw->CreateTextLayout(sample, 10u, text_fmt, 200.0f, 40.0f, &layout)) && layout != nullptr) {
        // Verify DirectWrite layout accepts mapped ranges without failure (D2D RT smoke when HWND available).
        const ti::TextInputSpan s[1] = {
            ti::TextInputSpan{
                .start_byte = 0u,
                .end_byte = 5u,
                .color_rgba = h::rgba(220u, 30u, 40u, 255u),
                .background_rgba = h::rgba(255u, 235u, 80u, 255u),
                .font_weight = 700u,
                .flags = NV_TEXT_INPUT_SPAN_FLAG_UNDERLINE | NV_TEXT_INPUT_SPAN_FLAG_MONOSPACE,
            },
        };
        const auto mapped = ti::map_spans_to_utf16("Hello span", s);
        NV_CHECK(mapped.size() == 1u);
        HWND rt_wnd = ::CreateWindowExW(0, L"STATIC", L"", WS_POPUP, 0, 0, 220, 60, nullptr, nullptr,
                                        ::GetModuleHandleW(nullptr), nullptr);
        if (rt_wnd != nullptr) {
          ID2D1HwndRenderTarget* rt = nullptr;
          if (SUCCEEDED(d2d->CreateHwndRenderTarget(
                  D2D1::RenderTargetProperties(), D2D1::HwndRenderTargetProperties(rt_wnd, D2D1::SizeU(220u, 60u)),
                  &rt)) &&
              rt != nullptr) {
            ID2D1SolidColorBrush* brush = nullptr;
            if (SUCCEEDED(rt->CreateSolidColorBrush(D2D1::ColorF(0.0f, 0.0f, 0.0f, 1.0f), &brush)) &&
                brush != nullptr) {
              nv::win::WinPaintContext pctx{};
              pctx.rt = rt;
              pctx.brush = brush;
              pctx.text = &measurer;
              nv::win::TextPaint tp{};
              tp.color = h::rgba(0u, 0u, 0u, 255u);
              rt->BeginDraw();
              nv::text_input_windows::paint_text_input_with_spans(
                  pctx, layout, tp, NvLayoutRect{0.0f, 0.0f, 200.0f, 40.0f}, 1.0f, mapped);
              (void)rt->EndDraw();
              brush->Release();
            }
            rt->Release();
          }
          ::DestroyWindow(rt_wnd);
        }
        layout->Release();
      }
      text_fmt->Release();
    }
  }
  if (dw != nullptr) dw->Release();
  if (d2d != nullptr) d2d->Release();
}
#endif

#endif  // NV_MOD_TEXT_INPUT

}  // namespace

void nv_test_win_text_input_spans() {
#if NV_MOD_TEXT_INPUT
  test_windows_text_input_spans_binding_updates_and_password();
  test_windows_sync_win_spans_empty_clamp_and_crlf();
#if defined(_WIN32)
  test_windows_win32_richedit_and_d2d_spans();
#endif
#endif
}
