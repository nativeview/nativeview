// `path.h` + `file.hpp`: the shared policy vectors and every desktop read edge case.
#include <nv/assets/file.hpp>

#include <cstdio>
#include <fstream>
#include <initializer_list>
#include <string>
#include <vector>

#if defined(_WIN32)
#include <process.h>
#else
#include <sys/stat.h>
#include <sys/types.h>
#endif

namespace {

#if defined(_WIN32)
int pid() { return ::_getpid(); }
#else
int pid() { return static_cast<int>(::getpid()); }
#endif

int g_failures = 0;

#define CHECK(cond)                                                          \
  do {                                                                       \
    if (!(cond)) {                                                           \
      std::fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond);   \
      ++g_failures;                                                          \
    }                                                                        \
  } while (false)

namespace fs = std::filesystem;
using nv::assets::read_in_root;

void write_file(const fs::path& p, size_t n, char fill = 'x') {
  std::ofstream(p, std::ios::binary) << std::string(n, fill);
}

std::string outcome(const std::string& rel) {
  std::vector<char> out(rel.size() + 1u, '\0');
  switch (nv_asset_decode_relative(rel.data(), rel.size(), out.data(), out.size())) {
    case NV_ASSET_OK: return "ok:" + std::string(out.data());
    case NV_ASSET_INVALID_URI: return "invalid_uri";
    case NV_ASSET_INVALID_ENCODING: return "invalid_encoding";
    case NV_ASSET_PATH_TRAVERSAL: return "traversal";
    default: return "unexpected";
  }
}

void shared_policy_vectors() {
  std::ifstream in(NV_ASSET_FIXTURE, std::ios::binary);
  CHECK(in.good());
  std::string line;
  int checked = 0;
  while (std::getline(in, line)) {
    if (!line.empty() && line.back() == '\r') line.pop_back();
    if (line.empty() || line[0] == '#') continue;
    const size_t tab = line.find('\t');
    CHECK(tab != std::string::npos);
    const std::string rel = line.substr(0u, tab), expected = line.substr(tab + 1u);
    const std::string actual = outcome(rel);
    if (actual != expected) std::fprintf(stderr, "rel '%s': want %s got %s\n", rel.c_str(), expected.c_str(), actual.c_str());
    CHECK(actual == expected);
    ++checked;
  }
  CHECK(checked >= 30);
}

/// Expands the fixture's `\u{HEX}` code-point escapes to UTF-8.
std::string unescape(const std::string& s) {
  std::string out;
  for (size_t i = 0; i < s.size();) {
    if (s.compare(i, 3, "\\u{") != 0) {
      out += s[i++];
      continue;
    }
    const size_t end = s.find('}', i);
    const unsigned long cp = std::stoul(s.substr(i + 3u, end - i - 3u), nullptr, 16);
    if (cp < 0x80u) {
      out += static_cast<char>(cp);
    } else if (cp < 0x800u) {
      out += static_cast<char>(0xC0u | (cp >> 6));
      out += static_cast<char>(0x80u | (cp & 0x3Fu));
    } else {
      out += static_cast<char>(0xE0u | (cp >> 12));
      out += static_cast<char>(0x80u | ((cp >> 6) & 0x3Fu));
      out += static_cast<char>(0x80u | (cp & 0x3Fu));
    }
    i = end + 1u;
  }
  return out;
}

void shared_scheme_vectors() {
  std::ifstream in(NV_ASSET_URI_FIXTURE, std::ios::binary);
  CHECK(in.good());
  std::string line;
  int checked = 0;
  while (std::getline(in, line)) {
    if (!line.empty() && line.back() == '\r') line.pop_back();
    if (!line.empty() && line[0] == '#') continue;
    const size_t tab = line.find('\t');
    CHECK(tab != std::string::npos);
    const std::string uri = unescape(line.substr(0u, tab)), expected = unescape(line.substr(tab + 1u));
    size_t n = 0u;
    const char* payload = nv_asset_strip_scheme(uri.data(), uri.size(), &n);
    const std::string actual = payload ? std::string(payload, n) : "none";
    if (actual != expected) std::fprintf(stderr, "uri '%s': want '%s' got '%s'\n", uri.c_str(), expected.c_str(), actual.c_str());
    CHECK(actual == expected);
    ++checked;
  }
  CHECK(checked >= 18);
}

