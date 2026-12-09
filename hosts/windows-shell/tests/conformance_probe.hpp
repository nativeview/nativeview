#pragma once

#include "../Hooks.hpp"
#include "d2d_offscreen.hpp"

#include <nv/host/utf16.hpp>

#include <UIAutomation.h>
#include <windows.h>
#include <wrl/client.h>

#include <cmath>
#include <condition_variable>
#include <cstdint>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <thread>
#include <utility>
#include <vector>

namespace nv::win::test {

inline void conformance_pump_messages() {
  MSG msg{};
  for (int i = 0; i < 200 && ::PeekMessageW(&msg, nullptr, 0, 0, PM_REMOVE); ++i) {
    ::TranslateMessage(&msg);
    ::DispatchMessageW(&msg);
  }
}

/// Maps a W3C `KeyboardEvent.key` string from the conformance key set to a Win32 `VK_*` code.
inline WPARAM conformance_vk_of(std::string_view key) {
  if (key.size() == 1u) {
    const unsigned char ch = static_cast<unsigned char>(key[0]);
    if (ch >= 'a' && ch <= 'z') return static_cast<WPARAM>(ch - 'a' + 'A');
    if ((ch >= 'A' && ch <= 'Z') || (ch >= '0' && ch <= '9')) return static_cast<WPARAM>(ch);
    if (ch == ' ') return VK_SPACE;
  }
  if (key == "Tab") return VK_TAB;
  if (key == "Enter") return VK_RETURN;
  if (key == "Escape") return VK_ESCAPE;
  if (key == "Backspace") return VK_BACK;
  if (key == "ArrowLeft") return VK_LEFT;
  if (key == "ArrowRight") return VK_RIGHT;
  if (key == "ArrowUp") return VK_UP;
  if (key == "ArrowDown") return VK_DOWN;
  NV_CHECK(!"key outside the conformance key set");
  return 0u;
}

/// Maps the W3C ARIA role string exposed by Windows UI Automation (`UIA_AriaRolePropertyId`) and
/// the fallback UIA control type to the generated `NV_ARIA_ROLE_*` constant.
inline uint8_t uia_role_to_aria_role(std::string_view aria_role, CONTROLTYPEID control_type) noexcept {
  if (aria_role == "button") return NV_ARIA_ROLE_BUTTON;
  if (aria_role == "link") return NV_ARIA_ROLE_LINK;
  if (aria_role == "heading") return NV_ARIA_ROLE_HEADING;
  if (aria_role == "img") return NV_ARIA_ROLE_IMAGE;
  if (aria_role == "textbox") return NV_ARIA_ROLE_TEXT_BOX;
  if (aria_role == "searchbox") return NV_ARIA_ROLE_SEARCH_BOX;
  if (aria_role == "checkbox") return NV_ARIA_ROLE_CHECKBOX;
  if (aria_role == "switch") return NV_ARIA_ROLE_SWITCH;
  if (aria_role == "radio") return NV_ARIA_ROLE_RADIO;
  if (aria_role == "slider") return NV_ARIA_ROLE_SLIDER;
  if (aria_role == "tab") return NV_ARIA_ROLE_TAB;
  if (aria_role == "tablist") return NV_ARIA_ROLE_TAB_LIST;
  if (aria_role == "tabpanel") return NV_ARIA_ROLE_TAB_PANEL;
  if (aria_role == "dialog") return NV_ARIA_ROLE_DIALOG;
  if (aria_role == "alertdialog") return NV_ARIA_ROLE_ALERT_DIALOG;
  if (aria_role == "alert") return NV_ARIA_ROLE_ALERT;
  if (aria_role == "status") return NV_ARIA_ROLE_STATUS;
  if (aria_role == "tooltip") return NV_ARIA_ROLE_TOOLTIP;
  if (aria_role == "navigation") return NV_ARIA_ROLE_NAVIGATION;
  if (aria_role == "main") return NV_ARIA_ROLE_MAIN;
  if (aria_role == "article") return NV_ARIA_ROLE_ARTICLE;
  if (aria_role == "complementary") return NV_ARIA_ROLE_COMPLEMENTARY;
  if (aria_role == "banner") return NV_ARIA_ROLE_BANNER;
  if (aria_role == "contentinfo") return NV_ARIA_ROLE_CONTENT_INFO;
  if (aria_role == "form") return NV_ARIA_ROLE_FORM;
  if (aria_role == "region") return NV_ARIA_ROLE_REGION;
  if (aria_role == "group") return NV_ARIA_ROLE_GROUP;
  if (aria_role == "list") return NV_ARIA_ROLE_LIST;
  if (aria_role == "listitem") return NV_ARIA_ROLE_LIST_ITEM;
  if (aria_role == "listbox") return NV_ARIA_ROLE_LIST_BOX;
  if (aria_role == "option") return NV_ARIA_ROLE_OPTION;
  if (aria_role == "menu") return NV_ARIA_ROLE_MENU;
  if (aria_role == "menuitem") return NV_ARIA_ROLE_MENU_ITEM;
  if (aria_role == "separator") return NV_ARIA_ROLE_SEPARATOR;
  if (aria_role == "table") return NV_ARIA_ROLE_TABLE;
  if (aria_role == "row") return NV_ARIA_ROLE_ROW;
  if (aria_role == "cell") return NV_ARIA_ROLE_CELL;
  if (aria_role == "columnheader") return NV_ARIA_ROLE_COLUMN_HEADER;
  if (aria_role == "rowheader") return NV_ARIA_ROLE_ROW_HEADER;
  if (aria_role == "code") return NV_ARIA_ROLE_CODE;
  if (aria_role == "progressbar") return NV_ARIA_ROLE_PROGRESS_BAR;
  if (aria_role == "combobox") return NV_ARIA_ROLE_COMBO_BOX;
  if (aria_role == "grid") return NV_ARIA_ROLE_GRID;
  if (aria_role == "gridcell") return NV_ARIA_ROLE_GRID_CELL;
  if (aria_role == "radiogroup") return NV_ARIA_ROLE_RADIO_GROUP;
  if (aria_role == "meter") return NV_ARIA_ROLE_METER;
  if (aria_role == "tree") return NV_ARIA_ROLE_TREE;
  if (aria_role == "treeitem") return NV_ARIA_ROLE_TREE_ITEM;
  if (control_type == UIA_TextControlTypeId) return NV_ARIA_ROLE_TEXT;
  return 0xFFu;
}

inline std::string bstr_to_utf8(BSTR bstr) {
  if (bstr == nullptr) return {};
  const UINT len = ::SysStringLen(bstr);
  if (len == 0u) return {};
  return host::wstring_to_utf8_or_empty(std::wstring_view(bstr, len));
}

/// Checks whether `elem`'s UIA RuntimeId matches primary `NodeId` `target_node` in `TreeIndex(0)`.
/// `accesskit_windows` appends `[hi_local_id, lo_local_id, hi_tree_idx, lo_tree_idx]` after the
/// host HWND prefix, where `lo_local_id == NodeId::raw()` and bit 31 of `hi_local_id` is 0 for
/// primary nodes (1 for synthetic `TextRun` children).
inline bool uia_element_matches_node(IUIAutomationElement* elem, uint32_t target_node) {
  SAFEARRAY* sa = nullptr;
  if (FAILED(elem->GetRuntimeId(&sa)) || sa == nullptr) return false;
  bool match = false;
  LONG lb = 0, ub = -1;
  if (SUCCEEDED(::SafeArrayGetLBound(sa, 1, &lb)) && SUCCEEDED(::SafeArrayGetUBound(sa, 1, &ub))) {
    const LONG count = ub - lb + 1;
    if (count >= 4) {
      int* data = nullptr;
      if (SUCCEEDED(::SafeArrayAccessData(sa, reinterpret_cast<void**>(&data))) && data != nullptr) {
        const uint32_t hi_local = static_cast<uint32_t>(data[count - 4]);
        const uint32_t lo_local = static_cast<uint32_t>(data[count - 3]);
        const uint32_t hi_tree = static_cast<uint32_t>(data[count - 2]);
        const uint32_t lo_tree = static_cast<uint32_t>(data[count - 1]);
        match = hi_tree == 0u && lo_tree == 0u && (hi_local & 0x80000000u) == 0u && lo_local == target_node;
        (void)::SafeArrayUnaccessData(sa);
      }
    }
  }
  (void)::SafeArrayDestroy(sa);
  return match;
}

struct UiaA11ySnapshot {
  uint8_t role = 0xFFu;
  std::string label;
  std::optional<uint8_t> checked;
  std::optional<float> value_now;
};

/// Dedicated MTA COM worker thread for `IUIAutomation` queries: Microsoft recommends running UIA
/// clients off the target HWND's UI thread while the UI thread pumps messages so `WM_GETOBJECT`
/// and UIA COM marshaling never deadlock.
class UiaClientWorker {
 public:
  UiaClientWorker()
      : done_event_(::CreateEventW(nullptr, TRUE, FALSE, nullptr)),
        worker_([this] { run_loop(); }) {
    NV_CHECK(done_event_ != nullptr);
  }

