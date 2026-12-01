#import "nve_filesystem_apple_core.h"
#include "../../../cxx/include/nve/filesystem/filesystem_helpers_c.h"

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <dispatch/dispatch.h>
#import <pthread.h>
#import <stdlib.h>
#import <string.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#elif TARGET_OS_IPHONE && !TARGET_OS_WATCH && !TARGET_OS_TV
#import <UIKit/UIKit.h>
#endif

#if !__has_feature(objc_arc)
#error "nve_filesystem_apple_core.m requires ARC (-fobjc-arc)"
#endif

#ifdef NVE_FILESYSTEM_APPLE_RUST_BUILD
/* Keep Objective-C runtime class names distinct when a host loads both a Rust
 * cdylib (which compiles this file via build.rs) and libnve_os_modules / native
 * Apple host targets in the same process. */
#define NveFsAppleDocPickerDelegate NveFsAppleRustDocPickerDelegate
#define NveFsApplePendingOp NveFsAppleRustPendingOp
#define NveFsAppleHostImpl NveFsAppleRustHostImpl
#endif

static NSString* nve_nsstring_utf8(const char* ptr, size_t len) {
  if (ptr == NULL || len == 0u) return nil;
  return [[NSString alloc] initWithBytes:ptr length:len encoding:NSUTF8StringEncoding];
}

static void nve_emit_nsstring_path(
    NSString* path,
    BOOL strip_slash,
    nve_fs_apple_str_cb on_path,
    void* ctx) {
  if (path == nil || on_path == NULL) return;
  char stack_buf[1024];
  const char* utf8 = NULL;
  size_t len = 0u;
  if ([path getCString:stack_buf maxLength:sizeof(stack_buf) encoding:NSUTF8StringEncoding]) {
    utf8 = stack_buf;
    len = strlen(stack_buf);
  } else {
    utf8 = [path UTF8String];
    if (utf8 == NULL) return;
    len = strlen(utf8);
  }
  if (strip_slash) {
    len = nve_fs_c_strip_trailing_slash_len(utf8, len);
  }
  on_path(ctx, (const uint8_t*)utf8, len);
}

static BOOL nve_is_valid_mime_token(const char* s, size_t len) {
  if (len == 0u) return NO;
  for (size_t i = 0u; i < len; ++i) {
    unsigned char c = (unsigned char)s[i];
    BOOL ok = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') ||
              c == '.' || c == '+' || c == '-' || c == '_';
    if (!ok) return NO;
  }
  return YES;
}

static NSArray<UTType*>* nve_content_types_from_filters(
    const NveFsAppleFilter* filters,
    size_t filter_count) {
  if (filters == NULL || filter_count == 0u) return @[];
  NSMutableArray<UTType*>* types = [NSMutableArray array];
  for (size_t i = 0u; i < filter_count; ++i) {
    const NveFsAppleFilter* f = &filters[i];
    if (f->extensions == NULL || f->extension_lens == NULL) continue;
    for (size_t j = 0u; j < f->extension_count; ++j) {
      const char* raw = f->extensions[j];
      size_t raw_len = f->extension_lens[j];
      if (raw == NULL || raw_len == 0u) continue;
      if (nve_fs_c_is_wildcard_ext(raw, raw_len) != 0u) {
        return @[];
      }
      size_t start = 0u;
      size_t len = 0u;
      UTType* ut = nil;
      if (nve_fs_c_sanitize_extension(raw, raw_len, &start, &len) != 0u) {
        NSString* ext = nve_nsstring_utf8(raw + start, len);
        if (ext.length > 0u) {
          ut = [UTType typeWithFilenameExtension:ext];
        }
      } else {
        /* Support explicit MIME types such as "image/png" or "application/pdf". */
        size_t s = 0u;
        size_t e = raw_len;
        while (s < e && (raw[s] == ' ' || raw[s] == '\t')) ++s;
        while (e > s && (raw[e - 1u] == ' ' || raw[e - 1u] == '\t')) --e;
        const char* slash = (const char*)memchr(raw + s, '/', e - s);
        if (slash != NULL) {
          size_t lhs = (size_t)(slash - (raw + s));
          size_t rhs = (size_t)((raw + e) - (slash + 1));
          if (nve_is_valid_mime_token(raw + s, lhs) && nve_is_valid_mime_token(slash + 1, rhs)) {
            NSString* mime = nve_nsstring_utf8(raw + s, e - s);
            if (mime.length > 0u) {
              UTType* candidate = [UTType typeWithMIMEType:mime];
              if (candidate != nil && !candidate.dynamic) {
                ut = candidate;
              }
            }
          }
        }
      }
      if (ut != nil && ![types containsObject:ut]) {
        [types addObject:ut];
      }
    }
  }
  return types;
}

