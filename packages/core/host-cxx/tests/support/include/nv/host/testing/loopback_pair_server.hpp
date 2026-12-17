// Test support shared by the native host suites: a minimal in-process `nv dev` pairing server.
//
// It speaks just enough of the `ws://` transport `pair_connect` accepts: the RFC 6455 handshake,
// the client's Hello, a `HelloAck` (Control channel), then every `NV02` frame queued with
// `send_keyframe` as a `SceneKeyframe` (UiScene channel), in order. One client, loopback only.
//
//   LoopbackPairServer server;                       // listening on 127.0.0.1:<ephemeral>
//   server.send_keyframe(writer.finish(1));          // sent once the client has paired
//   host.connect_paired(server.uri(), "token", &e);  // runtime wakes as frames arrive
#pragma once

#include <array>
#include <atomic>
#include <chrono>
#include <cstdint>
#include <deque>
#include <mutex>
#include <span>
#include <string>
#include <string_view>
#include <thread>
#include <vector>

#include <nv/host/ws_framing.hpp>
#include <nv/host/ws_socket.hpp>

#if !defined(_WIN32)
#include <sys/time.h>
#endif

namespace nv::host::testing {

namespace pair_detail {

using ws_detail::SocketHandle;
using ws_detail::close_socket;
using ws_detail::kInvalidSocket;

inline void recv_timeout(SocketHandle s, int ms) {
#if defined(_WIN32)
  const DWORD v = static_cast<DWORD>(ms);
  (void)::setsockopt(s, SOL_SOCKET, SO_RCVTIMEO, reinterpret_cast<const char*>(&v), sizeof(v));
#else
  timeval tv{};
  tv.tv_sec = ms / 1000;
  tv.tv_usec = (ms % 1000) * 1000;
  (void)::setsockopt(s, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof(tv));
#endif
}

/// Value of the first `name` header line in an HTTP request (`name` includes the colon; header
/// names are case-insensitive), without leading spaces; empty when absent.
inline std::string header_value(std::string_view req, std::string_view name) {
  for (size_t line = req.find("\r\n"); line != std::string_view::npos; line = req.find("\r\n", line + 2u)) {
    const size_t start = line + 2u;
    if (req.size() - start < name.size()) break;
    bool same = true;
    for (size_t i = 0; i < name.size() && same; ++i) {
      const auto lower = [](char c) { return (c >= 'A' && c <= 'Z') ? static_cast<char>(c - 'A' + 'a') : c; };
      same = lower(req[start + i]) == lower(name[i]);
    }
    if (!same) continue;
    size_t s = start + name.size();
    while (s < req.size() && req[s] == ' ') ++s;
    return std::string(req.substr(s, req.find("\r\n", s) - s));
  }
  return {};
}

inline void push_u32(std::vector<uint8_t>& out, uint32_t v) {
  for (unsigned s = 0u; s < 32u; s += 8u) out.push_back(static_cast<uint8_t>(v >> s));
}

/// `nv-wire-2` frame: "NW", version 2, channel, kind, flags, reserved u16, seq u32, len u32.
inline std::vector<uint8_t> wire_frame(uint8_t channel, uint8_t kind, uint32_t seq, std::span<const uint8_t> payload) {
  std::vector<uint8_t> out{'N', 'W', 2u, channel, kind, 0u, 0u, 0u};
  push_u32(out, seq);
  push_u32(out, static_cast<uint32_t>(payload.size()));
  out.insert(out.end(), payload.begin(), payload.end());
  return out;
}

/// Unmasked server -> client binary message.
inline void send_ws_binary(SocketHandle s, std::span<const uint8_t> payload) {
  std::vector<uint8_t> msg{0x82u};  // FIN | binary
  if (payload.size() < 126u) {
    msg.push_back(static_cast<uint8_t>(payload.size()));
  } else if (payload.size() <= 0xFFFFu) {
    msg.push_back(126u);
    msg.push_back(static_cast<uint8_t>(payload.size() >> 8u));
    msg.push_back(static_cast<uint8_t>(payload.size()));
  } else {
    msg.push_back(127u);
    for (int i = 7; i >= 0; --i) msg.push_back(static_cast<uint8_t>(uint64_t{payload.size()} >> (8u * static_cast<unsigned>(i))));
  }
  msg.insert(msg.end(), payload.begin(), payload.end());
  (void)ws_detail::send_all(s, msg.data(), msg.size());
}

}  // namespace pair_detail

class LoopbackPairServer {
 public:
  LoopbackPairServer() {
#if defined(_WIN32)
    WSADATA wsa{};
    wsa_ = ::WSAStartup(MAKEWORD(2, 2), &wsa) == 0;
#endif
    listen_ = ::socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    if (listen_ == pair_detail::kInvalidSocket) return;
    sockaddr_in addr{};
    addr.sin_family = AF_INET;
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    addr.sin_port = 0u;
    socklen_t len = sizeof(addr);
    if (::bind(listen_, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) != 0 ||
        ::getsockname(listen_, reinterpret_cast<sockaddr*>(&addr), &len) != 0 || ::listen(listen_, 1) != 0) {
      return;
    }
    port_ = ntohs(addr.sin_port);
    thread_ = std::thread([this] { serve(); });
  }

