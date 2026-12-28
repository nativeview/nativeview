// Unit tests for standalone `nv::lottie_cxx::LottiePlayer` & `LottieEvaluator` (`NVLT` v2):
// asset validation, playback modes, scrubbing, reduced motion, 0 Hz idle, `on_complete`,
// named markers, `NVLS` property slots, tint/inherited text color, RTL mirroring, stroke dashes,
// linear/radial gradients with focal points, and alpha/inverted-alpha track mattes.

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

std::vector<uint8_t> words_to_bytes(const std::vector<uint32_t>& words) {
  std::vector<uint8_t> bytes(words.size() * 4u);
  if (!words.empty()) std::memcpy(bytes.data(), words.data(), bytes.size());
  return bytes;
}

// Helper assembling canonical flat `NVLT` v2 words from section tables.
struct AssetBuilder {
  uint64_t hash = 0x1122334455667788ULL;
  float width = 100.0f, height = 100.0f, fps = 60.0f, in_f = 0.0f, out_f = 60.0f;
  std::vector<uint32_t> comps, layers, shapes, tracks, kfs, path_kfs, markers, slots, grads, dashes;
  std::vector<uint32_t> floats;

  uint32_t add_floats(std::initializer_list<float> vals) {
    const auto off = static_cast<uint32_t>(floats.size());
    for (float v : vals) floats.push_back(f32_bits(v));
    return off;
  }

  uint32_t add_static_track(std::initializer_list<float> vals,
                            uint32_t slot_idx = NV_LOTTIE_NONE_INDEX) {
    const auto tid = static_cast<uint32_t>(tracks.size() / NV_LOTTIE_TRACK_WORDS);
    const uint32_t foff = add_floats(vals);
    tracks.push_back(static_cast<uint32_t>(vals.size()));
    tracks.push_back(foff);
    tracks.push_back(0u);
    tracks.push_back(slot_idx);
    return tid;
  }

  uint32_t add_slot(uint64_t key, uint32_t kind, uint32_t default_track) {
    const auto sid = static_cast<uint32_t>(slots.size() / NV_LOTTIE_SLOT_WORDS);
    slots.push_back(static_cast<uint32_t>(key & 0xFFFFFFFFu));
    slots.push_back(static_cast<uint32_t>(key >> 32));
    slots.push_back(kind);
    slots.push_back(default_track);
    return sid;
  }

  void add_marker(uint64_t key, float time, float dur) {
    markers.push_back(static_cast<uint32_t>(key & 0xFFFFFFFFu));
    markers.push_back(static_cast<uint32_t>(key >> 32));
    markers.push_back(f32_bits(time));
    markers.push_back(f32_bits(dur));
  }

  uint32_t add_gradient(std::initializer_list<float> flat_stops, uint32_t stop_count) {
    const auto gid = static_cast<uint32_t>(grads.size() / NV_LOTTIE_GRADIENT_WORDS);
    const uint32_t foff = add_floats(flat_stops);
    grads.push_back(stop_count);
    grads.push_back(foff);
    grads.push_back(0u);
    grads.push_back(0u);
    return gid;
  }

  uint32_t add_dash(uint32_t kind, uint32_t track_id) {
    const auto did = static_cast<uint32_t>(dashes.size() / NV_LOTTIE_DASH_WORDS);
    dashes.push_back(kind);
    dashes.push_back(track_id);
    return did;
  }

  void add_shape(std::initializer_list<uint32_t> rec) {
    require(rec.size() == NV_LOTTIE_SHAPE_WORDS, "shape word count");
    shapes.insert(shapes.end(), rec.begin(), rec.end());
  }