  ~UiaClientWorker() {
    {
      std::lock_guard<std::mutex> lock(mu_);
      stop_ = true;
    }
    cv_.notify_one();
    if (worker_.joinable()) worker_.join();
    if (done_event_ != nullptr) ::CloseHandle(done_event_);
  }

  UiaClientWorker(const UiaClientWorker&) = delete;
  UiaClientWorker& operator=(const UiaClientWorker&) = delete;

  std::optional<UiaA11ySnapshot> query_node(HWND hwnd, uint32_t node_id) {
    if (hwnd == nullptr) return std::nullopt;
    (void)::ResetEvent(done_event_);
    {
      std::lock_guard<std::mutex> lock(mu_);
      req_hwnd_ = hwnd;
      req_node_ = node_id;
      result_.reset();
      pending_ = true;
    }
    cv_.notify_one();

    // Pump the UI thread's Win32 message queue until the MTA worker finishes the UIA query.
    for (;;) {
      const DWORD wait = ::MsgWaitForMultipleObjects(1u, &done_event_, FALSE, 5000u, QS_ALLINPUT);
      if (wait == WAIT_OBJECT_0) break;
      NV_CHECK(wait == WAIT_OBJECT_0 + 1u);
      conformance_pump_messages();
    }
    conformance_pump_messages();

    std::lock_guard<std::mutex> lock(mu_);
    return std::move(result_);
  }

