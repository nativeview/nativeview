#import "internal.h"
#include <nv/host/api.h>
#include <strings.h>

void nv_fs_apple_capabilities(NvFsAppleCapabilities* out) {
  if (out == NULL) return;
#if TARGET_OS_OSX || TARGET_OS_MACCATALYST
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
  out->supports_user_dirs = 0u;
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

static int32_t nv_fs_apple_map_nserror_depth(NSError* err, int depth) {
  if (err == nil || depth > 8) return NV_FS_APPLE_IO_ERROR;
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
    if (err.code == EISDIR || err.code == ENOTDIR) return NV_FS_APPLE_IO_ERROR;
  }
  id underlying = err.userInfo[NSUnderlyingErrorKey];
  if ([underlying isKindOfClass:[NSError class]]) {
    return nv_fs_apple_map_nserror_depth((NSError*)underlying, depth + 1);
  }
  return NV_FS_APPLE_IO_ERROR;
}

static int32_t nv_fs_apple_map_nserror(NSError* err) {
  return nv_fs_apple_map_nserror_depth(err, 0);
}

static BOOL nv_fs_apple_is_scheme_prefix(const char* uri, size_t scheme_len) {
  if (scheme_len == 0u) return NO;
  unsigned char first = (unsigned char)uri[0];
  if (!((first >= 'A' && first <= 'Z') || (first >= 'a' && first <= 'z'))) return NO;
  for (size_t i = 1u; i < scheme_len; ++i) {
    unsigned char c = (unsigned char)uri[i];
    BOOL ok = (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') ||
              c == '+' || c == '-' || c == '.';
    if (!ok) return NO;
  }
  return YES;
}

static NSString* nv_fs_apple_percent_decode(const char* src, size_t len) {
  if (src == NULL || len == 0u) return nil;
  NSMutableData* out = [NSMutableData dataWithCapacity:len];
  for (size_t i = 0u; i < len; ++i) {
    unsigned char b = (unsigned char)src[i];
    if (b == '%') {
      if (i + 2u >= len) return nil;
      int hi = nv_ascii_hex((uint8_t)src[i + 1u]);
      int lo = nv_ascii_hex((uint8_t)src[i + 2u]);
      if (hi < 0 || lo < 0) return nil;
      uint8_t decoded = (uint8_t)((hi << 4) | lo);
      if (decoded == 0u) return nil;
      [out appendBytes:&decoded length:1u];
      i += 2u;
      continue;
    }
    if (b == 0u) return nil;
    [out appendBytes:&b length:1u];
  }
  return [[NSString alloc] initWithData:out encoding:NSUTF8StringEncoding];
}

static int32_t nv_fs_apple_parse_uri(
    NvFsAppleHost* host,
    const char* uri,
    size_t uri_len,
    NSURL** out_url) {
  if (uri == NULL || uri_len == 0u || out_url == NULL) return NV_FS_APPLE_INVALID_ARG;
  if (memchr(uri, '\0', uri_len) != NULL) return NV_FS_APPLE_INVALID_ARG;

  NSURL* url = nil;
  const char* sep = NULL;
  for (size_t i = 0u; i + 2u < uri_len; ++i) {
    if (uri[i] == ':' && uri[i + 1u] == '/' && uri[i + 2u] == '/') {
      sep = uri + i;
      break;
    }
  }
  if (sep != NULL && nv_fs_apple_is_scheme_prefix(uri, (size_t)(sep - uri))) {
    size_t scheme_len = (size_t)(sep - uri);
    if (!(scheme_len == 4u && strncasecmp(uri, "file", 4u) == 0)) {
      return NV_FS_APPLE_UNSUPPORTED;
    }
    const char* rest = sep + 3;
    size_t rest_len = uri_len - (scheme_len + 3u);
    const char* slash = (const char*)memchr(rest, '/', rest_len);
    if (slash == NULL) return NV_FS_APPLE_INVALID_ARG;
    size_t auth_len = (size_t)(slash - rest);
    if (auth_len > 0u && !(auth_len == 9u && strncasecmp(rest, "localhost", 9u) == 0)) {
      return NV_FS_APPLE_INVALID_ARG;
    }
    size_t path_len = rest_len - auth_len;
    NSString* decoded = nv_fs_apple_percent_decode(slash, path_len);
    if (decoded == nil || decoded.length == 0u) return NV_FS_APPLE_INVALID_ARG;
    url = [NSURL fileURLWithPath:decoded];
  } else {
    NSString* str = [[NSString alloc] initWithBytes:uri length:uri_len encoding:NSUTF8StringEncoding];
    if (str == nil || str.length == 0u) return NV_FS_APPLE_INVALID_ARG;
    url = [NSURL fileURLWithPath:str];
  }
  if (url == nil || url.path.length == 0u) return NV_FS_APPLE_INVALID_ARG;
  if (host != NULL) {
    NvFsAppleHostImpl* impl = (__bridge NvFsAppleHostImpl*)host;
    NSURL* retained = [impl retainedURLForPath:url.path];
    if (retained != nil) url = retained;
  }
  *out_url = url;
  return NV_FS_APPLE_OK;
}

int32_t nv_fs_apple_read_file(
    NvFsAppleHost* host,
    const char* uri,
    size_t uri_len,
    nv_fs_apple_str_cb on_bytes,
    void* ctx) {
  if (on_bytes == NULL) return NV_FS_APPLE_INVALID_ARG;
  @autoreleasepool {
    NSURL* url = nil;
    int32_t prc = nv_fs_apple_parse_uri(host, uri, uri_len, &url);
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
    NvFsAppleHost* host,
    const char* uri,
    size_t uri_len,
    const uint8_t* data,
    size_t data_len) {
  if (data_len > 0u && data == NULL) return NV_FS_APPLE_INVALID_ARG;
  @autoreleasepool {
    NSURL* url = nil;
    int32_t prc = nv_fs_apple_parse_uri(host, uri, uri_len, &url);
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

int32_t nv_fs_apple_delete_file(NvFsAppleHost* host, const char* uri, size_t uri_len) {
  @autoreleasepool {
    NSURL* url = nil;
    int32_t prc = nv_fs_apple_parse_uri(host, uri, uri_len, &url);
    if (prc != NV_FS_APPLE_OK) return prc;
    BOOL scoped = [url startAccessingSecurityScopedResource];
    @try {
      NSNumber* isDir = nil;
      NSNumber* isSymlink = nil;
      [url getResourceValue:&isDir forKey:NSURLIsDirectoryKey error:nil];
      [url getResourceValue:&isSymlink forKey:NSURLIsSymbolicLinkKey error:nil];
      if (isDir.boolValue && !isSymlink.boolValue) {
        return NV_FS_APPLE_IO_ERROR;
      }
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
    int32_t prc = nv_fs_apple_parse_uri(host, uri, uri_len, &url);
    if (prc != NV_FS_APPLE_OK) return prc;
    BOOL scoped = [url startAccessingSecurityScopedResource];
    @try {
      NSError* reachErr = nil;
      if (![url checkResourceIsReachableAndReturnError:&reachErr]) {
        return nv_fs_apple_map_nserror(reachErr);
      }
      NSError* bmErr = nil;
      NSURLBookmarkCreationOptions opts = 0;
#if TARGET_OS_OSX || TARGET_OS_MACCATALYST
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
#if TARGET_OS_OSX || TARGET_OS_MACCATALYST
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
        [impl trackGrantURL:url forToken:token startedAccess:NO];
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
#if TARGET_OS_OSX || TARGET_OS_MACCATALYST
    resolved = [NSURL URLByResolvingBookmarkData:bookmark
                                         options:NSURLBookmarkResolutionWithSecurityScope
                                   relativeToURL:nil
                             bookmarkDataIsStale:&stale
                                           error:&err];
    if (resolved == nil) {
      err = nil;
      stale = NO;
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
    BOOL started = [resolved startAccessingSecurityScopedResource];
    if (stale) {
      NSError* reachErr = nil;
      if (![resolved checkResourceIsReachableAndReturnError:&reachErr]) {
        if (started) [resolved stopAccessingSecurityScopedResource];
        return nv_fs_apple_map_nserror(reachErr);
      }
    }
    NSString* outStr = resolved.isFileURL ? resolved.path : resolved.absoluteString;
    if (outStr.length == 0u) {
      if (started) [resolved stopAccessingSecurityScopedResource];
      return NV_FS_APPLE_IO_ERROR;
    }
    if (host != NULL) {
      NvFsAppleHostImpl* impl = (__bridge NvFsAppleHostImpl*)host;
      [impl trackGrantURL:resolved forToken:b64 startedAccess:started];
    } else if (started) {
      [resolved stopAccessingSecurityScopedResource];
    }
    nv_fs_emit_nsstring_path(outStr, NO, on_uri, ctx);
    return NV_FS_APPLE_OK;
  }
}

int32_t nv_fs_apple_check_grant(
    NvFsAppleHost* host,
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
    int32_t prc = nv_fs_apple_parse_uri(host, uri, uri_len, &url);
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
    NvFsAppleHost* host,
    const char* uri,
    size_t uri_len,
    uint8_t mode,
    uint8_t* out_state) {
  return nv_fs_apple_check_grant(host, uri, uri_len, mode, out_state);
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
      (void)[impl releaseGrantForToken:b64];
    }
    return NV_FS_APPLE_OK;
  }
}