static void nve_invoke_pick_urls(
    NSArray<NSURL*>* urls,
    nve_fs_apple_pick_done_cb on_done,
    void* ctx) {
  if (on_done == NULL) return;
  NSUInteger total = urls.count;
  if (total == 0u) {
    on_done(ctx, NVE_FS_APPLE_OK, NULL, NULL, 0u);
    return;
  }
  const uint8_t* stack_ptrs[16];
  size_t stack_lens[16];
  const uint8_t** ptrs = stack_ptrs;
  size_t* lens = stack_lens;
  if (total > 16u) {
    ptrs = (const uint8_t**)malloc((size_t)total * sizeof(const uint8_t*));
    lens = (size_t*)malloc((size_t)total * sizeof(size_t));
    if (ptrs == NULL || lens == NULL) {
      free(ptrs);
      free(lens);
      on_done(ctx, NVE_FS_APPLE_IO_ERROR, NULL, NULL, 0u);
      return;
    }
  }
  NSMutableArray<NSData*>* backing = [NSMutableArray arrayWithCapacity:total];
  size_t count = 0u;
  for (NSURL* u in urls) {
    NSString* p = u.path;
    if (p.length == 0u) continue;
    NSData* d = [p dataUsingEncoding:NSUTF8StringEncoding];
    if (d == nil || d.length == 0u) continue;
    [backing addObject:d];
    ptrs[count] = (const uint8_t*)d.bytes;
    lens[count] = (size_t)d.length;
    ++count;
  }
  on_done(ctx, NVE_FS_APPLE_OK, count > 0u ? ptrs : NULL, count > 0u ? lens : NULL, count);
  if (ptrs != stack_ptrs) free(ptrs);
  if (lens != stack_lens) free(lens);
}

static void nve_invoke_save_url(
    NSURL* url,
    nve_fs_apple_save_done_cb on_done,
    void* ctx) {
  if (on_done == NULL) return;
  NSString* p = url.path;
  if (p.length == 0u) {
    on_done(ctx, NVE_FS_APPLE_OK, NULL, 0u, 0u);
    return;
  }
  NSData* d = [p dataUsingEncoding:NSUTF8StringEncoding];
  if (d == nil || d.length == 0u) {
    on_done(ctx, NVE_FS_APPLE_OK, NULL, 0u, 0u);
    return;
  }
  on_done(ctx, NVE_FS_APPLE_OK, (const uint8_t*)d.bytes, (size_t)d.length, 1u);
}

#if TARGET_OS_IPHONE && !TARGET_OS_WATCH && !TARGET_OS_TV
@interface NveFsAppleDocPickerDelegate : NSObject <UIDocumentPickerDelegate>
- (instancetype)initWithOnPick:(void (^)(NSArray<NSURL*>*))onPick
                      onCancel:(void (^)(void))onCancel;
@end

@implementation NveFsAppleDocPickerDelegate {
  void (^_onPick)(NSArray<NSURL*>*);
  void (^_onCancel)(void);
}

- (instancetype)initWithOnPick:(void (^)(NSArray<NSURL*>*))onPick
                      onCancel:(void (^)(void))onCancel {
  if ((self = [super init])) {
    _onPick = [onPick copy];
    _onCancel = [onCancel copy];
  }
  return self;
}

- (void)documentPicker:(UIDocumentPickerViewController*)controller
    didPickDocumentsAtURLs:(NSArray<NSURL*>*)urls {
  (void)controller;
  if (_onPick) _onPick(urls);
}

- (void)documentPickerWasCancelled:(UIDocumentPickerViewController*)controller {
  (void)controller;
  if (_onCancel) _onCancel();
}
@end

