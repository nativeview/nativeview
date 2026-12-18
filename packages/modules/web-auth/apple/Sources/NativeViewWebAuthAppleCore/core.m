#import <Foundation/Foundation.h>
#import <TargetConditionals.h>

#if !TARGET_OS_TV
#import <AuthenticationServices/AuthenticationServices.h>
#endif

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#elif !TARGET_OS_WATCH && !TARGET_OS_TV
#import <UIKit/UIKit.h>
#endif

#include <nv/web_auth/apple/core.h>
#include <nv/web_auth/validation.h>

#include <pthread.h>
#include <stdlib.h>
#include <string.h>

#ifdef NV_WEB_AUTH_APPLE_RUST_BUILD
/* Keep Objective-C runtime class names distinct in Cargo-compiled builds (`[INV:os-module-single-source]`). */
#define NvWebAuthSessionState NvWebAuthRustSessionState
#define NvWebAuthAppleState NvWebAuthAppleRustState
#endif

#define NV_APPLE_MAX_CALLBACK_THREADS 16u

#if !TARGET_OS_WATCH && !TARGET_OS_TV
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
#endif

@interface NvWebAuthSessionState : NSObject
@property(nonatomic, assign) nv_web_auth_apple_done_cb onDone;
@property(nonatomic, assign) void* ctx;
@property(nonatomic, assign) BOOL settled;
@property(nonatomic, copy, nullable) NSString* expectedScheme;
#if !TARGET_OS_TV
@property(nonatomic, strong, nullable) ASWebAuthenticationSession* session;
#endif
#if !TARGET_OS_WATCH && !TARGET_OS_TV
@property(nonatomic, strong, nullable) NvWebAuthPresentationProvider* provider;
#endif
@end

@implementation NvWebAuthSessionState
@end

@interface NvWebAuthAppleState : NSObject {
 @public
  pthread_mutex_t mu;
  pthread_cond_t cv;
  BOOL destroyed;
  size_t inFlightCallbacks;
  pthread_t callbackThreads[NV_APPLE_MAX_CALLBACK_THREADS];
  size_t callbackThreadCount;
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
    callbackThreadCount = 0u;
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

static void nv_apple_register_cb_thread_locked(NvWebAuthAppleState* state, pthread_t tid) {
  state->inFlightCallbacks += 1u;
  if (state->callbackThreadCount < NV_APPLE_MAX_CALLBACK_THREADS) {
    state->callbackThreads[state->callbackThreadCount++] = tid;
  }
}

static void nv_apple_unregister_cb_thread_locked(NvWebAuthAppleState* state, pthread_t tid) {
  if (state->inFlightCallbacks > 0u) {
    state->inFlightCallbacks -= 1u;
  }
  for (size_t i = 0u; i < state->callbackThreadCount; ++i) {
    if (pthread_equal(state->callbackThreads[i], tid)) {
      state->callbackThreads[i] = state->callbackThreads[state->callbackThreadCount - 1u];
      state->callbackThreadCount -= 1u;
      break;
    }
  }
  pthread_cond_broadcast(&state->cv);
}

static size_t nv_apple_count_other_cbs_locked(NvWebAuthAppleState* state, pthread_t self) {
  size_t selfMatches = 0u;
  for (size_t i = 0u; i < state->callbackThreadCount; ++i) {
    if (pthread_equal(state->callbackThreads[i], self)) {
      selfMatches += 1u;
    }
  }
  return state->inFlightCallbacks > selfMatches ? (state->inFlightCallbacks - selfMatches) : 0u;
}

static void nv_web_auth_apple_finish(
    NvWebAuthAppleState* hostState,
    NvWebAuthSessionState* sessState,
    int32_t status,
    uint8_t outcome,
    NSString* _Nullable callbackUrlStr) {
  nv_web_auth_apple_done_cb cb = NULL;
  void* cbCtx = NULL;
  pthread_t self = pthread_self();

  pthread_mutex_lock(&hostState->mu);
  if (!sessState.settled) {
    sessState.settled = YES;
    cb = sessState.onDone;
    cbCtx = sessState.ctx;
    sessState.onDone = NULL;
    sessState.ctx = NULL;
#if !TARGET_OS_TV
    sessState.session = nil;
#endif
#if !TARGET_OS_WATCH && !TARGET_OS_TV
    sessState.provider = nil;
#endif
    if (hostState.active == sessState) {
      hostState.active = nil;
    }
    if (hostState->destroyed) {
      status = NV_WEB_AUTH_APPLE_CANCELLED;
      outcome = NV_WEB_AUTH_OUTCOME_CANCELLED;
      callbackUrlStr = nil;
    }
    if (cb != NULL) {
      nv_apple_register_cb_thread_locked(hostState, self);
    }
  } else {
#if !TARGET_OS_TV
    sessState.session = nil;
#endif
#if !TARGET_OS_WATCH && !TARGET_OS_TV
    sessState.provider = nil;
#endif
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
    nv_apple_unregister_cb_thread_locked(hostState, self);
    pthread_mutex_unlock(&hostState->mu);
  }
}

#if !TARGET_OS_TV
static void nv_web_auth_apple_run_on_main(dispatch_block_t block) {
  if ([NSThread isMainThread]) {
    block();
  } else {
    dispatch_async(dispatch_get_main_queue(), block);
  }
}
#endif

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
#if !TARGET_OS_TV
      ASWebAuthenticationSession* sessionToCancel = nil;
#endif
      nv_web_auth_apple_done_cb destroyCb = NULL;
      void* destroyCtx = NULL;
      pthread_t self = pthread_self();

