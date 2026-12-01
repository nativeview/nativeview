// Objective-C++20 suite: Apple UTF-8 <-> NSString helpers, main-queue marshaling, and RGBA colors
// (`apple_objc.hpp`).
#import <CoreFoundation/CoreFoundation.h>
#import <Foundation/Foundation.h>

#include <atomic>
#include <cmath>
#include <memory>
#include <stdexcept>
#include <string>
#include <string_view>
#include <thread>

#include "check.h"
#include "nve/host/apple_objc.hpp"

namespace {

using namespace nve::host::apple;

void test_nsstring_conversions() {
  @autoreleasepool {
    // Empty inputs.
    NSString* empty_try = nsstring_try_from_utf8("");
    CHECK(empty_try != nil && empty_try.length == 0u);
    NSString* empty_or = nsstring_from_utf8_or_empty("");
    CHECK(empty_or != nil && empty_or.length == 0u);
    CHECK(nsstring_or_nil_from_utf8("") == nil);
    CHECK(utf8_from_nsstring(nil).empty());
    CHECK(utf8_from_nsstring(@"").empty());

    // Valid UTF-8 round-trip (ASCII, multi-byte, non-BMP emoji, embedded NUL).
    const std::string sample = "a\xC3\xA9\xE2\x82\xAC\xF0\x9F\x98\x80";
    NSString* ns = nsstring_try_from_utf8(sample);
    CHECK(ns != nil && utf8_from_nsstring(ns) == sample);
    CHECK(utf8_from_nsstring(nsstring_from_utf8_or_empty(sample)) == sample);
    CHECK(utf8_from_nsstring(nsstring_or_nil_from_utf8(sample)) == sample);
    CHECK(utf8_from_nsstring(nsstring_from_utf8_or_throw(sample, "bad")) == sample);

    const std::string with_nul("x\0y", 3u);
    NSString* ns_nul = nsstring_try_from_utf8(with_nul);
    CHECK(ns_nul != nil && ns_nul.length == 3u && utf8_from_nsstring(ns_nul) == with_nul);

    // Invalid UTF-8 handling across every variant.
    for (const std::string_view bad : {std::string_view("\xFF"), std::string_view("\xED\xA0\x80")}) {
      CHECK(nsstring_try_from_utf8(bad) == nil);
      NSString* fallback = nsstring_from_utf8_or_empty(bad);
      CHECK(fallback != nil && fallback.length == 0u);
      CHECK(nsstring_or_nil_from_utf8(bad) == nil);
      bool threw = false;
      try {
        (void)nsstring_from_utf8_or_throw(bad, "expected invalid utf8");
      } catch (const nve::host::DirectError& e) {
        threw = (e.code() == NVE_MOD_INVALID_ARG && std::string_view(e.what()) == "expected invalid utf8");
      }
      CHECK(threw);
    }
  }
}

void test_run_on_main_sync_and_async() {
  @autoreleasepool {
    CHECK([NSThread isMainThread]);

    // Already on main thread: inline value, move-only value, void, and exception propagation.
    const int val = run_on_main_sync([] { return 42; });
    CHECK(val == 42);
    auto ptr = run_on_main_sync([] { return std::make_unique<int>(99); });
    CHECK(ptr != nullptr && *ptr == 99);
    bool ran_void = false;
    run_on_main_sync([&] { ran_void = true; });
    CHECK(ran_void);
    bool caught_inline = false;
    try {
      run_on_main_sync([]() -> int { throw std::runtime_error("inline boom"); });
    } catch (const std::runtime_error& e) {
      caught_inline = std::string_view(e.what()) == "inline boom";
    }
    CHECK(caught_inline);

    // run_on_main_async on main thread executes synchronously inline.
    __block bool async_inline = false;
    run_on_main_async(^{
      async_inline = true;
    });
    CHECK(async_inline);

    // Background thread -> main queue dispatch (pumped via CFRunLoop on the main thread).
    std::atomic<bool> worker_done{false};
    std::atomic<bool> bg_val_ok{false};
    std::atomic<bool> bg_void_ok{false};
    std::atomic<bool> bg_throw_ok{false};
    std::atomic<bool> bg_async_ran_on_main{false};
    std::thread bg([&] {
      const int got = run_on_main_sync([] { return [NSThread isMainThread] ? 7 : -1; });
      bg_val_ok.store(got == 7, std::memory_order_release);

      bool saw_main = false;
      run_on_main_sync([&] { saw_main = [NSThread isMainThread] == YES; });
      bg_void_ok.store(saw_main, std::memory_order_release);

      bool caught = false;
      try {
        run_on_main_sync([] { throw std::runtime_error("bg boom"); });
      } catch (const std::runtime_error& e) {
        caught = std::string_view(e.what()) == "bg boom";
      }
      bg_throw_ok.store(caught, std::memory_order_release);

      auto* flag = &bg_async_ran_on_main;
      run_on_main_async(^{
        flag->store([NSThread isMainThread] == YES, std::memory_order_release);
      });
      worker_done.store(true, std::memory_order_release);
    });

    while (!worker_done.load(std::memory_order_acquire) || !bg_async_ran_on_main.load(std::memory_order_acquire)) {
      CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.01, true);
    }
    bg.join();
    CHECK(bg_val_ok.load());
    CHECK(bg_void_ok.load());
    CHECK(bg_throw_ok.load());
    CHECK(bg_async_ran_on_main.load());
  }
}

#if TARGET_OS_OSX
void test_color_from_rgba() {
  @autoreleasepool {
    const auto near = [](CGFloat a, CGFloat b) { return std::fabs(a - b) < 1e-4; };
    NSColor* clear = color_from_rgba(0x00000000u);
    CHECK(near(clear.redComponent, 0.0) && near(clear.greenComponent, 0.0) && near(clear.blueComponent, 0.0) &&
          near(clear.alphaComponent, 0.0));

    // Little-endian RGBA8888: 0xAABBGGRR.
    NSColor* c = color_from_rgba(0x80336699u);
    CHECK(near(c.redComponent, 0x99 / 255.0));
    CHECK(near(c.greenComponent, 0x66 / 255.0));
    CHECK(near(c.blueComponent, 0x33 / 255.0));
    CHECK(near(c.alphaComponent, 0x80 / 255.0));
  }
}
#endif

}  // namespace

int main() {
  test_nsstring_conversions();
  test_run_on_main_sync_and_async();
#if TARGET_OS_OSX
  test_color_from_rgba();
#endif
  if (g_failures != 0) {
    fprintf(stderr, "nve_host_apple_objc_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nve_host_apple_objc_test: ok\n");
  return 0;
}
