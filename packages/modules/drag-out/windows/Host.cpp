#include <nv/drag_out/provider.hpp>

#if defined(_WIN32)
#include <windows.h>
#include <ole2.h>
#include <shlobj.h>
#include <shobjidl.h>
#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstring>
#include <string>
#include <vector>

namespace nv::drag_out {
namespace {

std::wstring utf8_to_wide(std::string_view s) {
  if (s.empty()) return {};
  const int n = MultiByteToWideChar(CP_UTF8, 0, s.data(), static_cast<int>(s.size()), nullptr, 0);
  if (n <= 0) return {};
  std::wstring out(static_cast<size_t>(n), L'\0');
  MultiByteToWideChar(CP_UTF8, 0, s.data(), static_cast<int>(s.size()), out.data(), n);
  return out;
}

DWORD ole_effects(uint8_t m) noexcept {
  return ((m & kAllowCopy) ? DROPEFFECT_COPY : 0) | ((m & kAllowMove) ? DROPEFFECT_MOVE : 0) |
         ((m & kAllowLink) ? DROPEFFECT_LINK : 0);
}

hybrid::DragOperation from_ole_effect(DWORD e) noexcept {
  if (e & DROPEFFECT_MOVE) return hybrid::DragOperation::Move;
  if (e & DROPEFFECT_COPY) return hybrid::DragOperation::Copy;
  return (e & DROPEFFECT_LINK) ? hybrid::DragOperation::Link : hybrid::DragOperation::None;
}

template <class Iface, const IID* Iid>
class ComBase : public Iface {
 public:
  HRESULT STDMETHODCALLTYPE QueryInterface(REFIID riid, void** ppv) override {
    if (!ppv) return E_POINTER;
    if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, *Iid)) { *ppv = static_cast<Iface*>(this); AddRef(); return S_OK; }
    *ppv = nullptr; return E_NOINTERFACE;
  }
  ULONG STDMETHODCALLTYPE AddRef() override { return ++refs_; }
  ULONG STDMETHODCALLTYPE Release() override { ULONG r = --refs_; if (!r) delete this; return r; }
 protected:
  virtual ~ComBase() = default;
 private:
  std::atomic<ULONG> refs_{1};
};

struct FormatEntry { FORMATETC fmt{}; std::vector<uint8_t> data; };

class NvEnumFormatEtc final : public ComBase<IEnumFORMATETC, &IID_IEnumFORMATETC> {
 public:
  NvEnumFormatEtc(std::vector<FORMATETC> f, size_t i = 0) : fmts_(std::move(f)), idx_(i) {}
  HRESULT STDMETHODCALLTYPE Next(ULONG celt, FORMATETC* rgelt, ULONG* fetched) override {
    if (!rgelt) return E_POINTER;
    ULONG n = 0; while (n < celt && idx_ < fmts_.size()) rgelt[n++] = fmts_[idx_++];
    if (fetched) *fetched = n;
    return n == celt ? S_OK : S_FALSE;
  }
  HRESULT STDMETHODCALLTYPE Skip(ULONG c) override { idx_ = std::min(idx_ + static_cast<size_t>(c), fmts_.size()); return idx_ < fmts_.size() ? S_OK : S_FALSE; }
  HRESULT STDMETHODCALLTYPE Reset() override { idx_ = 0; return S_OK; }
  HRESULT STDMETHODCALLTYPE Clone(IEnumFORMATETC** pp) override { if (!pp) return E_POINTER; *pp = new NvEnumFormatEtc(fmts_, idx_); return S_OK; }
 private:
  std::vector<FORMATETC> fmts_;
  size_t idx_ = 0;
};

