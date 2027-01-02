#pragma once

#include <nv/host/hot_reload_session.hpp>

#include <atomic>
#include <cerrno>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <fstream>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <thread>
#include <utility>
#include <vector>

namespace nv::host::testing {

/// Verifies the 8-byte PNG signature and reads big-endian IHDR width/height from `path`.
[[nodiscard]] inline bool read_png_ihdr(std::string_view path, uint32_t& out_w, uint32_t& out_h) {
  std::ifstream in(std::string(path), std::ios::binary);
  if (!in.is_open()) return false;
  uint8_t hdr[24]{};
  in.read(reinterpret_cast<char*>(hdr), sizeof(hdr));
  if (in.gcount() != static_cast<std::streamsize>(sizeof(hdr))) return false;
  static constexpr uint8_t kPngSig[8] = {0x89u, 'P', 'N', 'G', 0x0Du, 0x0Au, 0x1Au, 0x0Au};
  if (std::memcmp(hdr, kPngSig, 8u) != 0) return false;
  if (std::memcmp(hdr + 12, "IHDR", 4u) != 0) return false;
  out_w = (static_cast<uint32_t>(hdr[16]) << 24u) | (static_cast<uint32_t>(hdr[17]) << 16u) |
          (static_cast<uint32_t>(hdr[18]) << 8u) | static_cast<uint32_t>(hdr[19]);
  out_h = (static_cast<uint32_t>(hdr[20]) << 24u) | (static_cast<uint32_t>(hdr[21]) << 16u) |
          (static_cast<uint32_t>(hdr[22]) << 8u) | static_cast<uint32_t>(hdr[23]);
  return out_w > 0u && out_h > 0u;
}

/// How long one side may take for an answer. Long, because a busy machine is no failure, and shorter than the limit of `ctest`
/// for the whole test, so that an answer that never comes fails here, where its name is known.
inline constexpr int kAnswerLimitSeconds = 120;

/// Asks `done` every 5 ms until it says yes. Returns `false` when it has not after [`kAnswerLimitSeconds`].
template <typename Done>
[[nodiscard]] bool wait_until(Done done) {
  const auto limit = std::chrono::steady_clock::now() + std::chrono::seconds(kAnswerLimitSeconds);
  while (!done()) {
    if (std::chrono::steady_clock::now() > limit) return false;
    std::this_thread::sleep_for(std::chrono::milliseconds(5));
  }
  return true;
}

/// Minimal loopback RFC-6455 WebSocket server for testing `nv::host::HotReloadClient`.
class LoopbackWsServer {
 public:
  struct ClientFrame {
    uint8_t opcode = 0u;
    std::vector<uint8_t> payload;
  };

  explicit LoopbackWsServer(uint16_t port = 0u) {
#if defined(_WIN32)
    WSADATA wsa{};
    wsa_ = (::WSAStartup(MAKEWORD(2, 2), &wsa) == 0);
#endif
    listen_fd_ = ::socket(AF_INET, SOCK_STREAM, 0);
    if (listen_fd_ == ws_detail::kInvalidSocket) return;
    const int one = 1;
    (void)::setsockopt(listen_fd_, SOL_SOCKET, SO_REUSEADDR, reinterpret_cast<const char*>(&one), sizeof(one));
    sockaddr_in addr{};
    addr.sin_family = AF_INET;
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    addr.sin_port = htons(port);
    if (::bind(listen_fd_, reinterpret_cast<const sockaddr*>(&addr), sizeof(addr)) != 0 ||
        ::listen(listen_fd_, 4) != 0) {
      ws_detail::close_socket(listen_fd_);
      listen_fd_ = ws_detail::kInvalidSocket;
      return;
    }
    socklen_t len = static_cast<socklen_t>(sizeof(addr));
    if (::getsockname(listen_fd_, reinterpret_cast<sockaddr*>(&addr), &len) == 0) {
      port_ = ntohs(addr.sin_port);
    }
  }

  ~LoopbackWsServer() {
    close_peer();
    ws_detail::close_socket(listen_fd_);
#if defined(_WIN32)
    if (wsa_) ::WSACleanup();
#endif
  }

