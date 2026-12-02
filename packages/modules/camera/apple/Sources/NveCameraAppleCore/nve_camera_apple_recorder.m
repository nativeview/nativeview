/* Production `AVAssetWriter` MP4/MOV video recorder with exact pause-offset PTS adjustment,
 * optional monotonic AAC audio, throttled progress/size checks, error reporting, and partial-file
 * deletion on cancel. */
#import "nve_camera_apple_internal.h"

#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#ifdef NVE_CAMERA_APPLE_RUST_BUILD
#define NveCameraAppleRecorderObj NveCameraAppleRustRecorderObj
#endif

static const int64_t kNveDefaultFrameStepNs = 33333333LL; /* 30 fps fallback when paused after 1 frame */
static const int64_t kNveProgressThrottleNs = 250000000LL; /* 250 ms progress emit cadence */
static const uint64_t kNveSizeCheckIntervalFrames = 15u;

@interface NveCameraAppleRecorderObj : NSObject
@property(nonatomic, strong) dispatch_queue_t queue;
@property(nonatomic, strong) AVAssetWriter* writer;
@property(nonatomic, strong) AVAssetWriterInput* videoInput;
@property(nonatomic, strong) AVAssetWriterInputPixelBufferAdaptor* pixelAdaptor;
@property(nonatomic, strong) AVAssetWriterInput* audioInput;
@property(nonatomic, copy) NSString* outputPath;
@property(nonatomic, assign) uint32_t width;
@property(nonatomic, assign) uint32_t height;
@property(nonatomic, assign) bool hasAudio;
@property(nonatomic, assign) bool active;
@property(nonatomic, assign) bool paused;
@property(nonatomic, assign) bool finalized;
@property(nonatomic, assign) bool cancelled;
@property(nonatomic, assign) bool sessionStarted;
@property(nonatomic, assign) bool needsResumeOffset;
@property(nonatomic, assign) bool limitReached;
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
@property(nonatomic, assign) int64_t lastProgressAdjNs;
@property(nonatomic, weak) NveCameraAppleCoreObj* progressCoreObj;
@property(nonatomic, assign) NveSurfaceToken progressSurface;
@property(nonatomic, assign) uint32_t progressSessionId;
@end

@implementation NveCameraAppleRecorderObj
@end

static AVFileType nve_file_type_for_path(NSString* path) {
  NSString* ext = path.pathExtension.lowercaseString;
  if ([ext isEqualToString:@"mov"] || [ext isEqualToString:@"qt"]) {
    return AVFileTypeQuickTimeMovie;
  }
  return AVFileTypeMPEG4;
}

static uint64_t nve_file_size_at_path(NSString* path) {
  if (path.length == 0u) return 0u;
  struct stat st;
  if (stat(path.fileSystemRepresentation, &st) != 0 || st.st_size < 0) return 0u;
  return (uint64_t)st.st_size;
}

static void nve_recorder_emit_error_once_locked(NveCameraAppleRecorderObj* obj, const char* fallback) {
  if (obj.errorEmitted) return;
  obj.errorEmitted = true;
  NveCameraAppleCoreObj* coreObj = obj.progressCoreObj;
  if (coreObj == nil || obj.progressSessionId == 0u) return;
  const NveDirectEventSink sink = nve_cam_apple_get_sink(coreObj);
  if (sink.emit_fn == NULL) return;
  NSError* err = obj.writer.error;
  const uint32_t code = err != nil ? (uint32_t)err.code : 1u;
  const char* msg = err.localizedDescription.UTF8String ?: fallback;
  (void)nve_mod_camera_push_error(
      sink, obj.progressSurface, obj.progressSessionId, code, nve_c11_str_view(msg));
}

static uint64_t nve_recorder_duration_ms_locked(NveCameraAppleRecorderObj* obj) {
  if (!obj.sessionStarted || obj.writtenFrames == 0u) {
    return 0u;
  }
  int64_t span = obj.lastAdjPtsNs - obj.startAdjPtsNs;
  if (span < 0) span = 0;
  const int64_t step = obj.lastFrameDeltaNs > 0 ? obj.lastFrameDeltaNs : kNveDefaultFrameStepNs;
  const int64_t total_ns = span + step;
  return (uint64_t)(total_ns / 1000000LL);
}

