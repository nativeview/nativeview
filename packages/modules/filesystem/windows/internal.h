/* Private header shared between Win32 filesystem `core.c` and `paths.c`. */
#ifndef NV_FILESYSTEM_WIN_INTERNAL_H
#define NV_FILESYSTEM_WIN_INTERNAL_H

#include "core.h"
#include "../cxx/include/nv/filesystem/helpers_c.h"

#include <stdlib.h>
#include <string.h>

#if defined(_WIN32)
#ifndef COBJMACROS
#define COBJMACROS
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <objbase.h>
#include <shlobj.h>
#include <shobjidl.h>

#ifdef NV_FILESYSTEM_WIN_RUST_BUILD
#define nv_win_wide_to_utf8 nv_fs_win_rs_wide_to_utf8
#endif

char* nv_win_wide_to_utf8(const wchar_t* wide, int wlen, size_t* out_len);
#endif

#endif /* NV_FILESYSTEM_WIN_INTERNAL_H */