 private:
  void run_loop() {
    using Microsoft::WRL::ComPtr;
    const HRESULT hr_co = ::CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    const bool need_uninit = SUCCEEDED(hr_co);
    ComPtr<IUIAutomation> uia;
    const HRESULT hr_uia =
        ::CoCreateInstance(CLSID_CUIAutomation, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&uia));

    for (;;) {
      HWND hwnd = nullptr;
      uint32_t node_id = 0u;
      {
        std::unique_lock<std::mutex> lock(mu_);
        cv_.wait(lock, [this] { return stop_ || pending_; });
        if (stop_) break;
        hwnd = req_hwnd_;
        node_id = req_node_;
        pending_ = false;
      }

      std::optional<UiaA11ySnapshot> out;
      if (SUCCEEDED(hr_uia) && uia != nullptr) {
        out = query_live(uia.Get(), hwnd, node_id);
      }

      {
        std::lock_guard<std::mutex> lock(mu_);
        result_ = std::move(out);
      }
      (void)::SetEvent(done_event_);
    }

    uia.Reset();
    if (need_uninit) ::CoUninitialize();
  }

  static std::optional<UiaA11ySnapshot> query_live(IUIAutomation* uia, HWND hwnd, uint32_t node_id) {
    using Microsoft::WRL::ComPtr;
    ComPtr<IUIAutomationElement> root;
    if (FAILED(uia->ElementFromHandle(hwnd, &root)) || root == nullptr) return std::nullopt;
    ComPtr<IUIAutomationCondition> true_cond;
    if (FAILED(uia->CreateTrueCondition(&true_cond)) || true_cond == nullptr) return std::nullopt;

    ComPtr<IUIAutomationElement> found;
    if (uia_element_matches_node(root.Get(), node_id)) {
      found = root;
    } else {
      ComPtr<IUIAutomationElementArray> all;
      if (SUCCEEDED(root->FindAll(TreeScope_Descendants, true_cond.Get(), &all)) && all != nullptr) {
        int count = 0;
        if (SUCCEEDED(all->get_Length(&count))) {
          for (int i = 0; i < count; ++i) {
            ComPtr<IUIAutomationElement> cand;
            if (SUCCEEDED(all->GetElement(i, &cand)) && cand != nullptr &&
                uia_element_matches_node(cand.Get(), node_id)) {
              found = cand;
              break;
            }
          }
        }
      }
    }
    if (found == nullptr) return std::nullopt;

    UiaA11ySnapshot snap{};
    BSTR name_bstr = nullptr;
    if (SUCCEEDED(found->get_CurrentName(&name_bstr)) && name_bstr != nullptr) {
      snap.label = bstr_to_utf8(name_bstr);
      ::SysFreeString(name_bstr);
    }

    std::string aria_role;
    BSTR aria_bstr = nullptr;
    if (SUCCEEDED(found->get_CurrentAriaRole(&aria_bstr)) && aria_bstr != nullptr) {
      aria_role = bstr_to_utf8(aria_bstr);
      ::SysFreeString(aria_bstr);
    }
    CONTROLTYPEID ctype = 0;
    (void)found->get_CurrentControlType(&ctype);
    snap.role = uia_role_to_aria_role(aria_role, ctype);

    ComPtr<IUIAutomationTogglePattern> toggle;
    if (SUCCEEDED(found->GetCurrentPatternAs(UIA_TogglePatternId, IID_PPV_ARGS(&toggle))) &&
        toggle != nullptr) {
      ToggleState ts = ToggleState_Off;
      if (SUCCEEDED(toggle->get_CurrentToggleState(&ts))) {
        switch (ts) {
          case ToggleState_Off: snap.checked = NV_ARIA_TRI_STATE_FALSE; break;
          case ToggleState_On: snap.checked = NV_ARIA_TRI_STATE_TRUE; break;
          case ToggleState_Indeterminate: snap.checked = NV_ARIA_TRI_STATE_MIXED; break;
        }
      }
    } else {
      ComPtr<IUIAutomationSelectionItemPattern> sel;
      if (SUCCEEDED(found->GetCurrentPatternAs(UIA_SelectionItemPatternId, IID_PPV_ARGS(&sel))) &&
          sel != nullptr) {
        BOOL is_sel = FALSE;
        if (SUCCEEDED(sel->get_CurrentIsSelected(&is_sel))) {
          snap.checked = is_sel ? NV_ARIA_TRI_STATE_TRUE : NV_ARIA_TRI_STATE_FALSE;
        }
      }
    }

    ComPtr<IUIAutomationRangeValuePattern> rv;
    if (SUCCEEDED(found->GetCurrentPatternAs(UIA_RangeValuePatternId, IID_PPV_ARGS(&rv))) &&
        rv != nullptr) {
      double val = 0.0;
      if (SUCCEEDED(rv->get_CurrentValue(&val)) && std::isfinite(val)) {
        snap.value_now = static_cast<float>(val);
      }
    }

    return snap;
  }

