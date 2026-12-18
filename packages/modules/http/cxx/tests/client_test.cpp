// Verifies `nv::hybrid::HttpClient` over `nv::host::RuntimeRouterTransport` backed by the shared
// `libnv_runtime` and dynamically linked `libnativeview_http` (auto-registered at library load),
// executing live HTTP GET/POST against a local TCP server.

#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/http/HttpHybridSpec.generated.hpp>

#include <arpa/inet.h>
#include <atomic>
#include <condition_variable>
#include <cstdlib>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <iostream>
#include <memory>
#include <mutex>
#include <netinet/in.h>
#include <optional>
#include <string>
#include <string_view>
#include <sys/socket.h>
#include <thread>
#include <unistd.h>
#include <vector>

extern "C" {
int32_t nv_mod_http_set_allow_loopback(uint8_t allow);
void nv_mod_http_unregister_runtime();
}

namespace {

void require(bool cond, const char* msg) {
  if (!cond) {
    std::cerr << "FAIL: " << msg << "\n";
    std::abort();
  }
}

class LocalHttpServer {
 public:
  LocalHttpServer() {
    fd_ = ::socket(AF_INET, SOCK_STREAM, 0);
    require(fd_ >= 0, "socket");
    int one = 1;
    ::setsockopt(fd_, SOL_SOCKET, SO_REUSEADDR, &one, sizeof(one));

    sockaddr_in addr{};
    addr.sin_family = AF_INET;
    addr.sin_port = 0;
    addr.sin_addr.s_addr = ::inet_addr("127.0.0.1");
    require(::bind(fd_, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) == 0, "bind");
    require(::listen(fd_, 16) == 0, "listen");

    sockaddr_in bound{};
    socklen_t len = sizeof(bound);
    require(::getsockname(fd_, reinterpret_cast<sockaddr*>(&bound), &len) == 0, "getsockname");
    port_ = ntohs(bound.sin_port);

    thread_ = std::thread([this]() { serve(); });
  }

  ~LocalHttpServer() {
    stop_.store(true);
    ::shutdown(fd_, SHUT_RDWR);
    ::close(fd_);
    if (thread_.joinable()) thread_.join();
  }

  uint16_t port() const noexcept { return port_; }

 private:
  void serve() {
    while (!stop_.load()) {
      sockaddr_in client{};
      socklen_t len = sizeof(client);
      int cfd = ::accept(fd_, reinterpret_cast<sockaddr*>(&client), &len);
      if (cfd < 0) break;
      handle(cfd);
      ::close(cfd);
    }
  }

  static void handle(int cfd) {
    char buf[8192];
    ssize_t n = ::read(cfd, buf, sizeof(buf));
    if (n <= 0) return;
    std::string raw(buf, static_cast<size_t>(n));
    const auto crlf = raw.find("\r\n");
    const std::string line = crlf == std::string::npos ? raw : raw.substr(0, crlf);
    const auto sp1 = line.find(' ');
    const auto sp2 = sp1 == std::string::npos ? std::string::npos : line.find(' ', sp1 + 1);
    const std::string method = sp1 == std::string::npos ? "GET" : line.substr(0, sp1);
    const std::string path =
        (sp1 != std::string::npos && sp2 != std::string::npos) ? line.substr(sp1 + 1, sp2 - sp1 - 1) : "/";

    std::string status_line = "HTTP/1.1 404 Not Found";
    std::string body = "missing";
    if (path == "/hello") {
      status_line = "HTTP/1.1 200 OK";
      body = "hello-from-cpp-http-server";
    } else if (path == "/echo" && method == "POST") {
      status_line = "HTTP/1.1 200 OK";
      const auto sep = raw.find("\r\n\r\n");
      body = "echo:" + (sep == std::string::npos ? std::string{} : raw.substr(sep + 4));
    }

    const std::string resp =
        status_line + "\r\nContent-Type: text/plain\r\nX-Test-Server: cpp-loopback\r\nContent-Length: " +
        std::to_string(body.size()) + "\r\nConnection: close\r\n\r\n" + body;
    size_t sent = 0;
    while (sent < resp.size()) {
      ssize_t w = ::write(cfd, resp.data() + sent, resp.size() - sent);
      if (w <= 0) break;
      sent += static_cast<size_t>(w);
    }
  }

