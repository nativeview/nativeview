/* Session state events and `closeSession`, shared by the `AVCapture*` session (`session.m`) and
 * the unsupported-platform stub (`unsupported.m`). */
#import "internal.h"

@implementation NvCameraAppleSessionObj (NvSessionEvents)

- (void)emitSessionState:(NvHybridCameraSessionState)state {
  NvCameraAppleCoreObj* coreObj = self.coreObj;
  if (coreObj == nil || self.sessionId == 0u) return;
  NvDirectEventSink sink;
  if (nv_cam_apple_begin_sink_cb(coreObj, &sink)) {
    (void)nv_mod_camera_push_session_state_changed(sink, self.surface, self.sessionId, state);
    nv_cam_apple_end_sink_cb(coreObj);
  }
}

@end

int32_t nv_cam_apple_close_session_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id) {
  NvCameraAppleSessionObj* session = nv_cam_apple_core_remove_session_for_surface(coreObj, surface, session_id);
  if (session == nil) return NV_MOD_NOT_FOUND;
  nv_cam_apple_session_close_sync(session, coreObj);
  return NV_MOD_OK;
}