static UIViewController* nve_fs_active_presenter(void) {
  UIWindow* key_window = nil;
  for (UIScene* scene in UIApplication.sharedApplication.connectedScenes) {
    if (![scene isKindOfClass:[UIWindowScene class]]) continue;
    UIWindowScene* ws = (UIWindowScene*)scene;
    for (UIWindow* w in ws.windows) {
      if (w.isKeyWindow) {
        key_window = w;
        break;
      }
      if (key_window == nil && !w.hidden) {
        key_window = w;
      }
    }
    if (key_window != nil && key_window.isKeyWindow) break;
  }
  UIViewController* vc = key_window.rootViewController;
  while (vc.presentedViewController != nil) {
    vc = vc.presentedViewController;
  }
  return vc;
}

static NSString* nve_fs_sanitize_ios_filename(NSString* raw_name) {
  if (raw_name.length == 0u) return @"untitled";
  NSString* base = [raw_name lastPathComponent];
  if (base.length == 0u || [base isEqualToString:@"."] || [base isEqualToString:@".."] ||
      [base isEqualToString:@"/"]) {
    return @"untitled";
  }
  return base;
}
#endif

@interface NveFsApplePendingOp : NSObject
@property(nonatomic, assign) BOOL isSave;
@property(nonatomic, assign) nve_fs_apple_pick_done_cb pickCb;
@property(nonatomic, assign) nve_fs_apple_save_done_cb saveCb;
@property(nonatomic, assign) void* ctx;
#if TARGET_OS_OSX
@property(nonatomic, weak) NSSavePanel* panel;
#elif TARGET_OS_IPHONE && !TARGET_OS_WATCH && !TARGET_OS_TV
@property(nonatomic, weak) UIDocumentPickerViewController* picker;
@property(nonatomic, strong) NveFsAppleDocPickerDelegate* delegate;
@property(nonatomic, copy) NSString* tempDir;
#endif
@end

@implementation NveFsApplePendingOp
- (void)invokeCancelled {
  if (self.isSave) {
    nve_fs_apple_save_done_cb cb = self.saveCb;
    self.saveCb = NULL;
    if (cb != NULL) cb(self.ctx, NVE_FS_APPLE_CANCELLED, NULL, 0u, 0u);
  } else {
    nve_fs_apple_pick_done_cb cb = self.pickCb;
    self.pickCb = NULL;
    if (cb != NULL) cb(self.ctx, NVE_FS_APPLE_CANCELLED, NULL, NULL, 0u);
  }
}

- (void)dismissOnMainAnimated:(BOOL)animated {
#if TARGET_OS_OSX
  (void)animated;
  NSSavePanel* panel = self.panel;
  if (panel != nil) [panel cancel:nil];
#elif TARGET_OS_IPHONE && !TARGET_OS_WATCH && !TARGET_OS_TV
  UIDocumentPickerViewController* picker = self.picker;
  if (picker != nil) [picker dismissViewControllerAnimated:animated completion:nil];
  if (self.tempDir.length > 0u) {
    [NSFileManager.defaultManager removeItemAtPath:self.tempDir error:nil];
  }
#else
  (void)animated;
#endif
}
@end

@interface NveFsAppleHostImpl : NSObject {
 @public
  pthread_mutex_t _mu;
  NSMutableDictionary<NSNumber*, NveFsApplePendingOp*>* _pending;
  BOOL _destroyed;
}
- (BOOL)isPendingOp:(NveFsApplePendingOp*)op forRequestId:(uint64_t)request_id;
- (NveFsApplePendingOp*)takePendingOp:(NveFsApplePendingOp*)expected forRequestId:(uint64_t)request_id;
@end

@implementation NveFsAppleHostImpl
- (instancetype)init {
  if ((self = [super init])) {
    pthread_mutex_init(&_mu, NULL);
    _pending = [NSMutableDictionary dictionary];
    _destroyed = NO;
  }
  return self;
}

- (void)dealloc {
  pthread_mutex_destroy(&_mu);
}

- (BOOL)isPendingOp:(NveFsApplePendingOp*)op forRequestId:(uint64_t)request_id {
  pthread_mutex_lock(&_mu);
  BOOL match = (!_destroyed && _pending[@(request_id)] == op);
  pthread_mutex_unlock(&_mu);
  return match;
}

- (NveFsApplePendingOp*)takePendingOp:(NveFsApplePendingOp*)expected forRequestId:(uint64_t)request_id {
  pthread_mutex_lock(&_mu);
  NSNumber* key = @(request_id);
  NveFsApplePendingOp* cur = _pending[key];
  if (cur != nil && (expected == nil || cur == expected)) {
    [_pending removeObjectForKey:key];
  } else {
    cur = nil;
  }
  pthread_mutex_unlock(&_mu);
  return cur;
}
@end

