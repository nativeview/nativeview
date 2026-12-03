/* Thin public C wrapper API over `NveCameraAppleRecorderObj` for deterministic recorder tests
 * and direct Rust/Swift callers. */
#import "nve_camera_apple_internal.h"

#include <stdlib.h>
#include <sys/stat.h>
#include <sys/statvfs.h>

AVFileType nve_cam_apple_recorder_file_type_for_path(NSString* path) {
  NSString* ext = path.pathExtension.lowercaseString;
  if ([ext isEqualToString:@"mov"] || [ext isEqualToString:@"qt"]) {
    return AVFileTypeQuickTimeMovie;
  }
  return AVFileTypeMPEG4;
}

uint64_t nve_cam_apple_recorder_file_size_at_path(NSString* path) {
  if (path.length == 0u) return 0u;
  struct stat st;
  if (stat(path.fileSystemRepresentation, &st) != 0 || st.st_size < 0) return 0u;
  return (uint64_t)st.st_size;
}

CMSampleBufferRef nve_cam_apple_recorder_copy_sample_with_offset(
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

static NveCameraAppleRecorderObj* nve_rec_obj(NveCameraAppleRecorder* rec) {
  if (rec == NULL || rec->retained_obj == NULL) return nil;
  return (__bridge NveCameraAppleRecorderObj*)rec->retained_obj;
}

NveCameraAppleRecorder* nve_camera_apple_recorder_start_ex(
    const char* output_path_utf8,
    uint32_t width,
    uint32_t height,
    uint32_t bitrate_bps,
    bool enable_audio,
    bool enable_hdr,
    int32_t* out_status) {
  NveCameraAppleRecorderObj* obj = nve_cam_apple_recorder_obj_start_ex(
      output_path_utf8, width, height, bitrate_bps, enable_audio, enable_hdr, 0u, out_status, NULL);
  if (obj == nil) return NULL;
  NveCameraAppleRecorder* rec = (NveCameraAppleRecorder*)calloc(1u, sizeof(NveCameraAppleRecorder));
  if (rec == NULL) {
    (void)nve_cam_apple_recorder_obj_cancel(obj);
    if (out_status != NULL) *out_status = NVE_MOD_INTERNAL_ERROR;
    return NULL;
  }
  rec->retained_obj = (__bridge_retained void*)obj;
  return rec;
}

NveCameraAppleRecorder* nve_camera_apple_recorder_start(
    const char* output_path_utf8,
    uint32_t width,
    uint32_t height,
    uint32_t bitrate_bps,
    bool enable_audio,
    int32_t* out_status) {
  return nve_camera_apple_recorder_start_ex(
      output_path_utf8, width, height, bitrate_bps, enable_audio, false, out_status);
}

void nve_camera_apple_recorder_set_min_disk_bytes(
    NveCameraAppleRecorder* rec, uint64_t min_stop_bytes) {
  nve_cam_apple_recorder_obj_set_min_disk_bytes(nve_rec_obj(rec), min_stop_bytes);
}

static NSString* nve_resolve_existing_volume_probe(NSString* path) {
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

bool nve_cam_apple_volume_available_statvfs_ns(NSString* path, uint64_t* out_bytes) {
  if (out_bytes != NULL) *out_bytes = 0u;
  NSString* probe = nve_resolve_existing_volume_probe(path);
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

bool nve_cam_apple_volume_available_ns(NSString* path, uint64_t* out_bytes) {
  if (out_bytes != NULL) *out_bytes = 0u;
  NSString* probe = nve_resolve_existing_volume_probe(path);
  if (probe == nil) return false;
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
  return nve_cam_apple_volume_available_statvfs_ns(probe, out_bytes);
}

bool nve_camera_apple_volume_available_bytes_checked(const char* path_utf8, uint64_t* out_bytes) {
  if (out_bytes != NULL) *out_bytes = 0u;
  if (path_utf8 == NULL || path_utf8[0] == '\0') return false;
  @autoreleasepool {
    NSString* path = [NSString stringWithUTF8String:path_utf8];
    return nve_cam_apple_volume_available_ns(path, out_bytes);
  }
}

uint64_t nve_camera_apple_volume_available_bytes(const char* path_utf8) {
  uint64_t bytes = 0u;
  return nve_camera_apple_volume_available_bytes_checked(path_utf8, &bytes) ? bytes : 0u;
}

int32_t nve_camera_apple_recorder_append_video_pb(
    NveCameraAppleRecorder* rec, void* cv_pixel_buffer, int64_t pts_ns) {
  return nve_cam_apple_recorder_obj_append_video_dispatch(
      nve_rec_obj(rec), (CVPixelBufferRef)cv_pixel_buffer, pts_ns, true);
}

int32_t nve_camera_apple_recorder_pause(NveCameraAppleRecorder* rec) {
  return nve_cam_apple_recorder_obj_pause(nve_rec_obj(rec));
}

int32_t nve_camera_apple_recorder_resume(NveCameraAppleRecorder* rec) {
  return nve_cam_apple_recorder_obj_resume(nve_rec_obj(rec));
}

int32_t nve_camera_apple_recorder_stop(
    NveCameraAppleRecorder* rec,
    uint64_t* out_duration_ms,
    uint64_t* out_bytes_written,
    uint32_t* out_width,
    uint32_t* out_height) {
  NveCameraAppleRecorderObj* obj = nve_rec_obj(rec);
  if (obj == nil) return NVE_MOD_INVALID_ARG;
  dispatch_semaphore_t sem = dispatch_semaphore_create(0);
  __block int32_t final_st = NVE_MOD_INTERNAL_ERROR;
  __block uint64_t final_dur = 0u;
  __block uint64_t final_bytes = 0u;
  __block uint32_t final_w = 0u;
  __block uint32_t final_h = 0u;
  nve_cam_apple_recorder_obj_stop_async(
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
}

int32_t nve_camera_apple_recorder_cancel(NveCameraAppleRecorder* rec) {
  return nve_cam_apple_recorder_obj_cancel(nve_rec_obj(rec));
}

void nve_camera_apple_recorder_destroy(NveCameraAppleRecorder* rec) {
  if (rec == NULL) return;
  if (rec->retained_obj != NULL) {
    NveCameraAppleRecorderObj* obj =
        (__bridge_transfer NveCameraAppleRecorderObj*)rec->retained_obj;
    rec->retained_obj = NULL;
    nve_cam_apple_recorder_obj_destroy_sync(obj);
    (void)obj;
  }
  free(rec);
}
