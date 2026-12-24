// The code of the module guide (`docs/*.mdx`), run through the live native module.

#include "support.hpp"

#include <fstream>
#include <iterator>
#include <map>

namespace guide {

// #region quickstart
using namespace nv::hybrid;

void load_profile(const HttpClient& http, const std::string& url,
                  std::function<void(std::string)> show, std::function<void(int32_t)> fail) {
  HttpRequest request{};
  request.url = url;
  request.headers.push_back({"Accept", "application/json"});
  request.followRedirects = true;
  request.timeoutMs = 5'000;

  // The callback runs on a background thread.
  http.send(request, [show, fail](auto response) {
    if (!response.has_value()) return fail(response.error().code());
    show({response->body.begin(), response->body.end()});
  });
}
// #endregion quickstart

// #region read-stream
class LogReader {
 public:
  LogReader(HttpClient http, std::function<void(std::span<const uint8_t>)> show,
            std::function<void(int32_t status)> ended)
      : http_(std::move(http)),
        parts_(http_.on_stream_chunk([this, show](const auto& part) {
          if (part.streamId != stream_) return;
          show(part.chunk);
          (void)http_.grant_read_credits(part.streamId, static_cast<uint32_t>(part.chunk.size()));
        })),
        ends_(http_.on_stream_closed([this, ended](const auto& end) {
          if (end.streamId == stream_) ended(end.status);
        })) {}

  bool open(const std::string& url) {
    HttpRequest request{};
    request.url = url;
    // Without credits only the response head arrives, so `stream_` is set before the first part.
    const auto stream = http_.open_stream(0, request, 0);
    if (!stream.has_value()) return false;
    stream_ = *stream;
    return http_.grant_read_credits(stream_, 64 * 1024).has_value();
  }

  void cancel() { (void)http_.cancel_stream(stream_); }

 private:
  HttpClient http_;
  std::atomic<uint64_t> stream_{0};
  decltype(http_.on_stream_chunk(nullptr)) parts_;
  decltype(http_.on_stream_closed(nullptr)) ends_;
};
// #endregion read-stream

// #region push-body
class NoteSender {
 public:
  NoteSender(HttpClient http, const std::string& url) : http_(std::move(http)) {
    HttpRequest request{};
    request.method = HttpMethod::Post;
    request.url = url;
    request.bodySource.emplace().value = HttpBodySource::Stream{};
    stream_ = http_.open_stream(0, request, 64 * 1024).value();
  }

  /// `sent` is called once there is room for more; wait for it before sending the next note.
  void send(std::string_view note, bool last, std::function<void(bool ok)> sent) {
    const std::span bytes(reinterpret_cast<const uint8_t*>(note.data()), note.size());
    http_.write_stream_chunk(stream_, bytes, last, [sent](auto result) { sent(result.has_value()); });
  }

 private:
  HttpClient http_;
  uint64_t stream_ = 0;
};
// #endregion push-body

// #region download
nv::host::Expected<std::string, nv::host::DirectError> start_download(const HttpClient& http,
                                                                      const std::string& url,
                                                                      const std::string& path) {
  DownloadRequest request{};
  request.url = url;
  request.destPath = path;
  request.conflictPolicy = HttpConflictPolicy::FailIfExists;
  return http.start_download(0, request);
}

/// `keep` receives what `resume_download` needs; store it for as long as the pause lasts.
void pause_download(const HttpClient& http, const std::string& id,
                    std::function<void(std::vector<uint8_t> token)> keep) {
  http.pause_transfer(id, [keep](auto token) {
    if (token.has_value() && token->has_value()) keep(std::move(**token));
  });
}

nv::host::Expected<std::string, nv::host::DirectError> resume_download(const HttpClient& http,
                                                                       const std::string& id,
                                                                       std::vector<uint8_t> token) {
  ResumeTransferRequest request{};
  request.transferId = id;
  request.resumeToken = std::move(token);
  request.conflictPolicy = HttpConflictPolicy::FailIfExists;
  return http.resume_transfer(0, request);
}
// #endregion download

// #region session
HttpSessionConfig account_session() {
  HttpSessionConfig config{};
  config.engine = HttpEngine::HardenedRust;
  config.ssrfPolicy = HttpSsrfPolicy::BlockNonGlobal;
  config.schemePolicy = HttpSchemePolicy::HttpsOnly;
  config.tls.minVersion = HttpTlsVersion::Tls12;
  config.tls.maxVersion = HttpTlsVersion::Tls13;
  config.proxy.value = HttpProxyConfig::Direct{};
  config.cache.policy = HttpCachePolicy::UseProtocol;
  config.cache.memoryCapacityBytes = 4 * 1024 * 1024;
  config.cookies.mode = HttpCookieMode::Ephemeral;
  config.constraints = {.allowsCellular = true, .allowsExpensive = true, .allowsConstrained = true,
                        .waitsForConnectivity = false};
  config.redirectPolicy.value = HttpRedirectPolicy::Follow{.maxHops = 5};
  config.defaultHeaders.push_back({"Accept-Language", "en"});
  return config;
}

void sign_out(const HttpClient& http, uint64_t session) {
  // Cancels what is running and forgets the session's cookies and cache.
  (void)http.close_session(session);
}
// #endregion session

}  // namespace guide

using namespace http_test;

