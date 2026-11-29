#include "NveLinkingWin.hpp"

#include <nve/host/utf16.hpp>
#include <nve/linking/linking_validate.hpp>

#if defined(_WIN32)
#include <windows.h>
#include <shellapi.h>
#include <shlwapi.h>
#endif

namespace nve::linking_win {

void WinLinkingHost::set_event_sink(NveDirectEventSink sink, NveSurfaceToken target) noexcept {
  std::lock_guard<std::mutex> lock(mu_);
  event_sink_ = sink;
  event_target_ = nve::host::canonicalize_surface_token(target);
}

void WinLinkingHost::set_initial_url(std::optional<std::string> url) {
  std::lock_guard<std::mutex> lock(mu_);
  if (url.has_value()) {
    const std::string_view valid = nve::linking_cxx::validate_linking_url(*url);
    initial_url_ = std::string(valid);
  } else {
    initial_url_.reset();
  }
}

int32_t WinLinkingHost::deliver_incoming_url(std::string_view url) {
  const std::string_view valid = nve::linking_cxx::validate_linking_url(url);
  NveDirectEventSink sink{nullptr, nullptr};
  NveSurfaceToken target{0u, 0u};
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (!initial_url_.has_value()) initial_url_ = std::string(valid);
    sink = event_sink_;
    target = event_target_;
  }
  return nve::hybrid::LinkingHostRegistration::pushUrlReceived(sink, target, valid);
}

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
  const std::string_view scheme = nve::linking_cxx::extract_url_scheme(valid);
  const auto u16 = nve::host::utf8_to_utf16(scheme);
  if (!u16.has_value()) return false;
  const std::wstring wscheme(reinterpret_cast<const wchar_t*>(u16->data()), u16->size());
  DWORD cch = 0u;
  const HRESULT hr = ::AssocQueryStringW(
      ASSOCF_INIT_IGNOREUNKNOWN | ASSOCF_NOFIXUPS, ASSOCSTR_COMMAND, wscheme.c_str(), L"open",
      nullptr, &cch);
  return (hr == S_OK || hr == S_FALSE) && cch > 1u;
#else
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "Win32 AssocQueryStringW requires Windows");
#endif
}

std::optional<std::string> WinLinkingHost::initialUrl(NveSurfaceToken /*surface*/) {
  std::lock_guard<std::mutex> lock(mu_);
  return initial_url_;
}

}  // namespace nve::linking_win
