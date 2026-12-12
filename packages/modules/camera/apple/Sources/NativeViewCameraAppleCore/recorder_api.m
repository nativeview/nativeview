/* Thin public C wrapper API over `NvCameraAppleRecorderObj` for deterministic recorder tests
 * and direct Rust/Swift callers. */
#import "internal.h"

#include <stdlib.h>
#include <sys/stat.h>
#include <sys/statvfs.h>

#if NV_CAMERA_APPLE_HAS_AVCAPTURE
AVFileType nv_cam_apple_recorder_file_type_for_path(NSString* path) {
  NSString* ext = path.pathExtension.lowercaseString;
  if ([ext isEqualToString:@"mov"] || [ext isEqualToString:@"qt"]) {
    return AVFileTypeQuickTimeMovie;
  }
  return AVFileTypeMPEG4;
}
#endif

uint64_t nv_cam_apple_recorder_file_size_at_path(NSString* path) {
  if (path.length == 0u) return 0u;
  struct stat st;
  if (stat(path.fileSystemRepresentation, &st) != 0 || st.st_size < 0) return 0u;
  return (uint64_t)st.st_size;
}

CMSampleBufferRef nv_cam_apple_recorder_copy_sample_with_offset(
    CMSampleBufferRef sb, int64_t offset_ns) {
  if (offset_ns == 0) {
    CFRetain(sb);
    return sb;
  }
  CMItemCount count = 0;
  if (CMSampleBufferGetSampleTimingInfoArray(sb, 0, NULL, &count) != noErr || count <= 0) {
    return NULL;
  }
  CMSampleTimingInfo stack_info[8];
  CMSampleTimingInfo* timing = stack_info;
  if (count > 8) {
    timing = (CMSampleTimingInfo*)malloc((size_t)count * sizeof(CMSampleTimingInfo));
    if (timing == NULL) return NULL;
  }
  OSStatus st = CMSampleBufferGetSampleTimingInfoArray(sb, count, timing, &count);
  CMSampleBufferRef out = NULL;
  if (st == noErr) {
    const CMTime offset = CMTimeMake(offset_ns, 1000000000);
    for (CMItemCount i = 0; i < count; ++i) {
      if (CMTIME_IS_NUMERIC(timing[i].presentationTimeStamp)) {
        timing[i].presentationTimeStamp = CMTimeSubtract(timing[i].presentationTimeStamp, offset);
      }
      if (CMTIME_IS_NUMERIC(timing[i].decodeTimeStamp)) {
        timing[i].decodeTimeStamp = CMTimeSubtract(timing[i].decodeTimeStamp, offset);
      }
    }
    (void)CMSampleBufferCreateCopyWithNewTiming(kCFAllocatorDefault, sb, count, timing, &out);
  }
  if (timing != stack_info) {
    free(timing);
  }
  return out;
}

#if NV_CAMERA_APPLE_HAS_AVCAPTURE
static NvCameraAppleRecorderObj* nv_rec_obj(NvCameraAppleRecorder* rec) {
  if (rec == NULL || rec->retained_obj == NULL) return nil;
  return (__bridge NvCameraAppleRecorderObj*)rec->retained_obj;
}
#endif

NvCameraAppleRecorder* nv_camera_apple_recorder_start_ex(
    const char* output_path_utf8,
    uint32_t width,
    uint32_t height,
    uint32_t bitrate_bps,
    bool enable_audio,
    bool enable_hdr,
    int32_t* out_status) {
#if !NV_CAMERA_APPLE_HAS_AVCAPTURE
  (void)output_path_utf8;
  (void)width;
  (void)height;
  (void)bitrate_bps;
  (void)enable_audio;
  (void)enable_hdr;
  if (out_status != NULL) *out_status = NV_MOD_UNSUPPORTED;
  return NULL;
#else
  NvCameraAppleRecorderObj* obj = nv_cam_apple_recorder_obj_start_ex(
      output_path_utf8, width, height, bitrate_bps, enable_audio, enable_hdr, 0u, out_status, NULL);
  if (obj == nil) return NULL;
  NvCameraAppleRecorder* rec = (NvCameraAppleRecorder*)calloc(1u, sizeof(NvCameraAppleRecorder));
  if (rec == NULL) {
    (void)nv_cam_apple_recorder_obj_cancel(obj);
    if (out_status != NULL) *out_status = NV_MOD_INTERNAL_ERROR;
    return NULL;
  }
  rec->retained_obj = (__bridge_retained void*)obj;
  return rec;
#endif
}

