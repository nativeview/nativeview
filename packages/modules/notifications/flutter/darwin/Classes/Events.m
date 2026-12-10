#import "Events.h"

#import <os/lock.h>

#if !__has_feature(objc_arc)
#error "Events.m requires ARC (-fobjc-arc)"
#endif

NSString *const kNvNotificationsEventsChannelName = @"io.github.nativeview.notifications/events";

static NSString *const kEventClicked = @"clicked";
static NSString *const kEventDismissed = @"dismissed";
static NSString *const kEventPushTokenChanged = @"pushTokenChanged";
static NSString *const kEventPushReceived = @"pushReceived";

static int nvValidPushTitle(const uint8_t *ptr, size_t len) {
    return nv_notif_validate_text(ptr, len, (size_t)NV_MAX_NOTIFICATION_TITLE_BYTES, 0);
}

static int nvValidPushBody(const uint8_t *ptr, size_t len) {
    return nv_notif_validate_text(ptr, len, (size_t)NV_MAX_NOTIFICATION_BODY_BYTES, 0);
}

/* Keeps the policy-valid entries of a core data array (at most `NV_MAX_NOTIFICATION_DATA_ENTRIES`). */
static uint32_t nvCollectData(
    const NvNotificationsAppleDataEntry *entries,
    size_t count,
    NvHybridNotificationDataEntryView out[NV_MAX_NOTIFICATION_DATA_ENTRIES]) {
    uint32_t kept = 0u;
    for (size_t i = 0u; entries != NULL && i < count && kept < (uint32_t)NV_MAX_NOTIFICATION_DATA_ENTRIES; ++i) {
        const NvNotificationsAppleDataEntry *e = &entries[i];
        if (e->key.ptr == NULL || !nv_notif_validate_data_entry(e->key.ptr, e->key.len, e->value.ptr, e->value.len)) {
            continue;
        }
        out[kept].key = nvWireStr(e->key);
        out[kept].value = nvWireStr(e->value);
        kept += 1u;
    }
    return kept;
}

/* Normalizes one core interaction the way every other host does: dismissals carry the id only
 * and are never foreground, action fields need a valid action, body taps are always foreground,
 * `replyText` belongs to replies. */
static FlutterStandardTypedData *nvEncodeEvent(const NvNotificationsAppleEvent *ev) {
    NvHybridNotificationDataEntryView data[NV_MAX_NOTIFICATION_DATA_ENTRIES];
    const bool dismissed = ev->kind == NV_HYBRID_NOTIFICATION_EVENT_KIND_DISMISSED;
    NvHybridNotificationEventRecordEncodeView view;
    memset(&view, 0, sizeof(view));
    view.kind = ev->kind;
    view.id = nvWireStr(ev->id);
    view.is_remote = ev->is_remote != 0u;
    if (!dismissed) {
        view.has_action_index = ev->action_index < (uint32_t)NV_MAX_NOTIFICATION_ACTIONS;
        view.action_index = view.has_action_index ? ev->action_index : 0u;
        view.has_action_id = nvKeepIf(ev->action_id, nv_notif_validate_action_id, &view.action_id);
        view.has_url = nvKeepIf(ev->url, nv_notif_validate_url, &view.url);
        view.data_len = nvCollectData(ev->data, ev->data_count, data);
        view.data_ptr = data;
        view.foreground = ev->foreground != 0u ||
                          (ev->kind == NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED &&
                           !view.has_action_index && !view.has_action_id);
    }
    if (ev->kind == NV_HYBRID_NOTIFICATION_EVENT_KIND_REPLIED) {
        view.has_reply_text = true;
        if (!nvKeepIf(ev->reply_text, nv_notif_validate_reply, &view.reply_text)) {
            view.reply_text = nvWireStr((NvNotificationsAppleStr){&kNvEmptyUtf8, 0u});
        }
    }
    NvC11WireWriter writer;
    nv_c11_writer_init(&writer);
    return nvFinishWire(&writer, nv_hybrid_notifications_encode_notification_event_record(&writer, &view));
}

