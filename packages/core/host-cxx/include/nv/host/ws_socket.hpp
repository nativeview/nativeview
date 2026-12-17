// Platform socket, persistent Winsock2 WSAEVENT, and wake-handle primitives for `BinaryWsClient`.
#pragma once

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <winsock2.h>
#include <ws2tcpip.h>
#else
#include <arpa/inet.h>
#include <cerrno>
#include <fcntl.h>
#include <netdb.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <poll.h>
#include <sys/socket.h>
#include <sys/types.h>
#include <unistd.h>
#endif

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cstddef>
#include <cstdint>
#include <mutex>

namespace nv::host::ws_detail {

#if defined(_WIN32)
using SocketHandle = SOCKET;
inline constexpr SocketHandle kInvalidSocket = INVALID_SOCKET;
inline void close_socket(SocketHandle s) noexcept {
  if (s != kInvalidSocket) ::closesocket(s);
}
inline bool set_nonblocking(SocketHandle s) noexcept {
  u_long mode = 1u;
  return ::ioctlsocket(s, FIONBIO, &mode) == 0;
}
inline bool is_would_block() noexcept {
  const int e = ::WSAGetLastError();
  return e == WSAEWOULDBLOCK || e == WSAEINPROGRESS;
}
#else
using SocketHandle = int;
inline constexpr SocketHandle kInvalidSocket = -1;
inline void close_socket(SocketHandle s) noexcept {
  if (s >= 0) ::close(s);
}
inline bool set_nonblocking(SocketHandle s) noexcept {
  const int flags = ::fcntl(s, F_GETFL, 0);
  return flags >= 0 && ::fcntl(s, F_SETFL, flags | O_NONBLOCK) == 0;
}
inline bool is_would_block() noexcept {
  return errno == EAGAIN || errno == EWOULDBLOCK || errno == EINPROGRESS || errno == EINTR;
}
#endif

struct ActiveSocket {
  SocketHandle fd = kInvalidSocket;
#if defined(_WIN32)
  WSAEVENT ev = WSA_INVALID_EVENT;
#endif
  [[nodiscard]] bool valid() const noexcept { return fd != kInvalidSocket; }
};

inline void close_active_socket(ActiveSocket& s) noexcept {
#if defined(_WIN32)
  if (s.fd != kInvalidSocket && s.ev != WSA_INVALID_EVENT) (void)::WSAEventSelect(s.fd, nullptr, 0);
  if (s.ev != WSA_INVALID_EVENT) {
    ::WSACloseEvent(s.ev);
    s.ev = WSA_INVALID_EVENT;
  }
#endif
  close_socket(s.fd);
  s.fd = kInvalidSocket;
}

inline bool bind_socket_events(ActiveSocket& s) noexcept {
#if defined(_WIN32)
  s.ev = ::WSACreateEvent();
  if (s.ev == WSA_INVALID_EVENT) return false;
  return ::WSAEventSelect(s.fd, s.ev, FD_CONNECT | FD_READ | FD_WRITE | FD_CLOSE) == 0;
#else
  (void)s;
  return true;
#endif
}

inline ptrdiff_t send_raw(SocketHandle sock, const uint8_t* data, size_t len) noexcept {
#if defined(_WIN32)
  return static_cast<ptrdiff_t>(
      ::send(sock, reinterpret_cast<const char*>(data), static_cast<int>(std::min<size_t>(len, 65536u)), 0));
#else
  for (;;) {
#if defined(MSG_NOSIGNAL)
    const ssize_t n = ::send(sock, data, len, MSG_NOSIGNAL);
#else
    const ssize_t n = ::send(sock, data, len, 0);
#endif
    if (n < 0 && errno == EINTR) continue;
    return static_cast<ptrdiff_t>(n);
  }
#endif
}

/// Keeps writes to a peer-closed `sock` from raising `SIGPIPE` (which kills the process by
/// default): Apple has no `MSG_NOSIGNAL`, so it needs the per-socket `SO_NOSIGPIPE`; elsewhere
/// `send_raw` passes `MSG_NOSIGNAL`, and Windows has no `SIGPIPE`. Call on every connected or
/// accepted socket.
inline void suppress_sigpipe(SocketHandle sock) noexcept {
#if defined(SO_NOSIGPIPE)
  const int one = 1;
  (void)::setsockopt(sock, SOL_SOCKET, SO_NOSIGPIPE, reinterpret_cast<const char*>(&one), sizeof(one));
#else
  (void)sock;
#endif
}

/// Sends all of `data` on a blocking socket; false once the peer is gone (never `SIGPIPE`s
/// after `suppress_sigpipe`).
inline bool send_all(SocketHandle sock, const uint8_t* data, size_t len) noexcept {
  size_t off = 0u;
  while (off < len) {
    const ptrdiff_t n = send_raw(sock, data + off, len - off);
    if (n <= 0) return false;
    off += static_cast<size_t>(n);
  }
  return true;
}

inline ptrdiff_t recv_raw(SocketHandle sock, uint8_t* data, size_t len) noexcept {
#if defined(_WIN32)
  return static_cast<ptrdiff_t>(
      ::recv(sock, reinterpret_cast<char*>(data), static_cast<int>(std::min<size_t>(len, 65536u)), 0));
#else
  for (;;) {
    const ssize_t n = ::recv(sock, data, len, 0);
    if (n < 0 && errno == EINTR) continue;
    return static_cast<ptrdiff_t>(n);
  }
#endif
}

enum class WaitResult {
  SocketReady,
  WakeOnly,
  Timeout,
  Error,
};

class WakeChannel {
 public:
  bool init() noexcept {
#if defined(_WIN32)
    WSADATA wsa{};
    wsa_started_ = (::WSAStartup(MAKEWORD(2, 2), &wsa) == 0);
    if (!wsa_started_) return false;
    wake_event_ = ::WSACreateEvent();
    return wake_event_ != WSA_INVALID_EVENT;
#else
    if (::pipe(wake_fds_) != 0) {
      wake_fds_[0] = wake_fds_[1] = -1;
      return false;
    }
    for (int fd : wake_fds_) {
      (void)::fcntl(fd, F_SETFD, FD_CLOEXEC);
      (void)set_nonblocking(fd);
    }
    return true;
#endif
  }

