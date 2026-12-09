// Tests for `hot_patch_codec.hpp`, `binary_ws_client.hpp`, and `hot_reload_session.hpp`:
// - Binary v2 `NV_HOT_PATCH` roundtrip & error rejection across all 5 variants
// - RFC-6455 SHA-1/Base64 accept vector + URL parser edge cases
// - Real loopback TCP RFC-6455 server testing ClientHello, fragmented Binary + interleaved Ping/Pong,
//   TemplatePatch passthrough, DylibReload + ReloadAck, DevStatus, reconnect, and <100 ms teardown.
#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <limits>
#include <mutex>
#include <optional>
#include <string>
#include <thread>
#include <variant>
#include <vector>
#if !defined(_WIN32)
#include <csignal>
#endif

#include "../check.h"
#include "nv/host/hot_reload_session.hpp"
#include "nv/host/shell_session.hpp"

namespace {

using namespace nv::host;

void test_codec_roundtrip_and_errors() {
  const TemplatePatchMsg tp{
      .generation = 42u,
      .template_key = 0x5EED000000000002ULL,
      .node_path = {0u, 2u, 1u},
      .target_test_id = std::string("studio-panel"),
      .row_patch_words = {1u, 0x11223344u, 0x55667788u, 1u, 0u, 0xFFFFFFFFu, 0x3F800000u},
      .text_updates = {{0u, "AETHER"}, {3u, "\xE6\x9D\xB1\xE4\xBA\xAC"}},
      .text_replacements = {{"Old", "New"}},
  };
  const auto tp_bytes = encode_template_patch(tp);
  CHECK(tp_bytes.has_value());
  CHECK(tp_bytes->size() > 18u);
  CHECK(std::memcmp(tp_bytes->data(), kHotPatchWireMagic.data(), 16u) == 0);
  CHECK((*tp_bytes)[16] == kHotPatchVersion && (*tp_bytes)[17] == 1u);

  const std::vector<std::vector<uint8_t>> frames = {
      *tp_bytes,
      *encode_template_patch(TemplatePatchMsg{.generation = 1u}),
      encode_dylib_reload(99u, "target/debug/libapp.dylib", 287u),
      encode_dev_status("watching 4 crates", 8u),
      encode_reload_ack(99u, true, true, 14u, ""),
      encode_reload_ack(100u, false, false, 3u, "dlopen failed"),
      encode_client_hello("macos", "a1b2c3d4", 99u),
  };

  for (const auto& bin : frames) {
    HotPatchMsg decoded;
    HotPatchDecodeError err = HotPatchDecodeError::Truncated;
    CHECK(decode_hot_patch(bin, decoded, &err) && err == HotPatchDecodeError::None);
    for (size_t cut = 0u; cut < bin.size(); ++cut) {
      HotPatchMsg tmp;
      HotPatchDecodeError ce = HotPatchDecodeError::None;
      CHECK(!decode_hot_patch(std::span<const uint8_t>(bin.data(), cut), tmp, &ce));
      CHECK(ce == HotPatchDecodeError::Truncated);
    }
    std::vector<uint8_t> extended = bin;
    extended.push_back(0xAAu);
    HotPatchMsg tmp;
    HotPatchDecodeError te = HotPatchDecodeError::None;
    CHECK(!decode_hot_patch(extended, tmp, &te) && te == HotPatchDecodeError::TrailingBytes);
  }

  // Verify decoded fields of TemplatePatch.
  {
    HotPatchMsg decoded;
    CHECK(decode_hot_patch(*tp_bytes, decoded));
    const auto* got = std::get_if<TemplatePatchMsg>(&decoded);
    CHECK(got != nullptr && got->generation == 42u && got->template_key == 0x5EED000000000002ULL);
    CHECK(got->node_path.size() == 3u && got->node_path[1] == 2u);
    CHECK(got->target_test_id.has_value() && *got->target_test_id == "studio-panel");
    CHECK(got->row_patch_words.size() == 7u && got->row_patch_words[2] == 0x55667788u);
    CHECK(got->text_updates.size() == 2u && got->text_updates[0].second == "AETHER");
    CHECK(got->text_replacements.size() == 1u && got->text_replacements[0].first == "Old" &&
          got->text_replacements[0].second == "New");
  }

  // Verify ReloadAck non-UTF-8 detail sanitization produces a decodable frame.
  {
    const std::string bad_detail = std::string("err:") + static_cast<char>(0xFF) + static_cast<char>(0xFE);
    const auto ack = encode_reload_ack(7u, false, false, 1u, bad_detail);
    HotPatchMsg decoded;
    CHECK(decode_hot_patch(ack, decoded));
    const auto* got = std::get_if<ReloadAckMsg>(&decoded);
    CHECK(got != nullptr && got->generation == 7u && !got->ok && got->detail == "err:??");
  }

  // Error classes: bad magic, unsupported version, unknown variant, bad bool, bad UTF-8, OOM len.
  {
    HotPatchMsg out;
    HotPatchDecodeError err = HotPatchDecodeError::None;
    const uint8_t bad_magic[] = "WRONG_MAGIC_1234\x02\x01";
    CHECK(!decode_hot_patch(std::span<const uint8_t>(bad_magic, 18u), out, &err) &&
          err == HotPatchDecodeError::InvalidMagic);

    std::vector<uint8_t> bad_ver(kHotPatchWireMagic.begin(), kHotPatchWireMagic.end());
    bad_ver.push_back(1u);
    bad_ver.push_back(1u);
    CHECK(!decode_hot_patch(bad_ver, out, &err) && err == HotPatchDecodeError::UnsupportedVersion);

    std::vector<uint8_t> bad_var(kHotPatchWireMagic.begin(), kHotPatchWireMagic.end());
    bad_var.push_back(kHotPatchVersion);
    bad_var.push_back(0xFFu);
    CHECK(!decode_hot_patch(bad_var, out, &err) && err == HotPatchDecodeError::UnknownVariant);

    std::vector<uint8_t> bad_bool(kHotPatchWireMagic.begin(), kHotPatchWireMagic.end());
    bad_bool.push_back(kHotPatchVersion);
    bad_bool.push_back(1u);
    bad_bool.insert(bad_bool.end(), 20u, 0u);  // gen + key + node_path len=0
    bad_bool.push_back(7u);
    CHECK(!decode_hot_patch(bad_bool, out, &err) && err == HotPatchDecodeError::InvalidBool);

    std::vector<uint8_t> bad_utf8(kHotPatchWireMagic.begin(), kHotPatchWireMagic.end());
    bad_utf8.push_back(kHotPatchVersion);
    bad_utf8.push_back(3u);
    bad_utf8.push_back(2u);
    bad_utf8.push_back(0u);
    bad_utf8.push_back(0u);
    bad_utf8.push_back(0u);
    bad_utf8.push_back(0xFFu);
    bad_utf8.push_back(0xFEu);
    bad_utf8.insert(bad_utf8.end(), 8u, 0u);
    CHECK(!decode_hot_patch(bad_utf8, out, &err) && err == HotPatchDecodeError::InvalidUtf8);

    std::vector<uint8_t> bad_oom(kHotPatchWireMagic.begin(), kHotPatchWireMagic.end());
    bad_oom.push_back(kHotPatchVersion);
    bad_oom.push_back(1u);
    bad_oom.insert(bad_oom.end(), 16u, 0u);
    bad_oom.insert(bad_oom.end(), 4u, 0xFFu);
    CHECK(!decode_hot_patch(bad_oom, out, &err) && err == HotPatchDecodeError::LimitExceeded);
  }
}

void test_ws_crypto_and_url() {
  // RFC 6455 Section 1.3 canonical test vector.
  CHECK(ws_detail::compute_ws_accept("dGhlIHNhbXBsZSBub25jZQ==") == "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");

  ParsedWsUrl u;
  CHECK(parse_ws_url("ws://127.0.0.1:8081/dev?a=1#frag", u));
  CHECK(u.host == "127.0.0.1" && u.port == 8081u && u.target == "/dev?a=1" && !u.is_ipv6);
  CHECK(parse_ws_url("WS://localhost", u) && u.host == "localhost" && u.port == 80u && u.target == "/");
  CHECK(parse_ws_url("ws://[::1]:9090", u) && u.host == "::1" && u.port == 9090u && u.is_ipv6);
  CHECK(parse_ws_url("ws://127.0.0.1?q=1", u) && u.target == "/?q=1");
  for (const char* bad : {"http://127.0.0.1:80", "ws://", "ws://:80", "ws://127.0.0.1:0",
                          "ws://127.0.0.1:70000", "ws://[::1", "ws://127.0.0.1:80\r\n"}) {
    CHECK(!parse_ws_url(bad, u));
  }
}

// --- Minimal loopback RFC-6455 test server ----------------------------------------------------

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
    CHECK(listen_fd_ != ws_detail::kInvalidSocket);
    const int one = 1;
    (void)::setsockopt(listen_fd_, SOL_SOCKET, SO_REUSEADDR, reinterpret_cast<const char*>(&one), sizeof(one));
    sockaddr_in addr{};
    addr.sin_family = AF_INET;
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    addr.sin_port = htons(port);
    CHECK(::bind(listen_fd_, reinterpret_cast<const sockaddr*>(&addr), sizeof(addr)) == 0);
    CHECK(::listen(listen_fd_, 4) == 0);
    socklen_t len = static_cast<socklen_t>(sizeof(addr));
    CHECK(::getsockname(listen_fd_, reinterpret_cast<sockaddr*>(&addr), &len) == 0);
    port_ = ntohs(addr.sin_port);
  }

  ~LoopbackWsServer() {
    close_peer();
    ws_detail::close_socket(listen_fd_);
#if defined(_WIN32)
    if (wsa_) ::WSACleanup();
#endif
  }

  uint16_t port() const noexcept { return port_; }
  std::string url() const { return "ws://127.0.0.1:" + std::to_string(port_) + "/ws"; }

  bool accept_and_handshake() {
    close_peer();
    peer_fd_ = ::accept(listen_fd_, nullptr, nullptr);
    if (peer_fd_ == ws_detail::kInvalidSocket) return false;
#if defined(SO_NOSIGPIPE)
    const int one = 1;
    (void)::setsockopt(peer_fd_, SOL_SOCKET, SO_NOSIGPIPE, reinterpret_cast<const char*>(&one), sizeof(one));
#endif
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
    const std::string accept = ws_detail::compute_ws_accept(key);
    const std::string resp =
        "HTTP/1.1 101 Switching Protocols\r\n"
        "Upgrade: websocket\r\n"
        "Connection: Upgrade\r\n"
        "Sec-WebSocket-Accept: " + accept + "\r\n\r\n";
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

  bool send_raw(std::span<const uint8_t> raw) { return send_all(raw.data(), raw.size()); }

  bool recv_frame(ClientFrame& out) {
    uint8_t h[2]{};
    if (!recv_exact(h, 2u)) return false;
    out.opcode = h[0] & 0x0Fu;
    const bool masked = (h[1] & 0x80u) != 0u;
    if (!masked) return false;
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
  bool send_all(const uint8_t* p, size_t n) {
    size_t off = 0u;
    while (off < n) {
#if defined(_WIN32)
      const auto r = ::send(peer_fd_, reinterpret_cast<const char*>(p + off), static_cast<int>(n - off), 0);
#elif defined(MSG_NOSIGNAL)
      const auto r = ::send(peer_fd_, p + off, n - off, MSG_NOSIGNAL);
#else
      const auto r = ::send(peer_fd_, p + off, n - off, 0);
#endif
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
      if (r <= 0) return false;
      off += static_cast<size_t>(r);
    }
    return true;
  }

  ws_detail::SocketHandle listen_fd_ = ws_detail::kInvalidSocket;
  ws_detail::SocketHandle peer_fd_ = ws_detail::kInvalidSocket;
  uint16_t port_ = 0u;
#if defined(_WIN32)
  bool wsa_ = false;
#endif
};

void test_loopback_hot_reload_session() {
  LoopbackWsServer server;
  const std::string url = server.url();

  std::mutex wake_mu;
  std::condition_variable wake_cv;
  bool wake_flag = false;

  std::vector<uint8_t> captured_tier1_raw;
  std::string captured_dylib;
  uint64_t captured_build_ms = 0u;
  std::string captured_status;
  uint64_t captured_status_ms = 0u;

  HotReloadCallbacks cbs;
  cbs.on_wake = [&]() {
    {
      std::lock_guard<std::mutex> lk(wake_mu);
      wake_flag = true;
    }
    wake_cv.notify_one();
  };
  cbs.apply_tier1 = [&](uint64_t gen, std::span<const uint8_t> raw) {
    CHECK(gen == 11u);
    captured_tier1_raw.assign(raw.begin(), raw.end());
    return HotReloadApplyResult{true, true, "tier1-ok"};
  };
  cbs.reload_tier2 = [&](uint64_t gen, std::string_view path, uint64_t build_ms) {
    CHECK(gen == 12u);
    captured_dylib.assign(path);
    captured_build_ms = build_ms;
    return HotReloadApplyResult{true, true, "tier2-ok"};
  };
  cbs.on_status = [&](std::string_view msg, uint64_t ms) {
    captured_status.assign(msg);
    captured_status_ms = ms;
  };

  const TemplatePatchMsg tp{
      .generation = 11u,
      .template_key = 0x123456789ABCDEF0ULL,
      .node_path = {1u, 0u},
      .target_test_id = std::string("counter-text"),
      .row_patch_words = {42u, 99u},
      .text_updates = {{0u, "Patched"}},
      .text_replacements = {},
  };
  const std::vector<uint8_t> tp_bin = *encode_template_patch(tp);
  const std::vector<uint8_t> dr_bin = encode_dylib_reload(12u, "/tmp/fake_app.dylib", 175u);
  const std::vector<uint8_t> st_bin = encode_dev_status("Hot reload: connected", 5u);

  std::atomic<bool> server_ok{false};
  std::thread srv([&]() {
    // Session 1: verify ClientHello, send fragmented TemplatePatch with interleaved Ping,
    // verify Pong + ReloadAck, send DylibReload + DevStatus, verify ReloadAck, then drop peer.
    if (!server.accept_and_handshake()) return;

    LoopbackWsServer::ClientFrame hello_f;
    if (!server.recv_frame(hello_f) || hello_f.opcode != 0x2u) return;
    HotPatchMsg hello_msg;
    if (!decode_hot_patch(hello_f.payload, hello_msg)) return;
    const auto* hello = std::get_if<ClientHelloMsg>(&hello_msg);
    if (hello == nullptr || hello->client_kind != "test-host" || hello->reloaded_generation != 0u) return;

    // Fragment TemplatePatch into 3 chunks with an interleaved Ping between chunk 1 and chunk 2.
    const size_t c1 = tp_bin.size() / 3u;
    const size_t c2 = (tp_bin.size() * 2u) / 3u;
    const uint8_t ping_pl[4] = {'p', 'i', 'n', 'g'};
    if (!server.send_frame(false, 0x2u, std::span<const uint8_t>(tp_bin.data(), c1))) return;
    if (!server.send_frame(true, 0x9u, ping_pl)) return;
    if (!server.send_frame(false, 0x0u, std::span<const uint8_t>(tp_bin.data() + c1, c2 - c1))) return;
    if (!server.send_frame(true, 0x0u, std::span<const uint8_t>(tp_bin.data() + c2, tp_bin.size() - c2))) return;

    // Expect Pong + Tier-1 ReloadAck (Pong may arrive before or after Ack depending on timing).
    bool got_pong = false;
    bool got_t1_ack = false;
    while (!got_pong || !got_t1_ack) {
      LoopbackWsServer::ClientFrame f;
      if (!server.recv_frame(f)) return;
      if (f.opcode == 0xAu) {
        if (f.payload.size() == 4u && std::memcmp(f.payload.data(), ping_pl, 4u) == 0) got_pong = true;
      } else if (f.opcode == 0x2u) {
        HotPatchMsg m;
        if (!decode_hot_patch(f.payload, m)) return;
        const auto* ack = std::get_if<ReloadAckMsg>(&m);
        if (ack != nullptr && ack->generation == 11u && ack->ok && ack->applied && ack->detail == "tier1-ok") {
          got_t1_ack = true;
        }
      }
    }

    // Send DevStatus + DylibReload.
    if (!server.send_frame(true, 0x2u, st_bin)) return;
    if (!server.send_frame(true, 0x2u, dr_bin)) return;

    LoopbackWsServer::ClientFrame ack2_f;
    if (!server.recv_frame(ack2_f) || ack2_f.opcode != 0x2u) return;
    HotPatchMsg ack2_msg;
    if (!decode_hot_patch(ack2_f.payload, ack2_msg)) return;
    const auto* ack2 = std::get_if<ReloadAckMsg>(&ack2_msg);
    if (ack2 == nullptr || ack2->generation != 12u || !ack2->ok || !ack2->applied || ack2->detail != "tier2-ok") {
      return;
    }

    // Force disconnect and verify client reconnects with reloaded_generation == 12.
    server.close_peer();
    if (!server.accept_and_handshake()) return;
    LoopbackWsServer::ClientFrame hello2_f;
    if (!server.recv_frame(hello2_f) || hello2_f.opcode != 0x2u) return;
    HotPatchMsg hello2_msg;
    if (!decode_hot_patch(hello2_f.payload, hello2_msg)) return;
    const auto* hello2 = std::get_if<ClientHelloMsg>(&hello2_msg);
    if (hello2 == nullptr || hello2->client_kind != "test-host" || hello2->reloaded_generation != 12u) return;

    server_ok.store(true, std::memory_order_release);
  });

  HotReloadClient client(url, "test-host", std::move(cbs));
  CHECK(client.valid_url());

  const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(5);
  while (!server_ok.load(std::memory_order_acquire) && std::chrono::steady_clock::now() < deadline) {
    {
      std::unique_lock<std::mutex> lk(wake_mu);
      wake_cv.wait_for(lk, std::chrono::milliseconds(10), [&]() { return wake_flag; });
      wake_flag = false;
    }
    (void)client.drain_on_main_thread();
  }

  srv.join();
  CHECK(server_ok.load(std::memory_order_acquire));
  CHECK(captured_tier1_raw == tp_bin);
  CHECK(captured_dylib == "/tmp/fake_app.dylib" && captured_build_ms == 175u);
  CHECK(captured_status == "Hot reload: connected" && captured_status_ms == 5u);
  CHECK(client.reloaded_generation() == 12u);

  const auto t0 = std::chrono::steady_clock::now();
  client.stop();
  const auto stop_ms = std::chrono::duration_cast<std::chrono::milliseconds>(
                           std::chrono::steady_clock::now() - t0)
                           .count();
  CHECK(stop_ms < 100);
}

void test_clean_stop_during_backoff() {
  // Connect to a closed port so the worker enters reconnect backoff, then verify stop() < 100 ms.
  LoopbackWsServer closed;
  const std::string url = closed.url();
  // Close the server before constructing client so connect fails immediately -> enters backoff.
  HotReloadCallbacks cbs;
  HotReloadClient client("ws://127.0.0.1:1/unreachable", "test-host", std::move(cbs));
  std::this_thread::sleep_for(std::chrono::milliseconds(30));
  const auto t0 = std::chrono::steady_clock::now();
  client.stop();
  const auto stop_ms = std::chrono::duration_cast<std::chrono::milliseconds>(
                           std::chrono::steady_clock::now() - t0)
                           .count();
  CHECK(stop_ms < 100);
}

void test_concurrent_send_and_stop() {
  for (int iter = 0; iter < 12; ++iter) {
    BinaryWsConfig cfg;
    cfg.url = "ws://127.0.0.1:1/race";
    cfg.min_backoff_ms = 20u;
    cfg.max_backoff_ms = 50u;
    BinaryWsClient client(std::move(cfg));
    std::atomic<bool> done{false};
    std::thread sender([&]() {
      while (!done.load(std::memory_order_acquire)) {
        (void)client.send_binary({0x01u, 0x02u, 0x03u, 0x04u});
      }
    });
    std::this_thread::sleep_for(std::chrono::milliseconds(5));
    client.stop();
    done.store(true, std::memory_order_release);
    sender.join();
  }
}

void test_bounded_recv_flood_and_overflow_guard() {
  // 1. Peer flood: verify stop() completes promptly even while server continuously streams frames.
  {
    LoopbackWsServer server;
    std::atomic<bool> stop_srv{false};
    std::atomic<bool> connected{false};
    std::thread srv([&]() {
      if (!server.accept_and_handshake()) return;
      connected.store(true, std::memory_order_release);
      std::vector<uint8_t> payload(4096u, 0x5Au);
      for (int i = 0; i < 512 && !stop_srv.load(std::memory_order_acquire); ++i) {
        if (!server.send_frame(true, 0x2u, payload)) break;
      }
    });
    BinaryWsConfig cfg;
    cfg.url = server.url();
    cfg.max_frame_bytes = 8192u;
    BinaryWsClient client(std::move(cfg));
    const auto dl = std::chrono::steady_clock::now() + std::chrono::seconds(2);
    while (!connected.load(std::memory_order_acquire) && std::chrono::steady_clock::now() < dl) {
      std::this_thread::sleep_for(std::chrono::milliseconds(5));
    }
    CHECK(connected.load(std::memory_order_acquire));
    const auto t0 = std::chrono::steady_clock::now();
    client.stop();
    const auto stop_ms = std::chrono::duration_cast<std::chrono::milliseconds>(
                             std::chrono::steady_clock::now() - t0)
                             .count();
    stop_srv.store(true, std::memory_order_release);
    server.close_peer();
    srv.join();
    CHECK(stop_ms < 250);
  }

  // 2. SIZE_MAX max_frame_bytes overflow guard (wraparound would shrink max_rx_bytes to 9 and break 32B frame).
  {
    LoopbackWsServer server;
    std::atomic<bool> sent_ok{false};
    std::thread srv([&]() {
      if (!server.accept_and_handshake()) return;
      const std::vector<uint8_t> msg(32u, 0x3Cu);
      if (server.send_frame(true, 0x2u, msg)) sent_ok.store(true, std::memory_order_release);
      std::this_thread::sleep_for(std::chrono::milliseconds(50));
    });
    BinaryWsConfig cfg;
    cfg.url = server.url();
    cfg.max_frame_bytes = std::numeric_limits<size_t>::max();
    BinaryWsClient client(std::move(cfg));
    const auto dl = std::chrono::steady_clock::now() + std::chrono::seconds(2);
    size_t got = 0u;
    while (got == 0u && std::chrono::steady_clock::now() < dl) {
      for (const auto& f : client.try_drain()) got += f.size();
      std::this_thread::sleep_for(std::chrono::milliseconds(5));
    }
    client.stop();
    server.close_peer();
    srv.join();
    CHECK(sent_ok.load(std::memory_order_acquire) && got == 32u);
  }
  // 3. Small max_frame_bytes rejects oversized frames and cleanly reconnects.
  {
    LoopbackWsServer server;
    std::atomic<bool> reconnected{false};
    std::thread srv([&]() {
      if (!server.accept_and_handshake()) return;
      const std::vector<uint8_t> too_big(128u, 0xABu);
      if (!server.send_frame(true, 0x2u, too_big)) return;
      if (server.accept_and_handshake()) reconnected.store(true, std::memory_order_release);
    });
    BinaryWsConfig cfg;
    cfg.url = server.url();
    cfg.max_frame_bytes = 64u;
    cfg.min_backoff_ms = 20u;
    cfg.max_backoff_ms = 50u;
    BinaryWsClient client(std::move(cfg));
    const auto dl = std::chrono::steady_clock::now() + std::chrono::seconds(2);
    while (!reconnected.load(std::memory_order_acquire) && std::chrono::steady_clock::now() < dl) {
      std::this_thread::sleep_for(std::chrono::milliseconds(5));
    }
    client.stop();
    server.close_peer();
    srv.join();
    CHECK(reconnected.load(std::memory_order_acquire));
  }
}

#if !defined(_WIN32)
volatile std::sig_atomic_t g_usr1_count = 0;
void handle_usr1(int) { g_usr1_count = g_usr1_count + 1; }

void test_posix_eintr_resilience() {
  struct sigaction sa{};
  struct sigaction old_sa{};
  sa.sa_handler = &handle_usr1;
  sigemptyset(&sa.sa_mask);
  sa.sa_flags = 0;  // intentionally omit SA_RESTART to exercise EINTR paths
  CHECK(::sigaction(SIGUSR1, &sa, &old_sa) == 0);

  LoopbackWsServer server;
  std::atomic<bool> ok{false};
  std::thread srv([&]() {
    if (!server.accept_and_handshake()) return;
    const uint8_t msg1[4] = {1u, 2u, 3u, 4u};
    const uint8_t msg2[4] = {5u, 6u, 7u, 8u};
    if (!server.send_frame(true, 0x2u, msg1)) return;
    std::this_thread::sleep_for(std::chrono::milliseconds(25));
    if (!server.send_frame(true, 0x2u, msg2)) return;
    LoopbackWsServer::ClientFrame reply;
    if (!server.recv_frame(reply) || reply.opcode != 0x2u || reply.payload.size() != 2u) return;
    ok.store(true, std::memory_order_release);
  });

  BinaryWsConfig cfg;
  cfg.url = server.url();
  BinaryWsClient client(std::move(cfg));
  const auto dl = std::chrono::steady_clock::now() + std::chrono::seconds(3);
  size_t received = 0u;
  while (received < 2u && std::chrono::steady_clock::now() < dl) {
    (void)::kill(::getpid(), SIGUSR1);
    const auto batch = client.try_drain();
    received += batch.size();
    std::this_thread::sleep_for(std::chrono::milliseconds(5));
  }
  CHECK(received == 2u);
  CHECK(client.is_connected());
  CHECK(client.send_binary({0xAAu, 0xBBu}));
  srv.join();
  client.stop();
  (void)::sigaction(SIGUSR1, &old_sa, nullptr);
  CHECK(ok.load(std::memory_order_acquire));
}
#endif

void test_shell_session_helpers() {
  struct FakeHost {
    bool paired = false;
    size_t views = 0u;
    size_t pump_calls = 0u;
    size_t patch_calls = 0u;
    bool is_paired() const noexcept { return paired; }
    size_t view_count() const noexcept { return views; }
    size_t pump() {
      ++pump_calls;
      if (pump_calls >= 2u) views = 1u;
      return 1u;
    }
    bool apply_hot_patch(std::span<const uint8_t>) {
      ++patch_calls;
      return true;
    }
  };

  FakeHost h;
  pump_until_paired_ready(h, false, 100u);
  CHECK(h.pump_calls == 0u);
  // Even while `is_paired()` is still false (async Tokio pairing connecting), pairing_requested=true pumps.
  pump_until_paired_ready(h, true, 500u);
  CHECK(h.pump_calls >= 2u && h.views == 1u);

  const size_t pumps_before = h.pump_calls;
  std::optional<AppModule> no_mod;
  auto cbs = make_shell_hot_reload_callbacks(
      no_mod, []() {}, []() { return std::vector<uint32_t>{1u}; },
      [&h](uint32_t) -> FakeHost* { return &h; }, [](uint32_t) {});
  const uint8_t dummy[4] = {1u, 2u, 3u, 4u};
  const auto res = cbs.apply_tier1(1u, dummy);
  CHECK(res.ok && res.applied && h.patch_calls == 1u && h.pump_calls == pumps_before);
}

}  // namespace

int main() {
  test_codec_roundtrip_and_errors();
  test_ws_crypto_and_url();
  test_loopback_hot_reload_session();
  test_clean_stop_during_backoff();
  test_concurrent_send_and_stop();
  test_bounded_recv_flood_and_overflow_guard();
#if !defined(_WIN32)
  test_posix_eintr_resilience();
#endif
  test_shell_session_helpers();
  if (g_failures != 0) {
    std::fprintf(stderr, "nv_host_hot_patch_ws_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("nv_host_hot_patch_ws_test: ok\n");
  return 0;
}
