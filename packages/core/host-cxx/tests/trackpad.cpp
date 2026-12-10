// `nv/host/trackpad.hpp`: unit and sign conversions of OS trackpad streams, and `TrackpadPinch`
// phase sequencing (lazy per-kind begin, identity end, cancel, dropped invalid samples).
#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/host/trackpad.hpp>

#include <cmath>
#include <limits>
#include <numbers>
#include <vector>

#include "check.h"

namespace {

using nv::host::TrackpadPinch;

struct Sample {
  NvInteractionEvent kind;
  float x, y, delta;
  NvTrackpadPhase phase;
  uint32_t flags;
  uint64_t ts;
};

/// Records what `TrackpadPinch` dispatches (the `HostSession` subset it uses).
struct RecordingSink {
  std::vector<Sample> samples;
  uint32_t outcome = NV_POINTER_OUTCOME_TARGETED;
  uint32_t dispatch_magnify_raw(float x, float y, float scale, NvTrackpadPhase phase, uint32_t flags, uint64_t ts) {
    samples.push_back({NV_INTERACTION_EVENT_MAGNIFY, x, y, scale, phase, flags, ts});
    return outcome;
  }
  uint32_t dispatch_rotate_raw(float x, float y, float rad, NvTrackpadPhase phase, uint32_t flags, uint64_t ts) {
    samples.push_back({NV_INTERACTION_EVENT_ROTATE, x, y, rad, phase, flags, ts});
    return outcome;
  }
};

bool near(double a, double b, double eps = 1e-6) { return std::abs(a - b) <= eps; }

bool is(const Sample& s, NvInteractionEvent kind, NvTrackpadPhase phase, double delta) {
  return s.kind == kind && s.phase == phase && near(s.delta, delta);
}

void test_conversions() {
  using namespace nv::host;
  const double nan = std::numeric_limits<double>::quiet_NaN(), inf = std::numeric_limits<double>::infinity();
  // Additive magnification: 1 + delta, clamped above zero; NaN / infinity stay refusable.
  CHECK(trackpad_scale_from_delta(0.0) == 1.0f);
  CHECK(near(trackpad_scale_from_delta(0.25), 1.25) && near(trackpad_scale_from_delta(-0.25), 0.75));
  CHECK(trackpad_scale_from_delta(-1.0) == kTrackpadMinScale && trackpad_scale_from_delta(-7.5) == kTrackpadMinScale);
  CHECK(std::isnan(trackpad_scale_from_delta(nan)) && std::isinf(trackpad_scale_from_delta(inf)));
  CHECK(trackpad_scale_from_delta(-inf) == kTrackpadMinScale);
  CHECK(trackpad_scale(1e300) == std::numeric_limits<float>::infinity());  // refused by push_trackpad_raw
  // Ctrl+wheel: one notch up zooms in by e^0.1, one down by its inverse; zero notches is identity.
  CHECK(trackpad_scale_from_wheel(0.0) == 1.0f);
  CHECK(near(trackpad_scale_from_wheel(1.0), std::exp(0.1)) && near(trackpad_scale_from_wheel(-1.0), std::exp(-0.1)));
  CHECK(near(static_cast<double>(trackpad_scale_from_wheel(1.0)) * trackpad_scale_from_wheel(-1.0), 1.0));
  CHECK(trackpad_scale_from_wheel(-1e6) == kTrackpadMinScale);
  // Rotation: clockwise radians out; AppKit / winit report counter-clockwise degrees.
  CHECK(near(trackpad_rad_from_cw_degrees(90.0), std::numbers::pi / 2.0));
  CHECK(near(trackpad_rad_from_cw_degrees(-180.0), -std::numbers::pi));
  CHECK(near(trackpad_rad_from_ccw_degrees(90.0), -std::numbers::pi / 2.0));
  CHECK(near(trackpad_rad_from_ccw_degrees(-45.0), std::numbers::pi / 4.0));
  CHECK(trackpad_rad_from_ccw_degrees(0.0) == 0.0f && std::isnan(trackpad_rad_from_cw_degrees(nan)));
}

void test_pinch_lazily_begins_each_kind() {
  RecordingSink sink;
  TrackpadPinch pinch;
  // Identity samples before a kind began emit nothing (a pure two-finger scroll stays silent).
  CHECK(pinch.magnify(sink, 1.0f, 2.0f, 1.0f) == 0u && pinch.rotate(sink, 1.0f, 2.0f, 0.0f) == 0u);
  CHECK(sink.samples.empty() && !pinch.active());
  CHECK(pinch.end(sink, 1.0f, 2.0f) == 0u && sink.samples.empty());

  CHECK(pinch.magnify(sink, 10.0f, 20.0f, 1.1f, NV_EVENT_FLAG_MOD_CTRL, 7u) == NV_POINTER_OUTCOME_TARGETED);
  CHECK(pinch.active());
  CHECK(pinch.magnify(sink, 11.0f, 21.0f, 1.0f) != 0u);  // identity after the begin still flows
  CHECK(pinch.magnify(sink, 12.0f, 22.0f, 0.5f) != 0u);
  CHECK(pinch.rotate(sink, 12.0f, 22.0f, 0.2f) != 0u);
  CHECK(pinch.rotate(sink, 12.0f, 22.0f, -0.3f) != 0u);
  sink.outcome = NV_POINTER_OUTCOME_CONSUMED;
  CHECK(pinch.end(sink, 13.0f, 23.0f, false, 0u, 9u) == NV_POINTER_OUTCOME_CONSUMED);
  CHECK(!pinch.active());
  CHECK(sink.samples.size() == 7u);
  if (sink.samples.size() != 7u) return;
  const auto& s = sink.samples;
  CHECK(is(s[0], NV_INTERACTION_EVENT_MAGNIFY, NV_TRACKPAD_PHASE_BEGAN, 1.1));
  CHECK(s[0].x == 10.0f && s[0].y == 20.0f && s[0].flags == NV_EVENT_FLAG_MOD_CTRL && s[0].ts == 7u);
  CHECK(is(s[1], NV_INTERACTION_EVENT_MAGNIFY, NV_TRACKPAD_PHASE_CHANGED, 1.0));
  CHECK(is(s[2], NV_INTERACTION_EVENT_MAGNIFY, NV_TRACKPAD_PHASE_CHANGED, 0.5));
  CHECK(is(s[3], NV_INTERACTION_EVENT_ROTATE, NV_TRACKPAD_PHASE_BEGAN, 0.2));
  CHECK(is(s[4], NV_INTERACTION_EVENT_ROTATE, NV_TRACKPAD_PHASE_CHANGED, -0.3));
  CHECK(is(s[5], NV_INTERACTION_EVENT_MAGNIFY, NV_TRACKPAD_PHASE_ENDED, 1.0));
  CHECK(is(s[6], NV_INTERACTION_EVENT_ROTATE, NV_TRACKPAD_PHASE_ENDED, 0.0));
  CHECK(s[5].x == 13.0f && s[6].y == 23.0f && s[6].ts == 9u);

  // The next stream begins afresh; a cancel ends only the begun kind.
  sink.samples.clear();
  CHECK(pinch.rotate(sink, 0.0f, 0.0f, 0.1f) != 0u);
  CHECK(pinch.end(sink, 0.0f, 0.0f, true) != 0u);
  CHECK(sink.samples.size() == 2u);
  if (sink.samples.size() == 2u) {
    CHECK(is(sink.samples[0], NV_INTERACTION_EVENT_ROTATE, NV_TRACKPAD_PHASE_BEGAN, 0.1));
    CHECK(is(sink.samples[1], NV_INTERACTION_EVENT_ROTATE, NV_TRACKPAD_PHASE_CANCELLED, 0.0));
  }
}

void test_pinch_drops_invalid_samples() {
  RecordingSink sink;
  TrackpadPinch pinch;
  const float nan = std::numeric_limits<float>::quiet_NaN(), inf = std::numeric_limits<float>::infinity();
  CHECK(pinch.magnify(sink, 0.0f, 0.0f, nan) == 0u && pinch.magnify(sink, 0.0f, 0.0f, inf) == 0u);
  CHECK(pinch.magnify(sink, 0.0f, 0.0f, 0.0f) == 0u && pinch.magnify(sink, 0.0f, 0.0f, -2.0f) == 0u);
  CHECK(pinch.rotate(sink, 0.0f, 0.0f, nan) == 0u && pinch.rotate(sink, 0.0f, 0.0f, -inf) == 0u);
  CHECK(sink.samples.empty() && !pinch.active());
  // An invalid sample mid-stream keeps the phase sequence intact.
  CHECK(pinch.magnify(sink, 0.0f, 0.0f, 2.0f) != 0u);
  CHECK(pinch.magnify(sink, 0.0f, 0.0f, nan) == 0u);
  CHECK(pinch.magnify(sink, 0.0f, 0.0f, 0.5f) != 0u);
  CHECK(sink.samples.size() == 2u && sink.samples[1].phase == NV_TRACKPAD_PHASE_CHANGED);
}

void test_cumulative_scale_ratios() {
  RecordingSink sink;
  TrackpadPinch pinch;
  pinch.begin();
  CHECK(pinch.magnify_cumulative(sink, 0.0f, 0.0f, 1.0) == 0u);  // no change yet: nothing begins
  CHECK(pinch.magnify_cumulative(sink, 0.0f, 0.0f, 1.5) != 0u);
  CHECK(pinch.magnify_cumulative(sink, 0.0f, 0.0f, 3.0) != 0u);
  CHECK(pinch.magnify_cumulative(sink, 0.0f, 0.0f, 0.75) != 0u);
  // Zero, negative and non-finite cumulative scales are dropped and keep the baseline.
  CHECK(pinch.magnify_cumulative(sink, 0.0f, 0.0f, 0.0) == 0u);
  CHECK(pinch.magnify_cumulative(sink, 0.0f, 0.0f, -1.0) == 0u);
  CHECK(pinch.magnify_cumulative(sink, 0.0f, 0.0f, std::numeric_limits<double>::quiet_NaN()) == 0u);
  CHECK(pinch.magnify_cumulative(sink, 0.0f, 0.0f, 1.5) != 0u);
  CHECK(sink.samples.size() == 4u);
  if (sink.samples.size() == 4u) {
    const auto& s = sink.samples;
    CHECK(is(s[0], NV_INTERACTION_EVENT_MAGNIFY, NV_TRACKPAD_PHASE_BEGAN, 1.5));
    CHECK(is(s[1], NV_INTERACTION_EVENT_MAGNIFY, NV_TRACKPAD_PHASE_CHANGED, 2.0));
    CHECK(is(s[2], NV_INTERACTION_EVENT_MAGNIFY, NV_TRACKPAD_PHASE_CHANGED, 0.25));
    CHECK(is(s[3], NV_INTERACTION_EVENT_MAGNIFY, NV_TRACKPAD_PHASE_CHANGED, 2.0));
    // The per-sample multipliers compose back to the cumulative scale.
    CHECK(near(static_cast<double>(s[0].delta) * s[1].delta * s[2].delta * s[3].delta, 1.5, 1e-5));
  }
  // `end` resets the baseline: the next stream's first cumulative 2.0 is a 2x sample.
  (void)pinch.end(sink, 0.0f, 0.0f);
  sink.samples.clear();
  CHECK(pinch.magnify_cumulative(sink, 0.0f, 0.0f, 2.0) != 0u);
  CHECK(sink.samples.size() == 1u && is(sink.samples[0], NV_INTERACTION_EVENT_MAGNIFY, NV_TRACKPAD_PHASE_BEGAN, 2.0));
}

}  // namespace

int main() {
  test_conversions();
  test_pinch_lazily_begins_each_kind();
  test_pinch_drops_invalid_samples();
  test_cumulative_scale_ratios();
  if (g_failures != 0) {
    fprintf(stderr, "nv_host_trackpad_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nv_host_trackpad_test: ok\n");
  return 0;
}
