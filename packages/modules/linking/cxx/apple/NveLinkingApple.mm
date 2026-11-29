#import "NveLinkingApple.h"

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#if TARGET_OS_IPHONE
#import <UIKit/UIKit.h>
#else
#import <AppKit/AppKit.h>
#endif

#include <nve/linking/linking_validate.hpp>

namespace nve::linking::apple {

namespace {

NSURL *nsurl_from_validated(std::string_view url) {
  NSString *s = [[NSString alloc] initWithBytes:url.data() length:url.size() encoding:NSUTF8StringEncoding];
  if (s == nil) return nil;
  return [NSURL URLWithString:s];
}

}  // namespace

void AppleLinkingHost::openUrl(NveSurfaceToken /*surface*/, std::string_view url) {
  const std::string_view validated = nve::linking_cxx::validate_linking_url(url);
  @autoreleasepool {
    NSURL *ns_url = nsurl_from_validated(validated);
    if (ns_url == nil) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "NSURL failed to parse URL");
    }
#if TARGET_OS_IPHONE
    auto open_block = ^{
      [UIApplication.sharedApplication openURL:ns_url options:@{} completionHandler:nil];
    };
    if (NSThread.isMainThread) {
      open_block();
    } else {
      dispatch_async(dispatch_get_main_queue(), open_block);
    }
#else
    NSWorkspace *ws = [NSWorkspace sharedWorkspace];
    if (ws == nil) {
      throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "NSWorkspace unavailable");
    }
    if (![ws openURL:ns_url]) {
      throw nve::host::DirectError(NVE_MOD_IO_ERROR, "NSWorkspace openURL: returned NO");
    }
#endif
  }
}

bool AppleLinkingHost::canOpenUrl(NveSurfaceToken /*surface*/, std::string_view url) {
  const std::string_view validated = nve::linking_cxx::validate_linking_url(url);
  @autoreleasepool {
    NSURL *ns_url = nsurl_from_validated(validated);
    if (ns_url == nil) return false;
#if TARGET_OS_IPHONE
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    if (NSThread.isMainThread) {
      return [UIApplication.sharedApplication canOpenURL:ns_url] == YES;
    }
    __block BOOL can_open = NO;
    dispatch_sync(dispatch_get_main_queue(), ^{
      can_open = [UIApplication.sharedApplication canOpenURL:ns_url];
    });
#pragma clang diagnostic pop
    return can_open == YES;
#else
    NSWorkspace *ws = [NSWorkspace sharedWorkspace];
    if (ws == nil) return false;
    return [ws URLForApplicationToOpenURL:ns_url] != nil;
#endif
  }
}

}  // namespace nve::linking::apple
