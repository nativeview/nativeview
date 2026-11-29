// macOS `NSWorkspace` URL-scheme handler probe used by `nve::linking_qt::QtLinkingHost`.
#import <AppKit/AppKit.h>

#include <string_view>

namespace nve::linking_qt::detail {

bool macos_can_open_url(std::string_view url) noexcept {
  @try {
    @autoreleasepool {
      if (url.empty()) return false;
      NSString* str = [[NSString alloc] initWithBytes:url.data()
                                               length:url.size()
                                             encoding:NSUTF8StringEncoding];
      if (str == nil) return false;
      NSURL* ns_url = [NSURL URLWithString:str];
      if (ns_url == nil) return false;
      NSURL* app_url = [[NSWorkspace sharedWorkspace] URLForApplicationToOpenURL:ns_url];
      return app_url != nil;
    }
  } @catch (NSException*) {
    return false;
  }
}

}  // namespace nve::linking_qt::detail
