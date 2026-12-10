#import "nv/splash/apple/impl.h"

#import <Foundation/Foundation.h>

#if !__has_feature(objc_arc)
#error "impl.m requires ARC (-fobjc-arc)"
#endif

#ifdef NV_SPLASH_APPLE_RUST_BUILD
/* Keep every Objective-C `@interface` class defined below distinct when a host loads
 * both a Rust cdylib (compiled via `build.rs`) and `libnv_os_modules` / native Apple hosts. */
#endif

uint8_t nv_splash_apple_is_supported(void) {
  @autoreleasepool {
    return 0u;
  }
}
