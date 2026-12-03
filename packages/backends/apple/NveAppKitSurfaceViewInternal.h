#pragma once

#import "NveAppKitSurfaceView.h"

#include <cstdint>
#include <unordered_map>
#include <unordered_set>

namespace nve::apple {

struct MacDropTargetInfo {
  uint32_t events{0u};
  uint8_t accept{0u};
  uint8_t drop_effect{0u};
};

}  // namespace nve::apple

@interface NveAppKitSurfaceView () <NSTextFieldDelegate> {
 @package
  BOOL _updatingScrollFrame;
  std::unordered_map<uint32_t, nve::apple::MacDropTargetInfo> _dropTargets;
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
}
@end

@interface NveAppKitSurfaceView (DragDropInternal)
- (void)_clearCachedDragPayload;
- (void)_syncRegisteredDraggedTypes;
@end
