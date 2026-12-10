/* Raw-ABI WinRT / COM declarations for the notifications toast engine (Windows only).
 *
 * Hand-declared vtables (IIDs and slot order from the Windows SDK IDL) instead of
 * `<windows.ui.notifications.h>`: the SDK and MinGW-w64 headers disagree on generic-interface
 * spellings, and this keeps one source compiling under MSVC `/W4 /WX` and MinGW GCC `-Werror`
 * without C++/WinRT or WinAppSDK. Every vtable starts with the six `IInspectable` slots (or the
 * three `IUnknown` slots for delegates and classic COM interfaces). */
#ifndef NV_NOTIFICATIONS_WIN_WINRT_ABI_H
#define NV_NOTIFICATIONS_WIN_WINRT_ABI_H

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <objbase.h>

#include <stdint.h>

typedef struct NvHstring_* NvHstring;

#define NV_UNKNOWN_SLOTS(T)                                                  \
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(T * self, REFIID iid, void** out); \
  ULONG(STDMETHODCALLTYPE* AddRef)(T * self);                                \
  ULONG(STDMETHODCALLTYPE* Release)(T * self);

#define NV_INSPECTABLE_SLOTS(T)                                                   \
  NV_UNKNOWN_SLOTS(T)                                                             \
  HRESULT(STDMETHODCALLTYPE* GetIids)(T * self, ULONG * count, IID * *iids);      \
  HRESULT(STDMETHODCALLTYPE* GetRuntimeClassName)(T * self, NvHstring * name);    \
  HRESULT(STDMETHODCALLTYPE* GetTrustLevel)(T * self, int* level);

/* Declares `T` (a `{ vtbl* v; }` object) and `TVtbl` holding the base slots plus `__VA_ARGS__`. */
#define NV_WINRT_INTERFACE(T, ...) \
  typedef struct T T;              \
  typedef struct T##Vtbl {         \
    NV_INSPECTABLE_SLOTS(T)        \
    __VA_ARGS__                    \
  } T##Vtbl;                       \
  struct T {                       \
    const T##Vtbl* v;              \
  };

#define NV_COM_INTERFACE(T, ...) \
  typedef struct T T;            \
  typedef struct T##Vtbl {       \
    NV_UNKNOWN_SLOTS(T)          \
    __VA_ARGS__                  \
  } T##Vtbl;                     \
  struct T {                     \
    const T##Vtbl* v;            \
  };

#define NV_M(name, T, ...) HRESULT(STDMETHODCALLTYPE* name)(T * self, __VA_ARGS__);
#define NV_M0(name, T) HRESULT(STDMETHODCALLTYPE* name)(T * self);
#define NV_SLOT(name) void* name;

/* `obj->v->m(obj, ...)` for any declared interface pointer. */
#define NV_CALL(obj, m, ...) ((obj)->v->m((obj), __VA_ARGS__))
#define NV_CALL0(obj, m) ((obj)->v->m((obj)))
/* Releases any COM/WinRT interface pointer (all share the `IUnknown` prefix) and nulls it. */
NV_COM_INTERFACE(NvUnknown, )
static inline void* nv_release_ptr(void* obj) {
  if (obj != NULL) (void)NV_CALL0((NvUnknown*)obj, Release);
  return NULL;
}
#define NV_RELEASE(obj) ((obj) = nv_release_ptr(obj))

typedef struct NvInspectable NvInspectable;
typedef struct NvInspectableVtbl {
  NV_INSPECTABLE_SLOTS(NvInspectable)
} NvInspectableVtbl;
struct NvInspectable {
  const NvInspectableVtbl* v;
};

/* Windows.Data.Xml.Dom */
NV_WINRT_INTERFACE(NvXmlDocument, NV_SLOT(get_Doctype))
NV_WINRT_INTERFACE(NvXmlDocumentIO,
                   NV_M(LoadXml, NvXmlDocumentIO, NvHstring xml)
                   NV_SLOT(LoadXmlWithSettings) NV_SLOT(SaveToFileAsync))
NV_WINRT_INTERFACE(NvXmlNodeSerializer,
                   NV_M(GetXml, NvXmlNodeSerializer, NvHstring* out)
                   NV_SLOT(get_InnerText) NV_SLOT(put_InnerText))

