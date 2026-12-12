/* Production `AVAssetWriter` MP4/MOV video recorder with exact pause-offset PTS adjustment,
 * optional monotonic AAC audio, HEVC Main10 HLG HDR encoding, volume disk-space preflight and
 * auto-stop (`NSURLVolumeAvailableCapacityForImportantUsageKey` / `statvfs`), throttled progress
 * events, error reporting, and partial-file deletion on cancel. */
#import "internal.h"
#if NV_CAMERA_APPLE_HAS_AVCAPTURE
#import <VideoToolbox/VideoToolbox.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#ifdef NV_CAMERA_APPLE_RUST_BUILD
#define NvCameraAppleRecorderObj NvCameraAppleRustRecorderObj
#endif

static const int64_t kNvDefaultFrameStepNs = 33333333LL; /* 30 fps fallback when paused after 1 frame */
static const int64_t kNvProgressThrottleNs = 250000000LL; /* 250 ms progress emit cadence */
static const uint64_t kNvSizeCheckIntervalFrames = 15u;

@interface NvCameraAppleRecorderObj : NSObject
@property(nonatomic, strong) dispatch_queue_t queue;
@property(nonatomic, strong) AVAssetWriter* writer;
@property(nonatomic, strong) AVAssetWriterInput* videoInput;
@property(nonatomic, strong) AVAssetWriterInputPixelBufferAdaptor* pixelAdaptor;
@property(nonatomic, strong) AVAssetWriterInput* audioInput;
@property(nonatomic, copy) NSString* outputPath;
@property(nonatomic, assign) uint32_t width;
@property(nonatomic, assign) uint32_t height;
@property(nonatomic, assign) bool hasAudio;
@property(nonatomic, assign) bool hdrEnabled;
@property(nonatomic, assign) bool active;
@property(nonatomic, assign) bool paused;
@property(nonatomic, assign) bool finalized;
@property(nonatomic, assign) bool cancelled;
@property(nonatomic, assign) bool sessionStarted;
@property(nonatomic, assign) bool needsResumeOffset;
@property(nonatomic, assign) bool limitReached;
@property(nonatomic, assign) bool autoFinalizing;
@property(nonatomic, strong) dispatch_group_t autoFinalizeGroup;
@property(nonatomic, assign) bool errorEmitted;
@property(nonatomic, assign) bool hasAudioPts;
@property(nonatomic, assign) int64_t startAdjPtsNs;
@property(nonatomic, assign) int64_t lastRawPtsNs;
@property(nonatomic, assign) int64_t lastAdjPtsNs;
@property(nonatomic, assign) int64_t lastFrameDeltaNs;
@property(nonatomic, assign) int64_t lastAudioAdjPtsNs;
@property(nonatomic, assign) int64_t pauseOffsetNs;
@property(nonatomic, assign) uint64_t writtenFrames;
@property(nonatomic, assign) uint64_t sizeCheckFrames;
@property(nonatomic, assign) uint64_t maxDurationMs;
@property(nonatomic, assign) uint64_t maxFileSizeBytes;
@property(nonatomic, assign) uint64_t minStopDiskBytes;
@property(nonatomic, assign) int64_t lastProgressAdjNs;
@property(nonatomic, weak) NvCameraAppleCoreObj* progressCoreObj;
@property(nonatomic, assign) NvSurfaceToken progressSurface;
@property(nonatomic, assign) uint32_t progressSessionId;
@end

@implementation NvCameraAppleRecorderObj
@end

static void nv_recorder_emit_coded_error_once_locked(
    NvCameraAppleRecorderObj* obj, uint32_t explicit_code, const char* fallback) {
  if (obj.errorEmitted) return;
  obj.errorEmitted = true;
  NvCameraAppleCoreObj* coreObj = obj.progressCoreObj;
  if (coreObj == nil || obj.progressSessionId == 0u) return;
  NvDirectEventSink sink;
  if (!nv_cam_apple_begin_sink_cb(coreObj, &sink)) return;
  NSError* err = obj.writer.error;
  const uint32_t code = explicit_code != 0u ? explicit_code : (err != nil ? (uint32_t)err.code : 1u);
  const char* msg = (explicit_code != 0u ? fallback : (err.localizedDescription.UTF8String ?: fallback));
  (void)nv_mod_camera_push_error(
      sink, obj.progressSurface, obj.progressSessionId, code, nv_c11_str_view(msg));
  nv_cam_apple_end_sink_cb(coreObj);
}

