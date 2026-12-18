#import <nv/share/apple/core.h>
#import <nv/share/validation.h>

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <stdatomic.h>
#import <stdlib.h>
#import <string.h>

#ifdef NV_SHARE_APPLE_RUST_BUILD
/* Keep Objective-C runtime class names distinct in Cargo-compiled builds (`[INV:os-module-single-source]`). */
#define NvMacShareSession NvMacRustShareSession
#define NvIosShareItemSource NvIosRustShareItemSource
#define NvIosShareSession NvIosRustShareSession
#define NvShareAppleState NvShareAppleRustState
#endif

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#elif TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
#import <UIKit/UIKit.h>
#endif

#if !__has_feature(objc_arc)
#error "NativeViewShareAppleCore/core.m requires ARC (-fobjc-arc)"
#endif

static NSString *nvShareCopyUtf8(const uint8_t *bytes, size_t len) {
    if (bytes == NULL || len == 0u) return nil;
    return [[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding];
}

static void nvShareRunOnMain(void (^work)(void)) {
    if ([NSThread isMainThread]) {
        work();
    } else {
        dispatch_async(dispatch_get_main_queue(), work);
    }
}

static void nvShareInvokeDone(
    nv_share_apple_done_cb on_done,
    void *ctx,
    int32_t status,
    uint8_t outcome,
    NSString *activityType) {
    if (on_done == NULL) return;
    if (activityType != nil && activityType.length > 0u) {
        NSData *utf8 = [activityType dataUsingEncoding:NSUTF8StringEncoding];
        if (utf8 != nil && utf8.length > 0u) {
            size_t len = nv_share_utf8_truncate_len(
                (const uint8_t *)utf8.bytes,
                (size_t)utf8.length,
                (size_t)NV_MAX_SHARE_ACTIVITY_TYPE_BYTES);
            if (len > 0u) {
                on_done(ctx, status, outcome, (const uint8_t *)utf8.bytes, len);
                return;
            }
        }
    }
    on_done(ctx, status, outcome, NULL, 0u);
}

#if TARGET_OS_OSX

@interface NvMacShareSession : NSObject <NSSharingServicePickerDelegate, NSSharingServiceDelegate> {
    nv_share_apple_done_cb _onDone;
    void *_ctx;
    BOOL _settled;
    NSString *_subject;
    NSString *_selectedServiceName;
    NSSharingServicePicker *_picker;
    void (^_onFinish)(NvMacShareSession *session);
}
- (instancetype)initWithSubject:(NSString *)subject
                         onDone:(nv_share_apple_done_cb)onDone
                            ctx:(void *)ctx
                       onFinish:(void (^)(NvMacShareSession *))onFinish;
- (void)presentItems:(NSArray *)items inView:(NSView *)view;
- (void)cancelForDestroy;
@end

@implementation NvMacShareSession

- (instancetype)initWithSubject:(NSString *)subject
                         onDone:(nv_share_apple_done_cb)onDone
                            ctx:(void *)ctx
                       onFinish:(void (^)(NvMacShareSession *))onFinish {
    self = [super init];
    if (self != nil) {
        _subject = [subject copy];
        _onDone = onDone;
        _ctx = ctx;
        _settled = NO;
        _onFinish = [onFinish copy];
    }
    return self;
}

- (void)settleWithStatus:(int32_t)status outcome:(uint8_t)outcome activity:(NSString *)activity {
    if (_settled) return;
    _settled = YES;
    nv_share_apple_done_cb cb = _onDone;
    void *ctx = _ctx;
    _onDone = NULL;
    _ctx = NULL;
    _picker = nil;
    void (^finish)(NvMacShareSession *) = _onFinish;
    _onFinish = nil;
    nvShareInvokeDone(cb, ctx, status, outcome, activity);
    if (finish != nil) {
        finish(self);
    }
}

- (void)cancelForDestroy {
    [self settleWithStatus:NV_SHARE_APPLE_CANCELLED outcome:NV_SHARE_OUTCOME_DISMISSED activity:nil];
}

- (void)presentItems:(NSArray *)items inView:(NSView *)view {
    _picker = [[NSSharingServicePicker alloc] initWithItems:items];
    _picker.delegate = self;
    NSRect bounds = view.bounds;
    NSRect anchor = NSMakeRect(NSMidX(bounds), NSMidY(bounds), 1.0, 1.0);
    [_picker showRelativeToRect:anchor ofView:view preferredEdge:NSRectEdgeMinY];
}

- (id<NSSharingServiceDelegate>)sharingServicePicker:(NSSharingServicePicker *)sharingServicePicker
                            delegateForSharingService:(NSSharingService *)sharingService {
    (void)sharingServicePicker;
    if (_subject != nil && _subject.length > 0u) {
        sharingService.subject = _subject;
    }
    return self;
}

- (void)sharingServicePicker:(NSSharingServicePicker *)sharingServicePicker
     didChooseSharingService:(NSSharingService *)service {
    (void)sharingServicePicker;
    if (service == nil) {
        [self settleWithStatus:NV_SHARE_APPLE_OK outcome:NV_SHARE_OUTCOME_DISMISSED activity:nil];
        return;
    }
    _selectedServiceName = [service.title copy];
    if (_subject != nil && _subject.length > 0u) {
        service.subject = _subject;
    }
    service.delegate = self;
}

- (void)sharingService:(NSSharingService *)sharingService didShareItems:(NSArray *)items {
    (void)items;
    NSString *name = sharingService.title.length > 0u ? sharingService.title : _selectedServiceName;
    [self settleWithStatus:NV_SHARE_APPLE_OK outcome:NV_SHARE_OUTCOME_COMPLETED activity:name];
}

- (void)sharingService:(NSSharingService *)sharingService
    didFailToShareItems:(NSArray *)items
                  error:(NSError *)error {
    (void)items;
    NSString *name = sharingService.title.length > 0u ? sharingService.title : _selectedServiceName;
    if (error != nil && [error.domain isEqualToString:NSCocoaErrorDomain] &&
        error.code == NSUserCancelledError) {
        [self settleWithStatus:NV_SHARE_APPLE_OK outcome:NV_SHARE_OUTCOME_DISMISSED activity:name];
        return;
    }
    [self settleWithStatus:NV_SHARE_APPLE_IO_ERROR outcome:NV_SHARE_OUTCOME_DISMISSED activity:name];
}

@end

static NSView *nvMacFindAnchorView(void) {
    if (NSApp == nil) return nil;
    NSWindow *win = NSApp.keyWindow;
    if (win == nil) win = NSApp.mainWindow;
    if (win == nil) {
        for (NSWindow *candidate in NSApp.windows) {
            if (candidate.isVisible && candidate.contentView != nil) {
                win = candidate;
                break;
            }
        }
    }
    return win != nil ? win.contentView : nil;
}

#elif TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)

@interface NvIosShareItemSource : NSObject <UIActivityItemSource>
@property(nonatomic, strong, readonly) id item;
@property(nonatomic, copy, readonly) NSString *subject;
- (instancetype)initWithItem:(id)item subject:(NSString *)subject;
@end

@implementation NvIosShareItemSource

- (instancetype)initWithItem:(id)item subject:(NSString *)subject {
    self = [super init];
    if (self != nil) {
        _item = item;
        _subject = [subject copy];
    }
    return self;
}

- (id)activityViewControllerPlaceholderItem:(UIActivityViewController *)activityViewController {
    (void)activityViewController;
    return _item;
}

- (id)activityViewController:(UIActivityViewController *)activityViewController
         itemForActivityType:(UIActivityType)activityType {
    (void)activityViewController;
    (void)activityType;
    return _item;
}

- (NSString *)activityViewController:(UIActivityViewController *)activityViewController
              subjectForActivityType:(UIActivityType)activityType {
    (void)activityViewController;
    (void)activityType;
    return _subject != nil ? _subject : @"";
}

@end

@interface NvIosShareSession : NSObject {
    nv_share_apple_done_cb _onDone;
    void *_ctx;
    BOOL _settled;
    __weak UIActivityViewController *_vc;
    void (^_onFinish)(NvIosShareSession *session);
}
- (instancetype)initWithOnDone:(nv_share_apple_done_cb)onDone
                           ctx:(void *)ctx
                      onFinish:(void (^)(NvIosShareSession *))onFinish;
- (void)attachController:(UIActivityViewController *)vc;
- (void)settleWithStatus:(int32_t)status outcome:(uint8_t)outcome activity:(NSString *)activity;
- (void)cancelForDestroy;
@end

@implementation NvIosShareSession

- (instancetype)initWithOnDone:(nv_share_apple_done_cb)onDone
                           ctx:(void *)ctx
                      onFinish:(void (^)(NvIosShareSession *))onFinish {
    self = [super init];
    if (self != nil) {
        _onDone = onDone;
        _ctx = ctx;
        _settled = NO;
        _onFinish = [onFinish copy];
    }
    return self;
}

- (void)attachController:(UIActivityViewController *)vc {
    _vc = vc;
}

- (void)settleWithStatus:(int32_t)status outcome:(uint8_t)outcome activity:(NSString *)activity {
    if (_settled) return;
    _settled = YES;
    nv_share_apple_done_cb cb = _onDone;
    void *ctx = _ctx;
    _onDone = NULL;
    _ctx = NULL;
    _vc = nil;
    void (^finish)(NvIosShareSession *) = _onFinish;
    _onFinish = nil;
    nvShareInvokeDone(cb, ctx, status, outcome, activity);
    if (finish != nil) {
        finish(self);
    }
}

- (void)cancelForDestroy {
    UIActivityViewController *vc = _vc;
    if (vc != nil && vc.presentingViewController != nil && !vc.isBeingDismissed) {
        [vc dismissViewControllerAnimated:NO completion:nil];
    }
    [self settleWithStatus:NV_SHARE_APPLE_CANCELLED outcome:NV_SHARE_OUTCOME_DISMISSED activity:nil];
}

@end

static UIViewController *nvIosFindTopViewController(void) {
    UIApplication *app = [UIApplication sharedApplication];
    if (app == nil) return nil;
    UIWindow *keyWindow = nil;
    for (UIScene *scene in app.connectedScenes) {
        if (![scene isKindOfClass:[UIWindowScene class]]) continue;
        UIWindowScene *windowScene = (UIWindowScene *)scene;
        if (windowScene.activationState != UISceneActivationStateForegroundActive &&
            keyWindow != nil) {
            continue;
        }
        for (UIWindow *win in windowScene.windows) {
            if (win.isKeyWindow) {
                keyWindow = win;
                break;
            }
            if (keyWindow == nil && !win.isHidden && win.rootViewController != nil) {
                keyWindow = win;
            }
        }
        if (keyWindow != nil &&
            windowScene.activationState == UISceneActivationStateForegroundActive) {
            break;
        }
    }
    UIViewController *top = keyWindow.rootViewController;
    while (top.presentedViewController != nil && !top.presentedViewController.isBeingDismissed) {
        top = top.presentedViewController;
    }
    return top;
}

static BOOL nvIosCanPresentOnController(UIViewController *presenter) {
    return presenter != nil && presenter.view != nil && presenter.view.window != nil &&
           presenter.presentedViewController == nil && !presenter.isBeingDismissed &&
           !presenter.isBeingPresented;
}

#endif

/* ARC-owned state object retained by `NvShareAppleHost`, queued main-thread blocks, and active
 * share sessions so `nv_share_apple_destroy` never causes a UAF or main-thread data race. */
@interface NvShareAppleState : NSObject {
@public
    _Atomic int destroyedAtomic;
}
@property(nonatomic, assign) BOOL destroyed;
#if TARGET_OS_OSX
@property(nonatomic, strong, readonly) NSMutableArray<NvMacShareSession *> *macSessions;
#elif TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
@property(nonatomic, strong, readonly) NSMutableArray<NvIosShareSession *> *iosSessions;
#endif
- (void)markDestroyedAndCancelAllOnMain;
@end

@implementation NvShareAppleState

- (instancetype)init {
    self = [super init];
    if (self != nil) {
        atomic_init(&destroyedAtomic, 0);
        _destroyed = NO;
#if TARGET_OS_OSX
        _macSessions = [NSMutableArray array];
#elif TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
        _iosSessions = [NSMutableArray array];
#endif
    }
    return self;
}

- (void)markDestroyedAndCancelAllOnMain {
    _destroyed = YES;
#if TARGET_OS_OSX
    NSArray<NvMacShareSession *> *snapshot = [_macSessions copy];
    [_macSessions removeAllObjects];
    for (NvMacShareSession *session in snapshot) {
        [session cancelForDestroy];
    }
#elif TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
    NSArray<NvIosShareSession *> *snapshot = [_iosSessions copy];
    [_iosSessions removeAllObjects];
    for (NvIosShareSession *session in snapshot) {
        [session cancelForDestroy];
    }
#endif
}

@end

struct NvShareAppleHost {
    void *state_cf; /* CFBridgingRetain(NvShareAppleState *) */
};

static NSURL *nvBuildShareUrl(NSString *urlStr) {
    if (urlStr == nil || urlStr.length == 0u) return nil;
    NSURL *url = [NSURL URLWithString:urlStr];
    if (url != nil) return url;
    /* Fallback for valid non-ASCII IRIs: percent-encode while preserving URL delimiters. */
    NSCharacterSet *allowed = [NSCharacterSet URLFragmentAllowedCharacterSet];
    NSString *encoded = [urlStr stringByAddingPercentEncodingWithAllowedCharacters:allowed];
    return encoded != nil ? [NSURL URLWithString:encoded] : nil;
}

static NSURL *nvBuildFileShareUrl(NSString *path) {
    if (path == nil || path.length == 0u) return nil;
    NSString *lower = [path lowercaseString];
    if ([lower hasPrefix:@"file://"]) {
        NSURL *parsed = [NSURL URLWithString:path];
        if (parsed != nil && parsed.isFileURL) {
            return parsed;
        }
        NSString *rest = [path substringFromIndex:7u];
        if ([[rest lowercaseString] hasPrefix:@"localhost/"]) {
            rest = [rest substringFromIndex:9u];
        }
        NSString *decoded = [rest stringByRemovingPercentEncoding];
        NSString *localPath = decoded != nil ? decoded : rest;
        if (localPath.length == 0u) return nil;
        return [NSURL fileURLWithPath:localPath];
    }
    return [NSURL fileURLWithPath:path];
}

static NSArray *nvBuildShareItems(
    NSString *text,
    NSString *urlStr,
    NSString *subject,
    NSArray<NSString *> *filePaths) {
    NSMutableArray *items = [NSMutableArray array];
    BOOL wrappedSubject = NO;
    if (text != nil && text.length > 0u) {
#if TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
        if (subject != nil && subject.length > 0u) {
            [items addObject:[[NvIosShareItemSource alloc] initWithItem:text subject:subject]];
            wrappedSubject = YES;
        } else {
            [items addObject:text];
        }
#else
        (void)subject;
        (void)wrappedSubject;
        [items addObject:text];
#endif
    }
    if (urlStr != nil && urlStr.length > 0u) {
        NSURL *url = nvBuildShareUrl(urlStr);
        if (url != nil) {
#if TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
            if (!wrappedSubject && subject != nil && subject.length > 0u) {
                [items addObject:[[NvIosShareItemSource alloc] initWithItem:url subject:subject]];
                wrappedSubject = YES;
            } else {
                [items addObject:url];
            }
#else
            [items addObject:url];
#endif
        }
    }
    for (NSString *path in filePaths) {
        NSURL *fileUrl = nvBuildFileShareUrl(path);
        if (fileUrl != nil) {
            [items addObject:fileUrl];
        }
    }
    return items;
}

static uint8_t nvProbeShareAvailableOnMain(void) {
#if TARGET_OS_OSX
    return nvMacFindAnchorView() != nil ? 1u : 0u;
#elif TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
    return nvIosCanPresentOnController(nvIosFindTopViewController()) ? 1u : 0u;
#else
    return 0u;
#endif
}

/* Probes availability strictly on the main thread without deadlocking headless CLI/test binaries
 * that have no active CFRunLoop on the main thread. */
static uint8_t nvProbeShareAvailableSafe(void) {
    if ([NSThread isMainThread]) {
        return nvProbeShareAvailableOnMain();
    }
    __block uint8_t available = 0u;
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    dispatch_async(dispatch_get_main_queue(), ^{
        available = nvProbeShareAvailableOnMain();
        dispatch_semaphore_signal(sem);
    });
    dispatch_time_t deadline = dispatch_time(DISPATCH_TIME_NOW, (int64_t)(50 * NSEC_PER_MSEC));
    if (dispatch_semaphore_wait(sem, deadline) != 0) {
        return 0u;
    }
    return available;
}

NvShareAppleHost *nv_share_apple_create(void) {
    @autoreleasepool {
        NvShareAppleHost *host = (NvShareAppleHost *)calloc(1u, sizeof(*host));
        if (host == NULL) return NULL;
        NvShareAppleState *state = [[NvShareAppleState alloc] init];
        host->state_cf = (void *)CFBridgingRetain(state);
        return host;
    }
}

void nv_share_apple_destroy(NvShareAppleHost *host) {
    if (host == NULL) return;
    @autoreleasepool {
        NvShareAppleState *state = nil;
        if (host->state_cf != NULL) {
            state = (NvShareAppleState *)CFBridgingRelease(host->state_cf);
            host->state_cf = NULL;
        }
        free(host);
        if (state != nil) {
            atomic_store(&state->destroyedAtomic, 1);
            nvShareRunOnMain(^{
                [state markDestroyedAndCancelAllOnMain];
            });
        }
    }
}

int32_t nv_share_apple_can_share(NvShareAppleHost *host, uint8_t *out_can) {
    if (out_can == NULL) return NV_SHARE_APPLE_INVALID_ARG;
    *out_can = 0u;
    if (host == NULL || host->state_cf == NULL) return NV_SHARE_APPLE_OK;
    @autoreleasepool {
        NvShareAppleState *state = (__bridge NvShareAppleState *)host->state_cf;
        if (atomic_load(&state->destroyedAtomic) != 0) {
            return NV_SHARE_APPLE_OK;
        }
        *out_can = nvProbeShareAvailableSafe();
    }
    return NV_SHARE_APPLE_OK;
}

void nv_share_apple_share(
    NvShareAppleHost *host,
    const NvShareApplePayload *payload,
    nv_share_apple_done_cb on_done,
    void *ctx) {
    if (on_done == NULL) return;
    if (host == NULL || host->state_cf == NULL || payload == NULL) {
        nvShareInvokeDone(on_done, ctx, NV_SHARE_APPLE_INVALID_ARG, NV_SHARE_OUTCOME_DISMISSED, nil);
        return;
    }
    const int has_url_field = (payload->url != NULL) ? 1 : 0;
    if (!nv_share_validate_raw_payload(
            payload->title, payload->title_len,
            payload->text, payload->text_len,
            payload->url, payload->url_len, has_url_field,
            payload->subject, payload->subject_len,
            payload->file_ptrs, payload->file_lens, payload->file_count)) {
        nvShareInvokeDone(on_done, ctx, NV_SHARE_APPLE_INVALID_ARG, NV_SHARE_OUTCOME_DISMISSED, nil);
        return;
    }

    @autoreleasepool {
        NvShareAppleState *state = (__bridge NvShareAppleState *)host->state_cf;
        if (atomic_load(&state->destroyedAtomic) != 0) {
            nvShareInvokeDone(on_done, ctx, NV_SHARE_APPLE_CANCELLED, NV_SHARE_OUTCOME_DISMISSED, nil);
            return;
        }

        NSString *text = nvShareCopyUtf8(payload->text, payload->text_len);
        NSString *urlStr = nvShareCopyUtf8(payload->url, payload->url_len);
        NSString *subject = nvShareCopyUtf8(payload->subject, payload->subject_len);
        NSMutableArray<NSString *> *filePaths = [NSMutableArray arrayWithCapacity:payload->file_count];
        for (size_t i = 0u; i < payload->file_count; ++i) {
            NSString *fp = nvShareCopyUtf8(payload->file_ptrs[i], payload->file_lens[i]);
            if (fp != nil && fp.length > 0u) {
                [filePaths addObject:fp];
            }
        }
        NSArray *items = nvBuildShareItems(text, urlStr, subject, filePaths);
        if (items.count == 0u) {
            nvShareInvokeDone(on_done, ctx, NV_SHARE_APPLE_INVALID_ARG, NV_SHARE_OUTCOME_DISMISSED, nil);
            return;
        }

        if (![NSThread isMainThread] && nvProbeShareAvailableSafe() == 0u) {
            nvShareInvokeDone(on_done, ctx, NV_SHARE_APPLE_UNSUPPORTED, NV_SHARE_OUTCOME_DISMISSED, nil);
            return;
        }

        /* Retain `state` (ARC) — never capture raw `NvShareAppleHost *host`. */
        nvShareRunOnMain(^{
            if (state.destroyed || atomic_load(&state->destroyedAtomic) != 0) {
                nvShareInvokeDone(
                    on_done, ctx, NV_SHARE_APPLE_CANCELLED, NV_SHARE_OUTCOME_DISMISSED, nil);
                return;
            }
#if TARGET_OS_OSX
            NSView *anchor = nvMacFindAnchorView();
            if (anchor == nil) {
                nvShareInvokeDone(
                    on_done, ctx, NV_SHARE_APPLE_UNSUPPORTED, NV_SHARE_OUTCOME_DISMISSED, nil);
                return;
            }
            NvMacShareSession *session = [[NvMacShareSession alloc]
                initWithSubject:subject
                         onDone:on_done
                            ctx:ctx
                       onFinish:^(NvMacShareSession *finished) {
                           [state.macSessions removeObjectIdenticalTo:finished];
                       }];
            [state.macSessions addObject:session];
            [session presentItems:items inView:anchor];
#elif TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
            UIViewController *presenter = nvIosFindTopViewController();
            if (!nvIosCanPresentOnController(presenter)) {
                nvShareInvokeDone(
                    on_done, ctx, NV_SHARE_APPLE_UNSUPPORTED, NV_SHARE_OUTCOME_DISMISSED, nil);
                return;
            }
            NvIosShareSession *session = [[NvIosShareSession alloc]
                initWithOnDone:on_done
                           ctx:ctx
                      onFinish:^(NvIosShareSession *finished) {
                          [state.iosSessions removeObjectIdenticalTo:finished];
                      }];
            UIActivityViewController *vc =
                [[UIActivityViewController alloc] initWithActivityItems:items
                                                  applicationActivities:nil];
            [session attachController:vc];
            UIPopoverPresentationController *popover = vc.popoverPresentationController;
            if (popover != nil && presenter.view != nil) {
                popover.sourceView = presenter.view;
                CGRect b = presenter.view.bounds;
                popover.sourceRect = CGRectMake(CGRectGetMidX(b), CGRectGetMidY(b), 1.0, 1.0);
                popover.permittedArrowDirections = 0;
            }
            vc.completionWithItemsHandler = ^(UIActivityType activityType,
                                              BOOL completed,
                                              NSArray *returnedItems,
                                              NSError *activityError) {
                (void)returnedItems;
                if (completed) {
                    [session settleWithStatus:NV_SHARE_APPLE_OK
                                      outcome:NV_SHARE_OUTCOME_COMPLETED
                                     activity:activityType];
                } else if (activityError != nil &&
                           !([activityError.domain isEqualToString:NSCocoaErrorDomain] &&
                             activityError.code == NSUserCancelledError)) {
                    [session settleWithStatus:NV_SHARE_APPLE_IO_ERROR
                                      outcome:NV_SHARE_OUTCOME_DISMISSED
                                     activity:activityType];
                } else {
                    [session settleWithStatus:NV_SHARE_APPLE_OK
                                      outcome:NV_SHARE_OUTCOME_DISMISSED
                                     activity:activityType];
                }
            };
            [state.iosSessions addObject:session];
            [presenter presentViewController:vc animated:YES completion:nil];
#else
            nvShareInvokeDone(
                on_done, ctx, NV_SHARE_APPLE_UNSUPPORTED, NV_SHARE_OUTCOME_DISMISSED, nil);
#endif
        });
    }
}