#if TARGET_OS_OSX
static NSOpenPanel* nve_configure_open_panel(
    NSString* title,
    NSString* initialDir,
    NSArray<UTType*>* types,
    BOOL allowMultiple,
    BOOL pickDirs) {
  (void)[NSApplication sharedApplication];
  NSOpenPanel* panel = [NSOpenPanel openPanel];
  if (title.length > 0u) panel.title = title;
  if (initialDir.length > 0u) {
    panel.directoryURL = [NSURL fileURLWithPath:initialDir isDirectory:YES];
  }
  panel.allowsMultipleSelection = allowMultiple;
  panel.canChooseFiles = !pickDirs;
  panel.canChooseDirectories = pickDirs;
  if (types.count > 0u && !pickDirs) {
    panel.allowedContentTypes = types;
  }
  return panel;
}

static NSSavePanel* nve_configure_save_panel(
    NSString* title,
    NSString* defaultName,
    NSString* initialDir,
    NSArray<UTType*>* types) {
  (void)[NSApplication sharedApplication];
  NSSavePanel* panel = [NSSavePanel savePanel];
  if (title.length > 0u) panel.title = title;
  if (defaultName.length > 0u) panel.nameFieldStringValue = defaultName;
  if (initialDir.length > 0u) {
    panel.directoryURL = [NSURL fileURLWithPath:initialDir isDirectory:YES];
  }
  if (types.count > 0u) {
    panel.allowedContentTypes = types;
  }
  return panel;
}
#endif

uint8_t nve_fs_apple_sanitize_extension(
    const uint8_t* raw,
    size_t raw_len,
    size_t* out_start,
    size_t* out_len) {
  return nve_fs_c_sanitize_extension((const char*)raw, raw_len, out_start, out_len);
}

int32_t nve_fs_apple_standard_path(uint8_t kind, nve_fs_apple_str_cb on_path, void* ctx) {
  if (on_path == NULL) return NVE_FS_APPLE_INVALID_ARG;
  @autoreleasepool {
    if (kind == NVE_FS_STD_TEMP) {
      NSString* tmp = NSTemporaryDirectory();
      if (tmp.length == 0u) return NVE_FS_APPLE_IO_ERROR;
      nve_emit_nsstring_path(tmp, YES, on_path, ctx);
      return NVE_FS_APPLE_OK;
    }

    NSSearchPathDirectory dir = NSApplicationSupportDirectory;
    switch (kind) {
      case NVE_FS_STD_DATA: dir = NSApplicationSupportDirectory; break;
      case NVE_FS_STD_CACHE: dir = NSCachesDirectory; break;
      case NVE_FS_STD_CONFIG: dir = NSLibraryDirectory; break;
      case NVE_FS_STD_DOCUMENTS: dir = NSDocumentDirectory; break;
      case NVE_FS_STD_DOWNLOADS:
#if TARGET_OS_OSX
        dir = NSDownloadsDirectory;
        break;
#else
        return NVE_FS_APPLE_UNSUPPORTED;
#endif
      default:
        return NVE_FS_APPLE_INVALID_ARG;
    }

    NSArray<NSURL*>* urls = [NSFileManager.defaultManager URLsForDirectory:dir inDomains:NSUserDomainMask];
    NSURL* url = urls.firstObject;
    if (url == nil || url.path.length == 0u) return NVE_FS_APPLE_IO_ERROR;
    if (kind == NVE_FS_STD_CONFIG) {
      url = [url URLByAppendingPathComponent:@"Preferences" isDirectory:YES];
    }
    nve_emit_nsstring_path(url.path, YES, on_path, ctx);
    return NVE_FS_APPLE_OK;
  }
}

NveFsAppleHost* nve_fs_apple_host_create(void) {
  @autoreleasepool {
    NveFsAppleHostImpl* impl = [[NveFsAppleHostImpl alloc] init];
    return (NveFsAppleHost*)CFBridgingRetain(impl);
  }
}

