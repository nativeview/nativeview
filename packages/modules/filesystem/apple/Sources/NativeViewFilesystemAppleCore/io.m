#import "internal.h"

void nv_fs_apple_capabilities(NvFsAppleCapabilities* out) {
  if (out == NULL) return;
#if TARGET_OS_OSX
  out->supports_app_storage = 1u;
  out->supports_user_dirs = 1u;
  out->supports_pick_files = 1u;
  out->supports_pick_directories = 1u;
  out->supports_save_in_place = 1u;
  out->supports_file_io = 1u;
  out->supports_persistable_grants = 1u;
  out->supports_raw_paths = 1u;
#elif TARGET_OS_IPHONE && !TARGET_OS_WATCH && !TARGET_OS_TV
  out->supports_app_storage = 1u;
  out->supports_user_dirs = 1u;
  out->supports_pick_files = 1u;
  out->supports_pick_directories = 1u;
  out->supports_save_in_place = 1u;
  out->supports_file_io = 1u;
  out->supports_persistable_grants = 1u;
  out->supports_raw_paths = 1u;
#else
  out->supports_app_storage = 1u;
  out->supports_user_dirs = 0u;
  out->supports_pick_files = 0u;
  out->supports_pick_directories = 0u;
  out->supports_save_in_place = 0u;
  out->supports_file_io = 1u;
  out->supports_persistable_grants = 1u;
  out->supports_raw_paths = 1u;
#endif
}

static int32_t nv_fs_apple_map_nserror(NSError* err) {
  if (err == nil) return NV_FS_APPLE_IO_ERROR;
  if ([err.domain isEqualToString:NSCocoaErrorDomain]) {
    switch (err.code) {
      case NSFileNoSuchFileError:
      case NSFileReadNoSuchFileError:
        return NV_FS_APPLE_NOT_FOUND;
      case NSFileReadNoPermissionError:
      case NSFileWriteNoPermissionError:
        return NV_FS_APPLE_PERMISSION_DENIED;
      case NSFileReadInvalidFileNameError:
      case NSFileWriteInvalidFileNameError:
        return NV_FS_APPLE_INVALID_ARG;
      default:
        break;
    }
  }
  if ([err.domain isEqualToString:NSPOSIXErrorDomain]) {
    if (err.code == ENOENT) return NV_FS_APPLE_NOT_FOUND;
    if (err.code == EACCES || err.code == EPERM) return NV_FS_APPLE_PERMISSION_DENIED;
    if (err.code == EINVAL) return NV_FS_APPLE_INVALID_ARG;
  }
  return NV_FS_APPLE_IO_ERROR;
}

static int32_t nv_fs_apple_parse_uri(const char* uri, size_t uri_len, NSURL** out_url) {
  if (uri == NULL || uri_len == 0u || out_url == NULL) return NV_FS_APPLE_INVALID_ARG;
  if (memchr(uri, '\0', uri_len) != NULL) return NV_FS_APPLE_INVALID_ARG;
  NSString* str = nv_fs_nsstring_utf8(uri, uri_len);
  if (str.length == 0u) return NV_FS_APPLE_INVALID_ARG;
  if ([str hasPrefix:@"file://"]) {
    NSURL* u = [NSURL URLWithString:str];
    if (u == nil || !u.isFileURL || u.path.length == 0u) return NV_FS_APPLE_INVALID_ARG;
    *out_url = u;
    return NV_FS_APPLE_OK;
  }
  NSRange schemeRange = [str rangeOfString:@"://"];
  if (schemeRange.location != NSNotFound && schemeRange.location >= 2u) {
    return NV_FS_APPLE_UNSUPPORTED;
  }
  *out_url = [NSURL fileURLWithPath:str];
  return (*out_url != nil) ? NV_FS_APPLE_OK : NV_FS_APPLE_INVALID_ARG;
}

int32_t nv_fs_apple_read_file(
    const char* uri,
    size_t uri_len,
    nv_fs_apple_str_cb on_bytes,
    void* ctx) {
  if (on_bytes == NULL) return NV_FS_APPLE_INVALID_ARG;
  @autoreleasepool {
    NSURL* url = nil;
    int32_t prc = nv_fs_apple_parse_uri(uri, uri_len, &url);
    if (prc != NV_FS_APPLE_OK) return prc;
    BOOL scoped = [url startAccessingSecurityScopedResource];
    @try {
      NSError* err = nil;
      NSData* data = [NSData dataWithContentsOfURL:url options:0 error:&err];
      if (data == nil) return nv_fs_apple_map_nserror(err);
      on_bytes(ctx, (const uint8_t*)data.bytes, (size_t)data.length);
      return NV_FS_APPLE_OK;
    } @finally {
      if (scoped) [url stopAccessingSecurityScopedResource];
    }
  }
}