class NvDragDataObject final : public ComBase<IDataObject, &IID_IDataObject> {
 public:
  explicit NvDragDataObject(std::vector<FormatEntry> e) : entries_(std::move(e)) {}
  HRESULT STDMETHODCALLTYPE GetData(FORMATETC* f, STGMEDIUM* m) override {
    if (!f || !m) return E_POINTER;
    for (const auto& e : entries_) {
      if (!matches(e.fmt, *f)) continue;
      HGLOBAL h = GlobalAlloc(GMEM_MOVEABLE, e.data.size());
      if (!h) return E_OUTOFMEMORY;
      if (void* dst = GlobalLock(h)) { if (!e.data.empty()) std::memcpy(dst, e.data.data(), e.data.size()); GlobalUnlock(h); }
      else { GlobalFree(h); return E_OUTOFMEMORY; }
      m->tymed = TYMED_HGLOBAL; m->hGlobal = h; m->pUnkForRelease = nullptr;
      return S_OK;
    }
    return DV_E_FORMATETC;
  }
  HRESULT STDMETHODCALLTYPE GetDataHere(FORMATETC*, STGMEDIUM*) override { return E_NOTIMPL; }
  HRESULT STDMETHODCALLTYPE QueryGetData(FORMATETC* f) override {
    if (!f) return E_POINTER;
    for (const auto& e : entries_) if (matches(e.fmt, *f)) return S_OK;
    return DV_E_FORMATETC;
  }
  HRESULT STDMETHODCALLTYPE GetCanonicalFormatEtc(FORMATETC* in, FORMATETC* out) override {
    if (!in || !out) return E_POINTER;
    *out = *in; out->ptd = nullptr; return DATA_S_SAMEFORMATETC;
  }
  HRESULT STDMETHODCALLTYPE SetData(FORMATETC* f, STGMEDIUM* m, BOOL rel) override {
    if (!f || !m) return E_POINTER;
    if ((m->tymed & TYMED_HGLOBAL) && m->hGlobal) {
      const size_t sz = GlobalSize(m->hGlobal);
      if (const void* src = GlobalLock(m->hGlobal)) {
        FormatEntry e{*f, std::vector<uint8_t>(sz)}; e.fmt.ptd = nullptr;
        if (sz) std::memcpy(e.data.data(), src, sz);
        GlobalUnlock(m->hGlobal); entries_.push_back(std::move(e));
      }
    }
    if (rel) ReleaseStgMedium(m);
    return S_OK;
  }
  HRESULT STDMETHODCALLTYPE EnumFormatEtc(DWORD dir, IEnumFORMATETC** pp) override {
    if (!pp) return E_POINTER;
    if (dir != DATADIR_GET) return E_NOTIMPL;
    std::vector<FORMATETC> fmts; fmts.reserve(entries_.size());
    for (const auto& e : entries_) fmts.push_back(e.fmt);
    *pp = new NvEnumFormatEtc(std::move(fmts));
    return S_OK;
  }
  HRESULT STDMETHODCALLTYPE DAdvise(FORMATETC*, DWORD, IAdviseSink*, DWORD*) override { return OLE_E_ADVISENOTSUPPORTED; }
  HRESULT STDMETHODCALLTYPE DUnadvise(DWORD) override { return OLE_E_ADVISENOTSUPPORTED; }
  HRESULT STDMETHODCALLTYPE EnumDAdvise(IEnumSTATDATA**) override { return OLE_E_ADVISENOTSUPPORTED; }
 private:
  static bool matches(const FORMATETC& a, const FORMATETC& b) noexcept {
    return a.cfFormat == b.cfFormat && (a.tymed & b.tymed) && a.dwAspect == b.dwAspect && (a.lindex == b.lindex || a.lindex == -1 || b.lindex == -1);
  }
  std::vector<FormatEntry> entries_;
};

class NvDropSource final : public ComBase<IDropSource, &IID_IDropSource> {
 public:
  explicit NvDropSource(std::atomic<bool>& cancel) : cancel_(cancel) {}
  HRESULT STDMETHODCALLTYPE QueryContinueDrag(BOOL esc, DWORD keys) override {
    if (esc || cancel_.load(std::memory_order_acquire) || (keys & MK_RBUTTON)) return DRAGDROP_S_CANCEL;
    return (keys & MK_LBUTTON) == 0 ? DRAGDROP_S_DROP : S_OK;
  }
  HRESULT STDMETHODCALLTYPE GiveFeedback(DWORD) override { return DRAGDROP_S_USEDEFAULTCURSORS; }
 private:
  std::atomic<bool>& cancel_;
};