void nve_fs_apple_host_destroy(NveFsAppleHost* host) {
  if (host == NULL) return;
  @autoreleasepool {
    NveFsAppleHostImpl* impl = (NveFsAppleHostImpl*)CFBridgingRelease(host);
    NSArray<NveFsApplePendingOp*>* ops = nil;
    pthread_mutex_lock(&impl->_mu);
    impl->_destroyed = YES;
    ops = impl->_pending.allValues;
    [impl->_pending removeAllObjects];
    pthread_mutex_unlock(&impl->_mu);

    for (NveFsApplePendingOp* op in ops) {
      [op invokeCancelled];
    }
    if (ops.count > 0u) {
      dispatch_async(dispatch_get_main_queue(), ^{
        @autoreleasepool {
          for (NveFsApplePendingOp* op in ops) {
            [op dismissOnMainAnimated:NO];
          }
        }
      });
    }
  }
}

void nve_fs_apple_pick_files_async(
    NveFsAppleHost* host,
    uint64_t request_id,
    const NveFsApplePickOpts* opts,
    nve_fs_apple_pick_done_cb on_done,
    void* ctx) {
  if (host == NULL || opts == NULL) {
    if (on_done != NULL) on_done(ctx, NVE_FS_APPLE_INVALID_ARG, NULL, NULL, 0u);
    return;
  }
#if !TARGET_OS_OSX && !(TARGET_OS_IPHONE && !TARGET_OS_WATCH && !TARGET_OS_TV)
  (void)request_id;
  if (on_done != NULL) on_done(ctx, NVE_FS_APPLE_UNSUPPORTED, NULL, NULL, 0u);
  return;
#else
  @autoreleasepool {
    NveFsAppleHostImpl* impl = (__bridge NveFsAppleHostImpl*)host;
    NSString* title = nve_nsstring_utf8(opts->title, opts->title_len);
    NSString* initialDir = nve_nsstring_utf8(opts->initial_dir, opts->initial_dir_len);
    NSArray<UTType*>* types = nve_content_types_from_filters(opts->filters, opts->filter_count);
    BOOL allowMultiple = opts->allow_multiple != 0u;
    BOOL pickDirs = opts->pick_directories != 0u;
    __weak id weakParent = opts->parent_handle != NULL ? (__bridge id)opts->parent_handle : nil;

    NveFsApplePendingOp* op = [[NveFsApplePendingOp alloc] init];
    op.isSave = NO;
    op.pickCb = on_done;
    op.ctx = ctx;

    NveFsApplePendingOp* displaced = nil;
    BOOL destroyed = NO;
    pthread_mutex_lock(&impl->_mu);
    if (impl->_destroyed) {
      destroyed = YES;
    } else {
      NSNumber* key = @(request_id);
      displaced = impl->_pending[key];
      impl->_pending[key] = op;
    }
    pthread_mutex_unlock(&impl->_mu);

    if (destroyed) {
      [op invokeCancelled];
      return;
    }
    if (displaced != nil) {
      [displaced invokeCancelled];
      dispatch_async(dispatch_get_main_queue(), ^{
        @autoreleasepool {
          [displaced dismissOnMainAnimated:NO];
        }
      });
    }

    dispatch_async(dispatch_get_main_queue(), ^{
      @autoreleasepool {
        if (![impl isPendingOp:op forRequestId:request_id]) return;
#if TARGET_OS_OSX
        NSOpenPanel* panel = nve_configure_open_panel(title, initialDir, types, allowMultiple, pickDirs);
        pthread_mutex_lock(&impl->_mu);
        BOOL stillPending = (!impl->_destroyed && impl->_pending[@(request_id)] == op);
        if (stillPending) op.panel = panel;
        pthread_mutex_unlock(&impl->_mu);
        if (!stillPending) return;

        void (^handler)(NSModalResponse) = ^(NSModalResponse response) {
          if ([impl takePendingOp:op forRequestId:request_id] == nil) return;
          if (response == NSModalResponseOK) {
            nve_invoke_pick_urls(panel.URLs, op.pickCb, op.ctx);
          } else if (op.pickCb != NULL) {
            op.pickCb(op.ctx, NVE_FS_APPLE_OK, NULL, NULL, 0u);
          }
        };
        id strongParent = weakParent;
        if (strongParent != nil && [strongParent isKindOfClass:[NSWindow class]] &&
            ((NSWindow*)strongParent).visible) {
          [panel beginSheetModalForWindow:(NSWindow*)strongParent completionHandler:handler];
        } else {
          [panel beginWithCompletionHandler:handler];
        }
#else
        (void)title;
        id strongParent = weakParent;
        UIViewController* presenter =
            (strongParent != nil && [strongParent isKindOfClass:[UIViewController class]])
                ? (UIViewController*)strongParent
                : nve_fs_active_presenter();
        if (presenter == nil) {
          if ([impl takePendingOp:op forRequestId:request_id] != nil && op.pickCb != NULL) {
            op.pickCb(op.ctx, NVE_FS_APPLE_UNSUPPORTED, NULL, NULL, 0u);
          }
          return;
        }
        NSArray<UTType*>* contentTypes =
            pickDirs ? @[ UTTypeFolder ] : (types.count > 0u ? types : @[ UTTypeItem ]);
        UIDocumentPickerViewController* picker =
            [[UIDocumentPickerViewController alloc] initForOpeningContentTypes:contentTypes
                                                                        asCopy:!pickDirs];
        picker.allowsMultipleSelection = (allowMultiple && !pickDirs);
        if (initialDir.length > 0u) {
          picker.directoryURL = [NSURL fileURLWithPath:initialDir isDirectory:YES];
        }
        NveFsAppleDocPickerDelegate* delegate = [[NveFsAppleDocPickerDelegate alloc]
            initWithOnPick:^(NSArray<NSURL*>* urls) {
              if ([impl takePendingOp:op forRequestId:request_id] == nil) return;
              nve_invoke_pick_urls(urls, op.pickCb, op.ctx);
            }
            onCancel:^{
              if ([impl takePendingOp:op forRequestId:request_id] == nil) return;
              if (op.pickCb != NULL) op.pickCb(op.ctx, NVE_FS_APPLE_OK, NULL, NULL, 0u);
            }];
        picker.delegate = delegate;
        pthread_mutex_lock(&impl->_mu);
        BOOL stillPending = (!impl->_destroyed && impl->_pending[@(request_id)] == op);
        if (stillPending) {
          op.picker = picker;
          op.delegate = delegate;
        }
        pthread_mutex_unlock(&impl->_mu);
        if (!stillPending) return;
        [presenter presentViewController:picker animated:YES completion:nil];
#endif
      }
    });
  }
#endif
}

