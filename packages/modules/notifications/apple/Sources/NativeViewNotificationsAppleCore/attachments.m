/* Local `file://` attachment staging: every source is opened without following symlinks, must be
 * a regular file within Apple's per-type size limit, and is copied (bounded) into a private
 * staging file the system then moves into its store. The caller's file is never moved. */
#import "shared.h"

#import <errno.h>
#import <fcntl.h>
#import <sys/stat.h>
#import <unistd.h>

#if !TARGET_OS_TV
/* Apple's documented attachment ceilings (`UNNotificationAttachment`). */
static off_t nvn_attachment_limit(uint8_t kind) {
  switch (kind) {
    case 1u: return (off_t)5 * 1024 * 1024;  /* Audio */
    case 2u: return (off_t)50 * 1024 * 1024; /* Video */
    default: return (off_t)10 * 1024 * 1024; /* Image */
  }
}

static NSString* nvn_type_hint(NSString* mime) {
  static NSDictionary<NSString*, NSString*>* map;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    map = @{
      @"image/png" : @"public.png", @"image/jpeg" : @"public.jpeg", @"image/gif" : @"com.compuserve.gif",
      @"audio/mpeg" : @"public.mp3", @"audio/mp4" : @"public.mpeg-4-audio",
      @"audio/x-m4a" : @"public.mpeg-4-audio", @"audio/wav" : @"com.microsoft.waveform-audio",
      @"audio/aiff" : @"public.aiff-audio", @"video/mp4" : @"public.mpeg-4",
      @"video/quicktime" : @"com.apple.quicktime-movie", @"video/mpeg" : @"public.mpeg",
    };
  });
  return mime != nil ? map[mime.lowercaseString] : nil;
}
#endif

NSString* nvn_file_uri_path(NSString* uri) {
  if (![uri hasPrefix:@"file://"]) return nil;
  NSString* rest = [uri substringFromIndex:7u];
  if ([rest hasPrefix:@"localhost/"]) rest = [rest substringFromIndex:9u];
  if (![rest hasPrefix:@"/"]) return nil; /* remote hosts are not local files */
  NSRange suffix = [rest rangeOfCharacterFromSet:[NSCharacterSet characterSetWithCharactersInString:@"?#"]];
  if (suffix.location != NSNotFound) rest = [rest substringToIndex:suffix.location];
  /* Percent-escapes are decoded; literal spaces (common in hand-built URIs) are kept as-is. */
  NSString* path = [rest containsString:@"%"] ? rest.stringByRemovingPercentEncoding : rest;
  if (path.length == 0u || [path rangeOfString:@"\0" options:NSLiteralSearch].location != NSNotFound) return nil;
  for (NSString* component in [path componentsSeparatedByString:@"/"]) {
    if ([component isEqualToString:@".."]) return nil;
  }
  return path;
}

void nvn_discard_staged(NSArray<NSURL*>* staged) {
  NSFileManager* fm = [NSFileManager defaultManager];
  for (NSURL* url in staged) [fm removeItemAtURL:url error:NULL];
}

#if !TARGET_OS_TV
/* Copies at most `limit` bytes from `src_fd` to a new `dst_path`; IO_ERROR when it is larger. */
static int32_t nvn_copy_bounded(int src_fd, NSString* dst_path, off_t limit) {
  int dst = open(dst_path.fileSystemRepresentation, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0600);
  if (dst < 0) return NV_NOTIFICATIONS_APPLE_IO_ERROR;
  uint8_t buf[64 * 1024];
  off_t total = 0;
  int32_t rc = NV_NOTIFICATIONS_APPLE_OK;
  for (;;) {
    ssize_t n = read(src_fd, buf, sizeof(buf));
    if (n < 0 && errno == EINTR) continue;
    if (n < 0) {
      rc = NV_NOTIFICATIONS_APPLE_IO_ERROR;
      break;
    }
    if (n == 0) break;
    total += (off_t)n;
    if (total > limit) { /* the file grew after `fstat` */
      rc = NV_NOTIFICATIONS_APPLE_INVALID_ARG;
      break;
    }
    for (ssize_t off = 0; off < n;) {
      ssize_t w = write(dst, buf + off, (size_t)(n - off));
      if (w < 0 && errno == EINTR) continue;
      if (w <= 0) {
        rc = NV_NOTIFICATIONS_APPLE_IO_ERROR;
        break;
      }
      off += w;
    }
    if (rc != NV_NOTIFICATIONS_APPLE_OK) break;
  }
  close(dst);
  if (rc != NV_NOTIFICATIONS_APPLE_OK) unlink(dst_path.fileSystemRepresentation);
  return rc;
}

