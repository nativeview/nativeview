/* APNs registration, the app-delegate bridge, and remote/local payload parsing. */
#import "shared.h"

#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#import <pthread.h>
#import <stdlib.h>

/* ---- payload parsing --------------------------------------------------------------------- */

static NSString* nvn_scalar(id value) {
  if ([value isKindOfClass:[NSString class]]) return value;
  if ([value isKindOfClass:[NSNumber class]]) return [(NSNumber*)value stringValue];
  return nil;
}

static NSString* nvn_bounded(NSString* s, size_t max_bytes) {
  if (s.length == 0u) return nil;
  NSData* utf8 = [s dataUsingEncoding:NSUTF8StringEncoding];
  size_t len = nv_notif_utf8_floor((const uint8_t*)utf8.bytes, (size_t)utf8.length, max_bytes);
  if (len == (size_t)utf8.length) return s;
  return nvn_string((NvNotificationsAppleStr){(const uint8_t*)utf8.bytes, len});
}

NSArray<NSArray<NSString*>*>* nvn_payload_data(NSDictionary* user_info) {
  if (![user_info isKindOfClass:[NSDictionary class]]) return @[];
  id nested = user_info[NVN_KEY_DATA];
  BOOL remote_top_level = ![nested isKindOfClass:[NSDictionary class]];
  NSDictionary* source = remote_top_level ? user_info : (NSDictionary*)nested;
  NSMutableArray<NSArray<NSString*>*>* out = [NSMutableArray array];
  NSArray* keys = [source.allKeys sortedArrayUsingSelector:@selector(compare:)];
  for (id key in keys) {
    if (out.count >= (NSUInteger)NV_MAX_NOTIFICATION_DATA_ENTRIES) break;
    if (![key isKindOfClass:[NSString class]]) continue;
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
  msg.receivedUnixMs = (int64_t)([[NSDate date] timeIntervalSince1970] * 1000.0);
  msg.silent = silent;
  return msg;
}

uint8_t nv_notifications_apple_push_did_receive(NSDictionary* user_info) {
  @autoreleasepool {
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

/* ---- pending registrations --------------------------------------------------------------- */

typedef struct NvnRegister {
  NvNotificationsAppleHost* host;
  nv_notifications_apple_register_cb cb;
  void* ctx;
  uint64_t seq;
  struct NvnRegister* next;
} NvnRegister;

static pthread_mutex_t g_reg_mu = PTHREAD_MUTEX_INITIALIZER;
static NvnRegister* g_registers = NULL;
static uint64_t g_reg_seq = 0u;

/* Detaches matching entries (`host == NULL` matches any host; `seq == 0` matches any seq). */
static NvnRegister* nvn_take_registers(NvNotificationsAppleHost* host, uint64_t seq) {
  NvnRegister* taken = NULL;
  pthread_mutex_lock(&g_reg_mu);
  NvnRegister** link = &g_registers;
  while (*link != NULL) {
    NvnRegister* r = *link;
    if ((host == NULL || r->host == host) && (seq == 0u || r->seq == seq)) {
      *link = r->next;
      r->next = taken;
      taken = r;
    } else {
      link = &r->next;
    }
  }
  pthread_mutex_unlock(&g_reg_mu);
  return taken;
}

static void nvn_complete_registers(NvnRegister* list, int32_t status, NSString* hex, uint8_t sandbox) {
  @autoreleasepool {
    NvNotificationsAppleStr token = status == NV_NOTIFICATIONS_APPLE_OK ? nvn_slice(hex)
                                                                        : (NvNotificationsAppleStr){NULL, 0u};
    while (list != NULL) {
      NvnRegister* next = list->next;
      list->cb(list->ctx, status, token, sandbox);
      free(list);
      list = next;
    }
  }
}

void nvn_fail_registers_for_host(NvNotificationsAppleHost* host) {
  nvn_complete_registers(nvn_take_registers(host, 0u), NV_NOTIFICATIONS_APPLE_UNSUPPORTED, nil, 0u);
}

void nv_notifications_apple_push_did_register(const uint8_t* token, size_t token_len) {
  if (token == NULL || token_len == 0u || token_len * 2u > (size_t)NV_MAX_NOTIFICATION_PUSH_TOKEN_BYTES) return;
  @autoreleasepool {
    NSString* hex = nvn_hex(token, token_len);
    uint8_t sandbox = nvn_is_sandbox();
    nvn_complete_registers(nvn_take_registers(NULL, 0u), NV_NOTIFICATIONS_APPLE_OK, hex, sandbox);
    nvn_dispatch_token(hex, sandbox);
  }
}

void nv_notifications_apple_push_did_fail(int32_t error_code) {
  (void)error_code;
  nvn_complete_registers(nvn_take_registers(NULL, 0u), NV_NOTIFICATIONS_APPLE_IO_ERROR, nil, 0u);
}

/* ---- registration ------------------------------------------------------------------------ */

/* Shared `UIApplication` / `NSApplication`, resolved at runtime (no UIKit/AppKit link). */
static id nvn_application(void) {
  Class cls = NSClassFromString(@"UIApplication") ?: NSClassFromString(@"NSApplication");
  return [cls respondsToSelector:@selector(sharedApplication)] ? [cls valueForKey:@"sharedApplication"] : nil;
}

static void nvn_on_main(dispatch_block_t block) {
  if ([NSThread isMainThread]) block();
  else dispatch_async(dispatch_get_main_queue(), block);
}

void nv_notifications_apple_register_push(
    NvNotificationsAppleHost* host,
    uint8_t provisional,
    nv_notifications_apple_register_cb on_done,
    void* ctx) {
  if (on_done == NULL) return;
  NvNotificationsAppleStr none = {NULL, 0u};
  if (host == NULL) {
    on_done(ctx, NV_NOTIFICATIONS_APPLE_INVALID_ARG, none, 0u);
    return;
  }
  if (nvn_center() == nil) {
    on_done(ctx, NV_NOTIFICATIONS_APPLE_UNSUPPORTED, none, 0u);
    return;
  }
  NvnRegister* entry = (NvnRegister*)calloc(1u, sizeof(NvnRegister));
  if (entry == NULL) {
    on_done(ctx, NV_NOTIFICATIONS_APPLE_INTERNAL_ERROR, none, 0u);
    return;
  }
  entry->host = host;
  entry->cb = on_done;
  entry->ctx = ctx;
  pthread_mutex_lock(&g_reg_mu);
  entry->seq = ++g_reg_seq;
  entry->next = g_registers;
  g_registers = entry;
  pthread_mutex_unlock(&g_reg_mu);
  uint64_t seq = entry->seq;
  /* Token delivery works without alert authorization; the prompt result only shapes UI. */
  nvn_request_authorization(provisional != 0u, ^(int32_t status, uint8_t perm) {
    (void)status;
    (void)perm;
    nvn_on_main(^{
      id app = nvn_application();
      id delegate = [app valueForKey:@"delegate"];
      SEL hook = NSSelectorFromString(@"application:didRegisterForRemoteNotificationsWithDeviceToken:");
      if (app == nil || ![delegate respondsToSelector:hook] ||
          !nvn_try(^{ [app performSelector:@selector(registerForRemoteNotifications)]; })) {
        nvn_complete_registers(nvn_take_registers(NULL, seq), NV_NOTIFICATIONS_APPLE_UNSUPPORTED, nil, 0u);
      }
    });
  });
}

int32_t nv_notifications_apple_unregister_push(NvNotificationsAppleHost* host) {
  if (host == NULL) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  if (nvn_center() == nil) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
  nvn_dispatch_token(nil, 0u);
  nvn_on_main(^{
    (void)nvn_try(^{ [nvn_application() performSelector:@selector(unregisterForRemoteNotifications)]; });
  });
  return NV_NOTIFICATIONS_APPLE_OK;
}