void nve_fs_apple_save_file_async(
    NveFsAppleHost* host,
    uint64_t request_id,
    const NveFsAppleSaveOpts* opts,
    nve_fs_apple_save_done_cb on_done,
    void* ctx) {
  if (host == NULL || opts == NULL) {
    if (on_done != NULL) on_done(ctx, NVE_FS_APPLE_INVALID_ARG, NULL, 0u, 0u);
    return;
  }
#if !TARGET_OS_OSX && !(TARGET_OS_IPHONE && !TARGET_OS_WATCH && !TARGET_OS_TV)
  (void)request_id;
  if (on_done != NULL) on_done(ctx, NVE_FS_APPLE_UNSUPPORTED, NULL, 0u, 0u);
  return;
#else
  @autoreleasepool {
    NveFsAppleHostImpl* impl = (__bridge NveFsAppleHostImpl*)host;
    NSString* title = nve_nsstring_utf8(opts->title, opts->title_len);
    NSString* defaultName = nve_nsstring_utf8(opts->default_name, opts->default_name_len);
    NSString* initialDir = nve_nsstring_utf8(opts->initial_dir, opts->initial_dir_len);
    NSArray<UTType*>* types = nve_content_types_from_filters(opts->filters, opts->filter_count);
    __weak id weakParent = opts->parent_handle != NULL ? (__bridge id)opts->parent_handle : nil;

    NveFsApplePendingOp* op = [[NveFsApplePendingOp alloc] init];
    op.isSave = YES;
    op.saveCb = on_done;
    op.ctx = ctx;

    NveFsApplePendingOp* displaced = nil;
    BOOL destroyed = NO;
    pthread_mutex_lock(&impl->_mu);
    if (impl->_destroyed) {
      destroyed = YES;
    } else {
      NSNumber* key = @(request_id);
      displaced = impl->_pending[key];
      impl->_pending[key] = op;
    }
    pthread_mutex_unlock(&impl->_mu);

    if (destroyed) {
      [op invokeCancelled];
      return;
    }
    if (displaced != nil) {
      [displaced invokeCancelled];
      dispatch_async(dispatch_get_main_queue(), ^{
        @autoreleasepool {
          [displaced dismissOnMainAnimated:NO];
        }
      });
    }

    dispatch_async(dispatch_get_main_queue(), ^{
      @autoreleasepool {
        if (![impl isPendingOp:op forRequestId:request_id]) return;
#if TARGET_OS_OSX
        NSSavePanel* panel = nve_configure_save_panel(title, defaultName, initialDir, types);
        pthread_mutex_lock(&impl->_mu);
        BOOL stillPending = (!impl->_destroyed && impl->_pending[@(request_id)] == op);
        if (stillPending) op.panel = panel;
        pthread_mutex_unlock(&impl->_mu);
        if (!stillPending) return;

        void (^handler)(NSModalResponse) = ^(NSModalResponse response) {
          if ([impl takePendingOp:op forRequestId:request_id] == nil) return;
          if (response == NSModalResponseOK) {
            nve_invoke_save_url(panel.URL, op.saveCb, op.ctx);
          } else if (op.saveCb != NULL) {
            op.saveCb(op.ctx, NVE_FS_APPLE_OK, NULL, 0u, 0u);
          }
        };
        id strongParent = weakParent;
        if (strongParent != nil && [strongParent isKindOfClass:[NSWindow class]] &&
            ((NSWindow*)strongParent).visible) {
          [panel beginSheetModalForWindow:(NSWindow*)strongParent completionHandler:handler];
        } else {
          [panel beginWithCompletionHandler:handler];
        }
#else
        (void)title;
        (void)types;
        id strongParent = weakParent;
        UIViewController* presenter =
            (strongParent != nil && [strongParent isKindOfClass:[UIViewController class]])
                ? (UIViewController*)strongParent
                : nve_fs_active_presenter();
        if (presenter == nil) {
          if ([impl takePendingOp:op forRequestId:request_id] != nil && op.saveCb != NULL) {
            op.saveCb(op.ctx, NVE_FS_APPLE_UNSUPPORTED, NULL, 0u, 0u);
          }
          return;
        }
        NSString* tmpDir = [NSTemporaryDirectory()
            stringByAppendingPathComponent:[NSString stringWithFormat:@"nve-save-%llu",
                                                                      (unsigned long long)request_id]];
        NSError* fsErr = nil;
        if (![NSFileManager.defaultManager createDirectoryAtPath:tmpDir
                                     withIntermediateDirectories:YES
                                                      attributes:nil
                                                           error:&fsErr]) {
          if ([impl takePendingOp:op forRequestId:request_id] != nil && op.saveCb != NULL) {
            op.saveCb(op.ctx, NVE_FS_APPLE_IO_ERROR, NULL, 0u, 0u);
          }
          return;
        }
        NSString* tmpFile = [tmpDir stringByAppendingPathComponent:nve_fs_sanitize_ios_filename(defaultName)];
        if (![NSFileManager.defaultManager createFileAtPath:tmpFile contents:[NSData data] attributes:nil]) {
          [NSFileManager.defaultManager removeItemAtPath:tmpDir error:nil];
          if ([impl takePendingOp:op forRequestId:request_id] != nil && op.saveCb != NULL) {
            op.saveCb(op.ctx, NVE_FS_APPLE_IO_ERROR, NULL, 0u, 0u);
          }
          return;
        }
        NSURL* tmpUrl = [NSURL fileURLWithPath:tmpFile];
        UIDocumentPickerViewController* picker =
            [[UIDocumentPickerViewController alloc] initForExportingURLs:@[ tmpUrl ] asCopy:YES];
        if (initialDir.length > 0u) {
          picker.directoryURL = [NSURL fileURLWithPath:initialDir isDirectory:YES];
        }
        NveFsAppleDocPickerDelegate* delegate = [[NveFsAppleDocPickerDelegate alloc]
            initWithOnPick:^(NSArray<NSURL*>* urls) {
              NveFsApplePendingOp* taken = [impl takePendingOp:op forRequestId:request_id];
              if (taken == nil) return;
              if (taken.tempDir.length > 0u) {
                [NSFileManager.defaultManager removeItemAtPath:taken.tempDir error:nil];
              }
              nve_invoke_save_url(urls.firstObject, op.saveCb, op.ctx);
            }
            onCancel:^{
              NveFsApplePendingOp* taken = [impl takePendingOp:op forRequestId:request_id];
              if (taken == nil) return;
              if (taken.tempDir.length > 0u) {
                [NSFileManager.defaultManager removeItemAtPath:taken.tempDir error:nil];
              }
              if (op.saveCb != NULL) op.saveCb(op.ctx, NVE_FS_APPLE_OK, NULL, 0u, 0u);
            }];
        picker.delegate = delegate;
        pthread_mutex_lock(&impl->_mu);
        BOOL stillPending = (!impl->_destroyed && impl->_pending[@(request_id)] == op);
        if (stillPending) {
          op.picker = picker;
          op.delegate = delegate;
          op.tempDir = tmpDir;
        }
        pthread_mutex_unlock(&impl->_mu);
        if (!stillPending) {
          [NSFileManager.defaultManager removeItemAtPath:tmpDir error:nil];
          return;
        }
        [presenter presentViewController:picker animated:YES completion:nil];
#endif
      }
    });
  }
#endif
}

