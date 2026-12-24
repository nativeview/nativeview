// Sessions, streams, transfers, cookies, cache, and beacons through the live native module.

#include "support.hpp"

#include <chrono>
#include <fstream>
#include <iterator>
#include <map>

using namespace http_test;
using namespace nv::hybrid;

namespace {

constexpr auto kTimeout = std::chrono::seconds(10);
constexpr size_t kFileSize = 60000;

std::string file_bytes() {
  std::string data(kFileSize, '\0');
  for (size_t i = 0; i < data.size(); ++i) data[i] = static_cast<char>(i % 251);
  return data;
}

std::atomic<int> cacheable_hits{0};
std::atomic<int> beacons_received{0};

void reply(int fd, const std::string& headers, const std::string& body) {
  write_all(fd, "HTTP/1.1 200 OK\r\nConnection: close\r\n" + headers + "Content-Length: " +
                    std::to_string(body.size()) + "\r\n\r\n" + body);
}

/// Sends half of a plain download and then waits for the client to go away or, for `/file?all`,
/// everything. A range is served in full.
void serve_file(int fd, const std::string& request) {
  const std::string data = file_bytes();
  const auto range = request.find("Range: bytes=");
  if (range != std::string::npos) {
    const size_t start = std::stoul(request.substr(range + 13));
    write_all(fd, "HTTP/1.1 206 Partial Content\r\nConnection: close\r\nETag: \"v1\"\r\nContent-Range: bytes " +
                      std::to_string(start) + "-" + std::to_string(data.size() - 1) + "/" +
                      std::to_string(data.size()) + "\r\nContent-Length: " +
                      std::to_string(data.size() - start) + "\r\n\r\n" + data.substr(start));
    return;
  }
  if (!write_all(fd, "HTTP/1.1 200 OK\r\nConnection: close\r\nETag: \"v1\"\r\nContent-Length: " +
                         std::to_string(data.size()) + "\r\n\r\n")) {
    return;
  }
  const bool all = request.find("/file?all ") != std::string::npos;
  write_all(fd, std::string_view(data).substr(0, all ? data.size() : data.size() / 2));
  char byte = 0;
  while (!all && ::read(fd, &byte, 1) > 0) {
  }
}

void handle(int fd) {
  const std::string request = read_request(fd);
  const auto has_path = [&](std::string_view path) {
    return request.find(" " + std::string(path) + " HTTP/1.1") != std::string::npos;
  };
  if (has_path("/file") || has_path("/file?all")) {
    serve_file(fd, request);
  } else if (has_path("/cacheable")) {
    ++cacheable_hits;
    reply(fd, "Cache-Control: max-age=60\r\n", "cached");
  } else if (has_path("/login")) {
    reply(fd, "Set-Cookie: sid=YWJj==; Path=/\r\n", "");
  } else if (has_path("/upload")) {
    reply(fd, "", request.substr(request.find("\r\n\r\n") + 4));
  } else {
    if (has_path("/beacon")) ++beacons_received;
    reply(fd, "", request);
  }
}

/// Collects events and lets the test wait for a condition on them.
struct Events {
  std::mutex mu;
  std::condition_variable cv;
  std::map<uint64_t, std::string> body;
  std::map<uint64_t, NvModStatus> closed;
  std::map<std::string, TransferStateEvent> states;
  std::map<std::string, uint64_t> progress;

  template <typename F>
  void update(F change) {
    {
      std::lock_guard<std::mutex> lock(mu);
      change();
    }
    cv.notify_all();
  }

