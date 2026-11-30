// `CloseKeyPress`: consumption is decided on the first DOWN and kept for repeats and the UP (the
// same cases as the Java `CloseKeyPressTest`, the Dart suite and the Swift `CloseKeyPressTests`).
#include <cstdio>
#include <string>

#include "check.h"
#include "nve/host/close_key_press.hpp"

namespace {

using nve::host::CLOSE_KEY_ESCAPE;
using nve::host::CLOSE_KEY_GO_BACK;
using nve::host::CloseKeyPress;

void test_decided_on_first_down() {
  CloseKeyPress p;
  CHECK(!p.down(CLOSE_KEY_ESCAPE, false, 0u) && !p.up(CLOSE_KEY_ESCAPE));
  CHECK(p.down(CLOSE_KEY_ESCAPE, false, 7u));
  CHECK(p.down(CLOSE_KEY_ESCAPE, true, 0u));  // a repeat follows the first DOWN, not the current fact
  CHECK(p.up(CLOSE_KEY_ESCAPE));              // the UP too, although the overlay closed
  CHECK(!p.up(CLOSE_KEY_ESCAPE));             // a lone UP is never consumed
  CloseKeyPress orphan;
  CHECK(!orphan.down(CLOSE_KEY_GO_BACK, true, 7u));
  CHECK(!p.down("Enter", false, 7u) && !p.up("Enter"));
  CHECK(p.down(CLOSE_KEY_GO_BACK, false, 7u) && !p.up(CLOSE_KEY_ESCAPE) && p.up(CLOSE_KEY_GO_BACK));
  CHECK(p.down(CLOSE_KEY_ESCAPE, false, 7u) && !p.down(CLOSE_KEY_ESCAPE, false, 0u) && !p.up(CLOSE_KEY_ESCAPE));
}

void test_never_keeps_the_callers_buffer() {
  CloseKeyPress p;
  {
    std::string key(CLOSE_KEY_ESCAPE);
    CHECK(p.down(key, false, 7u));
    key.assign("Enter!");  // the caller's buffer changes and dies; the press state does not
  }
  CHECK(p.up(CLOSE_KEY_ESCAPE));
}

static_assert([] {
  CloseKeyPress p;
  return p.down(nve::host::CLOSE_KEY_ESCAPE, false, 1u) && p.up(nve::host::CLOSE_KEY_ESCAPE);
}());

}  // namespace

int main() {
  test_decided_on_first_down();
  test_never_keeps_the_callers_buffer();
  if (g_failures != 0) {
    fprintf(stderr, "nve_host_close_key_press_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nve_host_close_key_press_test: ok\n");
  return 0;
}
