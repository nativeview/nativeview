// Internal Win32 linking helpers shared by `NveLinkingWin.cpp` and `NveLinkingQt.cpp`.
#pragma once

#if defined(_WIN32)
#include <nve/host/utf16.hpp>

#include <windows.h>
#include <objbase.h>
#include <shlwapi.h>

#include <string>
#include <string_view>

namespace nve::linking_win_detail {

/// Scoped COM STA initializer for Win32 `ShellExecuteW` calls on arbitrary threads (e.g. `nve pair`).
/// Calls `CoUninitialize` only when `CoInitializeEx` succeeded; ignores `RPC_E_CHANGED_MODE`.
class ScopedComSta final {
 public:
  ScopedComSta() noexcept {
    const HRESULT hr = ::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    should_uninit_ = SUCCEEDED(hr);
  }

  ~ScopedComSta() noexcept {
    if (should_uninit_) ::CoUninitialize();
  }

  ScopedComSta(const ScopedComSta&) = delete;
  ScopedComSta& operator=(const ScopedComSta&) = delete;

 private:
  bool should_uninit_ = false;
};

/// Queries whether a registered URL protocol handler exists for `scheme` via `AssocQueryStringW`
/// with `ASSOCF_IS_PROTOCOL` so non-URL `HKCR` ProgIDs (`txtfile`, `exefile`, `cmdfile`) are never matched.
[[nodiscard]] inline bool win32_assoc_has_protocol_handler(std::string_view scheme) noexcept {
  if (scheme.empty()) return false;
  const auto u16 = nve::host::utf8_to_utf16(scheme);
  if (!u16.has_value() || u16->empty()) return false;
  const std::wstring wscheme(reinterpret_cast<const wchar_t*>(u16->data()), u16->size());
  DWORD cch = 0u;
  const HRESULT hr = ::AssocQueryStringW(
      ASSOCF_IS_PROTOCOL | ASSOCF_INIT_IGNOREUNKNOWN | ASSOCF_NOFIXUPS,
      ASSOCSTR_COMMAND,
      wscheme.c_str(),
      L"open",
      nullptr,
      &cch);
  return (hr == S_OK || hr == S_FALSE) && cch > 1u;
}

}  // namespace nve::linking_win_detail
#endif
