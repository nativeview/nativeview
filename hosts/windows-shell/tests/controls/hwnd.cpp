// Windows-only live Win32 HWND verification for all 8 native controls (`checkbox`, `slider`,
// `select`, `date-picker`, `segmented-control`, `color-picker`, `stepper`, `time-picker`) mounted
// inside a real `NvWinHostWindow`: verifies real child HWND creation, Win32 control messages &
// controlled event dispatch, disabled sync, and clean HWND destruction on unmount.
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/windows/host_window.hpp>

#if NV_MOD_CHECKBOX
#include <nv/checkbox/nv_checkbox_tables.generated.h>
#include <nv/checkbox/windows/component.hpp>
#endif
#if NV_MOD_SLIDER
#include <nv/slider/nv_slider_tables.generated.h>
#include <nv/slider/state.hpp>
#include <nv/slider/windows/component.hpp>
#endif
#if NV_MOD_SELECT
#include <nv/select/nv_select_tables.generated.h>
#include <nv/select/state.hpp>
#include <nv/select/windows/component.hpp>
#endif
#if NV_MOD_DATE_PICKER
#include <nv/date_picker/nv_date_picker_tables.generated.h>
#include <nv/date_picker/state.hpp>
#include <nv/date_picker/windows/component.hpp>
#endif
#if NV_MOD_SEGMENTED_CONTROL
#include <nv/segmented_control/nv_segmented_control_tables.generated.h>
#include <nv/segmented_control/state.hpp>
#include <nv/segmented_control/windows/component.hpp>
#endif
#if NV_MOD_COLOR_PICKER
#include <nv/color_picker/nv_color_picker_tables.generated.h>
#include <nv/color_picker/state.hpp>
#include <nv/color_picker/windows/component.hpp>
#endif
#if NV_MOD_STEPPER
#include <nv/stepper/nv_stepper_tables.generated.h>
#include <nv/stepper/state.hpp>
#include <nv/stepper/windows/component.hpp>
#endif
#if NV_MOD_TIME_PICKER
#include <nv/time_picker/nv_time_picker_tables.generated.h>
#include <nv/time_picker/state.hpp>
#include <nv/time_picker/windows/component.hpp>
#endif

#include <commctrl.h>

#include <array>
#include <cmath>
#include <string>
#include <vector>

namespace {

using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;

[[maybe_unused]] void place_ctl(h::Nv02Writer& w, uint32_t id, float x, float y, float width, float height) {
  w.create(id);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(x));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(y));
  sized(w, id, width, height);
}

void flush_win(NvWinHostWindow& window) {
  (void)window.host().session().dispatch(ScriptedApp::flush_event(window.surface_id()));
  (void)window.host().pump();
  pump_win_messages();
}

void test_all_eight_controls_live_hwnd() {
  [[maybe_unused]] constexpr uint32_t kCb = 2u;
  [[maybe_unused]] constexpr uint32_t kSl = 3u;
  [[maybe_unused]] constexpr uint32_t kSel = 4u;
  [[maybe_unused]] constexpr uint32_t kDp = 5u;
  [[maybe_unused]] constexpr uint32_t kSeg = 6u;
  [[maybe_unused]] constexpr uint32_t kCp = 7u;
  [[maybe_unused]] constexpr uint32_t kSt = 8u;
  [[maybe_unused]] constexpr uint32_t kTp = 9u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  std::vector<uint32_t> kids;

#if NV_MOD_CHECKBOX
  place_ctl(w, kCb, 10.0f, 10.0f, 150.0f, 30.0f);
  w.set(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_UNCHECKED);
  (void)w.set_str(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_LABEL, "Accept");
  events(w, kCb, {NV_INTERACTION_EVENT_PRESS});
  kids.push_back(kCb);
#endif

#if NV_MOD_SLIDER
  place_ctl(w, kSl, 180.0f, 10.0f, 180.0f, 30.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MIN, 0.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MAX, 100.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_STEP, 1.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_VALUE, 25.0f);
  w.set_events(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_EVENTS_WORD,
               NV_SLIDER_EVENT_SET_CHANGE | NV_SLIDER_EVENT_SET_COMMIT);
  kids.push_back(kSl);
#endif

#if NV_MOD_SELECT
  place_ctl(w, kSel, 10.0f, 52.0f, 160.0f, 34.0f);
  const std::array<nv::select::SelectOptionView, 3> sel_opts{{
      {"us", "United States", false},
      {"de", "Germany", true},
      {"jp", "Japan", false},
  }};
  w.define_resource(201u, nv::select::kSelectOptionsKind, nv::select::encode_select_options_bytes(sel_opts));
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_OPTIONS, 201u);
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_SELECTED_INDEX, 0u);
  w.set_events(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_EVENTS_WORD, NV_SELECT_EVENT_SET_CHANGE);
  kids.push_back(kSel);