/* Windows.Foundation.Collections.IVectorView<T> (T is an interface pointer). */
NV_WINRT_INTERFACE(NvVectorView,
                   NV_M(GetAt, NvVectorView, UINT32 index, void** out)
                   NV_M(get_Size, NvVectorView, UINT32* out)
                   NV_SLOT(IndexOf) NV_SLOT(GetMany))

/* Windows.Foundation async plumbing. */
NV_WINRT_INTERFACE(NvAsyncOperation,
                   NV_SLOT(put_Completed) NV_SLOT(get_Completed)
                   NV_M(GetResults, NvAsyncOperation, void** out))
NV_WINRT_INTERFACE(NvAsyncInfo,
                   NV_SLOT(get_Id)
                   NV_M(get_Status, NvAsyncInfo, int* out)
                   NV_M(get_ErrorCode, NvAsyncInfo, HRESULT* out)
                   NV_M0(Cancel, NvAsyncInfo) NV_M0(Close, NvAsyncInfo))

/* Windows.UI.Notifications */
typedef struct NvToastNotification NvToastNotification;
typedef struct NvScheduledToast NvScheduledToast;
typedef struct NvDismissHandler NvDismissHandler;

NV_WINRT_INTERFACE(NvToastNotifier,
                   NV_M(Show, NvToastNotifier, NvToastNotification* toast)
                   NV_M(Hide, NvToastNotifier, NvToastNotification* toast)
                   NV_M(get_Setting, NvToastNotifier, int* out)
                   NV_M(AddToSchedule, NvToastNotifier, NvScheduledToast* toast)
                   NV_M(RemoveFromSchedule, NvToastNotifier, NvScheduledToast* toast)
                   NV_M(GetScheduledToastNotifications, NvToastNotifier, NvVectorView** out))
NV_WINRT_INTERFACE(NvToastManagerStatics,
                   NV_M(CreateToastNotifier, NvToastManagerStatics, NvToastNotifier** out)
                   NV_M(CreateToastNotifierWithId, NvToastManagerStatics, NvHstring aumid,
                        NvToastNotifier** out)
                   NV_SLOT(GetTemplateContent))
NV_WINRT_INTERFACE(NvToastHistory,
                   NV_SLOT(RemoveGroup) NV_SLOT(RemoveGroupWithId)
                   NV_M(RemoveGroupedTagWithId, NvToastHistory, NvHstring tag, NvHstring group,
                        NvHstring aumid)
                   NV_M(RemoveGroupedTag, NvToastHistory, NvHstring tag, NvHstring group)
                   NV_SLOT(Remove)
                   NV_M0(Clear, NvToastHistory)
                   NV_M(ClearWithId, NvToastHistory, NvHstring aumid))
NV_WINRT_INTERFACE(NvToastManagerStatics2,
                   NV_M(get_History, NvToastManagerStatics2, NvToastHistory** out))
NV_WINRT_INTERFACE(NvToastHistory2,
                   NV_M(GetHistory, NvToastHistory2, NvVectorView** out)
                   NV_M(GetHistoryWithId, NvToastHistory2, NvHstring aumid, NvVectorView** out))
NV_WINRT_INTERFACE(NvToastFactory,
                   NV_M(CreateToastNotification, NvToastFactory, NvXmlDocument* content,
                        NvToastNotification** out))
typedef struct NvToastNotificationVtbl {
  NV_INSPECTABLE_SLOTS(NvToastNotification)
  NV_M(get_Content, NvToastNotification, NvXmlDocument** out)
  NV_SLOT(put_ExpirationTime) NV_SLOT(get_ExpirationTime)
  NV_M(add_Dismissed, NvToastNotification, NvDismissHandler* handler, int64_t* token)
  NV_M(remove_Dismissed, NvToastNotification, int64_t token)
  NV_SLOT(add_Activated) NV_SLOT(remove_Activated) NV_SLOT(add_Failed) NV_SLOT(remove_Failed)
} NvToastNotificationVtbl;
struct NvToastNotification {
  const NvToastNotificationVtbl* v;
};
/* `IToastNotification2` and `IScheduledToastNotification2` share one slot layout. */
NV_WINRT_INTERFACE(NvToastTagged,
                   NV_M(put_Tag, NvToastTagged, NvHstring value)
                   NV_M(get_Tag, NvToastTagged, NvHstring* out)
                   NV_M(put_Group, NvToastTagged, NvHstring value)
                   NV_M(get_Group, NvToastTagged, NvHstring* out)
                   NV_SLOT(put_SuppressPopup) NV_SLOT(get_SuppressPopup))