  void add_layer(uint32_t kind, uint32_t aux0, uint32_t aux1, uint32_t flags = 0u,
                 uint32_t matte_mode = NV_LOTTIE_MATTE_NONE,
                 uint32_t matte_layer = NV_LOTTIE_NONE_INDEX,
                 uint32_t opacity_tid = NV_LOTTIE_NONE_INDEX,
                 float solid_w = 100.0f, float solid_h = 100.0f) {
    layers.push_back(kind);
    layers.push_back(NV_LOTTIE_NONE_INDEX);  // parent
    layers.push_back(f32_bits(in_f));
    layers.push_back(f32_bits(out_f));
    layers.push_back(f32_bits(0.0f));
    layers.push_back(NV_LOTTIE_NONE_INDEX);  // anchor
    layers.push_back(NV_LOTTIE_NONE_INDEX);  // pos
    layers.push_back(NV_LOTTIE_NONE_INDEX);  // scale
    layers.push_back(NV_LOTTIE_NONE_INDEX);  // rot
    layers.push_back(opacity_tid);
    layers.push_back(aux0);
    layers.push_back(aux1);
    layers.push_back(f32_bits(solid_w));
    layers.push_back(f32_bits(solid_h));
    layers.push_back(f32_bits(1.0f));
    layers.push_back(flags);
    layers.push_back(matte_mode);
    layers.push_back(matte_layer);
  }

  std::vector<uint8_t> build() {
    if (comps.empty()) {
      comps.push_back(0u);
      comps.push_back(static_cast<uint32_t>(layers.size() / NV_LOTTIE_LAYER_WORDS));
    }
    std::vector<uint32_t> w;
    w.push_back(NV_LOTTIE_ASSET_MAGIC);
    w.push_back(NV_LOTTIE_ASSET_VERSION);
    w.push_back(static_cast<uint32_t>(hash & 0xFFFFFFFFu));
    w.push_back(static_cast<uint32_t>(hash >> 32));
    w.push_back(f32_bits(width));
    w.push_back(f32_bits(height));
    w.push_back(f32_bits(fps));
    w.push_back(f32_bits(in_f));
    w.push_back(f32_bits(out_f));
    w.push_back(static_cast<uint32_t>(layers.size() / NV_LOTTIE_LAYER_WORDS));
    w.push_back(static_cast<uint32_t>(shapes.size() / NV_LOTTIE_SHAPE_WORDS));
    w.push_back(static_cast<uint32_t>(tracks.size() / NV_LOTTIE_TRACK_WORDS));
    w.push_back(static_cast<uint32_t>(kfs.size() / NV_LOTTIE_KEYFRAME_WORDS));
    w.push_back(static_cast<uint32_t>(path_kfs.size() / NV_LOTTIE_PATH_KF_WORDS));
    w.push_back(static_cast<uint32_t>(floats.size()));
    w.push_back(static_cast<uint32_t>(comps.size() / NV_LOTTIE_COMP_WORDS));
    w.push_back(static_cast<uint32_t>(markers.size() / NV_LOTTIE_MARKER_WORDS));
    w.push_back(static_cast<uint32_t>(slots.size() / NV_LOTTIE_SLOT_WORDS));
    w.push_back(static_cast<uint32_t>(grads.size() / NV_LOTTIE_GRADIENT_WORDS));
    w.push_back(static_cast<uint32_t>(dashes.size() / NV_LOTTIE_DASH_WORDS));
    auto append = [&](const std::vector<uint32_t>& s) { w.insert(w.end(), s.begin(), s.end()); };
    append(comps);
    append(layers);
    append(shapes);
    append(tracks);
    append(kfs);
    append(path_kfs);
    append(markers);
    append(slots);
    append(grads);
    append(dashes);
    append(floats);
    return words_to_bytes(w);
  }
};

std::vector<uint8_t> make_slots_blob(
    std::initializer_list<std::tuple<uint64_t, uint32_t, float, float, float, float>> entries) {
  std::vector<std::tuple<uint64_t, uint32_t, float, float, float, float>> sorted(entries);
  std::sort(sorted.begin(), sorted.end(),
            [](const auto& a, const auto& b) { return std::get<0>(a) < std::get<0>(b); });
  std::vector<uint32_t> w = {NV_LOTTIE_SLOTS_MAGIC, NV_LOTTIE_SLOTS_VERSION,
                             static_cast<uint32_t>(sorted.size()), 0u};
  for (const auto& [k, kind, v0, v1, v2, v3] : sorted) {
    w.push_back(static_cast<uint32_t>(k & 0xFFFFFFFFu));
    w.push_back(static_cast<uint32_t>(k >> 32));
    w.push_back(kind);
    w.push_back(f32_bits(v0));
    w.push_back(f32_bits(v1));
    w.push_back(f32_bits(v2));
    w.push_back(f32_bits(v3));
  }
  return words_to_bytes(w);
}

