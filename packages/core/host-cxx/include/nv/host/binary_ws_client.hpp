// NV host runtime: zero-dependency C++20 RFC-6455 Binary WebSocket client over POSIX sockets
// (`pipe` wake fd) and Winsock2 (`WSACreateEvent` / `WSASetEvent`).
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
#include <array>
#include <atomic>
#include <chrono>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <deque>
#include <functional>
#include <mutex>
#include <random>
#include <span>
#include <string>
#include <string_view>
#include <thread>
#include <utility>
#include <vector>

#include "ws_framing.hpp"

namespace nv::host {

namespace ws_detail {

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
  return errno == EAGAIN || errno == EWOULDBLOCK || errno == EINPROGRESS;
}
#endif

}  // namespace ws_detail

struct BinaryWsConfig {
  std::string url;
  std::function<void()> on_wake;
  std::function<std::vector<uint8_t>()> on_connect;
  size_t max_inbound = 256u;
  size_t max_outbound = 128u;
  size_t max_frame_bytes = 32u * 1024u * 1024u;
  uint32_t min_backoff_ms = 100u;
  uint32_t max_backoff_ms = 2000u;
};

class BinaryWsClient {
 public:
  explicit BinaryWsClient(BinaryWsConfig cfg) : cfg_(std::move(cfg)) {
    valid_url_ = parse_ws_url(cfg_.url, parsed_);
    if (!valid_url_) return;
#if defined(_WIN32)
    WSADATA wsa{};
    wsa_started_ = (::WSAStartup(MAKEWORD(2, 2), &wsa) == 0);
    if (!wsa_started_) return;
    wake_event_ = ::WSACreateEvent();
    if (wake_event_ == WSA_INVALID_EVENT) return;
#else
    if (::pipe(wake_fds_) != 0) {
      wake_fds_[0] = wake_fds_[1] = -1;
      return;
    }
    for (int fd : wake_fds_) {
      (void)::fcntl(fd, F_SETFD, FD_CLOEXEC);
      (void)ws_detail::set_nonblocking(fd);
    }
#endif
    worker_ = std::thread([this]() { run_loop(); });
  }

  ~BinaryWsClient() { stop(); }
  BinaryWsClient(const BinaryWsClient&) = delete;
  BinaryWsClient& operator=(const BinaryWsClient&) = delete;

