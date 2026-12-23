// `HttpClient` over a mock transport and over the live native module.

#include "support.hpp"

using namespace http_test;

namespace {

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

void handle(int cfd) {
  const std::string raw = read_request(cfd);
  if (raw.empty()) return;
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
  write_all(cfd, resp);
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

  // 2. The live module.
  const auto live = LiveModule::open();
  if (live == nullptr) {
    std::cout << "http C++ wire tests passed (SKIP live: build `cargo xtask module build http`)\n";
    return 0;
  }
  LocalHttpServer server(handle);
  const auto client = live->client();

  // 1. Live GET
  nv::hybrid::HttpRequest get_req{};
  get_req.method = nv::hybrid::HttpMethod::Get;
  get_req.url = server.url("/hello");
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
  post_req.url = server.url("/echo");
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

  std::cout << "http C++ HttpClient live libnv_runtime tests passed\n";
  return 0;
}