NV_WINRT_INTERFACE(NvScheduledToastFactory,
                   NV_M(CreateScheduledToastNotification, NvScheduledToastFactory,
                        NvXmlDocument* content, int64_t delivery_time, NvScheduledToast** out)
                   NV_SLOT(CreateScheduledToastNotificationRecurring))
typedef struct NvScheduledToastVtbl {
  NV_INSPECTABLE_SLOTS(NvScheduledToast)
  NV_M(get_Content, NvScheduledToast, NvXmlDocument** out)
  NV_M(get_DeliveryTime, NvScheduledToast, int64_t* out)
  NV_SLOT(get_SnoozeInterval) NV_SLOT(get_MaximumSnoozeCount) NV_SLOT(put_Id) NV_SLOT(get_Id)
} NvScheduledToastVtbl;
struct NvScheduledToast {
  const NvScheduledToastVtbl* v;
};
NV_WINRT_INTERFACE(NvToastDismissedArgs, NV_M(get_Reason, NvToastDismissedArgs, int* out))

typedef struct NvBadgeUpdater NvBadgeUpdater;
NV_WINRT_INTERFACE(NvBadgeManagerStatics,
                   NV_M(CreateBadgeUpdaterForApplication, NvBadgeManagerStatics,
                        NvBadgeUpdater** out)
                   NV_SLOT(CreateBadgeUpdaterForApplicationWithId)
                   NV_SLOT(CreateBadgeUpdaterForSecondaryTile) NV_SLOT(GetTemplateContent))
typedef struct NvBadgeUpdaterVtbl {
  NV_INSPECTABLE_SLOTS(NvBadgeUpdater)
  NV_M(Update, NvBadgeUpdater, NvInspectable* badge)
  NV_M0(Clear, NvBadgeUpdater)
  NV_SLOT(StartPeriodicUpdate) NV_SLOT(StartPeriodicUpdateAtTime) NV_SLOT(StopPeriodicUpdate)
} NvBadgeUpdaterVtbl;
struct NvBadgeUpdater {
  const NvBadgeUpdaterVtbl* v;
};
NV_WINRT_INTERFACE(NvBadgeFactory,
                   NV_M(CreateBadgeNotification, NvBadgeFactory, NvXmlDocument* content,
                        NvInspectable** out))

/* Windows.Networking.PushNotifications */
NV_WINRT_INTERFACE(NvPushChannelManagerStatics,
                   NV_M(CreatePushNotificationChannelForApplicationAsync,
                        NvPushChannelManagerStatics, NvAsyncOperation** out)
                   NV_SLOT(CreatePushNotificationChannelForApplicationAsyncWithId)
                   NV_SLOT(CreatePushNotificationChannelForSecondaryTileAsync))
typedef struct NvPushReceivedHandler NvPushReceivedHandler;
/* `IPushNotificationChannel` {2B28102E-EF0B-4F39-9B8A-A3C194DE7081}. */
NV_WINRT_INTERFACE(NvPushChannel,
                   NV_M(get_Uri, NvPushChannel, NvHstring* out)
                   NV_SLOT(get_ExpirationTime)
                   NV_M0(Close, NvPushChannel)
                   NV_M(add_PushNotificationReceived, NvPushChannel,
                        NvPushReceivedHandler* handler, int64_t* token)
                   NV_M(remove_PushNotificationReceived, NvPushChannel, int64_t token))
/* `IRawNotification` {1A227281-3B79-42AC-9963-22AB00D4F0B7}. */
NV_WINRT_INTERFACE(NvRawNotification, NV_M(get_Content, NvRawNotification, NvHstring* out))
/* `IPushNotificationReceivedEventArgs` {D1065E0C-36CD-484C-B935-0A99B753CF00}; WinRT `boolean`
 * is one byte. */