std::vector<FormatEntry> build_entries(const hybrid::DragOutRequest& req) {
  std::vector<FormatEntry> out;
  std::wstring files_buf, text_buf;
  std::vector<std::pair<std::wstring, std::vector<uint8_t>>> vfiles;
  for (const auto& item : req.items) {
    if (item.filename && !safe_filename(*item.filename)) return {};
    if (item.kind == hybrid::DragItemKind::Text && item.text && !item.text->empty()) {
      if (!text_buf.empty()) text_buf += L"\r\n";
      text_buf += utf8_to_wide(*item.text);
    } else if (item.kind == hybrid::DragItemKind::Uri && item.text && allowed_drag_uri(*item.text)) {
      if (!text_buf.empty()) text_buf += L"\r\n";
      text_buf += utf8_to_wide(*item.text);
    } else if (item.kind == hybrid::DragItemKind::File && item.text) {
      const auto path = local_file_path(*item.text); if (!path) return {};
      files_buf += utf8_to_wide(*path); files_buf.push_back(L'\0');
    } else if ((item.kind == hybrid::DragItemKind::Image || item.kind == hybrid::DragItemKind::Bytes) && !item.bytes.empty()) {
      vfiles.emplace_back(utf8_to_wide(item.filename.value_or(item.kind == hybrid::DragItemKind::Image ? "image.png" : "data.bin")), item.bytes);
      if (!item.mimeType.empty()) {
        if (UINT cf = RegisterClipboardFormatW(utf8_to_wide(item.mimeType).c_str()))
          out.push_back({{static_cast<CLIPFORMAT>(cf), nullptr, DVASPECT_CONTENT, -1, TYMED_HGLOBAL}, item.bytes});
      }
    }
  }
  if (!text_buf.empty()) {
    text_buf.push_back(L'\0');
    FormatEntry fe{{CF_UNICODETEXT, nullptr, DVASPECT_CONTENT, -1, TYMED_HGLOBAL}, std::vector<uint8_t>(text_buf.size() * sizeof(wchar_t))};
    std::memcpy(fe.data.data(), text_buf.data(), fe.data.size());
    out.push_back(std::move(fe));
  }
  if (!files_buf.empty()) {
    files_buf.push_back(L'\0');
    DROPFILES df{}; df.pFiles = sizeof(DROPFILES); df.fWide = TRUE;
    FormatEntry fe{{CF_HDROP, nullptr, DVASPECT_CONTENT, -1, TYMED_HGLOBAL}, std::vector<uint8_t>(sizeof(DROPFILES) + files_buf.size() * sizeof(wchar_t))};
    std::memcpy(fe.data.data(), &df, sizeof(DROPFILES));
    std::memcpy(fe.data.data() + sizeof(DROPFILES), files_buf.data(), files_buf.size() * sizeof(wchar_t));
    out.push_back(std::move(fe));
  }
  if (!vfiles.empty()) {
    const UINT cf_d = RegisterClipboardFormatW(L"FileGroupDescriptorW");
    const UINT cf_c = RegisterClipboardFormatW(L"FileContents");
    if (cf_d && cf_c) {
      FormatEntry de{{static_cast<CLIPFORMAT>(cf_d), nullptr, DVASPECT_CONTENT, -1, TYMED_HGLOBAL}, std::vector<uint8_t>(sizeof(UINT) + vfiles.size() * sizeof(FILEDESCRIPTORW), 0)};
      auto* fgd = reinterpret_cast<FILEGROUPDESCRIPTORW*>(de.data.data());
      fgd->cItems = static_cast<UINT>(vfiles.size());
      for (size_t i = 0; i < vfiles.size(); ++i) {
        fgd->fgd[i].dwFlags = FD_FILESIZE;
        fgd->fgd[i].nFileSizeHigh = static_cast<DWORD>((static_cast<uint64_t>(vfiles[i].second.size()) >> 32) & 0xFFFFFFFFu);
        fgd->fgd[i].nFileSizeLow = static_cast<DWORD>(vfiles[i].second.size() & 0xFFFFFFFFu);
        wcsncpy_s(fgd->fgd[i].cFileName, MAX_PATH, vfiles[i].first.c_str(), _TRUNCATE);
        out.push_back({{static_cast<CLIPFORMAT>(cf_c), nullptr, DVASPECT_CONTENT, static_cast<LONG>(i), TYMED_HGLOBAL}, vfiles[i].second});
      }
      out.push_back(std::move(de));
    }
  }
  return out;
}