std::vector<uint8_t> make_solid_asset(uint64_t hash = 0x1122334455667788ULL,
                                      float fps = 60.0f, float in_f = 0.0f,
                                      float out_f = 60.0f) {
  AssetBuilder b;
  b.hash = hash; b.fps = fps; b.in_f = in_f; b.out_f = out_f;
  b.add_layer(NV_LOTTIE_LAYER_SOLID, 0u, 0xFF2040FFu);
  return b.build();
}

void test_asset_validation() {
  nv::lottie_cxx::LottiePlayer player;
  require(!player.valid(), "empty player is invalid");
  require(!player.is_active(), "empty player is 0 Hz idle");

  const std::vector<uint8_t> bad = {1, 2, 3, 4};
  require(!player.set_asset(bad), "short buffer rejected");
  require(!player.valid() && !player.is_active(), "still invalid after bad asset");

  // Reject v1 version word.
  auto v1_bytes = make_solid_asset();
  uint32_t v1 = 1u;
  std::memcpy(v1_bytes.data() + 4, &v1, sizeof(v1));
  require(!player.set_asset(v1_bytes), "v1 header rejected");

  const auto bytes = make_solid_asset();
  require(player.set_asset(bytes), "valid flat v2 asset accepted");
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
  require(cmd.paint_kind == nv::lottie_cxx::DrawPaintKind::Fill &&
              cmd.r == 0xFFu && cmd.g == 0x40u && cmd.b == 0x20u && cmd.a == 0xFFu,
          "solid fill color");
  require(!player.path_cmds_for(cmd).empty(), "solid fill has path commands");

  const auto st1 = player.step_dt(0.05f);
  require(st1.active && std::fabs(st1.frame - 3.0f) < 1e-3f, "advanced 3 frames");
}

void test_scrub_and_zero_hz_idle() {
  nv::lottie_cxx::LottiePlayer player;
  require(player.set_asset(make_solid_asset()), "load asset");

  player.set_progress(0.5f);
  require(!player.is_active(), "scrubbed player is 0 Hz idle");
  const auto st = player.step_dt(0.1f);
  require(!st.active && std::fabs(st.frame - 30.0f) < 1e-3f, "scrub 0.5 -> frame 30");

  player.set_progress(-1.0f);
  player.set_playing(false);
  require(!player.is_active(), "paused player is 0 Hz idle");

  player.set_playing(true);
  player.set_speed(0.0f);
  require(!player.is_active(), "speed=0 player is 0 Hz idle");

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
  player.set_segment(0.0f, 6.0f);

  int completions = 0;
  player.set_on_complete([&] { ++completions; });

  const auto s1 = player.step_dt(0.05f);
  require(s1.active && !s1.completed && completions == 0, "mid-segment active");
  const auto s2 = player.step_dt(0.06f);
  require(!s2.active && s2.completed && std::fabs(s2.frame - 6.0f) < 1e-3f, "completed at frame 6");
  require(completions == 1 && !player.is_active(), "on_complete fired once and idle");
  const auto s3 = player.step_dt(0.05f);
  require(!s3.active && !s3.completed && completions == 1, "no duplicate on_complete");

  player.replay();
  require(player.is_active(), "active again after replay()");
  const auto s4 = player.step_dt(0.05f);
  require(s4.active && !s4.completed && std::fabs(s4.frame - 3.0f) < 1e-3f, "replayed from 0");
}