static uint64_t nv_recorder_duration_ms_locked(NvCameraAppleRecorderObj* obj) {
  if (!obj.sessionStarted || obj.writtenFrames == 0u) {
    return 0u;
  }
  int64_t span = obj.lastAdjPtsNs - obj.startAdjPtsNs;
  if (span < 0) span = 0;
  const int64_t step = obj.lastFrameDeltaNs > 0 ? obj.lastFrameDeltaNs : kNvDefaultFrameStepNs;
  const int64_t total_ns = span + step;
  return (uint64_t)(total_ns / 1000000LL);
}

static void nv_recorder_auto_finalize_locked(NvCameraAppleRecorderObj* obj) {
  if (obj.autoFinalizing || obj.finalized || obj.cancelled) return;
  obj.autoFinalizing = true;
  if (obj.sessionStarted && obj.writer.status == AVAssetWriterStatusWriting) {
    dispatch_group_t grp = dispatch_group_create();
    obj.autoFinalizeGroup = grp;
    dispatch_group_enter(grp);
    [obj.videoInput markAsFinished];
    if (obj.audioInput != nil) {
      [obj.audioInput markAsFinished];
    }
    [obj.writer finishWritingWithCompletionHandler:^{
      dispatch_group_leave(grp);
    }];
  } else if (obj.writer.status == AVAssetWriterStatusWriting) {
    [obj.writer cancelWriting];
  }
}

static int32_t nv_recorder_append_video_locked(
    NvCameraAppleRecorderObj* obj,
    CVPixelBufferRef pb,
    int64_t raw_pts_ns,
    bool wait_if_busy) {
  if (pb == NULL) return NV_MOD_INVALID_ARG;
  if (!obj.active || obj.finalized || obj.cancelled) return NV_MOD_INVALID_ARG;
  if (obj.paused || obj.limitReached) {
    return NV_MOD_OK;
  }
  if (obj.writer.status == AVAssetWriterStatusFailed ||
      obj.writer.status == AVAssetWriterStatusCancelled) {
    nv_recorder_emit_coded_error_once_locked(obj, 0u, "AVAssetWriter video failure");
    return NV_MOD_IO_ERROR;
  }

  if (obj.needsResumeOffset) {
    if (obj.sessionStarted) {
      const int64_t step = obj.lastFrameDeltaNs > 0 ? obj.lastFrameDeltaNs : kNvDefaultFrameStepNs;
      const int64_t expected_next_raw = obj.lastRawPtsNs + step;
      const int64_t gap = raw_pts_ns - expected_next_raw;
      if (gap > 0) {
        obj.pauseOffsetNs += gap;
      }
    }
    obj.needsResumeOffset = false;
  }

  int64_t adj_pts_ns = raw_pts_ns - obj.pauseOffsetNs;
  if (obj.sessionStarted) {
    if (adj_pts_ns <= obj.lastAdjPtsNs) {
      const int64_t min_step = obj.lastFrameDeltaNs > 0 ? obj.lastFrameDeltaNs : 1000000LL;
      const int64_t bumped = obj.lastAdjPtsNs + min_step;
      obj.pauseOffsetNs = raw_pts_ns - bumped;
      adj_pts_ns = bumped;
    } else {
      const int64_t delta = adj_pts_ns - obj.lastAdjPtsNs;
      if (delta > 0 && delta < 1000000000LL) {
        obj.lastFrameDeltaNs = delta;
      }
    }
  }

  if (obj.maxDurationMs > 0u && obj.sessionStarted) {
    const int64_t cur_ms = (adj_pts_ns - obj.startAdjPtsNs) / 1000000LL;
    if (cur_ms >= (int64_t)obj.maxDurationMs) {
      obj.limitReached = true;
      return NV_MOD_OK;
    }
  }

  const bool checkDue = (obj.sizeCheckFrames == 0u ||
                         (obj.sizeCheckFrames % kNvSizeCheckIntervalFrames) == 0u);
  obj.sizeCheckFrames += 1u;
  if (checkDue) {
    if (obj.maxFileSizeBytes > 0u &&
        nv_cam_apple_recorder_file_size_at_path(obj.outputPath) >= obj.maxFileSizeBytes) {
      obj.limitReached = true;
      return NV_MOD_OK;
    }
    if (obj.minStopDiskBytes > 0u) {
      uint64_t avail = 0u;
      /* Use fast non-blocking `statvfs` on `videoQueue` (never CacheDelete XPC). */
      if (nv_cam_apple_volume_available_statvfs_ns(obj.outputPath, &avail) &&
          avail < obj.minStopDiskBytes) {
        obj.limitReached = true;
        nv_recorder_emit_coded_error_once_locked(
            obj, NV_HYBRID_CAMERA_ERROR_CODE_DISK_FULL,
            "disk full: auto-stopping video recording");
        nv_recorder_auto_finalize_locked(obj);
        return NV_MOD_IO_ERROR;
      }
    }
  }

  if (wait_if_busy) {
    for (int spins = 0; spins < 500 && !obj.videoInput.isReadyForMoreMediaData &&
                        obj.writer.status == AVAssetWriterStatusWriting;
         ++spins) {
      usleep(1000u);
    }
  }
  if (!obj.videoInput.isReadyForMoreMediaData) {
    return NV_MOD_OK;
  }

  const CMTime cm_pts = CMTimeMake(adj_pts_ns, 1000000000);
  if (!obj.sessionStarted) {
    [obj.writer startSessionAtSourceTime:cm_pts];
    obj.sessionStarted = true;
    obj.startAdjPtsNs = adj_pts_ns;
    obj.lastProgressAdjNs = adj_pts_ns;
  }

  if (![obj.pixelAdaptor appendPixelBuffer:pb withPresentationTime:cm_pts]) {
    nv_recorder_emit_coded_error_once_locked(obj, 0u, "AVAssetWriter appendPixelBuffer failed");
    return NV_MOD_IO_ERROR;
  }

  obj.lastRawPtsNs = raw_pts_ns;
  obj.lastAdjPtsNs = adj_pts_ns;
  obj.writtenFrames += 1u;

  NvCameraAppleCoreObj* coreObj = obj.progressCoreObj;
  if (coreObj != nil && (adj_pts_ns - obj.lastProgressAdjNs) >= kNvProgressThrottleNs) {
    obj.lastProgressAdjNs = adj_pts_ns;
    NvDirectEventSink sink;
    if (nv_cam_apple_begin_sink_cb(coreObj, &sink)) {
      const uint64_t dur_ms = nv_recorder_duration_ms_locked(obj);
      const uint64_t bytes = nv_cam_apple_recorder_file_size_at_path(obj.outputPath);
      (void)nv_mod_camera_push_recording_progress(
          sink, obj.progressSurface, obj.progressSessionId, dur_ms, bytes);
      nv_cam_apple_end_sink_cb(coreObj);
    }
  }
  return NV_MOD_OK;
}

