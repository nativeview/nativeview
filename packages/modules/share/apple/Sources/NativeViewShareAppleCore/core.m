#import <nv/share/apple/core.h>
#import <nv/share/validation.h>

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <pthread.h>
#import <stdlib.h>
#import <string.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#elif TARGET_OS_IPHONE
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
            size_t len = (size_t)utf8.length;
            if (len > (size_t)NV_MAX_SHARE_ACTIVITY_TYPE_BYTES) {
                len = (size_t)NV_MAX_SHARE_ACTIVITY_TYPE_BYTES;
            }
            on_done(ctx, status, outcome, (const uint8_t *)utf8.bytes, len);
            return;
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

#elif TARGET_OS_IPHONE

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

#endif

struct NvShareAppleHost {
    pthread_mutex_t lock;
    int destroyed;
#if TARGET_OS_OSX
    void *active_sessions_cf; /* CFMutableArrayRef / NSMutableArray<NvMacShareSession *> */
#endif
};

static NSArray *nvBuildShareItems(
    NSString *text,
    NSString *urlStr,
    NSString *subject,
    NSArray<NSString *> *filePaths) {
    NSMutableArray *items = [NSMutableArray array];
    BOOL wrappedSubject = NO;
    if (text != nil && text.length > 0u) {
#if TARGET_OS_IPHONE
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
        NSURL *url = [NSURL URLWithString:urlStr];
        if (url != nil) {
#if TARGET_OS_IPHONE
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
        if (path.length == 0u) continue;
        NSURL *fileUrl = [path hasPrefix:@"file://"] ? [NSURL URLWithString:path]
                                                     : [NSURL fileURLWithPath:path];
        if (fileUrl != nil) {
            [items addObject:fileUrl];
        }
    }
    return items;
}

NvShareAppleHost *nv_share_apple_create(void) {
    NvShareAppleHost *host = (NvShareAppleHost *)calloc(1u, sizeof(*host));
    if (host == NULL) return NULL;
    pthread_mutex_init(&host->lock, NULL);
    host->destroyed = 0;
#if TARGET_OS_OSX
    NSMutableArray *sessions = [NSMutableArray array];
    host->active_sessions_cf = (void *)CFBridgingRetain(sessions);
#endif
    return host;
}

void nv_share_apple_destroy(NvShareAppleHost *host) {
    if (host == NULL) return;
#if TARGET_OS_OSX
    NSArray<NvMacShareSession *> *toCancel = nil;
    pthread_mutex_lock(&host->lock);
    host->destroyed = 1;
    if (host->active_sessions_cf != NULL) {
        NSMutableArray<NvMacShareSession *> *sessions =
            (__bridge NSMutableArray<NvMacShareSession *> *)host->active_sessions_cf;
        toCancel = [sessions copy];
        [sessions removeAllObjects];
    }
    pthread_mutex_unlock(&host->lock);
    for (NvMacShareSession *session in toCancel) {
        [session cancelForDestroy];
    }
    if (host->active_sessions_cf != NULL) {
        CFRelease(host->active_sessions_cf);
        host->active_sessions_cf = NULL;
    }
#else
    pthread_mutex_lock(&host->lock);
    host->destroyed = 1;
    pthread_mutex_unlock(&host->lock);
#endif
    pthread_mutex_destroy(&host->lock);
    free(host);
}

int32_t nv_share_apple_can_share(NvShareAppleHost *host, uint8_t *out_can) {
    if (out_can == NULL) return NV_SHARE_APPLE_INVALID_ARG;
    *out_can = 0u;
    if (host == NULL) return NV_SHARE_APPLE_OK;
    @autoreleasepool {
        __block uint8_t available = 0u;
        void (^probe)(void) = ^{
#if TARGET_OS_OSX
            available = nvMacFindAnchorView() != nil ? 1u : 0u;
#elif TARGET_OS_IPHONE
            available = nvIosFindTopViewController() != nil ? 1u : 0u;
#else
            available = 0u;
#endif
        };
        if ([NSThread isMainThread]) {
            probe();
        } else {
            /* Safe non-blocking probe: avoid deadlocking if caller holds a lock while main
             * queue is idle in a CLI/test binary without a running CFRunLoop. */
            if (NSThread.isMultiThreaded) {
#if TARGET_OS_OSX
                available = (NSApp != nil && NSApp.windows.count > 0u) ? 1u : 0u;
#elif TARGET_OS_IPHONE
                dispatch_sync(dispatch_get_main_queue(), probe);
#endif
            }
        }
        *out_can = available;
    }
    return NV_SHARE_APPLE_OK;
}

void nv_share_apple_share(
    NvShareAppleHost *host,
    const NvShareApplePayload *payload,
    nv_share_apple_done_cb on_done,
    void *ctx) {
    if (on_done == NULL) return;
    if (host == NULL || payload == NULL) {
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

        pthread_mutex_lock(&host->lock);
        int isDestroyed = host->destroyed;
        pthread_mutex_unlock(&host->lock);
        if (isDestroyed) {
            nvShareInvokeDone(on_done, ctx, NV_SHARE_APPLE_CANCELLED, NV_SHARE_OUTCOME_DISMISSED, nil);
            return;
        }

#if TARGET_OS_OSX
        if ([NSThread isMainThread]) {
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
                           pthread_mutex_lock(&host->lock);
                           if (!host->destroyed && host->active_sessions_cf != NULL) {
                               NSMutableArray *sessions =
                                   (__bridge NSMutableArray *)host->active_sessions_cf;
                               [sessions removeObjectIdenticalTo:finished];
                           }
                           pthread_mutex_unlock(&host->lock);
                       }];
            pthread_mutex_lock(&host->lock);
            if (!host->destroyed && host->active_sessions_cf != NULL) {
                NSMutableArray *sessions = (__bridge NSMutableArray *)host->active_sessions_cf;
                [sessions addObject:session];
            }
            pthread_mutex_unlock(&host->lock);
            [session presentItems:items inView:anchor];
        } else {
            if (NSApp == nil || NSApp.windows.count == 0u) {
                nvShareInvokeDone(
                    on_done, ctx, NV_SHARE_APPLE_UNSUPPORTED, NV_SHARE_OUTCOME_DISMISSED, nil);
                return;
            }
            nvShareRunOnMain(^{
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
                               pthread_mutex_lock(&host->lock);
                               if (!host->destroyed && host->active_sessions_cf != NULL) {
                                   NSMutableArray *sessions =
                                       (__bridge NSMutableArray *)host->active_sessions_cf;
                                   [sessions removeObjectIdenticalTo:finished];
                               }
                               pthread_mutex_unlock(&host->lock);
                           }];
                pthread_mutex_lock(&host->lock);
                if (!host->destroyed && host->active_sessions_cf != NULL) {
                    NSMutableArray *sessions = (__bridge NSMutableArray *)host->active_sessions_cf;
                    [sessions addObject:session];
                }
                pthread_mutex_unlock(&host->lock);
                [session presentItems:items inView:anchor];
            });
        }
