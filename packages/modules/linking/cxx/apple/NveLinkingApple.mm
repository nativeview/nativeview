#import "NveLinkingApple.h"

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#if TARGET_OS_IPHONE
#import <UIKit/UIKit.h>
#else
#import <AppKit/AppKit.h>
#import <CoreServices/CoreServices.h>
#endif

#include <functional>
#include <mutex>
#include <string>

#if !TARGET_OS_IPHONE
@interface NveAppleGetUrlHandler : NSObject
- (instancetype)initWithCallback:(std::function<void(std::string_view)>)callback;
- (void)handleGetURLEvent:(NSAppleEventDescriptor *)event
           withReplyEvent:(NSAppleEventDescriptor *)replyEvent;
@end

@implementation NveAppleGetUrlHandler {
  std::function<void(std::string_view)> _callback;
}

- (instancetype)initWithCallback:(std::function<void(std::string_view)>)callback {
  if ((self = [super init])) {
    _callback = std::move(callback);
  }
  return self;
}

- (void)handleGetURLEvent:(NSAppleEventDescriptor *)event
           withReplyEvent:(NSAppleEventDescriptor *)replyEvent {
  (void)replyEvent;
  NSString *url = [[event paramDescriptorForKeyword:keyDirectObject] stringValue];
  if (url.length > 0u && _callback) {
    NSData *utf8 = [url dataUsingEncoding:NSUTF8StringEncoding];
    if (utf8 != nil && utf8.length > 0u) {
      _callback(std::string_view(static_cast<const char *>(utf8.bytes), utf8.length));
    }
  }
}
@end
#endif

namespace nve::linking::apple {

namespace {

std::string_view trim_ascii(std::string_view s) noexcept {
  while (!s.empty() && (s.front() == ' ' || s.front() == '\t' || s.front() == '\r' || s.front() == '\n')) {
    s.remove_prefix(1u);
  }
  while (!s.empty() && (s.back() == ' ' || s.back() == '\t' || s.back() == '\r' || s.back() == '\n')) {
    s.remove_suffix(1u);
  }
  return s;
}

bool is_ascii_alpha(uint8_t b) noexcept {
  return (b >= 'A' && b <= 'Z') || (b >= 'a' && b <= 'z');
}

bool is_ascii_alnum(uint8_t b) noexcept {
  return is_ascii_alpha(b) || (b >= '0' && b <= '9');
}

std::string_view validate_url(std::string_view raw) {
  const std::string_view trimmed = trim_ascii(raw);
  if (trimmed.empty()) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "URL must not be empty");
  }
  for (char ch : trimmed) {
    const auto b = static_cast<uint8_t>(ch);
    if (b < 0x20u || b == 0x7Fu) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "URL must not contain ASCII control characters");
    }
  }
  const size_t colon = trimmed.find(':');
  if (colon == std::string_view::npos || colon == 0u || colon + 1u >= trimmed.size()) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "URL must include a scheme");
  }
  const std::string_view scheme = trimmed.substr(0u, colon);
  if (!is_ascii_alpha(static_cast<uint8_t>(scheme[0]))) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "invalid URL scheme");
  }
  for (char ch : scheme) {
    const auto b = static_cast<uint8_t>(ch);
    if (!is_ascii_alnum(b) && b != '+' && b != '-' && b != '.') {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "invalid URL scheme");
    }
  }
  return trimmed;
}

NSURL *nsurl_from_validated(std::string_view url) {
  NSString *s = [[NSString alloc] initWithBytes:url.data() length:url.size() encoding:NSUTF8StringEncoding];
  if (s == nil) return nil;
  return [NSURL URLWithString:s];
}

}  // namespace

struct AppleLinkingHost::State {
  std::mutex mu;
  std::optional<std::string> initial_url;
  NveDirectEventSink sink{nullptr, nullptr};
#if !TARGET_OS_IPHONE
  NveAppleGetUrlHandler *apple_event_handler = nil;
#endif
};

AppleLinkingHost::AppleLinkingHost() : state_(std::make_shared<State>()) {}

AppleLinkingHost::~AppleLinkingHost() {
  stopObserving();
}

void AppleLinkingHost::openUrl(NveSurfaceToken /*surface*/, std::string_view url) {
  const std::string_view validated = validate_url(url);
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
  const std::string_view validated = validate_url(url);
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

std::optional<std::string> AppleLinkingHost::initialUrl(NveSurfaceToken /*surface*/) {
  std::lock_guard<std::mutex> lock(state_->mu);
  return state_->initial_url;
}

void AppleLinkingHost::setInitialUrl(std::string_view url) {
  if (url.empty()) return;
  std::lock_guard<std::mutex> lock(state_->mu);
  state_->initial_url = std::string(url);
}

int32_t AppleLinkingHost::handleIncomingUrl(std::string_view url, NveSurfaceToken target) {
  if (url.empty()) return NVE_MOD_INVALID_ARG;
  NveDirectEventSink sink{nullptr, nullptr};
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    if (!state_->initial_url.has_value()) {
      state_->initial_url = std::string(url);
    }
    sink = state_->sink;
  }
  if (sink.emit_fn == nullptr) return NVE_MOD_OK;
  return nve::hybrid::LinkingHostRegistration::pushUrlReceived(sink, target, url);
}

void AppleLinkingHost::startObserving(NveDirectEventSink sink) {
  std::weak_ptr<State> weak_state = state_;
#if !TARGET_OS_IPHONE
  NveAppleGetUrlHandler *handler = nil;
#endif
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->sink = sink;
#if !TARGET_OS_IPHONE
    if (state_->apple_event_handler == nil) {
      handler = [[NveAppleGetUrlHandler alloc] initWithCallback:[weak_state](std::string_view incoming) {
        auto st = weak_state.lock();
        if (!st || incoming.empty()) return;
        NveDirectEventSink cur{nullptr, nullptr};
        {
          std::lock_guard<std::mutex> inner(st->mu);
          if (!st->initial_url.has_value()) {
            st->initial_url = std::string(incoming);
          }
          cur = st->sink;
        }
        if (cur.emit_fn != nullptr) {
          (void)nve::hybrid::LinkingHostRegistration::pushUrlReceived(
              cur, NveSurfaceToken{0u, 0u}, incoming);
        }
      }];
      state_->apple_event_handler = handler;
    }
#endif
  }
#if !TARGET_OS_IPHONE
  if (handler != nil) {
    @autoreleasepool {
      [[NSAppleEventManager sharedAppleEventManager]
          setEventHandler:handler
              andSelector:@selector(handleGetURLEvent:withReplyEvent:)
            forEventClass:kInternetEventClass
               andEventID:kAEGetURL];
    }
  }
#else
  (void)weak_state;
#endif
}

void AppleLinkingHost::stopObserving() {
#if !TARGET_OS_IPHONE
  NveAppleGetUrlHandler *old_handler = nil;
#endif
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->sink = NveDirectEventSink{nullptr, nullptr};
#if !TARGET_OS_IPHONE
    old_handler = state_->apple_event_handler;
    state_->apple_event_handler = nil;
#endif
  }
#if !TARGET_OS_IPHONE
  if (old_handler != nil) {
    @autoreleasepool {
      [[NSAppleEventManager sharedAppleEventManager]
          removeEventHandlerForEventClass:kInternetEventClass
                               andEventID:kAEGetURL];
    }
  }
#endif
}

}  // namespace nve::linking::apple