  void close() noexcept {
    std::lock_guard<std::mutex> lock(mu_);
#if defined(_WIN32)
    if (wake_event_ != WSA_INVALID_EVENT) {
      ::WSACloseEvent(wake_event_);
      wake_event_ = WSA_INVALID_EVENT;
    }
    if (wsa_started_) {
      ::WSACleanup();
      wsa_started_ = false;
    }
#else
    for (int& fd : wake_fds_) {
      if (fd >= 0) {
        ::close(fd);
        fd = -1;
      }
    }
#endif
  }

  void wake() noexcept {
    std::lock_guard<std::mutex> lock(mu_);
#if defined(_WIN32)
    if (wake_event_ != WSA_INVALID_EVENT) (void)::WSASetEvent(wake_event_);
#else
    if (wake_fds_[1] >= 0) {
      const uint8_t b = 1u;
      for (;;) {
        const ssize_t n = ::write(wake_fds_[1], &b, 1u);
        if (n >= 0 || errno != EINTR) break;
      }
    }
#endif
  }

  void drain() noexcept {
#if defined(_WIN32)
    if (wake_event_ != WSA_INVALID_EVENT) (void)::WSAResetEvent(wake_event_);
#else
    if (wake_fds_[0] >= 0) {
      uint8_t buf[64];
      for (;;) {
        const ssize_t n = ::read(wake_fds_[0], buf, sizeof(buf));
        if (n > 0) continue;
        if (n < 0 && errno == EINTR) continue;
        break;
      }
    }
#endif
  }