  void stop() {
    if (!stop_.exchange(true, std::memory_order_acq_rel)) wake_worker();
    if (worker_.joinable()) worker_.join();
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

  bool send_binary(std::vector<uint8_t> payload) {
    if (stop_.load(std::memory_order_acquire) || !valid_url_) return false;
    {
      std::lock_guard<std::mutex> lock(out_mu_);
      if (outbound_.size() >= cfg_.max_outbound) return false;
      outbound_.push_back(std::move(payload));
    }
    wake_worker();
    return true;
  }

  [[nodiscard]] std::vector<std::vector<uint8_t>> try_drain() {
    std::vector<std::vector<uint8_t>> batch;
    std::lock_guard<std::mutex> lock(in_mu_);
    batch.reserve(inbound_.size());
    while (!inbound_.empty()) {
      batch.push_back(std::move(inbound_.front()));
      inbound_.pop_front();
    }
    return batch;
  }

  [[nodiscard]] bool valid_url() const noexcept { return valid_url_; }
  [[nodiscard]] bool is_connected() const noexcept { return connected_.load(std::memory_order_acquire); }

 private:
  void wake_worker() noexcept {
#if defined(_WIN32)
    if (wake_event_ != WSA_INVALID_EVENT) (void)::WSASetEvent(wake_event_);
#else
    if (wake_fds_[1] >= 0) {
      const uint8_t b = 1u;
      (void)::write(wake_fds_[1], &b, 1u);
    }
#endif
  }

  void drain_wake() noexcept {
#if defined(_WIN32)
    if (wake_event_ != WSA_INVALID_EVENT) (void)::WSAResetEvent(wake_event_);
#else
    if (wake_fds_[0] >= 0) {
      uint8_t buf[64];
      while (::read(wake_fds_[0], buf, sizeof(buf)) > 0) {}
    }
#endif
  }

  bool wait_socket(ws_detail::SocketHandle sock, bool want_read, bool want_write, int timeout_ms) {
    if (stop_.load(std::memory_order_acquire)) return false;
#if defined(_WIN32)
    WSAEVENT sock_ev = ::WSACreateEvent();
    if (sock_ev == WSA_INVALID_EVENT) return false;
    long mask = FD_CLOSE;
    if (want_read) mask |= FD_READ;
    if (want_write) mask |= FD_WRITE | FD_CONNECT;
    (void)::WSAEventSelect(sock, sock_ev, mask);
    WSAEVENT events[2] = {wake_event_, sock_ev};
    const DWORD wait_ms = timeout_ms < 0 ? WSA_INFINITE : static_cast<DWORD>(timeout_ms);
    const DWORD res = ::WSAWaitForMultipleEvents(2u, events, FALSE, wait_ms, FALSE);
    (void)::WSAEventSelect(sock, nullptr, 0);
    ::WSACloseEvent(sock_ev);
    if (res == WSA_WAIT_EVENT_0) drain_wake();
    return res == WSA_WAIT_EVENT_0 || res == WSA_WAIT_EVENT_0 + 1u;
#else
    struct pollfd pfds[2]{};
    pfds[0].fd = wake_fds_[0];
    pfds[0].events = POLLIN;
    pfds[1].fd = sock;
    pfds[1].events = static_cast<short>((want_read ? POLLIN : 0) | (want_write ? POLLOUT : 0));
    const int rc = ::poll(pfds, 2u, timeout_ms);
    if (rc > 0 && (pfds[0].revents & POLLIN) != 0) drain_wake();
    return rc > 0;
#endif
  }

  void sleep_interruptible(uint32_t ms) noexcept {
    if (stop_.load(std::memory_order_acquire)) return;
#if defined(_WIN32)
    if (wake_event_ != WSA_INVALID_EVENT) {
      if (::WSAWaitForMultipleEvents(1u, &wake_event_, FALSE, static_cast<DWORD>(ms), FALSE) == WSA_WAIT_EVENT_0) {
        drain_wake();
      }
    }
#else
    struct pollfd pfd{};
    pfd.fd = wake_fds_[0];
    pfd.events = POLLIN;
    if (::poll(&pfd, 1u, static_cast<int>(ms)) > 0) drain_wake();
#endif
  }

  ws_detail::SocketHandle connect_socket() {
    struct addrinfo hints{};
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    const std::string port_s = std::to_string(parsed_.port);
    struct addrinfo* res = nullptr;
    if (::getaddrinfo(parsed_.host.c_str(), port_s.c_str(), &hints, &res) != 0 || res == nullptr) {
      return ws_detail::kInvalidSocket;
    }
    ws_detail::SocketHandle sock = ws_detail::kInvalidSocket;
    for (struct addrinfo* ai = res; ai != nullptr && !stop_.load(std::memory_order_acquire); ai = ai->ai_next) {
      const ws_detail::SocketHandle c = ::socket(ai->ai_family, ai->ai_socktype, ai->ai_protocol);
      if (c == ws_detail::kInvalidSocket) continue;
      if (!ws_detail::set_nonblocking(c)) {
        ws_detail::close_socket(c);
        continue;
      }
      const int one = 1;
      (void)::setsockopt(c, IPPROTO_TCP, TCP_NODELAY, reinterpret_cast<const char*>(&one), sizeof(one));
#if defined(SO_NOSIGPIPE)
      (void)::setsockopt(c, SOL_SOCKET, SO_NOSIGPIPE, reinterpret_cast<const char*>(&one), sizeof(one));
#endif
      bool ok = (::connect(c, ai->ai_addr, static_cast<socklen_t>(ai->ai_addrlen)) == 0);
      if (!ok && ws_detail::is_would_block()) {
        const auto deadline = std::chrono::steady_clock::now() + std::chrono::milliseconds(3000);
        while (!stop_.load(std::memory_order_acquire)) {
          const auto rem = std::chrono::duration_cast<std::chrono::milliseconds>(
                               deadline - std::chrono::steady_clock::now())
                               .count();
          if (rem <= 0) break;
          if (!wait_socket(c, false, true, static_cast<int>(rem))) continue;
          if (stop_.load(std::memory_order_acquire)) break;
          int err = 0;
          socklen_t err_len = static_cast<socklen_t>(sizeof(err));
          if (::getsockopt(c, SOL_SOCKET, SO_ERROR, reinterpret_cast<char*>(&err), &err_len) == 0 && err == 0) {
            ok = true;
            break;
          }
          if (err != 0) break;
        }
      }
      if (ok) {
        sock = c;
        break;
      }
      ws_detail::close_socket(c);
    }
    ::freeaddrinfo(res);
    return sock;
  }

  static ptrdiff_t send_raw(ws_detail::SocketHandle sock, const uint8_t* data, size_t len) noexcept {
#if defined(_WIN32)
    return static_cast<ptrdiff_t>(
        ::send(sock, reinterpret_cast<const char*>(data), static_cast<int>(std::min<size_t>(len, 65536u)), 0));
#elif defined(MSG_NOSIGNAL)
    return ::send(sock, data, len, MSG_NOSIGNAL);
#else
    return ::send(sock, data, len, 0);
#endif
  }

  static ptrdiff_t recv_raw(ws_detail::SocketHandle sock, uint8_t* data, size_t len) noexcept {
#if defined(_WIN32)
    return static_cast<ptrdiff_t>(
        ::recv(sock, reinterpret_cast<char*>(data), static_cast<int>(std::min<size_t>(len, 65536u)), 0));
#else
    return ::recv(sock, data, len, 0);
#endif
  }

  bool send_all_bounded(ws_detail::SocketHandle sock, std::span<const uint8_t> data, int timeout_ms) {
    size_t sent = 0u;
    const auto deadline = std::chrono::steady_clock::now() + std::chrono::milliseconds(timeout_ms);
    while (sent < data.size() && !stop_.load(std::memory_order_acquire)) {
      const ptrdiff_t n = send_raw(sock, data.data() + sent, data.size() - sent);
      if (n > 0) {
        sent += static_cast<size_t>(n);
        continue;
      }
      if (n < 0 && ws_detail::is_would_block()) {
        const auto rem = std::chrono::duration_cast<std::chrono::milliseconds>(
                             deadline - std::chrono::steady_clock::now())
                             .count();
        if (rem <= 0) return false;
        (void)wait_socket(sock, false, true, static_cast<int>(rem));
        continue;
      }
      return false;
    }
    return sent == data.size();
  }

  static std::array<uint8_t, 4> next_mask(std::mt19937_64& rng) noexcept {
    const uint64_t r = rng();
    return {static_cast<uint8_t>(r & 0xFFu), static_cast<uint8_t>((r >> 8u) & 0xFFu),
            static_cast<uint8_t>((r >> 16u) & 0xFFu), static_cast<uint8_t>((r >> 24u) & 0xFFu)};
  }

  bool perform_handshake(ws_detail::SocketHandle sock, std::mt19937_64& rng, std::vector<uint8_t>& rx_buf) {
    std::array<uint8_t, 16> nonce{};
    const uint64_t r0 = rng(), r1 = rng();
    std::memcpy(nonce.data(), &r0, 8u);
    std::memcpy(nonce.data() + 8u, &r1, 8u);
    const std::string key = ws_detail::base64_encode(nonce);
    const std::string expected_accept = ws_detail::compute_ws_accept(key);
    std::string host_hdr = parsed_.is_ipv6 ? ("[" + parsed_.host + "]") : parsed_.host;
    if (parsed_.port != 80u) host_hdr += ":" + std::to_string(parsed_.port);
    const std::string req = "GET " + parsed_.target + " HTTP/1.1\r\nHost: " + host_hdr +
                            "\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: " + key +
                            "\r\nSec-WebSocket-Version: 13\r\n\r\n";
    if (!send_all_bounded(sock,
                          std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(req.data()), req.size()),
                          3000)) {
      return false;
    }

    rx_buf.clear();
    const auto deadline = std::chrono::steady_clock::now() + std::chrono::milliseconds(3000);
    size_t hdr_end = std::string_view::npos;
    uint8_t tmp[2048];
    while (!stop_.load(std::memory_order_acquire)) {
      const std::string_view cur(reinterpret_cast<const char*>(rx_buf.data()), rx_buf.size());
      hdr_end = cur.find("\r\n\r\n");
      if (hdr_end != std::string_view::npos) break;
      if (rx_buf.size() >= 16384u) return false;
      const ptrdiff_t n = recv_raw(sock, tmp, sizeof(tmp));
      if (n > 0) {
        rx_buf.insert(rx_buf.end(), tmp, tmp + n);
        continue;
      }
      if (n == 0 || !ws_detail::is_would_block()) return false;
      const auto rem = std::chrono::duration_cast<std::chrono::milliseconds>(
                           deadline - std::chrono::steady_clock::now())
                           .count();
      if (rem <= 0) return false;
      (void)wait_socket(sock, true, false, static_cast<int>(rem));
    }
    if (hdr_end == std::string_view::npos) return false;
    const std::string_view hdr_view(reinterpret_cast<const char*>(rx_buf.data()), hdr_end + 2u);
    if (!ws_detail::validate_handshake_response(hdr_view, expected_accept)) return false;
    rx_buf.erase(rx_buf.begin(), rx_buf.begin() + static_cast<ptrdiff_t>(hdr_end + 4u));
    return true;
  }

