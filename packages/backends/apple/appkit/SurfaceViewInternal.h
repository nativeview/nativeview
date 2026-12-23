#pragma once

#import <nv/apple/appkit_surface_view.h>

#include <cstdint>
#include <unordered_map>
#include <unordered_set>

namespace nv::apple {

struct MacDropTargetInfo {
  uint32_t events{0u};
  uint8_t accept{0u};
  uint8_t drop_effect{0u};
};

}  // namespace nv::apple

@interface NvAppKitSurfaceView () {
 @package
  BOOL _updatingScrollFrame;
  std::unordered_map<uint32_t, nv::apple::MacDropTargetInfo> _dropTargets;
  std::unordered_set<uint32_t> _disabledNodes;
  std::unordered_set<uint32_t> _opaqueBlockers;
  BOOL _dragTypesRegistered;
  uint32_t _activeDropNode;
  uint32_t _dragSessionSeq;
  uint32_t _activeDragSession;
  BOOL _hasCachedDragPayload;
  NSInteger _cachedDragSeq;
  NSArray<NSString *> *_cachedDragFiles;
  NSString *_cachedDragText;
  BOOL _hasLastCutout;
  size_t _lastCutoutLen;
  uint8_t _lastCutout[NV_DISPLAY_CUTOUT_MAX_BYTES];
  BOOL _viewportRenderedInPass;
}
@end

@interface NvAppKitSurfaceView (DragDropInternal)
- (void)_clearCachedDragPayload;
- (void)_syncRegisteredDraggedTypes;
@end