void reads_and_rejects(const fs::path& tmp) {
  const fs::path root = tmp / "root";
  fs::create_directories(root / "icons");
  write_file(root / "icons" / "mark.bin", 5u, 'm');
  write_file(root / "a b.bin", 2u, 's');
  write_file(tmp / "secret.bin", 3u, 'z');

  auto ok = read_in_root(root, "asset://icons/mark.bin");
  CHECK(ok.ok() && ok.bytes == std::vector<uint8_t>(5u, 'm'));
  CHECK(read_in_root(root, "  ASSET://icons/mark.bin\n").ok());
  CHECK(read_in_root(root, "asset://a%20b.bin").bytes.size() == 2u);
  for (const char* other : {"file:///etc/passwd", "assets://a", "asset:/a", "", "https://x/a.png"}) {
    CHECK(read_in_root(root, other).status == NV_ASSET_NOT_HANDLED);
  }
  for (const char* uri : {"asset://../secret.bin", "asset://icons/../../secret.bin", "asset:///etc/passwd",
                          "asset://%2Fetc%2Fpasswd", "asset://icons\\mark.bin", "asset://icons%5Cmark.bin",
                          "asset://%2e%2e/secret.bin", "asset://%2E%2E%2Fsecret.bin", "asset://mark%00.bin",
                          "asset://C:/Windows/win.ini"}) {
    CHECK(read_in_root(root, uri).status == NV_ASSET_PATH_TRAVERSAL);
  }
  for (const char* uri : {"asset://", "asset://icons//mark.bin", "asset://%zz", "asset://a%"}) {
    CHECK(read_in_root(root, uri).status == NV_ASSET_INVALID_URI);
  }
  CHECK(read_in_root(root, "asset://%ff.bin").status == NV_ASSET_INVALID_ENCODING);
  CHECK(read_in_root(root, "asset://missing.bin").status == NV_ASSET_NOT_FOUND);
  CHECK(read_in_root(root, "asset://missing/dir/x.bin").status == NV_ASSET_NOT_FOUND);
  CHECK(read_in_root(tmp / "no-such-root", "asset://icons/mark.bin").status == NV_ASSET_NOT_FOUND);
  CHECK(read_in_root(tmp / "no-such-root", "asset://../x").status == NV_ASSET_PATH_TRAVERSAL);
  CHECK(read_in_root(fs::path(), "asset://icons/mark.bin").status == NV_ASSET_NOT_FOUND);
  CHECK(read_in_root(root, "asset://icons").status == NV_ASSET_NOT_REGULAR_FILE);
#if !defined(_WIN32)
  CHECK(::mkfifo((root / "pipe").c_str(), 0600) == 0);
  CHECK(read_in_root(root, "asset://pipe").status == NV_ASSET_NOT_REGULAR_FILE);  // returns, never blocks
#endif
}

void symlinks_stay_inside(const fs::path& tmp) {
  const fs::path root = tmp / "root";
  write_file(root / "icons" / "real.bin", 4u, 'r');
  fs::create_directories(tmp / "root-evil");
  write_file(tmp / "root-evil" / "x.bin", 1u);
  std::error_code ec;
  fs::create_symlink(tmp / "secret.bin", root / "escape.bin", ec);
  if (ec) {
    std::fprintf(stderr, "note: symlinks unavailable (%s); skipping symlink cases\n", ec.message().c_str());
    return;
  }
  fs::create_directory_symlink(tmp, root / "up", ec);
  fs::create_symlink(root / "icons" / "real.bin", root / "alias.bin", ec);
  fs::create_symlink(tmp / "root-evil" / "x.bin", root / "prefix.bin", ec);
  fs::create_directory_symlink(root, tmp / "linked-root", ec);
  CHECK(!ec);
  CHECK(read_in_root(root, "asset://escape.bin").status == NV_ASSET_PATH_TRAVERSAL);
  CHECK(read_in_root(root, "asset://up/secret.bin").status == NV_ASSET_PATH_TRAVERSAL);
  CHECK(read_in_root(root, "asset://prefix.bin").status == NV_ASSET_PATH_TRAVERSAL);
  CHECK(read_in_root(root, "asset://alias.bin").bytes == std::vector<uint8_t>(4u, 'r'));
  CHECK(read_in_root(tmp / "linked-root", "asset://icons/real.bin").ok());
}

void byte_cap(const fs::path& tmp) {
  const fs::path root = tmp / "root";
  write_file(root / "exact.bin", 32u);
  write_file(root / "big.bin", 33u);
  write_file(root / "empty.bin", 0u);
  CHECK(read_in_root(root, "asset://exact.bin", 32u).bytes.size() == 32u);
  CHECK(read_in_root(root, "asset://empty.bin", 0u).ok());
  const auto big = read_in_root(root, "asset://big.bin", 32u);
  CHECK(big.status == NV_ASSET_TOO_LARGE && big.size == 33u && big.bytes.empty());
  CHECK(read_in_root(root, "asset://exact.bin", 0u).status == NV_ASSET_TOO_LARGE);
  CHECK(NV_ASSET_DEFAULT_MAX_BYTES == 32u * 1024u * 1024u);
}

void default_root_is_executable_assets(const char* argv0) {
  const fs::path dir = nv::assets::executable_dir();
  CHECK(!dir.empty() && fs::exists(dir / fs::path(argv0).filename()));
  CHECK(nv::assets::default_root() == dir / "assets");
  const fs::path assets = dir / "assets";
  const bool created = fs::create_directories(assets);
  const fs::path file = assets / ("nv_asset_file_test_" + std::to_string(pid()) + ".bin");
  write_file(file, 6u, 'd');
  const auto hit = nv::assets::read("asset://" + file.filename().string());
  CHECK(hit.ok() && hit.bytes.size() == 6u);
  fs::remove(file);
  if (created) fs::remove(assets);
}

}  // namespace

int main(int, char** argv) {
  const fs::path tmp = fs::temp_directory_path() / ("nv_asset_file_test_" + std::to_string(pid()));
  fs::remove_all(tmp);
  fs::create_directories(tmp);
  shared_policy_vectors();
  shared_scheme_vectors();
  reads_and_rejects(tmp);
  symlinks_stay_inside(tmp);
  byte_cap(tmp);
  default_root_is_executable_assets(argv[0]);
  fs::remove_all(tmp);
  if (g_failures > 0) {
    std::fprintf(stderr, "asset_file_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("asset_file_test: OK\n");
  return 0;
}