  void deliver_inbound(std::vector<uint8_t> payload) {
    {
      std::lock_guard<std::mutex> lock(in_mu_);
      while (inbound_.size() >= cfg_.max_inbound) inbound_.pop_front();
      inbound_.push_back(std::move(payload));
    }
    if (cfg_.on_wake) cfg_.on_wake();
  }

  bool process_rx(std::vector<uint8_t>& rx_buf, std::vector<uint8_t>& tx_buf, std::mt19937_64& rng,
                  bool& in_frag, uint8_t& frag_opcode, std::vector<uint8_t>& frag_buf) {
    size_t pos = 0u;
    bool keep_open = true;
    while (rx_buf.size() - pos >= 2u) {
      const uint8_t b0 = rx_buf[pos], b1 = rx_buf[pos + 1u];
      const bool fin = (b0 & 0x80u) != 0u;
      const uint8_t opcode = b0 & 0x0Fu;
      uint64_t payload_len = b1 & 0x7Fu;
      size_t hdr_len = 2u;
      if ((b0 & 0x70u) != 0u || (b1 & 0x80u) != 0u) {
        keep_open = false;
        break;
      }
      if (payload_len == 126u) {
        if (rx_buf.size() - pos < 4u) break;
        payload_len = (static_cast<uint64_t>(rx_buf[pos + 2u]) << 8u) | rx_buf[pos + 3u];
        hdr_len = 4u;
      } else if (payload_len == 127u) {
        if (rx_buf.size() - pos < 10u) break;
        payload_len = 0u;
        for (size_t i = 0u; i < 8u; ++i) payload_len = (payload_len << 8u) | rx_buf[pos + 2u + i];
        if ((payload_len & (uint64_t{1} << 63u)) != 0u) {
          keep_open = false;
          break;
        }
        hdr_len = 10u;
      }
      if (payload_len > cfg_.max_frame_bytes) {
        keep_open = false;
        break;
      }
      const size_t total = hdr_len + static_cast<size_t>(payload_len);
      if (rx_buf.size() - pos < total) break;
      const std::span<const uint8_t> pl(rx_buf.data() + pos + hdr_len, static_cast<size_t>(payload_len));
      pos += total;

      if ((opcode & 0x08u) != 0u) {
        if (!fin || pl.size() > 125u) {
          keep_open = false;
          break;
        }
        if (opcode == 0x9u) {
          ws_detail::append_masked_frame(tx_buf, 0xAu, pl, next_mask(rng));
        } else if (opcode == 0x8u) {
          ws_detail::append_masked_frame(tx_buf, 0x8u, pl.size() >= 2u ? pl.subspan(0u, 2u) : pl, next_mask(rng));
          keep_open = false;
          break;
        } else if (opcode != 0xAu) {
          keep_open = false;
          break;
        }
      } else if (opcode == 0x1u || opcode == 0x2u) {
        if (in_frag) {
          keep_open = false;
          break;
        }
        if (fin) {
          if (opcode == 0x2u) deliver_inbound(std::vector<uint8_t>(pl.begin(), pl.end()));
        } else {
          in_frag = true;
          frag_opcode = opcode;
          frag_buf.assign(pl.begin(), pl.end());
        }
      } else if (opcode == 0x0u) {
        if (!in_frag || frag_buf.size() + pl.size() > cfg_.max_frame_bytes) {
          keep_open = false;
          break;
        }
        frag_buf.insert(frag_buf.end(), pl.begin(), pl.end());
        if (fin) {
          in_frag = false;
          if (frag_opcode == 0x2u) deliver_inbound(std::move(frag_buf));
          frag_buf.clear();
        }
      } else {
        keep_open = false;
        break;
      }
    }
    if (pos > 0u) rx_buf.erase(rx_buf.begin(), rx_buf.begin() + static_cast<ptrdiff_t>(pos));
    return keep_open;
  }