void attach_preview(IDataObject* obj, const std::optional<hybrid::DragPreview>& p) {
  if (!p || p->kind != hybrid::DragPreviewKind::RgbaImage) return;
  const auto expected = checked_rgba_bytes(p->width, p->height);
  if (!expected || p->bytes.size() != *expected) return;
  IDragSourceHelper* helper = nullptr;
  if (FAILED(CoCreateInstance(CLSID_DragDropHelper, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&helper))) || !helper) return;
  BITMAPINFO bmi{}; bmi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER); bmi.bmiHeader.biWidth = static_cast<LONG>(p->width);
  bmi.bmiHeader.biHeight = -static_cast<LONG>(p->height); bmi.bmiHeader.biPlanes = 1; bmi.bmiHeader.biBitCount = 32; bmi.bmiHeader.biCompression = BI_RGB;
  void* bits = nullptr;
  if (HBITMAP bmp = CreateDIBSection(nullptr, &bmi, DIB_RGB_COLORS, &bits, nullptr, 0)) {
    if (bits) {
      auto* d = static_cast<uint8_t*>(bits); const uint8_t* s = p->bytes.data();
      for (size_t i = 0; i < *expected; i += 4) { d[i] = s[i + 2]; d[i + 1] = s[i + 1]; d[i + 2] = s[i]; d[i + 3] = s[i + 3]; }
      SHDRAGIMAGE sdi{{static_cast<LONG>(p->width), static_cast<LONG>(p->height)}, {static_cast<LONG>(std::lround(p->hotspotX)), static_cast<LONG>(std::lround(p->hotspotY))}, bmp, RGB(0, 0, 0)};
      if (FAILED(helper->InitializeFromBitmap(&sdi, obj))) DeleteObject(bmp);
    } else DeleteObject(bmp);
  }
  helper->Release();
}

}  // namespace

class WindowsDragOutHost final : public DragOutBase {
 public:
  explicit WindowsDragOutHost(NvDirectEventSink sink) : DragOutBase(sink, {true, true, true, true, true, true, 0, 0}) {}
  void startDrag(NvSurfaceToken, uint64_t, const hybrid::DragOutRequest& req, std::function<void(int32_t, hybrid::DragOutResult)> on_done) override {
    const DWORD ok = ole_effects(req.allowedOperations);
    if (!ok) return on_done(NV_MOD_INVALID_ARG, {});
    const bool init = SUCCEEDED(OleInitialize(nullptr));
    auto entries = build_entries(req);
    if (entries.empty()) { if (init) OleUninitialize(); return on_done(NV_MOD_INVALID_ARG, {}); }
    cancel_.store(false, std::memory_order_release);
    in_drag_.store(true, std::memory_order_release);
    auto* obj = new NvDragDataObject(std::move(entries));
    attach_preview(obj, req.preview);
    auto* src = new NvDropSource(cancel_);
    const uint32_t sid = allocate_session_id();
    emit_session(sid, hybrid::DragOutPhase::Started, hybrid::DragOperation::None, req.originX, req.originY);
    DWORD chosen = DROPEFFECT_NONE;
    const HRESULT hr = DoDragDrop(obj, src, ok, &chosen);
    src->Release(); obj->Release();
    in_drag_.store(false, std::memory_order_release);
    if (init) OleUninitialize();
    const bool dropped = (hr == DRAGDROP_S_DROP) && chosen != DROPEFFECT_NONE;
    const auto op = dropped ? from_ole_effect(chosen) : hybrid::DragOperation::None;
    emit_session(sid, dropped ? hybrid::DragOutPhase::Ended : hybrid::DragOutPhase::Cancelled, op, req.originX, req.originY);
    on_done(NV_MOD_OK, make_result(sid, op, !dropped));
  }
  bool cancelDrag(NvSurfaceToken) override {
    if (!in_drag_.load(std::memory_order_acquire)) return false;
    cancel_.store(true, std::memory_order_release); return true;
  }
 private:
  std::atomic<bool> cancel_{false};
  std::atomic<bool> in_drag_{false};
};

std::unique_ptr<hybrid::DragOutProvider> make_windows_host(NvDirectEventSink sink) { return std::make_unique<WindowsDragOutHost>(sink); }
}  // namespace nv::drag_out
#else
namespace nv::drag_out {
std::unique_ptr<hybrid::DragOutProvider> make_windows_host(NvDirectEventSink sink) { return make_linux_host(sink); }
}  // namespace nv::drag_out
#endif
