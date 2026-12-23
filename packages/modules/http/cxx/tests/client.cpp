// Verifies `nv::hybrid::HttpClient` wire round-trip over an in-process mock transport, plus
// live `nv::host::RuntimeRouterTransport` backed by `libnv_runtime` and `libnativeview_http`
// (either linked directly via CMake or loaded dynamically via `dlopen`) against a local TCP server.

#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/http/HttpHybridSpec.generated.hpp>

#include <arpa/inet.h>
#include <atomic>
#include <condition_variable>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <dlfcn.h>
#include <filesystem>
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

namespace {

void require(bool cond, const char* msg) {
  if (!cond) {
    std::cerr << "FAIL: " << msg << "\n";
    std::abort();
  }
}

std::filesystem::path find_repo_root() {
  std::error_code ec;
  auto cur = std::filesystem::current_path(ec);
  while (!cur.empty() && cur.has_parent_path()) {
    if (std::filesystem::is_regular_file(cur / "Cargo.lock", ec)) return cur;
    auto parent = cur.parent_path();
    if (parent == cur) break;
    cur = parent;
  }
  auto src = std::filesystem::path(__FILE__).parent_path();
  for (int i = 0; i < 6 && !src.empty(); ++i) {
    if (std::filesystem::is_regular_file(src / "Cargo.lock", ec)) return src;
    src = src.parent_path();
  }
  return {};
}

std::string dylib_name(const char* stem) {
#if defined(__APPLE__)
  return std::string("lib") + stem + ".dylib";
#else
  return std::string("lib") + stem + ".so";
#endif
}

std::string resolve_lib(const char* env_var, const char* stem) {
  if (const char* v = std::getenv(env_var); v != nullptr && v[0] != '\0') {
    return std::string(v);
  }
  const auto root = find_repo_root();
  if (root.empty()) return {};
  const auto candidate = root / "target" / "debug" / dylib_name(stem);
  std::error_code ec;
  if (std::filesystem::is_regular_file(candidate, ec)) return candidate.string();
  return {};
}

class MockHttpTransport final : public nv::host::ServiceTransport {
 public:
  nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError> invoke_sync(
      uint32_t, uint32_t, std::span<const uint8_t>) override {
    return nv::host::Unexpected<nv::host::DirectError>(
        nv::host::DirectError(NV_MOD_UNSUPPORTED, "http is async-only"));
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError>)> on_done)
      override {
    if (service_id != nv::hybrid::HttpClient::kServiceId || method_id != NV_MOD_HTTP_METHOD_SEND) {
      on_done(nv::host::Unexpected<nv::host::DirectError>(
          nv::host::DirectError(NV_MOD_UNSUPPORTED, "unknown http method")));
      return {};
    }
    nv::host::WireReader r(request);
    auto req = nv::hybrid::HttpRequest::decode_wire(r);
    if (!r.ok() || !r.require_end()) {
      on_done(nv::host::Unexpected<nv::host::DirectError>(
          nv::host::DirectError(NV_MOD_CODEC, "bad HttpRequest wire payload")));
      return {};
    }
    if (req.url.rfind("file://", 0) == 0) {
      on_done(nv::host::Unexpected<nv::host::DirectError>(
          nv::host::DirectError(NV_MOD_INVALID_ARG, "file scheme rejected")));
      return {};
    }
    nv::hybrid::HttpResponse resp{};
    resp.status = 200u;
    resp.finalUrl = req.url;
    resp.headers.push_back({"X-Mock", "true"});
    const std::string body = req.method == nv::hybrid::HttpMethod::Post
                                 ? "mock-echo:" + std::string(reinterpret_cast<const char*>(req.body.data()), req.body.size())
                                 : "mock-get-ok";
    resp.body.assign(body.begin(), body.end());
    nv::host::WireWriter w;
    resp.encode_wire(w);
    require(w.ok(), "mock HttpResponse wire encode");
    on_done(std::vector<uint8_t>(w.bytes().begin(), w.bytes().end()));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t,
      std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override {
    return {};
  }
};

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
  // 1. Always-on wire round-trip test over an in-process mock transport (works standalone without cdylib).
  {
    auto mock = std::make_shared<MockHttpTransport>();
    nv::hybrid::HttpClient client(mock);

    nv::hybrid::HttpRequest get_req{};
    get_req.method = nv::hybrid::HttpMethod::Get;
    get_req.url = "https://example.test/hello";
    get_req.headers.push_back({"X-Caller", "cpp-mock"});
    auto get_res = send_blocking(client, get_req);
    require(get_res.has_value(), "mock GET has_value");
    require(get_res->status == 200u, "mock GET status == 200");
    const std::string get_body(reinterpret_cast<const char*>(get_res->body.data()), get_res->body.size());
    require(get_body == "mock-get-ok", "mock GET body mismatch");

    nv::hybrid::HttpRequest post_req{};
    post_req.method = nv::hybrid::HttpMethod::Post;
    post_req.url = "https://example.test/echo";
    const std::string payload = "wire-payload";
    post_req.body.assign(payload.begin(), payload.end());
    auto post_res = send_blocking(client, post_req);
    require(post_res.has_value(), "mock POST has_value");
    const std::string post_body(reinterpret_cast<const char*>(post_res->body.data()), post_res->body.size());
    require(post_body == "mock-echo:wire-payload", "mock POST body mismatch");

    nv::hybrid::HttpRequest bad_req{};
    bad_req.method = nv::hybrid::HttpMethod::Get;
    bad_req.url = "file:///etc/passwd";
    auto bad_res = send_blocking(client, bad_req);
    require(!bad_res.has_value() && bad_res.error().code() == NV_MOD_INVALID_ARG, "mock file:// rejected");
  }

