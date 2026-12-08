/* Internal WinRT COM ABI vtable & GUID declarations for `windows/core.c` (zero MSVC/WinRT SDK
 * dependency; compiles cleanly under MinGW-w64 GCC and MSVC with `-Wall -Wextra -Werror`). */
#ifndef NV_SHARE_WIN_WINRT_ABI_H
#define NV_SHARE_WIN_WINRT_ABI_H

#if defined(_WIN32)

#include <windows.h>
#include <objbase.h>
#include <stdint.h>

typedef void* NvHString;

typedef struct NvEventRegistrationToken {
  int64_t value;
} NvEventRegistrationToken;

typedef HRESULT(WINAPI* NvRoGetActivationFactoryFn)(NvHString activatableClassId, REFIID iid,
                                                    void** factory);
typedef HRESULT(WINAPI* NvWindowsCreateStringFn)(LPCWSTR sourceString, UINT32 length,
                                                 NvHString* string);
typedef HRESULT(WINAPI* NvWindowsDeleteStringFn)(NvHString string);
typedef HRESULT(WINAPI* NvAssocQueryStringWFn)(DWORD flags, DWORD str, LPCWSTR assoc,
                                               LPCWSTR extra, LPWSTR out, DWORD* out_len);

static const GUID NV_IID_IDataTransferManagerInterop = {
    0x3a3dcd6cu, 0x3eabu, 0x43dcu, {0xbcu, 0xdeu, 0x45u, 0x67u, 0x1cu, 0xe8u, 0x00u, 0xc8u}};
static const GUID NV_IID_IDataTransferManager = {
    0xa5caee9bu, 0x8708u, 0x49d1u, {0x8du, 0x36u, 0x67u, 0xd2u, 0x5au, 0x8du, 0xa0u, 0x0cu}};
static const GUID NV_IID_ITypedEventHandler_DataRequested = {
    0xec6f9cc8u, 0x46d0u, 0x5e0eu, {0xb4u, 0xd2u, 0x7du, 0x77u, 0x73u, 0xaeu, 0x37u, 0xa0u}};
static const GUID NV_IID_IUriRuntimeClassFactory = {
    0x44a9796fu, 0x723eu, 0x4fdfu, {0xa2u, 0x18u, 0x03u, 0x3eu, 0x75u, 0xb0u, 0xc0u, 0x84u}};
static const GUID NV_IID_IAgileObject = {
    0x94ea2b94u, 0xe9ccu, 0x49e0u, {0xc0u, 0xffu, 0xeeu, 0x64u, 0xcau, 0x8fu, 0x5bu, 0x90u}};

typedef struct NvIDataPackagePropertySet NvIDataPackagePropertySet;
typedef struct NvIDataPackagePropertySetVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NvIDataPackagePropertySet*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NvIDataPackagePropertySet*);
  ULONG(STDMETHODCALLTYPE* Release)(NvIDataPackagePropertySet*);
  HRESULT(STDMETHODCALLTYPE* GetIids)(NvIDataPackagePropertySet*, ULONG*, IID**);
  HRESULT(STDMETHODCALLTYPE* GetRuntimeClassName)(NvIDataPackagePropertySet*, NvHString*);
  HRESULT(STDMETHODCALLTYPE* GetTrustLevel)(NvIDataPackagePropertySet*, int*);
  HRESULT(STDMETHODCALLTYPE* get_Title)(NvIDataPackagePropertySet*, NvHString*);
  HRESULT(STDMETHODCALLTYPE* put_Title)(NvIDataPackagePropertySet*, NvHString);
  HRESULT(STDMETHODCALLTYPE* get_Description)(NvIDataPackagePropertySet*, NvHString*);
  HRESULT(STDMETHODCALLTYPE* put_Description)(NvIDataPackagePropertySet*, NvHString);
} NvIDataPackagePropertySetVtbl;
struct NvIDataPackagePropertySet {
  const NvIDataPackagePropertySetVtbl* lpVtbl;
};

typedef struct NvIUriRuntimeClassFactory NvIUriRuntimeClassFactory;
typedef struct NvIUriRuntimeClassFactoryVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NvIUriRuntimeClassFactory*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NvIUriRuntimeClassFactory*);
  ULONG(STDMETHODCALLTYPE* Release)(NvIUriRuntimeClassFactory*);
  HRESULT(STDMETHODCALLTYPE* GetIids)(NvIUriRuntimeClassFactory*, ULONG*, IID**);
  HRESULT(STDMETHODCALLTYPE* GetRuntimeClassName)(NvIUriRuntimeClassFactory*, NvHString*);
  HRESULT(STDMETHODCALLTYPE* GetTrustLevel)(NvIUriRuntimeClassFactory*, int*);
  HRESULT(STDMETHODCALLTYPE* CreateUri)(NvIUriRuntimeClassFactory*, NvHString, IUnknown**);
} NvIUriRuntimeClassFactoryVtbl;
struct NvIUriRuntimeClassFactory {
  const NvIUriRuntimeClassFactoryVtbl* lpVtbl;
};