  void run_session(ws_detail::SocketHandle sock, std::mt19937_64& rng, std::vector<uint8_t>& rx_buf) {
    std::vector<uint8_t> tx_buf;
    size_t tx_off = 0u;
    if (cfg_.on_connect) {
      const std::vector<uint8_t> hello = cfg_.on_connect();
      if (!hello.empty()) ws_detail::append_masked_frame(tx_buf, 0x2u, hello, next_mask(rng));
    }
    bool in_frag = false;
    uint8_t frag_opcode = 0u;
    std::vector<uint8_t> frag_buf;
    uint8_t tmp[4096];

    connected_.store(true, std::memory_order_release);
    while (!stop_.load(std::memory_order_acquire)) {
      {
        std::lock_guard<std::mutex> lock(out_mu_);
        while (!outbound_.empty()) {
          ws_detail::append_masked_frame(tx_buf, 0x2u, outbound_.front(), next_mask(rng));
          outbound_.pop_front();
        }
      }
      if (!process_rx(rx_buf, tx_buf, rng, in_frag, frag_opcode, frag_buf)) {
        if (tx_off < tx_buf.size()) (void)send_raw(sock, tx_buf.data() + tx_off, tx_buf.size() - tx_off);
        break;
      }
      while (tx_off < tx_buf.size()) {
        const ptrdiff_t n = send_raw(sock, tx_buf.data() + tx_off, tx_buf.size() - tx_off);
        if (n > 0) {
          tx_off += static_cast<size_t>(n);
          continue;
        }
        if (n < 0 && ws_detail::is_would_block()) break;
        connected_.store(false, std::memory_order_release);
        return;
      }
      if (tx_off > 0u && tx_off == tx_buf.size()) {
        tx_buf.clear();
        tx_off = 0u;
      }

      bool read_closed = false;
      for (;;) {
        const ptrdiff_t n = recv_raw(sock, tmp, sizeof(tmp));
        if (n > 0) {
          rx_buf.insert(rx_buf.end(), tmp, tmp + n);
          continue;
        }
        if (n == 0 || !ws_detail::is_would_block()) read_closed = true;
        break;
      }
      if (!process_rx(rx_buf, tx_buf, rng, in_frag, frag_opcode, frag_buf)) {
        if (tx_off < tx_buf.size()) (void)send_raw(sock, tx_buf.data() + tx_off, tx_buf.size() - tx_off);
        break;
      }
      if (read_closed) break;

      const bool has_out = (tx_off < tx_buf.size()) || [&]() {
        std::lock_guard<std::mutex> lock(out_mu_);
        return !outbound_.empty();
      }();
      if (has_out && tx_off == tx_buf.size()) continue;
      (void)wait_socket(sock, true, tx_off < tx_buf.size(), -1);
    }
    if (stop_.load(std::memory_order_acquire)) {
      std::vector<uint8_t> close_frame;
      const uint8_t code[2] = {0x03u, 0xE8u};
      ws_detail::append_masked_frame(close_frame, 0x8u, code, next_mask(rng));
      (void)send_raw(sock, close_frame.data(), close_frame.size());
    }
    connected_.store(false, std::memory_order_release);
  }

