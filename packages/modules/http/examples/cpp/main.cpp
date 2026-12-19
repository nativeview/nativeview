#include <nv/http/HttpHybridSpec.generated.hpp>

#include <arpa/inet.h>
#include <netinet/in.h>
#include <sys/socket.h>
#include <unistd.h>

#include <cassert>
#include <cstring>
#include <future>
#include <iostream>
#include <memory>
#include <string>
#include <thread>
#include <vector>

namespace {

/// Minimal loopback POSIX HTTP/1.1 transport for standalone C++ execution.
/// In a NativeView host surface, pass `nv::host::RuntimeRouterTransport` to call the Rust HTTP engine.
class LoopbackPosixHttpTransport final : public nv::host::ServiceTransport {
 public:
  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t, uint32_t, std::span<const uint8_t>) override {
    return nv::host::Unexpected<nv::hybrid::DirectError>(
        nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "async only"));
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t, uint32_t, std::span<const uint8_t> request,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError>)> on_done) override {
    nv::hybrid::WireReader r(request);
    const auto req = nv::hybrid::HttpRequest::decode_wire(r);
    assert(r.ok() && r.require_end());

    const auto scheme_end = req.url.find("://");
    const auto host_start = scheme_end + 3;
    const auto colon = req.url.find(':', host_start);
    const auto slash = req.url.find('/', colon);
    const uint16_t port = static_cast<uint16_t>(std::stoi(req.url.substr(colon + 1, slash - colon - 1)));
    const std::string path = slash == std::string::npos ? "/" : req.url.substr(slash);

    int fd = ::socket(AF_INET, SOCK_STREAM, 0);
    assert(fd >= 0);
    sockaddr_in addr{};
    addr.sin_family = AF_INET;
    addr.sin_addr.s_addr = ::inet_addr("127.0.0.1");
    addr.sin_port = htons(port);
    assert(::connect(fd, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) == 0);

    const std::string wire = "GET " + path + " HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n";
    (void)::send(fd, wire.data(), wire.size(), 0);
    std::string raw;
    char buf[1024];
    ssize_t n = 0;
    while ((n = ::recv(fd, buf, sizeof(buf), 0)) > 0) raw.append(buf, static_cast<size_t>(n));
    ::close(fd);

    const auto body_pos = raw.find("\r\n\r\n");
    const std::string body = body_pos == std::string::npos ? "" : raw.substr(body_pos + 4);
    nv::hybrid::HttpResponse resp{};
    resp.status = 200u;
    resp.body.assign(body.begin(), body.end());
    resp.finalUrl = req.url;

    nv::hybrid::WireWriter w;
    resp.encode_wire(w);
    const auto bytes = w.bytes();
    if (on_done) on_done(std::vector<uint8_t>(bytes.begin(), bytes.end()));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t, std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override {
    return {};
  }
};

}  // namespace

int main() {
  int srv_fd = ::socket(AF_INET, SOCK_STREAM, 0);
  assert(srv_fd >= 0);
  int one = 1;
  ::setsockopt(srv_fd, SOL_SOCKET, SO_REUSEADDR, &one, sizeof(one));
  sockaddr_in addr{};
  addr.sin_family = AF_INET;
  addr.sin_addr.s_addr = ::inet_addr("127.0.0.1");
  addr.sin_port = 0;
  assert(::bind(srv_fd, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) == 0);
  assert(::listen(srv_fd, 4) == 0);
  socklen_t len = sizeof(addr);
  assert(::getsockname(srv_fd, reinterpret_cast<sockaddr*>(&addr), &len) == 0);
  const uint16_t port = ntohs(addr.sin_port);

  std::thread srv([srv_fd]() {
    int c = ::accept(srv_fd, nullptr, nullptr);
    if (c >= 0) {
      char buf[1024];
      (void)::recv(c, buf, sizeof(buf), 0);
      const std::string body = "hello-from-cpp-example-server";
      const std::string resp =
          "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: " +
          std::to_string(body.size()) + "\r\nConnection: close\r\n\r\n" + body;
      (void)::send(c, resp.data(), resp.size(), 0);
      ::close(c);
    }
  });

  nv::host::ServiceRegistry::set_default_transport(std::make_shared<LoopbackPosixHttpTransport>());

  // #region quickstart
  nv::hybrid::HttpClient http;

  nv::hybrid::HttpRequest req{};
  req.method = nv::hybrid::HttpMethod::Get;
  req.url = "http://127.0.0.1:" + std::to_string(port) + "/hello";
  req.headers.push_back({"X-Client", "nativeview-cpp"});
  req.timeoutMs = 5000u;
  req.maxResponseBytes = 65536u;
  req.followRedirects = true;

  std::promise<nv::host::Expected<nv::hybrid::HttpResponse, nv::hybrid::DirectError>> prom;
  auto fut = prom.get_future();
  (void)http.send(req, [&](auto res) { prom.set_value(std::move(res)); });
  auto res = fut.get();
  // #endregion quickstart

  assert(res.has_value() && res->status == 200u);
  const std::string body(reinterpret_cast<const char*>(res->body.data()), res->body.size());
  assert(body == "hello-from-cpp-example-server");

  srv.join();
  ::close(srv_fd);
  std::cout << "C++ HttpClient example passed (" << res->status << "): " << body << "\n";
  return 0;
}
