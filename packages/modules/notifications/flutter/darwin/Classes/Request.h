// Private: decodes wire-encoded spec arguments into `NativeViewNotificationsAppleCore` calls.
#pragma once

#import "Wire.h"

NS_ASSUME_NONNULL_BEGIN

/** Decodes a wire `NotificationRequest` and shows or schedules it (`NV_MOD_CODEC` when malformed;
 * the core validates and sanitizes every field). */
int32_t nvShowWireRequest(NvNotificationsAppleHost *core, id _Nullable args);

/** Decodes a wire `ForegroundPresentation` and applies it. */
int32_t nvSetWirePresentation(NvNotificationsAppleHost *core, id _Nullable args);

/** Decodes and validates a wire `PushRegisterConfig`, returning its `requestProvisional` flag. */
int32_t nvParseWirePushConfig(id _Nullable args, uint8_t *provisional);

/** Decodes and validates a wire `NotificationChannelSpec` (`upsertChannel`): `NV_MOD_CODEC` /
 * `INVALID_ARG` for bad input, otherwise `UNSUPPORTED` (Apple has no notification channels). */
int32_t nvCheckWireChannel(id _Nullable args);

/** Validates a `deleteChannel` id the same way before reporting `UNSUPPORTED`. */
int32_t nvCheckChannelId(id _Nullable args);

NS_ASSUME_NONNULL_END
