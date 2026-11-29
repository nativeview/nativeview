#import "NveClipboardApple.h"

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#if TARGET_OS_IPHONE
#import <UIKit/UIKit.h>
#else
#import <AppKit/AppKit.h>
#endif

#include <exception>
#include <utility>

namespace nve::clipboard::apple {

namespace {

NSString *nsstring_from_utf8(std::string_view text) {
  if (text.empty()) return @"";
  NSString *str = [[NSString alloc] initWithBytes:text.data()
                                           length:text.size()
                                         encoding:NSUTF8StringEncoding];
  if (str == nil) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "clipboard text is not valid UTF-8");
  }
  return str;
}

std::string utf8_from_nsstring(NSString *str) {
  if (str == nil || str.length == 0u) return {};
  NSData *data = [str dataUsingEncoding:NSUTF8StringEncoding];
  if (data == nil || data.length == 0u) return {};
  return std::string(static_cast<const char *>(data.bytes), data.length);
}

#if TARGET_OS_IPHONE
UIPasteboard *resolve_pasteboard(const std::optional<std::string> &name) {
  if (name.has_value()) {
    NSString *ns_name = nsstring_from_utf8(*name);
    return [UIPasteboard pasteboardWithName:ns_name create:YES];
  }
  return [UIPasteboard generalPasteboard];
}
#else
NSPasteboard *resolve_pasteboard(const std::optional<std::string> &name) {
  if (name.has_value()) {
    NSString *ns_name = nsstring_from_utf8(*name);
    return [NSPasteboard pasteboardWithName:ns_name];
  }
  return [NSPasteboard generalPasteboard];
}
#endif

}  // namespace

AppleClipboardHost::AppleClipboardHost(std::optional<std::string> pasteboard_name)
    : pasteboard_name_(std::move(pasteboard_name)) {}

AppleClipboardHost::~AppleClipboardHost() {
#if !TARGET_OS_IPHONE
  try {
    if (pasteboard_name_.has_value()) {
      @autoreleasepool {
        NSPasteboard *pb = resolve_pasteboard(pasteboard_name_);
        if (pb != nil) {
          [pb releaseGlobally];
        }
      }
    }
  } catch (...) {
  }
#endif
}

std::optional<std::string> AppleClipboardHost::readText(NveSurfaceToken /*surface*/) {
  @autoreleasepool {
#if TARGET_OS_IPHONE
    UIPasteboard *pb = resolve_pasteboard(pasteboard_name_);
    if (pb == nil) throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "UIPasteboard unavailable");
    if (!pb.hasStrings) return std::nullopt;
    NSString *str = pb.string;
    if (str == nil) return std::nullopt;
    return utf8_from_nsstring(str);
#else
    NSPasteboard *pb = resolve_pasteboard(pasteboard_name_);
    if (pb == nil) throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "NSPasteboard unavailable");
    NSString *str = [pb stringForType:NSPasteboardTypeString];
    if (str == nil) return std::nullopt;
    return utf8_from_nsstring(str);
#endif
  }
}

void AppleClipboardHost::writeText(NveSurfaceToken /*surface*/, std::string_view text) {
  @autoreleasepool {
    NSString *ns = nsstring_from_utf8(text);
#if TARGET_OS_IPHONE
    UIPasteboard *pb = resolve_pasteboard(pasteboard_name_);
    if (pb == nil) throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "UIPasteboard unavailable");
    pb.string = ns;
#else
    NSPasteboard *pb = resolve_pasteboard(pasteboard_name_);
    if (pb == nil) throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "NSPasteboard unavailable");
    [pb clearContents];
    if (![pb setString:ns forType:NSPasteboardTypeString]) {
      throw nve::host::DirectError(NVE_MOD_IO_ERROR, "NSPasteboard setString:forType: failed");
    }
#endif
  }
}

bool AppleClipboardHost::hasText(NveSurfaceToken /*surface*/) {
  @autoreleasepool {
#if TARGET_OS_IPHONE
    UIPasteboard *pb = resolve_pasteboard(pasteboard_name_);
    // Use `hasStrings` ONLY on iOS: reading `pb.string` triggers the iOS 16+ "Allow Paste?" prompt.
    return pb != nil && pb.hasStrings == YES;
#else
    NSPasteboard *pb = resolve_pasteboard(pasteboard_name_);
    if (pb == nil) return false;
    NSString *str = [pb stringForType:NSPasteboardTypeString];
    return str != nil && str.length > 0u;
#endif
  }
}

void AppleClipboardHost::clear(NveSurfaceToken /*surface*/) {
  @autoreleasepool {
#if TARGET_OS_IPHONE
    UIPasteboard *pb = resolve_pasteboard(pasteboard_name_);
    if (pb == nil) throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "UIPasteboard unavailable");
    pb.items = @[];
#else
    NSPasteboard *pb = resolve_pasteboard(pasteboard_name_);
    if (pb == nil) throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "NSPasteboard unavailable");
    [pb clearContents];
#endif
  }
}

void AppleClipboardHost::readTextAsync(
    NveSurfaceToken surface,
    uint64_t request_id,
    std::function<void(int32_t, std::optional<std::string>)> on_done) {
  {
    std::lock_guard<std::mutex> lock(cancel_mu_);
    if (cancelled_.erase(request_id) > 0u) {
      return;
    }
  }
  try {
    auto value = readText(surface);
    on_done(NVE_MOD_OK, std::move(value));
  } catch (const nve::host::DirectError &e) {
    on_done(e.code(), std::nullopt);
  } catch (const std::exception &) {
    on_done(NVE_MOD_INTERNAL_ERROR, std::nullopt);
  } catch (...) {
    on_done(NVE_MOD_INTERNAL_ERROR, std::nullopt);
  }
}

void AppleClipboardHost::cancel(NveSurfaceToken /*surface*/, uint64_t request_id) {
  static constexpr size_t kMaxCancelTombstones = 256u;
  std::lock_guard<std::mutex> lock(cancel_mu_);
  if (cancelled_.insert(request_id).second) {
    cancel_order_.push_back(request_id);
    while (cancel_order_.size() > kMaxCancelTombstones) {
      const uint64_t oldest = cancel_order_.front();
      cancel_order_.pop_front();
      cancelled_.erase(oldest);
    }
  }
}

}  // namespace nve::clipboard::apple
