// Unit tests for standalone `nv::lottie_cxx::LottiePlayer`: asset validation, playback modes,
// scrubbing, reduced motion, 0 Hz idle via `is_active()`, `on_complete` callback, and frame eval.

#include <nv/lottie/player.hpp>

#include <cmath>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <iostream>
#include <vector>

namespace {

void require(bool cond, const char* msg) {
  if (!cond) {
    std::cerr << "FAIL: " << msg << "\n";
    std::abort();
  }
}

uint32_t f32_bits(float f) noexcept {
  uint32_t u = 0;
  std::memcpy(&u, &f, sizeof(uint32_t));
  return u;
}

// Builds a minimal valid canonical flat `nv.res.lottie` byte buffer containing one solid layer
// spanning [0, 60] at 60 fps (1 second) on a 100x100 canvas.
std::vector<uint8_t> make_solid_asset(uint64_t hash = 0x1122334455667788ULL,
                                      float fps = 60.0f, float in_f = 0.0f,
                                      float out_f = 60.0f) {
  std::vector<uint32_t> words;
  words.reserve(NV_LOTTIE_HEADER_WORDS + NV_LOTTIE_COMP_WORDS + NV_LOTTIE_LAYER_WORDS);

  // Header (16 words)
  words.push_back(NV_LOTTIE_ASSET_MAGIC);
  words.push_back(NV_LOTTIE_ASSET_VERSION);
  words.push_back(static_cast<uint32_t>(hash & 0xFFFFFFFFu));
  words.push_back(static_cast<uint32_t>(hash >> 32));
  words.push_back(f32_bits(100.0f));  // width
  words.push_back(f32_bits(100.0f));  // height
  words.push_back(f32_bits(fps));     // fps
  words.push_back(f32_bits(in_f));    // in_frame
  words.push_back(f32_bits(out_f));   // out_frame
  words.push_back(1u);                // layer_count
  words.push_back(0u);                // shape_count
  words.push_back(0u);                // track_count
  words.push_back(0u);                // keyframe_count
  words.push_back(0u);                // path_kf_count
  words.push_back(0u);                // float_count
  words.push_back(1u);                // comp_count

  // Comp 0 (2 words): first_layer=0, layer_count=1
  words.push_back(0u);
  words.push_back(1u);

  // Layer 0 (16 words): SOLID layer with RGBA(255, 64, 32, 255), 100x100
  words.push_back(NV_LOTTIE_LAYER_SOLID);  // 0: kind
  words.push_back(NV_LOTTIE_NONE_INDEX);   // 1: parent
  words.push_back(f32_bits(in_f));         // 2: ip
  words.push_back(f32_bits(out_f));        // 3: op
  words.push_back(f32_bits(0.0f));         // 4: st
  words.push_back(NV_LOTTIE_NONE_INDEX);   // 5: anchor
  words.push_back(NV_LOTTIE_NONE_INDEX);   // 6: position
  words.push_back(NV_LOTTIE_NONE_INDEX);   // 7: scale
  words.push_back(NV_LOTTIE_NONE_INDEX);   // 8: rotation
  words.push_back(NV_LOTTIE_NONE_INDEX);   // 9: opacity
  words.push_back(0u);                     // 10: aux0
  words.push_back(0xFF2040FFu);            // 11: solid rgba (r=0xFF, g=0x40, b=0x20, a=0xFF)
  words.push_back(f32_bits(100.0f));       // 12: solid width
  words.push_back(f32_bits(100.0f));       // 13: solid height
  words.push_back(f32_bits(1.0f));         // 14: stretch
  words.push_back(0u);                     // 15: flags
  words.push_back(0u);                     // 16: reserved
  words.push_back(0u);                     // 17: reserved

  std::vector<uint8_t> bytes(words.size() * 4u);
  std::memcpy(bytes.data(), words.data(), bytes.size());
  return bytes;
}

void test_asset_validation() {
  nv::lottie_cxx::LottiePlayer player;
  require(!player.valid(), "empty player is invalid");
  require(!player.is_active(), "empty player is 0 Hz idle");

  const std::vector<uint8_t> bad = {1, 2, 3, 4};
  require(!player.set_asset(bad), "short buffer rejected");
  require(!player.valid() && !player.is_active(), "still invalid after bad asset");

  const auto bytes = make_solid_asset();
  require(player.set_asset(bytes), "valid flat asset accepted");
  require(player.valid(), "player is valid");
  require(player.is_active(), "default playing+loop player is active");
  require(player.header().width == 100.0f && player.header().height == 100.0f, "header dimensions");

  player.clear_asset();
  require(!player.valid() && !player.is_active(), "clear_asset resets to invalid + idle");
}

void test_playback_and_eval() {
  nv::lottie_cxx::LottiePlayer player;
  require(player.set_asset(make_solid_asset()), "load asset");

  const auto st0 = player.step_dt(0.0f);
  require(st0.active && !st0.completed && std::fabs(st0.frame - 0.0f) < 1e-4f, "initial frame 0");
  require(player.commands().size() == 1u, "solid layer produces 1 draw command");
  const auto& cmd = player.commands()[0];
  require(!cmd.is_stroke && cmd.r == 0xFFu && cmd.g == 0x40u && cmd.b == 0x20u && cmd.a == 0xFFu,
          "solid fill color");
  require(!player.path_cmds_for(cmd).empty(), "solid fill has path commands");

  // Step 50ms -> 3 frames at 60 fps
  const auto st1 = player.step_dt(0.05f);
  require(st1.active && std::fabs(st1.frame - 3.0f) < 1e-3f, "advanced 3 frames");
}

void test_scrub_and_zero_hz_idle() {
  nv::lottie_cxx::LottiePlayer player;
  require(player.set_asset(make_solid_asset()), "load asset");

  // Scrubbing forces 0 Hz idle
  player.set_progress(0.5f);
  require(!player.is_active(), "scrubbed player is 0 Hz idle");
  const auto st = player.step_dt(0.1f);
  require(!st.active && std::fabs(st.frame - 30.0f) < 1e-3f, "scrub 0.5 -> frame 30");

  // Disable scrub, pause -> still 0 Hz idle
  player.set_progress(-1.0f);
  player.set_playing(false);
  require(!player.is_active(), "paused player is 0 Hz idle");

  // Speed 0 -> 0 Hz idle
  player.set_playing(true);
  player.set_speed(0.0f);
  require(!player.is_active(), "speed=0 player is 0 Hz idle");

  // Reduced motion -> poster frame + 0 Hz idle
  player.set_speed(1.0f);
  player.set_reduced_motion(true, 12.0f);
  require(!player.is_active(), "reduced motion player is 0 Hz idle");
  const auto rm = player.step_dt(0.1f);
  require(!rm.active && std::fabs(rm.frame - 12.0f) < 1e-3f, "reduced motion frame 12");
}

void test_once_completion_callback_and_replay() {
  nv::lottie_cxx::LottiePlayer player;
  require(player.set_asset(make_solid_asset()), "load asset");
  player.set_loop_mode(NV_LOTTIE_LOOP_MODE_ONCE);
  player.set_segment(0.0f, 6.0f);  // 0.1s at 60 fps

  int completions = 0;
  player.set_on_complete([&] { ++completions; });

  // Step 50ms (3 frames) -> active, not completed
  const auto s1 = player.step_dt(0.05f);
  require(s1.active && !s1.completed && completions == 0, "mid-segment active");
  require(player.is_active(), "still active before end");

  // Step 60ms (3.6 frames -> clamps to 6.0) -> completes once, goes 0 Hz idle
  const auto s2 = player.step_dt(0.06f);
  require(!s2.active && s2.completed && std::fabs(s2.frame - 6.0f) < 1e-3f, "completed at frame 6");
  require(completions == 1, "on_complete fired once");
  require(!player.is_active(), "0 Hz idle after ONCE completion");

  // Stepping again must not re-fire completion
  const auto s3 = player.step_dt(0.05f);
  require(!s3.active && !s3.completed && completions == 1, "no duplicate on_complete");

  // Replay restarts playback and becomes active again
  player.replay();
  require(player.is_active(), "active again after replay()");
  const auto s4 = player.step_dt(0.05f);
  require(s4.active && !s4.completed && std::fabs(s4.frame - 3.0f) < 1e-3f, "replayed from 0");
}

}  // namespace

int main() {
  test_asset_validation();
  test_playback_and_eval();
  test_scrub_and_zero_hz_idle();
  test_once_completion_callback_and_replay();
  std::cout << "nv_lottie_player_test passed.\n";
  return 0;
}