NvCameraAppleRecorderObj* nv_cam_apple_recorder_obj_start_ex(
    const char* output_path_utf8,
    uint32_t width,
    uint32_t height,
    uint32_t bitrate_bps,
    bool enable_audio,
    bool enable_hdr,
    OSType pixel_format,
    int32_t* out_status,
    bool* out_disk_full) {
  if (out_status != NULL) *out_status = NV_MOD_INVALID_ARG;
  if (out_disk_full != NULL) *out_disk_full = false;
  if (output_path_utf8 == NULL || output_path_utf8[0] == '\0' || width == 0u || height == 0u) {
    return nil;
  }
  @autoreleasepool {
    NSString* path = [NSString stringWithUTF8String:output_path_utf8];
    if (path.length == 0u) {
      return nil;
    }
    NSFileManager* fm = [NSFileManager defaultManager];
    NSString* parent = path.stringByDeletingLastPathComponent;
    if (parent.length > 0u) {
      [fm createDirectoryAtPath:parent withIntermediateDirectories:YES attributes:nil error:nil];
    }
    uint64_t avail_bytes = 0u;
    if (nv_cam_apple_volume_available_ns(path, &avail_bytes) &&
        avail_bytes < (uint64_t)NV_CAMERA_MIN_START_DISK_BYTES) {
      if (out_disk_full != NULL) *out_disk_full = true;
      if (out_status != NULL) *out_status = NV_MOD_IO_ERROR;
      return nil;
    }
    if ([fm fileExistsAtPath:path]) {
      [fm removeItemAtPath:path error:nil];
    }
    NSURL* url = [NSURL fileURLWithPath:path];
    NSError* err = nil;
    AVAssetWriter* writer = [[AVAssetWriter alloc] initWithURL:url
                                                      fileType:nv_cam_apple_recorder_file_type_for_path(path)
                                                         error:&err];
    if (writer == nil || err != nil) {
      if (out_status != NULL) *out_status = NV_MOD_IO_ERROR;
      return nil;
    }

    const uint32_t eff_w = (width % 2u == 0u) ? width : (width > 1u ? width - 1u : 2u);
    const uint32_t eff_h = (height % 2u == 0u) ? height : (height > 1u ? height - 1u : 2u);
    NSMutableDictionary<NSString*, id>* comp = [NSMutableDictionary dictionary];
    if (bitrate_bps > 0u) {
      comp[AVVideoAverageBitRateKey] = @(bitrate_bps);
    }
    NSMutableDictionary<NSString*, id>* videoSettings = nil;
    OSType srcPixFmt = pixel_format != 0u ? pixel_format : kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;
    bool actualHdr = false;
    if (enable_hdr) {
      NSMutableDictionary<NSString*, id>* hdrComp = [comp mutableCopy];
      hdrComp[AVVideoProfileLevelKey] = (__bridge NSString*)kVTProfileLevel_HEVC_Main10_AutoLevel;
      NSMutableDictionary<NSString*, id>* hdrSettings = [@{
        AVVideoCodecKey : AVVideoCodecTypeHEVC,
        AVVideoWidthKey : @(eff_w),
        AVVideoHeightKey : @(eff_h),
        AVVideoColorPropertiesKey : @{
          AVVideoColorPrimariesKey : AVVideoColorPrimaries_ITU_R_2020,
          AVVideoTransferFunctionKey : AVVideoTransferFunction_ITU_R_2100_HLG,
          AVVideoYCbCrMatrixKey : AVVideoYCbCrMatrix_ITU_R_2020,
        },
        AVVideoCompressionPropertiesKey : hdrComp,
      } mutableCopy];
      if ([writer canApplyOutputSettings:hdrSettings forMediaType:AVMediaTypeVideo]) {
        videoSettings = hdrSettings;
        srcPixFmt = (pixel_format == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange)
                        ? kCVPixelFormatType_420YpCbCr10BiPlanarFullRange
                        : kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange;
        actualHdr = true;
      }
    }
    if (videoSettings == nil) {
      videoSettings = [@{
        AVVideoCodecKey : AVVideoCodecTypeH264,
        AVVideoWidthKey : @(eff_w),
        AVVideoHeightKey : @(eff_h),
      } mutableCopy];
      if (comp.count > 0u) {
        videoSettings[AVVideoCompressionPropertiesKey] = comp;
      }
      if (![writer canApplyOutputSettings:videoSettings forMediaType:AVMediaTypeVideo]) {
        if (out_status != NULL) *out_status = NV_MOD_UNSUPPORTED;
        return nil;
      }
    }

    AVAssetWriterInput* videoInput =
        [[AVAssetWriterInput alloc] initWithMediaType:AVMediaTypeVideo outputSettings:videoSettings];
    videoInput.expectsMediaDataInRealTime = YES;
    if (![writer canAddInput:videoInput]) {
      if (out_status != NULL) *out_status = NV_MOD_INTERNAL_ERROR;
      return nil;
    }
    [writer addInput:videoInput];

    NSDictionary<NSString*, id>* srcAttrs = @{
      (NSString*)kCVPixelBufferPixelFormatTypeKey : @(srcPixFmt),
      (NSString*)kCVPixelBufferWidthKey : @(eff_w),
      (NSString*)kCVPixelBufferHeightKey : @(eff_h),
    };
    AVAssetWriterInputPixelBufferAdaptor* adaptor =
        [[AVAssetWriterInputPixelBufferAdaptor alloc] initWithAssetWriterInput:videoInput
                                                   sourcePixelBufferAttributes:srcAttrs];

    AVAssetWriterInput* audioInput = nil;
    bool attachedAudio = false;
    if (enable_audio) {
      NSDictionary<NSString*, id>* audioSettings = @{
        AVFormatIDKey : @(kAudioFormatMPEG4AAC),
        AVNumberOfChannelsKey : @1,
        AVSampleRateKey : @44100.0,
        AVEncoderBitRateKey : @128000,
      };
      if ([writer canApplyOutputSettings:audioSettings forMediaType:AVMediaTypeAudio]) {
        AVAssetWriterInput* candidate =
            [[AVAssetWriterInput alloc] initWithMediaType:AVMediaTypeAudio
                                           outputSettings:audioSettings];
        candidate.expectsMediaDataInRealTime = YES;
        if ([writer canAddInput:candidate]) {
          [writer addInput:candidate];
          audioInput = candidate;
          attachedAudio = true;
        }
      }
    }

    if (![writer startWriting]) {
      if (out_status != NULL) *out_status = NV_MOD_IO_ERROR;
      return nil;
    }

    NvCameraAppleRecorderObj* obj = [[NvCameraAppleRecorderObj alloc] init];
    obj.queue = dispatch_queue_create("nv.camera.recorder", DISPATCH_QUEUE_SERIAL);
    obj.writer = writer;
    obj.videoInput = videoInput;
    obj.pixelAdaptor = adaptor;
    obj.audioInput = audioInput;
    obj.outputPath = path;
    obj.width = eff_w;
    obj.height = eff_h;
    obj.hasAudio = attachedAudio;
    obj.hdrEnabled = actualHdr;
    obj.minStopDiskBytes = (uint64_t)NV_CAMERA_MIN_STOP_DISK_BYTES;
    obj.active = true;
    if (out_status != NULL) *out_status = NV_MOD_OK;
    return obj;
  }
}