      pthread_mutex_lock(&state->mu);
      state->destroyed = YES;
      NvWebAuthSessionState* active = state.active;
      if (active != nil) {
        if (!active.settled) {
          active.settled = YES;
          destroyCb = active.onDone;
          destroyCtx = active.ctx;
          active.onDone = NULL;
          active.ctx = NULL;
        }
#if !TARGET_OS_TV
        sessionToCancel = active.session;
        active.session = nil;
#endif
#if !TARGET_OS_WATCH && !TARGET_OS_TV
        active.provider = nil;
#endif
        state.active = nil;
      }
      while (nv_apple_count_other_cbs_locked(state, self) > 0u) {
        pthread_cond_wait(&state->cv, &state->mu);
      }
      pthread_mutex_unlock(&state->mu);

#if !TARGET_OS_TV
      if (sessionToCancel != nil) {
        nv_web_auth_apple_run_on_main(^{
          [sessionToCancel cancel];
        });
      }
#endif
      /* Exact-once `on_done` invariant: deliver STATUS_CANCELLED so caller frees boxed `ctx`. */
      if (destroyCb != NULL) {
        destroyCb(destroyCtx, NV_WEB_AUTH_APPLE_CANCELLED, NV_WEB_AUTH_OUTCOME_CANCELLED, NULL, 0u);
      }
    }
  }
  free(host);
}