  [[nodiscard]] bool valid() const noexcept { return listen_fd_ != ws_detail::kInvalidSocket && port_ != 0u; }
  [[nodiscard]] uint16_t port() const noexcept { return port_; }
  [[nodiscard]] std::string url() const { return "ws://127.0.0.1:" + std::to_string(port_) + "/ws"; }

  bool accept_and_handshake() {
    close_peer();
    waiting_for("connection", ++connections_);
    int found = 0;
    do {
      fd_set ready;
      FD_ZERO(&ready);
      FD_SET(listen_fd_, &ready);
      timeval limit{kAnswerLimitSeconds, 0};
      found = ::select(static_cast<int>(listen_fd_) + 1, &ready, nullptr, nullptr, &limit);
    } while (found < 0 && interrupted());
    if (found == 0) return gave_up();
    if (found < 0) return false;
    peer_fd_ = ::accept(listen_fd_, nullptr, nullptr);
    if (peer_fd_ == ws_detail::kInvalidSocket) return false;
    // A client that is gone ends the script, not the process.
    ws_detail::suppress_sigpipe(peer_fd_);
#if defined(_WIN32)
    const DWORD recv_limit = kAnswerLimitSeconds * 1000;
#else
    const timeval recv_limit{kAnswerLimitSeconds, 0};
#endif
    (void)::setsockopt(peer_fd_, SOL_SOCKET, SO_RCVTIMEO, reinterpret_cast<const char*>(&recv_limit), sizeof(recv_limit));
    std::string req;
    char buf[1024];
    while (req.find("\r\n\r\n") == std::string::npos) {
      const auto n = ::recv(peer_fd_, buf, sizeof(buf), 0);
      if (n <= 0) return false;
      req.append(buf, static_cast<size_t>(n));
    }
    const size_t kpos = req.find("Sec-WebSocket-Key:");
    if (kpos == std::string::npos) return false;
    const size_t keol = req.find("\r\n", kpos);
    const std::string_view key = ascii_trim_spaces(std::string_view(req).substr(kpos + 18u, keol - kpos - 18u));
    const std::string resp =
        "HTTP/1.1 101 Switching Protocols\r\n"
        "Upgrade: websocket\r\n"
        "Connection: Upgrade\r\n"
        "Sec-WebSocket-Accept: " +
        ws_detail::compute_ws_accept(key) + "\r\n\r\n";
    return send_all(reinterpret_cast<const uint8_t*>(resp.data()), resp.size());
  }

  bool send_frame(bool fin, uint8_t opcode, std::span<const uint8_t> payload) {
    std::vector<uint8_t> frame;
    frame.push_back(static_cast<uint8_t>((fin ? 0x80u : 0x00u) | (opcode & 0x0Fu)));
    if (payload.size() <= 125u) {
      frame.push_back(static_cast<uint8_t>(payload.size()));
    } else if (payload.size() <= 65535u) {
      frame.push_back(126u);
      frame.push_back(static_cast<uint8_t>((payload.size() >> 8u) & 0xFFu));
      frame.push_back(static_cast<uint8_t>(payload.size() & 0xFFu));
    } else {
      frame.push_back(127u);
      const uint64_t l = static_cast<uint64_t>(payload.size());
      for (int s = 56; s >= 0; s -= 8) {
        frame.push_back(static_cast<uint8_t>((l >> static_cast<unsigned>(s)) & 0xFFu));
      }
    }
    frame.insert(frame.end(), payload.begin(), payload.end());
    return send_all(frame.data(), frame.size());
  }

  // Both hot-patch encoders are fallible. Never send an empty frame on failure.
  bool send_binary(const std::optional<std::vector<uint8_t>>& encoded) {
    return encoded && send_frame(true, 0x2u, *encoded);
  }