NvCameraAppleRecorderObj* nv_cam_apple_recorder_obj_start(
    const char* output_path_utf8,
    uint32_t width,
    uint32_t height,
    uint32_t bitrate_bps,
    bool enable_audio,
    int32_t* out_status) {
  return nv_cam_apple_recorder_obj_start_ex(
      output_path_utf8, width, height, bitrate_bps, enable_audio, false, 0u, out_status, NULL);
}

void nv_cam_apple_recorder_obj_set_min_disk_bytes(
    NvCameraAppleRecorderObj* obj, uint64_t min_stop_bytes) {
  if (obj == nil) return;
  dispatch_sync(obj.queue, ^{
    obj.minStopDiskBytes = min_stop_bytes;
  });
}

int32_t nv_cam_apple_recorder_obj_append_video_dispatch(
    NvCameraAppleRecorderObj* obj,
    CVPixelBufferRef pb,
    int64_t pts_ns,
    bool wait_if_busy) {
  if (obj == nil || pb == NULL) {
    return NV_MOD_INVALID_ARG;
  }
  CVPixelBufferRetain(pb);
  __block int32_t rc = NV_MOD_OK;
  dispatch_sync(obj.queue, ^{
    @autoreleasepool {
      rc = nv_recorder_append_video_locked(obj, pb, pts_ns, wait_if_busy);
    }
  });
  CVPixelBufferRelease(pb);
  return rc;
}

