#import <AuthenticationServices/AuthenticationServices.h>
#import <Foundation/Foundation.h>
#import <TargetConditionals.h>

#if TARGET_OS_IPHONE
#import <UIKit/UIKit.h>
#else
#import <AppKit/AppKit.h>
#endif

#include <nv/web_auth/apple/core.h>
#include <nv/web_auth/validation.h>

#include <pthread.h>
#include <stdlib.h>
#include <string.h>

@interface NvWebAuthPresentationProvider
    : NSObject <ASWebAuthenticationPresentationContextProviding>
- (nullable ASPresentationAnchor)resolveAnchor;
@end

@implementation NvWebAuthPresentationProvider

- (nullable ASPresentationAnchor)resolveAnchor {
#if TARGET_OS_IPHONE
  UIApplication* app = [UIApplication sharedApplication];
  if (app == nil) return nil;
  UIWindow* fallback = nil;
  for (UIScene* scene in app.connectedScenes) {
    if (![scene isKindOfClass:[UIWindowScene class]]) continue;
    UIWindowScene* windowScene = (UIWindowScene*)scene;
    if (windowScene.activationState == UISceneActivationStateForegroundActive) {
      for (UIWindow* w in windowScene.windows) {
        if (w.isKeyWindow) return w;
        if (fallback == nil) fallback = w;
      }
    } else if (fallback == nil) {
      fallback = windowScene.windows.firstObject;
    }
  }
  return fallback;
#else
  NSApplication* app = NSApp;
  if (app == nil) return nil;
  if (app.keyWindow != nil) return app.keyWindow;
  if (app.mainWindow != nil) return app.mainWindow;
  return app.windows.firstObject;
#endif
}

- (ASPresentationAnchor)presentationAnchorForWebAuthenticationSession:
    (ASWebAuthenticationSession*)session {
  (void)session;
  ASPresentationAnchor anchor = [self resolveAnchor];
  if (anchor != nil) {
    return anchor;
  }
#if TARGET_OS_IPHONE
  return [[UIWindow alloc] init];
#else
  return [[NSWindow alloc] init];
#endif
}

@end

@interface NvWebAuthSessionState : NSObject
@property(nonatomic, assign) nv_web_auth_apple_done_cb onDone;
@property(nonatomic, assign) void* ctx;
@property(nonatomic, assign) BOOL settled;
@property(nonatomic, strong, nullable) ASWebAuthenticationSession* session;
@property(nonatomic, strong, nullable) NvWebAuthPresentationProvider* provider;
@end

@implementation NvWebAuthSessionState
@end

@interface NvWebAuthAppleState : NSObject {
 @public
  pthread_mutex_t mu;
  pthread_cond_t cv;
  BOOL destroyed;
  size_t inFlightCallbacks;
  pthread_t callbackThread;
  BOOL hasCallbackThread;
}
@property(nonatomic, strong, nullable) NvWebAuthSessionState* active;
@end

@implementation NvWebAuthAppleState

- (instancetype)init {
  self = [super init];
  if (self != nil) {
    pthread_mutex_init(&mu, NULL);
    pthread_cond_init(&cv, NULL);
    destroyed = NO;
    inFlightCallbacks = 0u;
    hasCallbackThread = NO;
  }
  return self;
}

- (void)dealloc {
  pthread_cond_destroy(&cv);
  pthread_mutex_destroy(&mu);
}

@end

struct NvWebAuthAppleHost {
  void* state_ref; /* retained NvWebAuthAppleState* */
};

static void nv_web_auth_apple_finish(
    NvWebAuthAppleState* hostState,
    NvWebAuthSessionState* sessState,
    int32_t status,
    uint8_t outcome,
    NSString* _Nullable callbackUrlStr) {
  nv_web_auth_apple_done_cb cb = NULL;
  void* cbCtx = NULL;

  pthread_mutex_lock(&hostState->mu);
  if (!sessState.settled && !hostState->destroyed) {
    sessState.settled = YES;
    cb = sessState.onDone;
    cbCtx = sessState.ctx;
    sessState.onDone = NULL;
    sessState.ctx = NULL;
    if (hostState.active == sessState) {
      hostState.active = nil;
    }
    if (cb != NULL) {
      hostState->inFlightCallbacks += 1u;
      hostState->callbackThread = pthread_self();
      hostState->hasCallbackThread = YES;
    }
  } else {
    sessState.settled = YES;
    sessState.onDone = NULL;
    sessState.ctx = NULL;
    if (hostState.active == sessState) {
      hostState.active = nil;
    }
  }
  pthread_mutex_unlock(&hostState->mu);

  if (cb != NULL) {
    const char* utf8 = callbackUrlStr != nil ? [callbackUrlStr UTF8String] : NULL;
    size_t utf8Len = utf8 != NULL ? strlen(utf8) : 0u;
    cb(cbCtx, status, outcome, (const uint8_t*)utf8, utf8Len);

    pthread_mutex_lock(&hostState->mu);
    hostState->inFlightCallbacks -= 1u;
    if (hostState->inFlightCallbacks == 0u) {
      hostState->hasCallbackThread = NO;
      pthread_cond_broadcast(&hostState->cv);
    }
    pthread_mutex_unlock(&hostState->mu);
  }
}

