#import "NveLinkingApple.h"

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#if TARGET_OS_IPHONE
#import <UIKit/UIKit.h>
#else
#import <AppKit/AppKit.h>
#endif

#include <nve/host/apple_objc.hpp>
#include <nve/linking/linking_validate.hpp>

namespace nve::linking::apple {

namespace {

NSURL *nsurl_from_validated(std::string_view url) {
  NSString *s = host::apple::nsstring_or_nil_from_utf8(url);
  return s != nil ? [NSURL URLWithString:s] : nil;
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
    host::apple::run_on_main_async(^{
      [UIApplication.sharedApplication openURL:ns_url options:@{} completionHandler:nil];
    });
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
    return host::apple::run_on_main_sync([&] { return [UIApplication.sharedApplication canOpenURL:ns_url] == YES; });
#pragma clang diagnostic pop
#else
    NSWorkspace *ws = [NSWorkspace sharedWorkspace];
    if (ws == nil) return false;
    return [ws URLForApplicationToOpenURL:ns_url] != nil;
#endif
  }
}

}  // namespace nve::linking::apple
