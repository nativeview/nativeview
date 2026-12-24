// The transport's C ABI against a loopback server: the lifetime of handles and borrowed memory when
// operations are aborted at any point. Behaviour of requests is tested in Rust (`tests/winhttp`).
#include <winsock2.h>
#include <ws2tcpip.h>

#include <nv/http/windows/transport.h>

#include "../keys.hpp"

#include <atomic>
#include <cstdio>
#include <cstdlib>
#include <string>
#include <string_view>
#include <thread>
#include <vector>

namespace {

#define CHECK(condition)                                                            \
  do {                                                                              \
    if (!(condition)) {                                                             \
      std::fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, #condition);          \
      std::exit(1);                                                                 \
    }                                                                               \
  } while (false)

NvStrSlice text(std::string_view value) {
  return {reinterpret_cast<const uint8_t*>(value.data()), value.size()};
}

/// Answers each connection with `reply` and then stays silent until the client hangs up.
class Server {
 public:
  explicit Server(std::string reply) : reply_(std::move(reply)) {
    WSADATA data{};
    CHECK(WSAStartup(MAKEWORD(2, 2), &data) == 0);
    listener_ = socket(AF_INET, SOCK_STREAM, 0);
    sockaddr_in address{};
    address.sin_family = AF_INET;
    address.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    CHECK(bind(listener_, reinterpret_cast<sockaddr*>(&address), sizeof(address)) == 0);
    CHECK(listen(listener_, SOMAXCONN) == 0);
    int len = sizeof(address);
    CHECK(getsockname(listener_, reinterpret_cast<sockaddr*>(&address), &len) == 0);
    port_ = ntohs(address.sin_port);
    std::thread([this] {
      for (;;) {
        const SOCKET peer = accept(listener_, nullptr, nullptr);
        if (peer == INVALID_SOCKET) return;
        std::thread([this, peer] { serve(peer); }).detach();
      }
    }).detach();
  }

  uint16_t port() const { return port_; }

 private:
  void serve(SOCKET peer) {
    std::string head;
    char byte = 0;
    while (!head.ends_with("\r\n\r\n") && recv(peer, &byte, 1, 0) == 1) head.push_back(byte);
    send(peer, reply_.data(), static_cast<int>(reply_.size()), 0);
    std::vector<char> rest(1 << 16);
    while (recv(peer, rest.data(), static_cast<int>(rest.size()), 0) > 0) {
    }
    closesocket(peer);
  }

