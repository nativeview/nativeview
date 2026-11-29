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

#include <nve/linking/linking_validate.hpp>

#include <cstdint>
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

NSURL *nsurl_from_validated(std::string_view url) {
  NSString *s = [[NSString alloc] initWithBytes:url.data() length:url.size() encoding:NSUTF8StringEncoding];
  if (s == nil) return nil;
  return [NSURL URLWithString:s];
}

}  // namespace

struct AppleLinkingHost::State {
  std::mutex mu;
  std::optional<std::string> initial_url;
  nve::linking_cxx::PendingUrlQueue pending_urls;
  NveDirectEventSink sink{nullptr, nullptr};
#if !TARGET_OS_IPHONE
  uint64_t observer_gen = 0u;
  NveAppleGetUrlHandler *apple_event_handler = nil;
#endif

  int32_t enqueue_and_emit(std::string_view raw_url, NveSurfaceToken target) {
    const NveSurfaceToken canon = nve::host::canonicalize_surface_token(target);
    const auto validated = pending_urls.try_enqueue(raw_url, canon.surface_id);
    if (!validated.has_value()) return NVE_MOD_INVALID_ARG;
    NveDirectEventSink active_sink{nullptr, nullptr};
    {
      std::lock_guard<std::mutex> lock(mu);
      if (!initial_url.has_value()) {
        initial_url = *validated;
      }
      active_sink = sink;
    }
    if (active_sink.emit_fn == nullptr) return NVE_MOD_OK;
    return nve::hybrid::LinkingHostRegistration::pushUrlReceived(active_sink, canon, *validated);
  }
};

AppleLinkingHost::AppleLinkingHost() : state_(std::make_shared<State>()) {}

AppleLinkingHost::~AppleLinkingHost() {
  stopObserving();
}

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

std::optional<std::string> AppleLinkingHost::initialUrl(NveSurfaceToken /*surface*/) {
  std::lock_guard<std::mutex> lock(state_->mu);
  return state_->initial_url;
}

std::optional<std::string> AppleLinkingHost::takePendingUrl(NveSurfaceToken surface) {
  return state_->pending_urls.take(surface);
}

void AppleLinkingHost::setInitialUrl(std::string_view url) {
  const auto validated = state_->pending_urls.try_enqueue(url, 0u);
  if (!validated.has_value()) return;
  std::lock_guard<std::mutex> lock(state_->mu);
  state_->initial_url = *validated;
}

int32_t AppleLinkingHost::handleIncomingUrl(std::string_view url, NveSurfaceToken target) {
  return state_->enqueue_and_emit(url, target);
}

void AppleLinkingHost::startObserving(NveDirectEventSink sink) {
  std::weak_ptr<State> weak_state = state_;
#if !TARGET_OS_IPHONE
  NveAppleGetUrlHandler *handler = nil;
  uint64_t gen = 0u;
#endif
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->sink = sink;
#if !TARGET_OS_IPHONE
    gen = ++state_->observer_gen;
    if (state_->apple_event_handler == nil) {
      handler = [[NveAppleGetUrlHandler alloc] initWithCallback:[weak_state](std::string_view incoming) {
        auto st = weak_state.lock();
        if (!st || incoming.empty()) return;
        (void)st->enqueue_and_emit(incoming, NveSurfaceToken{0u, 0u});
      }];
      state_->apple_event_handler = handler;
    } else {
      handler = state_->apple_event_handler;
    }
#endif
  }
#if !TARGET_OS_IPHONE
  if (handler != nil) {
    auto state = state_;
    auto install = ^{
      @autoreleasepool {
        {
          std::lock_guard<std::mutex> lock(state->mu);
          if (state->observer_gen != gen || state->apple_event_handler != handler) return;
        }
        [[NSAppleEventManager sharedAppleEventManager]
            setEventHandler:handler
                andSelector:@selector(handleGetURLEvent:withReplyEvent:)
              forEventClass:kInternetEventClass
                 andEventID:kAEGetURL];
      }
    };
    if (NSThread.isMainThread) {
      install();
    } else {
      dispatch_async(dispatch_get_main_queue(), install);
    }
  }
#else
  (void)weak_state;
#endif
}

void AppleLinkingHost::stopObserving() {
#if !TARGET_OS_IPHONE
  NveAppleGetUrlHandler *old_handler = nil;
  uint64_t gen = 0u;
#endif
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->sink = NveDirectEventSink{nullptr, nullptr};
#if !TARGET_OS_IPHONE
    gen = ++state_->observer_gen;
    old_handler = state_->apple_event_handler;
    state_->apple_event_handler = nil;
#endif
  }
#if !TARGET_OS_IPHONE
  if (old_handler != nil) {
    auto state = state_;
    // Retain `old_handler` until `removeEventHandlerForEventClass:` runs on the main queue and
    // verify `observer_gen == gen` so a delayed stop cannot wipe out a newer start (zero UAF/ABA).
    auto remove = ^{
      @autoreleasepool {
        bool still_stale = false;
        {
          std::lock_guard<std::mutex> lock(state->mu);
          still_stale = (state->observer_gen == gen);
        }
        if (still_stale) {
          [[NSAppleEventManager sharedAppleEventManager]
              removeEventHandlerForEventClass:kInternetEventClass
                                   andEventID:kAEGetURL];
        }
        (void)old_handler;
      }
    };
    if (NSThread.isMainThread) {
      remove();
    } else {
      dispatch_async(dispatch_get_main_queue(), remove);
    }
  }
#endif
}

}  // namespace nve::linking::apple