#elif TARGET_OS_IPHONE
        nvShareRunOnMain(^{
            UIViewController *presenter = nvIosFindTopViewController();
            if (presenter == nil) {
                nvShareInvokeDone(
                    on_done, ctx, NV_SHARE_APPLE_UNSUPPORTED, NV_SHARE_OUTCOME_DISMISSED, nil);
                return;
            }
            UIActivityViewController *vc =
                [[UIActivityViewController alloc] initWithActivityItems:items
                                                  applicationActivities:nil];
            UIPopoverPresentationController *popover = vc.popoverPresentationController;
            if (popover != nil && presenter.view != nil) {
                popover.sourceView = presenter.view;
                CGRect b = presenter.view.bounds;
                popover.sourceRect = CGRectMake(CGRectGetMidX(b), CGRectGetMidY(b), 1.0, 1.0);
                popover.permittedArrowDirections = 0;
            }
            __block BOOL settled = NO;
            vc.completionWithItemsHandler = ^(UIActivityType activityType,
                                              BOOL completed,
                                              NSArray *returnedItems,
                                              NSError *activityError) {
                (void)returnedItems;
                if (settled) return;
                settled = YES;
                if (completed) {
                    nvShareInvokeDone(
                        on_done, ctx, NV_SHARE_APPLE_OK, NV_SHARE_OUTCOME_COMPLETED, activityType);
                } else if (activityError != nil &&
                           !([activityError.domain isEqualToString:NSCocoaErrorDomain] &&
                             activityError.code == NSUserCancelledError)) {
                    nvShareInvokeDone(
                        on_done, ctx, NV_SHARE_APPLE_IO_ERROR, NV_SHARE_OUTCOME_DISMISSED,
                        activityType);
                } else {
                    nvShareInvokeDone(
                        on_done, ctx, NV_SHARE_APPLE_OK, NV_SHARE_OUTCOME_DISMISSED, activityType);
                }
            };
            [presenter presentViewController:vc animated:YES completion:nil];
        });
#else
        nvShareInvokeDone(on_done, ctx, NV_SHARE_APPLE_UNSUPPORTED, NV_SHARE_OUTCOME_DISMISSED, nil);
#endif
    }
}