void test_markers_and_slots_and_tint() {
  AssetBuilder b;
  const uint64_t k_intro = nv::host::const_id("intro");
  const uint64_t k_outro = nv::host::const_id("outro");
  if (k_intro < k_outro) {
    b.add_marker(k_intro, 10.0f, 15.0f);
    b.add_marker(k_outro, 40.0f, 20.0f);
  } else {
    b.add_marker(k_outro, 40.0f, 20.0f);
    b.add_marker(k_intro, 10.0f, 15.0f);
  }

  // Slot "color.primary" with default_track (green), bound to fill's inline track (red).
  const uint32_t default_col_tid = b.add_static_track({0.0f, 1.0f, 0.0f});
  const uint32_t slot_idx = b.add_slot(nv::lottie_cxx::kKeyColorPrimary, NV_LOTTIE_SLOT_COLOR,
                                       default_col_tid);
  const uint32_t fill_col_tid = b.add_static_track({1.0f, 0.0f, 0.0f}, slot_idx);
  const uint32_t pos_tid = b.add_static_track({20.0f, 30.0f});
  const uint32_t size_tid = b.add_static_track({40.0f, 40.0f});

  // Rect + Fill
  b.add_shape({NV_LOTTIE_SHAPE_RECT, pos_tid, size_tid, NV_LOTTIE_NONE_INDEX,
               NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
               NV_LOTTIE_NONE_INDEX, 0u, 0u, 1u, 0u});
  b.add_shape({NV_LOTTIE_SHAPE_FILL, fill_col_tid, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
               NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
               NV_LOTTIE_NONE_INDEX, 0u, 0u, 1u, 0u});
  b.add_layer(NV_LOTTIE_LAYER_SHAPE, 0u, 2u);

  nv::lottie_cxx::LottiePlayer player;
  require(player.set_asset(b.build()), "load v2 markers+slots asset");

  // Named marker lookup + set_marker
  require(player.set_marker("intro"), "set_marker(intro)");
  require(!player.set_marker("missing"), "missing marker returns false");
  player.set_progress(0.0f);
  auto st = player.step_dt(0.0f);
  require(std::fabs(st.frame - 10.0f) < 1e-3f, "intro start frame 10");
  player.set_progress(1.0f);
  st = player.step_dt(0.0f);
  require(std::fabs(st.frame - 25.0f) < 1e-3f, "intro end frame 25");

  // 1. Default slot track resolves to green (0, 255, 0, 255)
  require(player.commands().size() == 1u, "1 fill command");
  require(player.commands()[0].r == 0u && player.commands()[0].g == 255u &&
              player.commands()[0].b == 0u && player.commands()[0].a == 255u,
          "slot default_track green");

  // 2. Inherited text color when INHERIT_TEXT_COLOR flag is set -> blue (0, 0, 255, 255)
  auto props = player.props();
  props.flags |= NV_LOTTIE_FLAG_INHERIT_TEXT_COLOR;
  player.set_props(props);
  player.set_inherited_text_color(0xFFFF0000u);  // r=0, g=0, b=255, a=255
  player.step_dt(0.0f);
  require(player.commands()[0].r == 0u && player.commands()[0].g == 0u &&
              player.commands()[0].b == 255u && player.commands()[0].a == 255u,
          "inherited text color overrides default");

  // 3. Tint overrides inherited text color -> semi-transparent yellow (255, 255, 0, 128)
  player.set_tint(0x8000FFFFu);
  player.step_dt(0.0f);
  require(player.commands()[0].r == 255u && player.commands()[0].g == 255u &&
              player.commands()[0].b == 0u && player.commands()[0].a == 128u,
          "tint overrides inherited text color with alpha");

  // 4. Runtime NVLS slots override beats tint -> magenta (255, 0, 255, 255)
  const auto slots_blob = make_slots_blob({{nv::lottie_cxx::kKeyColorPrimary, NV_LOTTIE_SLOT_COLOR,
                                            1.0f, 0.0f, 1.0f, 1.0f}});
  require(player.set_slots(slots_blob), "valid NVLS accepted");
  player.step_dt(0.0f);
  require(player.commands()[0].r == 255u && player.commands()[0].g == 0u &&
              player.commands()[0].b == 255u && player.commands()[0].a == 255u,
          "NVLS slot override wins over tint");

  // 5. RTL mirroring flips rect around x = width/2 (cx=20 -> cx'=80, w=40 -> [60, 100])
  props = player.props();
  props.flags |= NV_LOTTIE_FLAG_MIRROR_DIRECTIONAL;
  player.set_props(props);
  player.set_rtl(true);
  player.step_dt(0.0f);
  const auto pcmds = player.path_cmds_for(player.commands()[0]);
  require(!pcmds.empty() && std::fabs(pcmds[0].x1 - 60.0f) < 1e-3f,
          "RTL mirrored rect start x = 100 - (20+20) = 60");
  player.set_rtl(false);
  player.step_dt(0.0f);
  const auto pcmds_ltr = player.path_cmds_for(player.commands()[0]);
  require(!pcmds_ltr.empty() && std::fabs(pcmds_ltr[0].x1 - 40.0f) < 1e-3f,
          "LTR rect start x = 20+20 = 40");
}