NvCameraAppleRecorder* nv_camera_apple_recorder_start(
    const char* output_path_utf8,
    uint32_t width,
    uint32_t height,
    uint32_t bitrate_bps,
    bool enable_audio,
    int32_t* out_status) {
  return nv_camera_apple_recorder_start_ex(
      output_path_utf8, width, height, bitrate_bps, enable_audio, false, out_status);
}

void nv_camera_apple_recorder_set_min_disk_bytes(
    NvCameraAppleRecorder* rec, uint64_t min_stop_bytes) {
#if NV_CAMERA_APPLE_HAS_AVCAPTURE
  nv_cam_apple_recorder_obj_set_min_disk_bytes(nv_rec_obj(rec), min_stop_bytes);
#else
  (void)rec;
  (void)min_stop_bytes;
#endif
}

static NSString* nv_resolve_existing_volume_probe(NSString* path) {
  if (path.length == 0u) return nil;
  NSString* probe = path;
  NSFileManager* fm = [NSFileManager defaultManager];
  while (probe.length > 0u && ![fm fileExistsAtPath:probe]) {
    NSString* parent = probe.stringByDeletingLastPathComponent;
    if (parent.length == 0u) {
      probe = @".";
      break;
    }
    if ([parent isEqualToString:probe]) break;
    probe = parent;
  }
  return [fm fileExistsAtPath:probe] ? probe : nil;
}

bool nv_cam_apple_volume_available_statvfs_ns(NSString* path, uint64_t* out_bytes) {
  if (out_bytes != NULL) *out_bytes = 0u;
  NSString* probe = nv_resolve_existing_volume_probe(path);
  if (probe == nil) return false;
  struct statvfs sfs;
  if (statvfs(probe.fileSystemRepresentation, &sfs) != 0) return false;
  const uint64_t avail = (uint64_t)sfs.f_bavail;
  const uint64_t bsize = (uint64_t)sfs.f_frsize;
  if (out_bytes != NULL) {
    *out_bytes = (bsize > 0u && avail <= UINT64_MAX / bsize) ? (avail * bsize) : UINT64_MAX;
  }
  return true;
}

bool nv_cam_apple_volume_available_ns(NSString* path, uint64_t* out_bytes) {
  if (out_bytes != NULL) *out_bytes = 0u;
  NSString* probe = nv_resolve_existing_volume_probe(path);
  if (probe == nil) return false;
#if !TARGET_OS_TV && !TARGET_OS_WATCH
  NSURL* url = [NSURL fileURLWithPath:probe];
  id value = nil;
  NSError* err = nil;
  if ([url getResourceValue:&value
                     forKey:NSURLVolumeAvailableCapacityForImportantUsageKey
                      error:&err] &&
      [value isKindOfClass:[NSNumber class]]) {
    const int64_t cap = [(NSNumber*)value longLongValue];
    if (cap >= 0) {
      if (out_bytes != NULL) *out_bytes = (uint64_t)cap;
      return true;
    }
  }
#endif
  return nv_cam_apple_volume_available_statvfs_ns(probe, out_bytes);
}

bool nv_camera_apple_volume_available_bytes_checked(const char* path_utf8, uint64_t* out_bytes) {
  if (out_bytes != NULL) *out_bytes = 0u;
  if (path_utf8 == NULL || path_utf8[0] == '\0') return false;
  @autoreleasepool {
    NSString* path = [NSString stringWithUTF8String:path_utf8];
    return nv_cam_apple_volume_available_ns(path, out_bytes);
  }
}

uint64_t nv_camera_apple_volume_available_bytes(const char* path_utf8) {
  uint64_t bytes = 0u;
  return nv_camera_apple_volume_available_bytes_checked(path_utf8, &bytes) ? bytes : 0u;
}

