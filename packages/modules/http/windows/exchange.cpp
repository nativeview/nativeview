// Before `winhttp.h`, which declares `WINHTTP_CONNECTION_INFO` only with the socket types.
#include <winsock2.h>
#include <ws2tcpip.h>

#include "exchange.hpp"

#include <algorithm>
#include <array>
#include <cstring>

#include "text.hpp"

namespace nv::http::windows {
namespace {

constexpr DWORD kNotifications = WINHTTP_CALLBACK_FLAG_ALL_COMPLETIONS | WINHTTP_CALLBACK_FLAG_HANDLES |
                                 WINHTTP_CALLBACK_FLAG_RESOLVE_NAME | WINHTTP_CALLBACK_FLAG_CONNECT_TO_SERVER |
                                 WINHTTP_CALLBACK_FLAG_SEND_REQUEST;

NvHttpFault classify(DWORD error) {
  switch (error) {
    case ERROR_WINHTTP_TIMEOUT:
      return NV_HTTP_FAULT_TIMEOUT;
    case ERROR_WINHTTP_SECURE_FAILURE:
    case ERROR_WINHTTP_CLIENT_CERT_NO_PRIVATE_KEY:
    case ERROR_WINHTTP_CLIENT_CERT_NO_ACCESS_PRIVATE_KEY:
      return NV_HTTP_FAULT_UNTRUSTED;
    case ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED:
      return NV_HTTP_FAULT_CERTIFICATE_NEEDED;
    case ERROR_WINHTTP_RESEND_REQUEST:
      return NV_HTTP_FAULT_RESEND;
    case ERROR_WINHTTP_INVALID_URL:
    case ERROR_INVALID_PARAMETER:
      return NV_HTTP_FAULT_INVALID;
    default:
      return NV_HTTP_FAULT_CONNECTION;
  }
}

DWORD auth_scheme(uint8_t kind) {
  // In the order of `HttpAuthChallengeKind`.
  constexpr std::array<DWORD, 4> kSchemes{WINHTTP_AUTH_SCHEME_BASIC, WINHTTP_AUTH_SCHEME_DIGEST,
                                          WINHTTP_AUTH_SCHEME_NEGOTIATE, WINHTTP_AUTH_SCHEME_NTLM};
  return kind < kSchemes.size() ? kSchemes[kind] : 0;
}

uint32_t elapsed_ms(std::chrono::steady_clock::duration time) {
  return static_cast<uint32_t>(std::chrono::duration_cast<std::chrono::milliseconds>(time).count());
}

bool is_loopback(std::wstring_view address) {
  if (address.starts_with(L"[")) address.remove_prefix(1);
  return address.starts_with(L"127.") || address == L"::1" || address.starts_with(L"::1]") ||
         address.starts_with(L"::1%");
}

Certificate server_certificate(HINTERNET request) {
  PCCERT_CONTEXT certificate = nullptr;
  DWORD len = sizeof(certificate);
  if (!WinHttpQueryOption(request, WINHTTP_OPTION_SERVER_CERT_CONTEXT, &certificate, &len)) return {};
  return Certificate(certificate);
}

}  // namespace

int32_t Exchange::open(const NvHttpHop& hop) {
  host_ = widen(hop.host);
  secure_ = (hop.flags & NV_HTTP_HOP_SECURE) != 0;
  loopback_only_ = (hop.flags & NV_HTTP_HOP_LOOPBACK_ONLY) != 0;
  chunked_ = (hop.flags & NV_HTTP_HOP_CHUNKED) != 0;
  may_tunnel_ = hop.route != NV_HTTP_ROUTE_DIRECT;
  content_length_ = hop.content_length;
  pins_ = view(hop.pins);

  const std::wstring name = host_.find(L':') == std::wstring::npos ? host_ : L"[" + host_ + L"]";
  connect_ = HttpHandle(WinHttpConnect(session_->handle(), name.c_str(), hop.port, 0));
  if (!connect_) return NV_MOD_INVALID_ARG;
  // The target arrives encoded, and encoding it again would change what the server sees.
  const DWORD flags =
      WINHTTP_FLAG_ESCAPE_DISABLE | WINHTTP_FLAG_ESCAPE_DISABLE_QUERY | (secure_ ? WINHTTP_FLAG_SECURE : 0);
  request_ = WinHttpOpenRequest(connect_.get(), widen(hop.method).c_str(), widen(hop.target).c_str(), nullptr,
                                WINHTTP_NO_REFERER, WINHTTP_DEFAULT_ACCEPT_TYPES, flags);
  if (request_ == nullptr) return NV_MOD_INVALID_ARG;

  DWORD_PTR context = reinterpret_cast<DWORD_PTR>(this);
  if (!WinHttpSetOption(request_, WINHTTP_OPTION_CONTEXT_VALUE, &context, sizeof(context)) ||
      WinHttpSetStatusCallback(request_, &Exchange::on_status, kNotifications, 0) ==
          WINHTTP_INVALID_STATUS_CALLBACK) {
    // Without a callback there is no `HANDLE_CLOSING` to wait for.
    WinHttpCloseHandle(std::exchange(request_, nullptr));
    return NV_MOD_INTERNAL_ERROR;
  }
  self_ = shared_from_this();
  const int32_t status = configure(hop);
  if (status != NV_MOD_OK) abort();
  return status;
}

int32_t Exchange::configure(const NvHttpHop& hop) {
  // The client follows redirects and keeps cookies itself. WinHTTP answers NTLM and Negotiate with the
  // user's Windows logon when it trusts a server, so it may authenticate only once there are credentials
  // to use instead. Even then the logon is ruled out where Windows honours that: Microsoft exempts
  // `localhost` and IP addresses.
  const bool authenticates = (hop.flags & NV_HTTP_HOP_AUTHENTICATE) != 0;
  const DWORD disabled = WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS |
                         (authenticates ? 0 : WINHTTP_DISABLE_AUTHENTICATION) |
                         ((hop.flags & NV_HTTP_HOP_CLOSE) != 0 ? WINHTTP_DISABLE_KEEP_ALIVE : 0);
  if (!set_option(request_, WINHTTP_OPTION_DISABLE_FEATURE, disabled) ||
      !set_option(request_, WINHTTP_OPTION_AUTOLOGON_POLICY, WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH)) {
    return NV_MOD_UNSUPPORTED;
  }
  if (const int32_t status = set_route(hop); status != NV_MOD_OK) return status;
  if (session_->authorities() != nullptr && secure_ &&
      // `on_sending` decides instead. Names, dates, and key usage stay with WinHTTP as well.
      !set_option(request_, WINHTTP_OPTION_SECURITY_FLAGS, SECURITY_FLAG_IGNORE_UNKNOWN_CA)) {
    return NV_MOD_UNSUPPORTED;
  }
  if (session_->certificate() != nullptr && secure_ &&
      !WinHttpSetOption(request_, WINHTTP_OPTION_CLIENT_CERT_CONTEXT,
                        const_cast<CERT_CONTEXT*>(session_->certificate()), sizeof(CERT_CONTEXT))) {
    return NV_MOD_UNSUPPORTED;
  }
  if (chunked_) {
    // Chunk framing exists only in HTTP/1.1.
    set_option(request_, WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL, 0);
  } else if (checks_certificate()) {
    // The certificate has to be seen before the request leaves, which QUIC does not offer.
    enable_protocols(request_, WINHTTP_PROTOCOL_FLAG_HTTP2);
  }
  const int connect_ms = static_cast<int>(std::min<uint32_t>(hop.connect_timeout_ms, 0x7FFFFFFF));
  if (!WinHttpSetTimeouts(request_, connect_ms, connect_ms, 0, 0)) return NV_MOD_INVALID_ARG;
  return add_headers(hop);
}

int32_t Exchange::set_route(const NvHttpHop& hop) {
  if (hop.route == NV_HTTP_ROUTE_AUTOMATIC) return NV_MOD_OK;
  std::wstring proxy = widen(hop.proxy);
  if (hop.route == NV_HTTP_ROUTE_PROXY && proxy == session_->proxy()) return NV_MOD_OK;
  WINHTTP_PROXY_INFO info{};
  info.dwAccessType = WINHTTP_ACCESS_TYPE_NO_PROXY;
  if (hop.route == NV_HTTP_ROUTE_PROXY) {
    info.dwAccessType = WINHTTP_ACCESS_TYPE_NAMED_PROXY;
    info.lpszProxy = proxy.data();
  }
  return WinHttpSetOption(request_, WINHTTP_OPTION_PROXY, &info, sizeof(info)) ? NV_MOD_OK : NV_MOD_UNSUPPORTED;
}

int32_t Exchange::add_headers(const NvHttpHop& hop) {
  std::wstring headers = widen(hop.headers);
  if (chunked_) {
    headers += L"Transfer-Encoding: chunked\r\n";
  } else if (content_length_ > MAXDWORD) {
    // `WinHttpSendRequest` takes 32 bits.
    headers += L"Content-Length: " + std::to_wstring(content_length_) + L"\r\n";
  }
  if (headers.empty()) return NV_MOD_OK;
  return WinHttpAddRequestHeaders(request_, headers.c_str(), static_cast<DWORD>(headers.size()),
                                  WINHTTP_ADDREQ_FLAG_ADD)
             ? NV_MOD_OK
             : NV_MOD_INVALID_ARG;
}

template <typename Call>
void Exchange::start(bool lends_memory, Call call) {
  HINTERNET request = nullptr;
  {
    const std::lock_guard lock(mutex_);
    count_ = 0;
    if (failed_ || request_ == nullptr) {
      failed_ = true;
      return;
    }
    pending_ = true;
    lent_ = lends_memory;
    request = request_;
  }
  if (!call(request)) {
    const DWORD error = GetLastError();
    if (error != ERROR_IO_PENDING) {
      release_memory();
      fail_with(error);
    }
  }
}

void Exchange::send() {
  {
    const std::lock_guard lock(mutex_);
    // The faults after which the client may send again are over with that.
    if (request_ != nullptr) failed_ = false;
    verified_ = false;
    connected_anew_ = false;
    resolved_.clear();
    connection_.reused = 0;
    connection_.secured = 0;
    phase_ = Clock::now();
  }
  const DWORD total = chunked_ || content_length_ > MAXDWORD ? WINHTTP_IGNORE_REQUEST_TOTAL_LENGTH
                                                             : static_cast<DWORD>(content_length_);
  start(false, [&](HINTERNET request) {
    return WinHttpSendRequest(request, WINHTTP_NO_ADDITIONAL_HEADERS, 0, WINHTTP_NO_REQUEST_DATA, 0, total,
                              reinterpret_cast<DWORD_PTR>(this));
  });
}

void Exchange::write(const uint8_t* data, DWORD len) {
  start(true, [&](HINTERNET request) { return WinHttpWriteData(request, data, len, nullptr); });
}

void Exchange::receive() {
  start(false, [](HINTERNET request) { return WinHttpReceiveResponse(request, nullptr); });
}

void Exchange::query() {
  start(false, [](HINTERNET request) { return WinHttpQueryDataAvailable(request, nullptr); });
}

void Exchange::read(uint8_t* buffer, DWORD len) {
  start(true, [&](HINTERNET request) { return WinHttpReadData(request, buffer, len, nullptr); });
}

NvHttpWait Exchange::wait(DWORD timeout_ms, uint32_t& count) {
  std::unique_lock lock(mutex_);
  if (!changed_.wait_for(lock, std::chrono::milliseconds(timeout_ms), [&] { return !pending_; })) {
    return NV_HTTP_WAIT_PENDING;
  }
  count = count_;
  return failed_ ? NV_HTTP_WAIT_FAILED : NV_HTTP_WAIT_DONE;
}

void Exchange::complete(uint32_t count) {
  {
    const std::lock_guard lock(mutex_);
    count_ = count;
    pending_ = false;
    lent_ = false;
  }
  changed_.notify_all();
}

/// The operation ended; `fail` alone does not say so, since it also reports refusals of a server.
void Exchange::release_memory() {
  const std::lock_guard lock(mutex_);
  lent_ = false;
}

void Exchange::fail(NvHttpFault fault, DWORD error) {
  {
    const std::lock_guard lock(mutex_);
    // Closing the request makes WinHTTP report a cancellation, which is not the reason.
    if (!failed_) {
      connection_.fault = static_cast<uint8_t>(fault);
      connection_.error = error;
    }
    failed_ = true;
    pending_ = false;
  }
  changed_.notify_all();
}

void Exchange::fail_with(DWORD error) { fail(classify(error), error); }

void Exchange::close_request() {
  HINTERNET request = nullptr;
  {
    const std::lock_guard lock(mutex_);
    std::swap(request, request_);
  }
  if (request != nullptr) WinHttpCloseHandle(request);
}

void Exchange::abort() {
  close_request();
  std::unique_lock lock(mutex_);
  // Either the operation still reports, or the handle is gone and nothing uses the memory any more.
  changed_.wait(lock, [&] { return !lent_; });
  failed_ = true;
  pending_ = false;
}

NvStrSlice Exchange::head() {
  HINTERNET request = nullptr;
  {
    const std::lock_guard lock(mutex_);
    request = request_;
  }
  text_.clear();
  DWORD bytes = 0;
  const auto fetch = [&](void* buffer) {
    return WinHttpQueryHeaders(request, WINHTTP_QUERY_RAW_HEADERS_CRLF, WINHTTP_HEADER_NAME_BY_INDEX, buffer,
                               &bytes, WINHTTP_NO_HEADER_INDEX);
  };
  if (request != nullptr && !fetch(nullptr) && GetLastError() == ERROR_INSUFFICIENT_BUFFER) {
    std::wstring raw(bytes / sizeof(wchar_t), L'\0');
    if (fetch(raw.data())) {
      raw.resize(bytes / sizeof(wchar_t));
      text_ = narrow(raw);
    }
  }
  return {reinterpret_cast<const uint8_t*>(text_.data()), text_.size()};
}

NvStrSlice Exchange::resolved() {
  // Callbacks may still replace `resolved_` after an abort, until the handle is closed.
  const std::lock_guard lock(mutex_);
  text_ = resolved_;
  return {reinterpret_cast<const uint8_t*>(text_.data()), text_.size()};
}

NvHttpConnection Exchange::connection() {
  const std::lock_guard lock(mutex_);
  return connection_;
}

int32_t Exchange::authenticate(bool proxy, uint8_t scheme, NvStrSlice username, NvStrSlice password) {
  HINTERNET request = nullptr;
  {
    const std::lock_guard lock(mutex_);
    request = request_;
  }
  const DWORD target = proxy ? WINHTTP_AUTH_TARGET_PROXY : WINHTTP_AUTH_TARGET_SERVER;
  const DWORD known = auth_scheme(scheme);
  if (request == nullptr || known == 0) return NV_MOD_UNSUPPORTED;
  std::wstring secret = widen(password);
  const BOOL set =
      WinHttpSetCredentials(request, target, known, widen(username).c_str(), secret.c_str(), nullptr);
  SecureZeroMemory(secret.data(), secret.size() * sizeof(wchar_t));
  return set ? NV_MOD_OK : NV_MOD_INVALID_ARG;
}

int32_t Exchange::identify(const NvHttpIdentity& source) {
  Identity identity;
  if (const int32_t status = identity.load(source); status != NV_MOD_OK) return status;
  HINTERNET request = nullptr;
  {
    const std::lock_guard lock(mutex_);
    request = request_;
  }
  const PCCERT_CONTEXT certificate = identity.certificate();
  if (request == nullptr ||
      !WinHttpSetOption(request, WINHTTP_OPTION_CLIENT_CERT_CONTEXT, const_cast<CERT_CONTEXT*>(certificate),
                        certificate != nullptr ? sizeof(CERT_CONTEXT) : 0)) {
    return NV_MOD_UNSUPPORTED;
  }
  identity_ = std::move(identity);
  return NV_MOD_OK;
}

void CALLBACK Exchange::on_status(HINTERNET handle, DWORD_PTR context, DWORD status, LPVOID info, DWORD len) {
  if (context == 0) return;
  auto* exchange = reinterpret_cast<Exchange*>(context);
  try {
    exchange->notify(handle, status, info, len);
  } catch (...) {
    // Out of memory while checking the server: nothing may be sent.
    exchange->fail(NV_HTTP_FAULT_CONNECTION, ERROR_OUTOFMEMORY);
    exchange->close_request();
  }
}

void Exchange::notify(HINTERNET handle, DWORD status, LPVOID info, DWORD len) {
  // Ends the phase that began at `phase_` and returns its length.
  const auto next_phase = [&] {
    const auto now = Clock::now();
    return elapsed_ms(now - std::exchange(phase_, now));
  };
  switch (status) {
    case WINHTTP_CALLBACK_STATUS_RESOLVING_NAME: {
      const auto* name = static_cast<const wchar_t*>(info);
      std::string resolved = name != nullptr ? narrow(name) : std::string();
      const std::lock_guard lock(mutex_);
      next_phase();
      connected_anew_ = true;
      resolved_ = std::move(resolved);
      break;
    }
    case WINHTTP_CALLBACK_STATUS_NAME_RESOLVED: {
      const std::lock_guard lock(mutex_);
      connection_.dns_ms += next_phase();
      break;
    }
    case WINHTTP_CALLBACK_STATUS_CONNECTING_TO_SERVER:
      on_connecting(static_cast<const wchar_t*>(info));
      break;
    case WINHTTP_CALLBACK_STATUS_CONNECTED_TO_SERVER: {
      const std::lock_guard lock(mutex_);
      connection_.connect_ms += next_phase();
      break;
    }
    case WINHTTP_CALLBACK_STATUS_SENDING_REQUEST:
      on_sending(handle);
      break;
    case WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE:
      complete(0);
      break;
    case WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE:
      if (on_headers(handle)) {
        complete(0);
      } else {
        fail(NV_HTTP_FAULT_UNTRUSTED, 0);
        close_request();
      }
      break;
    case WINHTTP_CALLBACK_STATUS_DATA_AVAILABLE:
      complete(*static_cast<const DWORD*>(info));
      break;
    case WINHTTP_CALLBACK_STATUS_WRITE_COMPLETE:
      complete(*static_cast<const DWORD*>(info));
      break;
    case WINHTTP_CALLBACK_STATUS_READ_COMPLETE:
      complete(len);
      break;
    case WINHTTP_CALLBACK_STATUS_REQUEST_ERROR:
      release_memory();
      fail_with(static_cast<const WINHTTP_ASYNC_RESULT*>(info)->dwError);
      break;
    case WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING:
      on_closed();
      break;
    default:
      break;
  }
}

void Exchange::on_connecting(const wchar_t* address) {
  {
    const std::lock_guard lock(mutex_);
    phase_ = Clock::now();
    connected_anew_ = true;
  }
  if (loopback_only_ && !is_loopback(address != nullptr ? address : L"")) {
    fail(NV_HTTP_FAULT_NOT_LOOPBACK, 0);
    close_request();
  }
}

/// Records where the connection leads, also when it had been open before.
void Exchange::note_peer(HINTERNET handle) {
  WINHTTP_CONNECTION_INFO info{};
  info.cbSize = sizeof(info);
  DWORD len = sizeof(info);
  if (!WinHttpQueryOption(handle, WINHTTP_OPTION_CONNECTION_INFO, &info, &len)) return;
  const std::lock_guard lock(mutex_);
  if (info.RemoteAddress.ss_family == AF_INET) {
    const auto* address = reinterpret_cast<const sockaddr_in*>(&info.RemoteAddress);
    connection_.address_len = sizeof(address->sin_addr);
    connection_.port = ntohs(address->sin_port);
    std::memcpy(connection_.address, &address->sin_addr, sizeof(address->sin_addr));
  } else if (info.RemoteAddress.ss_family == AF_INET6) {
    const auto* address = reinterpret_cast<const sockaddr_in6*>(&info.RemoteAddress);
    connection_.address_len = sizeof(address->sin6_addr);
    connection_.port = ntohs(address->sin6_port);
    std::memcpy(connection_.address, &address->sin6_addr, sizeof(address->sin6_addr));
  }
}

/// Connected and past the TLS handshake, but nothing of the request has been sent: the last moment
/// to refuse the server.
void Exchange::on_sending(HINTERNET handle) {
  note_peer(handle);
  {
    const std::lock_guard lock(mutex_);
    connection_.reused = connected_anew_ ? 0 : 1;
  }
  if (!secure_) return;
  const Certificate certificate = server_certificate(handle);
  if (!certificate) {
    // A proxy is asked for a tunnel first, without TLS; another notification follows for the origin.
    const bool tunnelling = may_tunnel_ && GetLastError() == ERROR_WINHTTP_INCORRECT_HANDLE_STATE;
    if (!tunnelling && checks_certificate()) {
      fail(NV_HTTP_FAULT_UNTRUSTED, 0);
      close_request();
    }
    return;
  }
  const Verdict verdict = checks_certificate()
                              ? verify(certificate.get(), host_, session_->authorities(), pins_)
                              : Verdict::trusted;
  if (verdict != Verdict::trusted) {
    fail(verdict == Verdict::unpinned ? NV_HTTP_FAULT_UNPINNED : NV_HTTP_FAULT_UNTRUSTED, 0);
    close_request();
    return;
  }
  const std::lock_guard lock(mutex_);
  if (connected_anew_) connection_.tls_ms += elapsed_ms(Clock::now() - phase_);
  verified_ = true;
}

/// Finds out whose response this is. `false` when it came through TLS without having been checked.
bool Exchange::on_headers(HINTERNET handle) {
  note_peer(handle);
  DWORD protocol = 0;
  DWORD size = sizeof(protocol);
  if (!WinHttpQueryOption(handle, WINHTTP_OPTION_HTTP_PROTOCOL_USED, &protocol, &size)) protocol = 0;
  // A proxy that refuses the tunnel answers in place of the origin, without TLS.
  BOOL from_proxy = FALSE;
  size = sizeof(from_proxy);
  if (!WinHttpQueryOption(handle, WINHTTP_OPTION_IS_PROXY_CONNECT_RESPONSE, &from_proxy, &size)) from_proxy = FALSE;
  const bool secured = secure_ && !from_proxy && static_cast<bool>(server_certificate(handle));
  const std::lock_guard lock(mutex_);
  connection_.secured = secured ? 1 : 0;
  connection_.protocol = (protocol & WINHTTP_PROTOCOL_FLAG_HTTP3) != 0   ? 4
                         : (protocol & WINHTTP_PROTOCOL_FLAG_HTTP2) != 0 ? 3
                                                                         : 0;
  return !checks_certificate() || verified_ || (may_tunnel_ && !secured);
}

void Exchange::on_closed() {
  std::shared_ptr<Exchange> self;
  {
    const std::lock_guard lock(mutex_);
    failed_ = true;
    pending_ = false;
    lent_ = false;
    self = std::move(self_);
  }
  // `self` may be the last owner.
  changed_.notify_all();
}

}  // namespace nv::http::windows
