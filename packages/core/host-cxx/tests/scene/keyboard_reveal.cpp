// C++20 suite: `nv/host/keyboard_reveal.hpp` — `keyboard_reveal_limit`, `reveal_delta`,
// `keyboard_reveal_restore_target`, and `push_keyboard_insets` dedup / re-entrancy / 0-alloc.
#define NV_HOST_TEST_DEFINE_GLOBAL_ALLOC_HOOKS 1

#include <nv/host/detail/dispatch.hpp>
#include <nv/host/keyboard_reveal.hpp>
#include <nv/host/testing/alloc_counter.hpp>

#include <atomic>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <functional>
#include <limits>
#include <memory>
#include <span>
#include <vector>

#include "../check.h"

namespace {

using namespace nv::host;

bool approx(float a, float b) { return std::isfinite(a) && std::fabs(a - b) <= 1e-4f; }

void test_keyboard_reveal_limit() {
  const float margin = static_cast<float>(NV_KEYBOARD_REVEAL_MARGIN_PX);
  CHECK(approx(keyboard_reveal_limit(800.0f, 300.0f, true, false), 800.0f - 300.0f - margin));
  CHECK(approx(keyboard_reveal_limit(500.0f, 300.0f, true, true), 500.0f - margin));
  CHECK(approx(keyboard_reveal_limit(200.0f, 300.0f, true, false), 0.0f));
  CHECK(approx(keyboard_reveal_limit(600.0f, -50.0f, true, false), 600.0f - margin));
  CHECK(approx(keyboard_reveal_limit(600.0f, std::numeric_limits<float>::quiet_NaN(), true, false), 600.0f - margin));
  CHECK(std::isnan(keyboard_reveal_limit(800.0f, 300.0f, false, false)));
  CHECK(std::isnan(keyboard_reveal_limit(0.0f, 300.0f, true, false)));
  CHECK(std::isnan(keyboard_reveal_limit(-10.0f, 300.0f, true, false)));
  CHECK(std::isnan(keyboard_reveal_limit(std::numeric_limits<float>::quiet_NaN(), 300.0f, true, false)));
  CHECK(std::isnan(keyboard_reveal_limit(std::numeric_limits<float>::infinity(), 300.0f, true, false)));
}

void test_reveal_delta() {
  CHECK(approx(reveal_delta(10.0f, 20.0f, 0.0f, 100.0f), 0.0f));
  CHECK(approx(reveal_delta(0.0f, 100.0f, 0.0f, 100.0f), 0.0f));
  CHECK(approx(reveal_delta(90.0f, 130.0f, 0.0f, 100.0f), 30.0f));
  CHECK(approx(reveal_delta(-40.0f, -10.0f, 0.0f, 100.0f), -40.0f));
  // Oversized target keeps start edge visible.
  CHECK(approx(reveal_delta(60.0f, 300.0f, 0.0f, 100.0f), 60.0f));
  CHECK(approx(reveal_delta(-10.0f, 300.0f, 0.0f, 100.0f), -10.0f));
  CHECK(approx(reveal_delta(500.0f, 540.0f, 64.0f, 470.0f), 70.0f));
  // Degenerate or non-finite inputs yield 0.
  const float nan = std::numeric_limits<float>::quiet_NaN();
  const float inf = std::numeric_limits<float>::infinity();
  CHECK(reveal_delta(10.0f, 20.0f, 50.0f, 50.0f) == 0.0f);
  CHECK(reveal_delta(10.0f, 20.0f, 60.0f, 50.0f) == 0.0f);
  CHECK(reveal_delta(nan, 10.0f, 0.0f, 100.0f) == 0.0f);
  CHECK(reveal_delta(0.0f, inf, 0.0f, 100.0f) == 0.0f);
  CHECK(reveal_delta(0.0f, 10.0f, nan, 100.0f) == 0.0f);
  CHECK(reveal_delta(0.0f, 10.0f, 0.0f, inf) == 0.0f);
}

void test_restore_target() {
  // Floating-point normal paths.
  CHECK(keyboard_reveal_restore_target<double>(120.5, 20.0, 120.0, 0.0, 300.0, 1.0) == 20.0);
  CHECK(keyboard_reveal_restore_target<double>(120.0, 250.0, 120.0, 0.0, 200.0, 1.0) == 200.0);
  CHECK(keyboard_reveal_restore_target<double>(160.0, 20.0, 120.0, 0.0, 300.0, 1.0) == 160.0);

  // Floating-point adversarial: NaN, Inf, inverted bounds, negative tol, huge distance.
  const double nan = std::numeric_limits<double>::quiet_NaN();
  const double inf = std::numeric_limits<double>::infinity();
  const double huge = std::numeric_limits<double>::max();
  CHECK(keyboard_reveal_restore_target<double>(nan, 20.0, 120.0, 10.0, 300.0, 1.0) == 10.0);
  CHECK(keyboard_reveal_restore_target<double>(120.0, nan, 120.0, 0.0, 300.0, 1.0) == 120.0);
  CHECK(keyboard_reveal_restore_target<double>(120.0, 20.0, nan, 0.0, 300.0, 1.0) == 120.0);
  CHECK(keyboard_reveal_restore_target<double>(inf, 20.0, 120.0, 5.0, 300.0, 1.0) == 5.0);
  CHECK(keyboard_reveal_restore_target<double>(120.0, 20.0, 120.0, 100.0, 50.0, 1.0) == 100.0);
  CHECK(keyboard_reveal_restore_target<double>(120.0, 20.0, 120.0, nan, 50.0, 1.0) == 20.0);
  CHECK(keyboard_reveal_restore_target<double>(120.0, 20.0, 120.0, 10.0, nan, 1.0) == 10.0);
  CHECK(keyboard_reveal_restore_target<double>(120.0, 20.0, 120.0, 0.0, 300.0, -5.0) == 20.0);
  CHECK(keyboard_reveal_restore_target<double>(120.5, 20.0, 120.0, 0.0, 300.0, -1.0) == 120.5);
  CHECK(keyboard_reveal_restore_target<double>(huge, 20.0, -huge, 0.0, 300.0, 1.0) == 300.0);

  // Integral normal & UBSan signed-overflow / inverted-bounds / negative-tol paths.
  const int imax = std::numeric_limits<int>::max();
  const int imin = std::numeric_limits<int>::min();
  CHECK(keyboard_reveal_restore_target<int>(121, 10, 120, 0, 500, 1) == 10);
  CHECK(keyboard_reveal_restore_target<int>(125, 10, 120, 0, 500, 1) == 125);
  CHECK(keyboard_reveal_restore_target<int>(imax, 10, -1, 0, 500, 1) == 500);
  CHECK(keyboard_reveal_restore_target<int>(-1, 10, imax, -50, 500, 1) == -1);
  CHECK(keyboard_reveal_restore_target<int>(imin, 10, imax, -50, 500, 1) == -50);
  CHECK(keyboard_reveal_restore_target<int>(imin + 1, 42, imin, 0, 500, 1) == 42);
  CHECK(keyboard_reveal_restore_target<int>(imax - 1, 42, imax, 0, 500, 1) == 42);
  CHECK(keyboard_reveal_restore_target<int>(120, 10, 120, 200, 100, 1) == 200);
  CHECK(keyboard_reveal_restore_target<int>(120, 10, 120, 0, 500, -1) == 120);
}

void test_push_keyboard_insets() {
  struct MockSession {
    int calls = 0;
    uint32_t last_service = 0u;
    uint32_t last_event = 0u;
    uint8_t last_payload[8]{};
    size_t last_payload_len = 0u;
    NvRuntimeStatus status = NV_RUNTIME_OK;
    std::function<NvRuntimeStatus()> hook;

    NvRuntimeStatus push_host_event(uint32_t svc, uint32_t ev, std::span<const uint8_t> bytes) const noexcept {
      auto* self = const_cast<MockSession*>(this);
      ++self->calls;
      self->last_service = svc;
      self->last_event = ev;
      self->last_payload_len = std::min(bytes.size(), sizeof(self->last_payload));
      std::memcpy(self->last_payload, bytes.data(), self->last_payload_len);
      if (auto fn = std::exchange(self->hook, nullptr)) return fn();
      return status;
    }
  };

  MockSession session;
  auto alive = std::make_shared<std::atomic<bool>>(true);
  KeyboardInsetState state;

  // Zero-allocation guard on push, dedup, and hide paths.
  {
    nv::host::testing::AllocScope scope;
    CHECK(push_keyboard_insets(session, alive, state, 280.0f, 250u,
                               static_cast<uint16_t>(NV_KEYBOARD_INSET_FLAG_VISIBLE | 0xFF00u)));
    CHECK(!push_keyboard_insets(session, alive, state, 280.0f, 250u, NV_KEYBOARD_INSET_FLAG_VISIBLE));
    CHECK(!push_keyboard_insets(session, alive, state, 280.0f, 0u, NV_KEYBOARD_INSET_FLAG_VISIBLE, true));
    CHECK(push_keyboard_insets(session, alive, state, std::numeric_limits<float>::quiet_NaN(), 0u,
                               NV_KEYBOARD_INSET_FLAG_VISIBLE));
    CHECK(scope.allocs() == 0u);
    CHECK(scope.bytes() == 0u);
  }
  CHECK(session.calls == 2);
  CHECK(session.last_service == NV_SERVICE_WINDOW);
  CHECK(session.last_event == NV_EVENT_WINDOW_KEYBOARD_INSETS);
  CHECK(session.last_payload_len == 8u);
  CHECK(!state.visible());
  CHECK(state.height == 0.0f);
  CHECK(state.flags == 0u);

  // Verify encoded payload & flag masking on fresh visible push.
  CHECK(push_keyboard_insets(session, alive, state, 280.0f, 250u,
                             static_cast<uint16_t>(NV_KEYBOARD_INSET_FLAG_VISIBLE | 0xFF00u)));
  float decoded_h = 0.0f;
  std::memcpy(&decoded_h, session.last_payload, 4u);
  CHECK(approx(decoded_h, 280.0f));
  CHECK(state.visible());
  CHECK(!state.os_adjusts_resize());
  CHECK(state.flags == NV_KEYBOARD_INSET_FLAG_VISIBLE);

  // Re-entrant same-value re-emit dedups immediately (zero infinite recursion).
  KeyboardInsetState reent_state;
  MockSession reent_session;
  bool inner_same_returned = true;
  reent_session.hook = [&]() -> NvRuntimeStatus {
    inner_same_returned = push_keyboard_insets(reent_session, alive, reent_state, 300.0f, 200u,
                                               NV_KEYBOARD_INSET_FLAG_VISIBLE);
    return NV_RUNTIME_OK;
  };
  CHECK(push_keyboard_insets(reent_session, alive, reent_state, 300.0f, 200u, NV_KEYBOARD_INSET_FLAG_VISIBLE));
  CHECK(!inner_same_returned);
  CHECK(reent_session.calls == 1);
  CHECK(reent_state.visible() && approx(reent_state.height, 300.0f));

  // Re-entrant hide-during-show is preserved (outer call never clobbers newer inner state).
  bool inner_hide_returned = false;
  reent_session.hook = [&]() -> NvRuntimeStatus {
    inner_hide_returned = push_keyboard_insets(reent_session, alive, reent_state, 0.0f, 150u, 0u);
    return NV_RUNTIME_OK;
  };
  CHECK(push_keyboard_insets(reent_session, alive, reent_state, 350.0f, 200u, NV_KEYBOARD_INSET_FLAG_VISIBLE));
  CHECK(inner_hide_returned);
  CHECK(reent_session.calls == 3);
  CHECK(!reent_state.visible() && approx(reent_state.height, 0.0f));

  // Delivery failure rolls back state when no newer commit intervened.
  MockSession fail_session;
  fail_session.status = NV_RUNTIME_INVALID_ARG;
  KeyboardInsetState fail_state;
  CHECK(!push_keyboard_insets(fail_session, alive, fail_state, 260.0f, 100u, NV_KEYBOARD_INSET_FLAG_VISIBLE));
  CHECK(!fail_state.has_value && !fail_state.visible());

  // Delivery failure does NOT roll back a newer re-entrant commit that succeeded.
  MockSession fail_reent;
  KeyboardInsetState fail_reent_state;
  fail_reent.hook = [&]() -> NvRuntimeStatus {
    fail_reent.status = NV_RUNTIME_OK;
    CHECK(push_keyboard_insets(fail_reent, alive, fail_reent_state, 180.0f, 50u, NV_KEYBOARD_INSET_FLAG_VISIBLE));
    return NV_RUNTIME_INVALID_ARG;
  };
  CHECK(!push_keyboard_insets(fail_reent, alive, fail_reent_state, 320.0f, 100u, NV_KEYBOARD_INSET_FLAG_VISIBLE));
  CHECK(fail_reent_state.has_value && approx(fail_reent_state.height, 180.0f));

  // Null `alive` token is handled safely without crashing.
  KeyboardInsetState null_alive_state;
  CHECK(push_keyboard_insets(session, nullptr, null_alive_state, 200.0f, 120u, NV_KEYBOARD_INSET_FLAG_VISIBLE));
  CHECK(null_alive_state.visible());

  // Synchronous host destruction freeing `state` inside `push_host_event` causes zero UAF under ASan
  // on both success and failure return paths.
  for (const NvRuntimeStatus ret_status : {NV_RUNTIME_OK, NV_RUNTIME_INVALID_ARG}) {
    auto doomed_alive = std::make_shared<std::atomic<bool>>(true);
    auto* heap_state = new KeyboardInsetState{};
    MockSession destroy_session;
    destroy_session.hook = [&]() -> NvRuntimeStatus {
      doomed_alive->store(false, std::memory_order_release);
      delete heap_state;
      heap_state = nullptr;
      return ret_status;
    };
    const bool ok = push_keyboard_insets(destroy_session, doomed_alive, *heap_state, 320.0f, 100u,
                                         NV_KEYBOARD_INSET_FLAG_VISIBLE);
    CHECK(ok == (ret_status == NV_RUNTIME_OK));
    CHECK(heap_state == nullptr);
    CHECK(!doomed_alive->load(std::memory_order_acquire));
  }
}

void test_dispatch_push_keyboard_insets() {
  struct MockSession {
    int calls = 0;
    std::function<void()> on_push;
    NvRuntimeStatus push_host_event(uint32_t, uint32_t, std::span<const uint8_t>) const noexcept {
      auto* self = const_cast<MockSession*>(this);
      ++self->calls;
      if (self->on_push) self->on_push();
      return NV_RUNTIME_OK;
    }
  };
  struct MockHost {
    std::shared_ptr<MockSession> session_;
    std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
    bool syncing_ = false;
    bool destroy_on_pump = false;
    int pumps = 0;
    KeyboardInsetState keyboard_insets_{};
    size_t pump() {
      ++pumps;
      if (destroy_on_pump) alive_->store(false, std::memory_order_release);
      return 0u;
    }
  };

  MockHost host;
  int reveals = 0;
  int restores = 0;
  CHECK(!HostDispatchAccess::push_keyboard_insets(
      host, 240.0f, 150u, NV_KEYBOARD_INSET_FLAG_VISIBLE, [&] { ++reveals; }, [&] { ++restores; }));
  CHECK(host.pumps == 0 && reveals == 0 && restores == 0);

  host.session_ = std::make_shared<MockSession>();
  CHECK(HostDispatchAccess::push_keyboard_insets(
      host, 240.0f, 150u, NV_KEYBOARD_INSET_FLAG_VISIBLE, [&] { ++reveals; }, [&] { ++restores; }));
  CHECK(host.pumps == 1 && reveals == 1 && restores == 0);

  // Syncing suppresses nested pump, still invokes restore when hiding.
  host.syncing_ = true;
  CHECK(HostDispatchAccess::push_keyboard_insets(
      host, 0.0f, 150u, 0u, [&] { ++reveals; }, [&] { ++restores; }));
  CHECK(host.pumps == 1 && reveals == 1 && restores == 1);

  // Resetting `host.session_` synchronously during push keeps the pinned `shared_ptr` alive.
  host.syncing_ = false;
  host.session_->on_push = [&] {
    host.alive_->store(false, std::memory_order_release);
    host.session_.reset();
  };
  CHECK(HostDispatchAccess::push_keyboard_insets(
      host, 290.0f, 100u, NV_KEYBOARD_INSET_FLAG_VISIBLE, [&] { ++reveals; }, [&] { ++restores; }));
  CHECK(host.pumps == 1 && reveals == 1 && restores == 1);

  // Destroyed during pump suppresses reveal/restore callback.
  MockHost host2;
  host2.session_ = std::make_shared<MockSession>();
  host2.destroy_on_pump = true;
  CHECK(HostDispatchAccess::push_keyboard_insets(
      host2, 300.0f, 100u, NV_KEYBOARD_INSET_FLAG_VISIBLE, [&] { ++reveals; }, [&] { ++restores; }));
  CHECK(host2.pumps == 1 && reveals == 1 && restores == 1);
}

void test_extract_stale_keyboard_scrolls() {
  std::vector<uint32_t> saved = {10u, 20u, 30u, 40u};
  const auto stale = extract_stale_keyboard_scrolls(saved, [](uint32_t id) { return id == 20u || id == 40u; });
  CHECK(saved.size() == 2u && saved[0] == 20u && saved[1] == 40u);
  CHECK(stale.size() == 2u && stale[0] == 30u && stale[1] == 10u);

  std::vector<uint32_t> empty;
  CHECK(extract_stale_keyboard_scrolls(empty, [](uint32_t) { return false; }).empty());
}

}  // namespace

int main() {
  test_keyboard_reveal_limit();
  test_reveal_delta();
  test_restore_target();
  test_push_keyboard_insets();
  test_dispatch_push_keyboard_insets();
  test_extract_stale_keyboard_scrolls();
  if (g_failures != 0) {
    fprintf(stderr, "nv_host_keyboard_reveal_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nv_host_keyboard_reveal_test: ok\n");
  return 0;
}