static FlutterStandardTypedData *nvEncodePushMessage(const NvNotificationsApplePushMessage *msg) {
    NvHybridNotificationDataEntryView data[NV_MAX_NOTIFICATION_DATA_ENTRIES];
    NvHybridPushMessageRecordEncodeView view;
    memset(&view, 0, sizeof(view));
    view.id = nvWireStr(msg->id);
    view.has_title = nvKeepIf(msg->title, nvValidPushTitle, &view.title);
    view.has_body = nvKeepIf(msg->body, nvValidPushBody, &view.body);
    view.has_url = nvKeepIf(msg->url, nv_notif_validate_url, &view.url);
    view.silent = msg->silent != 0u;
    view.data_len = nvCollectData(msg->data, msg->data_count, data);
    view.data_ptr = data;
    view.received_unix_ms = msg->received_unix_ms;
    NvC11WireWriter writer;
    nv_c11_writer_init(&writer);
    return nvFinishWire(&writer, nv_hybrid_notifications_encode_push_message_record(&writer, &view));
}

FlutterStandardTypedData *nvEncodeApnsRegistration(NvNotificationsAppleStr tokenHex, uint8_t sandbox) {
    if (!nv_notif_validate_push_key(tokenHex.ptr, tokenHex.len)) {
        return nil;
    }
    NvHybridPushRegistrationView view;
    memset(&view, 0, sizeof(view));
    view.transport = NV_HYBRID_PUSH_TRANSPORT_KIND_APNS;
    view.token = nvWireStr(tokenHex);
    view.sandbox = sandbox != 0u;
    NvC11WireWriter writer;
    nv_c11_writer_init(&writer);
    return nvFinishWire(&writer, nv_hybrid_notifications_encode_push_registration(&writer, &view));
}

static void nvOnEvent(void *ctx, const NvNotificationsAppleEvent *ev) {
    if (ctx == NULL || ev == NULL) return;
    @autoreleasepool {
        [(__bridge NvNotificationsEventBox *)ctx ingestEvent:ev];
    }
}

static void nvOnPushToken(void *ctx, NvNotificationsAppleStr tokenHex, uint8_t sandbox) {
    if (ctx == NULL) return;
    @autoreleasepool {
        [(__bridge NvNotificationsEventBox *)ctx ingestTokenHex:tokenHex sandbox:sandbox];
    }
}

static void nvOnPushMessage(void *ctx, const NvNotificationsApplePushMessage *msg) {
    if (ctx == NULL || msg == NULL) return;
    @autoreleasepool {
        [(__bridge NvNotificationsEventBox *)ctx ingestPushMessage:msg];
    }
}

static void nvPushBounded(NSMutableArray<FlutterStandardTypedData *> *queue, FlutterStandardTypedData *item) {
    const NSUInteger cap = (NSUInteger)NV_MAX_NOTIFICATION_PENDING_EVENTS;
    if (queue.count >= cap) [queue removeObjectsInRange:NSMakeRange(0u, queue.count - cap + 1u)];
    [queue addObject:item];
}

@implementation NvNotificationsEventBox {
    os_unfair_lock _lock;
    NSMutableArray<FlutterStandardTypedData *> *_events;
    NSMutableArray<FlutterStandardTypedData *> *_pushMessages;
    FlutterStandardTypedData *_registration;
    /* Guarded by `_lock`: the sink is set / cleared on the main thread but `close` may run on any
     * thread (plugin teardown). Once `_closed`, no sink is ever stored again. */
    FlutterEventSink _sink;
    BOOL _closed;
}

- (instancetype)init {
    self = [super init];
    if (self != nil) {
        _lock = OS_UNFAIR_LOCK_INIT;
        _events = [NSMutableArray array];
        _pushMessages = [NSMutableArray array];
    }
    return self;
}

- (NvNotificationsAppleCallbacks)coreCallbacks {
    NvNotificationsAppleCallbacks callbacks = {(__bridge void *)self, nvOnEvent, nvOnPushToken, nvOnPushMessage};
    return callbacks;
}

- (void)emit:(NSString *)name payload:(id)payload {
    NSArray *event = @[ name, payload ];
    __weak NvNotificationsEventBox *weakSelf = self;
    dispatch_block_t send = ^{
        NvNotificationsEventBox *strongSelf = weakSelf;
        FlutterEventSink sink = strongSelf != nil ? [strongSelf currentSink] : nil;
        if (sink != nil) sink(event);
    };
    if ([NSThread isMainThread]) {
        send();
    } else {
        dispatch_async(dispatch_get_main_queue(), send);
    }
}