  template <typename F>
  bool wait(F condition) {
    std::unique_lock<std::mutex> lock(mu);
    return cv.wait_for(lock, kTimeout, condition);
  }
};

HttpSessionConfig config() {
  HttpSessionConfig c{};
  c.engine = HttpEngine::HardenedRust;
  c.ssrfPolicy = HttpSsrfPolicy::AllowLoopback;
  c.schemePolicy = HttpSchemePolicy::HttpAndHttps;
  c.tls.minVersion = HttpTlsVersion::Tls12;
  c.tls.maxVersion = HttpTlsVersion::Tls13;
  c.proxy.value = HttpProxyConfig::Direct{};
  c.cache.policy = HttpCachePolicy::UseProtocol;
  c.cache.memoryCapacityBytes = 1u << 20;
  c.cookies.mode = HttpCookieMode::Ephemeral;
  c.constraints = {true, true, true, false};
  c.redirectPolicy.value = HttpRedirectPolicy::Follow{5};
  c.defaultHeaders.push_back({"X-Session", "cpp"});
  return c;
}

HttpRequest get(const std::string& url) {
  HttpRequest req{};
  req.method = HttpMethod::Get;
  req.url = url;
  req.timeoutMs = 5000u;
  return req;
}

std::string send(const HttpClient& client, uint64_t session, const HttpRequest& req) {
  auto result = wait_for<HttpResponse>(
      [&](auto done) { return client.send_with_session(session, req, std::move(done)); });
  require(result.has_value(), "send_with_session");
  return {result->body.begin(), result->body.end()};
}

void sessions_are_isolated(const HttpClient& client, const LocalHttpServer& server) {
  const auto caps = client.capabilities();
  require(caps.has_value() && caps->streamingResponse && caps->cookieJar, "capabilities");
  const uint64_t a = client.create_session(config()).value();
  const uint64_t b = client.create_session(config()).value();
  send(client, a, get(server.url("/login")));
  const auto seen_by = [&](uint64_t s) { return send(client, s, get(server.url("/me"))); };
  require(seen_by(a).find("Cookie: sid=YWJj==") != std::string::npos, "a sends its cookie");
  require(seen_by(b).find("Cookie:") == std::string::npos, "b does not");
  require(seen_by(b).find("X-Session: cpp") != std::string::npos, "default headers");
  require(client.get_cookies(a, server.url("/")).value().at(0).value == "YWJj==", "get_cookies");
  HttpCookie own{};
  own.name = "own";
  own.value = "1";
  require(client.set_cookie(b, server.url("/"), own).has_value(), "set_cookie");
  require(seen_by(b).find("Cookie: own=1") != std::string::npos, "own cookie sent");
  require(client.clear_cookies(b).has_value(), "clear_cookies");
  require(client.get_cookies(b, server.url("/")).value().empty(), "cookies cleared");

  for (const uint64_t s : {a, a, b}) send(client, s, get(server.url("/cacheable")));
  require(cacheable_hits.load() == 2, "one request per session");
  require(client.clear_cache(a).has_value(), "clear_cache");
  send(client, a, get(server.url("/cacheable")));
  require(cacheable_hits.load() == 3, "cache cleared");

  require(client.close_session(a).has_value(), "close_session");
  require(client.close_session(a).error().code() == NV_MOD_NOT_FOUND, "closed twice");
  require(client.close_session(0).error().code() == NV_MOD_INVALID_ARG, "default session stays");
  auto pinned = config();
  pinned.tls.spkiSha256Pins.push_back({"example.test", {std::vector<uint8_t>(32)}, false});
  require(client.create_session(pinned).error().code() == NV_MOD_UNSUPPORTED, "pins refused");
}

void streams_follow_credits(const HttpClient& client, const LocalHttpServer& server, Events& ev) {
  const uint64_t id = client.open_stream(0, get(server.url("/file?all")), 1000).value();
  require(ev.wait([&] { return ev.body[id].size() >= 1000; }), "first credits");
  std::this_thread::sleep_for(std::chrono::milliseconds(300));
  ev.update([&] { require(ev.body[id].size() == 1000, "no more than the credits"); });
  require(client.grant_read_credits(id, kFileSize).has_value(), "grant_read_credits");
  require(ev.wait([&] { return ev.closed.count(id) == 1; }), "stream ends");
  ev.update([&] {
    require(ev.closed[id] == NV_MOD_OK, "closed ok");
    require(ev.body[id] == file_bytes(), "bytes in order");
  });
  // The end may cross a grant or a cancellation on its way, so neither is an error.
  require(client.grant_read_credits(id, 1).has_value(), "grant after the end");
  require(client.cancel_stream(id).has_value(), "cancel after the end");
  require(client.grant_read_credits(1u << 30, 1).error().code() == NV_MOD_NOT_FOUND, "unknown stream");

  HttpRequest upload = get(server.url("/upload"));
  upload.method = HttpMethod::Post;
  upload.bodySource.emplace();
  upload.bodySource->value = HttpBodySource::Stream{};
  const uint64_t push = client.open_stream(0, upload, 1u << 20).value();
  std::string expected;
  for (int i = 0; i < 20; ++i) {
    const std::string part = std::to_string(i) + ",";
    expected += part;
    const std::span<const uint8_t> bytes(reinterpret_cast<const uint8_t*>(part.data()), part.size());
    auto sent = wait_for<void>([&](auto done) {
      return client.write_stream_chunk(push, bytes, i == 19, std::move(done));
    });
    require(sent.has_value(), "write_stream_chunk");
  }
  require(ev.wait([&] { return ev.closed.count(push) == 1; }), "upload ends");
  ev.update([&] {
    require(ev.closed[push] == NV_MOD_OK, "upload accepted");
    require(ev.body[push] == expected, "parts arrive in order");
  });

  const uint64_t slow = client.open_stream(0, get(server.url("/file")), 1).value();
  require(client.cancel_stream(slow).has_value(), "cancel_stream");
  require(ev.wait([&] { return ev.closed.count(slow) == 1; }), "cancel reported");
  ev.update([&] { require(ev.closed[slow] == NV_MOD_CANCELLED, "cancelled"); });
}

void downloads_resume(const HttpClient& client, const LocalHttpServer& server, Events& ev) {
  const auto dir = std::filesystem::temp_directory_path() / ("nv_http_cpp_" + std::to_string(::getpid()));
  const auto dest = dir / "file.bin";
  DownloadRequest req{};
  req.url = server.url("/file");
  req.method = HttpMethod::Get;
  req.destPath = dest.string();
  req.conflictPolicy = HttpConflictPolicy::FailIfExists;
  const std::string id = client.start_download(0, req).value();
  require(ev.wait([&] { return ev.progress[id] > 0; }), "download progress");
  auto paused = wait_for<std::optional<std::vector<uint8_t>>>(
      [&](auto done) { return client.pause_transfer(id, std::move(done)); });
  require(paused.has_value() && paused->has_value(), "pause_transfer yields a token");
  require(client.list_transfers(0).value().at(0).state == HttpTransferState::Paused, "listed paused");
  require(!std::filesystem::exists(dest), "nothing at the destination yet");

  ResumeTransferRequest resume{};
  resume.transferId = id;
  resume.resumeToken = **paused;
  resume.conflictPolicy = HttpConflictPolicy::FailIfExists;
  require(client.resume_transfer(0, resume).value() == id, "resume_transfer");
  require(ev.wait([&] { return ev.states[id].state == HttpTransferState::Completed; }), "completes");
  ev.update([&] { require(ev.states[id].statusCode == 206, "continued with a range"); });
  std::ifstream in(dest, std::ios::binary);
  require(std::string(std::istreambuf_iterator<char>(in), {}) == file_bytes(), "file content");
  std::filesystem::remove_all(dir);
}

void beacons_are_limited(const HttpClient& client, const LocalHttpServer& server) {
  HttpRequest beacon = get(server.url("/beacon"));
  beacon.method = HttpMethod::Post;
  beacon.body.assign(16, 1);
  require(client.send_beacon(0, beacon).value(), "send_beacon");
  const auto deadline = std::chrono::steady_clock::now() + kTimeout;
  while (beacons_received.load() == 0 && std::chrono::steady_clock::now() < deadline) {
    std::this_thread::sleep_for(std::chrono::milliseconds(5));
  }
  require(beacons_received.load() == 1, "beacon delivered");
  beacon.body.assign(70000, 1);
  require(client.send_beacon(0, beacon).error().code() == NV_MOD_INVALID_ARG, "beacon too large");
}

}  // namespace

int main() {
  const auto live = LiveModule::open();
  if (live == nullptr) {
    std::cout << "SKIP: build `cargo xtask module build http`\n";
    return 0;
  }
  LocalHttpServer server(handle);
  const auto client = live->client();
  Events ev;
  const auto chunks = client.on_stream_chunk([&](const auto& e) {
    ev.update([&] { ev.body[e.streamId].append(e.chunk.begin(), e.chunk.end()); });
  });
  const auto closed = client.on_stream_closed([&](const auto& e) {
    ev.update([&] { ev.closed[e.streamId] = static_cast<NvModStatus>(e.status); });
  });
  const auto states = client.on_transfer_state([&](const auto& e) {
    ev.update([&] { ev.states[e.event.transferId] = e.event; });
  });
  const auto progress = client.on_transfer_progress([&](const auto& e) {
    ev.update([&] { ev.progress[e.progress.transferId] = e.progress.bytesTransferred; });
  });
  require(chunks && closed && states && progress, "subscribe");

  sessions_are_isolated(client, server);
  streams_follow_credits(client, server, ev);
  downloads_resume(client, server, ev);
  beacons_are_limited(client, server);
  std::cout << "http C++ session, stream, and transfer tests passed\n";
  return 0;
}