void nve_fs_apple_cancel(NveFsAppleHost* host, uint64_t request_id) {
  if (host == NULL) return;
  @autoreleasepool {
    NveFsAppleHostImpl* impl = (__bridge NveFsAppleHostImpl*)host;
    NveFsApplePendingOp* op = [impl takePendingOp:nil forRequestId:request_id];
    if (op == nil) return;
    [op invokeCancelled];
    dispatch_async(dispatch_get_main_queue(), ^{
      @autoreleasepool {
        [op dismissOnMainAnimated:YES];
      }
    });
  }
}

int32_t nve_fs_apple_pick_files_sync(
    const NveFsApplePickOpts* opts,
    nve_fs_apple_pick_done_cb on_done,
    void* ctx) {
  if (opts == NULL) return NVE_FS_APPLE_INVALID_ARG;
#if TARGET_OS_OSX
  @autoreleasepool {
    NSString* title = nve_nsstring_utf8(opts->title, opts->title_len);
    NSString* initialDir = nve_nsstring_utf8(opts->initial_dir, opts->initial_dir_len);
    NSArray<UTType*>* types = nve_content_types_from_filters(opts->filters, opts->filter_count);
    BOOL allowMultiple = opts->allow_multiple != 0u;
    BOOL pickDirs = opts->pick_directories != 0u;
    void (^run)(void) = ^{
      @autoreleasepool {
        NSOpenPanel* panel = nve_configure_open_panel(title, initialDir, types, allowMultiple, pickDirs);
        NSModalResponse resp = [panel runModal];
        if (resp == NSModalResponseOK) {
          nve_invoke_pick_urls(panel.URLs, on_done, ctx);
        } else if (on_done != NULL) {
          on_done(ctx, NVE_FS_APPLE_OK, NULL, NULL, 0u);
        }
      }
    };
    if ([NSThread isMainThread]) {
      run();
    } else {
      dispatch_sync(dispatch_get_main_queue(), run);
    }
    return NVE_FS_APPLE_OK;
  }
#else
  if (on_done != NULL) on_done(ctx, NVE_FS_APPLE_UNSUPPORTED, NULL, NULL, 0u);
  return NVE_FS_APPLE_UNSUPPORTED;
#endif
}