  std::string reply_;
  SOCKET listener_ = INVALID_SOCKET;
  uint16_t port_ = 0;
};

NvHttpWinSession* open_session() {
  NvHttpTransportConfig config{};
  config.tls_max = 1;
  NvHttpWinSession* session = nullptr;
  CHECK(nv_http_win_session_open(&config, &session) == NV_MOD_OK);
  return session;
}

NvHttpHop request_to(uint16_t port) {
  NvHttpHop hop{};
  hop.method = text("POST");
  hop.host = text("127.0.0.1");
  hop.target = text("/path");
  hop.headers = text("X-Test: 1\r\n");
  hop.content_length = 1 << 20;
  hop.connect_timeout_ms = 5000;
  hop.port = port;
  return hop;
}

NvHttpWinExchange* open_exchange(NvHttpWinSession* session, const NvHttpHop& hop) {
  NvHttpWinExchange* exchange = nullptr;
  CHECK(nv_http_win_exchange_open(session, &hop, &exchange) == NV_MOD_OK);
  return exchange;
}

uint32_t finish(NvHttpWinExchange* exchange) {
  uint32_t count = 0;
  CHECK(nv_http_win_exchange_wait(exchange, 20000, &count) == NV_HTTP_WAIT_DONE);
  return count;
}

void reads_a_response() {
  Server server("HTTP/1.1 200 OK\r\nX-Reply: yes\r\nContent-Length: 5\r\n\r\nhello");
  NvHttpWinSession* session = open_session();
  NvHttpHop hop = request_to(server.port());
  hop.method = text("GET");
  hop.content_length = 0;
  NvHttpWinExchange* exchange = open_exchange(session, hop);
  // The exchange keeps what it needs of the session.
  nv_http_win_session_close(session);
  nv_http_win_exchange_send(exchange);
  finish(exchange);
  nv_http_win_exchange_receive(exchange);
  finish(exchange);
  const NvStrSlice head = nv_http_win_exchange_head(exchange);
  const std::string_view lines(reinterpret_cast<const char*>(head.ptr), head.len);
  CHECK(lines.starts_with("HTTP/1.1 200 OK\r\n"));
  CHECK(lines.find("\r\nX-Reply: yes\r\n") != std::string_view::npos);
  std::string body;
  for (;;) {
    nv_http_win_exchange_query(exchange);
    const uint32_t available = finish(exchange);
    if (available == 0) break;
    std::vector<uint8_t> buffer(available);
    nv_http_win_exchange_read(exchange, buffer.data(), available);
    body.append(buffer.begin(), buffer.begin() + finish(exchange));
  }
  CHECK(body == "hello");
  NvHttpConnection connection{};
  nv_http_win_exchange_connection(exchange, &connection);
  CHECK(connection.reused == 0 && connection.secured == 0);
  CHECK(connection.port == server.port() && connection.address_len == 4);
  CHECK(connection.address[0] == 127 && connection.address[3] == 1);
  nv_http_win_exchange_close(exchange);
}

/// Aborts at a different moment in every round. Memory lent to a write is overwritten right after.
void aborts_at_any_point() {
  Server server("");
  NvHttpWinSession* session = open_session();
  const NvHttpHop hop = request_to(server.port());
  for (unsigned round = 0; round < 60; ++round) {
    NvHttpWinExchange* exchange = open_exchange(session, hop);
    std::vector<uint8_t> body(1 << 20, 'x');
    uint32_t count = 0;
    if (round % 5 != 0) nv_http_win_exchange_send(exchange);
    if (round % 5 >= 2 && nv_http_win_exchange_wait(exchange, 5000, &count) == NV_HTTP_WAIT_DONE) {
      nv_http_win_exchange_write(exchange, body.data(), static_cast<uint32_t>(body.size()));
      if (round % 5 >= 3) nv_http_win_exchange_wait(exchange, round % 3, &count);
    }
    if (round % 2 == 0) {
      nv_http_win_exchange_abort(exchange);
      body.assign(body.size(), 'y');
      // Nothing can be started any more.
      nv_http_win_exchange_receive(exchange);
      CHECK(nv_http_win_exchange_wait(exchange, 0, &count) == NV_HTTP_WAIT_FAILED);
    }
    nv_http_win_exchange_close(exchange);
  }
  nv_http_win_session_close(session);
}

void many_threads_share_a_session() {
  Server server("HTTP/1.1 204 No Content\r\n\r\n");
  NvHttpWinSession* session = open_session();
  std::atomic<int> answered{0};
  std::vector<std::thread> threads;
  for (int i = 0; i < 8; ++i) {
    threads.emplace_back([&] {
      for (int round = 0; round < 10; ++round) {
        NvHttpHop hop = request_to(server.port());
        hop.content_length = 0;
        hop.flags = NV_HTTP_HOP_CLOSE;
        NvHttpWinExchange* exchange = open_exchange(session, hop);
        nv_http_win_exchange_send(exchange);
        finish(exchange);
        nv_http_win_exchange_receive(exchange);
        finish(exchange);
        ++answered;
        nv_http_win_exchange_close(exchange);
      }
    });
  }
  for (std::thread& thread : threads) thread.join();
  CHECK(answered == 80);
  nv_http_win_session_close(session);
}

void refuses_what_it_cannot_do() {
  NvHttpTransportConfig config{};
  config.tls_min = 1;
  NvHttpWinSession* session = nullptr;
  CHECK(nv_http_win_session_open(&config, &session) == NV_MOD_INVALID_ARG);
  config = {};
  const NvStrSlice broken = text("not a certificate");
  config.authorities = &broken;
  config.authorities_len = 1;
  CHECK(nv_http_win_session_open(&config, &session) == NV_MOD_INVALID_ARG);
  config = {};
  config.identity.kind = NV_HTTP_IDENTITY_STORE;
  config.identity.data = text("nobody has this certificate");
  CHECK(nv_http_win_session_open(&config, &session) == NV_MOD_INVALID_ARG);
  CHECK(session == nullptr);
}

/// `localhost` may be mapped to anything; the address is what counts.
void loopback_only_connects_to_nothing_else() {
  Server server("HTTP/1.1 204 No Content\r\n\r\n");
  NvHttpWinSession* session = open_session();
  NvHttpHop hop = request_to(server.port());
  hop.content_length = 0;
  hop.flags = NV_HTTP_HOP_LOOPBACK_ONLY;
  NvHttpWinExchange* exchange = open_exchange(session, hop);
  nv_http_win_exchange_send(exchange);
  finish(exchange);
  nv_http_win_exchange_close(exchange);

  hop.host = text("192.0.2.1");
  exchange = open_exchange(session, hop);
  nv_http_win_exchange_send(exchange);
  uint32_t count = 0;
  CHECK(nv_http_win_exchange_wait(exchange, 4000, &count) == NV_HTTP_WAIT_FAILED);
  NvHttpConnection connection{};
  nv_http_win_exchange_connection(exchange, &connection);
  CHECK(connection.fault == NV_HTTP_FAULT_NOT_LOOPBACK);
  nv_http_win_exchange_close(exchange);
  nv_http_win_session_close(session);
}

/// Decides which keys a sweep deletes.
void keys_of_running_processes_are_kept() {
  using namespace nv::http::windows;
  FILETIME created{};
  FILETIME unused{};
  CHECK(GetProcessTimes(GetCurrentProcess(), &created, &unused, &unused, &unused));
  const KeyOwner self{GetCurrentProcessId(),
                      (static_cast<uint64_t>(created.dwHighDateTime) << 32) | created.dwLowDateTime};
  CHECK(!has_ended(self));
  // Another process got the identifier, or none has it.
  CHECK(has_ended({self.process, self.created - 1}));
  CHECK(has_ended({0x7FFFFFFC, self.created}));

  for (const wchar_t* computer : {L"PC", L"A-B-1"}) {
    const auto owner = key_owner(key_name(computer, self, 7), computer);
    CHECK(owner && owner->process == self.process && owner->created == self.created);
    CHECK(!key_owner(key_name(computer, self, 7), L"OTHER"));
    CHECK(!key_owner(key_name(computer, self, 7), L""));
  }
  for (const wchar_t* name : {L"", L"nativeview-http-", L"nativeview-http-PC-1-2", L"nativeview-http-PC-1-2-",
                              L"nativeview-http-PC-0-2-3", L"nativeview-http-PC-1-0-3", L"nativeview-http-PC-1-g-3",
                              L"nativeview-http-PC-1ffffffff-2-3", L"nativeview-http-PC-1-11111111111111111-3",
                              L"other-PC-1-2-3", L"{0B1C2D3E-0000-0000-0000-000000000000}"}) {
    CHECK(!key_owner(name, L"PC"));
  }
  CHECK(key_owner(L"nativeview-http-PC-1-2-3", L"PC"));
}

}  // namespace

int main() {
#define RUN(test) (test(), std::puts(#test " ok"), std::fflush(stdout))
  RUN(refuses_what_it_cannot_do);
  RUN(keys_of_running_processes_are_kept);
  RUN(loopback_only_connects_to_nothing_else);
  RUN(reads_a_response);
  RUN(many_threads_share_a_session);
  RUN(aborts_at_any_point);
  // The server's threads are still blocked in `accept`.
  std::fflush(stdout);
  std::_Exit(0);
}
