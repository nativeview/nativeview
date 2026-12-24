#import <Foundation/Foundation.h>
#import <objc/message.h>
#import <objc/runtime.h>

#include <errno.h>
#include <fcntl.h>
#include <os/lock.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "nv/widgets/chrono_archive/interceptor.h"
#if defined(__clang__) && defined(__has_feature) && __has_feature(modules)
#pragma clang module import CNvAbi
#else
#include <nv/host/private_api.h>
#endif

static os_unfair_lock g_cb_lock = OS_UNFAIR_LOCK_INIT;
static NvChronoSpliceCallback g_splice_cb = NULL;
static void *g_splice_ctx = NULL;

static _Atomic uint64_t g_timeline_hooked = 0;
static _Atomic uint64_t g_placeholder_hooked = 0;
static _Atomic uint64_t g_spliced = 0;
static _Atomic uint64_t g_passthrough = 0;
static _Atomic uint64_t g_write_errors = 0;

static const void *kStagingStateKey = &kStagingStateKey;

@interface NvChronoStagingState : NSObject {
@public
    os_unfair_lock _lock;
}
@property (nonatomic, assign) int realFd;
@property (nonatomic, assign) int stagingFd;
@property (nonatomic, assign) BOOL isPlaceholder;
@property (nonatomic, copy, nullable) NSString *widgetKind;
@property (nonatomic, assign) int64_t widgetFamily;
@end

@implementation NvChronoStagingState
- (instancetype)init {
    self = [super init];
    if (self) {
        _lock = OS_UNFAIR_LOCK_INIT;
        _realFd = -1;
        _stagingFd = -1;
    }
    return self;
}

- (void)dealloc {
    os_unfair_lock_lock(&_lock);
    int fd = _stagingFd;
    _stagingFd = -1;
    os_unfair_lock_unlock(&_lock);
    if (fd >= 0) {
        close(fd);
    }
}
@end

static Class g_concrete_fh_class = Nil;
static _Atomic(IMP) g_orig_timeline_init_with_coder = NULL;
static _Atomic(IMP) g_orig_placeholder_init_with_coder = NULL;
static _Atomic(IMP) g_orig_file_descriptor = NULL;
static _Atomic(IMP) g_orig_truncate_at_offset = NULL;
static _Atomic(IMP) g_orig_close_and_return_error = NULL;

static BOOL write_all_fd(int fd, const uint8_t *bytes, size_t len, size_t *out_written) {
    size_t written = 0;
    while (written < len) {
        ssize_t n = write(fd, bytes + written, len - written);
        if (n < 0) {
            if (errno == EINTR || errno == EAGAIN) {
                continue;
            }
            if (out_written) *out_written = written;
            return NO;
        }
        if (n == 0) {
            if (out_written) *out_written = written;
            return NO;
        }
        written += (size_t)n;
    }
    if (out_written) *out_written = written;
    return YES;
}

static NSData * _Nullable read_all_staging_fd(int fd) {
    off_t end_off = lseek(fd, 0, SEEK_END);
    if (end_off <= 0) {
        return [NSData data];
    }
    if (lseek(fd, 0, SEEK_SET) < 0) {
        return nil;
    }
    NSMutableData *buf = [NSMutableData dataWithLength:(NSUInteger)end_off];
    if (!buf) {
        return nil;
    }
    uint8_t *dst = (uint8_t *)buf.mutableBytes;
    size_t total = 0;
    size_t target = (size_t)end_off;
    while (total < target) {
        ssize_t n = read(fd, dst + total, target - total);
        if (n < 0) {
            if (errno == EINTR || errno == EAGAIN) {
                continue;
            }
            return nil;
        }
        if (n == 0) {
            break;
        }
        total += (size_t)n;
    }
    buf.length = total;
    return buf;
}