int32_t nve_fs_apple_save_file_sync(
    const NveFsAppleSaveOpts* opts,
    nve_fs_apple_save_done_cb on_done,
    void* ctx) {
  if (opts == NULL) return NVE_FS_APPLE_INVALID_ARG;
#if TARGET_OS_OSX
  @autoreleasepool {
    NSString* title = nve_nsstring_utf8(opts->title, opts->title_len);
    NSString* defaultName = nve_nsstring_utf8(opts->default_name, opts->default_name_len);
    NSString* initialDir = nve_nsstring_utf8(opts->initial_dir, opts->initial_dir_len);
    NSArray<UTType*>* types = nve_content_types_from_filters(opts->filters, opts->filter_count);
    void (^run)(void) = ^{
      @autoreleasepool {
        NSSavePanel* panel = nve_configure_save_panel(title, defaultName, initialDir, types);
        NSModalResponse resp = [panel runModal];
        if (resp == NSModalResponseOK) {
          nve_invoke_save_url(panel.URL, on_done, ctx);
        } else if (on_done != NULL) {
          on_done(ctx, NVE_FS_APPLE_OK, NULL, 0u, 0u);
        }
      }
    };
    if ([NSThread isMainThread]) {
      run();
    } else {
      dispatch_sync(dispatch_get_main_queue(), run);
    }
    return NVE_FS_APPLE_OK;
  }
#else
  if (on_done != NULL) on_done(ctx, NVE_FS_APPLE_UNSUPPORTED, NULL, 0u, 0u);
  return NVE_FS_APPLE_UNSUPPORTED;
#endif
}
