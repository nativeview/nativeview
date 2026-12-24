// One request to one origin on an asynchronous WinHTTP request handle.
#pragma once

#include <chrono>
#include <condition_variable>
#include <memory>
#include <mutex>
#include <string>

#include "session.hpp"

namespace nv::http::windows {

/// WinHTTP reports through `on_status` on threads of its own until `HANDLE_CLOSING`, also after the
/// handle was closed. The exchange therefore keeps itself alive until then (`self_`).
class Exchange : public std::enable_shared_from_this<Exchange> {
 public:
  explicit Exchange(std::shared_ptr<Session> session) : session_(std::move(session)) {}

  /// Returns an `NvModStatus`.
  int32_t open(const NvHttpHop& hop);

  void send();
  void write(const uint8_t* data, DWORD len);
  void receive();
  void query();
  void read(uint8_t* buffer, DWORD len);
  NvHttpWait wait(DWORD timeout_ms, uint32_t& count);

  /// Closes the request and returns once WinHTTP has let go of borrowed memory. Must not be called
  /// from a callback.
  void abort();

  NvStrSlice head();
  NvHttpConnection connection();
  /// Name that was resolved for the connection of the last `send`, or empty.
  NvStrSlice resolved();
  int32_t authenticate(bool proxy, uint8_t scheme, NvStrSlice username, NvStrSlice password);
  int32_t identify(const NvHttpIdentity& identity);

 private:
  using Clock = std::chrono::steady_clock;

  int32_t configure(const NvHttpHop& hop);
  int32_t set_route(const NvHttpHop& hop);
  int32_t add_headers(const NvHttpHop& hop);
  bool checks_certificate() const {
    return secure_ && (session_->authorities() != nullptr || !pins_.empty());
  }

  /// `lends_memory`: the operation uses the caller's buffer until it completes.
  template <typename Call>
  void start(bool lends_memory, Call call);
  void complete(uint32_t count);
  void release_memory();
  void fail(NvHttpFault fault, DWORD error);
  void fail_with(DWORD error);
  void close_request();

  static void CALLBACK on_status(HINTERNET handle, DWORD_PTR context, DWORD status, LPVOID info, DWORD len);
  void notify(HINTERNET handle, DWORD status, LPVOID info, DWORD len);
  void on_connecting(const wchar_t* address);
  void on_sending(HINTERNET handle);
  bool on_headers(HINTERNET handle);
  void note_peer(HINTERNET handle);
  void on_closed();

  const std::shared_ptr<Session> session_;
  std::wstring host_;
  std::string pins_;
  std::string text_;
  Identity identity_;
  bool secure_ = false;
  bool loopback_only_ = false;
  bool may_tunnel_ = false;
  bool chunked_ = false;
  uint64_t content_length_ = 0;

  std::mutex mutex_;
  std::condition_variable changed_;
  // Guarded by `mutex_`, which is never held while calling WinHTTP: callbacks may run inside a call.
  HINTERNET request_ = nullptr;
  std::shared_ptr<Exchange> self_;
  bool pending_ = false;
  bool lent_ = false;
  bool failed_ = false;
  bool verified_ = false;
  // Something was resolved or connected since the last `send`.
  bool connected_anew_ = false;
  std::string resolved_;
  uint32_t count_ = 0;
  NvHttpConnection connection_{};
  Clock::time_point phase_{};

  // Closed after the request, which is long gone when the exchange is destroyed.
  HttpHandle connect_;
};

}  // namespace nv::http::windows