int32_t nv_fs_apple_write_file(
    const char* uri,
    size_t uri_len,
    const uint8_t* data,
    size_t data_len) {
  if (data_len > 0u && data == NULL) return NV_FS_APPLE_INVALID_ARG;
  @autoreleasepool {
    NSURL* url = nil;
    int32_t prc = nv_fs_apple_parse_uri(uri, uri_len, &url);
    if (prc != NV_FS_APPLE_OK) return prc;
    BOOL scoped = [url startAccessingSecurityScopedResource];
    @try {
      NSData* nsData = (data_len > 0u) ? [NSData dataWithBytesNoCopy:(void*)data
                                                              length:data_len
                                                        freeWhenDone:NO]
                                       : [NSData data];
      NSError* err = nil;
      if (![nsData writeToURL:url options:NSDataWritingAtomic error:&err]) {
        return nv_fs_apple_map_nserror(err);
      }
      return NV_FS_APPLE_OK;
    } @finally {
      if (scoped) [url stopAccessingSecurityScopedResource];
    }
  }
}

int32_t nv_fs_apple_delete_file(const char* uri, size_t uri_len) {
  @autoreleasepool {
    NSURL* url = nil;
    int32_t prc = nv_fs_apple_parse_uri(uri, uri_len, &url);
    if (prc != NV_FS_APPLE_OK) return prc;
    BOOL scoped = [url startAccessingSecurityScopedResource];
    @try {
      NSError* err = nil;
      if (![NSFileManager.defaultManager removeItemAtURL:url error:&err]) {
        return nv_fs_apple_map_nserror(err);
      }
      return NV_FS_APPLE_OK;
    } @finally {
      if (scoped) [url stopAccessingSecurityScopedResource];
    }
  }
}

int32_t nv_fs_apple_persist_grant(
    NvFsAppleHost* host,
    const char* uri,
    size_t uri_len,
    uint8_t mode,
    nv_fs_apple_str_cb on_token,
    void* ctx) {
  if (on_token == NULL ||
      (mode != NV_FS_APPLE_ACCESS_READ && mode != NV_FS_APPLE_ACCESS_READ_WRITE)) {
    return NV_FS_APPLE_INVALID_ARG;
  }
  @autoreleasepool {
    NSURL* url = nil;
    int32_t prc = nv_fs_apple_parse_uri(uri, uri_len, &url);
    if (prc != NV_FS_APPLE_OK) return prc;
    BOOL scoped = [url startAccessingSecurityScopedResource];
    @try {
      NSError* reachErr = nil;
      if (![url checkResourceIsReachableAndReturnError:&reachErr]) {
        return nv_fs_apple_map_nserror(reachErr);
      }
      NSError* bmErr = nil;
      NSURLBookmarkCreationOptions opts = 0;
#if TARGET_OS_OSX
      opts = NSURLBookmarkCreationWithSecurityScope;
      if (mode == NV_FS_APPLE_ACCESS_READ) {
        opts |= NSURLBookmarkCreationSecurityScopeAllowOnlyReadAccess;
      }
#else
      opts = NSURLBookmarkCreationMinimalBookmark;
#endif
      NSData* bookmark = [url bookmarkDataWithOptions:opts
                       includingResourceValuesForKeys:nil
                                        relativeToURL:nil
                                                error:&bmErr];
#if TARGET_OS_OSX
      if (bookmark == nil) {
        bmErr = nil;
        bookmark = [url bookmarkDataWithOptions:0
                 includingResourceValuesForKeys:nil
                                  relativeToURL:nil
                                          error:&bmErr];
      }
#endif
      if (bookmark == nil) return nv_fs_apple_map_nserror(bmErr);
      NSString* token = [bookmark base64EncodedStringWithOptions:0];
      if (token.length == 0u) return NV_FS_APPLE_IO_ERROR;
      if (host != NULL) {
        NvFsAppleHostImpl* impl = (__bridge NvFsAppleHostImpl*)host;
        pthread_mutex_lock(&impl->_mu);
        if (!impl->_destroyed) [impl->_trackedGrants addObject:token];
        pthread_mutex_unlock(&impl->_mu);
      }
      nv_fs_emit_nsstring_path(token, NO, on_token, ctx);
      return NV_FS_APPLE_OK;
    } @finally {
      if (scoped) [url stopAccessingSecurityScopedResource];
    }
  }
}