uint8_t nv_web_auth_apple_can_authenticate(NvWebAuthAppleHost* host) {
  if (host == NULL || host->state_ref == NULL) return 0u;
#if TARGET_OS_TV
  return 0u;
#else
  @autoreleasepool {
    return NSClassFromString(@"ASWebAuthenticationSession") != nil ? 1u : 0u;
  }
#endif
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
#if TARGET_OS_TV
  (void)ephemeral_session;
  (void)ctx;
  return NV_WEB_AUTH_APPLE_UNSUPPORTED;
#else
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
    sessState.expectedScheme = schemeStr;

    pthread_mutex_lock(&hostState->mu);
    if (hostState->destroyed) {
      pthread_mutex_unlock(&hostState->mu);
      return NV_WEB_AUTH_APPLE_CANCELLED;
    }
    if (hostState.active != nil) {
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

#if !TARGET_OS_WATCH && !TARGET_OS_TV
      NvWebAuthPresentationProvider* provider = [[NvWebAuthPresentationProvider alloc] init];
      if ([provider resolveAnchor] == nil) {
        nv_web_auth_apple_finish(
            hostState, sessState, NV_WEB_AUTH_APPLE_UNSUPPORTED, 0u, nil);
        return;
      }
#endif

      __weak NvWebAuthAppleState* weakHost = hostState;
      __weak NvWebAuthSessionState* weakSess = sessState;
      ASWebAuthenticationSession* session = [[ASWebAuthenticationSession alloc]
                initWithURL:nsUrl
          callbackURLScheme:schemeStr
          completionHandler:^(NSURL* _Nullable callbackURL, NSError* _Nullable error) {
            NvWebAuthAppleState* strongHost = weakHost;
            NvWebAuthSessionState* strongSess = weakSess;
            if (strongHost == nil || strongSess == nil) {
              return;
            }
            if (callbackURL != nil) {
              NSString* absUrl = callbackURL.absoluteString;
              const char* cbUtf8 = absUrl != nil ? [absUrl UTF8String] : NULL;
              const char* expUtf8 =
                  strongSess.expectedScheme != nil ? [strongSess.expectedScheme UTF8String] : NULL;
              if (cbUtf8 == NULL || expUtf8 == NULL ||
                  !nv_web_auth_validate_callback_url(
                      (const uint8_t*)cbUtf8, strlen(cbUtf8),
                      (const uint8_t*)expUtf8, strlen(expUtf8))) {
                nv_web_auth_apple_finish(
                    strongHost, strongSess, NV_WEB_AUTH_APPLE_IO_ERROR, 0u, nil);
                return;
              }
              nv_web_auth_apple_finish(
                  strongHost,
                  strongSess,
                  NV_WEB_AUTH_APPLE_OK,
                  NV_WEB_AUTH_OUTCOME_COMPLETED,
                  absUrl);
              return;
            }
            if (error != nil &&
                [error.domain isEqualToString:ASWebAuthenticationSessionErrorDomain] &&
                error.code == ASWebAuthenticationSessionErrorCodeCanceledLogin) {
              nv_web_auth_apple_finish(
                  strongHost,
                  strongSess,
                  NV_WEB_AUTH_APPLE_OK,
                  NV_WEB_AUTH_OUTCOME_CANCELLED,
                  nil);
              return;
            }
            int32_t errCode = NV_WEB_AUTH_APPLE_IO_ERROR;
#if !TARGET_OS_WATCH && !TARGET_OS_TV
            if (error != nil &&
                [error.domain isEqualToString:ASWebAuthenticationSessionErrorDomain] &&
                (error.code == ASWebAuthenticationSessionErrorCodePresentationContextNotProvided ||
                 error.code == ASWebAuthenticationSessionErrorCodePresentationContextInvalid)) {
              errCode = NV_WEB_AUTH_APPLE_PERMISSION_DENIED;
            }
#endif
            nv_web_auth_apple_finish(strongHost, strongSess, errCode, 0u, nil);
          }];

#if !TARGET_OS_WATCH && !TARGET_OS_TV
      session.presentationContextProvider = provider;
#endif
      session.prefersEphemeralWebBrowserSession = isEphemeral;

      pthread_mutex_lock(&hostState->mu);
      BOOL canStart = (!hostState->destroyed && !sessState.settled && hostState.active == sessState);
      if (canStart) {
#if !TARGET_OS_WATCH && !TARGET_OS_TV
        sessState.provider = provider;
#endif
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
#endif
}

int32_t nv_web_auth_apple_cancel(NvWebAuthAppleHost* host) {
  if (host == NULL || host->state_ref == NULL) {
    return NV_WEB_AUTH_APPLE_OK;
  }
  @autoreleasepool {
    NvWebAuthAppleState* hostState = (__bridge NvWebAuthAppleState*)host->state_ref;
    NvWebAuthSessionState* active = nil;
#if !TARGET_OS_TV
    ASWebAuthenticationSession* sessionToCancel = nil;
#endif

    pthread_mutex_lock(&hostState->mu);
    if (!hostState->destroyed && hostState.active != nil) {
      active = hostState.active;
#if !TARGET_OS_TV
      sessionToCancel = active.session;
#endif
    }
    pthread_mutex_unlock(&hostState->mu);

#if !TARGET_OS_TV
    if (sessionToCancel != nil) {
      nv_web_auth_apple_run_on_main(^{
        [sessionToCancel cancel];
      });
    }
#endif
    if (active != nil) {
      nv_web_auth_apple_finish(
          hostState, active, NV_WEB_AUTH_APPLE_OK, NV_WEB_AUTH_OUTCOME_CANCELLED, nil);
    }
    return NV_WEB_AUTH_APPLE_OK;
  }
}