NV_WINRT_INTERFACE(NvPushReceivedArgs,
                   NV_M(put_Cancel, NvPushReceivedArgs, unsigned char value)
                   NV_M(get_Cancel, NvPushReceivedArgs, unsigned char* out)
                   NV_M(get_NotificationType, NvPushReceivedArgs, int* out)
                   NV_SLOT(get_ToastNotification) NV_SLOT(get_TileNotification)
                   NV_SLOT(get_BadgeNotification)
                   NV_M(get_RawNotification, NvPushReceivedArgs, NvRawNotification** out))
/* `PushNotificationType` values. */
#define NV_PUSH_NOTIFICATION_TYPE_RAW 3

/* Delegates and classic COM interfaces we implement (`IUnknown`-based). */
typedef struct NvDismissHandlerVtbl {
  NV_UNKNOWN_SLOTS(NvDismissHandler)
  NV_M(Invoke, NvDismissHandler, NvToastNotification* sender, NvToastDismissedArgs* args)
} NvDismissHandlerVtbl;
struct NvDismissHandler {
  const NvDismissHandlerVtbl* v;
};

/* `TypedEventHandler<PushNotificationChannel, PushNotificationReceivedEventArgs>`. */
typedef struct NvPushReceivedHandlerVtbl {
  NV_UNKNOWN_SLOTS(NvPushReceivedHandler)
  NV_M(Invoke, NvPushReceivedHandler, NvPushChannel* sender, NvPushReceivedArgs* args)
} NvPushReceivedHandlerVtbl;
struct NvPushReceivedHandler {
  const NvPushReceivedHandlerVtbl* v;
};

typedef struct NvUserInputData {
  LPCWSTR key;
  LPCWSTR value;
} NvUserInputData;

typedef struct NvActivationCallback NvActivationCallback;
typedef struct NvActivationCallbackVtbl {
  NV_UNKNOWN_SLOTS(NvActivationCallback)
  NV_M(Activate, NvActivationCallback, LPCWSTR aumid, LPCWSTR args, const NvUserInputData* data,
       ULONG count)
} NvActivationCallbackVtbl;
struct NvActivationCallback {
  const NvActivationCallbackVtbl* v;
};

typedef struct NvClassFactory NvClassFactory;
typedef struct NvClassFactoryVtbl {
  NV_UNKNOWN_SLOTS(NvClassFactory)
  NV_M(CreateInstance, NvClassFactory, IUnknown* outer, REFIID iid, void** out)
  NV_M(LockServer, NvClassFactory, BOOL lock)
} NvClassFactoryVtbl;
struct NvClassFactory {
  const NvClassFactoryVtbl* v;
};

#define NV_DEFINE_IID(name, l, w1, w2, b0, b1, b2, b3, b4, b5, b6, b7) \
  static const IID name = {l, w1, w2, {b0, b1, b2, b3, b4, b5, b6, b7}}

NV_DEFINE_IID(kIidUnknown, 0x00000000, 0x0000, 0x0000, 0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
              0x46);
NV_DEFINE_IID(kIidAgileObject, 0x94ea2b94, 0xe9cc, 0x49e0, 0xc0, 0xff, 0xee, 0x64, 0xca, 0x8f,
              0x5b, 0x90);
NV_DEFINE_IID(kIidClassFactory, 0x00000001, 0x0000, 0x0000, 0xc0, 0x00, 0x00, 0x00, 0x00, 0x00,
              0x00, 0x46);
NV_DEFINE_IID(kIidAsyncInfo, 0x00000036, 0x0000, 0x0000, 0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
              0x46);
NV_DEFINE_IID(kIidActivationCallback, 0x53e31837, 0x6600, 0x4a81, 0x93, 0x95, 0x75, 0xcf, 0xfe,
              0x74, 0x6f, 0x94);
NV_DEFINE_IID(kIidXmlDocument, 0xf7f3a506, 0x1e87, 0x42d6, 0xbc, 0xfb, 0xb8, 0xc8, 0x09, 0xfa,
              0x54, 0x94);
NV_DEFINE_IID(kIidXmlDocumentIO, 0x6cd0e74e, 0xee65, 0x4489, 0x9e, 0xbf, 0xca, 0x43, 0xe8, 0x7b,
              0xa6, 0x37);
NV_DEFINE_IID(kIidXmlNodeSerializer, 0x5cc5b382, 0xe6dd, 0x4991, 0xab, 0xef, 0x06, 0xd8, 0xd2,
              0xe7, 0xbd, 0x0c);
