#include <nv/share/ShareHybridSpec.generated.hpp>
#include <nv/share/host_helpers.hpp>

#include <cassert>
#include <string>
#include <vector>

namespace {

void test_payload_validation() {
  nv::hybrid::SharePayload empty{};
  bool threw = false;
  try {
    (void)nv::share_detail::validate_payload_or_throw(empty);
  } catch (const nv::host::DirectError& err) {
    threw = (err.code() == NV_MOD_INVALID_ARG);
  }
  assert(threw);

  nv::hybrid::SharePayload bad_scheme{};
  bad_scheme.url = "javascript:alert(1)";
  threw = false;
  try {
    (void)nv::share_detail::validate_payload_or_throw(bad_scheme);
  } catch (const nv::host::DirectError& err) {
    threw = (err.code() == NV_MOD_INVALID_ARG);
  }
  assert(threw);

  nv::hybrid::SharePayload valid{};
  valid.title = "Release Notes";
  valid.text = "Version 1.0 is ready.";
  valid.url = "https://nativeview.org/releases";
  valid.subject = "Release 1.0";
  auto pack = nv::share_detail::validate_payload_or_throw(valid);
  assert(pack.count == 0u);
}

void test_cancel_tracker() {
  nv::share_detail::ShareCancelTracker tracker;
  tracker.cancel(42u);
  assert(tracker.register_or_suppress(42u) == nullptr);

  auto flag = tracker.register_or_suppress(7u);
  assert(flag != nullptr);
  assert(!tracker.finish_and_check_suppressed(7u, flag));

  auto flag2 = tracker.register_or_suppress(8u);
  assert(flag2 != nullptr);
  tracker.cancel(8u);
  assert(tracker.finish_and_check_suppressed(8u, flag2));
}

}  // namespace

int main() {
  test_payload_validation();
  test_cancel_tracker();
  return 0;
}