  HANDLE done_event_ = nullptr;
  std::mutex mu_;
  std::condition_variable cv_;
  bool stop_ = false;
  bool pending_ = false;
  HWND req_hwnd_ = nullptr;
  uint32_t req_node_ = 0u;
  std::optional<UiaA11ySnapshot> result_;
  std::thread worker_;
};

template <class Suite>
class WinConformanceProbe final : public Suite::Probe {
 public:
  using SetupFn = std::function<void(NvWinHost&)>;

  explicit WinConformanceProbe(const typename Suite::Case& c, SetupFn setup = {})
      : width_(c.width), height_(c.height), setup_(std::move(setup)) {}

  ~WinConformanceProbe() override {
    if (window_ != nullptr) {
      window_->close();
      conformance_pump_messages();
      window_.reset();
      conformance_pump_messages();
    }
  }

  void deliver(std::span<const uint8_t> frame) override {
    app_.serve(frame);
    if (window_ == nullptr) {
      window_ = std::make_unique<NvWinHostWindow>(
          WinHostWindowOptions{
              .title = "nv-conformance",
              .width = static_cast<int>(width_),
              .height = static_cast<int>(height_),
              .surface_id = 1u,
              .quit_on_destroy = false,
          },
          make_win_shell_window_hooks());
      std::string err;
      NV_CHECK(window_->create(::GetModuleHandleW(nullptr), &err));
      if (setup_) setup_(window_->host());
      NV_CHECK(window_->host().attach_interface(&ScriptedApp::get_interface));
      window_->host().set_surface_size(width_, height_, window_->dpi_scale());
      conformance_pump_messages();
    } else {
      flush(window_->host());
      conformance_pump_messages();
    }
  }

  std::optional<typename Suite::Rect> frame(uint32_t node) override {
    if (window_ == nullptr) return std::nullopt;
    const NvWinVisualTree& tree = window_->host().visual_tree();
    const WinNodeVisual* v = tree.find(node);
    if (v == nullptr) return std::nullopt;
    for (const WinNodeVisual* cur = v; cur != nullptr; cur = tree.parent_in_layer(cur)) {
      if (cur->display_none) return std::nullopt;
    }
    const auto f = tree.frame_of(node);
    if (!f) return std::nullopt;
    return typename Suite::Rect{f->rect.x, f->rect.y, f->rect.width, f->rect.height};
  }