  WaitResult wait_socket(ActiveSocket& sock, bool want_read, bool want_write, int timeout_ms,
                         const std::atomic<bool>& stop, bool for_connect = false) noexcept {
    if (stop.load(std::memory_order_acquire)) return WaitResult::WakeOnly;
    const auto deadline = (timeout_ms > 0)
                              ? (std::chrono::steady_clock::now() + std::chrono::milliseconds(timeout_ms))
                              : std::chrono::steady_clock::time_point{};
#if defined(_WIN32)
    if (wake_event_ == WSA_INVALID_EVENT || sock.ev == WSA_INVALID_EVENT) return WaitResult::Error;
    DWORD wait_ms = timeout_ms < 0 ? WSA_INFINITE : static_cast<DWORD>(timeout_ms);
    WSAEVENT events[2] = {wake_event_, sock.ev};
    for (;;) {
      const DWORD res = ::WSAWaitForMultipleEvents(2u, events, FALSE, wait_ms, FALSE);
      if (res == WSA_WAIT_FAILED) return WaitResult::Error;
      if (res == WSA_WAIT_TIMEOUT) return WaitResult::Timeout;
      const bool woke = (res == WSA_WAIT_EVENT_0);
      if (woke) drain();
      if (res != WSA_WAIT_EVENT_0 && res != WSA_WAIT_EVENT_0 + 1u) return WaitResult::Error;
      WSANETWORKEVENTS ne{};
      if (::WSAEnumNetworkEvents(sock.fd, sock.ev, &ne) != 0) return WaitResult::Error;
      if (for_connect) {
        if ((ne.lNetworkEvents & FD_CONNECT) != 0) {
          return ne.iErrorCode[FD_CONNECT_BIT] == 0 ? WaitResult::SocketReady : WaitResult::Error;
        }
        if ((ne.lNetworkEvents & FD_CLOSE) != 0) return WaitResult::Error;
        if (woke) return WaitResult::WakeOnly;
      } else {
        if (((ne.lNetworkEvents & FD_READ) != 0 && ne.iErrorCode[FD_READ_BIT] != 0) ||
            ((ne.lNetworkEvents & FD_WRITE) != 0 && ne.iErrorCode[FD_WRITE_BIT] != 0)) {
          return WaitResult::Error;
        }
        if (((ne.lNetworkEvents & FD_CLOSE) != 0) ||
            (want_read && (ne.lNetworkEvents & FD_READ) != 0) ||
            (want_write && (ne.lNetworkEvents & FD_WRITE) != 0)) {
          return WaitResult::SocketReady;
        }
        if (woke) return WaitResult::WakeOnly;
      }
      if (stop.load(std::memory_order_acquire)) return WaitResult::WakeOnly;
      if (timeout_ms == 0) return WaitResult::Timeout;
      if (timeout_ms > 0) {
        const auto rem = std::chrono::duration_cast<std::chrono::milliseconds>(
                             deadline - std::chrono::steady_clock::now())
                             .count();
        if (rem <= 0) return WaitResult::Timeout;
        wait_ms = static_cast<DWORD>(rem);
      }
    }
#else
    (void)for_connect;
    int wait_ms = timeout_ms;
    for (;;) {
      struct pollfd pfds[2]{};
      pfds[0].fd = wake_fds_[0];
      pfds[0].events = POLLIN;
      pfds[1].fd = sock.fd;
      pfds[1].events = static_cast<short>((want_read ? POLLIN : 0) | (want_write ? POLLOUT : 0));
      const int rc = ::poll(pfds, 2u, wait_ms);
      if (rc < 0) {
        if (errno != EINTR) return WaitResult::Error;
        if (stop.load(std::memory_order_acquire)) return WaitResult::WakeOnly;
        if (timeout_ms == 0) return WaitResult::Timeout;
        if (timeout_ms > 0) {
          const auto rem = std::chrono::duration_cast<std::chrono::milliseconds>(
                               deadline - std::chrono::steady_clock::now())
                               .count();
          if (rem <= 0) return WaitResult::Timeout;
          wait_ms = static_cast<int>(rem);
        }
        continue;
      }
      if (rc == 0) return WaitResult::Timeout;
      const bool wake_ready = (pfds[0].revents & POLLIN) != 0;
      if (wake_ready) drain();
      if ((pfds[0].revents & POLLNVAL) != 0 || (pfds[1].revents & POLLNVAL) != 0) return WaitResult::Error;
      if (pfds[1].revents != 0) return WaitResult::SocketReady;
      if (wake_ready) return WaitResult::WakeOnly;
      return WaitResult::Error;
    }
#endif
  }

  void sleep_interruptible(uint32_t ms, const std::atomic<bool>& stop) noexcept {
    if (stop.load(std::memory_order_acquire)) return;
    const auto deadline = std::chrono::steady_clock::now() + std::chrono::milliseconds(ms);
    while (!stop.load(std::memory_order_acquire)) {
      const auto rem = std::chrono::duration_cast<std::chrono::milliseconds>(
                           deadline - std::chrono::steady_clock::now())
                           .count();
      if (rem <= 0) break;
#if defined(_WIN32)
      if (wake_event_ == WSA_INVALID_EVENT) break;
      const DWORD res =
          ::WSAWaitForMultipleEvents(1u, &wake_event_, FALSE, static_cast<DWORD>(rem), FALSE);
      if (res == WSA_WAIT_EVENT_0) {
        drain();
        continue;
      }
      break;
#else
      struct pollfd pfd{};
      pfd.fd = wake_fds_[0];
      pfd.events = POLLIN;
      const int rc = ::poll(&pfd, 1u, static_cast<int>(rem));
      if (rc > 0) {
        drain();
        continue;
      }
      if (rc == 0 || errno != EINTR) break;
#endif
    }
  }

 private:
  std::mutex mu_;
#if defined(_WIN32)
  bool wsa_started_ = false;
  WSAEVENT wake_event_ = WSA_INVALID_EVENT;
#else
  int wake_fds_[2] = {-1, -1};
#endif
};

}  // namespace nv::host::ws_detail
