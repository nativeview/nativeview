// Private event queue + `FlutterStreamHandler` for the Darwin notifications plugin.
#pragma once

#import "Wire.h"

NS_ASSUME_NONNULL_BEGIN

/// Name of the Flutter EventChannel streaming notification push events.
extern NSString *const kNvNotificationsEventsChannelName;

/**
 * Receives Apple core callbacks (any thread), keeps bounded FIFO queues of wire-encoded
 * `NotificationEventRecord` / `PushMessageRecord` payloads for `pollEvents` / `pollPushMessages`,
 * caches the current `PushRegistration`, and streams `[name, payload]` events to the listening
 * Dart side on the main thread. Subscribing replays the cached registration (`pushTokenChanged`
 * is retained).
 */
@interface NvNotificationsEventBox : NSObject <FlutterStreamHandler>

/** Callbacks for `nv_notifications_apple_create`; `self` must outlive the core host. */
- (NvNotificationsAppleCallbacks)coreCallbacks;

- (void)ingestEvent:(const NvNotificationsAppleEvent *)event;
- (void)ingestPushMessage:(const NvNotificationsApplePushMessage *)message;
- (void)ingestTokenHex:(NvNotificationsAppleStr)tokenHex sandbox:(uint8_t)sandbox;

/** Caches `registration` without streaming it (the core reports rotations via `ingestTokenHex`). */
- (void)storeRegistration:(FlutterStandardTypedData *)registration;

/** Clears the cached registration after a successful `unregisterPush`. */
- (void)clearRegistration;

/** Wire-encoded `PushRegistration` (APNs) or nil when not registered. */
- (nullable FlutterStandardTypedData *)currentRegistration;

- (NSArray<FlutterStandardTypedData *> *)drainEvents;
- (NSArray<FlutterStandardTypedData *> *)drainPushMessages;

/** Stops stream delivery for good (engine detach); later `listen` requests are ignored. Thread-safe. */
- (void)close;

/** `YES` after `close`. */
- (BOOL)isClosed;

@end

/** Wire-encodes an APNs `PushRegistration`; nil when `tokenHex` is empty or invalid. */
FlutterStandardTypedData *_Nullable nvEncodeApnsRegistration(NvNotificationsAppleStr tokenHex, uint8_t sandbox);

NS_ASSUME_NONNULL_END