namespace {

const std::string kFile(200'000, 'm');

void answer(int fd) {
  const std::string request = read_request(fd);
  const auto reply = [&](const std::string& status, const std::string& headers, std::string_view body) {
    write_all(fd, "HTTP/1.1 " + status + "\r\nConnection: close\r\n" + headers + "Content-Length: " +
                      std::to_string(body.size()) + "\r\n\r\n");
    write_all(fd, body);
  };
  const auto has = [&](std::string_view text) { return request.find(text) != std::string::npos; };
  const auto range = request.find("Range: bytes=");
  if (has(" /log ")) {
    reply("200 OK", "", kFile);
  } else if (range != std::string::npos) {
    const size_t start = std::stoul(request.substr(range + 13));
    reply("206 Partial Content",
          "ETag: \"1\"\r\nContent-Range: bytes " + std::to_string(start) + "-" +
              std::to_string(kFile.size() - 1) + "/" + std::to_string(kFile.size()) + "\r\n",
          std::string_view(kFile).substr(start));
  } else if (has(" /map ")) {
    write_all(fd, "HTTP/1.1 200 OK\r\nETag: \"1\"\r\nContent-Length: " + std::to_string(kFile.size()) +
                      "\r\n\r\n" + kFile.substr(0, kFile.size() / 2));
    char byte = 0;
    while (::read(fd, &byte, 1) > 0) {
    }
  } else {
    reply("200 OK", has(" /login ") ? "Set-Cookie: sid=1; Path=/\r\n" : "", request);
  }
}

/// A value that another thread delivers.
template <typename T>
class Slot {
 public:
  void set(T value) {
    {
      const std::lock_guard lock(mu_);
      value_ = std::move(value);
    }
    cv_.notify_all();
  }
  T take() {
    std::unique_lock lock(mu_);
    require(cv_.wait_for(lock, std::chrono::seconds(20), [&] { return value_.has_value(); }), "delivered");
    return *std::exchange(value_, std::nullopt);
  }

 private:
  std::mutex mu_;
  std::condition_variable cv_;
  std::optional<T> value_;
};

}  // namespace

int main() {
  const auto live = LiveModule::open();
  if (live == nullptr) {
    std::cout << "SKIP: build `cargo xtask module build http`\n";
    return 0;
  }
  LocalHttpServer server(answer);
  const auto http = live->client();

  Slot<std::string> text;
  Slot<int32_t> status;
  const auto show = [&](std::string body) { text.set(std::move(body)); };
  const auto fail = [&](int32_t code) { status.set(code); };
  guide::load_profile(http, server.url("/profile"), show, fail);
  require(text.take().find("Accept: application/json") != std::string::npos, "quickstart");
  guide::load_profile(http, "file:///etc/hosts", show, fail);
  require(status.take() == NV_MOD_PERMISSION_DENIED, "quickstart reports errors");

  {
    std::string log;
    guide::LogReader reader(
        http, [&](auto part) { log.append(part.begin(), part.end()); }, fail);
    require(reader.open(server.url("/log")), "open");
    require(status.take() == NV_MOD_OK && log == kFile, "read-stream");
    reader.cancel();
  }
  {
    std::string echoed;
    guide::LogReader unused(http, [](auto) {}, [](int32_t) {});
    const auto parts = http.on_stream_chunk(
        [&](const auto& part) { echoed.append(part.chunk.begin(), part.chunk.end()); });
    const auto ends = http.on_stream_closed([&](const auto& end) { status.set(end.status); });
    guide::NoteSender notes(http, server.url("/notes"));
    Slot<bool> sent;
    for (const auto* note : {"one ", "two ", "three"}) {
      notes.send(note, std::string_view(note) == "three", [&](bool ok) { sent.set(ok); });
      require(sent.take(), "push-body");
    }
    require(status.take() == NV_MOD_OK && echoed.ends_with("one two three"), "push-body arrives");
  }
  {
    const auto dir = std::filesystem::temp_directory_path() / ("nv_http_guide_" + std::to_string(::getpid()));
    const auto path = dir / "map.bin";
    std::atomic<bool> started{false};
    const auto progress = http.on_transfer_progress([&](const auto&) { started = true; });
    const auto states = http.on_transfer_state([&](const auto& e) {
      if (e.event.state == nv::hybrid::HttpTransferState::Completed) status.set(0);
    });
    const auto id = guide::start_download(http, server.url("/map"), path.string()).value();
    for (int i = 0; i < 2'000 && !started; ++i) std::this_thread::sleep_for(std::chrono::milliseconds(5));
    Slot<std::vector<uint8_t>> token;
    guide::pause_download(http, id, [&](auto bytes) { token.set(std::move(bytes)); });
    auto kept = token.take();
    require(!std::filesystem::exists(path), "nothing at the destination yet");
    require(guide::resume_download(http, id, std::move(kept)).value() == id, "resume");
    status.take();
    std::ifstream in(path, std::ios::binary);
    require(std::string(std::istreambuf_iterator<char>(in), {}) == kFile, "download");
    std::filesystem::remove_all(dir);
  }
  {
    auto config = guide::account_session();
    config.ssrfPolicy = nv::hybrid::HttpSsrfPolicy::AllowLoopback;
    config.schemePolicy = nv::hybrid::HttpSchemePolicy::HttpAndHttps;
    const uint64_t session = http.create_session(config).value();
    const auto get = [&](const char* path) {
      nv::hybrid::HttpRequest request{};
      request.url = server.url(path);
      const auto response = wait_for<nv::hybrid::HttpResponse>(
          [&](auto done) { return http.send_with_session(session, request, std::move(done)); });
      return response.has_value() ? std::string(response->body.begin(), response->body.end()) : "";
    };
    get("/login");
    const auto seen = get("/me");
    require(seen.find("Cookie: sid=1") != std::string::npos, "session cookie");
    require(seen.find("Accept-Language: en") != std::string::npos, "session header");
    guide::sign_out(http, session);
    require(get("/me").empty(), "closed session");
  }
  std::cout << "http C++ guide passed\n";
  return 0;
}
