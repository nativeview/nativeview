// One WinHTTP session: its connections, proxy settings, and TLS settings.
#pragma once

#include <windows.h>

#include <winhttp.h>

#include <memory>

#include "certificates.hpp"

namespace nv::http::windows {

/// Highest bits of `WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL` that `handle` accepts out of `wanted`.
DWORD enable_protocols(HINTERNET handle, DWORD wanted);

inline bool set_option(HINTERNET handle, DWORD option, DWORD value) {
  return WinHttpSetOption(handle, option, &value, sizeof(value)) != FALSE;
}

inline void close_http(HINTERNET handle) { WinHttpCloseHandle(handle); }

using HttpHandle = Owned<HINTERNET, close_http>;

class Session {
 public:
  /// Returns an `NvModStatus`.
  static int32_t open(const NvHttpTransportConfig& config, std::shared_ptr<Session>& out);

  HINTERNET handle() const { return handle_.get(); }
  HCERTSTORE authorities() const { return authorities_.get(); }
  PCCERT_CONTEXT certificate() const { return identity_.certificate(); }
  const std::wstring& proxy() const { return proxy_; }

 private:
  // The connections must be gone before the certificate they present.
  Store authorities_;
  Identity identity_;
  std::wstring proxy_;
  HttpHandle handle_;
};

}  // namespace nv::http::windows
