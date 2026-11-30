// `CloseKeyPress`: consumption is decided on the first DOWN and kept for repeats and the UP; an UP
// without a recorded DOWN is dropped (the same cases as the Java, Dart and Swift suites).
#include <cstdio>
#include <string>

#include "check.h"
#include "nve/host/close_key_press.hpp"

namespace {

using nve::host::CLOSE_KEY_ESCAPE;
using nve::host::CLOSE_KEY_GO_BACK;
using nve::host::CloseKeyPress;
using Up = CloseKeyPress::Up;

constexpr Up kForward{true, false};
constexpr Up kConsumed{true, true};
constexpr Up kDropped{false, false};

void test_decided_on_first_down_and_lone_ups_dropped() {
  CloseKeyPress p;
  CHECK(!p.down(CLOSE_KEY_ESCAPE, false, 0u) && p.up(CLOSE_KEY_ESCAPE) == kForward);
  CHECK(p.down(CLOSE_KEY_ESCAPE, false, 7u));
  CHECK(p.down(CLOSE_KEY_ESCAPE, true, 0u));        // a repeat follows the first DOWN, not the current fact
  CHECK(p.up(CLOSE_KEY_ESCAPE) == kConsumed);       // the UP too, although the overlay closed
  CHECK(p.up(CLOSE_KEY_ESCAPE) == kDropped);        // a lone UP (keyUp: after cancelOperation:) is dropped
  CloseKeyPress orphan;
  // An orphan repeat (its first DOWN went elsewhere) starts the press; its UP is paired with it.
  CHECK(orphan.down(CLOSE_KEY_GO_BACK, true, 7u) && orphan.down(CLOSE_KEY_GO_BACK, true, 0u));
  CHECK(orphan.up(CLOSE_KEY_GO_BACK) == kConsumed);
  CHECK(!orphan.down(CLOSE_KEY_ESCAPE, true, 0u) && orphan.up(CLOSE_KEY_ESCAPE) == kForward);
  CHECK(!p.down("Enter", false, 7u) && p.up("Enter") == kForward);  // other keys pass through
  CHECK(p.down(CLOSE_KEY_GO_BACK, false, 7u) && p.up(CLOSE_KEY_ESCAPE) == kDropped && p.up(CLOSE_KEY_GO_BACK) == kConsumed);
  CHECK(!p.down(CLOSE_KEY_ESCAPE, false, 0u) && p.down(CLOSE_KEY_GO_BACK, false, 7u));  // two keys in flight
  CHECK(p.up(CLOSE_KEY_ESCAPE) == kForward && p.up(CLOSE_KEY_GO_BACK) == kConsumed);
  CHECK(p.down(CLOSE_KEY_ESCAPE, false, 7u) && !p.down(CLOSE_KEY_ESCAPE, false, 0u) && p.up(CLOSE_KEY_ESCAPE) == kForward);
}

void test_never_keeps_the_callers_buffer() {
  CloseKeyPress p;
  {
    std::string key(CLOSE_KEY_ESCAPE);
    CHECK(p.down(key, false, 7u));
    key.assign("Enter!");  // the caller's buffer changes and dies; the press state does not
  }
  CHECK(p.up(CLOSE_KEY_ESCAPE) == kConsumed);
}

static_assert([] {
  CloseKeyPress p;
  return p.down(nve::host::CLOSE_KEY_ESCAPE, false, 1u) && p.up(nve::host::CLOSE_KEY_ESCAPE) == kConsumed &&
         p.up(nve::host::CLOSE_KEY_ESCAPE) == kDropped;
}());

}  // namespace

int main() {
  test_decided_on_first_down_and_lone_ups_dropped();
  test_never_keeps_the_callers_buffer();
  if (g_failures != 0) {
    fprintf(stderr, "nve_host_close_key_press_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nve_host_close_key_press_test: ok\n");
  return 0;
}