int32_t nv_camera_apple_recorder_append_video_pb(
    NvCameraAppleRecorder* rec, void* cv_pixel_buffer, int64_t pts_ns) {
#if NV_CAMERA_APPLE_HAS_AVCAPTURE
  return nv_cam_apple_recorder_obj_append_video_dispatch(
      nv_rec_obj(rec), (CVPixelBufferRef)cv_pixel_buffer, pts_ns, true);
#else
  (void)rec;
  (void)cv_pixel_buffer;
  (void)pts_ns;
  return NV_MOD_UNSUPPORTED;
#endif
}

int32_t nv_camera_apple_recorder_pause(NvCameraAppleRecorder* rec) {
#if NV_CAMERA_APPLE_HAS_AVCAPTURE
  return nv_cam_apple_recorder_obj_pause(nv_rec_obj(rec));
#else
  (void)rec;
  return NV_MOD_UNSUPPORTED;
#endif
}

int32_t nv_camera_apple_recorder_resume(NvCameraAppleRecorder* rec) {
#if NV_CAMERA_APPLE_HAS_AVCAPTURE
  return nv_cam_apple_recorder_obj_resume(nv_rec_obj(rec));
#else
  (void)rec;
  return NV_MOD_UNSUPPORTED;
#endif
}

int32_t nv_camera_apple_recorder_stop(
    NvCameraAppleRecorder* rec,
    uint64_t* out_duration_ms,
    uint64_t* out_bytes_written,
    uint32_t* out_width,
    uint32_t* out_height) {
#if !NV_CAMERA_APPLE_HAS_AVCAPTURE
  (void)rec;
  if (out_duration_ms != NULL) *out_duration_ms = 0u;
  if (out_bytes_written != NULL) *out_bytes_written = 0u;
  if (out_width != NULL) *out_width = 0u;
  if (out_height != NULL) *out_height = 0u;
  return NV_MOD_UNSUPPORTED;
#else
  NvCameraAppleRecorderObj* obj = nv_rec_obj(rec);
  if (obj == nil) return NV_MOD_INVALID_ARG;
  dispatch_semaphore_t sem = dispatch_semaphore_create(0);
  __block int32_t final_st = NV_MOD_INTERNAL_ERROR;
  __block uint64_t final_dur = 0u;
  __block uint64_t final_bytes = 0u;
  __block uint32_t final_w = 0u;
  __block uint32_t final_h = 0u;
  nv_cam_apple_recorder_obj_stop_async(
      obj,
      ^(int32_t st, uint64_t dur, uint64_t bytes, uint32_t w, uint32_t h, bool ha, NSString* p) {
        (void)ha;
        (void)p;
        final_st = st;
        final_dur = dur;
        final_bytes = bytes;
        final_w = w;
        final_h = h;
        dispatch_semaphore_signal(sem);
      });
  dispatch_semaphore_wait(sem, DISPATCH_TIME_FOREVER);
  if (out_duration_ms != NULL) *out_duration_ms = final_dur;
  if (out_bytes_written != NULL) *out_bytes_written = final_bytes;
  if (out_width != NULL) *out_width = final_w;
  if (out_height != NULL) *out_height = final_h;
  return final_st;
#endif
}

int32_t nv_camera_apple_recorder_cancel(NvCameraAppleRecorder* rec) {
#if NV_CAMERA_APPLE_HAS_AVCAPTURE
  return nv_cam_apple_recorder_obj_cancel(nv_rec_obj(rec));
#else
  (void)rec;
  return NV_MOD_UNSUPPORTED;
#endif
}

void nv_camera_apple_recorder_destroy(NvCameraAppleRecorder* rec) {
  if (rec == NULL) return;
#if NV_CAMERA_APPLE_HAS_AVCAPTURE
  if (rec->retained_obj != NULL) {
    NvCameraAppleRecorderObj* obj =
        (__bridge_transfer NvCameraAppleRecorderObj*)rec->retained_obj;
    rec->retained_obj = NULL;
    nv_cam_apple_recorder_obj_destroy_sync(obj);
    (void)obj;
  }
#endif
  free(rec);
}