int32_t nv_cam_apple_recorder_obj_append_video_sb(
    NvCameraAppleRecorderObj* obj, CMSampleBufferRef sample_buffer) {
  if (obj == nil || sample_buffer == NULL) {
    return NV_MOD_INVALID_ARG;
  }
  CVPixelBufferRef pb = CMSampleBufferGetImageBuffer(sample_buffer);
  if (pb == NULL) {
    return NV_MOD_INVALID_ARG;
  }
  const int64_t pts_ns =
      nv_cam_cmtime_to_ns_signed(CMSampleBufferGetPresentationTimeStamp(sample_buffer));
  return nv_cam_apple_recorder_obj_append_video_dispatch(obj, pb, pts_ns, false);
}

int32_t nv_cam_apple_recorder_obj_append_audio_sb(
    NvCameraAppleRecorderObj* obj, CMSampleBufferRef sample_buffer) {
  if (obj == nil || sample_buffer == NULL) {
    return NV_MOD_INVALID_ARG;
  }
  CFRetain(sample_buffer);
  __block int32_t rc = NV_MOD_OK;
  dispatch_sync(obj.queue, ^{
    @autoreleasepool {
      if (!obj.active || obj.paused || obj.finalized || obj.cancelled || obj.limitReached ||
          !obj.sessionStarted || obj.needsResumeOffset || obj.audioInput == nil) {
        return;
      }
      if (obj.writer.status == AVAssetWriterStatusFailed ||
          obj.writer.status == AVAssetWriterStatusCancelled) {
        nv_recorder_emit_coded_error_once_locked(obj, 0u, "AVAssetWriter audio failure");
        rc = NV_MOD_IO_ERROR;
        return;
      }
      if (!obj.audioInput.isReadyForMoreMediaData) {
        return;
      }
      CMSampleBufferRef adjusted = nv_cam_apple_recorder_copy_sample_with_offset(sample_buffer, obj.pauseOffsetNs);
      if (adjusted != NULL) {
        const int64_t adj_ns =
            nv_cam_cmtime_to_ns_signed(CMSampleBufferGetPresentationTimeStamp(adjusted));
        if (adj_ns >= obj.startAdjPtsNs && (!obj.hasAudioPts || adj_ns > obj.lastAudioAdjPtsNs)) {
          if ([obj.audioInput appendSampleBuffer:adjusted]) {
            obj.lastAudioAdjPtsNs = adj_ns;
            obj.hasAudioPts = true;
          } else {
            nv_recorder_emit_coded_error_once_locked(
                obj, 0u, "AVAssetWriter audio appendSampleBuffer failed");
            rc = NV_MOD_IO_ERROR;
          }
        }
        CFRelease(adjusted);
      }
    }
  });
  CFRelease(sample_buffer);
  return rc;
}

