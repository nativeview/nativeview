#include <nv/print/provider.hpp>
#include <nv/host/cancel_tracker.hpp>

#if defined(_WIN32)
#include <windows.h>
#include <commdlg.h>
#include <objbase.h>
#include <algorithm>
#include <atomic>
#include <mutex>
#include <thread>

namespace nv::print {
namespace {

struct SharedState {
  std::mutex mu;
  uint64_t active_id = 0;
  std::atomic<bool> cancel_requested{false};
};

struct StaGuard {
  HRESULT hr = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
  ~StaGuard() { if (SUCCEEDED(hr)) CoUninitialize(); }
};

struct DcGuard {
  HDC dc = nullptr;
  ~DcGuard() { if (dc) DeleteDC(dc); }
};

struct GlobalGuard {
  HGLOBAL mem = nullptr;
  ~GlobalGuard() { if (mem) GlobalFree(mem); }
};

std::wstring utf8_to_wide(std::string_view s) {
  if (s.empty()) return L"Document";
  const int n = MultiByteToWideChar(CP_UTF8, 0, s.data(), static_cast<int>(s.size()), nullptr, 0);
  if (n <= 0) return L"Document";
  std::wstring out(static_cast<size_t>(n), L'\0');
  MultiByteToWideChar(CP_UTF8, 0, s.data(), static_cast<int>(s.size()), out.data(), n);
  return out;
}

std::string wide_to_utf8(const wchar_t* s) {
  if (!s || !*s) return {};
  const int n = WideCharToMultiByte(CP_UTF8, 0, s, -1, nullptr, 0, nullptr, nullptr);
  if (n <= 1) return {};
  std::string out(static_cast<size_t>(n - 1), '\0');
  WideCharToMultiByte(CP_UTF8, 0, s, -1, out.data(), n - 1, nullptr, nullptr);
  return out;
}

/// `DEVMODEW` counts in tenths of a millimetre and holds up to 3.28 m; a sheet may have 5.08 m.
short tenths_of_mm(double pt) { return static_cast<short>((std::min)(pt * 254.0 / 72.0, 32767.0)); }

HGLOBAL build_devmode(const hybrid::PrintOptions& opts) {
  HGLOBAL mem = GlobalAlloc(GHND, sizeof(DEVMODEW));
  if (!mem) return nullptr;
  auto* dm = static_cast<DEVMODEW*>(GlobalLock(mem));
  if (!dm) { GlobalFree(mem); return nullptr; }
  dm->dmSize = sizeof(DEVMODEW);
  dm->dmFields = DM_ORIENTATION | DM_PAPERSIZE | DM_COPIES | DM_COLOR | DM_DUPLEX;
  dm->dmOrientation = opts.orientation == hybrid::Orientation::Landscape ? DMORIENT_LANDSCAPE : DMORIENT_PORTRAIT;
  dm->dmCopies = static_cast<short>(opts.copies);
  dm->dmColor = opts.colorMode == hybrid::ColorMode::Monochrome ? DMCOLOR_MONOCHROME : DMCOLOR_COLOR;
  dm->dmDuplex = opts.duplex == hybrid::DuplexMode::LongEdge ? DMDUP_VERTICAL
               : opts.duplex == hybrid::DuplexMode::ShortEdge ? DMDUP_HORIZONTAL : DMDUP_SIMPLEX;
  switch (opts.paperSize) {
    case hybrid::PaperSize::A4: dm->dmPaperSize = DMPAPER_A4; break;
    case hybrid::PaperSize::Letter: dm->dmPaperSize = DMPAPER_LETTER; break;
    case hybrid::PaperSize::Legal: dm->dmPaperSize = DMPAPER_LEGAL; break;
    case hybrid::PaperSize::A5: dm->dmPaperSize = DMPAPER_A5; break;
    case hybrid::PaperSize::Custom:
      dm->dmPaperSize = 0;
      dm->dmFields = (dm->dmFields & ~DM_PAPERSIZE) | DM_PAPERWIDTH | DM_PAPERLENGTH;
      dm->dmPaperWidth = tenths_of_mm(opts.customWidthPt);
      dm->dmPaperLength = tenths_of_mm(opts.customHeightPt);
      break;
  }
  GlobalUnlock(mem);
  return mem;
}

int32_t print_window_gdi(const std::shared_ptr<SharedState>& state, HWND target_hwnd,
                         const hybrid::PrintOptions& opts, hybrid::PrintResult& out) {
  StaGuard sta;
  PRINTDLGW pd{};
  pd.lStructSize = sizeof(pd);
  pd.hwndOwner = target_hwnd;
  pd.hDevMode = build_devmode(opts);
  pd.Flags = PD_RETURNDC | PD_USEDEVMODECOPIESANDCOLLATE | PD_NOSELECTION;
  pd.nCopies = static_cast<WORD>(opts.copies);

  const BOOL accepted = PrintDlgW(&pd);
  GlobalGuard dev_names{pd.hDevNames};
  GlobalGuard dev_mode{pd.hDevMode};
  DcGuard printer_dc{pd.hDC};

  std::wstring printer_name;
  if (dev_names.mem) {
    if (auto* dn = static_cast<const DEVNAMES*>(GlobalLock(dev_names.mem))) {
      printer_name = reinterpret_cast<const wchar_t*>(dn) + dn->wDeviceOffset;
      GlobalUnlock(dev_names.mem);
    }
  }
  if (!accepted) {
    if (CommDlgExtendedError() == 0) {
      out.outcome = hybrid::PrintOutcome::Cancelled;
      return NV_MOD_OK;
    }
    return NV_MOD_IO_ERROR;
  }
  if (state->cancel_requested.load()) return NV_MOD_CANCELLED;
  if (!printer_dc.dc) return NV_MOD_IO_ERROR;

  RECT win_rc{};
  if (!target_hwnd || !GetClientRect(target_hwnd, &win_rc)) return NV_MOD_NOT_FOUND;
  const int src_w = win_rc.right - win_rc.left;
  const int src_h = win_rc.bottom - win_rc.top;
  if (src_w <= 0 || src_h <= 0) return NV_MOD_NOT_FOUND;

  HDC screen_dc = GetDC(target_hwnd);
  if (!screen_dc) return NV_MOD_IO_ERROR;
  DcGuard mem_dc{CreateCompatibleDC(screen_dc)};
  HBITMAP bmp = CreateCompatibleBitmap(screen_dc, src_w, src_h);
  ReleaseDC(target_hwnd, screen_dc);
  if (!mem_dc.dc || !bmp) {
    if (bmp) DeleteObject(bmp);
    return NV_MOD_IO_ERROR;
  }
  HGDIOBJ old_bmp = SelectObject(mem_dc.dc, bmp);
  const BOOL captured = PrintWindow(target_hwnd, mem_dc.dc, PW_CLIENTONLY | PW_RENDERFULLCONTENT);

  const std::wstring job = utf8_to_wide(opts.jobName);
  DOCINFOW gdi_doc{};
  gdi_doc.cbSize = sizeof(gdi_doc);
  gdi_doc.lpszDocName = job.c_str();
  int32_t status = NV_MOD_OK;
  if (!captured || StartDocW(printer_dc.dc, &gdi_doc) <= 0) {
    status = NV_MOD_IO_ERROR;
  } else if (StartPage(printer_dc.dc) <= 0) {
    AbortDoc(printer_dc.dc);
    status = NV_MOD_IO_ERROR;
  } else {
    const int dst_w = GetDeviceCaps(printer_dc.dc, HORZRES);
    const int dst_h = GetDeviceCaps(printer_dc.dc, VERTRES);
    const double scale = (std::min)(static_cast<double>(dst_w) / src_w, static_cast<double>(dst_h) / src_h);
    const int fit_w = static_cast<int>(src_w * scale);
    const int fit_h = static_cast<int>(src_h * scale);
    SetStretchBltMode(printer_dc.dc, HALFTONE);
    StretchBlt(printer_dc.dc, 0, 0, fit_w, fit_h, mem_dc.dc, 0, 0, src_w, src_h, SRCCOPY);
    EndPage(printer_dc.dc);
    if (state->cancel_requested.load()) {
      AbortDoc(printer_dc.dc);
      status = NV_MOD_CANCELLED;
    } else {
      EndDoc(printer_dc.dc);
      out.outcome = hybrid::PrintOutcome::Completed;
      if (!printer_name.empty()) out.jobId = wide_to_utf8(printer_name.c_str());
    }
  }
  SelectObject(mem_dc.dc, old_bmp);
  DeleteObject(bmp);
  return status;
}

class Win32PrintHost final : public hybrid::PrintProvider {
  std::shared_ptr<host::CancelTracker> tracker_ = std::make_shared<host::CancelTracker>();
  std::shared_ptr<SharedState> state_ = std::make_shared<SharedState>();