#endif

#if NV_MOD_DATE_PICKER
  place_ctl(w, kDp, 180.0f, 52.0f, 180.0f, 34.0f);
  const auto d0 = nv::date_picker::pack_date(2026, 6, 15);
  NV_CHECK(d0.has_value());
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_VALUE, static_cast<uint32_t>(*d0));
  w.set_events(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_EVENTS_WORD, NV_DATE_PICKER_EVENT_SET_CHANGE);
  kids.push_back(kDp);
#endif

#if NV_MOD_SEGMENTED_CONTROL
  place_ctl(w, kSeg, 10.0f, 96.0f, 240.0f, 34.0f);
  const std::array<nv::segmented_control::SegmentOptionView, 3> seg_opts{{
      {"d", "Day", false},
      {"w", "Week", true},
      {"m", "Month", false},
  }};
  w.define_resource(202u, nv::segmented_control::kSegmentedOptionsKind,
                    nv::segmented_control::encode_segmented_options_bytes(seg_opts));
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, 202u);
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX, 0u);
  w.set_events(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_EVENTS_WORD,
               NV_SEGMENTED_CONTROL_EVENT_SET_CHANGE);
  kids.push_back(kSeg);
#endif

#if NV_MOD_COLOR_PICKER
  place_ctl(w, kCp, 260.0f, 96.0f, 100.0f, 34.0f);
  w.set(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_VALUE, h::rgba(37, 99, 235));
  (void)w.set_str(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_LABEL, "Accent");
  w.set_events(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_EVENTS_WORD,
               NV_COLOR_PICKER_EVENT_SET_CHANGE | NV_COLOR_PICKER_EVENT_SET_COMMIT);
  kids.push_back(kCp);
#endif

#if NV_MOD_STEPPER
  place_ctl(w, kSt, 10.0f, 140.0f, 120.0f, 34.0f);
  w.set_f32(kSt, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_MIN, 0.0f);
  w.set_f32(kSt, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_MAX, 10.0f);
  w.set_f32(kSt, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_STEP, 1.0f);
  w.set_f32(kSt, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_VALUE, 0.0f);
  w.set_events(kSt, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_EVENTS_WORD,
               NV_STEPPER_EVENT_SET_CHANGE | NV_STEPPER_EVENT_SET_COMMIT);
  kids.push_back(kSt);
#endif

#if NV_MOD_TIME_PICKER
  place_ctl(w, kTp, 150.0f, 140.0f, 180.0f, 34.0f);
  const auto t0 = nv::time_picker::pack_time(9u, 15u, 0u);
  NV_CHECK(t0.has_value());
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_VALUE, static_cast<uint32_t>(*t0));
  w.set_bool(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_USE_24H, true);
  w.set_events(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_EVENTS_WORD, NV_TIME_PICKER_EVENT_SET_CHANGE);
  kids.push_back(kTp);
#endif

  w.set_children(1u, kids);

  NvWinHostWindow window(
      WinHostWindowOptions{.title = "nv-controls-hwnd-qa", .width = 400, .height = 220, .quit_on_destroy = false});
  std::string err;
  NV_CHECK(window.create(::GetModuleHandleW(nullptr), &err));
  nv::host_modules::register_component_plugins(window.host());
  NV_CHECK(window.host().attach_interface(&ScriptedApp::get_interface));
  pump_win_messages();

  [[maybe_unused]] auto& vt = window.host().visual_tree();
  std::vector<HWND> mounted_hwnds;

  // 1. Checkbox: real Win32 BUTTON (BS_3STATE), BN_CLICKED -> Press, controlled state sync.