void nv_cam_apple_recorder_obj_set_limits(
    NvCameraAppleRecorderObj* obj, uint64_t max_duration_ms, uint64_t max_file_size_bytes) {
  if (obj == nil) return;
  dispatch_sync(obj.queue, ^{
    obj.maxDurationMs = max_duration_ms;
    obj.maxFileSizeBytes = max_file_size_bytes;
  });
}

void nv_cam_apple_recorder_obj_set_progress_sink(
    NvCameraAppleRecorderObj* obj,
    NvCameraAppleCoreObj* coreObj,
    NvSurfaceToken surface,
    uint32_t session_id) {
  if (obj == nil) return;
  dispatch_sync(obj.queue, ^{
    obj.progressCoreObj = coreObj;
    obj.progressSurface = nv_cam_canonicalize_surface(surface);
    obj.progressSessionId = session_id;
  });
}

int32_t nv_cam_apple_recorder_obj_pause(NvCameraAppleRecorderObj* obj) {
  if (obj == nil) return NV_MOD_INVALID_ARG;
  __block int32_t rc = NV_MOD_OK;
  dispatch_sync(obj.queue, ^{
    if (!obj.active || obj.finalized || obj.cancelled) {
      rc = NV_MOD_INVALID_ARG;
      return;
    }
    if (!obj.paused) {
      obj.paused = true;
      obj.needsResumeOffset = true;
    }
  });
  return rc;
}

int32_t nv_cam_apple_recorder_obj_resume(NvCameraAppleRecorderObj* obj) {
  if (obj == nil) return NV_MOD_INVALID_ARG;
  __block int32_t rc = NV_MOD_OK;
  dispatch_sync(obj.queue, ^{
    if (!obj.active || obj.finalized || obj.cancelled) {
      rc = NV_MOD_INVALID_ARG;
      return;
    }
    obj.paused = false;
  });
  return rc;
}

static void nv_dispatch_stop_completion(
    void (^completion)(int32_t, uint64_t, uint64_t, uint32_t, uint32_t, bool, NSString*),
    int32_t st, uint64_t dur_ms, uint64_t bytes, uint32_t w, uint32_t h,
    bool has_audio, NSString* path) {
  if (!completion) return;
  NSString* safePath = path ?: @"";
  dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
    @autoreleasepool {
      completion(st, dur_ms, bytes, w, h, has_audio, safePath);
    }
  });
}