 public:
  ~Win32PrintHost() override {
    tracker_->mark_destroyed();
    state_->cancel_requested.store(true);
  }

  // Honest capabilities: Win32 PrintDlgW + GDI PrintWindow captures the active window.
  // Arbitrary PDF/HTML rendering requires a dedicated WinRT PDF / WebView2 host rather than
  // raw spooler passthrough or literal HTML DrawTextW.
  hybrid::PrintCapabilities capabilities(NvSurfaceToken) override {
    return {true, false, false, true, true, true};
  }

  void printCurrent(NvSurfaceToken, uint64_t id, const hybrid::PrintOptions& opts,
                    std::function<void(int32_t, hybrid::PrintResult)> done) override {
    if (!is_valid_options(opts)) { done(NV_MOD_INVALID_ARG, {}); return; }
    HWND hwnd = GetForegroundWindow();
    DWORD owner = 0;
    if (hwnd) GetWindowThreadProcessId(hwnd, &owner);
    if (owner != GetCurrentProcessId()) hwnd = nullptr;
    if (!hwnd) { done(NV_MOD_NOT_FOUND, {}); return; }

    auto flag = tracker_->register_or_suppress(id);
    if (!flag) return;
    {
      std::lock_guard lock(state_->mu);
      if (state_->active_id != 0) { done(NV_MOD_INVALID_ARG, {}); return; }
      state_->active_id = id;
      state_->cancel_requested.store(false);
    }
    std::thread([state = state_, tracker = tracker_, id, flag, hwnd, opts, done = std::move(done)]() mutable {
      hybrid::PrintResult res{hybrid::PrintOutcome::Cancelled, std::nullopt};
      const int32_t status = print_window_gdi(state, hwnd, opts, res);
      {
        std::lock_guard lock(state->mu);
        if (state->active_id == id) state->active_id = 0;
      }
      if (!tracker->finish_and_check_suppressed(id, flag)) done(status, std::move(res));
    }).detach();
  }

  void printPdf(NvSurfaceToken, uint64_t, nv::host::ByteView, const hybrid::PrintOptions&,
                std::function<void(int32_t, hybrid::PrintResult)> done) override {
    done(NV_MOD_UNSUPPORTED, {});
  }

  void printHtml(NvSurfaceToken, uint64_t, std::string_view, const hybrid::PrintOptions&,
                 std::function<void(int32_t, hybrid::PrintResult)> done) override {
    done(NV_MOD_UNSUPPORTED, {});
  }

  void cancelActive(NvSurfaceToken) override { state_->cancel_requested.store(true); }
  void cancel(NvSurfaceToken, uint64_t id) override {
    tracker_->cancel(id);
    std::lock_guard lock(state_->mu);
    if (state_->active_id == id) state_->cancel_requested.store(true);
  }
};

}  // namespace

std::unique_ptr<hybrid::PrintProvider> make_windows_host(NvDirectEventSink) {
  return std::make_unique<Win32PrintHost>();
}
}  // namespace nv::print
#else
namespace nv::print {
std::unique_ptr<hybrid::PrintProvider> make_windows_host(NvDirectEventSink) {
  return std::make_unique<PrintUnavailable>();
}
}  // namespace nv::print
#endif