#if NV_MOD_CHECKBOX
  HWND cb_hwnd = nv::checkbox_windows::checkbox_hwnd(vt, kCb);
  NV_CHECK(cb_hwnd != nullptr && ::IsWindow(cb_hwnd));
  mounted_hwnds.push_back(cb_hwnd);
  NV_CHECK(::SendMessageW(cb_hwnd, BM_GETCHECK, 0, 0) == BST_UNCHECKED);
  const size_t cb_before = app.events.size();
  ::SendMessageW(window.hwnd(), WM_COMMAND, MAKEWPARAM(::GetDlgCtrlID(cb_hwnd), BN_CLICKED),
                 reinterpret_cast<LPARAM>(cb_hwnd));
  pump_win_messages();
  NV_CHECK(app.events.size() > cb_before);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kCb) >= 1u);
  // Controlled: still unchecked until app writes back CHECKED.
  NV_CHECK(::SendMessageW(cb_hwnd, BM_GETCHECK, 0, 0) == BST_UNCHECKED);
  w.set(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_CHECKED);
  flush_win(window);
  NV_CHECK(::SendMessageW(cb_hwnd, BM_GETCHECK, 0, 0) == BST_CHECKED);
#endif

  // 2. Slider: real Win32 TRACKBAR_CLASSW, TBM_SETPOS + WM_HSCROLL -> Change + Commit.
#if NV_MOD_SLIDER
  HWND sl_hwnd = nv::slider_windows::slider_hwnd(vt, kSl);
  NV_CHECK(sl_hwnd != nullptr && ::IsWindow(sl_hwnd));
  mounted_hwnds.push_back(sl_hwnd);
  NV_CHECK(::SendMessageW(sl_hwnd, TBM_GETPOS, 0, 0) == 2500);
  ::SendMessageW(sl_hwnd, TBM_SETPOS, TRUE, 7000);
  ::SendMessageW(window.hwnd(), WM_HSCROLL, MAKEWPARAM(TB_THUMBTRACK, 7000), reinterpret_cast<LPARAM>(sl_hwnd));
  ::SendMessageW(window.hwnd(), WM_HSCROLL, MAKEWPARAM(TB_ENDTRACK, 0), reinterpret_cast<LPARAM>(sl_hwnd));
  pump_win_messages();
  const auto* sl_ch = app.last(NV_TABLE_SLIDER_KEY, NV_SLIDER_EVENT_CHANGE);
  const auto* sl_cm = app.last(NV_TABLE_SLIDER_KEY, NV_SLIDER_EVENT_COMMIT);
  NV_CHECK(sl_ch != nullptr && sl_cm != nullptr);
  const auto sl_val = nv::slider::decode_f32_bits(sl_ch->ev.payload[0]);
  NV_CHECK(sl_val.has_value() && std::fabs(*sl_val - 70.0f) < 0.01f);
#endif

  // 3. Select: real Win32 WC_COMBOBOXW, CBN_SELCHANGE dispatches enabled index & snaps back disabled.
#if NV_MOD_SELECT
  HWND sel_hwnd = nv::select_windows::select_hwnd(vt, kSel);
  NV_CHECK(sel_hwnd != nullptr && ::IsWindow(sel_hwnd));
  mounted_hwnds.push_back(sel_hwnd);
  NV_CHECK(::SendMessageW(sel_hwnd, CB_GETCOUNT, 0, 0) == 3);
  NV_CHECK(::SendMessageW(sel_hwnd, CB_GETCURSEL, 0, 0) == 0);
  // Select disabled option index 1 -> suppressed and snapped back to 0.
  const size_t sel_dis_before = app.events.size();
  ::SendMessageW(sel_hwnd, CB_SETCURSEL, 1, 0);
  ::SendMessageW(window.hwnd(), WM_COMMAND, MAKEWPARAM(::GetDlgCtrlID(sel_hwnd), CBN_SELCHANGE),
                 reinterpret_cast<LPARAM>(sel_hwnd));
  pump_win_messages();
  NV_CHECK(app.events.size() == sel_dis_before);
  NV_CHECK(::SendMessageW(sel_hwnd, CB_GETCURSEL, 0, 0) == 0);
  // Select enabled option index 2 -> dispatches Change(2).
  ::SendMessageW(sel_hwnd, CB_SETCURSEL, 2, 0);
  ::SendMessageW(window.hwnd(), WM_COMMAND, MAKEWPARAM(::GetDlgCtrlID(sel_hwnd), CBN_SELCHANGE),
                 reinterpret_cast<LPARAM>(sel_hwnd));
  pump_win_messages();
  const auto* sel_ev = app.last(NV_TABLE_SELECT_KEY, NV_SELECT_EVENT_CHANGE);
  NV_CHECK(sel_ev != nullptr && nv::select::decode_select_index(sel_ev->ev.payload[0]) == 2u);