static void nv_web_auth_apple_run_on_main(dispatch_block_t block) {
  if ([NSThread isMainThread]) {
    block();
  } else {
    dispatch_async(dispatch_get_main_queue(), block);
  }
}

NvWebAuthAppleHost* nv_web_auth_apple_create(void) {
  NvWebAuthAppleHost* host = (NvWebAuthAppleHost*)calloc(1u, sizeof(NvWebAuthAppleHost));
  if (host == NULL) return NULL;
  @autoreleasepool {
    NvWebAuthAppleState* state = [[NvWebAuthAppleState alloc] init];
    if (state == nil) {
      free(host);
      return NULL;
    }
    host->state_ref = (__bridge_retained void*)state;
  }
  return host;
}

void nv_web_auth_apple_destroy(NvWebAuthAppleHost* host) {
  if (host == NULL) return;
  @autoreleasepool {
    NvWebAuthAppleState* state = (__bridge_transfer NvWebAuthAppleState*)host->state_ref;
    host->state_ref = NULL;
    if (state != nil) {
      ASWebAuthenticationSession* sessionToCancel = nil;
      pthread_mutex_lock(&state->mu);
      state->destroyed = YES;
      if (state.active != nil) {
        state.active.settled = YES;
        state.active.onDone = NULL;
        state.active.ctx = NULL;
        sessionToCancel = state.active.session;
        state.active = nil;
      }
      while (state->inFlightCallbacks > 0u &&
             !(state->hasCallbackThread && pthread_equal(state->callbackThread, pthread_self()))) {
        pthread_cond_wait(&state->cv, &state->mu);
      }
      pthread_mutex_unlock(&state->mu);

      if (sessionToCancel != nil) {
        nv_web_auth_apple_run_on_main(^{
          [sessionToCancel cancel];
        });
      }
    }
  }
  free(host);
}

uint8_t nv_web_auth_apple_can_authenticate(NvWebAuthAppleHost* host) {
  if (host == NULL || host->state_ref == NULL) return 0u;
  @autoreleasepool {
    return NSClassFromString(@"ASWebAuthenticationSession") != nil ? 1u : 0u;
  }
}