void test_gradients_dashes_and_mattes() {
  AssetBuilder b;
  const uint32_t pos_tid = b.add_static_track({50.0f, 50.0f});
  const uint32_t size_tid = b.add_static_track({60.0f, 60.0f});
  const uint32_t g_start = b.add_static_track({50.0f, 50.0f});
  const uint32_t g_end = b.add_static_track({90.0f, 50.0f});
  const uint32_t hl_len = b.add_static_track({50.0f});
  const uint32_t hl_ang = b.add_static_track({0.0f});
  const uint32_t sw_tid = b.add_static_track({4.0f});
  const uint32_t dash_len = b.add_static_track({6.0f});
  const uint32_t dash_off = b.add_static_track({2.0f});
  const uint32_t half_op = b.add_static_track({50.0f});

  const uint32_t gid = b.add_gradient({0.0f, 1.0f, 0.0f, 0.0f, 1.0f,
                                       1.0f, 0.0f, 0.0f, 1.0f, 1.0f}, 2u);
  const uint32_t did = b.add_dash(NV_LOTTIE_DASH_LENGTH, dash_len);

  // Layer 0 (matte source, MATTE_SOURCE flag set, 100% own opacity): solid white rect
  b.add_layer(NV_LOTTIE_LAYER_SOLID, 0u, 0xFFFFFFFFu, NV_LOTTIE_LAYER_FLAG_MATTE_SOURCE);
  // Layer 1 (matted shape layer, 50% opacity, inverted alpha matte pointing to layer 0):
  // Rect + Radial GradientFill + Linear GradientStroke with 1 dash item (doubled to 2)
  b.add_shape({NV_LOTTIE_SHAPE_RECT, pos_tid, size_tid, NV_LOTTIE_NONE_INDEX,
               NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
               NV_LOTTIE_NONE_INDEX, 0u, 0u, 1u, 0u});
  b.add_shape({NV_LOTTIE_SHAPE_GRADIENT_FILL, g_start, g_end, NV_LOTTIE_NONE_INDEX,
               hl_len, hl_ang, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
               gid, NV_LOTTIE_GRADIENT_RADIAL, 1u, 0u});
  b.add_shape({NV_LOTTIE_SHAPE_GRADIENT_STROKE, g_start, g_end, NV_LOTTIE_NONE_INDEX,
               sw_tid, dash_off, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
               gid, did, (1u | (1u << 4u) | (40u << 8u)), (1u << 8u)});
  b.add_layer(NV_LOTTIE_LAYER_SHAPE, 0u, 3u, 0u, NV_LOTTIE_MATTE_ALPHA_INVERTED, 0u, half_op);

  nv::lottie_cxx::LottiePlayer player;
  require(player.set_asset(b.build()), "load v2 gradients+dashes+mattes asset");
  player.step_dt(0.0f);

  const auto cmds = player.commands();
  // Expected: BeginMatteLayer, GradientStroke, GradientFill, BeginMatteMask(inv), Fill(matte), EndMatteLayer
  require(cmds.size() == 6u, "expected 6 commands with matte bracketing");
  require(cmds[0].paint_kind == nv::lottie_cxx::DrawPaintKind::BeginMatteLayer, "BeginMatteLayer");

  // Reverse painter order: GradientStroke is index 1, GradientFill is index 2
  require(cmds[1].paint_kind == nv::lottie_cxx::DrawPaintKind::GradientStroke && !cmds[1].radial,
          "linear GradientStroke");
  const auto dashes = player.dashes_for(cmds[1]);
  require(dashes.size() == 2u && std::fabs(dashes[0] - 6.0f) < 1e-3f &&
              std::fabs(dashes[1] - 6.0f) < 1e-3f && std::fabs(cmds[1].dash_offset - 2.0f) < 1e-3f,
          "odd dash duplicated to even + offset preserved");

  require(cmds[2].paint_kind == nv::lottie_cxx::DrawPaintKind::GradientFill && cmds[2].radial,
          "radial GradientFill");
  require(std::fabs(cmds[2].grad_fx - 70.0f) < 1e-3f && std::fabs(cmds[2].grad_fy - 50.0f) < 1e-3f,
          "radial focal point at 50% of radius (50 + 0.5*40 = 70)");
  const auto stops = player.gradient_stops_for(cmds[2]);
  require(stops.size() == 2u && stops[0].r == 255u && stops[0].a == 128u &&
              stops[1].b == 255u && stops[1].a == 128u,
          "gradient stops carry layer 50% opacity");

  require(cmds[3].paint_kind == nv::lottie_cxx::DrawPaintKind::BeginMatteMask &&
              cmds[3].matte_inverted,
          "BeginMatteMask inverted=true");
  require(cmds[4].paint_kind == nv::lottie_cxx::DrawPaintKind::Fill && cmds[4].a == 255u,
          "matte source evaluated with parent_opacity=1.0 (full alpha 255)");
  require(cmds[5].paint_kind == nv::lottie_cxx::DrawPaintKind::EndMatteLayer, "EndMatteLayer");
}

