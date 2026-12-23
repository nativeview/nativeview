#import "internal.h"
#import <nv/host/platform/apple_foundation.h>

NSString* nv_fs_nsstring_utf8(const char* ptr, size_t len) {
  return nv_objc_nsstring_from_utf8(ptr, len);
}

void nv_fs_emit_nsstring_path(
    NSString* path,
    BOOL strip_slash,
    nv_fs_apple_str_cb on_path,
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
    len = nv_fs_c_strip_trailing_slash_len(utf8, len);
  }
  on_path(ctx, (const uint8_t*)utf8, len);
}

static BOOL nv_is_valid_mime_token(const char* s, size_t len) {
  if (len == 0u) return NO;
  for (size_t i = 0u; i < len; ++i) {
    unsigned char c = (unsigned char)s[i];
    BOOL ok = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') ||
              c == '.' || c == '+' || c == '-' || c == '_';
    if (!ok) return NO;
  }
  return YES;
}

NSArray<UTType*>* nv_fs_content_types_from_filters(
    const NvFsAppleFilter* filters,
    size_t filter_count) {
  if (filters == NULL || filter_count == 0u) return @[];
  NSMutableArray<UTType*>* types = [NSMutableArray array];
  for (size_t i = 0u; i < filter_count; ++i) {
    const NvFsAppleFilter* f = &filters[i];
    if (f->extensions == NULL || f->extension_lens == NULL) continue;
    for (size_t j = 0u; j < f->extension_count; ++j) {
      const char* raw = f->extensions[j];
      size_t raw_len = f->extension_lens[j];
      if (raw == NULL || raw_len == 0u) continue;
      if (nv_fs_c_is_wildcard_ext(raw, raw_len) != 0u) {
        return @[];
      }
      size_t start = 0u;
      size_t len = 0u;
      UTType* ut = nil;
      if (nv_fs_c_sanitize_extension(raw, raw_len, &start, &len) != 0u) {
        NSString* ext = nv_fs_nsstring_utf8(raw + start, len);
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
          if (nv_is_valid_mime_token(raw + s, lhs) && nv_is_valid_mime_token(slash + 1, rhs)) {
            NSString* mime = nv_fs_nsstring_utf8(raw + s, e - s);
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

void nv_fs_invoke_pick_urls(
    NSArray<NSURL*>* urls,
    nv_fs_apple_pick_done_cb on_done,
    void* ctx) {
  if (on_done == NULL) return;
  NSUInteger total = urls.count;
  if (total == 0u) {
    on_done(ctx, NV_FS_APPLE_OK, NULL, NULL, 0u);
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
      on_done(ctx, NV_FS_APPLE_IO_ERROR, NULL, NULL, 0u);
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
  on_done(ctx, NV_FS_APPLE_OK, count > 0u ? ptrs : NULL, count > 0u ? lens : NULL, count);
  if (ptrs != stack_ptrs) free(ptrs);
  if (lens != stack_lens) free(lens);
}

void nv_fs_invoke_save_url(
    NSURL* url,
    nv_fs_apple_save_done_cb on_done,
    void* ctx) {
  if (on_done == NULL) return;
  NSString* p = url.path;
  if (p.length == 0u) {
    on_done(ctx, NV_FS_APPLE_OK, NULL, 0u, 0u);
    return;
  }
  NSData* d = [p dataUsingEncoding:NSUTF8StringEncoding];
  if (d == nil || d.length == 0u) {
    on_done(ctx, NV_FS_APPLE_OK, NULL, 0u, 0u);
    return;
  }
  on_done(ctx, NV_FS_APPLE_OK, (const uint8_t*)d.bytes, (size_t)d.length, 1u);
}

#if TARGET_OS_IPHONE && !TARGET_OS_WATCH && !TARGET_OS_TV
@implementation NvFsAppleDocPickerDelegate {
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

UIViewController* nv_fs_active_presenter(void) {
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

NSString* nv_fs_sanitize_ios_filename(NSString* raw_name) {
  if (raw_name.length == 0u) return @"untitled";
  NSString* base = [raw_name lastPathComponent];
  if (base.length == 0u || [base isEqualToString:@"."] || [base isEqualToString:@".."] ||
      [base isEqualToString:@"/"]) {
    return @"untitled";
  }
  return base;
}
#endif

@implementation NvFsApplePendingOp
- (void)invokeCancelled {
  if (self.isSave) {
    nv_fs_apple_save_done_cb cb = self.saveCb;
    self.saveCb = NULL;
    if (cb != NULL) cb(self.ctx, NV_FS_APPLE_CANCELLED, NULL, 0u, 0u);
  } else {
    nv_fs_apple_pick_done_cb cb = self.pickCb;
    self.pickCb = NULL;
    if (cb != NULL) cb(self.ctx, NV_FS_APPLE_CANCELLED, NULL, NULL, 0u);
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

@implementation NvFsAppleScopedGrant
@end

@implementation NvFsAppleHostImpl
- (instancetype)init {
  if ((self = [super init])) {
    pthread_mutex_init(&_mu, NULL);
    _pending = [NSMutableDictionary dictionary];
    _scopedByPath = [NSMutableDictionary dictionary];
    _activeGrants = [NSMutableDictionary dictionary];
    _cancelledIo = [NSMutableSet set];
    _destroyed = NO;
  }
  return self;
}

- (void)dealloc {
  pthread_mutex_destroy(&_mu);
}

- (BOOL)isPendingOp:(NvFsApplePendingOp*)op forRequestId:(uint64_t)request_id {
  pthread_mutex_lock(&_mu);
  BOOL match = (!_destroyed && _pending[@(request_id)] == op);
  pthread_mutex_unlock(&_mu);
  return match;
}

- (NvFsApplePendingOp*)takePendingOp:(NvFsApplePendingOp*)expected forRequestId:(uint64_t)request_id {
  pthread_mutex_lock(&_mu);
  NSNumber* key = @(request_id);
  NvFsApplePendingOp* cur = _pending[key];
  if (cur != nil && (expected == nil || cur == expected)) {
    [_pending removeObjectForKey:key];
  } else {
    cur = nil;
  }
  pthread_mutex_unlock(&_mu);
  return cur;
}

- (void)retainPickedURLs:(NSArray<NSURL*>*)urls {
  if (urls.count == 0u) return;
  pthread_mutex_lock(&_mu);
  if (!_destroyed) {
    for (NSURL* u in urls) {
      if (!u.isFileURL) continue;
      NSString* stdPath = u.standardizedURL.path;
      if (stdPath.length > 0u) _scopedByPath[stdPath] = u;
      NSString* resPath = u.URLByResolvingSymlinksInPath.path;
      if (resPath.length > 0u) _scopedByPath[resPath] = u;
    }
  }
  pthread_mutex_unlock(&_mu);
}

- (NSURL*)retainedURLForPath:(NSString*)path {
  if (path.length == 0u) return nil;
  NSString* stdPath = path.stringByStandardizingPath;
  NSString* resPath = [NSURL fileURLWithPath:path].URLByResolvingSymlinksInPath.path;
  pthread_mutex_lock(&_mu);
  NSURL* found = _scopedByPath[path];
  if (found == nil && stdPath.length > 0u) found = _scopedByPath[stdPath];
  if (found == nil && resPath.length > 0u) found = _scopedByPath[resPath];
  pthread_mutex_unlock(&_mu);
  return found;
}

- (void)trackGrantURL:(NSURL*)url forToken:(NSString*)token startedAccess:(BOOL)started {
  if (url == nil || token.length == 0u) {
    if (started) [url stopAccessingSecurityScopedResource];
    return;
  }
  NSString* stdPath = url.standardizedURL.path;
  NSString* resPath = url.URLByResolvingSymlinksInPath.path;
  NvFsAppleScopedGrant* grant = [[NvFsAppleScopedGrant alloc] init];
  grant.url = url;
  grant.canonicalPath = stdPath;
  grant.resolvedPath = resPath;
  grant.startedAccess = started;

  NvFsAppleScopedGrant* displaced = nil;
  BOOL destroyed = NO;
  pthread_mutex_lock(&_mu);
  if (_destroyed) {
    destroyed = YES;
  } else {
    displaced = _activeGrants[token];
    _activeGrants[token] = grant;
    if (stdPath.length > 0u) _scopedByPath[stdPath] = url;
    if (resPath.length > 0u) _scopedByPath[resPath] = url;
  }
  pthread_mutex_unlock(&_mu);

  if (destroyed) {
    if (started) [url stopAccessingSecurityScopedResource];
    return;
  }
  if (displaced != nil && displaced.startedAccess) {
    [displaced.url stopAccessingSecurityScopedResource];
  }
}

- (BOOL)releaseGrantForToken:(NSString*)token {
  if (token.length == 0u) return NO;
  NvFsAppleScopedGrant* removed = nil;
  pthread_mutex_lock(&_mu);
  removed = _activeGrants[token];
  if (removed != nil) {
    [_activeGrants removeObjectForKey:token];
    BOOL stdStillUsed = NO;
    BOOL resStillUsed = NO;
    for (NvFsAppleScopedGrant* other in _activeGrants.allValues) {
      if (removed.canonicalPath.length > 0u &&
          ([other.canonicalPath isEqualToString:removed.canonicalPath] ||
           [other.resolvedPath isEqualToString:removed.canonicalPath])) {
        stdStillUsed = YES;
      }
      if (removed.resolvedPath.length > 0u &&
          ([other.canonicalPath isEqualToString:removed.resolvedPath] ||
           [other.resolvedPath isEqualToString:removed.resolvedPath])) {
        resStillUsed = YES;
      }
    }
    if (!stdStillUsed && removed.canonicalPath.length > 0u) {
      [_scopedByPath removeObjectForKey:removed.canonicalPath];
    }
    if (!resStillUsed && removed.resolvedPath.length > 0u) {
      [_scopedByPath removeObjectForKey:removed.resolvedPath];
    }
  }
  pthread_mutex_unlock(&_mu);

  if (removed != nil && removed.startedAccess) {
    [removed.url stopAccessingSecurityScopedResource];
  }
  return removed != nil;
}
@end

#if TARGET_OS_OSX
NSOpenPanel* nv_fs_configure_open_panel(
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

NSSavePanel* nv_fs_configure_save_panel(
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

uint8_t nv_fs_apple_sanitize_extension(
    const uint8_t* raw,
    size_t raw_len,
    size_t* out_start,
    size_t* out_len) {
  return nv_fs_c_sanitize_extension((const char*)raw, raw_len, out_start, out_len);
}

int32_t nv_fs_apple_standard_path(uint8_t kind, nv_fs_apple_str_cb on_path, void* ctx) {
  if (on_path == NULL) return NV_FS_APPLE_INVALID_ARG;
  @autoreleasepool {
    if (kind == NV_FS_STD_TEMP) {
      NSString* tmp = NSTemporaryDirectory();
      if (tmp.length == 0u) return NV_FS_APPLE_IO_ERROR;
      nv_fs_emit_nsstring_path(tmp, YES, on_path, ctx);
      return NV_FS_APPLE_OK;
    }

    NSSearchPathDirectory dir = NSApplicationSupportDirectory;
    switch (kind) {
      case NV_FS_STD_DATA: dir = NSApplicationSupportDirectory; break;
      case NV_FS_STD_CACHE: dir = NSCachesDirectory; break;
      case NV_FS_STD_CONFIG: dir = NSLibraryDirectory; break;
      case NV_FS_STD_DOCUMENTS: dir = NSDocumentDirectory; break;
      case NV_FS_STD_DOWNLOADS:
#if TARGET_OS_OSX
        dir = NSDownloadsDirectory;
        break;
#else
        return NV_FS_APPLE_UNSUPPORTED;
#endif
      default:
        return NV_FS_APPLE_INVALID_ARG;
    }

    NSArray<NSURL*>* urls = [NSFileManager.defaultManager URLsForDirectory:dir inDomains:NSUserDomainMask];
    NSURL* url = urls.firstObject;
    if (url == nil || url.path.length == 0u) return NV_FS_APPLE_IO_ERROR;
    if (kind == NV_FS_STD_CONFIG) {
      url = [url URLByAppendingPathComponent:@"Preferences" isDirectory:YES];
    }
    nv_fs_emit_nsstring_path(url.path, YES, on_path, ctx);
    return NV_FS_APPLE_OK;
  }
}

NvFsAppleHost* nv_fs_apple_host_create(void) {
  @autoreleasepool {
    NvFsAppleHostImpl* impl = [[NvFsAppleHostImpl alloc] init];
    return (NvFsAppleHost*)CFBridgingRetain(impl);
  }
}

void nv_fs_apple_host_destroy(NvFsAppleHost* host) {
  if (host == NULL) return;
  @autoreleasepool {
    NvFsAppleHostImpl* impl = (NvFsAppleHostImpl*)CFBridgingRelease(host);
    NSArray<NvFsApplePendingOp*>* ops = nil;
    NSArray<NvFsAppleScopedGrant*>* grants = nil;
    pthread_mutex_lock(&impl->_mu);
    impl->_destroyed = YES;
    ops = impl->_pending.allValues;
    grants = impl->_activeGrants.allValues;
    [impl->_pending removeAllObjects];
    [impl->_activeGrants removeAllObjects];
    [impl->_scopedByPath removeAllObjects];
    [impl->_cancelledIo removeAllObjects];
    pthread_mutex_unlock(&impl->_mu);

    for (NvFsAppleScopedGrant* g in grants) {
      if (g.startedAccess) [g.url stopAccessingSecurityScopedResource];
    }
    for (NvFsApplePendingOp* op in ops) {
      [op invokeCancelled];
    }
    if (ops.count > 0u) {
      dispatch_async(dispatch_get_main_queue(), ^{
        @autoreleasepool {
          for (NvFsApplePendingOp* op in ops) {
            [op dismissOnMainAnimated:NO];
          }
        }
      });
    }
  }
}