  uint32_t hit(float x, float y) override {
    if (window_ == nullptr) return 0u;
    const WinNodeVisual* v = window_->host().visual_tree().hit_test(x, y);
    return v != nullptr ? v->id : 0u;
  }

  void click(float x, float y) override {
    if (window_ == nullptr) return;
    const float s = window_->dpi_scale();
    const LPARAM lp = MAKELPARAM(static_cast<int>(std::lround(x * s)),
                                 static_cast<int>(std::lround(y * s)));
    (void)::SendMessageW(window_->hwnd(), WM_LBUTTONDOWN, MK_LBUTTON, lp);
    (void)::SendMessageW(window_->hwnd(), WM_LBUTTONUP, 0, lp);
    conformance_pump_messages();
  }

  void key(uint32_t node, std::string_view key) override {
    if (window_ == nullptr) return;
    if (node != 0u) (void)window_->host().set_focused_node(node);
    const WPARAM vk = conformance_vk_of(key);
    (void)::SendMessageW(window_->hwnd(), WM_KEYDOWN, vk, 0);
    (void)::SendMessageW(window_->hwnd(), WM_KEYUP, vk, 0);
    conformance_pump_messages();
  }

  std::vector<typename Suite::Event> take_events() override {
    return app_.take_interaction_events<typename Suite::Event>();
  }

  std::optional<typename Suite::A11y> a11y(uint32_t node) override {
    if (window_ == nullptr) return std::nullopt;
    const auto snap = uia_worker_.query_node(window_->hwnd(), node);
    if (!snap) return std::nullopt;
    return typename Suite::A11y{snap->role, snap->label, snap->checked, snap->value_now};
  }

  std::optional<uint32_t> pixel(float x, float y) override {
    if (window_ == nullptr) return std::nullopt;
    const UINT w = static_cast<UINT>(width_);
    const UINT h = static_cast<UINT>(height_);
    if (x < 0.0f || y < 0.0f || static_cast<UINT>(x) >= w || static_cast<UINT>(y) >= h) {
      return std::nullopt;
    }
    Offscreen off(w, h);
    NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(off.rt, off.factory, window_->host().visual_tree(),
                                             window_->host().text_measurer(), off.cache)));
    const uint32_t argb = off.pixel(static_cast<UINT>(x), static_cast<UINT>(y));
    const uint32_t a = (argb >> 24u) & 0xFFu;
    const auto unpremul = [a](uint32_t c) -> uint32_t {
      return a == 0u ? 0u : std::min<uint32_t>(255u, (c * 255u + a / 2u) / a);
    };
    const uint32_t r = unpremul((argb >> 16u) & 0xFFu);
    const uint32_t g = unpremul((argb >> 8u) & 0xFFu);
    const uint32_t b = unpremul(argb & 0xFFu);
    return (r << 24u) | (g << 16u) | (b << 8u) | a;
  }

  void focus(uint32_t node) override {
    if (window_ == nullptr) return;
    (void)window_->host().set_focused_node(node);
    conformance_pump_messages();
  }

  uint32_t focused() override {
    return window_ != nullptr ? window_->host().focused_node() : 0u;
  }

  std::vector<uint32_t> take_close_events() override { return app_.take_close_events(); }

  void scroll(uint32_t node, float dx, float dy) override {
    if (window_ == nullptr) return;
    const WinNodeVisual* v = window_->host().visual_tree().find(node);
    if (v == nullptr) return;
    (void)window_->host().dispatch_scroll(node, v->scroll_x + dx, v->scroll_y + dy);
    conformance_pump_messages();
  }

  std::optional<std::pair<float, float>> scroll_offset(uint32_t node) override {
    if (window_ == nullptr) return std::nullopt;
    const WinNodeVisual* v = window_->host().visual_tree().find(node);
    if (v == nullptr || !v->scrollable()) return std::nullopt;
    return std::pair<float, float>{v->scroll_x, v->scroll_y};
  }

 private:
  float width_, height_;
  SetupFn setup_;
  UiaClientWorker uia_worker_;
  ScriptedApp app_;  // outlives the host's runtime surface
  std::unique_ptr<NvWinHostWindow> window_;
};

}  // namespace nv::win::test