void test_adversarial_validation_and_edge_cases() {
  // P0-1: Crafted GROUP_START with child_count = 0xFFFF_FFFE (would wrap u32 si += 1 + cnt + 1 -> 0).
  {
    AssetBuilder b;
    b.add_shape({NV_LOTTIE_SHAPE_GROUP_START, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
                 NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
                 NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, 0xFFFFFFFEu, 0u, 0u, 0u});
    b.add_shape({NV_LOTTIE_SHAPE_GROUP_END, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
                 NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
                 NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, 0u, 0u, 0u, 0u});
    b.add_layer(NV_LOTTIE_LAYER_SHAPE, 0u, 2u);
    const auto bytes = b.build();
    nv::lottie_cxx::LottiePlayer player;
    require(!player.set_asset(bytes), "GROUP_START child_count=0xFFFFFFFE rejected by set_asset");

    // Defense-in-depth: direct evaluate_frame on manually populated header must not infinite-loop.
    std::vector<uint32_t> raw_words(bytes.size() / 4u);
    std::memcpy(raw_words.data(), bytes.data(), bytes.size());
    nv::lottie_cxx::LottieHeader hdr{};
    hdr.width = 100.0f; hdr.height = 100.0f; hdr.fps = 60.0f; hdr.out_frame = 60.0f;
    hdr.comp_count = 1u; hdr.layer_count = 1u; hdr.shape_count = 2u;
    hdr.off_comps = NV_LOTTIE_HEADER_WORDS;
    hdr.off_layers = hdr.off_comps + NV_LOTTIE_COMP_WORDS;
    hdr.off_shapes = hdr.off_layers + NV_LOTTIE_LAYER_WORDS;
    nv::lottie_cxx::LottieEvaluator eval;
    eval.evaluate_frame(raw_words, hdr, 0.0f);
    require(eval.commands().empty(), "unvalidated corrupt GROUP_START exits safely");
  }

  // P0-1: GROUP_START missing matching GROUP_END at si + 1 + child_count.
  {
    AssetBuilder b;
    const uint32_t pos = b.add_static_track({50.0f, 50.0f});
    const uint32_t sz = b.add_static_track({20.0f, 20.0f});
    b.add_shape({NV_LOTTIE_SHAPE_GROUP_START, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
                 NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
                 NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, 0u, 0u, 0u, 0u});
    b.add_shape({NV_LOTTIE_SHAPE_RECT, pos, sz, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
                 NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, 0u, 0u, 1u, 0u});
    b.add_layer(NV_LOTTIE_LAYER_SHAPE, 0u, 2u);
    nv::lottie_cxx::LottiePlayer player;
    require(!player.set_asset(b.build()), "GROUP_START without GROUP_END rejected");
  }

  // P0-2: OOB static track float offset rejected in parse_header / set_asset.
  {
    AssetBuilder b;
    b.tracks.insert(b.tracks.end(), {3u, 99u, 0u, NV_LOTTIE_NONE_INDEX});
    b.add_layer(NV_LOTTIE_LAYER_NULL, 0u, 0u);
    nv::lottie_cxx::LottiePlayer player;
    require(!player.set_asset(b.build()), "OOB track float offset rejected");
  }

  // P0-2: OOB keyframe range on track rejected.
  {
    AssetBuilder b;
    b.tracks.insert(b.tracks.end(), {1u, 0u, 5u, NV_LOTTIE_NONE_INDEX});
    b.add_layer(NV_LOTTIE_LAYER_NULL, 0u, 0u);
    nv::lottie_cxx::LottiePlayer player;
    require(!player.set_asset(b.build()), "OOB track keyframe count rejected");
  }

  // P0-2: Cyclic matte layers rejected.
  {
    AssetBuilder b;
    b.add_layer(NV_LOTTIE_LAYER_SOLID, 0u, 0xFFFFFFFFu, 0u, NV_LOTTIE_MATTE_ALPHA, 1u);
    b.add_layer(NV_LOTTIE_LAYER_SOLID, 0u, 0xFFFFFFFFu, 0u, NV_LOTTIE_MATTE_ALPHA, 0u);
    nv::lottie_cxx::LottiePlayer player;
    require(!player.set_asset(b.build()), "cyclic matte layers rejected");
  }

  // P1-6: Mismatched NVLS slot kind (SCALAR on COLOR slot) ignored; VEC4 supplies alpha.
  {
    AssetBuilder b;
    const uint32_t def_col = b.add_static_track({0.0f, 1.0f, 0.0f});
    const uint32_t slot_idx = b.add_slot(nv::lottie_cxx::kKeyColorPrimary, NV_LOTTIE_SLOT_COLOR, def_col);
    const uint32_t fill_col = b.add_static_track({1.0f, 0.0f, 0.0f}, slot_idx);
    const uint32_t pos = b.add_static_track({50.0f, 50.0f});
    const uint32_t sz = b.add_static_track({40.0f, 40.0f});
    b.add_shape({NV_LOTTIE_SHAPE_RECT, pos, sz, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
                 NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, 0u, 0u, 1u, 0u});
    b.add_shape({NV_LOTTIE_SHAPE_FILL, fill_col, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
                 NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
                 NV_LOTTIE_NONE_INDEX, 0u, 0u, 1u, 0u});
    b.add_layer(NV_LOTTIE_LAYER_SHAPE, 0u, 2u);
    nv::lottie_cxx::LottiePlayer player;
    require(player.set_asset(b.build()), "load slot kind test asset");
    const auto bad_kind_slots = make_slots_blob(
        {{nv::lottie_cxx::kKeyColorPrimary, NV_LOTTIE_SLOT_SCALAR, 0.5f, 0.0f, 0.0f, 0.0f}});
    require(player.set_slots(bad_kind_slots), "valid NVLS header accepted");
    player.step_dt(0.0f);
    require(player.commands().size() == 1u && player.commands()[0].g == 255u &&
                player.commands()[0].a == 255u,
            "mismatched SCALAR slot ignored, falls back to green default track");

    const auto vec4_slots = make_slots_blob(
        {{nv::lottie_cxx::kKeyColorPrimary, NV_LOTTIE_SLOT_VEC4, 0.0f, 0.0f, 1.0f, 0.5f}});
    require(player.set_slots(vec4_slots), "valid VEC4 NVLS accepted");
    player.step_dt(0.0f);
    require(player.commands().size() == 1u && player.commands()[0].b == 255u &&
                player.commands()[0].a == 128u,
            "VEC4 slot supplies RGBA including alpha");
  }

  // P1-7: Non-uniform scale clamps post-transform radial gradient focal inside 0.99 * r.
  {
    AssetBuilder b;
    const uint32_t pos = b.add_static_track({0.0f, 0.0f});
    const uint32_t sz = b.add_static_track({40.0f, 40.0f});
    const uint32_t g_s = b.add_static_track({0.0f, 0.0f});
    const uint32_t g_e = b.add_static_track({10.0f, 0.0f});
    const uint32_t hl_len = b.add_static_track({50.0f});
    const uint32_t hl_ang = b.add_static_track({90.0f});
    const uint32_t scale_non_uniform = b.add_static_track({100.0f, 1000.0f});
    const uint32_t gid = b.add_gradient({0.0f, 1.0f, 0.0f, 0.0f, 1.0f,
                                         1.0f, 0.0f, 0.0f, 1.0f, 1.0f}, 2u);
    b.add_shape({NV_LOTTIE_SHAPE_GROUP_START, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
                 scale_non_uniform, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
                 NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, 2u, 0u, 0u, 0u});
    b.add_shape({NV_LOTTIE_SHAPE_RECT, pos, sz, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
                 NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, 0u, 0u, 1u, 0u});
    b.add_shape({NV_LOTTIE_SHAPE_GRADIENT_FILL, g_s, g_e, NV_LOTTIE_NONE_INDEX, hl_len, hl_ang,
                 NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, gid, NV_LOTTIE_GRADIENT_RADIAL, 1u, 0u});
    b.add_shape({NV_LOTTIE_SHAPE_GROUP_END, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
                 NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX,
                 NV_LOTTIE_NONE_INDEX, NV_LOTTIE_NONE_INDEX, 0u, 0u, 0u, 0u});
    b.add_layer(NV_LOTTIE_LAYER_SHAPE, 0u, 4u);
    nv::lottie_cxx::LottiePlayer player;
    require(player.set_asset(b.build()), "load non-uniform radial asset");
    player.step_dt(0.0f);
    require(player.commands().size() == 1u, "1 radial gradient fill");
    const auto& cmd = player.commands()[0];
    const float r = std::hypot(cmd.grad_ex - cmd.grad_sx, cmd.grad_ey - cmd.grad_sy);
    const float fd = std::hypot(cmd.grad_fx - cmd.grad_sx, cmd.grad_fy - cmd.grad_sy);
    require(std::fabs(r - 10.0f) < 1e-3f && fd <= 0.99f * r + 1e-4f && fd > 9.8f,
            "post-transform radial focal clamped inside 0.99 * r");
  }

  // P1-9: Explicit reduced_motion_frame clamps to [in_frame, out_frame], not [seg_start, seg_end].
  {
    nv::lottie_cxx::LottiePlayer player;
    require(player.set_asset(make_solid_asset(0x55AAu, 60.0f, 0.0f, 60.0f)), "load solid");
    player.set_segment(10.0f, 20.0f);
    player.set_reduced_motion(true, 45.0f);
    require(std::fabs(player.step_dt(0.0f).frame - 45.0f) < 1e-3f,
            "explicit reduced_motion_frame outside segment preserved within [in, out]");
    player.set_reduced_motion(true, 120.0f);
    require(std::fabs(player.step_dt(0.0f).frame - 60.0f) < 1e-3f,
            "reduced_motion_frame above out_frame clamped to out_frame");
    player.set_reduced_motion(true, -1.0f);
    require(std::fabs(player.step_dt(0.0f).frame - 10.0f) < 1e-3f,
            "default reduced_motion_frame < 0 uses seg_start");
  }

  // Pass 2 DoS: 128^8 diamond DAG rejected in O(V+E); bounded 4^4 diamond accepted & evaluated.
  auto build_diamond = [](uint32_t levels, uint32_t fanout) {
    AssetBuilder b;
    for (uint32_t lvl = 0u; lvl < levels; ++lvl) {
      const uint32_t first = static_cast<uint32_t>(b.layers.size() / NV_LOTTIE_LAYER_WORDS);
      for (uint32_t j = 0u; j < fanout; ++j) b.add_layer(NV_LOTTIE_LAYER_PRECOMP, lvl + 1u, 0u);
      b.comps.push_back(first); b.comps.push_back(fanout);
    }
    b.comps.push_back(0u); b.comps.push_back(0u);  // leaf comp
    return b.build();
  };
  {
    nv::lottie_cxx::LottiePlayer player;
    require(!player.set_asset(build_diamond(NV_LOTTIE_MAX_PRECOMP_DEPTH, 128u)),
            "128^8 diamond DAG rejected cleanly in C++ validator");
    require(player.set_asset(build_diamond(4u, 4u)), "bounded 4^4 diamond DAG accepted");
    player.step_dt(0.0f);
  }
}

}  // namespace

int main() {
  test_asset_validation();
  test_playback_and_eval();
  test_scrub_and_zero_hz_idle();
  test_once_completion_callback_and_replay();
  test_markers_and_slots_and_tint();
  test_gradients_dashes_and_mattes();
  test_adversarial_validation_and_edge_cases();
  std::cout << "nv_lottie_player_test passed.\n";
  return 0;
}