- (void)ingestEvent:(const NvNotificationsAppleEvent *)event {
    if (!nv_notif_validate_id(event->id.ptr, event->id.len)) return;
    if (event->kind != NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED &&
        event->kind != NV_HYBRID_NOTIFICATION_EVENT_KIND_DISMISSED &&
        event->kind != NV_HYBRID_NOTIFICATION_EVENT_KIND_REPLIED) {
        return;
    }
    FlutterStandardTypedData *record = nvEncodeEvent(event);
    if (record == nil) return;
    os_unfair_lock_lock(&_lock);
    nvPushBounded(_events, record);
    os_unfair_lock_unlock(&_lock);
    if (event->kind == NV_HYBRID_NOTIFICATION_EVENT_KIND_DISMISSED) {
        NSString *notificationId = [[NSString alloc] initWithBytes:event->id.ptr
                                                            length:event->id.len
                                                          encoding:NSUTF8StringEncoding];
        if (notificationId != nil) [self emit:kEventDismissed payload:notificationId];
    } else {
        [self emit:kEventClicked payload:record];
    }
}

- (void)ingestPushMessage:(const NvNotificationsApplePushMessage *)message {
    if (!nv_notif_validate_id(message->id.ptr, message->id.len)) return;
    FlutterStandardTypedData *record = nvEncodePushMessage(message);
    if (record == nil) return;
    os_unfair_lock_lock(&_lock);
    nvPushBounded(_pushMessages, record);
    os_unfair_lock_unlock(&_lock);
    [self emit:kEventPushReceived payload:record];
}

- (void)ingestTokenHex:(NvNotificationsAppleStr)tokenHex sandbox:(uint8_t)sandbox {
    FlutterStandardTypedData *registration = nvEncodeApnsRegistration(tokenHex, sandbox);
    if (registration == nil) return;
    os_unfair_lock_lock(&_lock);
    _registration = registration;
    os_unfair_lock_unlock(&_lock);
    [self emit:kEventPushTokenChanged payload:registration];
}

- (void)storeRegistration:(FlutterStandardTypedData *)registration {
    os_unfair_lock_lock(&_lock);
    _registration = registration;
    os_unfair_lock_unlock(&_lock);
}

- (void)clearRegistration {
    os_unfair_lock_lock(&_lock);
    _registration = nil;
    os_unfair_lock_unlock(&_lock);
}

- (FlutterStandardTypedData *)currentRegistration {
    os_unfair_lock_lock(&_lock);
    FlutterStandardTypedData *out = _registration;
    os_unfair_lock_unlock(&_lock);
    return out;
}

- (NSArray<FlutterStandardTypedData *> *)drain:(NSMutableArray<FlutterStandardTypedData *> *)queue {
    os_unfair_lock_lock(&_lock);
    NSArray<FlutterStandardTypedData *> *out = [queue copy];
    [queue removeAllObjects];
    os_unfair_lock_unlock(&_lock);
    return out;
}

- (NSArray<FlutterStandardTypedData *> *)drainEvents {
    return [self drain:_events];
}

- (NSArray<FlutterStandardTypedData *> *)drainPushMessages {
    return [self drain:_pushMessages];
}

- (FlutterEventSink)currentSink {
    os_unfair_lock_lock(&_lock);
    FlutterEventSink sink = _sink;
    os_unfair_lock_unlock(&_lock);
    return sink;
}

- (void)close {
    os_unfair_lock_lock(&_lock);
    _closed = YES;
    _sink = nil;
    os_unfair_lock_unlock(&_lock);
}

- (BOOL)isClosed {
    os_unfair_lock_lock(&_lock);
    BOOL closed = _closed;
    os_unfair_lock_unlock(&_lock);
    return closed;
}

- (FlutterError *_Nullable)onListenWithArguments:(id _Nullable)arguments eventSink:(FlutterEventSink)events {
    (void)arguments;
    os_unfair_lock_lock(&_lock);
    BOOL closed = _closed;
    if (!closed) _sink = events;
    FlutterStandardTypedData *registration = _registration;
    os_unfair_lock_unlock(&_lock);
    if (!closed && registration != nil) events(@[ kEventPushTokenChanged, registration ]);
    return nil;
}

- (FlutterError *_Nullable)onCancelWithArguments:(id _Nullable)arguments {
    (void)arguments;
    os_unfair_lock_lock(&_lock);
    _sink = nil;
    os_unfair_lock_unlock(&_lock);
    return nil;
}

@end