  bool recv_frame(ClientFrame& out) {
    waiting_for("frame", ++frames_);
    uint8_t h[2]{};
    if (!recv_exact(h, 2u)) return false;
    out.opcode = h[0] & 0x0Fu;
    if ((h[1] & 0x80u) == 0u) return false;
    uint64_t len = h[1] & 0x7Fu;
    if (len == 126u) {
      uint8_t ext[2]{};
      if (!recv_exact(ext, 2u)) return false;
      len = (static_cast<uint64_t>(ext[0]) << 8u) | ext[1];
    } else if (len == 127u) {
      uint8_t ext[8]{};
      if (!recv_exact(ext, 8u)) return false;
      len = 0u;
      for (uint8_t b : ext) len = (len << 8u) | b;
    }
    uint8_t mask[4]{};
    if (!recv_exact(mask, 4u)) return false;
    out.payload.resize(static_cast<size_t>(len));
    if (len > 0u && !recv_exact(out.payload.data(), static_cast<size_t>(len))) return false;
    for (size_t i = 0u; i < out.payload.size(); ++i) out.payload[i] ^= mask[i & 3u];
    return true;
  }

  void close_peer() {
    if (peer_fd_ != ws_detail::kInvalidSocket) {
      ws_detail::close_socket(peer_fd_);
      peer_fd_ = ws_detail::kInvalidSocket;
    }
  }

 private:
  /// Names the step before it is waited for: whoever ends a test that hangs finds it in the last line of the output.
  void waiting_for(const char* what, uint32_t number) {
    what_ = what;
    number_ = number;
    std::fprintf(stderr, "test server: waiting for %s %u\n", what, number);
  }

  /// A signal came in between. The test of `EINTR` sends many.
  static bool interrupted() {
#if defined(_WIN32)
    return false;
#else
    return errno == EINTR;
#endif
  }

  static bool timed_out() {
#if defined(_WIN32)
    return ::WSAGetLastError() == WSAETIMEDOUT;
#else
    return errno == EAGAIN || errno == EWOULDBLOCK;
#endif
  }

  bool gave_up() const {
    std::fprintf(stderr, "test server: no %s %u within %d s\n", what_, number_, kAnswerLimitSeconds);
    return false;
  }

  bool send_all(const uint8_t* p, size_t n) {
    size_t off = 0u;
    while (off < n) {
      const auto r = ws_detail::send_raw(peer_fd_, p + off, n - off);
      if (r <= 0) return false;
      off += static_cast<size_t>(r);
    }
    return true;
  }

  bool recv_exact(uint8_t* p, size_t n) {
    size_t off = 0u;
    while (off < n) {
#if defined(_WIN32)
      const auto r = ::recv(peer_fd_, reinterpret_cast<char*>(p + off), static_cast<int>(n - off), 0);
#else
      const auto r = ::recv(peer_fd_, p + off, n - off, 0);
#endif
      if (r < 0 && interrupted()) continue;
      if (r < 0 && timed_out()) return gave_up();
      if (r <= 0) return false;
      off += static_cast<size_t>(r);
    }
    return true;
  }

  ws_detail::SocketHandle listen_fd_ = ws_detail::kInvalidSocket;
  ws_detail::SocketHandle peer_fd_ = ws_detail::kInvalidSocket;
  uint16_t port_ = 0u;
  const char* what_ = "";
  uint32_t number_ = 0u;
  uint32_t connections_ = 0u;
  uint32_t frames_ = 0u;
#if defined(_WIN32)
  bool wsa_ = false;
#endif
};

/// What the server side of a test does, on a thread of its own, while the test keeps its main loop alive.
///
/// The host answers from that loop, so the script cannot end before the loop has run often enough. There is no time limit for
/// that: on a busy machine any limit passes with both sides still at work, and joining the thread then waits forever.
class ServerScript {
 public:
  template <typename Script>
  explicit ServerScript(Script script)
      : thread_([this, script = std::move(script)]() mutable {
          script();
          done_.store(true, std::memory_order_release);
        }) {}

  /// Calls `pump` until the script has ended.
  template <typename Pump>
  void finish(Pump pump) {
    while (!done_.load(std::memory_order_acquire)) {
      pump();
      std::this_thread::sleep_for(std::chrono::milliseconds(5));
    }
    thread_.join();
  }

 private:
  std::atomic<bool> done_{false};
  std::thread thread_;
};

}  // namespace nv::host::testing