/* Opens `path` (no symlink at the final component), requires a regular file within `limit`. */
static int32_t nvn_open_source(NSString* path, off_t limit, int* out_fd) {
  int fd = open(path.fileSystemRepresentation, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC);
  if (fd < 0) return errno == ELOOP ? NV_NOTIFICATIONS_APPLE_INVALID_ARG : NV_NOTIFICATIONS_APPLE_IO_ERROR;
  struct stat st;
  if (fstat(fd, &st) != 0) {
    close(fd);
    return NV_NOTIFICATIONS_APPLE_IO_ERROR;
  }
  if (!S_ISREG(st.st_mode) || st.st_size > limit) {
    close(fd);
    return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  }
  *out_fd = fd;
  return NV_NOTIFICATIONS_APPLE_OK;
}

static UNNotificationAttachment* nvn_make_attachment(NSString* identifier, NSURL* url, NSDictionary* opts) {
  @try {
    return [UNNotificationAttachment attachmentWithIdentifier:identifier URL:url options:opts error:NULL];
  } @catch (NSException* ex) {
    (void)ex;
    return nil;
  }
}

int32_t nvn_stage_attachments(
    const NvNotificationsAppleShowRequest* r,
    NSMutableArray<UNNotificationAttachment*>* out,
    NSMutableArray<NSURL*>* staged) {
  if (r->attachment_count == 0u) return NV_NOTIFICATIONS_APPLE_OK;
  NSURL* dir = [[NSURL fileURLWithPath:NSTemporaryDirectory() isDirectory:YES]
      URLByAppendingPathComponent:@"nv-notifications-staging"
                      isDirectory:YES];
  if (![[NSFileManager defaultManager] createDirectoryAtURL:dir withIntermediateDirectories:YES attributes:nil error:NULL]) {
    return NV_NOTIFICATIONS_APPLE_IO_ERROR;
  }
  int32_t rc = NV_NOTIFICATIONS_APPLE_OK;
  for (size_t i = 0u; i < r->attachment_count && rc == NV_NOTIFICATIONS_APPLE_OK; ++i) {
    const NvNotificationsAppleAttachment* att = &r->attachments[i];
    NSString* uri = nvn_string(att->uri);
    if (![uri hasPrefix:@"file://"]) {
      rc = NV_NOTIFICATIONS_APPLE_UNSUPPORTED; /* remote media belongs in the service extension */
      break;
    }
    NSString* path = nvn_file_uri_path(uri);
    if (path == nil) {
      rc = NV_NOTIFICATIONS_APPLE_INVALID_ARG;
      break;
    }
    off_t limit = nvn_attachment_limit(att->kind);
    int src = -1;
    rc = nvn_open_source(path, limit, &src);
    if (rc != NV_NOTIFICATIONS_APPLE_OK) break;
    NSString* ext = path.pathExtension.length > 0u ? path.pathExtension : nil;
    NSString* name = [[NSUUID UUID] UUIDString];
    NSURL* dst = [dir URLByAppendingPathComponent:ext != nil ? [name stringByAppendingPathExtension:ext] : name];
    rc = nvn_copy_bounded(src, dst.path, limit);
    close(src);
    if (rc != NV_NOTIFICATIONS_APPLE_OK) break;
    [staged addObject:dst];
    NSString* hint = nvn_type_hint(nvn_string(att->mime_type));
    NSDictionary* opts = hint != nil ? @{UNNotificationAttachmentOptionsTypeHintKey : hint} : nil;
    UNNotificationAttachment* made =
        nvn_make_attachment([NSString stringWithFormat:@"nv.attachment.%zu", i], dst, opts);
    if (made == nil) {
      rc = NV_NOTIFICATIONS_APPLE_IO_ERROR;
      break;
    }
    [out addObject:made];
  }
  if (rc != NV_NOTIFICATIONS_APPLE_OK) {
    nvn_discard_staged(staged);
    [staged removeAllObjects];
    [out removeAllObjects];
  }
  return rc;
}
#endif

/* Test hook (called from the Swift test target via `@_silgen_name`): stages one attachment and
 * writes the staged path into `out_path`. */
int32_t nvn_stage_file_for_testing(const char* uri, uint8_t kind, char* out_path, size_t out_cap) {
#if TARGET_OS_TV
  (void)uri;
  (void)kind;
  (void)out_path;
  (void)out_cap;
  return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
#else
  @autoreleasepool {
    NvNotificationsAppleAttachment att;
    memset(&att, 0, sizeof(att));
    att.uri = (NvNotificationsAppleStr){(const uint8_t*)uri, uri != NULL ? strlen(uri) : 0u};
    att.kind = kind;
    NvNotificationsAppleShowRequest req;
    memset(&req, 0, sizeof(req));
    req.attachments = &att;
    req.attachment_count = 1u;
    NSMutableArray<UNNotificationAttachment*>* made = [NSMutableArray array];
    NSMutableArray<NSURL*>* staged = [NSMutableArray array];
    int32_t rc = nvn_stage_attachments(&req, made, staged);
    if (rc == NV_NOTIFICATIONS_APPLE_OK && out_path != NULL && out_cap > 0u) {
      strlcpy(out_path, staged.firstObject.path.fileSystemRepresentation, out_cap);
    }
    return rc;
  }
#endif
}