#endif

  // 4. DatePicker: real Win32 DATETIMEPICK_CLASSW, DTM_GETSYSTEMTIME + WM_NOTIFY(DTN_DATETIMECHANGE).
#if NV_MOD_DATE_PICKER
  HWND dp_hwnd = nv::date_picker_windows::date_picker_hwnd(vt, kDp);
  NV_CHECK(dp_hwnd != nullptr && ::IsWindow(dp_hwnd));
  mounted_hwnds.push_back(dp_hwnd);
  SYSTEMTIME dp_st{};
  NV_CHECK(::SendMessageW(dp_hwnd, DTM_GETSYSTEMTIME, 0, reinterpret_cast<LPARAM>(&dp_st)) == GDT_VALID);
  NV_CHECK(dp_st.wYear == 2026u && dp_st.wMonth == 6u && dp_st.wDay == 15u);
  NMDATETIMECHANGE dp_chg{};
  dp_chg.nmhdr.hwndFrom = dp_hwnd;
  dp_chg.nmhdr.idFrom = static_cast<UINT_PTR>(::GetDlgCtrlID(dp_hwnd));
  dp_chg.nmhdr.code = DTN_DATETIMECHANGE;
  dp_chg.dwFlags = GDT_VALID;
  dp_chg.st.wYear = 2026u;
  dp_chg.st.wMonth = 12u;
  dp_chg.st.wDay = 25u;
  ::SendMessageW(window.hwnd(), WM_NOTIFY, dp_chg.nmhdr.idFrom, reinterpret_cast<LPARAM>(&dp_chg));
  pump_win_messages();
  const auto* dp_ev = app.last(NV_TABLE_DATE_PICKER_KEY, NV_DATE_PICKER_EVENT_CHANGE);
  const auto d_expected = nv::date_picker::pack_date(2026, 12, 25);
  NV_CHECK(dp_ev != nullptr && d_expected.has_value() &&
           nv::date_picker::decode_date_payload(dp_ev->ev.payload[0]) == *d_expected);
#endif

  // 5. SegmentedControl: real Win32 NvSegmentedControlWin32 HWND, disabled segment 1 ("Week")
  //    emits zero events and enabled segment 2 ("Month") dispatches Change(2).
#if NV_MOD_SEGMENTED_CONTROL
  HWND seg_hwnd = nv::segmented_control_windows::segmented_control_hwnd(vt, kSeg);
  NV_CHECK(seg_hwnd != nullptr && ::IsWindow(seg_hwnd));
  mounted_hwnds.push_back(seg_hwnd);
  RECT seg_rc{};
  NV_CHECK(::GetClientRect(seg_hwnd, &seg_rc));
  NV_CHECK(seg_rc.right - seg_rc.left > 100);
  const int seg_mid_y = (seg_rc.bottom - seg_rc.top) / 2;
  // Segment 1 ("Week", disabled) is in the center third of the HWND: clicking may focus the HWND
  // but must emit zero `NV_SEGMENTED_CONTROL_EVENT_CHANGE` events.
  const int seg1_x = (seg_rc.right - seg_rc.left) / 2;
  ::SendMessageW(seg_hwnd, WM_LBUTTONDOWN, MK_LBUTTON, MAKELPARAM(seg1_x, seg_mid_y));
  pump_win_messages();
  NV_CHECK(app.count(NV_TABLE_SEGMENTED_CONTROL_KEY, NV_SEGMENTED_CONTROL_EVENT_CHANGE, kSeg) == 0u);
  // Segment 2 ("Month") is in the rightmost third of the HWND.
  const int seg2_x = ((seg_rc.right - seg_rc.left) * 5) / 6;
  ::SendMessageW(seg_hwnd, WM_LBUTTONDOWN, MK_LBUTTON, MAKELPARAM(seg2_x, seg_mid_y));
  pump_win_messages();
  const auto* seg_ev = app.last(NV_TABLE_SEGMENTED_CONTROL_KEY, NV_SEGMENTED_CONTROL_EVENT_CHANGE);
  NV_CHECK(seg_ev != nullptr && nv::segmented_control::decode_segment_index(seg_ev->ev.payload[0]) == 2u);
