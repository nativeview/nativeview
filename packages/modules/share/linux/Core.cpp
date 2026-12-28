#include <nv/share/linux/host.h>
#include <nv/share/linux/core.h>
#include <nv/share/validation.h>

#if defined(__linux__)
#include <dirent.h>
#include <filesystem>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>
#endif
#include <cstring>
#include <memory>
#include <string>
#include <utility>

namespace nv::share::linux_host {

static_assert(NV_SHARE_LINUX_OK == NV_MOD_OK && NV_SHARE_LINUX_UNSUPPORTED == NV_MOD_UNSUPPORTED &&
              NV_SHARE_LINUX_PERMISSION_DENIED == NV_MOD_PERMISSION_DENIED &&
              NV_SHARE_LINUX_INVALID_ARG == NV_MOD_INVALID_ARG && NV_SHARE_LINUX_CANCELLED == NV_MOD_CANCELLED &&
              NV_SHARE_LINUX_IO_ERROR == NV_MOD_IO_ERROR && NV_SHARE_LINUX_INTERNAL_ERROR == NV_MOD_INTERNAL_ERROR);

namespace {

using nv::host::bytes_or_null;
using nv::host::throw_if_status_error;
using nv::share_detail::opt_sv;
using nv::share_detail::validate_payload_or_throw;

#if defined(__linux__)
// Prepare a private 0700 cache root and prune entries older than 24h so IPC-launched
// xdg-email/xdg-open recipients can open staged attachments after the CLI exits.
std::string prepare_linux_cache_root() {
  const char* xdg = std::getenv("XDG_CACHE_HOME");
  const char* home = std::getenv("HOME");
  const std::string fallback = "/tmp/nv-share-" + std::to_string(static_cast<unsigned long>(::getuid()));
  std::string root = (xdg && xdg[0] == '/') ? (std::string(xdg) + "/nv-share")
                   : (home && home[0] == '/') ? (std::string(home) + "/.cache/nv-share")
                   : fallback;
  std::error_code ec;
  std::filesystem::create_directories(root, ec);
  if (ec) { root = fallback; ec.clear(); std::filesystem::create_directories(root, ec); }
  (void)::chmod(root.c_str(), 0700);
  if (DIR* d = ::opendir(root.c_str())) {
    const time_t cutoff = ::time(nullptr) - 86400;
    for (struct dirent* e; (e = ::readdir(d)) != nullptr;) {
      if (std::strncmp(e->d_name, "nv-share-", 9) != 0) continue;
      std::string sub = root + "/" + e->d_name;
      struct stat st {};
      if (::lstat(sub.c_str(), &st) != 0 || !S_ISDIR(st.st_mode) || st.st_mtime >= cutoff) continue;
      if (DIR* sd = ::opendir(sub.c_str())) {
        for (struct dirent* f; (f = ::readdir(sd)) != nullptr;) {
          if (std::strcmp(f->d_name, ".") && std::strcmp(f->d_name, "..")) ::unlink((sub + "/" + f->d_name).c_str());
        }
        ::closedir(sd);
      }
      ::rmdir(sub.c_str());
    }
    ::closedir(d);
  }
  return root;
}
#endif

struct LinuxShareCallbackState {
  uint64_t request_id = 0u;
  std::shared_ptr<nv::share_detail::StagedFile> staged;
  std::shared_ptr<nv::host::CancelTracker> tracker;
  std::shared_ptr<std::atomic<bool>> cancelled;
  std::function<void(int32_t, nv::hybrid::ShareResult)> on_done;
};

void on_linux_share_done(void* ctx, int32_t status, uint8_t outcome_raw,
                         const uint8_t* activity_type, size_t activity_type_len) {
  if (ctx == nullptr) return;
  std::unique_ptr<LinuxShareCallbackState> state(static_cast<LinuxShareCallbackState*>(ctx));
  if (status == NV_MOD_OK && state->staged && activity_type && activity_type_len >= 4u &&
      std::memcmp(activity_type, "xdg-", 4u) == 0) {
    state->staged->keep = true;
  }
  if (state->tracker->finish_and_check_suppressed(state->request_id, state->cancelled)) return;
  nv::hybrid::ShareResult result{};
  result.outcome = nv::hybrid::is_valid_ShareOutcome(outcome_raw)
                       ? static_cast<nv::hybrid::ShareOutcome>(outcome_raw)
                       : nv::hybrid::ShareOutcome::Dismissed;
  if (activity_type && activity_type_len) {
    const size_t capped = nv_share_utf8_truncate_len(activity_type, activity_type_len, NV_MAX_SHARE_ACTIVITY_TYPE_BYTES);
    if (capped) result.activityType.emplace(reinterpret_cast<const char*>(activity_type), capped);
  }
  try { if (state->on_done) state->on_done(status, std::move(result)); } catch (...) {}
}

}  // namespace

LinuxShareHost::LinuxShareHost() : cancel_tracker_(std::make_shared<nv::host::CancelTracker>()) { raw_ = nv_share_linux_create(); }
LinuxShareHost::~LinuxShareHost() { cancel_tracker_->mark_destroyed(); if (raw_) { nv_share_linux_destroy(raw_); raw_ = nullptr; } }
bool LinuxShareHost::canShare(NvSurfaceToken) { uint8_t can = 0u; throw_if_status_error(nv_share_linux_can_share(raw_, &can), "Linux share can_share failed"); return can != 0u; }

void LinuxShareHost::share(NvSurfaceToken /*surface*/, uint64_t request_id,
                           const nv::hybrid::SharePayload& payload,
                           std::function<void(int32_t, nv::hybrid::ShareResult)> on_done) {
  auto flag = cancel_tracker_->register_or_suppress(request_id);
  if (!flag) return;
  nv::share_detail::FileSlicePack files{};
  try {
#if defined(__linux__)
    const std::string cache_root = payload.attachment ? prepare_linux_cache_root() : std::string{};
    files = validate_payload_or_throw(payload, cache_root.empty() ? nullptr : cache_root.c_str());
#else
    files = validate_payload_or_throw(payload);
#endif
  } catch (const nv::host::DirectError& err) {
    if (!cancel_tracker_->finish_and_check_suppressed(request_id, flag) && on_done) on_done(err.code(), {});
    return;
  }

  const auto title = opt_sv(payload.title), text = opt_sv(payload.text);
  const auto url = opt_sv(payload.url), subject = opt_sv(payload.subject);
  NvShareLinuxPayload c_payload{
      bytes_or_null(title), title.size(), bytes_or_null(text), text.size(),
      bytes_or_null(url), url.size(), bytes_or_null(subject), subject.size(),
      files.count ? files.ptrs.data() : nullptr, files.count ? files.lens.data() : nullptr, files.count};

  auto state = std::make_unique<LinuxShareCallbackState>(
      LinuxShareCallbackState{request_id, std::move(files.staged), cancel_tracker_, std::move(flag), std::move(on_done)});
  nv_share_linux_share(raw_, &c_payload, &on_linux_share_done, state.release());
}

void LinuxShareHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) { cancel_tracker_->cancel(request_id); }

namespace {
struct ShareLinuxAutoRegister {
  ShareLinuxAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::ShareProvider>(
        nv::hybrid::ShareClient::kServiceId, [] { return std::make_shared<LinuxShareHost>(); });
  }
};
const ShareLinuxAutoRegister g_share_linux_autoregister{};
}  // namespace

}  // namespace nv::share::linux_host

extern "C" void nv_share_linux_autoregister_anchor() noexcept {}
