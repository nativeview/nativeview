#include <nv/updater/UpdaterHybridSpec.generated.hpp>

#include <iostream>

// #region quickstart
void run_update_cycle(const nv::hybrid::UpdaterClient& updater) {
  // Confirm the current release booted cleanly.
  (void)updater.mark_healthy();

  nv::hybrid::UpdateCheckOptions options{};
  options.channel = "stable";
  options.force = false;
  options.includeOta = true;
  options.includeNative = true;
  options.allowPrerelease = false;

  updater.check(options, [&updater](auto result) {
    if (!result.has_value() || !result->has_value()) return;
    const auto update_id = (*result)->updateId;

    updater.download(update_id, [&updater, update_id](auto staged) {
      if (!staged.has_value()) return;
      updater.apply(update_id, nv::hybrid::ApplyMode::OnNextRestart, [](auto) {});
    });
  });
}
// #endregion quickstart

// #region events
auto watch_update_events(const nv::hybrid::UpdaterClient& updater) {
  return updater.on_update_progress([](const auto& item) {
    std::cout << "Downloading " << item.progress.updateId << ": "
              << item.progress.bytesDownloaded << " bytes\n";
  });
}
// #endregion events
