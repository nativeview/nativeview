// Unit tests for shared C++20 Video URI/volume/rate validation, throttling, and session table.
#include <nv/video/helpers.hpp>
#include <nv/video/validation.hpp>

#include <cassert>
#include <cmath>
#include <limits>
#include <memory>
#include <string>

namespace {

using namespace nv::video_cxx;

struct DummySession {
  uint32_t session_id = 0u;
  NvSurfaceToken owner{0u, 0u};
};

void test_uri_validation() {
  assert(validate_media_uri("https://example.com/v.mp4") == "https://example.com/v.mp4");
  assert(validate_media_uri("  HTTPS://Example.COM/a.mp4") == "HTTPS://Example.COM/a.mp4");
  assert(validate_media_uri("http://localhost:8080/a.mp4") == "http://localhost:8080/a.mp4");
  assert(validate_media_uri("file:///tmp/demo.mp4") == "file:///tmp/demo.mp4");
  assert(validate_media_uri("FILE:///tmp/demo.mp4") == "FILE:///tmp/demo.mp4");

  const std::string max_ok = "https://a.co/" + std::string(kMaxUriBytes - 13u, 'v');
  assert(max_ok.size() == kMaxUriBytes);
  assert(validate_media_uri(max_ok).has_value());

  const std::string too_long = "https://a.co/" + std::string(kMaxUriBytes - 12u, 'v');
  assert(too_long.size() == kMaxUriBytes + 1u);
  assert(!validate_media_uri(too_long).has_value());

  const char* const rejected[] = {
      "",
      "   ",
      "https://",
      "https:///no-host.mp4",
      "https://?q",
      "https://#f",
      "http://",
      "http:///no-host",
      "file://",
      "file:///tmp/my video.mp4",
      "https://example.com/v.mp4 ",
      "blob:https://example.com/123",
      "javascript:alert(1)",
      "JAVASCRIPT:alert(1)",
      "data:video/mp4;base64,AAAA",
      "about:blank",
      "//evil.example/v.mp4",
      "\thttps://example.com/v.mp4",
      "\nhttps://example.com/v.mp4",
      "https://example.com/v.mp4\r\n",
      "https://example.com/v.mp4\x01",
      "https://example.com/v.mp4\x7f",
  };
  for (const char* bad : rejected) {
    assert(!is_safe_media_uri(bad));
  }
  const std::string with_nul("https://a\0b.mp4", 15u);
  assert(!is_safe_media_uri(with_nul));
}

void test_volume_rate_and_time_clamping() {
  assert(validate_volume(0.5f) == 0.5f);
  assert(validate_volume(-2.0f) == 0.0f);
  assert(validate_volume(3.5f) == 1.0f);
  assert(!validate_volume(std::numeric_limits<float>::quiet_NaN()).has_value());
  assert(!validate_volume(std::numeric_limits<float>::infinity()).has_value());
  assert(!validate_volume(-std::numeric_limits<float>::infinity()).has_value());

  assert(validate_playback_rate(1.0f) == 1.0f);
  assert(validate_playback_rate(0.01f) == kMinPlaybackRate);
  assert(validate_playback_rate(32.0f) == kMaxPlaybackRate);
  assert(!validate_playback_rate(0.0f).has_value());
  assert(!validate_playback_rate(-1.0f).has_value());
  assert(!validate_playback_rate(std::numeric_limits<float>::quiet_NaN()).has_value());
  assert(!validate_playback_rate(std::numeric_limits<float>::infinity()).has_value());

  assert(seconds_to_clamped_ms(-1.0) == 0u);
  assert(seconds_to_clamped_ms(std::nan("")) == 0u);
  assert(seconds_to_clamped_ms(2.5) == 2500u);
  assert(seconds_to_clamped_ms(1e30) == std::numeric_limits<uint64_t>::max());

  assert(ns_to_clamped_ms(-100) == 0u);
  assert(ns_to_clamped_ms(2500000000LL) == 2500u);
  assert(hns_to_clamped_ms(-100) == 0u);
  assert(hns_to_clamped_ms(25000000LL) == 2500u);
  assert(ms_to_clamped_hns(2500u) == 25000000LL);
  assert(ms_to_clamped_ns(2500u) == 2500000000LL);
  assert(ms_to_clamped_hns(std::numeric_limits<uint64_t>::max()) ==
         std::numeric_limits<int64_t>::max());
  assert(ms_to_clamped_ns(std::numeric_limits<uint64_t>::max()) ==
         std::numeric_limits<int64_t>::max());
}

void test_throttle_and_config() {
  ProgressThrottle throttle{};
  assert(!throttle.enabled());
  assert(!throttle.should_emit(1000u));

  throttle.set_interval(250u);
  assert(throttle.enabled());
  assert(throttle.should_emit(1000u));
  assert(!throttle.should_emit(1100u));
  assert(!throttle.should_emit(1249u));
  assert(throttle.should_emit(1250u));

  throttle.set_interval(0u);
  assert(!throttle.enabled());
  assert(!throttle.should_emit(5000u));

  nv::hybrid::VideoPlayerConfig cfg{};
  cfg.sourceUri = "https://example.com/movie.mp4";
  cfg.volume = 1.5f;
  cfg.playbackRate = 0.01f;
  cfg.muted = true;
  cfg.looping = true;
  const auto vc = validate_config_or_throw(cfg);
  assert(vc.source_uri == "https://example.com/movie.mp4");
  assert(vc.volume == 1.0f);
  assert(vc.playback_rate == kMinPlaybackRate);

  const auto snap = make_initial_snapshot(cfg, vc.volume, vc.playback_rate);
  assert(snap.state == nv::hybrid::VideoPlaybackState::Loading);
  assert(snap.muted && snap.looping);
  assert(!make_unsupported_capabilities().supported);
  assert(make_supported_capabilities().supported);
}

void test_session_table_scoping() {
  SessionTable<DummySession> table;
  const NvSurfaceToken s1{1u, 1u};
  const NvSurfaceToken s2{2u, 1u};

  const uint32_t id1 = table.insert(s1, std::make_shared<DummySession>());
  const uint32_t id2 = table.insert(s2, std::make_shared<DummySession>());
  assert(table.count() == 2u);
  assert(table.find_for_surface(s1, id1) != nullptr);
  assert(table.find_for_surface(s2, id1) == nullptr);
  assert(table.take_by_surface(s1).size() == 1u);
  assert(table.count() == 1u);
  assert(table.find_for_surface(s2, id2) != nullptr);
  assert(table.take_all().size() == 1u);
  assert(table.count() == 0u);
}

}  // namespace

int main() {
  test_uri_validation();
  test_volume_rate_and_time_clamping();
  test_throttle_and_config();
  test_session_table_scoping();
  return 0;
}