  void run_loop() {
    std::random_device rd;
    std::mt19937_64 rng((static_cast<uint64_t>(rd()) << 32u) ^ static_cast<uint64_t>(rd()));
    uint32_t backoff = std::max<uint32_t>(10u, cfg_.min_backoff_ms);
    const uint32_t max_backoff = std::max<uint32_t>(backoff, cfg_.max_backoff_ms);
    std::vector<uint8_t> rx_buf;

    while (!stop_.load(std::memory_order_acquire)) {
      const ws_detail::SocketHandle sock = connect_socket();
      if (sock != ws_detail::kInvalidSocket) {
        if (perform_handshake(sock, rng, rx_buf)) {
          backoff = std::max<uint32_t>(10u, cfg_.min_backoff_ms);
          run_session(sock, rng, rx_buf);
        }
        ws_detail::close_socket(sock);
      }
      if (stop_.load(std::memory_order_acquire)) break;
      sleep_interruptible(backoff);
      backoff = std::min<uint32_t>(max_backoff, backoff * 2u);
    }
  }

  BinaryWsConfig cfg_;
  ParsedWsUrl parsed_;
  bool valid_url_ = false;
  std::atomic<bool> stop_{false};
  std::atomic<bool> connected_{false};
#if defined(_WIN32)
  bool wsa_started_ = false;
  WSAEVENT wake_event_ = WSA_INVALID_EVENT;
#else
  int wake_fds_[2] = {-1, -1};
#endif
  std::mutex in_mu_;
  std::deque<std::vector<uint8_t>> inbound_;
  std::mutex out_mu_;
  std::deque<std::vector<uint8_t>> outbound_;
  std::thread worker_;
};

}  // namespace nv::host