static int create_anonymous_staging_fd(void) {
    NSString *tmpl = [NSTemporaryDirectory() stringByAppendingPathComponent:@"nv-chrono-stage-XXXXXX"];
    const char *utf8 = tmpl.fileSystemRepresentation;
    if (!utf8) {
        return -1;
    }
    size_t len = strlen(utf8);
    char *path = (char *)malloc(len + 1);
    if (!path) {
        return -1;
    }
    memcpy(path, utf8, len + 1);
    int fd = mkstemp(path);
    if (fd >= 0) {
        unlink(path);
    }
    free(path);
    return fd;
}

static void attach_staging_state_for_request(id request, BOOL isPlaceholder) {
    if (!request) {
        return;
    }
    Class cls = object_getClass(request);
    Ivar fhIvar = class_getInstanceVariable(cls, "fileHandle");
    if (!fhIvar) {
        return;
    }
    const uint8_t *base = (const uint8_t *)(__bridge const void *)request;
    void *rawFH = NULL;
    memcpy(&rawFH, base + ivar_getOffset(fhIvar), sizeof(rawFH));
    NSFileHandle *realFH = (__bridge NSFileHandle *)rawFH;
    IMP origFdImp = atomic_load_explicit(&g_orig_file_descriptor, memory_order_acquire);
    if (!realFH || !origFdImp || !g_concrete_fh_class || ![realFH isKindOfClass:g_concrete_fh_class]) {
        return;
    }
    if (objc_getAssociatedObject(realFH, kStagingStateKey) != nil) {
        return;
    }

    int realFd = ((int (*)(id, SEL))origFdImp)(realFH, @selector(fileDescriptor));
    if (realFd < 0) {
        return;
    }
    int stagingFd = create_anonymous_staging_fd();
    if (stagingFd < 0) {
        return;
    }

    NvChronoStagingState *state = [NvChronoStagingState new];
    state.realFd = realFd;
    state.stagingFd = stagingFd;
    state.isPlaceholder = isPlaceholder;
    state.widgetFamily = 0;

    // On TimelineRequest, `widget` is an Objective-C `CHSWidget` exposing `-kind` and `-family`.
    if (!isPlaceholder) {
        Ivar widgetIvar = class_getInstanceVariable(cls, "widget");
        if (widgetIvar) {
            void *rawWidget = NULL;
            memcpy(&rawWidget, base + ivar_getOffset(widgetIvar), sizeof(rawWidget));
            id widgetObj = (__bridge id)rawWidget;
            if (widgetObj) {
                SEL kindSel = NSSelectorFromString(@"kind");
                if ([widgetObj respondsToSelector:kindSel]) {
                    id kindVal = ((id (*)(id, SEL))objc_msgSend)(widgetObj, kindSel);
                    if ([kindVal isKindOfClass:[NSString class]]) {
                        state.widgetKind = (NSString *)kindVal;
                    }
                }
                SEL familySel = NSSelectorFromString(@"family");
                if ([widgetObj respondsToSelector:familySel]) {
                    state.widgetFamily =
                        (int64_t)((NSInteger (*)(id, SEL))objc_msgSend)(widgetObj, familySel);
                }
            }
        }
    }

    objc_setAssociatedObject(realFH, kStagingStateKey, state, OBJC_ASSOCIATION_RETAIN);
    if (isPlaceholder) {
        atomic_fetch_add(&g_placeholder_hooked, 1);
    } else {
        atomic_fetch_add(&g_timeline_hooked, 1);
    }
}

static id swizzled_timeline_init_with_coder(id self, SEL _cmd, NSCoder *coder) {
    IMP orig = atomic_load_explicit(&g_orig_timeline_init_with_coder, memory_order_acquire);
    id obj = ((id (*)(id, SEL, NSCoder *))orig)(self, _cmd, coder);
    attach_staging_state_for_request(obj, NO);
    return obj;
}

static id swizzled_placeholder_init_with_coder(id self, SEL _cmd, NSCoder *coder) {
    IMP orig = atomic_load_explicit(&g_orig_placeholder_init_with_coder, memory_order_acquire);
    id obj = ((id (*)(id, SEL, NSCoder *))orig)(self, _cmd, coder);
    attach_staging_state_for_request(obj, YES);
    return obj;
}

