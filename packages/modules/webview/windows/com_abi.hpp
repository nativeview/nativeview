// Self-contained Win32 WebView2 COM ABI vtables & IIDs (zero WebView2 SDK header dependency;
// compiles cleanly under MinGW-w64 GCC 16 `-Wall -Wextra -Werror` and MSVC `/W4 /WX`).
#pragma once

#if defined(_WIN32)

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <objbase.h>
#include <windows.h>

#include <cstddef>
#include <cstdint>

namespace nv::webview_windows::abi {

struct EventRegistrationToken {
  int64_t value = 0;
};

// Official Microsoft Edge WebView2 COM IIDs.
inline constexpr GUID kIidEnvironment = {
    0xb96d755eu, 0x0319u, 0x4e92u, {0xa2u, 0x96u, 0x23u, 0x43u, 0x6fu, 0x46u, 0xa1u, 0xfcu}};
inline constexpr GUID kIidEnvironment10 = {
    0xee0eb9dfu, 0x6f12u, 0x46ceu, {0xb5u, 0x3fu, 0x3fu, 0x47u, 0xb9u, 0xc9u, 0x28u, 0xe0u}};
inline constexpr GUID kIidControllerOptions = {
    0x12aae616u, 0x8ccbu, 0x44ecu, {0xbcu, 0xb3u, 0xebu, 0x18u, 0x31u, 0x88u, 0x16u, 0x35u}};
inline constexpr GUID kIidController = {
    0x4d00c0d1u, 0x9434u, 0x4eb6u, {0x80u, 0x78u, 0x86u, 0x97u, 0xa5u, 0x60u, 0x33u, 0x4fu}};
inline constexpr GUID kIidCoreWebView2 = {
    0x76eceacbu, 0x0462u, 0x4d94u, {0xacu, 0x83u, 0x42u, 0x3au, 0x67u, 0x93u, 0x77u, 0x5eu}};
inline constexpr GUID kIidCoreWebView2_13 = {
    0xf75f09a8u, 0x667eu, 0x4983u, {0x88u, 0xd6u, 0xc8u, 0x77u, 0x3fu, 0x31u, 0x5eu, 0x84u}};
inline constexpr GUID kIidProfile = {
    0x79110ad3u, 0xcd5du, 0x4373u, {0x8bu, 0xc3u, 0xc6u, 0x06u, 0x58u, 0xf1u, 0x7au, 0x5fu}};
inline constexpr GUID kIidProfile8 = {
    0xfbf70c2fu, 0xeb1fu, 0x4383u, {0x85u, 0xa0u, 0x16u, 0x3eu, 0x92u, 0x04u, 0x40u, 0x11u}};
inline constexpr GUID kIidSettings = {
    0xe562e4f0u, 0xd7fau, 0x43acu, {0x8du, 0x71u, 0xc0u, 0x51u, 0x50u, 0x49u, 0x9fu, 0x00u}};
inline constexpr GUID kIidSettings2 = {
    0xee9a0f68u, 0xf46cu, 0x4e32u, {0xacu, 0x23u, 0xefu, 0x8cu, 0xacu, 0x22u, 0x4du, 0x2au}};
inline constexpr GUID kIidCreateEnvHandler = {
    0x4e8a3389u, 0xc9d8u, 0x4bd2u, {0xb6u, 0xb5u, 0x12u, 0x4fu, 0xeeu, 0x6cu, 0xc1u, 0x4du}};
inline constexpr GUID kIidCreateCtrlHandler = {
    0x6c4819f3u, 0xc9b7u, 0x4260u, {0x81u, 0x27u, 0xc9u, 0xf5u, 0xbdu, 0xe7u, 0xf6u, 0x8cu}};
inline constexpr GUID kIidNavStartingHandler = {
    0x9adbe429u, 0xf36du, 0x432bu, {0x9du, 0xdcu, 0xf8u, 0x88u, 0x1fu, 0xbdu, 0x76u, 0xe3u}};
inline constexpr GUID kIidNavCompletedHandler = {
    0xd33a35bfu, 0x1c49u, 0x4f98u, {0x93u, 0xabu, 0x00u, 0x6eu, 0x05u, 0x33u, 0xfeu, 0x1cu}};
inline constexpr GUID kIidWebMessageHandler = {
    0x57213f19u, 0x00e6u, 0x49fau, {0x8eu, 0x07u, 0x89u, 0x8eu, 0xa0u, 0x1eu, 0xcbu, 0xd2u}};
inline constexpr GUID kIidExecuteScriptHandler = {
    0x49511172u, 0xcc67u, 0x4bcau, {0x99u, 0x23u, 0x13u, 0x71u, 0x12u, 0xf4u, 0xc4u, 0xccu}};
inline constexpr GUID kIidPermissionRequestedHandler = {
    0x15e1c6a3u, 0xc72au, 0x4df3u, {0x91u, 0xd7u, 0xd0u, 0x97u, 0xfbu, 0xecu, 0x6bu, 0xfdu}};
inline constexpr GUID kIidNewWindowRequestedHandler = {
    0xd4c185feu, 0xc81cu, 0x4989u, {0x97u, 0xafu, 0x2du, 0x3fu, 0xa7u, 0xabu, 0x56u, 0x51u}};
inline constexpr GUID kIidWebResourceRequestedHandler = {
    0xab00b74cu, 0x15f1u, 0x4646u, {0x80u, 0xe8u, 0xe7u, 0x63u, 0x41u, 0xd2u, 0x5du, 0x71u}};

inline constexpr int kPermissionStateDeny = 2;
inline constexpr int kWebResourceContextAll = 0;

struct ICoreWebView2;
struct ICoreWebView2_13;
struct ICoreWebView2Profile;
struct ICoreWebView2Profile8;
struct ICoreWebView2Controller;
struct ICoreWebView2ControllerOptions;
struct ICoreWebView2Environment;
struct ICoreWebView2Environment10;
struct ICoreWebView2Settings;
struct ICoreWebView2Settings2;
struct ICoreWebView2NavStartingArgs;
struct ICoreWebView2NavCompletedArgs;
struct ICoreWebView2WebMessageArgs;
struct ICoreWebView2PermissionRequestedArgs;
struct ICoreWebView2NewWindowRequestedArgs;
struct ICoreWebView2WebResourceRequest;
struct ICoreWebView2WebResourceRequestedArgs;

struct ICoreWebView2SettingsVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(ICoreWebView2Settings*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(ICoreWebView2Settings*);
  ULONG(STDMETHODCALLTYPE* Release)(ICoreWebView2Settings*);
  HRESULT(STDMETHODCALLTYPE* get_IsScriptEnabled)(ICoreWebView2Settings*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* put_IsScriptEnabled)(ICoreWebView2Settings*, BOOL);
  HRESULT(STDMETHODCALLTYPE* get_IsWebMessageEnabled)(ICoreWebView2Settings*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* put_IsWebMessageEnabled)(ICoreWebView2Settings*, BOOL);
  HRESULT(STDMETHODCALLTYPE* get_AreDefaultScriptDialogsEnabled)(ICoreWebView2Settings*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* put_AreDefaultScriptDialogsEnabled)(ICoreWebView2Settings*, BOOL);
  HRESULT(STDMETHODCALLTYPE* get_IsStatusBarEnabled)(ICoreWebView2Settings*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* put_IsStatusBarEnabled)(ICoreWebView2Settings*, BOOL);
  HRESULT(STDMETHODCALLTYPE* get_AreDevToolsEnabled)(ICoreWebView2Settings*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* put_AreDevToolsEnabled)(ICoreWebView2Settings*, BOOL);
  HRESULT(STDMETHODCALLTYPE* get_AreDefaultContextMenusEnabled)(ICoreWebView2Settings*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* put_AreDefaultContextMenusEnabled)(ICoreWebView2Settings*, BOOL);
  HRESULT(STDMETHODCALLTYPE* get_AreHostObjectsAllowed)(ICoreWebView2Settings*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* put_AreHostObjectsAllowed)(ICoreWebView2Settings*, BOOL);
  HRESULT(STDMETHODCALLTYPE* get_IsZoomControlEnabled)(ICoreWebView2Settings*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* put_IsZoomControlEnabled)(ICoreWebView2Settings*, BOOL);
  HRESULT(STDMETHODCALLTYPE* get_IsBuiltInErrorPageEnabled)(ICoreWebView2Settings*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* put_IsBuiltInErrorPageEnabled)(ICoreWebView2Settings*, BOOL);
};
struct ICoreWebView2Settings {
  const ICoreWebView2SettingsVtbl* lpVtbl;
};

struct ICoreWebView2Settings2Vtbl {
  ICoreWebView2SettingsVtbl base;
  HRESULT(STDMETHODCALLTYPE* get_UserAgent)(ICoreWebView2Settings2*, LPWSTR*);
  HRESULT(STDMETHODCALLTYPE* put_UserAgent)(ICoreWebView2Settings2*, LPCWSTR);
};
struct ICoreWebView2Settings2 {
  const ICoreWebView2Settings2Vtbl* lpVtbl;
};

struct ICoreWebView2NavStartingArgsVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(ICoreWebView2NavStartingArgs*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(ICoreWebView2NavStartingArgs*);
  ULONG(STDMETHODCALLTYPE* Release)(ICoreWebView2NavStartingArgs*);
  HRESULT(STDMETHODCALLTYPE* get_Uri)(ICoreWebView2NavStartingArgs*, LPWSTR*);
  HRESULT(STDMETHODCALLTYPE* get_IsUserInitiated)(ICoreWebView2NavStartingArgs*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* get_IsRedirected)(ICoreWebView2NavStartingArgs*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* get_RequestHeaders)(ICoreWebView2NavStartingArgs*, void**);
  HRESULT(STDMETHODCALLTYPE* get_Cancel)(ICoreWebView2NavStartingArgs*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* put_Cancel)(ICoreWebView2NavStartingArgs*, BOOL);
  HRESULT(STDMETHODCALLTYPE* get_NavigationId)(ICoreWebView2NavStartingArgs*, UINT64*);
};
struct ICoreWebView2NavStartingArgs {
  const ICoreWebView2NavStartingArgsVtbl* lpVtbl;
};

struct ICoreWebView2NavCompletedArgsVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(ICoreWebView2NavCompletedArgs*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(ICoreWebView2NavCompletedArgs*);
  ULONG(STDMETHODCALLTYPE* Release)(ICoreWebView2NavCompletedArgs*);
  HRESULT(STDMETHODCALLTYPE* get_IsSuccess)(ICoreWebView2NavCompletedArgs*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* get_WebErrorStatus)(ICoreWebView2NavCompletedArgs*, int*);
  HRESULT(STDMETHODCALLTYPE* get_NavigationId)(ICoreWebView2NavCompletedArgs*, UINT64*);
};
struct ICoreWebView2NavCompletedArgs {
  const ICoreWebView2NavCompletedArgsVtbl* lpVtbl;
};

struct ICoreWebView2WebMessageArgsVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(ICoreWebView2WebMessageArgs*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(ICoreWebView2WebMessageArgs*);
  ULONG(STDMETHODCALLTYPE* Release)(ICoreWebView2WebMessageArgs*);
  HRESULT(STDMETHODCALLTYPE* get_Source)(ICoreWebView2WebMessageArgs*, LPWSTR*);
  HRESULT(STDMETHODCALLTYPE* get_WebMessageAsJson)(ICoreWebView2WebMessageArgs*, LPWSTR*);
  HRESULT(STDMETHODCALLTYPE* TryGetWebMessageAsString)(ICoreWebView2WebMessageArgs*, LPWSTR*);
};
struct ICoreWebView2WebMessageArgs {
  const ICoreWebView2WebMessageArgsVtbl* lpVtbl;
};

struct ICoreWebView2PermissionRequestedArgsVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(ICoreWebView2PermissionRequestedArgs*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(ICoreWebView2PermissionRequestedArgs*);
  ULONG(STDMETHODCALLTYPE* Release)(ICoreWebView2PermissionRequestedArgs*);
  HRESULT(STDMETHODCALLTYPE* get_Uri)(ICoreWebView2PermissionRequestedArgs*, LPWSTR*);
  HRESULT(STDMETHODCALLTYPE* get_PermissionKind)(ICoreWebView2PermissionRequestedArgs*, int*);
  HRESULT(STDMETHODCALLTYPE* get_IsUserInitiated)(ICoreWebView2PermissionRequestedArgs*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* get_State)(ICoreWebView2PermissionRequestedArgs*, int*);
  HRESULT(STDMETHODCALLTYPE* put_State)(ICoreWebView2PermissionRequestedArgs*, int);
  HRESULT(STDMETHODCALLTYPE* GetDeferral)(ICoreWebView2PermissionRequestedArgs*, void**);
};
struct ICoreWebView2PermissionRequestedArgs {
  const ICoreWebView2PermissionRequestedArgsVtbl* lpVtbl;
};

struct ICoreWebView2NewWindowRequestedArgsVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(ICoreWebView2NewWindowRequestedArgs*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(ICoreWebView2NewWindowRequestedArgs*);
  ULONG(STDMETHODCALLTYPE* Release)(ICoreWebView2NewWindowRequestedArgs*);
  HRESULT(STDMETHODCALLTYPE* get_Uri)(ICoreWebView2NewWindowRequestedArgs*, LPWSTR*);
  HRESULT(STDMETHODCALLTYPE* put_NewWindow)(ICoreWebView2NewWindowRequestedArgs*, ICoreWebView2*);
  HRESULT(STDMETHODCALLTYPE* get_NewWindow)(ICoreWebView2NewWindowRequestedArgs*, ICoreWebView2**);
  HRESULT(STDMETHODCALLTYPE* put_Handled)(ICoreWebView2NewWindowRequestedArgs*, BOOL);
  HRESULT(STDMETHODCALLTYPE* get_Handled)(ICoreWebView2NewWindowRequestedArgs*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* get_IsUserInitiated)(ICoreWebView2NewWindowRequestedArgs*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* GetDeferral)(ICoreWebView2NewWindowRequestedArgs*, void**);
  HRESULT(STDMETHODCALLTYPE* get_WindowFeatures)(ICoreWebView2NewWindowRequestedArgs*, void**);
};
struct ICoreWebView2NewWindowRequestedArgs {
  const ICoreWebView2NewWindowRequestedArgsVtbl* lpVtbl;
};

struct ICoreWebView2WebResourceRequestVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(ICoreWebView2WebResourceRequest*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(ICoreWebView2WebResourceRequest*);
  ULONG(STDMETHODCALLTYPE* Release)(ICoreWebView2WebResourceRequest*);
  HRESULT(STDMETHODCALLTYPE* get_Uri)(ICoreWebView2WebResourceRequest*, LPWSTR*);
  HRESULT(STDMETHODCALLTYPE* put_Uri)(ICoreWebView2WebResourceRequest*, LPCWSTR);
  HRESULT(STDMETHODCALLTYPE* get_Method)(ICoreWebView2WebResourceRequest*, LPWSTR*);
  HRESULT(STDMETHODCALLTYPE* put_Method)(ICoreWebView2WebResourceRequest*, LPCWSTR);
  HRESULT(STDMETHODCALLTYPE* get_Content)(ICoreWebView2WebResourceRequest*, void**);
  HRESULT(STDMETHODCALLTYPE* put_Content)(ICoreWebView2WebResourceRequest*, void*);
  HRESULT(STDMETHODCALLTYPE* get_Headers)(ICoreWebView2WebResourceRequest*, void**);
};
struct ICoreWebView2WebResourceRequest {
  const ICoreWebView2WebResourceRequestVtbl* lpVtbl;
};

struct ICoreWebView2WebResourceRequestedArgsVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(ICoreWebView2WebResourceRequestedArgs*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(ICoreWebView2WebResourceRequestedArgs*);
  ULONG(STDMETHODCALLTYPE* Release)(ICoreWebView2WebResourceRequestedArgs*);
  HRESULT(STDMETHODCALLTYPE* get_Request)(ICoreWebView2WebResourceRequestedArgs*,
                                          ICoreWebView2WebResourceRequest**);
  HRESULT(STDMETHODCALLTYPE* get_Response)(ICoreWebView2WebResourceRequestedArgs*, void**);
  HRESULT(STDMETHODCALLTYPE* put_Response)(ICoreWebView2WebResourceRequestedArgs*, void*);
  HRESULT(STDMETHODCALLTYPE* GetDeferral)(ICoreWebView2WebResourceRequestedArgs*, void**);
  HRESULT(STDMETHODCALLTYPE* get_ResourceContext)(ICoreWebView2WebResourceRequestedArgs*, int*);
};
struct ICoreWebView2WebResourceRequestedArgs {
  const ICoreWebView2WebResourceRequestedArgsVtbl* lpVtbl;
};

struct ICoreWebView2Vtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(ICoreWebView2*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(ICoreWebView2*);
  ULONG(STDMETHODCALLTYPE* Release)(ICoreWebView2*);
  HRESULT(STDMETHODCALLTYPE* get_Settings)(ICoreWebView2*, ICoreWebView2Settings**);
  HRESULT(STDMETHODCALLTYPE* get_Source)(ICoreWebView2*, LPWSTR*);
  HRESULT(STDMETHODCALLTYPE* Navigate)(ICoreWebView2*, LPCWSTR);
  HRESULT(STDMETHODCALLTYPE* NavigateToString)(ICoreWebView2*, LPCWSTR);
  HRESULT(STDMETHODCALLTYPE* add_NavigationStarting)(ICoreWebView2*, void*,
                                                     EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_NavigationStarting)(ICoreWebView2*, EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* add_ContentLoading)(ICoreWebView2*, void*, EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_ContentLoading)(ICoreWebView2*, EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* add_SourceChanged)(ICoreWebView2*, void*, EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_SourceChanged)(ICoreWebView2*, EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* add_HistoryChanged)(ICoreWebView2*, void*, EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_HistoryChanged)(ICoreWebView2*, EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* add_NavigationCompleted)(ICoreWebView2*, void*,
                                                      EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_NavigationCompleted)(ICoreWebView2*, EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* add_FrameNavigationStarting)(ICoreWebView2*, void*,
                                                          EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_FrameNavigationStarting)(ICoreWebView2*,
                                                             EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* add_FrameNavigationCompleted)(ICoreWebView2*, void*,
                                                           EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_FrameNavigationCompleted)(ICoreWebView2*,
                                                              EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* add_ScriptDialogOpening)(ICoreWebView2*, void*,
                                                      EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_ScriptDialogOpening)(ICoreWebView2*, EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* add_PermissionRequested)(ICoreWebView2*, void*,
                                                      EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_PermissionRequested)(ICoreWebView2*, EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* add_ProcessFailed)(ICoreWebView2*, void*, EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_ProcessFailed)(ICoreWebView2*, EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* AddScriptToExecuteOnDocumentCreated)(ICoreWebView2*, LPCWSTR, void*);
  HRESULT(STDMETHODCALLTYPE* RemoveScriptToExecuteOnDocumentCreated)(ICoreWebView2*, LPCWSTR);
  HRESULT(STDMETHODCALLTYPE* ExecuteScript)(ICoreWebView2*, LPCWSTR, void*);
  HRESULT(STDMETHODCALLTYPE* CapturePreview)(ICoreWebView2*, int, void*, void*);
  HRESULT(STDMETHODCALLTYPE* Reload)(ICoreWebView2*);
  HRESULT(STDMETHODCALLTYPE* PostWebMessageAsJson)(ICoreWebView2*, LPCWSTR);
  HRESULT(STDMETHODCALLTYPE* PostWebMessageAsString)(ICoreWebView2*, LPCWSTR);
  HRESULT(STDMETHODCALLTYPE* add_WebMessageReceived)(ICoreWebView2*, void*,
                                                     EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_WebMessageReceived)(ICoreWebView2*, EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* CallDevToolsProtocolMethod)(ICoreWebView2*, LPCWSTR, LPCWSTR, void*);
  HRESULT(STDMETHODCALLTYPE* get_BrowserProcessId)(ICoreWebView2*, UINT32*);
  HRESULT(STDMETHODCALLTYPE* get_CanGoBack)(ICoreWebView2*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* get_CanGoForward)(ICoreWebView2*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* GoBack)(ICoreWebView2*);
  HRESULT(STDMETHODCALLTYPE* GoForward)(ICoreWebView2*);
  HRESULT(STDMETHODCALLTYPE* GetDevToolsProtocolEventReceiver)(ICoreWebView2*, LPCWSTR, void**);
  HRESULT(STDMETHODCALLTYPE* Stop)(ICoreWebView2*);
  HRESULT(STDMETHODCALLTYPE* add_NewWindowRequested)(ICoreWebView2*, void*, EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_NewWindowRequested)(ICoreWebView2*, EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* add_DocumentTitleChanged)(ICoreWebView2*, void*, EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_DocumentTitleChanged)(ICoreWebView2*, EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* get_DocumentTitle)(ICoreWebView2*, LPWSTR*);
  HRESULT(STDMETHODCALLTYPE* AddHostObjectToScript)(ICoreWebView2*, LPCWSTR, void*);
  HRESULT(STDMETHODCALLTYPE* RemoveHostObjectFromScript)(ICoreWebView2*, LPCWSTR);
  HRESULT(STDMETHODCALLTYPE* OpenDevToolsWindow)(ICoreWebView2*);
  HRESULT(STDMETHODCALLTYPE* add_ContainsFullScreenElementChanged)(ICoreWebView2*, void*,
                                                                   EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_ContainsFullScreenElementChanged)(ICoreWebView2*,
                                                                      EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* get_ContainsFullScreenElement)(ICoreWebView2*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* add_WebResourceRequested)(ICoreWebView2*, void*, EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_WebResourceRequested)(ICoreWebView2*, EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* AddWebResourceRequestedFilter)(ICoreWebView2*, LPCWSTR, int);
  HRESULT(STDMETHODCALLTYPE* RemoveWebResourceRequestedFilter)(ICoreWebView2*, LPCWSTR, int);
  HRESULT(STDMETHODCALLTYPE* add_WindowCloseRequested)(ICoreWebView2*, void*, EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_WindowCloseRequested)(ICoreWebView2*, EventRegistrationToken);
};
struct ICoreWebView2 {
  const ICoreWebView2Vtbl* lpVtbl;
};

struct ICoreWebView2ControllerVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(ICoreWebView2Controller*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(ICoreWebView2Controller*);
  ULONG(STDMETHODCALLTYPE* Release)(ICoreWebView2Controller*);
  HRESULT(STDMETHODCALLTYPE* get_IsVisible)(ICoreWebView2Controller*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* put_IsVisible)(ICoreWebView2Controller*, BOOL);
  HRESULT(STDMETHODCALLTYPE* get_Bounds)(ICoreWebView2Controller*, RECT*);
  HRESULT(STDMETHODCALLTYPE* put_Bounds)(ICoreWebView2Controller*, RECT);
  HRESULT(STDMETHODCALLTYPE* get_ZoomFactor)(ICoreWebView2Controller*, double*);
  HRESULT(STDMETHODCALLTYPE* put_ZoomFactor)(ICoreWebView2Controller*, double);
  HRESULT(STDMETHODCALLTYPE* add_ZoomFactorChanged)(ICoreWebView2Controller*, void*,
                                                    EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_ZoomFactorChanged)(ICoreWebView2Controller*,
                                                       EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* SetBoundsAndZoomFactor)(ICoreWebView2Controller*, RECT, double);
  HRESULT(STDMETHODCALLTYPE* MoveFocus)(ICoreWebView2Controller*, int);
  HRESULT(STDMETHODCALLTYPE* add_MoveFocusRequested)(ICoreWebView2Controller*, void*,
                                                     EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_MoveFocusRequested)(ICoreWebView2Controller*,
                                                        EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* add_GotFocus)(ICoreWebView2Controller*, void*,
                                           EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_GotFocus)(ICoreWebView2Controller*, EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* add_LostFocus)(ICoreWebView2Controller*, void*,
                                            EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_LostFocus)(ICoreWebView2Controller*, EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* add_AcceleratorKeyPressed)(ICoreWebView2Controller*, void*,
                                                        EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_AcceleratorKeyPressed)(ICoreWebView2Controller*,
                                                           EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* get_ParentWindow)(ICoreWebView2Controller*, HWND*);
  HRESULT(STDMETHODCALLTYPE* put_ParentWindow)(ICoreWebView2Controller*, HWND);
  HRESULT(STDMETHODCALLTYPE* NotifyParentWindowPositionChanged)(ICoreWebView2Controller*);
  HRESULT(STDMETHODCALLTYPE* Close)(ICoreWebView2Controller*);
  HRESULT(STDMETHODCALLTYPE* get_CoreWebView2)(ICoreWebView2Controller*, ICoreWebView2**);
};
struct ICoreWebView2Controller {
  const ICoreWebView2ControllerVtbl* lpVtbl;
};

struct ICoreWebView2ControllerOptionsVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(ICoreWebView2ControllerOptions*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(ICoreWebView2ControllerOptions*);
  ULONG(STDMETHODCALLTYPE* Release)(ICoreWebView2ControllerOptions*);
  HRESULT(STDMETHODCALLTYPE* get_ProfileName)(ICoreWebView2ControllerOptions*, LPWSTR*);
  HRESULT(STDMETHODCALLTYPE* put_ProfileName)(ICoreWebView2ControllerOptions*, LPCWSTR);
  HRESULT(STDMETHODCALLTYPE* get_IsInPrivateModeEnabled)(ICoreWebView2ControllerOptions*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* put_IsInPrivateModeEnabled)(ICoreWebView2ControllerOptions*, BOOL);
};
struct ICoreWebView2ControllerOptions {
  const ICoreWebView2ControllerOptionsVtbl* lpVtbl;
};

struct ICoreWebView2EnvironmentVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(ICoreWebView2Environment*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(ICoreWebView2Environment*);
  ULONG(STDMETHODCALLTYPE* Release)(ICoreWebView2Environment*);
  HRESULT(STDMETHODCALLTYPE* CreateCoreWebView2Controller)(ICoreWebView2Environment*, HWND, void*);
  HRESULT(STDMETHODCALLTYPE* CreateWebResourceResponse)(ICoreWebView2Environment*, void*, int,
                                                        LPCWSTR, LPCWSTR, void**);
  HRESULT(STDMETHODCALLTYPE* get_BrowserVersionString)(ICoreWebView2Environment*, LPWSTR*);
  HRESULT(STDMETHODCALLTYPE* add_NewBrowserVersionAvailable)(ICoreWebView2Environment*, void*,
                                                             EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_NewBrowserVersionAvailable)(ICoreWebView2Environment*,
                                                                EventRegistrationToken);
};
struct ICoreWebView2Environment {
  const ICoreWebView2EnvironmentVtbl* lpVtbl;
};

struct ICoreWebView2Environment10Vtbl {
  ICoreWebView2EnvironmentVtbl base;
  // ICoreWebView2Environment2..9 slots (required to align Environment10 vtable offsets).
  HRESULT(STDMETHODCALLTYPE* CreateWebResourceRequest)(ICoreWebView2Environment10*, LPCWSTR,
                                                       LPCWSTR, void*, LPCWSTR, void**);
  HRESULT(STDMETHODCALLTYPE* CreateCoreWebView2CompositionController)(ICoreWebView2Environment10*,
                                                                      HWND, void*);
  HRESULT(STDMETHODCALLTYPE* CreateCoreWebView2PointerInfo)(ICoreWebView2Environment10*, void**);
  HRESULT(STDMETHODCALLTYPE* GetAutomationProviderForWindow)(ICoreWebView2Environment10*, HWND,
                                                             void**);
  HRESULT(STDMETHODCALLTYPE* add_BrowserProcessExited)(ICoreWebView2Environment10*, void*,
                                                       EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_BrowserProcessExited)(ICoreWebView2Environment10*,
                                                          EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* CreatePrintSettings)(ICoreWebView2Environment10*, void**);
  HRESULT(STDMETHODCALLTYPE* get_UserDataFolder)(ICoreWebView2Environment10*, LPWSTR*);
  HRESULT(STDMETHODCALLTYPE* add_ProcessInfosChanged)(ICoreWebView2Environment10*, void*,
                                                      EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_ProcessInfosChanged)(ICoreWebView2Environment10*,
                                                         EventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* GetProcessInfos)(ICoreWebView2Environment10*, void**);
  HRESULT(STDMETHODCALLTYPE* CreateContextMenuItem)(ICoreWebView2Environment10*, LPCWSTR, void*,
                                                    int, void**);
  // ICoreWebView2Environment10 slots.
  HRESULT(STDMETHODCALLTYPE* CreateCoreWebView2ControllerOptions)(
      ICoreWebView2Environment10*, ICoreWebView2ControllerOptions**);
  HRESULT(STDMETHODCALLTYPE* CreateCoreWebView2ControllerWithOptions)(
      ICoreWebView2Environment10*, HWND, ICoreWebView2ControllerOptions*, void*);
  HRESULT(STDMETHODCALLTYPE* CreateCoreWebView2CompositionControllerWithOptions)(
      ICoreWebView2Environment10*, HWND, ICoreWebView2ControllerOptions*, void*);
};
struct ICoreWebView2Environment10 {
  const ICoreWebView2Environment10Vtbl* lpVtbl;
};

struct ICoreWebView2ProfileVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(ICoreWebView2Profile*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(ICoreWebView2Profile*);
  ULONG(STDMETHODCALLTYPE* Release)(ICoreWebView2Profile*);
  HRESULT(STDMETHODCALLTYPE* get_ProfileName)(ICoreWebView2Profile*, LPWSTR*);
  HRESULT(STDMETHODCALLTYPE* get_IsInPrivateModeEnabled)(ICoreWebView2Profile*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* get_ProfilePath)(ICoreWebView2Profile*, LPWSTR*);
};
struct ICoreWebView2Profile {
  const ICoreWebView2ProfileVtbl* lpVtbl;
};

// Vtable slot indices from the WebView2 SDK; the opaque padding below is sized from them, so each
// method sits at `slot * sizeof(void*)` by construction.
inline constexpr std::size_t kIUnknownSlots = 3u;
inline constexpr std::size_t kProfile8DeleteSlot = 24u;    // ICoreWebView2Profile8::Delete
inline constexpr std::size_t kWebView13GetProfileSlot = 105u;  // ICoreWebView2_13::get_Profile

struct ICoreWebView2Profile8Vtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(ICoreWebView2Profile8*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(ICoreWebView2Profile8*);
  ULONG(STDMETHODCALLTYPE* Release)(ICoreWebView2Profile8*);
  // ICoreWebView2Profile..ICoreWebView2Profile7.
  void* reserved_profile1_to_7[kProfile8DeleteSlot - kIUnknownSlots];
  HRESULT(STDMETHODCALLTYPE* Delete)(ICoreWebView2Profile8*);
  HRESULT(STDMETHODCALLTYPE* add_Deleted)(ICoreWebView2Profile8*, void*, EventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_Deleted)(ICoreWebView2Profile8*, EventRegistrationToken);
};
struct ICoreWebView2Profile8 {
  const ICoreWebView2Profile8Vtbl* lpVtbl;
};

struct ICoreWebView2_13Vtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(ICoreWebView2_13*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(ICoreWebView2_13*);
  ULONG(STDMETHODCALLTYPE* Release)(ICoreWebView2_13*);
  // ICoreWebView2..ICoreWebView2_12 + ICoreWebView2_13 prefix.
  void* reserved_wv1_to_12[kWebView13GetProfileSlot - kIUnknownSlots];
  HRESULT(STDMETHODCALLTYPE* get_Profile)(ICoreWebView2_13*, ICoreWebView2Profile**);
};
struct ICoreWebView2_13 {
  const ICoreWebView2_13Vtbl* lpVtbl;
};

using CreateEnvWithOptionsFn = HRESULT(STDAPICALLTYPE*)(LPCWSTR, LPCWSTR, void*, void*);

}  // namespace nv::webview_windows::abi

#endif  // defined(_WIN32)
