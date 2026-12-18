/* NV host runtime: pure Objective-C Foundation helpers shared across Apple module cores. */
#ifndef NV_HOST_APPLE_FOUNDATION_H
#define NV_HOST_APPLE_FOUNDATION_H

#ifdef __OBJC__

#import <Foundation/Foundation.h>
#include <stddef.h>
#include <stdint.h>

/* Converts a UTF-8 byte slice to an `NSString`; returns `nil` when `bytes == NULL`, `len == 0`,
 * or the bytes are not valid UTF-8. */
static inline NSString * _Nullable nv_objc_nsstring_from_utf8(
    const void * _Nullable bytes,
    size_t len) {
  if (bytes == NULL || len == 0u) return nil;
  return [[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding];
}

#endif /* __OBJC__ */

#endif /* NV_HOST_APPLE_FOUNDATION_H */
