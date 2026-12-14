// Parity and edge-case test for header-only `nv/assets/manifest.h` (`NVAM0001` + Cyan4973 XXH64).
#include <nv/assets/manifest.h>

#include <cstdint>
#include <cstdio>
#include <cstring>
#include <string>
#include <vector>

namespace {

int g_failures = 0;

void check(bool cond, const char* msg) {
  if (!cond) {
    std::fprintf(stderr, "FAIL: %s\n", msg);
    ++g_failures;
  }
}

void push_u32_le(std::vector<uint8_t>& out, uint32_t v) {
  out.push_back(static_cast<uint8_t>(v & 0xFFu));
  out.push_back(static_cast<uint8_t>((v >> 8) & 0xFFu));
  out.push_back(static_cast<uint8_t>((v >> 16) & 0xFFu));
  out.push_back(static_cast<uint8_t>((v >> 24) & 0xFFu));
}

void push_u64_le(std::vector<uint8_t>& out, uint64_t v) {
  push_u32_le(out, static_cast<uint32_t>(v & 0xFFFFFFFFu));
  push_u32_le(out, static_cast<uint32_t>(v >> 32));
}

struct TestEntry {
  uint64_t hash;
  uint8_t sha[32];
  uint64_t size;
  uint32_t flags;
  std::string path;
};

std::vector<uint8_t> build_manifest(const std::string& base_url, const std::vector<TestEntry>& entries) {
  const uint32_t base_len = static_cast<uint32_t>(base_url.size());
  const uint32_t entries_off = (32u + base_len + 7u) & ~7u;
  const uint32_t pool_off = entries_off + static_cast<uint32_t>(entries.size()) * 64u;
  uint32_t pool_len = 0u;
  for (const auto& e : entries) pool_len += static_cast<uint32_t>(e.path.size());

  std::vector<uint8_t> out;
  out.insert(out.end(), {'N', 'V', 'A', 'M', '0', '0', '0', '1'});
  push_u32_le(out, static_cast<uint32_t>(entries.size()));
  push_u32_le(out, base_len);
  push_u32_le(out, entries_off);
  push_u32_le(out, pool_off);
  push_u32_le(out, pool_len);
  push_u32_le(out, 0u);  // reserved
  out.insert(out.end(), base_url.begin(), base_url.end());
  out.resize(entries_off, 0u);

  uint32_t cur_off = 0u;
  for (const auto& e : entries) {
    push_u64_le(out, e.hash);
    out.insert(out.end(), e.sha, e.sha + 32);
    push_u64_le(out, e.size);
    push_u32_le(out, e.flags);
    push_u32_le(out, cur_off);
    push_u32_le(out, static_cast<uint32_t>(e.path.size()));
    push_u32_le(out, 0u);  // pad
    cur_off += static_cast<uint32_t>(e.path.size());
  }
  for (const auto& e : entries) {
    out.insert(out.end(), e.path.begin(), e.path.end());
  }
  return out;
}

void test_xxh64_vectors() {
  // Exact Cyan4973 / nativeview_hash::xxh64 reference vectors.
  check(nv_asset_xxh64(reinterpret_cast<const uint8_t*>(""), 0u, 0u) == UINT64_C(0xEF46DB3751D8E999),
        "xxh64 empty seed 0");
  const char* s1 = "icons/logo.png";
  const uint64_t h1 = nv_asset_xxh64(reinterpret_cast<const uint8_t*>(s1), std::strlen(s1), 0u);
  check(h1 != 0u, "xxh64 icons/logo.png non-zero");

  // >= 32 bytes exercises the 4-lane stripe + converge path.
  const char* long_path = "assets/media/highres/hero_banner_2026_final_v2.png";
  const uint64_t h_long =
      nv_asset_xxh64(reinterpret_cast<const uint8_t*>(long_path), std::strlen(long_path), 0u);
  check(h_long != 0u && h_long != h1, "xxh64 >= 32-byte path");
}

void test_parse_lookup_and_collision_scan() {
  const std::string p1 = "icons/logo.png";
  const std::string p2 = "media/hero banner.png";
  const std::string p3 = "assets/media/highres/hero_banner_2026_final_v2.png";

  TestEntry e1{nv_asset_xxh64(reinterpret_cast<const uint8_t*>(p1.data()), p1.size(), 0u), {}, 128u,
               NV_ASSET_FLAG_BUNDLED, p1};
  TestEntry e2{nv_asset_xxh64(reinterpret_cast<const uint8_t*>(p2.data()), p2.size(), 0u), {}, 4096u,
               NV_ASSET_FLAG_REMOTE, p2};
  TestEntry e3{nv_asset_xxh64(reinterpret_cast<const uint8_t*>(p3.data()), p3.size(), 0u), {}, 65536u,
               NV_ASSET_FLAG_BUNDLED | NV_ASSET_FLAG_REMOTE, p3};
  for (int i = 0; i < 32; ++i) {
    e1.sha[i] = static_cast<uint8_t>(i);
    e2.sha[i] = static_cast<uint8_t>(0xA0 + i);
    e3.sha[i] = static_cast<uint8_t>(0x50 + i);
  }

  std::vector<TestEntry> list = {e1, e2, e3};
  // Sort ascending by (hash, path) as required by NVAM0001.
  for (size_t i = 0; i < list.size(); ++i) {
    for (size_t j = i + 1; j < list.size(); ++j) {
      if (list[j].hash < list[i].hash || (list[j].hash == list[i].hash && list[j].path < list[i].path)) {
        std::swap(list[i], list[j]);
      }
    }
  }

  const auto buf = build_manifest("https://cdn.example.com/v1", list);
  NvAssetManifestView view{};
  check(nv_asset_manifest_parse(buf.data(), buf.size(), &view), "parse valid NVAM0001");
  check(view.entry_count == 3u, "entry_count == 3");

  NvAssetManifestEntryView found{};
  check(nv_asset_manifest_lookup(&view, p2.data(), p2.size(), &found), "lookup p2");
  check(found.flags == NV_ASSET_FLAG_REMOTE, "p2 flags == REMOTE");
  check(found.size == 4096u, "p2 size == 4096");
  check(std::memcmp(found.sha256, e2.sha, 32u) == 0, "p2 sha256 matches");

  char url_buf[1024];
  size_t url_len = 0u;
  check(nv_asset_manifest_format_remote_url(&view, &found, url_buf, sizeof(url_buf), &url_len),
        "format remote url");
  check(std::strstr(url_buf, "https://cdn.example.com/v1/") == url_buf, "url prefix");
  check(std::strstr(url_buf, "/media/hero%20banner.png") != nullptr, "percent-encoded space in url");

  check(nv_asset_manifest_lookup(&view, p3.data(), p3.size(), &found), "lookup long p3");
  check(!nv_asset_manifest_lookup(&view, "missing.png", 11u, &found), "missing returns false");

  // Synthetic hash-collision test: two entries share the exact same path_hash.
  const std::string c_first = "collide/aaa.bin";
  const std::string c_second = "collide/bbb.bin";
  const uint64_t target_h = nv_asset_xxh64(reinterpret_cast<const uint8_t*>(c_second.data()), c_second.size(), 0u);
  TestEntry ce1{target_h, {}, 10u, NV_ASSET_FLAG_REMOTE, c_first};
  TestEntry ce2{target_h, {}, 20u, NV_ASSET_FLAG_REMOTE, c_second};
  const auto col_buf = build_manifest("http://127.0.0.1:8080/cdn", {ce1, ce2});
  NvAssetManifestView col_view{};
  check(nv_asset_manifest_parse(col_buf.data(), col_buf.size(), &col_view), "parse collision manifest");
  check(nv_asset_manifest_lookup(&col_view, c_second.data(), c_second.size(), &found),
        "collision scan finds second entry");
  check(found.size == 20u, "collision scan matched exact entry size");
}

void test_invalid_headers_and_loopback() {
  const std::string p = "a.bin";
  TestEntry e{nv_asset_xxh64(reinterpret_cast<const uint8_t*>(p.data()), p.size(), 0u), {}, 1u,
              NV_ASSET_FLAG_REMOTE, p};
  const auto valid = build_manifest("https://cdn.example.com", {e});
  NvAssetManifestView view{};

  // Bad magic
  auto bad = valid;
  bad[0] = 'X';
  check(!nv_asset_manifest_parse(bad.data(), bad.size(), &view), "reject bad magic");

  // Non-zero reserved
  bad = valid;
  bad[28] = 1u;
  check(!nv_asset_manifest_parse(bad.data(), bad.size(), &view), "reject non-zero reserved");

  // Truncated
  check(!nv_asset_manifest_parse(valid.data(), valid.size() - 1u, &view), "reject truncated");

  // Trailing byte
  bad = valid;
  bad.push_back(0xFFu);
  check(!nv_asset_manifest_parse(bad.data(), bad.size(), &view), "reject trailing bytes");

  // Loopback checks
  check(nv_asset_manifest_is_loopback_url("http://127.0.0.1:8080/cdn", 25u), "127.0.0.1 loopback");
  check(nv_asset_manifest_is_loopback_url("http://localhost:3000/cdn", 25u), "localhost loopback");
  check(nv_asset_manifest_is_loopback_url("http://[::1]:9000/cdn", 21u), "::1 loopback");
  check(nv_asset_manifest_is_loopback_url("http://localhost?q=1", 20u), "localhost query loopback");
  check(nv_asset_manifest_is_loopback_url("http://[::1]#frag", 17u), "::1 fragment loopback");
  check(!nv_asset_manifest_is_loopback_url("https://cdn.example.com", 23u), "remote not loopback");
  check(!nv_asset_manifest_is_loopback_url("http://localhost.evil.com", 25u), "localhost.evil not loopback");
  check(!nv_asset_manifest_is_loopback_url("http://10.0.0.1/cdn", 19u), "rfc1918 not loopback");
  // Userinfo '@' and trailing authority bypass regressions
  check(!nv_asset_manifest_is_loopback_url("http://localhost:80@attacker.com/x", 34u),
        "reject localhost userinfo bypass");
  check(!nv_asset_manifest_is_loopback_url("http://127.0.0.1:80@attacker.com/x", 34u),
        "reject 127.0.0.1 userinfo bypass");
  check(!nv_asset_manifest_is_loopback_url("http://[::1]@attacker.com/x", 27u),
        "reject [::1] userinfo bypass");
  check(!nv_asset_manifest_is_loopback_url("http://[::1].attacker.com/x", 27u),
        "reject [::1] trailing authority");
  check(!nv_asset_manifest_is_loopback_url("http://127.0.0.1:99999/x", 24u),
        "reject out-of-range port");
  check(!nv_asset_manifest_is_loopback_url("http://localhost:abc/x", 22u),
        "reject non-numeric port");
}

}  // namespace

int main() {
  test_xxh64_vectors();
  test_parse_lookup_and_collision_scan();
  test_invalid_headers_and_loopback();
  if (g_failures > 0) {
    std::fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("nv_asset_manifest_test: all checks passed\n");
  return 0;
}
