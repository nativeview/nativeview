/* APNs registration, the app-delegate bridge (shared by every copy of this core in the process),
 * and remote/local payload parsing. */
#import "shared.h"

#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#import <math.h>
#import <stdatomic.h>

static const int64_t kNvnRegisterTimeoutNs = (int64_t)(30 * NSEC_PER_SEC);

/* ---- text helpers ------------------------------------------------------------------------ */

static NSString* nvn_scalar(id value) {
  if ([value isKindOfClass:[NSString class]]) return value;
  if ([value isKindOfClass:[NSNumber class]]) return [(NSNumber*)value stringValue];
  return nil;
}

NSString* nvn_bounded(NSString* s, size_t max_bytes) {
  if (![s isKindOfClass:[NSString class]] || s.length == 0u) return nil;
  if ([s rangeOfString:@"\0" options:NSLiteralSearch].location != NSNotFound) {
    s = [s stringByReplacingOccurrencesOfString:@"\0" withString:@"" options:NSLiteralSearch range:NSMakeRange(0u, s.length)];
  }
  NSData* utf8 = [s dataUsingEncoding:NSUTF8StringEncoding];
  size_t len = nv_notif_utf8_floor((const uint8_t*)utf8.bytes, (size_t)utf8.length, max_bytes);
  if (len == (size_t)utf8.length) return s.length > 0u ? s : nil;
  return nvn_string((NvNotificationsAppleStr){(const uint8_t*)utf8.bytes, len});
}

int64_t nvn_unix_ms(NSDate* date) {
  if (date == nil) return -1;
  double ms = date.timeIntervalSince1970 * 1000.0;
  /* `(double)INT64_MAX` rounds up to 2^63, so the bound must be strict. */
  if (!isfinite(ms) || ms < 0.0 || ms >= 9223372036854775807.0) return -1;
  return (int64_t)ms;
}

/* ---- payload parsing --------------------------------------------------------------------- */

NSArray<NSArray<NSString*>*>* nvn_payload_data(NSDictionary* user_info) {
  if (![user_info isKindOfClass:[NSDictionary class]]) return @[];
  id nested = user_info[NVN_KEY_DATA];
  BOOL remote_top_level = ![nested isKindOfClass:[NSDictionary class]];
  NSDictionary* source = remote_top_level ? user_info : (NSDictionary*)nested;
  /* Mixed key types would make `compare:` raise: keep string keys only, then sort. */
  NSMutableArray<NSString*>* string_keys = [NSMutableArray array];
  for (id key in source) {
    if ([key isKindOfClass:[NSString class]]) [string_keys addObject:key];
  }
  [string_keys sortUsingSelector:@selector(compare:)];
  NSMutableArray<NSArray<NSString*>*>* out = [NSMutableArray array];
  for (NSString* key in string_keys) {
    if (out.count >= (NSUInteger)NV_MAX_NOTIFICATION_DATA_ENTRIES) break;
    if (remote_top_level && ([key hasPrefix:@"nv_"] || [@[ @"aps", @"url", @"id" ] containsObject:key])) continue;
    NSString* value = nvn_scalar(source[key]);
    if (value == nil) continue;
    NvNotificationsAppleStr k = nvn_slice(key);
    NvNotificationsAppleStr v = nvn_slice(value);
    if (nv_notif_validate_data_entry(k.ptr, k.len, v.ptr, v.len)) [out addObject:@[ key, value ]];
  }
  return out;
}

NSString* nvn_payload_url(NSDictionary* user_info) {
  if (![user_info isKindOfClass:[NSDictionary class]]) return nil;
  id raw = user_info[NVN_KEY_URL] ?: user_info[@"url"];
  if (![raw isKindOfClass:[NSString class]]) return nil;
  NvNotificationsAppleStr s = nvn_slice(raw);
  return nv_notif_validate_url(s.ptr, s.len) ? raw : nil;
}