  ~LoopbackPairServer() {
    stop_.store(true, std::memory_order_release);
    if (listen_ != pair_detail::kInvalidSocket) {
#if defined(_WIN32)
      (void)::shutdown(listen_, SD_BOTH);
#else
      (void)::shutdown(listen_, SHUT_RDWR);
#endif
      pair_detail::close_socket(listen_);  // unblocks `accept`
    }
    if (thread_.joinable()) thread_.join();
#if defined(_WIN32)
    if (wsa_) ::WSACleanup();
#endif
  }
  LoopbackPairServer(const LoopbackPairServer&) = delete;
  LoopbackPairServer& operator=(const LoopbackPairServer&) = delete;

  [[nodiscard]] bool listening() const noexcept { return port_ != 0u; }
  [[nodiscard]] uint16_t port() const noexcept { return port_; }
  [[nodiscard]] std::string uri() const { return "ws://127.0.0.1:" + std::to_string(port_) + "/nativeview-wire"; }
  /// True once the client completed the handshake and Hello / HelloAck.
  [[nodiscard]] bool paired() const noexcept { return paired_.load(std::memory_order_acquire); }

  /// Queues an `NV02` frame, sent as the next `SceneKeyframe` once the client has paired.
  void send_keyframe(std::vector<uint8_t> nv02) {
    const std::lock_guard<std::mutex> lock(mu_);
    queue_.push_back(std::move(nv02));
  }

 private:
  void serve() {
    using namespace pair_detail;
    const SocketHandle c = ::accept(listen_, nullptr, nullptr);
    if (c == kInvalidSocket) return;
    // The client may hang up while frames are still queued (e.g. after a failed handshake):
    // a write to it must fail, not kill the test process with SIGPIPE.
    ws_detail::suppress_sigpipe(c);
    recv_timeout(c, 2000);
    std::string req;
    char buf[2048];
    while (req.find("\r\n\r\n") == std::string::npos) {
      const auto n = ::recv(c, buf, sizeof(buf), 0);
      if (n <= 0) break;
      req.append(buf, static_cast<size_t>(n));
    }
    const std::string key = header_value(req, "Sec-WebSocket-Key:");
    // RFC 6455 4.2.2: a server selects one of the subprotocols the client offered; the client
    // rejects a 101 without one after offering any.
    const std::string offered = header_value(req, "Sec-WebSocket-Protocol:");
    const std::string protocol = offered.substr(0u, offered.find_first_of(", "));
    std::string resp = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                       "Sec-WebSocket-Accept: " + ws_detail::compute_ws_accept(key) + "\r\n";
    if (!protocol.empty()) resp += "Sec-WebSocket-Protocol: " + protocol + "\r\n";
    resp += "\r\n";
    (void)ws_detail::send_all(c, reinterpret_cast<const uint8_t*>(resp.data()), resp.size());
    (void)::recv(c, buf, sizeof(buf), 0);  // the client's Hello (best effort)
    std::vector<uint8_t> ack;  // HelloAck: surface id 1, schema 2, caps 0
    push_u32(ack, 1u);
    ack.insert(ack.end(), {2u, 0u, 0u, 0u});
    push_u32(ack, 0u);
    uint32_t seq = 1u;
    send_ws_binary(c, wire_frame(0u, 2u, seq++, ack));
    paired_.store(true, std::memory_order_release);
    while (!stop_.load(std::memory_order_acquire)) {
      std::deque<std::vector<uint8_t>> out;
      {
        const std::lock_guard<std::mutex> lock(mu_);
        out.swap(queue_);
      }
      for (const auto& frame : out) send_ws_binary(c, wire_frame(1u, 4u, seq++, frame));
      std::this_thread::sleep_for(std::chrono::milliseconds(5));
    }
    close_socket(c);
  }

  pair_detail::SocketHandle listen_ = pair_detail::kInvalidSocket;
  uint16_t port_ = 0u;
#if defined(_WIN32)
  bool wsa_ = false;
#endif
  std::thread thread_;
  std::mutex mu_;
  std::deque<std::vector<uint8_t>> queue_;
  std::atomic<bool> stop_{false};
  std::atomic<bool> paired_{false};
};

}  // namespace nv::host::testing