void nv_cam_apple_recorder_obj_stop_async(
    NvCameraAppleRecorderObj* obj,
    void (^completion)(int32_t, uint64_t, uint64_t, uint32_t, uint32_t, bool, NSString*)) {
  if (obj == nil) {
    nv_dispatch_stop_completion(completion, NV_MOD_INVALID_ARG, 0u, 0u, 0u, 0u, false, @"");
    return;
  }
  dispatch_async(obj.queue, ^{
    @autoreleasepool {
      if (!obj.active || obj.finalized || obj.cancelled) {
        nv_dispatch_stop_completion(
            completion, NV_MOD_INVALID_ARG, 0u, 0u, 0u, 0u, false, obj.outputPath);
        return;
      }
      obj.active = false;
      obj.finalized = true;
      const uint64_t dur_ms = nv_recorder_duration_ms_locked(obj);
      const uint32_t w = obj.width;
      const uint32_t h = obj.height;
      const bool has_audio = obj.hasAudio;
      NSString* path = obj.outputPath ?: @"";

      if (!obj.sessionStarted) {
        [obj.writer cancelWriting];
        [[NSFileManager defaultManager] removeItemAtPath:path error:nil];
        nv_dispatch_stop_completion(completion, NV_MOD_OK, 0u, 0u, w, h, has_audio, path);
        return;
      }
      if (obj.autoFinalizing) {
        dispatch_group_t grp = obj.autoFinalizeGroup;
        if (grp != nil) {
          dispatch_group_notify(grp, dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
            @autoreleasepool {
              const int32_t st = (obj.writer.status == AVAssetWriterStatusCompleted)
                                     ? NV_MOD_OK
                                     : NV_MOD_IO_ERROR;
              const uint64_t bytes = (st == NV_MOD_OK) ? nv_cam_apple_recorder_file_size_at_path(path) : 0u;
              if (completion) completion(st, dur_ms, bytes, w, h, has_audio, path);
            }
          });
        } else {
          const int32_t st =
              (obj.writer.status == AVAssetWriterStatusCompleted) ? NV_MOD_OK : NV_MOD_IO_ERROR;
          const uint64_t bytes = (st == NV_MOD_OK) ? nv_cam_apple_recorder_file_size_at_path(path) : 0u;
          nv_dispatch_stop_completion(completion, st, dur_ms, bytes, w, h, has_audio, path);
        }
        return;
      }
      if (obj.writer.status != AVAssetWriterStatusWriting) {
        nv_recorder_emit_coded_error_once_locked(obj, 0u, "AVAssetWriter failed before stop");
        nv_dispatch_stop_completion(completion, NV_MOD_IO_ERROR, dur_ms, 0u, w, h, has_audio, path);
        return;
      }

      [obj.videoInput markAsFinished];
      if (obj.audioInput != nil) {
        [obj.audioInput markAsFinished];
      }
      [obj.writer finishWritingWithCompletionHandler:^{
        @autoreleasepool {
          const int32_t st =
              (obj.writer.status == AVAssetWriterStatusCompleted) ? NV_MOD_OK : NV_MOD_IO_ERROR;
          const uint64_t bytes = (st == NV_MOD_OK) ? nv_cam_apple_recorder_file_size_at_path(path) : 0u;
          nv_dispatch_stop_completion(completion, st, dur_ms, bytes, w, h, has_audio, path);
        }
      }];
    }
  });
}

static void nv_recorder_cancel_or_destroy_sync(
    NvCameraAppleRecorderObj* obj, bool require_active) {
  __block dispatch_group_t waitGroup = nil;
  __block NSString* pathToRemove = nil;
  dispatch_sync(obj.queue, ^{
    @autoreleasepool {
      if (obj.cancelled || obj.finalized || (require_active && !obj.active)) return;
      obj.active = false;
      obj.cancelled = true;
      obj.finalized = true;
      pathToRemove = obj.outputPath;
      if (obj.autoFinalizing) {
        waitGroup = obj.autoFinalizeGroup;
      } else {
        [obj.writer cancelWriting];
      }
    }
  });
  if (waitGroup != nil) dispatch_group_wait(waitGroup, DISPATCH_TIME_FOREVER);
  if (pathToRemove.length > 0u) {
    [[NSFileManager defaultManager] removeItemAtPath:pathToRemove error:nil];
  }
}

int32_t nv_cam_apple_recorder_obj_cancel(NvCameraAppleRecorderObj* obj) {
  if (obj == nil) return NV_MOD_INVALID_ARG;
  nv_recorder_cancel_or_destroy_sync(obj, false);
  return NV_MOD_OK;
}

void nv_cam_apple_recorder_obj_destroy_sync(NvCameraAppleRecorderObj* obj) {
  if (obj == nil) return;
  nv_recorder_cancel_or_destroy_sync(obj, true);
}
#endif /* NV_CAMERA_APPLE_HAS_AVCAPTURE */