NvnPushMessage* nvn_push_message_from_payload(NSDictionary* user_info, NSString* fallback_id, BOOL silent) {
  if (![user_info isKindOfClass:[NSDictionary class]]) return nil;
  NvnPushMessage* msg = [[NvnPushMessage alloc] init];
  NSString* candidate = nvn_scalar(user_info[@"nv_id"]) ?: nvn_scalar(user_info[@"id"]) ?: fallback_id;
  NvNotificationsAppleStr id_slice = nvn_slice(candidate);
  msg.messageId = nv_notif_validate_id(id_slice.ptr, id_slice.len) ? candidate : [[NSUUID UUID] UUIDString];
  id aps = user_info[@"aps"];
  id alert = [aps isKindOfClass:[NSDictionary class]] ? ((NSDictionary*)aps)[@"alert"] : nil;
  if ([alert isKindOfClass:[NSString class]]) {
    msg.body = alert;
  } else if ([alert isKindOfClass:[NSDictionary class]]) {
    msg.title = nvn_scalar(((NSDictionary*)alert)[@"title"]);
    msg.body = nvn_scalar(((NSDictionary*)alert)[@"body"]);
  }
  msg.title = nvn_bounded(msg.title, (size_t)NV_MAX_NOTIFICATION_TITLE_BYTES);
  msg.body = nvn_bounded(msg.body, (size_t)NV_MAX_NOTIFICATION_BODY_BYTES);
  msg.url = nvn_payload_url(user_info);
  msg.data = nvn_payload_data(user_info);
  msg.receivedUnixMs = nvn_unix_ms([NSDate date]);
  msg.silent = silent;
  return msg;
}

/* ---- token + environment ----------------------------------------------------------------- */

static NSString* nvn_hex(const uint8_t* bytes, size_t len) {
  static const char digits[] = "0123456789abcdef";
  NSMutableString* out = [NSMutableString stringWithCapacity:len * 2u];
  for (size_t i = 0u; i < len; ++i) {
    [out appendFormat:@"%c%c", digits[bytes[i] >> 4], digits[bytes[i] & 0x0Fu]];
  }
  return out;
}

/* APNs environment from the embedded provisioning profile (`aps-environment` on iOS,
 * `com.apple.developer.aps-environment` on macOS). Simulator tokens are always sandbox; a missing
 * profile (App Store / TestFlight) means production. */
static uint8_t nvn_is_sandbox(void) {
#if TARGET_OS_SIMULATOR
  return 1u;
#else
  static uint8_t cached;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    NSBundle* bundle = [NSBundle mainBundle];
#if TARGET_OS_OSX
    NSString* path = [bundle.bundlePath stringByAppendingPathComponent:@"Contents/embedded.provisionprofile"];
#else
    NSString* path = [bundle pathForResource:@"embedded" ofType:@"mobileprovision"];
#endif
    NSData* raw = path != nil ? [NSData dataWithContentsOfFile:path] : nil;
    NSString* text = raw != nil ? [[NSString alloc] initWithData:raw encoding:NSISOLatin1StringEncoding] : nil;
    NSRange key = text != nil ? [text rangeOfString:@"aps-environment</key>"] : NSMakeRange(NSNotFound, 0);
    if (key.location == NSNotFound) return;
    NSRange tail = NSMakeRange(NSMaxRange(key), MIN((NSUInteger)128u, text.length - NSMaxRange(key)));
    cached = [text rangeOfString:@"<string>development</string>" options:0 range:tail].location != NSNotFound;
  });
  return cached;
#endif
}

/* ---- application object ------------------------------------------------------------------ */

/* Shared `UIApplication` / `NSApplication`, resolved at runtime (no UIKit/AppKit link). */
static id nvn_application(void) {
  Class cls = NSClassFromString(@"UIApplication") ?: NSClassFromString(@"NSApplication");
  return [cls respondsToSelector:@selector(sharedApplication)] ? [cls valueForKey:@"sharedApplication"] : nil;
}

static void nvn_on_main(dispatch_block_t block) {
  if ([NSThread isMainThread]) block();
  else dispatch_async(dispatch_get_main_queue(), block);
}

/* Main thread only: the app delegate can receive the APNs token. */
static BOOL nvn_delegate_can_receive_token(void) {
  id delegate = [nvn_application() valueForKey:@"delegate"];
  return [delegate respondsToSelector:NSSelectorFromString(
                                          @"application:didRegisterForRemoteNotificationsWithDeviceToken:")];
}

static atomic_uchar g_push_capable = 0u;