static int swizzled_file_descriptor(id self, SEL _cmd) {
    NvChronoStagingState *state = objc_getAssociatedObject(self, kStagingStateKey);
    if (state) {
        os_unfair_lock_lock(&state->_lock);
        int fd = state.stagingFd;
        os_unfair_lock_unlock(&state->_lock);
        if (fd >= 0) {
            return fd;
        }
    }
    IMP orig = atomic_load_explicit(&g_orig_file_descriptor, memory_order_acquire);
    return ((int (*)(id, SEL))orig)(self, _cmd);
}

static BOOL swizzled_truncate_at_offset(id self, SEL _cmd, unsigned long long offset, NSError **error) {
    NvChronoStagingState *state = objc_getAssociatedObject(self, kStagingStateKey);
    if (state) {
        os_unfair_lock_lock(&state->_lock);
        int fd = state.stagingFd;
        if (fd >= 0) {
            BOOL ok = (ftruncate(fd, (off_t)offset) == 0 && lseek(fd, (off_t)offset, SEEK_SET) >= 0);
            int savedErrno = errno;
            os_unfair_lock_unlock(&state->_lock);
            if (!ok && error) {
                *error = [NSError errorWithDomain:NSPOSIXErrorDomain code:savedErrno userInfo:nil];
            }
            return ok;
        }
        os_unfair_lock_unlock(&state->_lock);
    }
    IMP orig = atomic_load_explicit(&g_orig_truncate_at_offset, memory_order_acquire);
    return ((BOOL (*)(id, SEL, unsigned long long, NSError **))orig)(
        self, _cmd, offset, error
    );
}

static BOOL swizzled_close_and_return_error(id self, SEL _cmd, NSError **error) {
    NvChronoStagingState *state = objc_getAssociatedObject(self, kStagingStateKey);
    if (state) {
        os_unfair_lock_lock(&state->_lock);
        int stagingFd = state.stagingFd;
        int realFd = state.realFd;
        state.stagingFd = -1;
        os_unfair_lock_unlock(&state->_lock);
        if (stagingFd >= 0) {
            objc_setAssociatedObject(self, kStagingStateKey, nil, OBJC_ASSOCIATION_RETAIN);
            NSData *dummy = read_all_staging_fd(stagingFd);
            close(stagingFd);

            os_unfair_lock_lock(&g_cb_lock);
            NvChronoSpliceCallback cb = g_splice_cb;
            void *ctx = g_splice_ctx;
            os_unfair_lock_unlock(&g_cb_lock);

            BOOL attemptedWrite = NO;
            BOOL wroteReplacement = NO;
            size_t bytesWritten = 0;
            if (cb && dummy && dummy.length > 0) {
                const char *kindUtf8 = state.widgetKind ? state.widgetKind.UTF8String : NULL;
                NvChronoOwnedBytes replacement = cb(
                    (const uint8_t *)dummy.bytes,
                    (size_t)dummy.length,
                    state.isPlaceholder ? true : false,
                    kindUtf8,
                    state.widgetFamily,
                    ctx
                );
                if (replacement.ptr && replacement.len > 0) {
                    attemptedWrite = YES;
                    BOOL ok = write_all_fd(realFd, replacement.ptr, replacement.len, &bytesWritten);
                    if (replacement.release_fn) {
                        replacement.release_fn(replacement.release_ctx);
                    }
                    if (ok) {
                        wroteReplacement = YES;
                        atomic_fetch_add(&g_spliced, 1);
                    } else {
                        atomic_fetch_add(&g_write_errors, 1);
                    }
                } else if (replacement.release_fn) {
                    replacement.release_fn(replacement.release_ctx);
                }
            }

            // Never append fallback dummy bytes if replacement already wrote partial bytes.
            if (!wroteReplacement && (!attemptedWrite || bytesWritten == 0) && dummy && dummy.length > 0) {
                if (write_all_fd(realFd, (const uint8_t *)dummy.bytes, (size_t)dummy.length, NULL)) {
                    atomic_fetch_add(&g_passthrough, 1);
                } else {
                    atomic_fetch_add(&g_write_errors, 1);
                }
            }
        }
    }
    IMP orig = atomic_load_explicit(&g_orig_close_and_return_error, memory_order_acquire);
    return ((BOOL (*)(id, SEL, NSError **))orig)(self, _cmd, error);
}

