// Shared helpers for the notifications Darwin plugin runtime tests.
#pragma once

#import <FlutterMacOS/FlutterMacOS.h>
#import <Foundation/Foundation.h>

#import "../Classes/Events.h"
#import "../Classes/Plugin.h"

extern int gFailures;

void expectCond(BOOL cond, NSString *msg, const char *file, int line);
#define EXPECT(cond, msg) expectCond((cond), (msg), __FILE__, __LINE__)

/** Runs the main run loop until `done()` or a 2 s deadline. */
void spinMainUntil(BOOL (^done)(void));
/** Invokes `method` and waits for its single reply. */
id invokeSync(NvNotificationsFlutterPlugin *plugin, NSString *method, id args);
/** Expects a `FlutterError` with code `NV_<status>`. */
void expectStatus(id reply, int32_t status, NSString *what);
FlutterStandardTypedData *typed(NSData *data);

/** Wire `NotificationRequest` with `actionCount` buttons, a url, metadata, and (when `badTrigger`)
 * an out-of-range calendar trigger. */
FlutterStandardTypedData *encodeRequest(NSString *nid, NSString *title, NSUInteger actionCount, BOOL badTrigger);
FlutterStandardTypedData *encodePushConfig(NSString *vapid, NSString *serviceWorker, BOOL provisional);
/** Wire `NotificationChannelSpec` (`group` nil when absent). */
FlutterStandardTypedData *encodeChannel(NSString *cid, NSString *name, NSString *group);

/** Core-ingress, poll, and EventChannel stream tests over `box`. */
void runEventTests(NvNotificationsEventBox *box, NvNotificationsFlutterPlugin *plugin);
