// Objective-C++20 suite: Apple UTF-8 <-> NSString helpers, main-queue marshaling, and RGBA colors
// (`apple_objc.hpp`).
#import <CoreFoundation/CoreFoundation.h>
#import <Foundation/Foundation.h>

#include <atomic>
#include <chrono>
#include <cmath>
#include <cstdlib>
#include <memory>
#include <stdexcept>
#include <string>
#include <string_view>
#include <thread>

#include "check.h"
#include "nv/host/platform/apple_objc.hpp"

namespace {

using namespace nv::host::apple;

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

    const std::string with_nul("x\0y", 3u);
    NSString* ns_nul = nsstring_try_from_utf8(with_nul);
    CHECK(ns_nul != nil && ns_nul.length == 3u && utf8_from_nsstring(ns_nul) == with_nul);

    // Lone UTF-16 surrogates (alone or trailing valid code units) must fail closed as empty.
    const unichar lone_high = 0xD800u;
    NSString* lone_str = [NSString stringWithCharacters:&lone_high length:1u];
    CHECK(utf8_from_nsstring(lone_str).empty());
    const unichar mixed_surrogate[2] = {'a', 0xD800u};
    NSString* mixed_str = [NSString stringWithCharacters:mixed_surrogate length:2u];
    CHECK(utf8_from_nsstring(mixed_str).empty());

    // Invalid UTF-8 handling across every variant.
    for (const std::string_view bad : {std::string_view("\xFF"), std::string_view("\xED\xA0\x80")}) {
      CHECK(nsstring_try_from_utf8(bad) == nil);
      NSString* fallback = nsstring_from_utf8_or_empty(bad);
      CHECK(fallback != nil && fallback.length == 0u);
      CHECK(nsstring_or_nil_from_utf8(bad) == nil);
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

    // Rvalue-only callable (`operator()() &&`) on the main thread.
    struct RvalueOnce {
      int value;
      int operator()() && { return value; }
    };
    struct RvalueVoidOnce {
      bool* flag;
      void operator()() && { *flag = [NSThread isMainThread] == YES; }
    };
    CHECK(run_on_main_sync(RvalueOnce{13}) == 13);
    bool main_rvalue_void = false;
    run_on_main_sync(RvalueVoidOnce{&main_rvalue_void});
    CHECK(main_rvalue_void);

    // Background thread -> main queue dispatch (pumped via CFRunLoop on the main thread).
    std::atomic<bool> worker_done{false};
    std::atomic<bool> bg_val_ok{false};
    std::atomic<bool> bg_const_ok{false};
    std::atomic<bool> bg_move_only_ok{false};
    std::atomic<bool> bg_arc_str_ok{false};
    std::atomic<bool> bg_rvalue_ok{false};
    std::atomic<bool> bg_rvalue_void_ok{false};
    std::atomic<bool> bg_void_ok{false};
    std::atomic<bool> bg_throw_ok{false};
    std::atomic<bool> bg_async_done{false};
    std::atomic<bool> bg_async_on_main{false};
    std::thread bg([&] {
      @autoreleasepool {
        const int got = run_on_main_sync([] { return [NSThread isMainThread] ? 7 : -1; });
        bg_val_ok.store(got == 7, std::memory_order_release);

        const std::string got_const =
            run_on_main_sync([]() -> const std::string { return [NSThread isMainThread] ? "ok" : "bad"; });
        bg_const_ok.store(got_const == "ok", std::memory_order_release);

        auto bg_ptr = run_on_main_sync([] { return std::make_unique<int>([NSThread isMainThread] ? 123 : -1); });
        bg_move_only_ok.store(bg_ptr != nullptr && *bg_ptr == 123, std::memory_order_release);

        NSString* bg_str = run_on_main_sync([]() -> NSString* {
          return [NSString stringWithFormat:@"bg-%d-%d", [NSThread isMainThread] ? 1 : 0, 42];
        });
        bg_arc_str_ok.store(bg_str != nil && [bg_str isEqualToString:@"bg-1-42"], std::memory_order_release);

        const int rval = run_on_main_sync(RvalueOnce{29});
        bg_rvalue_ok.store(rval == 29, std::memory_order_release);
        bool rval_void = false;
        run_on_main_sync(RvalueVoidOnce{&rval_void});
        bg_rvalue_void_ok.store(rval_void, std::memory_order_release);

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

        auto* done_flag = &bg_async_done;
        auto* main_flag = &bg_async_on_main;
        run_on_main_async(^{
          main_flag->store([NSThread isMainThread] == YES, std::memory_order_release);
          done_flag->store(true, std::memory_order_release);
        });
        worker_done.store(true, std::memory_order_release);
      }
    });

    const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(5);
    while ((!worker_done.load(std::memory_order_acquire) || !bg_async_done.load(std::memory_order_acquire)) &&
           std::chrono::steady_clock::now() < deadline) {
      CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.01, true);
    }
    if (!worker_done.load(std::memory_order_acquire)) {
      fprintf(stderr, "FAIL: background run_on_main_sync worker timed out\n");
      std::_Exit(1);
    }
    bg.join();
    CHECK(bg_val_ok.load());
    CHECK(bg_const_ok.load());
    CHECK(bg_move_only_ok.load());
    CHECK(bg_arc_str_ok.load());
    CHECK(bg_rvalue_ok.load());
    CHECK(bg_rvalue_void_ok.load());
    CHECK(bg_void_ok.load());
    CHECK(bg_throw_ok.load());
    CHECK(bg_async_done.load());
    CHECK(bg_async_on_main.load());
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
    fprintf(stderr, "nv_host_apple_objc_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nv_host_apple_objc_test: ok\n");
  return 0;
}