static BOOL swizzle_instance_method(Class cls, SEL sel, IMP replacement, _Atomic(IMP) *outOriginal) {
    if (!cls) {
        return NO;
    }
    Method m = class_getInstanceMethod(cls, sel);
    if (!m) {
        return NO;
    }
    IMP orig = method_getImplementation(m);
    if (!orig) {
        return NO;
    }
    // Store original IMP with release ordering BEFORE installing replacement so concurrent
    // callers on other threads never observe a NULL original IMP.
    atomic_store_explicit(outOriginal, orig, memory_order_release);
    // Scope override strictly to `cls` (never mutate a shared superclass Method).
    const char *types = method_getTypeEncoding(m);
    if (!class_addMethod(cls, sel, replacement, types)) {
        method_setImplementation(m, replacement);
    }
    return YES;
}

bool nv_chrono_interceptor_install(NvChronoSpliceCallback callback, void *user_ctx) {
    nv_chrono_interceptor_set_callback(callback, user_ctx);
#if !NV_ALLOW_PRIVATE_APIS
    return false;
#else
    if (!nv_private_apis_allowed()) return false;

    static dispatch_once_t onceToken;
    static BOOL installed = NO;
    dispatch_once(&onceToken, ^{
        Class concreteFH = NSClassFromString(@"NSConcreteFileHandle");
        g_concrete_fh_class = concreteFH;
        Class timelineReq = NSClassFromString(@"_TtC9WidgetKit15TimelineRequest");
        Class placeholderReq = NSClassFromString(@"_TtC9WidgetKit18PlaceholderRequest");

        BOOL fhOk =
            swizzle_instance_method(
                concreteFH,
                @selector(fileDescriptor),
                (IMP)swizzled_file_descriptor,
                &g_orig_file_descriptor
            ) &&
            swizzle_instance_method(
                concreteFH,
                @selector(truncateAtOffset:error:),
                (IMP)swizzled_truncate_at_offset,
                &g_orig_truncate_at_offset
            ) &&
            swizzle_instance_method(
                concreteFH,
                @selector(closeAndReturnError:),
                (IMP)swizzled_close_and_return_error,
                &g_orig_close_and_return_error
            );

        BOOL tlOk = swizzle_instance_method(
            timelineReq,
            @selector(initWithCoder:),
            (IMP)swizzled_timeline_init_with_coder,
            &g_orig_timeline_init_with_coder
        );
        BOOL phOk = swizzle_instance_method(
            placeholderReq,
            @selector(initWithCoder:),
            (IMP)swizzled_placeholder_init_with_coder,
            &g_orig_placeholder_init_with_coder
        );

        installed = fhOk && (tlOk || phOk);
    });
    return installed;
#endif
}

void nv_chrono_interceptor_set_callback(NvChronoSpliceCallback callback, void *user_ctx) {
    os_unfair_lock_lock(&g_cb_lock);
    g_splice_cb = callback;
    g_splice_ctx = user_ctx;
    os_unfair_lock_unlock(&g_cb_lock);
}

NvChronoInterceptorStats nv_chrono_interceptor_stats(void) {
    NvChronoInterceptorStats s;
    s.timeline_requests_hooked = atomic_load(&g_timeline_hooked);
    s.placeholder_requests_hooked = atomic_load(&g_placeholder_hooked);
    s.archives_spliced = atomic_load(&g_spliced);
    s.archives_passthrough = atomic_load(&g_passthrough);
    s.write_errors = atomic_load(&g_write_errors);
    return s;
}