#endif

  // 6. ColorPicker: real Win32 BS_OWNERDRAW swatch HWND, WM_DRAWITEM returns TRUE and paints
  //    the configured rgb(37, 99, 235) swatch, plus live disabled sync.
#if NV_MOD_COLOR_PICKER
  HWND cp_hwnd = nv::color_picker_windows::color_picker_hwnd(vt, kCp);
  NV_CHECK(cp_hwnd != nullptr && ::IsWindow(cp_hwnd));
  mounted_hwnds.push_back(cp_hwnd);
  NV_CHECK(::IsWindowEnabled(cp_hwnd) != FALSE);
  // Exercise real Win32 WM_DRAWITEM owner-draw swatch rendering on a 32-bit DIB memory DC.
  HDC screen_dc = ::GetDC(window.hwnd());
  HDC mem_dc = ::CreateCompatibleDC(screen_dc);
  BITMAPINFO bmi{};
  bmi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
  bmi.bmiHeader.biWidth = 100;
  bmi.bmiHeader.biHeight = -34;
  bmi.bmiHeader.biPlanes = 1;
  bmi.bmiHeader.biBitCount = 32;
  bmi.bmiHeader.biCompression = BI_RGB;
  void* dib_bits = nullptr;
  HBITMAP bmp = ::CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &dib_bits, nullptr, 0u);
  NV_CHECK(bmp != nullptr && dib_bits != nullptr);
  HGDIOBJ old_bmp = ::SelectObject(mem_dc, bmp);
  DRAWITEMSTRUCT dis{};
  dis.CtlType = ODT_BUTTON;
  dis.CtlID = static_cast<UINT>(::GetDlgCtrlID(cp_hwnd));
  dis.hwndItem = cp_hwnd;
  dis.hDC = mem_dc;
  dis.rcItem = RECT{0, 0, 100, 34};
  dis.itemAction = ODA_DRAWENTIRE;
  const LRESULT draw_res =
      ::SendMessageW(window.hwnd(), WM_DRAWITEM, dis.CtlID, reinterpret_cast<LPARAM>(&dis));
  NV_CHECK(draw_res == TRUE);
  bool saw_swatch_blue = false;
  const auto* px32 = static_cast<const uint32_t*>(dib_bits);
  for (int i = 0; i < 100 * 34; ++i) {
    const uint32_t b = px32[i] & 0xFFu;
    const uint32_t g = (px32[i] >> 8u) & 0xFFu;
    const uint32_t r = (px32[i] >> 16u) & 0xFFu;
    if (r == 37u && g == 99u && b == 235u) {
      saw_swatch_blue = true;
      break;
    }
  }
  NV_CHECK(saw_swatch_blue);
  ::SelectObject(mem_dc, old_bmp);
  ::DeleteObject(bmp);
  ::DeleteDC(mem_dc);
  ::ReleaseDC(window.hwnd(), screen_dc);
  // Live disabled prop toggles ::IsWindowEnabled on the real Win32 HWND.
  w.set(kCp, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush_win(window);
  NV_CHECK(::IsWindowEnabled(cp_hwnd) == FALSE);
#endif

  // 7. Stepper: real Win32 NvStepperWin32 container + split `-`/`+` BUTTON children, click `+`.
#if NV_MOD_STEPPER
  HWND st_hwnd = nv::stepper_windows::stepper_hwnd(vt, kSt);
  NV_CHECK(st_hwnd != nullptr && ::IsWindow(st_hwnd));
  mounted_hwnds.push_back(st_hwnd);
  HWND dec_btn = ::GetWindow(st_hwnd, GW_CHILD);
  HWND inc_btn = dec_btn != nullptr ? ::GetWindow(dec_btn, GW_HWNDNEXT) : nullptr;
  NV_CHECK(dec_btn != nullptr && ::IsWindow(dec_btn) && inc_btn != nullptr && ::IsWindow(inc_btn));
  // At value=0 (min=0), `-` is disabled and `+` is enabled.
  NV_CHECK(::IsWindowEnabled(dec_btn) == FALSE && ::IsWindowEnabled(inc_btn) != FALSE);
  ::SendMessageW(st_hwnd, WM_COMMAND, MAKEWPARAM(::GetDlgCtrlID(inc_btn), BN_CLICKED),
                 reinterpret_cast<LPARAM>(inc_btn));
  pump_win_messages();
  const auto* st_ch = app.last(NV_TABLE_STEPPER_KEY, NV_STEPPER_EVENT_CHANGE);
  const auto* st_cm = app.last(NV_TABLE_STEPPER_KEY, NV_STEPPER_EVENT_COMMIT);
  NV_CHECK(st_ch != nullptr && st_cm != nullptr);
  const auto st_val = nv::stepper::decode_stepper_value(st_ch->ev.payload[0]);
  NV_CHECK(st_val.has_value() && std::fabs(*st_val - 1.0f) < 0.01f);
#endif

  // 8. TimePicker: real Win32 DATETIMEPICK_CLASSW, DTM_GETSYSTEMTIME + WM_NOTIFY(DTN_DATETIMECHANGE).
#if NV_MOD_TIME_PICKER
  HWND tp_hwnd = nv::time_picker_windows::time_picker_hwnd(vt, kTp);
  NV_CHECK(tp_hwnd != nullptr && ::IsWindow(tp_hwnd));
  mounted_hwnds.push_back(tp_hwnd);
  SYSTEMTIME tp_st{};
  NV_CHECK(::SendMessageW(tp_hwnd, DTM_GETSYSTEMTIME, 0, reinterpret_cast<LPARAM>(&tp_st)) == GDT_VALID);
  NV_CHECK(tp_st.wHour == 9u && tp_st.wMinute == 15u);
  NMDATETIMECHANGE tp_chg{};
  tp_chg.nmhdr.hwndFrom = tp_hwnd;
  tp_chg.nmhdr.idFrom = static_cast<UINT_PTR>(::GetDlgCtrlID(tp_hwnd));
  tp_chg.nmhdr.code = DTN_DATETIMECHANGE;
  tp_chg.dwFlags = GDT_VALID;
  tp_chg.st.wHour = 16u;
  tp_chg.st.wMinute = 45u;
  tp_chg.st.wSecond = 0u;
  ::SendMessageW(window.hwnd(), WM_NOTIFY, tp_chg.nmhdr.idFrom, reinterpret_cast<LPARAM>(&tp_chg));
  pump_win_messages();
  const auto* tp_ev = app.last(NV_TABLE_TIME_PICKER_KEY, NV_TIME_PICKER_EVENT_CHANGE);
  const auto t_expected = nv::time_picker::pack_time(16u, 45u, 0u);
  NV_CHECK(tp_ev != nullptr && t_expected.has_value() &&
           nv::time_picker::decode_time_payload(tp_ev->ev.payload[0]) == *t_expected);
#endif

  NV_CHECK(mounted_hwnds.size() == kids.size());

  // Unmount every control and verify every native Win32 child HWND is destroyed cleanly.
  w.set_children(1u, {});
  for (uint32_t id : kids) w.remove(id);
  flush_win(window);
  for (HWND hw : mounted_hwnds) {
    NV_CHECK(!::IsWindow(hw));
  }

  window.close();
  pump_win_messages();
}

}  // namespace

void nv_test_win_controls_hwnd() { test_all_eight_controls_live_hwnd(); }
