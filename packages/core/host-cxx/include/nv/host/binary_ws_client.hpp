// NV host runtime: zero-dependency C++20 RFC-6455 Binary WebSocket client over POSIX sockets
// (`pipe` wake fd) and Winsock2 (`WSACreateEvent` / `WSASetEvent`).
#pragma once

#include <algorithm>
#include <array>
#include <atomic>
#include <chrono>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <deque>
#include <functional>
#include <limits>
#include <mutex>
#include <random>
#include <span>
#include <string>
#include <string_view>
#include <thread>
#include <utility>
#include <vector>

#include "ws_framing.hpp"
#include "ws_socket.hpp"

namespace nv::host {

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
    if (!valid_url_ || !wake_.init()) return;
    worker_ = std::thread([this]() { run_loop(); });
  }

  ~BinaryWsClient() { stop(); }
  BinaryWsClient(const BinaryWsClient&) = delete;
  BinaryWsClient& operator=(const BinaryWsClient&) = delete;

  void stop() {
    if (!stop_.exchange(true, std::memory_order_acq_rel)) wake_.wake();
    std::lock_guard<std::mutex> stop_lock(stop_mu_);
    if (worker_.joinable()) worker_.join();
    wake_.close();
  }

  bool send_binary(std::vector<uint8_t> payload) {
    if (stop_.load(std::memory_order_acquire) || !valid_url_) return false;
    {
      std::lock_guard<std::mutex> lock(out_mu_);
      if (outbound_.size() >= cfg_.max_outbound) return false;
      outbound_.push_back(std::move(payload));
    }
    wake_.wake();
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
  ws_detail::ActiveSocket connect_socket() {
    struct addrinfo hints{};
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    const std::string port_s = std::to_string(parsed_.port);
    struct addrinfo* res = nullptr;
    if (::getaddrinfo(parsed_.host.c_str(), port_s.c_str(), &hints, &res) != 0 || res == nullptr) {
      return {};
    }
    ws_detail::ActiveSocket sock{};
    for (struct addrinfo* ai = res; ai != nullptr && !stop_.load(std::memory_order_acquire); ai = ai->ai_next) {
      ws_detail::ActiveSocket cand{};
      cand.fd = ::socket(ai->ai_family, ai->ai_socktype, ai->ai_protocol);
      if (!cand.valid()) continue;
      if (!ws_detail::set_nonblocking(cand.fd)) {
        ws_detail::close_active_socket(cand);
        continue;
      }
      const int one = 1;
      (void)::setsockopt(cand.fd, IPPROTO_TCP, TCP_NODELAY, reinterpret_cast<const char*>(&one), sizeof(one));
#if defined(SO_NOSIGPIPE)
      (void)::setsockopt(cand.fd, SOL_SOCKET, SO_NOSIGPIPE, reinterpret_cast<const char*>(&one), sizeof(one));
#endif
      if (!ws_detail::bind_socket_events(cand)) {
        ws_detail::close_active_socket(cand);
        continue;
      }
      bool ok = (::connect(cand.fd, ai->ai_addr, static_cast<socklen_t>(ai->ai_addrlen)) == 0);
      if (!ok && ws_detail::is_would_block()) {
        const auto deadline = std::chrono::steady_clock::now() + std::chrono::milliseconds(3000);
        while (!stop_.load(std::memory_order_acquire)) {
          const auto rem = std::chrono::duration_cast<std::chrono::milliseconds>(
                               deadline - std::chrono::steady_clock::now())
                               .count();
          if (rem <= 0) break;
          const ws_detail::WaitResult wr =
              wake_.wait_socket(cand, false, true, static_cast<int>(rem), stop_, true);
          if (wr == ws_detail::WaitResult::WakeOnly) continue;
          if (wr != ws_detail::WaitResult::SocketReady) break;
          if (stop_.load(std::memory_order_acquire)) break;
#if defined(_WIN32)
          ok = true;
          break;
#else
          int err = 0;
          socklen_t err_len = static_cast<socklen_t>(sizeof(err));
          if (::getsockopt(cand.fd, SOL_SOCKET, SO_ERROR, reinterpret_cast<char*>(&err), &err_len) == 0 &&
              err == 0) {
            ok = true;
          }
          break;
#endif
        }
      }
      if (ok) {
        sock = cand;
        break;
      }
      ws_detail::close_active_socket(cand);
    }
    ::freeaddrinfo(res);
    return sock;
  }

  bool send_all_bounded(ws_detail::ActiveSocket& sock, std::span<const uint8_t> data, int timeout_ms) {
    size_t sent = 0u;
    const auto deadline = std::chrono::steady_clock::now() + std::chrono::milliseconds(timeout_ms);
    while (sent < data.size() && !stop_.load(std::memory_order_acquire)) {
      const ptrdiff_t n = ws_detail::send_raw(sock.fd, data.data() + sent, data.size() - sent);
      if (n > 0) {
        sent += static_cast<size_t>(n);
        continue;
      }
      if (n < 0 && ws_detail::is_would_block()) {
        const auto rem = std::chrono::duration_cast<std::chrono::milliseconds>(
                             deadline - std::chrono::steady_clock::now())
                             .count();
        if (rem <= 0) return false;
        const ws_detail::WaitResult wr = wake_.wait_socket(sock, false, true, static_cast<int>(rem), stop_);
        if (wr == ws_detail::WaitResult::Error || wr == ws_detail::WaitResult::Timeout) return false;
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

  bool perform_handshake(ws_detail::ActiveSocket& sock, std::mt19937_64& rng, std::vector<uint8_t>& rx_buf) {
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
      const ptrdiff_t n = ws_detail::recv_raw(sock.fd, tmp, sizeof(tmp));
      if (n > 0) {
        rx_buf.insert(rx_buf.end(), tmp, tmp + n);
        continue;
      }
      if (n == 0 || !ws_detail::is_would_block()) return false;
      const auto rem = std::chrono::duration_cast<std::chrono::milliseconds>(
                           deadline - std::chrono::steady_clock::now())
                           .count();
      if (rem <= 0) return false;
      const ws_detail::WaitResult wr = wake_.wait_socket(sock, true, false, static_cast<int>(rem), stop_);
      if (wr == ws_detail::WaitResult::Error || wr == ws_detail::WaitResult::Timeout) return false;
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
      if (payload_len > cfg_.max_frame_bytes ||
          payload_len > static_cast<uint64_t>(std::numeric_limits<size_t>::max() - hdr_len)) {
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
        if (!in_frag || pl.size() > cfg_.max_frame_bytes ||
            frag_buf.size() > cfg_.max_frame_bytes - pl.size()) {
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

  void run_session(ws_detail::ActiveSocket& sock, std::mt19937_64& rng, std::vector<uint8_t>& rx_buf) {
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
    constexpr size_t kMaxFrameHdrBytes = 10u;
    const size_t max_rx_bytes =
        (cfg_.max_frame_bytes > std::numeric_limits<size_t>::max() - kMaxFrameHdrBytes)
            ? std::numeric_limits<size_t>::max()
            : (cfg_.max_frame_bytes + kMaxFrameHdrBytes);
    constexpr size_t kPerIterReadCap = 64u * 1024u;
    const size_t iter_budget = std::min<size_t>(kPerIterReadCap, max_rx_bytes);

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
        if (tx_off < tx_buf.size()) (void)ws_detail::send_raw(sock.fd, tx_buf.data() + tx_off, tx_buf.size() - tx_off);
        break;
      }
      bool tx_would_block = false;
      while (tx_off < tx_buf.size()) {
        const ptrdiff_t n = ws_detail::send_raw(sock.fd, tx_buf.data() + tx_off, tx_buf.size() - tx_off);
        if (n > 0) {
          tx_off += static_cast<size_t>(n);
          continue;
        }
        if (n < 0 && ws_detail::is_would_block()) {
          tx_would_block = true;
          break;
        }
        connected_.store(false, std::memory_order_release);
        return;
      }
      if (tx_off > 0u) {
        if (tx_off == tx_buf.size()) {
          tx_buf.clear();
          tx_off = 0u;
        } else if (tx_off >= 4096u) {
          tx_buf.erase(tx_buf.begin(), tx_buf.begin() + static_cast<ptrdiff_t>(tx_off));
          tx_off = 0u;
        }
      }

      bool read_closed = false;
      bool read_capped = false;
      size_t iter_read = 0u;
      while (!stop_.load(std::memory_order_acquire)) {
        if (rx_buf.size() >= max_rx_bytes || iter_read >= iter_budget) {
          read_capped = true;
          break;
        }
        const size_t avail = std::min<size_t>(max_rx_bytes - rx_buf.size(), iter_budget - iter_read);
        const size_t chunk = std::min<size_t>(sizeof(tmp), avail);
        const ptrdiff_t n = ws_detail::recv_raw(sock.fd, tmp, chunk);
        if (n > 0) {
          const auto got = static_cast<size_t>(n);
          rx_buf.insert(rx_buf.end(), tmp, tmp + got);
          iter_read += got;
          continue;
        }
        if (n == 0 || !ws_detail::is_would_block()) read_closed = true;
        break;
      }
      if (stop_.load(std::memory_order_acquire)) break;
      if (!process_rx(rx_buf, tx_buf, rng, in_frag, frag_opcode, frag_buf)) {
        if (tx_off < tx_buf.size()) (void)ws_detail::send_raw(sock.fd, tx_buf.data() + tx_off, tx_buf.size() - tx_off);
        break;
      }
      if (read_closed || rx_buf.size() >= max_rx_bytes) break;
      if (read_capped) continue;

      const bool has_out = (tx_off < tx_buf.size()) || [&]() {
        std::lock_guard<std::mutex> lock(out_mu_);
        return !outbound_.empty();
      }();
      if (has_out && !tx_would_block) continue;
      const ws_detail::WaitResult wr = wake_.wait_socket(sock, true, tx_off < tx_buf.size(), -1, stop_);
      if (wr == ws_detail::WaitResult::Error) break;
    }
    if (stop_.load(std::memory_order_acquire)) {
      std::vector<uint8_t> close_frame;
      const uint8_t code[2] = {0x03u, 0xE8u};
      ws_detail::append_masked_frame(close_frame, 0x8u, code, next_mask(rng));
      (void)ws_detail::send_raw(sock.fd, close_frame.data(), close_frame.size());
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
      ws_detail::ActiveSocket sock = connect_socket();
      if (sock.valid()) {
        if (perform_handshake(sock, rng, rx_buf)) {
          backoff = std::max<uint32_t>(10u, cfg_.min_backoff_ms);
          run_session(sock, rng, rx_buf);
        }
        ws_detail::close_active_socket(sock);
      }
      if (stop_.load(std::memory_order_acquire)) break;
      wake_.sleep_interruptible(backoff, stop_);
      backoff = std::min<uint32_t>(max_backoff, backoff * 2u);
    }
  }

  BinaryWsConfig cfg_;
  ParsedWsUrl parsed_;
  bool valid_url_ = false;
  std::atomic<bool> stop_{false};
  std::atomic<bool> connected_{false};
  std::mutex stop_mu_;
  ws_detail::WakeChannel wake_;
  std::mutex in_mu_;
  std::deque<std::vector<uint8_t>> inbound_;
  std::mutex out_mu_;
  std::deque<std::vector<uint8_t>> outbound_;
  std::thread worker_;
};

}  // namespace nv::host