int32_t nv_fs_apple_resolve_grant(
    NvFsAppleHost* host,
    const char* token,
    size_t token_len,
    nv_fs_apple_str_cb on_uri,
    void* ctx) {
  (void)host;
  if (token == NULL || token_len == 0u || on_uri == NULL) return NV_FS_APPLE_INVALID_ARG;
  if (memchr(token, '\0', token_len) != NULL) return NV_FS_APPLE_INVALID_ARG;
  @autoreleasepool {
    NSString* b64 = nv_fs_nsstring_utf8(token, token_len);
    if (b64.length == 0u) return NV_FS_APPLE_INVALID_ARG;
    NSData* bookmark = [[NSData alloc] initWithBase64EncodedString:b64 options:0];
    if (bookmark == nil || bookmark.length == 0u) return NV_FS_APPLE_INVALID_ARG;
    BOOL stale = NO;
    NSError* err = nil;
    NSURL* resolved = nil;
#if TARGET_OS_OSX
    resolved = [NSURL URLByResolvingBookmarkData:bookmark
                                         options:NSURLBookmarkResolutionWithSecurityScope
                                   relativeToURL:nil
                             bookmarkDataIsStale:&stale
                                           error:&err];
    if (resolved == nil) {
      err = nil;
      resolved = [NSURL URLByResolvingBookmarkData:bookmark
                                           options:0
                                     relativeToURL:nil
                               bookmarkDataIsStale:&stale
                                             error:&err];
    }
#else
    resolved = [NSURL URLByResolvingBookmarkData:bookmark
                                         options:0
                                   relativeToURL:nil
                             bookmarkDataIsStale:&stale
                                           error:&err];
#endif
    if (resolved == nil) return nv_fs_apple_map_nserror(err);
    NSString* outStr = resolved.isFileURL ? resolved.path : resolved.absoluteString;
    if (outStr.length == 0u) return NV_FS_APPLE_IO_ERROR;
    nv_fs_emit_nsstring_path(outStr, NO, on_uri, ctx);
    return NV_FS_APPLE_OK;
  }
}

int32_t nv_fs_apple_check_grant(
    const char* uri,
    size_t uri_len,
    uint8_t mode,
    uint8_t* out_state) {
  if (out_state == NULL ||
      (mode != NV_FS_APPLE_ACCESS_READ && mode != NV_FS_APPLE_ACCESS_READ_WRITE)) {
    return NV_FS_APPLE_INVALID_ARG;
  }
  @autoreleasepool {
    NSURL* url = nil;
    int32_t prc = nv_fs_apple_parse_uri(uri, uri_len, &url);
    if (prc != NV_FS_APPLE_OK) return prc;
    BOOL scoped = [url startAccessingSecurityScopedResource];
    @try {
      NSError* reachErr = nil;
      if (![url checkResourceIsReachableAndReturnError:&reachErr]) {
        *out_state = NV_FS_APPLE_GRANT_DENIED;
        return NV_FS_APPLE_OK;
      }
      NSFileManager* fm = NSFileManager.defaultManager;
      NSString* path = url.path;
      BOOL ok = [fm isReadableFileAtPath:path];
      if (ok && mode == NV_FS_APPLE_ACCESS_READ_WRITE) {
        ok = [fm isWritableFileAtPath:path];
      }
      *out_state = ok ? NV_FS_APPLE_GRANT_GRANTED : NV_FS_APPLE_GRANT_DENIED;
      return NV_FS_APPLE_OK;
    } @finally {
      if (scoped) [url stopAccessingSecurityScopedResource];
    }
  }
}

int32_t nv_fs_apple_request_grant(
    const char* uri,
    size_t uri_len,
    uint8_t mode,
    uint8_t* out_state) {
  return nv_fs_apple_check_grant(uri, uri_len, mode, out_state);
}

int32_t nv_fs_apple_release_grant(
    NvFsAppleHost* host,
    const char* token,
    size_t token_len) {
  if (token == NULL || token_len == 0u) return NV_FS_APPLE_INVALID_ARG;
  if (memchr(token, '\0', token_len) != NULL) return NV_FS_APPLE_INVALID_ARG;
  @autoreleasepool {
    NSString* b64 = nv_fs_nsstring_utf8(token, token_len);
    if (b64.length == 0u) return NV_FS_APPLE_INVALID_ARG;
    NSData* bookmark = [[NSData alloc] initWithBase64EncodedString:b64 options:0];
    if (bookmark == nil || bookmark.length == 0u) return NV_FS_APPLE_INVALID_ARG;
    if (host != NULL) {
      NvFsAppleHostImpl* impl = (__bridge NvFsAppleHostImpl*)host;
      pthread_mutex_lock(&impl->_mu);
      [impl->_trackedGrants removeObject:b64];
      pthread_mutex_unlock(&impl->_mu);
    }
    return NV_FS_APPLE_OK;
  }
}
