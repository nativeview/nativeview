#pragma once
#include <mapi.h>

// Simple MAPI provides the desktop compose dialog with Unicode file paths.
static int32_t nv_share_win_attachments(HWND hwnd, const NvShareWinPayload* p, NvShareWinResult* res) {
  HMODULE mod = LoadLibraryExW(L"mapi32.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
  if (!mod) return NV_SHARE_WIN_UNSUPPORTED;
  FARPROC raw = GetProcAddress(mod, "MAPISendMailW");
  LPMAPISENDMAILW compose = NULL;
  memcpy(&compose, &raw, sizeof(compose));
  if (!compose) { FreeLibrary(mod); return NV_SHARE_WIN_UNSUPPORTED; }

  MapiFileDescW files[NV_MAX_SHARE_FILE_PATHS] = {0};
  MapiMessageW msg = {0};
  int32_t status = NV_SHARE_WIN_IO_ERROR;
  uint8_t* body = (uint8_t*)malloc(p->text_len + p->url_len + 1u);
  if (!body) goto done;
  size_t used = p->text_len;
  if (used) memcpy(body, p->text, used);
  if (p->url_len) {
    if (used) body[used++] = '\n';
    memcpy(body + used, p->url, p->url_len);
    used += p->url_len;
  }
  msg.lpszNoteText = nv_utf8_to_wide(body, used, NULL);
  if (used && !msg.lpszNoteText) goto done;
  msg.lpszSubject = p->subject_len ? nv_utf8_to_wide(p->subject, p->subject_len, NULL)
                                   : nv_utf8_to_wide(p->title, p->title_len, NULL);
  if ((p->subject_len || p->title_len) && !msg.lpszSubject) goto done;
  msg.nFileCount = (ULONG)p->file_count;
  msg.lpFiles = files;
  for (size_t i = 0; i < p->file_count; ++i) {
    files[i].nPosition = (ULONG)-1;
    files[i].lpszPathName = nv_utf8_to_wide(p->file_ptrs[i], p->file_lens[i], NULL);
    if (!files[i].lpszPathName) goto done;
  }
  switch (compose(0, (ULONG_PTR)hwnd, &msg, MAPI_LOGON_UI | MAPI_DIALOG, 0)) {
    case SUCCESS_SUCCESS: res->outcome = NV_SHARE_WIN_OUTCOME_COMPLETED; nv_share_win_set_activity(res, "windows.mapi"); status = NV_SHARE_WIN_OK; break;
    case MAPI_E_USER_ABORT: res->outcome = NV_SHARE_WIN_OUTCOME_DISMISSED; status = NV_SHARE_WIN_OK; break;
    case MAPI_E_NOT_SUPPORTED: case MAPI_E_LOGIN_FAILURE: status = NV_SHARE_WIN_UNSUPPORTED; break;
    default: break;
  }
done:
  for (size_t i = 0; i < p->file_count; ++i) free(files[i].lpszPathName);
  free(msg.lpszSubject); free(msg.lpszNoteText); free(body); FreeLibrary(mod);
  return status;
}