typedef struct NvIDataPackage NvIDataPackage;
typedef struct NvIDataPackageVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NvIDataPackage*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NvIDataPackage*);
  ULONG(STDMETHODCALLTYPE* Release)(NvIDataPackage*);
  HRESULT(STDMETHODCALLTYPE* GetIids)(NvIDataPackage*, ULONG*, IID**);
  HRESULT(STDMETHODCALLTYPE* GetRuntimeClassName)(NvIDataPackage*, NvHString*);
  HRESULT(STDMETHODCALLTYPE* GetTrustLevel)(NvIDataPackage*, int*);
  HRESULT(STDMETHODCALLTYPE* GetView)(NvIDataPackage*, void**);
  HRESULT(STDMETHODCALLTYPE* get_Properties)(NvIDataPackage*, NvIDataPackagePropertySet**);
  HRESULT(STDMETHODCALLTYPE* get_RequestedOperation)(NvIDataPackage*, int*);
  HRESULT(STDMETHODCALLTYPE* put_RequestedOperation)(NvIDataPackage*, int);
  HRESULT(STDMETHODCALLTYPE* add_OperationCompleted)(NvIDataPackage*, void*,
                                                     NvEventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_OperationCompleted)(NvIDataPackage*, NvEventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* add_Destroyed)(NvIDataPackage*, void*, NvEventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_Destroyed)(NvIDataPackage*, NvEventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* SetData)(NvIDataPackage*, NvHString, void*);
  HRESULT(STDMETHODCALLTYPE* SetDataProvider)(NvIDataPackage*, NvHString, void*);
  HRESULT(STDMETHODCALLTYPE* SetText)(NvIDataPackage*, NvHString);
  HRESULT(STDMETHODCALLTYPE* SetUri)(NvIDataPackage*, IUnknown*);
} NvIDataPackageVtbl;
struct NvIDataPackage {
  const NvIDataPackageVtbl* lpVtbl;
};

typedef struct NvIDataRequest NvIDataRequest;
typedef struct NvIDataRequestVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NvIDataRequest*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NvIDataRequest*);
  ULONG(STDMETHODCALLTYPE* Release)(NvIDataRequest*);
  HRESULT(STDMETHODCALLTYPE* GetIids)(NvIDataRequest*, ULONG*, IID**);
  HRESULT(STDMETHODCALLTYPE* GetRuntimeClassName)(NvIDataRequest*, NvHString*);
  HRESULT(STDMETHODCALLTYPE* GetTrustLevel)(NvIDataRequest*, int*);
  HRESULT(STDMETHODCALLTYPE* get_Data)(NvIDataRequest*, NvIDataPackage**);
} NvIDataRequestVtbl;
struct NvIDataRequest {
  const NvIDataRequestVtbl* lpVtbl;
};

typedef struct NvIDataRequestedEventArgs NvIDataRequestedEventArgs;
typedef struct NvIDataRequestedEventArgsVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NvIDataRequestedEventArgs*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NvIDataRequestedEventArgs*);
  ULONG(STDMETHODCALLTYPE* Release)(NvIDataRequestedEventArgs*);
  HRESULT(STDMETHODCALLTYPE* GetIids)(NvIDataRequestedEventArgs*, ULONG*, IID**);
  HRESULT(STDMETHODCALLTYPE* GetRuntimeClassName)(NvIDataRequestedEventArgs*, NvHString*);
  HRESULT(STDMETHODCALLTYPE* GetTrustLevel)(NvIDataRequestedEventArgs*, int*);
  HRESULT(STDMETHODCALLTYPE* get_Request)(NvIDataRequestedEventArgs*, NvIDataRequest**);
} NvIDataRequestedEventArgsVtbl;
struct NvIDataRequestedEventArgs {
  const NvIDataRequestedEventArgsVtbl* lpVtbl;
};

typedef struct NvIDataTransferManager NvIDataTransferManager;
typedef struct NvIDataTransferManagerVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NvIDataTransferManager*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NvIDataTransferManager*);
  ULONG(STDMETHODCALLTYPE* Release)(NvIDataTransferManager*);
  HRESULT(STDMETHODCALLTYPE* GetIids)(NvIDataTransferManager*, ULONG*, IID**);
  HRESULT(STDMETHODCALLTYPE* GetRuntimeClassName)(NvIDataTransferManager*, NvHString*);
  HRESULT(STDMETHODCALLTYPE* GetTrustLevel)(NvIDataTransferManager*, int*);
  HRESULT(STDMETHODCALLTYPE* add_DataRequested)(NvIDataTransferManager*, void*,
                                                NvEventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_DataRequested)(NvIDataTransferManager*,
                                                   NvEventRegistrationToken);
} NvIDataTransferManagerVtbl;
struct NvIDataTransferManager {
  const NvIDataTransferManagerVtbl* lpVtbl;
};

typedef struct NvIDataTransferManagerInterop NvIDataTransferManagerInterop;
typedef struct NvIDataTransferManagerInteropVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NvIDataTransferManagerInterop*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NvIDataTransferManagerInterop*);
  ULONG(STDMETHODCALLTYPE* Release)(NvIDataTransferManagerInterop*);
  HRESULT(STDMETHODCALLTYPE* GetForWindow)(NvIDataTransferManagerInterop*, HWND, REFIID, void**);
  HRESULT(STDMETHODCALLTYPE* ShowShareUIForWindow)(NvIDataTransferManagerInterop*, HWND);
} NvIDataTransferManagerInteropVtbl;
struct NvIDataTransferManagerInterop {
  const NvIDataTransferManagerInteropVtbl* lpVtbl;
};

#endif /* _WIN32 */

#endif /* NV_SHARE_WIN_WINRT_ABI_H */