NV_DEFINE_IID(kIidToastManagerStatics, 0x50ac103f, 0xd235, 0x4598, 0xbb, 0xef, 0x98, 0xfe, 0x4d,
              0x1a, 0x3a, 0xd4);
NV_DEFINE_IID(kIidToastManagerStatics2, 0x7ab93c52, 0x0e48, 0x4750, 0xba, 0x9d, 0x1a, 0x41, 0x13,
              0x98, 0x18, 0x47);
NV_DEFINE_IID(kIidToastHistory2, 0x3bc3d253, 0x2f31, 0x4092, 0x91, 0x29, 0x8a, 0xd5, 0xab, 0xf0,
              0x67, 0xda);
NV_DEFINE_IID(kIidToastFactory, 0x04124b20, 0x82c6, 0x4229, 0xb1, 0x09, 0xfd, 0x9e, 0xd4, 0x66,
              0x2b, 0x53);
NV_DEFINE_IID(kIidToastNotification2, 0x9dfb9fd1, 0x143a, 0x490e, 0x90, 0xbf, 0xb9, 0xfb, 0xa7,
              0x13, 0x2d, 0xe7);
NV_DEFINE_IID(kIidScheduledToastFactory, 0xe7bed191, 0x0bb9, 0x4189, 0x83, 0x94, 0x31, 0x76, 0x1b,
              0x47, 0x6f, 0xd7);
NV_DEFINE_IID(kIidScheduledToast2, 0xa66ea09c, 0x31b4, 0x43b0, 0xb5, 0xdd, 0x7a, 0x40, 0xe8, 0x53,
              0x63, 0xb1);
NV_DEFINE_IID(kIidDismissHandler, 0x61c2402f, 0x0ed0, 0x5a18, 0xab, 0x69, 0x59, 0xf4, 0xaa, 0x99,
              0xa3, 0x68);
NV_DEFINE_IID(kIidBadgeManagerStatics, 0x33400faa, 0x6dd5, 0x4105, 0xae, 0xbc, 0x9b, 0x50, 0xfc,
              0xa4, 0x92, 0xda);
NV_DEFINE_IID(kIidBadgeFactory, 0xedf255ce, 0x0618, 0x4d59, 0x94, 0x8a, 0x5a, 0x61, 0x04, 0x0c,
              0x52, 0xf9);
/* Parameterized-interface IID (WinRT pinterface SHA-1 / UUIDv5 over
 * `pinterface({9de1c534-...};rc(...PushNotificationChannel;{2b28102e-...});
 * rc(...PushNotificationReceivedEventArgs;{d1065e0c-...}))`), equal to the Windows SDK's
 * `ITypedEventHandler<PushNotificationChannel*, PushNotificationReceivedEventArgs*>`. */
NV_DEFINE_IID(kIidPushReceivedHandler, 0x55fa217d, 0x1fc3, 0x5863, 0xb9, 0x80, 0x70, 0x94, 0xd4,
              0x37, 0x96, 0x94);
NV_DEFINE_IID(kIidPushChannelManagerStatics, 0x8baf9b65, 0x77a1, 0x4588, 0xbd, 0x19, 0x86, 0x15,
              0x29, 0xa9, 0xdc, 0xf0);

/* Dynamically resolved `combase.dll` entry points (Windows 8+); NULL members mean "unavailable". */
typedef struct NvWinRtApi {
  HRESULT(WINAPI* RoInitialize)(int init_type);
  void(WINAPI* RoUninitialize)(void);
  HRESULT(WINAPI* RoGetActivationFactory)(NvHstring class_id, REFIID iid, void** out);
  HRESULT(WINAPI* RoActivateInstance)(NvHstring class_id, NvInspectable** out);
  HRESULT(WINAPI* WindowsCreateString)(LPCWSTR src, UINT32 len, NvHstring* out);
  HRESULT(WINAPI* WindowsDeleteString)(NvHstring str);
  PCWSTR(WINAPI* WindowsGetStringRawBuffer)(NvHstring str, UINT32* len);
} NvWinRtApi;

#endif /* NV_NOTIFICATIONS_WIN_WINRT_ABI_H */