uint8_t nv_notifications_apple_push_capable(void) {
  return atomic_load(&g_push_capable);
}

void nvn_refresh_push_capable(void) {
  nvn_on_main(^{
    BOOL capable = nvn_center() != nil && nvn_delegate_can_receive_token();
    atomic_store(&g_push_capable, capable ? 1u : 0u);
  });
}

/* ---- app-delegate bridge (local copy) ---------------------------------------------------- */

static void nvn_local_did_register(NSData* token) {
  if (token.length == 0u || token.length * 2u > (NSUInteger)NV_MAX_NOTIFICATION_PUSH_TOKEN_BYTES) {
    nvn_op_complete(NULL, 0u, NVN_OP_REGISTER, nvn_op_status(NV_NOTIFICATIONS_APPLE_IO_ERROR));
    return;
  }
  NSString* hex = nvn_hex((const uint8_t*)token.bytes, (size_t)token.length);
  uint8_t sandbox = nvn_is_sandbox();
  nvn_op_complete(NULL, 0u, NVN_OP_REGISTER, ^(uint8_t kind, void* cb, void* ctx) {
    (void)kind;
    @autoreleasepool {
      ((nv_notifications_apple_register_cb)cb)(ctx, NV_NOTIFICATIONS_APPLE_OK, nvn_slice(hex), sandbox);
    }
  });
  nvn_dispatch_token(hex, sandbox);
}

static void nvn_local_did_fail(void) {
  nvn_op_complete(NULL, 0u, NVN_OP_REGISTER, nvn_op_status(NV_NOTIFICATIONS_APPLE_IO_ERROR));
}

static uint8_t nvn_local_did_receive(NSDictionary* user_info) {
  if (![user_info isKindOfClass:[NSDictionary class]]) return 0u;
  id aps = user_info[@"aps"];
  if (![aps isKindOfClass:[NSDictionary class]]) return 0u;
  id flag = ((NSDictionary*)aps)[@"content-available"];
  /* Alert-only payloads reach `willPresentNotification` instead (foreground) or a tap event. */
  if (![flag isKindOfClass:[NSNumber class]] || [(NSNumber*)flag integerValue] != 1) return 0u;
  BOOL silent = ((NSDictionary*)aps)[@"alert"] == nil;
  NvnPushMessage* msg = nvn_push_message_from_payload(user_info, nil, silent);
  if (msg == nil) return 0u;
  nvn_dispatch_push(msg);
  return 1u;
}

/* ---- cross-copy forwarding ---------------------------------------------------------------- */

/* SwiftPM and Cargo each link a copy of this core with its own hosts and registrations; the app
 * delegate forwards to only one of them. Every `push_did_*` call is re-posted process-wide and
 * handled by the other copies (each ignores its own posts, identified by this address). */
static NSString* const kNvnBridgeName = @"io.nativeview.notifications.apple.push-bridge";
static const char g_copy_tag = 0;

static void nvn_bridge_post(NSString* kind, id payload) {
  NSDictionary* info = @{
    @"origin" : @((uintptr_t)&g_copy_tag),
    @"kind" : kind,
    @"payload" : payload ?: [NSNull null],
  };
  [[NSNotificationCenter defaultCenter] postNotificationName:kNvnBridgeName object:nil userInfo:info];
}

void nvn_bridge_listen(void) {
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    /* The center keeps block observers alive; this one is never removed (process lifetime). */
    (void)[[NSNotificationCenter defaultCenter]
        addObserverForName:kNvnBridgeName
                    object:nil
                     queue:nil
                usingBlock:^(NSNotification* note) {
                  NSDictionary* info = note.userInfo;
                  if ([info[@"origin"] isEqual:@((uintptr_t)&g_copy_tag)]) return;
                  NSString* kind = info[@"kind"];
                  id payload = info[@"payload"];
                  @autoreleasepool {
                    if ([kind isEqualToString:@"register"] && [payload isKindOfClass:[NSData class]]) {
                      nvn_local_did_register(payload);
                    } else if ([kind isEqualToString:@"unregister"]) {
                      nvn_dispatch_token(nil, 0u);
                    } else if ([kind isEqualToString:@"fail"]) {
                      nvn_local_did_fail();
                    } else if ([kind isEqualToString:@"receive"] && [payload isKindOfClass:[NSDictionary class]]) {
                      (void)nvn_local_did_receive(payload);
                    }
                  }
                }];
  });
}