  // 2. Live `libnv_runtime` + `libnativeview_http` test: works both when linked via CMake
  //    (`dlsym(RTLD_DEFAULT, ...)`) and when loaded dynamically via `dlopen`.
  using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
  using SetAllowLoopbackFn = int32_t (*)(uint8_t);
  using UnregisterFn = void (*)();

  auto get_iface = reinterpret_cast<GetIfaceFn>(dlsym(RTLD_DEFAULT, "nv_runtime_get_interface"));
  auto set_allow_loopback =
      reinterpret_cast<SetAllowLoopbackFn>(dlsym(RTLD_DEFAULT, "nv_mod_http_set_allow_loopback"));
  auto unregister_http =
      reinterpret_cast<UnregisterFn>(dlsym(RTLD_DEFAULT, "nv_mod_http_unregister_runtime"));

  if (get_iface == nullptr || set_allow_loopback == nullptr) {
    const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", "nv_runtime");
    const std::string mod_path = resolve_lib("NV_HTTP_DYLIB", "nativeview_http");
    if (rt_path.empty() || mod_path.empty()) {
      std::cout << "http C++ HttpClient wire tests passed (SKIP live cdylib: build `cargo xtask module build http`)\n";
      return 0;
    }
    void* rt_lib = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
    require(rt_lib != nullptr, dlerror());
    get_iface = reinterpret_cast<GetIfaceFn>(dlsym(rt_lib, "nv_runtime_get_interface"));
    void* mod_lib = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
    require(mod_lib != nullptr, dlerror());
    set_allow_loopback =
        reinterpret_cast<SetAllowLoopbackFn>(dlsym(mod_lib, "nv_mod_http_set_allow_loopback"));
    unregister_http =
        reinterpret_cast<UnregisterFn>(dlsym(mod_lib, "nv_mod_http_unregister_runtime"));
  }
  require(get_iface != nullptr, "resolve nv_runtime_get_interface");
  require(set_allow_loopback != nullptr, "resolve nv_mod_http_set_allow_loopback");

  LocalHttpServer server;

  // `libnativeview_http` auto-registered at load time against the shared `libnv_runtime`;
  // enable loopback HTTP for the local test server.
  require(set_allow_loopback(1u) == 0, "nv_mod_http_set_allow_loopback");

  const NvRuntimeApi* api = get_iface(NV_RUNTIME_ABI_VERSION);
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
  if (unregister_http != nullptr) unregister_http();

  std::cout << "http C++ HttpClient live libnv_runtime tests passed\n";
  return 0;
}
