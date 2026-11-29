#include "NveLinkingWin.hpp"

#include <nve/host/utf16.hpp>
#include <nve/linking/linking_validate.hpp>

#if defined(_WIN32)
#include "NveLinkingWinDetail.hpp"
#include <shellapi.h>
#endif

namespace nve::linking_win {

void WinLinkingHost::openUrl(NveSurfaceToken /*surface*/, std::string_view url) {
  const std::string_view valid = nve::linking_cxx::validate_linking_url(url);
  if (!nve::linking_cxx::is_win32_safe_open_url(valid)) {
    throw nve::host::DirectError(
        NVE_MOD_PERMISSION_DENIED, "URL scheme blocked by Win32 ShellExecuteW policy");
  }
#if defined(_WIN32)
  const auto u16 = nve::host::utf8_to_utf16(valid);
  if (!u16.has_value()) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "URL is not valid UTF-8");
  }
  const std::wstring wurl(reinterpret_cast<const wchar_t*>(u16->data()), u16->size());
  nve::linking_win_detail::ScopedComSta com_sta;
  const HINSTANCE rc = ::ShellExecuteW(
      static_cast<HWND>(owner_hwnd_.load(std::memory_order_acquire)), L"open", wurl.c_str(),
      nullptr, nullptr, SW_SHOWNORMAL);
  if (reinterpret_cast<intptr_t>(rc) <= 32) {
    throw nve::host::DirectError(
        NVE_MOD_IO_ERROR,
        "Win32 ShellExecuteW failed (" + std::to_string(reinterpret_cast<intptr_t>(rc)) + ")");
  }
#else
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "Win32 ShellExecuteW requires Windows");
#endif
}

bool WinLinkingHost::canOpenUrl(NveSurfaceToken /*surface*/, std::string_view url) {
  const std::string_view valid = nve::linking_cxx::validate_linking_url(url);
  if (!nve::linking_cxx::is_win32_safe_open_url(valid)) {
    return false;
  }
#if defined(_WIN32)
  return nve::linking_win_detail::win32_assoc_has_protocol_handler(
      nve::linking_cxx::extract_url_scheme(valid));
#else
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "Win32 AssocQueryStringW requires Windows");
#endif
}

}  // namespace nve::linking_win
