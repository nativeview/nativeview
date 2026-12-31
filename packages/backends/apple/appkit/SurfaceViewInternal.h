#pragma once

#import <nv/apple/appkit_surface_view.h>
#import <nv/apple/host_scroll.h>
#import <nv/apple/keyboard_observer.h>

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
  nv::apple::WindowRecordSlot<NvDisplayCutoutReport> _cutout;
  nv::apple::WindowRecordSlot<NvDisplayCornerRadii> _displayCorners;
  BOOL _viewportRenderedInPass;
}
@end

@interface NvAppKitSurfaceView (DragDropInternal)
- (void)_clearCachedDragPayload;
- (void)_syncRegisteredDraggedTypes;
@end