void nv_notifications_apple_push_did_register(const uint8_t* token, size_t token_len) {
  nvn_bridge_listen();
  @autoreleasepool {
    /* Both `nvn_local_did_register` and the synchronous `kNvnBridgeName` observer (`queue:nil`)
     * hex-encode `data` synchronously without retaining it past this call. */
    NSData* data = (token != NULL && token_len > 0u)
        ? [NSData dataWithBytesNoCopy:(void*)token length:token_len freeWhenDone:NO]
        : [NSData data];
    nvn_local_did_register(data);
    nvn_bridge_post(@"register", data);
  }
}

void nv_notifications_apple_push_did_fail(int32_t error_code) {
  (void)error_code;
  nvn_bridge_listen();
  @autoreleasepool {
    nvn_local_did_fail();
    nvn_bridge_post(@"fail", nil);
  }
}

uint8_t nv_notifications_apple_push_did_receive(NSDictionary* user_info) {
  nvn_bridge_listen();
  @autoreleasepool {
    uint8_t produced = nvn_local_did_receive(user_info);
    if ([user_info isKindOfClass:[NSDictionary class]]) nvn_bridge_post(@"receive", user_info);
    return produced;
  }
}

/* ---- registration ------------------------------------------------------------------------ */

uint64_t nv_notifications_apple_register_push(
    NvNotificationsAppleHost* host,
    uint8_t provisional,
    nv_notifications_apple_register_cb on_done,
    void* ctx) {
  if (on_done == NULL) return 0u;
  NvNotificationsAppleStr none = {NULL, 0u};
  if (host == NULL) {
    on_done(ctx, NV_NOTIFICATIONS_APPLE_INVALID_ARG, none, 0u);
    return 0u;
  }
  if (nvn_center() == nil) {
    on_done(ctx, NV_NOTIFICATIONS_APPLE_UNSUPPORTED, none, 0u);
    return 0u;
  }
  uint64_t seq = nvn_op_add(host, NVN_OP_REGISTER, (void*)on_done, ctx);
  if (seq == 0u) {
    on_done(ctx, NV_NOTIFICATIONS_APPLE_INTERNAL_ERROR, none, 0u);
    return 0u;
  }
  dispatch_after(dispatch_time(DISPATCH_TIME_NOW, kNvnRegisterTimeoutNs),
                 dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
                   nvn_op_complete(NULL, seq, NVN_OP_REGISTER, nvn_op_status(NV_NOTIFICATIONS_APPLE_IO_ERROR));
                 });
  /* Token delivery works without alert authorization; the prompt result only shapes UI. */
  nvn_request_authorization(provisional != 0u, ^(int32_t status, uint8_t perm) {
    (void)status;
    (void)perm;
    nvn_on_main(^{
      if (!nvn_op_live(seq)) return; /* destroyed, cancelled, or timed out meanwhile */
      id app = nvn_application();
      if (app == nil || !nvn_delegate_can_receive_token() ||
          !nvn_try(^{ [app performSelector:@selector(registerForRemoteNotifications)]; })) {
        nvn_op_complete(NULL, seq, NVN_OP_REGISTER, nvn_op_status(NV_NOTIFICATIONS_APPLE_UNSUPPORTED));
      }
    });
  });
  return nvn_op_live(seq) ? seq : 0u;
}

int32_t nv_notifications_apple_unregister_push(NvNotificationsAppleHost* host) {
  if (host == NULL) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  if (nvn_center() == nil) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
  nvn_dispatch_token(nil, 0u);
  nvn_bridge_post(@"unregister", nil);
  nvn_on_main(^{
    (void)nvn_try(^{ [nvn_application() performSelector:@selector(unregisterForRemoteNotifications)]; });
  });
  return NV_NOTIFICATIONS_APPLE_OK;
}

/* Unity builds that `#import` `core.m`, `content.m`, and `push.m` into one translation unit (the
 * Flutter Darwin pod) also need the remaining sources; separate compilation never defines this. */
#ifdef NVN_TU_HAS_CORE_M
#import "hosts.m"
#import "attachments.m"
#endif