  int fd_ = -1;
  uint16_t port_ = 0;
  std::atomic<bool> stop_{false};
  std::thread thread_;
};

nv::host::Expected<nv::hybrid::HttpResponse, nv::host::DirectError> send_blocking(
    const nv::hybrid::HttpClient& client, const nv::hybrid::HttpRequest& req) {
  std::mutex mu;
  std::condition_variable cv;
  std::optional<nv::host::Expected<nv::hybrid::HttpResponse, nv::host::DirectError>> result;
  auto handle = client.send(req, [&](auto res) {
    {
      std::lock_guard<std::mutex> lk(mu);
      result.emplace(std::move(res));
    }
    cv.notify_one();
  });
  std::unique_lock<std::mutex> lk(mu);
  cv.wait(lk, [&]() { return result.has_value(); });
  return std::move(*result);
}

}  // namespace

int main() {
  LocalHttpServer server;

  // `libnativeview_http` auto-registered at load time against the shared `libnv_runtime`;
  // enable loopback HTTP for the local test server.
  require(nv_mod_http_set_allow_loopback(1u) == 0, "nv_mod_http_set_allow_loopback");

  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  require(api != nullptr, "nv_runtime_get_interface");
  auto session = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(1u, 390.0f, 844.0f, 2.0f));
  require(session.has_value(), "RuntimeSession::create");

  auto router = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  nv::hybrid::HttpClient client(router);

  // 1. Live GET
  nv::hybrid::HttpRequest get_req{};
  get_req.method = nv::hybrid::HttpMethod::Get;
  get_req.url = "http://127.0.0.1:" + std::to_string(server.port()) + "/hello";
  get_req.headers.push_back({"X-Caller", "cpp"});
  get_req.timeoutMs = 5000u;
  get_req.maxResponseBytes = 65536u;
  get_req.followRedirects = true;

  auto get_res = send_blocking(client, get_req);
  require(get_res.has_value(), "GET has_value");
  require(get_res->status == 200u, "GET status == 200");
  const std::string get_body(reinterpret_cast<const char*>(get_res->body.data()), get_res->body.size());
  require(get_body == "hello-from-cpp-http-server", "GET body mismatch");

  // 2. Live POST
  nv::hybrid::HttpRequest post_req{};
  post_req.method = nv::hybrid::HttpMethod::Post;
  post_req.url = "http://127.0.0.1:" + std::to_string(server.port()) + "/echo";
  const std::string payload = "cpp-payload";
  post_req.body.assign(payload.begin(), payload.end());
  post_req.timeoutMs = 5000u;
  post_req.maxResponseBytes = 65536u;

  auto post_res = send_blocking(client, post_req);
  require(post_res.has_value(), "POST has_value");
  require(post_res->status == 200u, "POST status == 200");
  const std::string post_body(reinterpret_cast<const char*>(post_res->body.data()), post_res->body.size());
  require(post_body == "echo:cpp-payload", "POST body mismatch");

  // 3. Invalid scheme rejected by Rust DirectHttpEngine
  nv::hybrid::HttpRequest bad_req{};
  bad_req.method = nv::hybrid::HttpMethod::Get;
  bad_req.url = "file:///etc/passwd";
  auto bad_res = send_blocking(client, bad_req);
  require(!bad_res.has_value(), "invalid scheme must fail");

  router->shutdown();
  nv_mod_http_unregister_runtime();

  std::cout << "http C++ HttpClient live libnv_runtime tests passed\n";
  return 0;
}
