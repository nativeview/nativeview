/* Compiles the canonical NativeViewWebAuthAppleCore in CocoaPods builds without duplicating
 * ASWebAuthenticationSession logic. Define NV_WEB_AUTH_EXTERNAL_APPLE_CORE if already linked. */
#ifndef NV_WEB_AUTH_EXTERNAL_APPLE_CORE
#import "../../../apple/Sources/NativeViewWebAuthAppleCore/core.m"
#endif