int32_t nv_web_auth_apple_authenticate(
    NvWebAuthAppleHost* host,
    const uint8_t* url,
    size_t url_len,
    const uint8_t* callback_scheme,
    size_t callback_scheme_len,
    uint8_t ephemeral_session,
    nv_web_auth_apple_done_cb on_done,
    void* ctx) {
  if (host == NULL || host->state_ref == NULL || on_done == NULL) {
    return NV_WEB_AUTH_APPLE_INVALID_ARG;
  }
  if (!nv_web_auth_validate_request(url, url_len, callback_scheme, callback_scheme_len)) {
    return NV_WEB_AUTH_APPLE_INVALID_ARG;
  }
  @autoreleasepool {
    if (NSClassFromString(@"ASWebAuthenticationSession") == nil) {
      return NV_WEB_AUTH_APPLE_UNSUPPORTED;
    }

    NSString* urlStr = [[NSString alloc] initWithBytes:url
                                                length:url_len
                                              encoding:NSUTF8StringEncoding];
    NSString* schemeStr = [[NSString alloc] initWithBytes:callback_scheme
                                                   length:callback_scheme_len
                                                 encoding:NSUTF8StringEncoding];
    if (urlStr == nil || schemeStr == nil) {
      return NV_WEB_AUTH_APPLE_INVALID_ARG;
    }
    NSURL* nsUrl = [NSURL URLWithString:urlStr];
    if (nsUrl == nil) {
      return NV_WEB_AUTH_APPLE_INVALID_ARG;
    }

    NvWebAuthAppleState* hostState = (__bridge NvWebAuthAppleState*)host->state_ref;
    NvWebAuthSessionState* sessState = [[NvWebAuthSessionState alloc] init];
    sessState.onDone = on_done;
    sessState.ctx = ctx;
    sessState.settled = NO;

    pthread_mutex_lock(&hostState->mu);
    if (hostState->destroyed) {
      pthread_mutex_unlock(&hostState->mu);
      return NV_WEB_AUTH_APPLE_CANCELLED;
    }
    if (hostState.active != nil) {
      /* Single active session rule: reject concurrent authenticate with INVALID_ARG. */
      pthread_mutex_unlock(&hostState->mu);
      return NV_WEB_AUTH_APPLE_INVALID_ARG;
    }
    hostState.active = sessState;
    pthread_mutex_unlock(&hostState->mu);

    BOOL isEphemeral = ephemeral_session != 0u;
    nv_web_auth_apple_run_on_main(^{
      pthread_mutex_lock(&hostState->mu);
      BOOL stillValid = (!hostState->destroyed && !sessState.settled && hostState.active == sessState);
      pthread_mutex_unlock(&hostState->mu);
      if (!stillValid) {
        return;
      }

      NvWebAuthPresentationProvider* provider = [[NvWebAuthPresentationProvider alloc] init];
      if ([provider resolveAnchor] == nil) {
        /* Headless process with no presentation window: fail cleanly without aborting. */
        nv_web_auth_apple_finish(
            hostState, sessState, NV_WEB_AUTH_APPLE_UNSUPPORTED, 0u, nil);
        return;
      }

      ASWebAuthenticationSession* session = [[ASWebAuthenticationSession alloc]
                initWithURL:nsUrl
          callbackURLScheme:schemeStr
          completionHandler:^(NSURL* _Nullable callbackURL, NSError* _Nullable error) {
            if (callbackURL != nil) {
              nv_web_auth_apple_finish(
                  hostState,
                  sessState,
                  NV_WEB_AUTH_APPLE_OK,
                  NV_WEB_AUTH_OUTCOME_COMPLETED,
                  callbackURL.absoluteString);
              return;
            }
            if (error != nil &&
                [error.domain isEqualToString:ASWebAuthenticationSessionErrorDomain] &&
                error.code == ASWebAuthenticationSessionErrorCodeCanceledLogin) {
              nv_web_auth_apple_finish(
                  hostState,
                  sessState,
                  NV_WEB_AUTH_APPLE_OK,
                  NV_WEB_AUTH_OUTCOME_CANCELLED,
                  nil);
              return;
            }
            int32_t errCode = NV_WEB_AUTH_APPLE_IO_ERROR;
            if (error != nil &&
                [error.domain isEqualToString:ASWebAuthenticationSessionErrorDomain] &&
                (error.code == ASWebAuthenticationSessionErrorCodePresentationContextNotProvided ||
                 error.code == ASWebAuthenticationSessionErrorCodePresentationContextInvalid)) {
              errCode = NV_WEB_AUTH_APPLE_PERMISSION_DENIED;
            }
            nv_web_auth_apple_finish(hostState, sessState, errCode, 0u, nil);
          }];

      session.presentationContextProvider = provider;
      session.prefersEphemeralWebBrowserSession = isEphemeral;

      pthread_mutex_lock(&hostState->mu);
      BOOL canStart = (!hostState->destroyed && !sessState.settled && hostState.active == sessState);
      if (canStart) {
        sessState.provider = provider;
        sessState.session = session;
      }
      pthread_mutex_unlock(&hostState->mu);

      if (!canStart) {
        return;
      }

      if (![session start]) {
        nv_web_auth_apple_finish(
            hostState, sessState, NV_WEB_AUTH_APPLE_PERMISSION_DENIED, 0u, nil);
      }
    });

    return NV_WEB_AUTH_APPLE_OK;
  }
}

int32_t nv_web_auth_apple_cancel(NvWebAuthAppleHost* host) {
  if (host == NULL || host->state_ref == NULL) {
    return NV_WEB_AUTH_APPLE_OK;
  }
  @autoreleasepool {
    NvWebAuthAppleState* hostState = (__bridge NvWebAuthAppleState*)host->state_ref;
    NvWebAuthSessionState* active = nil;
    ASWebAuthenticationSession* sessionToCancel = nil;

    pthread_mutex_lock(&hostState->mu);
    if (!hostState->destroyed && hostState.active != nil) {
      active = hostState.active;
      sessionToCancel = active.session;
    }
    pthread_mutex_unlock(&hostState->mu);

    if (sessionToCancel != nil) {
      nv_web_auth_apple_run_on_main(^{
        [sessionToCancel cancel];
      });
    }
    if (active != nil) {
      nv_web_auth_apple_finish(
          hostState, active, NV_WEB_AUTH_APPLE_OK, NV_WEB_AUTH_OUTCOME_CANCELLED, nil);
    }
    return NV_WEB_AUTH_APPLE_OK;
  }
}
