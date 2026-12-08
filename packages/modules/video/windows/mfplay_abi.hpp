// Self-contained Win32 Media Foundation Play (`mfplay.dll`) COM ABI vtables & IIDs (zero
// MSVC-only SDK header dependency; compiles cleanly under MinGW-w64 GCC 16 `-Wall -Wextra -Werror`
// and MSVC `/W4 /WX`).
#pragma once

#if defined(_WIN32)

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <objbase.h>
#include <propidl.h>
#include <windows.h>

#include <cstdint>

namespace nv::video_windows::abi {

inline constexpr GUID kIidMfpMediaPlayer = {
    0xa714590au, 0x58afu, 0x430au, {0x85u, 0xbfu, 0x44u, 0xf5u, 0xecu, 0x83u, 0x8du, 0x85u}};
inline constexpr GUID kIidMfpMediaItem = {
    0x90eb3e6bu, 0xecbfu, 0x45ccu, {0xb1u, 0xdau, 0xc6u, 0xfeu, 0x3eu, 0xa7u, 0x0du, 0x57u}};
inline constexpr GUID kIidMfpCallback = {
    0x766c8ffbu, 0x5fdbu, 0x4feau, {0xa2u, 0x8du, 0xb9u, 0x12u, 0x99u, 0x6fu, 0x51u, 0xbdu}};
inline constexpr GUID kMfpPositionType100Ns = {0u, 0u, 0u, {0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u}};

inline constexpr DWORD kMfVideoArModeNone = 0x00000000u;
inline constexpr DWORD kMfVideoArModePreservePicture = 0x00000001u;
inline constexpr DWORD kMfVideoArModeNonLinearStretch = 0x00000004u;

inline constexpr UINT32 kMfpOptionFreeThreadedCallback = 0x1u;

enum MfpPlayerState : int {
  kMfpStateEmpty = 0,
  kMfpStateStopped = 1,
  kMfpStatePlaying = 2,
  kMfpStatePaused = 3,
  kMfpStateShutdown = 4,
};

enum MfpEventType : int {
  kMfpEventPlay = 0,
  kMfpEventPause = 1,
  kMfpEventStop = 2,
  kMfpEventPositionSet = 3,
  kMfpEventRateSet = 4,
  kMfpEventMediaItemCreated = 5,
  kMfpEventMediaItemSet = 6,
  kMfpEventFrameStep = 7,
  kMfpEventMediaItemCleared = 8,
  kMfpEventMf = 9,
  kMfpEventError = 10,
  kMfpEventPlaybackEnded = 11,
};

struct MfNormalizedRect {
  float left = 0.0f;
  float top = 0.0f;
  float right = 1.0f;
  float bottom = 1.0f;
};

struct IMFPMediaPlayer;
struct IMFPMediaItem;
struct IMFPMediaPlayerCallback;

struct MfpEventHeader {
  MfpEventType event_type;
  HRESULT hr_event;
  IMFPMediaPlayer* player;
  MfpPlayerState state;
  void* property_store;
};

struct MfpMediaItemCreatedEvent {
  MfpEventHeader header;
  IMFPMediaItem* item;
  DWORD_PTR user_data;
};

struct MfpMediaItemSetEvent {
  MfpEventHeader header;
  IMFPMediaItem* item;
};

struct IMFPMediaItemVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(IMFPMediaItem*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(IMFPMediaItem*);
  ULONG(STDMETHODCALLTYPE* Release)(IMFPMediaItem*);
  HRESULT(STDMETHODCALLTYPE* GetMediaPlayer)(IMFPMediaItem*, IMFPMediaPlayer**);
  HRESULT(STDMETHODCALLTYPE* GetURL)(IMFPMediaItem*, LPWSTR*);
  HRESULT(STDMETHODCALLTYPE* GetObject)(IMFPMediaItem*, IUnknown**);
  HRESULT(STDMETHODCALLTYPE* GetUserData)(IMFPMediaItem*, DWORD_PTR*);
  HRESULT(STDMETHODCALLTYPE* SetUserData)(IMFPMediaItem*, DWORD_PTR);
  HRESULT(STDMETHODCALLTYPE* GetStartStopPosition)(IMFPMediaItem*, GUID*, PROPVARIANT*, GUID*,
                                                   PROPVARIANT*);
  HRESULT(STDMETHODCALLTYPE* SetStartStopPosition)(IMFPMediaItem*, const GUID*, const PROPVARIANT*,
                                                   const GUID*, const PROPVARIANT*);
  HRESULT(STDMETHODCALLTYPE* HasVideo)(IMFPMediaItem*, BOOL*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* HasAudio)(IMFPMediaItem*, BOOL*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* IsProtected)(IMFPMediaItem*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* GetDuration)(IMFPMediaItem*, REFGUID, PROPVARIANT*);
  HRESULT(STDMETHODCALLTYPE* GetNumberOfStreams)(IMFPMediaItem*, DWORD*);
  HRESULT(STDMETHODCALLTYPE* GetStreamSelection)(IMFPMediaItem*, DWORD, BOOL*);
  HRESULT(STDMETHODCALLTYPE* SetStreamSelection)(IMFPMediaItem*, DWORD, BOOL);
  HRESULT(STDMETHODCALLTYPE* GetStreamAttribute)(IMFPMediaItem*, DWORD, REFGUID, PROPVARIANT*);
  HRESULT(STDMETHODCALLTYPE* GetPresentationAttribute)(IMFPMediaItem*, REFGUID, PROPVARIANT*);
  HRESULT(STDMETHODCALLTYPE* GetCharacteristics)(IMFPMediaItem*, UINT32*);
  HRESULT(STDMETHODCALLTYPE* SetStreamSink)(IMFPMediaItem*, DWORD, IUnknown*);
  HRESULT(STDMETHODCALLTYPE* GetMetadata)(IMFPMediaItem*, void**);
};
struct IMFPMediaItem {
  const IMFPMediaItemVtbl* lpVtbl;
};

struct IMFPMediaPlayerVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(IMFPMediaPlayer*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(IMFPMediaPlayer*);
  ULONG(STDMETHODCALLTYPE* Release)(IMFPMediaPlayer*);
  HRESULT(STDMETHODCALLTYPE* Play)(IMFPMediaPlayer*);
  HRESULT(STDMETHODCALLTYPE* Pause)(IMFPMediaPlayer*);
  HRESULT(STDMETHODCALLTYPE* Stop)(IMFPMediaPlayer*);
  HRESULT(STDMETHODCALLTYPE* FrameStep)(IMFPMediaPlayer*);
  HRESULT(STDMETHODCALLTYPE* SetPosition)(IMFPMediaPlayer*, REFGUID, const PROPVARIANT*);
  HRESULT(STDMETHODCALLTYPE* GetPosition)(IMFPMediaPlayer*, REFGUID, PROPVARIANT*);
  HRESULT(STDMETHODCALLTYPE* GetDuration)(IMFPMediaPlayer*, REFGUID, PROPVARIANT*);
  HRESULT(STDMETHODCALLTYPE* SetRate)(IMFPMediaPlayer*, float);
  HRESULT(STDMETHODCALLTYPE* GetRate)(IMFPMediaPlayer*, float*);
  HRESULT(STDMETHODCALLTYPE* GetSupportedRates)(IMFPMediaPlayer*, BOOL, float*, float*);
  HRESULT(STDMETHODCALLTYPE* GetState)(IMFPMediaPlayer*, MfpPlayerState*);
  HRESULT(STDMETHODCALLTYPE* CreateMediaItemFromURL)(IMFPMediaPlayer*, LPCWSTR, BOOL, DWORD_PTR,
                                                     IMFPMediaItem**);
  HRESULT(STDMETHODCALLTYPE* CreateMediaItemFromObject)(IMFPMediaPlayer*, IUnknown*, BOOL,
                                                        DWORD_PTR, IMFPMediaItem**);
  HRESULT(STDMETHODCALLTYPE* SetMediaItem)(IMFPMediaPlayer*, IMFPMediaItem*);
  HRESULT(STDMETHODCALLTYPE* ClearMediaItem)(IMFPMediaPlayer*);
  HRESULT(STDMETHODCALLTYPE* GetMediaItem)(IMFPMediaPlayer*, IMFPMediaItem**);
  HRESULT(STDMETHODCALLTYPE* GetVolume)(IMFPMediaPlayer*, float*);
  HRESULT(STDMETHODCALLTYPE* SetVolume)(IMFPMediaPlayer*, float);
  HRESULT(STDMETHODCALLTYPE* GetBalance)(IMFPMediaPlayer*, float*);
  HRESULT(STDMETHODCALLTYPE* SetBalance)(IMFPMediaPlayer*, float);
  HRESULT(STDMETHODCALLTYPE* GetMute)(IMFPMediaPlayer*, BOOL*);
  HRESULT(STDMETHODCALLTYPE* SetMute)(IMFPMediaPlayer*, BOOL);
  HRESULT(STDMETHODCALLTYPE* GetNativeVideoSize)(IMFPMediaPlayer*, SIZE*, SIZE*);
  HRESULT(STDMETHODCALLTYPE* GetIdealVideoSize)(IMFPMediaPlayer*, SIZE*, SIZE*);
  HRESULT(STDMETHODCALLTYPE* SetVideoSourceRect)(IMFPMediaPlayer*, const MfNormalizedRect*);
  HRESULT(STDMETHODCALLTYPE* GetVideoSourceRect)(IMFPMediaPlayer*, MfNormalizedRect*);
  HRESULT(STDMETHODCALLTYPE* SetAspectRatioMode)(IMFPMediaPlayer*, DWORD);
  HRESULT(STDMETHODCALLTYPE* GetAspectRatioMode)(IMFPMediaPlayer*, DWORD*);
  HRESULT(STDMETHODCALLTYPE* GetVideoWindow)(IMFPMediaPlayer*, HWND*);
  HRESULT(STDMETHODCALLTYPE* UpdateVideo)(IMFPMediaPlayer*);
  HRESULT(STDMETHODCALLTYPE* SetBorderColor)(IMFPMediaPlayer*, COLORREF);
  HRESULT(STDMETHODCALLTYPE* GetBorderColor)(IMFPMediaPlayer*, COLORREF*);
  HRESULT(STDMETHODCALLTYPE* InsertEffect)(IMFPMediaPlayer*, IUnknown*, BOOL);
  HRESULT(STDMETHODCALLTYPE* RemoveEffect)(IMFPMediaPlayer*, IUnknown*);
  HRESULT(STDMETHODCALLTYPE* RemoveAllEffects)(IMFPMediaPlayer*);
  HRESULT(STDMETHODCALLTYPE* Shutdown)(IMFPMediaPlayer*);
};
struct IMFPMediaPlayer {
  const IMFPMediaPlayerVtbl* lpVtbl;
};

struct IMFPMediaPlayerCallbackVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(IMFPMediaPlayerCallback*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(IMFPMediaPlayerCallback*);
  ULONG(STDMETHODCALLTYPE* Release)(IMFPMediaPlayerCallback*);
  void(STDMETHODCALLTYPE* OnMediaPlayerEvent)(IMFPMediaPlayerCallback*, MfpEventHeader*);
};
struct IMFPMediaPlayerCallback {
  const IMFPMediaPlayerCallbackVtbl* lpVtbl;
};

using MfpCreateMediaPlayerFn = HRESULT(STDAPICALLTYPE*)(LPCWSTR, BOOL, UINT32,
                                                        IMFPMediaPlayerCallback*, HWND,
                                                        IMFPMediaPlayer**);

}  // namespace nv::video_windows::abi

#endif  // defined(_WIN32)