static CMSampleBufferRef nve_copy_sample_with_offset(CMSampleBufferRef sb, int64_t offset_ns) {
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

static int32_t nve_recorder_append_video_locked(
    NveCameraAppleRecorderObj* obj,
    CVPixelBufferRef pb,
    int64_t raw_pts_ns,
    bool wait_if_busy) {
  if (pb == NULL) return NVE_MOD_INVALID_ARG;
  if (!obj.active || obj.finalized || obj.cancelled) return NVE_MOD_INVALID_ARG;
  if (obj.paused || obj.limitReached) {
    return NVE_MOD_OK;
  }
  if (obj.writer.status == AVAssetWriterStatusFailed ||
      obj.writer.status == AVAssetWriterStatusCancelled) {
    nve_recorder_emit_error_once_locked(obj, "AVAssetWriter video failure");
    return NVE_MOD_IO_ERROR;
  }

  if (obj.needsResumeOffset) {
    if (obj.sessionStarted) {
      const int64_t step = obj.lastFrameDeltaNs > 0 ? obj.lastFrameDeltaNs : kNveDefaultFrameStepNs;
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
      return NVE_MOD_OK;
    }
  }
  if (obj.maxFileSizeBytes > 0u) {
    const bool due = (obj.sizeCheckFrames == 0u ||
                      (obj.sizeCheckFrames % kNveSizeCheckIntervalFrames) == 0u);
    obj.sizeCheckFrames += 1u;
    if (due && nve_file_size_at_path(obj.outputPath) >= obj.maxFileSizeBytes) {
      obj.limitReached = true;
      return NVE_MOD_OK;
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
    return NVE_MOD_OK;
  }

  const CMTime cm_pts = CMTimeMake(adj_pts_ns, 1000000000);
  if (!obj.sessionStarted) {
    [obj.writer startSessionAtSourceTime:cm_pts];
    obj.sessionStarted = true;
    obj.startAdjPtsNs = adj_pts_ns;
    obj.lastProgressAdjNs = adj_pts_ns;
  }

  if (![obj.pixelAdaptor appendPixelBuffer:pb withPresentationTime:cm_pts]) {
    nve_recorder_emit_error_once_locked(obj, "AVAssetWriter appendPixelBuffer failed");
    return NVE_MOD_IO_ERROR;
  }

  obj.lastRawPtsNs = raw_pts_ns;
  obj.lastAdjPtsNs = adj_pts_ns;
  obj.writtenFrames += 1u;

  NveCameraAppleCoreObj* coreObj = obj.progressCoreObj;
  if (coreObj != nil && (adj_pts_ns - obj.lastProgressAdjNs) >= kNveProgressThrottleNs) {
    obj.lastProgressAdjNs = adj_pts_ns;
    const NveDirectEventSink sink = nve_cam_apple_get_sink(coreObj);
    if (sink.emit_fn != NULL) {
      const uint64_t dur_ms = nve_recorder_duration_ms_locked(obj);
      const uint64_t bytes = nve_file_size_at_path(obj.outputPath);
      (void)nve_mod_camera_push_recording_progress(
          sink, obj.progressSurface, obj.progressSessionId, dur_ms, bytes);
    }
  }
  return NVE_MOD_OK;
}

NveCameraAppleRecorderObj* nve_cam_apple_recorder_obj_start(
    const char* output_path_utf8,
    uint32_t width,
    uint32_t height,
    uint32_t bitrate_bps,
    bool enable_audio,
    int32_t* out_status) {
  if (out_status != NULL) *out_status = NVE_MOD_INVALID_ARG;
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
    if ([fm fileExistsAtPath:path]) {
      [fm removeItemAtPath:path error:nil];
    }
    NSURL* url = [NSURL fileURLWithPath:path];
    NSError* err = nil;
    AVAssetWriter* writer = [[AVAssetWriter alloc] initWithURL:url
                                                      fileType:nve_file_type_for_path(path)
                                                         error:&err];
    if (writer == nil || err != nil) {
      if (out_status != NULL) *out_status = NVE_MOD_IO_ERROR;
      return nil;
    }

    const uint32_t eff_w = (width % 2u == 0u) ? width : (width > 1u ? width - 1u : 2u);
    const uint32_t eff_h = (height % 2u == 0u) ? height : (height > 1u ? height - 1u : 2u);
    NSMutableDictionary<NSString*, id>* comp = [NSMutableDictionary dictionary];
    if (bitrate_bps > 0u) {
      comp[AVVideoAverageBitRateKey] = @(bitrate_bps);
    }
    NSMutableDictionary<NSString*, id>* videoSettings = [@{
      AVVideoCodecKey : AVVideoCodecTypeH264,
      AVVideoWidthKey : @(eff_w),
      AVVideoHeightKey : @(eff_h),
    } mutableCopy];
    if (comp.count > 0u) {
      videoSettings[AVVideoCompressionPropertiesKey] = comp;
    }

    AVAssetWriterInput* videoInput =
        [[AVAssetWriterInput alloc] initWithMediaType:AVMediaTypeVideo outputSettings:videoSettings];
    videoInput.expectsMediaDataInRealTime = YES;
    if (![writer canAddInput:videoInput]) {
      if (out_status != NULL) *out_status = NVE_MOD_INTERNAL_ERROR;
      return nil;
    }
    [writer addInput:videoInput];

    NSDictionary<NSString*, id>* srcAttrs = @{
      (NSString*)kCVPixelBufferPixelFormatTypeKey : @(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange),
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

    if (![writer startWriting]) {
      if (out_status != NULL) *out_status = NVE_MOD_IO_ERROR;
      return nil;
    }

    NveCameraAppleRecorderObj* obj = [[NveCameraAppleRecorderObj alloc] init];
    obj.queue = dispatch_queue_create("nve.camera.recorder", DISPATCH_QUEUE_SERIAL);
    obj.writer = writer;
    obj.videoInput = videoInput;
    obj.pixelAdaptor = adaptor;
    obj.audioInput = audioInput;
    obj.outputPath = path;
    obj.width = eff_w;
    obj.height = eff_h;
    obj.hasAudio = attachedAudio;
    obj.active = true;
    if (out_status != NULL) *out_status = NVE_MOD_OK;
    return obj;
  }
}

static int32_t nve_recorder_obj_append_video_dispatch(
    NveCameraAppleRecorderObj* obj,
    CVPixelBufferRef pb,
    int64_t pts_ns,
    bool wait_if_busy) {
  if (obj == nil || pb == NULL) {
    return NVE_MOD_INVALID_ARG;
  }
  CVPixelBufferRetain(pb);
  __block int32_t rc = NVE_MOD_OK;
  dispatch_sync(obj.queue, ^{
    @autoreleasepool {
      rc = nve_recorder_append_video_locked(obj, pb, pts_ns, wait_if_busy);
    }
  });
  CVPixelBufferRelease(pb);
  return rc;
}

int32_t nve_cam_apple_recorder_obj_append_video_sb(
    NveCameraAppleRecorderObj* obj, CMSampleBufferRef sample_buffer) {
  if (obj == nil || sample_buffer == NULL) {
    return NVE_MOD_INVALID_ARG;
  }
  CVPixelBufferRef pb = CMSampleBufferGetImageBuffer(sample_buffer);
  if (pb == NULL) {
    return NVE_MOD_INVALID_ARG;
  }
  const int64_t pts_ns =
      nve_cam_cmtime_to_ns_signed(CMSampleBufferGetPresentationTimeStamp(sample_buffer));
  return nve_recorder_obj_append_video_dispatch(obj, pb, pts_ns, false);
}

int32_t nve_cam_apple_recorder_obj_append_audio_sb(
    NveCameraAppleRecorderObj* obj, CMSampleBufferRef sample_buffer) {
  if (obj == nil || sample_buffer == NULL) {
    return NVE_MOD_INVALID_ARG;
  }
  CFRetain(sample_buffer);
  __block int32_t rc = NVE_MOD_OK;
  dispatch_sync(obj.queue, ^{
    @autoreleasepool {
      if (!obj.active || obj.paused || obj.finalized || obj.cancelled || obj.limitReached ||
          !obj.sessionStarted || obj.needsResumeOffset || obj.audioInput == nil) {
        return;
      }
      if (obj.writer.status == AVAssetWriterStatusFailed ||
          obj.writer.status == AVAssetWriterStatusCancelled) {
        nve_recorder_emit_error_once_locked(obj, "AVAssetWriter audio failure");
        rc = NVE_MOD_IO_ERROR;
        return;
      }
      if (!obj.audioInput.isReadyForMoreMediaData) {
        return;
      }
      CMSampleBufferRef adjusted = nve_copy_sample_with_offset(sample_buffer, obj.pauseOffsetNs);
      if (adjusted != NULL) {
        const int64_t adj_ns =
            nve_cam_cmtime_to_ns_signed(CMSampleBufferGetPresentationTimeStamp(adjusted));
        if (adj_ns >= obj.startAdjPtsNs && (!obj.hasAudioPts || adj_ns > obj.lastAudioAdjPtsNs)) {
          if ([obj.audioInput appendSampleBuffer:adjusted]) {
            obj.lastAudioAdjPtsNs = adj_ns;
            obj.hasAudioPts = true;
          } else {
            nve_recorder_emit_error_once_locked(obj, "AVAssetWriter audio appendSampleBuffer failed");
            rc = NVE_MOD_IO_ERROR;
          }
        }
        CFRelease(adjusted);
      }
    }
  });
  CFRelease(sample_buffer);
  return rc;
}

void nve_cam_apple_recorder_obj_set_limits(
    NveCameraAppleRecorderObj* obj, uint64_t max_duration_ms, uint64_t max_file_size_bytes) {
  if (obj == nil) return;
  dispatch_sync(obj.queue, ^{
    obj.maxDurationMs = max_duration_ms;
    obj.maxFileSizeBytes = max_file_size_bytes;
  });
}

void nve_cam_apple_recorder_obj_set_progress_sink(
    NveCameraAppleRecorderObj* obj,
    NveCameraAppleCoreObj* coreObj,
    NveSurfaceToken surface,
    uint32_t session_id) {
  if (obj == nil) return;
  dispatch_sync(obj.queue, ^{
    obj.progressCoreObj = coreObj;
    obj.progressSurface = nve_cam_canonicalize_surface(surface);
    obj.progressSessionId = session_id;
  });
}

int32_t nve_cam_apple_recorder_obj_pause(NveCameraAppleRecorderObj* obj) {
  if (obj == nil) return NVE_MOD_INVALID_ARG;
  __block int32_t rc = NVE_MOD_OK;
  dispatch_sync(obj.queue, ^{
    if (!obj.active || obj.finalized || obj.cancelled) {
      rc = NVE_MOD_INVALID_ARG;
      return;
    }
    if (!obj.paused) {
      obj.paused = true;
      obj.needsResumeOffset = true;
    }
  });
  return rc;
}

int32_t nve_cam_apple_recorder_obj_resume(NveCameraAppleRecorderObj* obj) {
  if (obj == nil) return NVE_MOD_INVALID_ARG;
  __block int32_t rc = NVE_MOD_OK;
  dispatch_sync(obj.queue, ^{
    if (!obj.active || obj.finalized || obj.cancelled) {
      rc = NVE_MOD_INVALID_ARG;
      return;
    }
    obj.paused = false;
  });
  return rc;
}

static void nve_dispatch_stop_completion(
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

void nve_cam_apple_recorder_obj_stop_async(
    NveCameraAppleRecorderObj* obj,
    void (^completion)(int32_t, uint64_t, uint64_t, uint32_t, uint32_t, bool, NSString*)) {
  if (obj == nil) {
    nve_dispatch_stop_completion(completion, NVE_MOD_INVALID_ARG, 0u, 0u, 0u, 0u, false, @"");
    return;
  }
  dispatch_async(obj.queue, ^{
    @autoreleasepool {
      if (!obj.active || obj.finalized || obj.cancelled) {
        nve_dispatch_stop_completion(
            completion, NVE_MOD_INVALID_ARG, 0u, 0u, 0u, 0u, false, obj.outputPath);
        return;
      }
      obj.active = false;
      obj.finalized = true;
      const uint64_t dur_ms = nve_recorder_duration_ms_locked(obj);
      const uint32_t w = obj.width;
      const uint32_t h = obj.height;
      const bool has_audio = obj.hasAudio;
      NSString* path = obj.outputPath ?: @"";

      if (!obj.sessionStarted) {
        [obj.writer cancelWriting];
        [[NSFileManager defaultManager] removeItemAtPath:path error:nil];
        nve_dispatch_stop_completion(completion, NVE_MOD_OK, 0u, 0u, w, h, has_audio, path);
        return;
      }
      if (obj.writer.status != AVAssetWriterStatusWriting) {
        nve_recorder_emit_error_once_locked(obj, "AVAssetWriter failed before stop");
        nve_dispatch_stop_completion(completion, NVE_MOD_IO_ERROR, dur_ms, 0u, w, h, has_audio, path);
        return;
      }

      [obj.videoInput markAsFinished];
      if (obj.audioInput != nil) {
        [obj.audioInput markAsFinished];
      }
      [obj.writer finishWritingWithCompletionHandler:^{
        @autoreleasepool {
          const int32_t st =
              (obj.writer.status == AVAssetWriterStatusCompleted) ? NVE_MOD_OK : NVE_MOD_IO_ERROR;
          const uint64_t bytes = (st == NVE_MOD_OK) ? nve_file_size_at_path(path) : 0u;
          nve_dispatch_stop_completion(completion, st, dur_ms, bytes, w, h, has_audio, path);
        }
      }];
    }
  });
}

int32_t nve_cam_apple_recorder_obj_cancel(NveCameraAppleRecorderObj* obj) {
  if (obj == nil) return NVE_MOD_INVALID_ARG;
  dispatch_sync(obj.queue, ^{
    @autoreleasepool {
      if (obj.cancelled || obj.finalized) return;
      obj.active = false;
      obj.cancelled = true;
      obj.finalized = true;
      [obj.writer cancelWriting];
      if (obj.outputPath.length > 0u) {
        [[NSFileManager defaultManager] removeItemAtPath:obj.outputPath error:nil];
      }
    }
  });
  return NVE_MOD_OK;
}

/* Thin public C wrapper API for deterministic recorder tests and direct Rust callers. */
static NveCameraAppleRecorderObj* nve_rec_obj(NveCameraAppleRecorder* rec) {
  if (rec == NULL || rec->retained_obj == NULL) return nil;
  return (__bridge NveCameraAppleRecorderObj*)rec->retained_obj;
}

NveCameraAppleRecorder* nve_camera_apple_recorder_start(
    const char* output_path_utf8,
    uint32_t width,
    uint32_t height,
    uint32_t bitrate_bps,
    bool enable_audio,
    int32_t* out_status) {
  NveCameraAppleRecorderObj* obj = nve_cam_apple_recorder_obj_start(
      output_path_utf8, width, height, bitrate_bps, enable_audio, out_status);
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

int32_t nve_camera_apple_recorder_append_video_pb(
    NveCameraAppleRecorder* rec, void* cv_pixel_buffer, int64_t pts_ns) {
  return nve_recorder_obj_append_video_dispatch(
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
    dispatch_sync(obj.queue, ^{
      if (obj.active && !obj.finalized) {
        obj.active = false;
        obj.cancelled = true;
        obj.finalized = true;
        [obj.writer cancelWriting];
        if (obj.outputPath.length > 0u) {
          [[NSFileManager defaultManager] removeItemAtPath:obj.outputPath error:nil];
        }
      }
    });
    (void)obj;
  }
  free(rec);
}
