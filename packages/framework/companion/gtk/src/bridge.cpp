#include <nv/companion/gtk/bridge.hpp>

#include <cstdlib>
#include <utility>

namespace nv::companion::gtk {

namespace {

constexpr std::string_view kAppDirName = "nativeview-companion";

[[nodiscard]] std::string read_env(const char* name) {
  if (name == nullptr || name[0] == '\0') return {};
  const char* val = std::getenv(name);
  return (val != nullptr && val[0] != '\0') ? std::string(val) : std::string{};
}

[[nodiscard]] std::string join_posix_path(std::string_view base, std::string_view suffix) {
  const std::string_view clean = nv::companion::detail::strip_trailing_separators(base);
  if (clean.empty()) return std::string(suffix);
  std::string out;
  out.reserve(clean.size() + 1u + suffix.size());
  out.append(clean);
  if (out.back() != '/') out.push_back('/');
  out.append(suffix);
  return out;
}

#if defined(NV_COMPANION_WITH_GTK4) || defined(NV_COMPANION_WITH_GTK4_ACTIONS)
struct GuardedCtx {
  Bridge* bridge = nullptr;
  std::shared_ptr<std::atomic<bool>> alive;
};

void delete_guarded_ctx(gpointer p) { delete static_cast<GuardedCtx*>(p); }
void delete_guarded_ctx_closure(gpointer p, GClosure*) { delete_guarded_ctx(p); }
#endif

}  // namespace

std::string resolve_data_root(
    std::string_view xdg_data_home_override,
    std::string_view home_override) {
  if (!xdg_data_home_override.empty()) {
    return join_posix_path(xdg_data_home_override, kAppDirName);
  }
  if (!home_override.empty()) {
    return join_posix_path(join_posix_path(home_override, ".local/share"), kAppDirName);
  }
  if (std::string env_override = read_env("NV_COMPANION_DATA_ROOT"); !env_override.empty()) {
    return env_override;
  }
  if (std::string xdg = read_env("XDG_DATA_HOME"); !xdg.empty()) {
    return join_posix_path(xdg, kAppDirName);
  }
  if (std::string home = read_env("HOME"); !home.empty()) {
    return join_posix_path(join_posix_path(home, ".local/share"), kAppDirName);
  }
  return {};
}

std::string resolve_cache_root(
    std::string_view xdg_cache_home_override,
    std::string_view home_override) {
  if (!xdg_cache_home_override.empty()) {
    return join_posix_path(xdg_cache_home_override, kAppDirName);
  }
  if (!home_override.empty()) {
    return join_posix_path(join_posix_path(home_override, ".cache"), kAppDirName);
  }
  if (std::string xdg = read_env("XDG_CACHE_HOME"); !xdg.empty()) {
    return join_posix_path(xdg, kAppDirName);
  }
  if (std::string home = read_env("HOME"); !home.empty()) {
    return join_posix_path(join_posix_path(home, ".cache"), kAppDirName);
  }
  return {};
}

std::optional<CompanionAction> action_for_name(std::string_view action_name) noexcept {
  if (const auto stripped = nv::companion::detail::strip_ascii_prefix(action_name, "app.");
      stripped.has_value()) {
    action_name = *stripped;
  }
  if (action_name == kActionDevSheet) return CompanionAction::DevSheet;
  if (action_name == kActionReload) return CompanionAction::Reload;
  if (action_name == kActionReturnHome) return CompanionAction::ReturnHome;
  return std::nullopt;
}

std::optional<std::string> select_initial_uri(
    std::string_view launch_url, std::string_view pair_uri, bool allow_local_dev) {
  const std::string_view trimmed_launch = nv::companion::detail::trim_ascii_ws(launch_url);
  if (!trimmed_launch.empty() && is_routable_uri(trimmed_launch, allow_local_dev)) {
    return std::string(trimmed_launch);
  }
  const std::string_view trimmed_pair = nv::companion::detail::trim_ascii_ws(pair_uri);
  if (!trimmed_pair.empty() && is_routable_uri(trimmed_pair, allow_local_dev)) {
    return std::string(trimmed_pair);
  }
  return std::nullopt;
}

Bridge::Bridge(BridgeConfig config)
    : config_(std::move(config)),
      allow_local_dev_(resolve_allow_local_dev(config_.allow_local_dev, read_env)) {}

Bridge::~Bridge() noexcept { shutdown(); }

bool Bridge::initialize(NvRuntimeHandle primary_runtime, std::string* out_error) {
  if (primary_runtime == nullptr) {
    if (out_error != nullptr) *out_error = "null primary NvRuntimeHandle";
    return false;
  }
  // Preserve any pre-activate URIs queued via `GApplication::open`.
  std::vector<std::string> pre_queued;
  {
    std::lock_guard<std::mutex> lock(pending_mu_);
    pre_queued.swap(pending_uris_);
  }
  shutdown();
  alive_ = std::make_shared<std::atomic<bool>>(true);
  data_root_ = config_.data_root_override.empty() ? resolve_data_root() : config_.data_root_override;
  auto created = Session::create(data_root_, allow_local_dev_, out_error);
  if (!created) return false;
  if (!created->attach_primary(primary_runtime, out_error)) return false;
  session_ = std::move(*created);
  if (!pre_queued.empty()) {
    std::lock_guard<std::mutex> lock(pending_mu_);
    pending_uris_.insert(pending_uris_.end(), pre_queued.begin(), pre_queued.end());
  }
  return true;
}

void Bridge::shutdown() noexcept {
  if (alive_) alive_->store(false, std::memory_order_release);
  session_.set_wake_callback(nullptr, nullptr);
  {
    std::lock_guard<std::mutex> lock(wake_mu_);
    wake_fn_ = nullptr;
  }
#if defined(NV_COMPANION_WITH_GTK4) || defined(NV_COMPANION_WITH_GTK4_ACTIONS)
  if (poll_timer_id_ != 0u) {
    if (g_main_context_find_source_by_id(nullptr, poll_timer_id_) != nullptr) {
      g_source_remove(poll_timer_id_);
    }
    poll_timer_id_ = 0u;
  }
  if (has_app_ref_) {
    if (auto* app = static_cast<GtkApplication*>(g_weak_ref_get(&app_ref_)); app != nullptr) {
      const char* empty_accels[] = {nullptr};
      gtk_application_set_accels_for_action(app, "app.companion-dev-sheet", empty_accels);
      if (g_application_get_is_registered(G_APPLICATION(app))) {
        gtk_application_set_menubar(app, nullptr);
      }
      g_action_map_remove_action(G_ACTION_MAP(app), kActionDevSheet);
      g_action_map_remove_action(G_ACTION_MAP(app), kActionReload);
      g_action_map_remove_action(G_ACTION_MAP(app), kActionReturnHome);
      g_object_unref(app);
    }
    g_weak_ref_clear(&app_ref_);
    has_app_ref_ = false;
  }
  remove_menu_bar_widget();
  if (menu_model_ != nullptr) {
    g_object_unref(menu_model_);
    menu_model_ = nullptr;
  }
#endif
  close_dev_sheet();
#if defined(NV_COMPANION_WITH_GTK4)
  wm_ = nullptr;
#endif
  {
    std::lock_guard<std::mutex> lock(pending_mu_);
    pending_uris_.clear();
  }
  session_.reset();
}

bool Bridge::route_uri(std::string_view uri, std::string* out_error) {
  if (!session_.valid()) {
    if (out_error != nullptr) *out_error = "Companion bridge not initialized";
    return false;
  }
  const std::string_view trimmed = nv::companion::detail::trim_ascii_ws(uri);
  if (!is_routable_uri(trimmed, allow_local_dev_)) {
    if (out_error != nullptr) *out_error = "unsupported Companion URI scheme";
    return false;
  }
  return session_.open_url(trimmed, out_error);
}

size_t Bridge::route_or_enqueue_uris(
    std::span<const std::string_view> uris, std::string* out_error) {
  size_t count = 0u;
  for (std::string_view raw : uris) {
    const std::string_view trimmed = nv::companion::detail::trim_ascii_ws(raw);
    if (!is_routable_uri(trimmed, allow_local_dev_)) continue;
    if (session_.valid()) {
      if (route_uri(trimmed, out_error)) ++count;
    } else if (enqueue_uri(trimmed)) {
      ++count;
    }
  }
  return count;
}

bool Bridge::enqueue_uri(std::string_view uri) {
  const std::string_view trimmed = nv::companion::detail::trim_ascii_ws(uri);
  if (!is_routable_uri(trimmed, allow_local_dev_)) return false;
  {
    std::lock_guard<std::mutex> lock(pending_mu_);
    pending_uris_.emplace_back(trimmed);
  }
  VoidFn wake;
  {
    std::lock_guard<std::mutex> lock(wake_mu_);
    wake = wake_fn_;
  }
  if (wake) wake();
  return true;
}

size_t Bridge::pending_uri_count() const {
  std::lock_guard<std::mutex> lock(pending_mu_);
  return pending_uris_.size();
}

int32_t Bridge::poll(std::string* out_error) {
  if (!session_.valid()) {
    if (out_error != nullptr) *out_error = "Companion bridge not initialized";
    return NV_RUNTIME_INVALID_ARG;
  }
  std::vector<std::string> queued;
  {
    std::lock_guard<std::mutex> lock(pending_mu_);
    queued.swap(pending_uris_);
  }
  int32_t handled = 0;
  std::string first_error;
  for (const auto& uri : queued) {
    std::string err;
    if (route_uri(uri, &err)) {
      ++handled;
    } else if (first_error.empty()) {
      first_error = std::move(err);
    }
  }
  std::string poll_err;
  const int32_t polled = session_.poll(&poll_err);
  if (polled < 0) {
    if (out_error != nullptr) *out_error = !poll_err.empty() ? poll_err : first_error;
    return polled;
  }
  if (!first_error.empty() && out_error != nullptr) *out_error = first_error;
  return handled + polled;
}

bool Bridge::handle_action(CompanionAction action, std::string* out_error) {
  switch (action) {
    case CompanionAction::DevSheet:
      return toggle_dev_sheet(out_error);
    case CompanionAction::Reload:
      return session_.valid() ? session_.reload(out_error) : false;
    case CompanionAction::ReturnHome:
      return session_.valid() ? session_.go_home(out_error) : false;
  }
  return false;
}

bool Bridge::handle_action_name(std::string_view action_name, std::string* out_error) {
  const auto action = action_for_name(action_name);
  if (!action.has_value()) return false;
  return handle_action(*action, out_error);
}

bool Bridge::attach_dev_sheet_runtime(NvRuntimeHandle dev_sheet_runtime, std::string* out_error) {
  if (!session_.valid()) {
    if (out_error != nullptr) *out_error = "Companion bridge not initialized";
    return false;
  }
  if (!session_.attach_dev_sheet(dev_sheet_runtime, out_error)) return false;
  dev_sheet_open_ = (dev_sheet_runtime != nullptr);
  return true;
}

bool Bridge::detach_dev_sheet_runtime(std::string* out_error) {
  dev_sheet_open_ = false;
  if (!session_.valid()) return true;
  return session_.detach_dev_sheet(out_error);
}

void Bridge::set_dev_sheet_factory(OpenDevSheetFn open_fn, VoidFn close_fn, VoidFn focus_fn) {
  open_dev_sheet_fn_ = std::move(open_fn);
  close_dev_sheet_fn_ = std::move(close_fn);
  focus_dev_sheet_fn_ = std::move(focus_fn);
}

void Bridge::on_session_wake(void* user_data) noexcept {
  auto* self = static_cast<Bridge*>(user_data);
  if (self == nullptr) return;
  VoidFn wake;
  {
    std::lock_guard<std::mutex> lock(self->wake_mu_);
    wake = self->wake_fn_;
  }
  if (wake) wake();
}

void Bridge::set_wake_callback(VoidFn wake_fn) {
  const bool has_cb = static_cast<bool>(wake_fn);
  {
    std::lock_guard<std::mutex> lock(wake_mu_);
    wake_fn_ = std::move(wake_fn);
  }
  if (session_.valid()) {
    session_.set_wake_callback(has_cb ? &Bridge::on_session_wake : nullptr, has_cb ? this : nullptr);
  }
}

bool Bridge::open_dev_sheet(std::string* out_error) {
  if (!session_.valid()) {
    if (out_error != nullptr) *out_error = "Companion bridge not initialized";
    return false;
  }
  if (dev_sheet_open_) {
    if (focus_dev_sheet_fn_) focus_dev_sheet_fn_();
    return true;
  }
  if (!open_dev_sheet_fn_) {
    if (out_error != nullptr) *out_error = "no Dev Sheet window factory registered";
    return false;
  }
  NvRuntimeHandle handle = open_dev_sheet_fn_();
  if (handle == nullptr) {
    if (out_error != nullptr) *out_error = "failed to create Dev Sheet surface";
    return false;
  }
  if (!attach_dev_sheet_runtime(handle, out_error)) {
    if (close_dev_sheet_fn_) close_dev_sheet_fn_();
    return false;
  }
  return true;
}

void Bridge::close_dev_sheet() {
  const bool was_open = dev_sheet_open_;
  dev_sheet_open_ = false;
  if (session_.valid()) (void)session_.detach_dev_sheet();
  if (was_open && close_dev_sheet_fn_) close_dev_sheet_fn_();
}

bool Bridge::toggle_dev_sheet(std::string* out_error) {
  if (dev_sheet_open_) {
    close_dev_sheet();
    return true;
  }
  return open_dev_sheet(out_error);
}

void Bridge::notify_dev_sheet_closed() noexcept {
  dev_sheet_open_ = false;
  if (session_.valid()) (void)session_.detach_dev_sheet();
}

#if defined(NV_COMPANION_WITH_GTK4) || defined(NV_COMPANION_WITH_GTK4_ACTIONS)

void Bridge::remove_menu_bar_widget() noexcept {
  if (!has_menu_bar_ref_) return;
  if (auto* bar = static_cast<GtkWidget*>(g_weak_ref_get(&menu_bar_ref_)); bar != nullptr) {
    if (GTK_IS_WIDGET(bar)) {
      if (GtkWidget* parent = gtk_widget_get_parent(bar);
          parent != nullptr && GTK_IS_BOX(parent)) {
        gtk_box_remove(GTK_BOX(parent), bar);
      }
    }
    g_object_unref(bar);
  }
  g_weak_ref_clear(&menu_bar_ref_);
  has_menu_bar_ref_ = false;
}

void Bridge::on_action_dev_sheet(GSimpleAction*, GVariant*, gpointer user_data) {
  auto* ctx = static_cast<GuardedCtx*>(user_data);
  if (ctx == nullptr || ctx->bridge == nullptr || !ctx->alive ||
      !ctx->alive->load(std::memory_order_acquire)) {
    return;
  }
  (void)ctx->bridge->handle_action(CompanionAction::DevSheet);
}

void Bridge::on_action_reload(GSimpleAction*, GVariant*, gpointer user_data) {
  auto* ctx = static_cast<GuardedCtx*>(user_data);
  if (ctx == nullptr || ctx->bridge == nullptr || !ctx->alive) return;
  const auto alive = ctx->alive;
  Bridge* const bridge = ctx->bridge;
  if (!alive->load(std::memory_order_acquire)) return;
  (void)bridge->handle_action(CompanionAction::Reload);
#if defined(NV_COMPANION_WITH_GTK4)
  if (alive->load(std::memory_order_acquire)) {
    if (auto* host = bridge->primary_host(); host != nullptr) (void)host->pump();
  }
#endif
}

void Bridge::on_action_return_home(GSimpleAction*, GVariant*, gpointer user_data) {
  auto* ctx = static_cast<GuardedCtx*>(user_data);
  if (ctx == nullptr || ctx->bridge == nullptr || !ctx->alive) return;
  const auto alive = ctx->alive;
  Bridge* const bridge = ctx->bridge;
  if (!alive->load(std::memory_order_acquire)) return;
  (void)bridge->handle_action(CompanionAction::ReturnHome);
#if defined(NV_COMPANION_WITH_GTK4)
  if (alive->load(std::memory_order_acquire)) {
    if (auto* host = bridge->primary_host(); host != nullptr) (void)host->pump();
  }
#endif
}

gboolean Bridge::on_poll_timeout(gpointer user_data) {
  auto* ctx = static_cast<GuardedCtx*>(user_data);
  if (ctx == nullptr || ctx->bridge == nullptr || !ctx->alive) return G_SOURCE_REMOVE;
  const auto alive = ctx->alive;
  Bridge* const bridge = ctx->bridge;
  if (!alive->load(std::memory_order_acquire)) return G_SOURCE_REMOVE;
  if (!bridge->session_.valid()) {
    bridge->poll_timer_id_ = 0u;
    return G_SOURCE_REMOVE;
  }
  const int32_t processed = bridge->poll();
  if (!alive->load(std::memory_order_acquire)) return G_SOURCE_REMOVE;
#if defined(NV_COMPANION_WITH_GTK4)
  if (processed > 0) {
    if (auto* host = bridge->primary_host(); host != nullptr) (void)host->pump();
  }
#else
  (void)processed;
#endif
  return G_SOURCE_CONTINUE;
}

void Bridge::handle_gapplication_open(GFile** files, gint n_files) {
  if (files == nullptr || n_files <= 0) return;
  for (gint i = 0; i < n_files; ++i) {
    if (files[i] == nullptr) continue;
    char* uri = g_file_get_uri(files[i]);
    if (uri == nullptr) continue;
    const std::string_view sv(uri);
    if (is_routable_uri(sv, allow_local_dev_)) {
      if (session_.valid()) {
        (void)route_uri(sv);
#if defined(NV_COMPANION_WITH_GTK4)
        if (auto* host = primary_host(); host != nullptr) (void)host->pump();
        if (wm_ != nullptr) {
          if (GtkWindow* w = wm_->window_for_surface(1u); w != nullptr) gtk_window_present(w);
        }
#endif
      } else {
        (void)enqueue_uri(sv);
      }
    }
    g_free(uri);
  }
}

void Bridge::install_menu_and_actions(GtkApplication* app, GtkWidget* root_box) {
  if (app == nullptr) return;
  if (has_app_ref_) {
    g_weak_ref_set(&app_ref_, app);
  } else {
    g_weak_ref_init(&app_ref_, app);
    has_app_ref_ = true;
  }

  const auto add_action = [&](const char* name, GCallback cb) {
    GSimpleAction* act = g_simple_action_new(name, nullptr);
    g_signal_connect_data(
        act,
        "activate",
        cb,
        new GuardedCtx{this, alive_},
        &delete_guarded_ctx_closure,
        static_cast<GConnectFlags>(0));
    g_action_map_add_action(G_ACTION_MAP(app), G_ACTION(act));
    g_object_unref(act);
  };
  add_action(kActionDevSheet, G_CALLBACK(&Bridge::on_action_dev_sheet));
  add_action(kActionReload, G_CALLBACK(&Bridge::on_action_reload));
  add_action(kActionReturnHome, G_CALLBACK(&Bridge::on_action_return_home));

  const char* dev_sheet_accels[] = {kDevSheetAccel, nullptr};
  gtk_application_set_accels_for_action(app, "app.companion-dev-sheet", dev_sheet_accels);

  if (menu_model_ != nullptr) {
    g_object_unref(menu_model_);
    menu_model_ = nullptr;
  }
  GMenu* root_menu = g_menu_new();
  GMenu* companion_menu = g_menu_new();
  g_menu_append(companion_menu, "Dev Sheet", "app.companion-dev-sheet");
  g_menu_append(companion_menu, "Reload", "app.companion-reload");
  g_menu_append(companion_menu, "Return Home", "app.companion-home");
  g_menu_append_submenu(root_menu, "Companion", G_MENU_MODEL(companion_menu));
  g_object_unref(companion_menu);
  menu_model_ = G_MENU_MODEL(root_menu);
  if (g_application_get_is_registered(G_APPLICATION(app))) {
    gtk_application_set_menubar(app, menu_model_);
  }

  remove_menu_bar_widget();
  if (root_box != nullptr && GTK_IS_BOX(root_box)) {
    GtkWidget* bar = gtk_popover_menu_bar_new_from_model(menu_model_);
    gtk_box_prepend(GTK_BOX(root_box), bar);
    g_weak_ref_init(&menu_bar_ref_, bar);
    has_menu_bar_ref_ = true;
  }
}

#endif  // defined(NV_COMPANION_WITH_GTK4) || defined(NV_COMPANION_WITH_GTK4_ACTIONS)

#if defined(NV_COMPANION_WITH_GTK4)

nv::gtk::NvGtkHost* Bridge::primary_host() noexcept {
  return wm_ != nullptr ? wm_->host_for_surface(1u) : nullptr;
}

void Bridge::on_dev_sheet_destroy(GtkWidget*, gpointer user_data) {
  auto* ctx = static_cast<GuardedCtx*>(user_data);
  if (ctx != nullptr && ctx->alive->load(std::memory_order_acquire) && ctx->bridge != nullptr) {
    ctx->bridge->notify_dev_sheet_closed();
  }
}

bool Bridge::attach_to_shell(
    GtkApplication* app,
    nv::gtk::NvGtkWindowManager& wm,
    nv::gtk::NvGtkHost& primary_host,
    const nv::host::LaunchOptions& opts) {
  if (!initialize(primary_host.session().runtime().handle())) return false;
  wm_ = &wm;
  (void)wm.set_title(1u, "Native View Companion");
  install_menu_and_actions(app, wm.root_box_for_surface(1u));

  set_dev_sheet_factory(
      [this, app]() -> NvRuntimeHandle {
        if (wm_ == nullptr) return nullptr;
        nv::gtk::GtkWindowSpec spec{};
        spec.surface_id = kDevSheetSurfaceId;
        spec.title = "Native View Dev Sheet";
        spec.width = config_.dev_sheet_width;
        spec.height = config_.dev_sheet_height;
        spec.parent_surface_id = 1u;
        spec.cascade_close = true;
        nv::gtk::NvGtkHost* sheet_host = wm_->open_window(spec, app, false, true);
        if (sheet_host == nullptr) return nullptr;
        if (GtkWindow* sheet_win = wm_->window_for_surface(kDevSheetSurfaceId);
            sheet_win != nullptr) {
          g_signal_connect_data(
              sheet_win,
              "destroy",
              G_CALLBACK(&Bridge::on_dev_sheet_destroy),
              new GuardedCtx{this, alive_},
              &delete_guarded_ctx_closure,
              static_cast<GConnectFlags>(0));
          gtk_window_present(sheet_win);
        }
        return sheet_host->session().runtime().handle();
      },
      [this]() {
        if (wm_ != nullptr) (void)wm_->close_window(kDevSheetSurfaceId);
      },
      [this]() {
        if (wm_ != nullptr) (void)wm_->focus_window(kDevSheetSurfaceId, true);
      });

  poll_timer_id_ = g_timeout_add_full(
      G_PRIORITY_DEFAULT_IDLE,
      config_.poll_interval_ms,
      &Bridge::on_poll_timeout,
      new GuardedCtx{this, alive_},
      &delete_guarded_ctx);

  set_wake_callback([this, alive = alive_]() {
    g_idle_add_full(
        G_PRIORITY_DEFAULT_IDLE,
        [](gpointer p) -> gboolean {
          auto* ctx = static_cast<GuardedCtx*>(p);
          if (ctx == nullptr || ctx->bridge == nullptr || !ctx->alive) return G_SOURCE_REMOVE;
          const auto guard = ctx->alive;
          Bridge* const bridge = ctx->bridge;
          if (!guard->load(std::memory_order_acquire)) return G_SOURCE_REMOVE;
          const int32_t n = bridge->poll();
          if (n > 0 && guard->load(std::memory_order_acquire)) {
            if (auto* host = bridge->primary_host(); host != nullptr) (void)host->pump();
          }
          return G_SOURCE_REMOVE;
        },
        new GuardedCtx{this, alive},
        &delete_guarded_ctx);
  });

  // Avoid double-routing when `GApplication::open` already queued the launch URI before `activate`.
  if (pending_uri_count() == 0u) {
    if (const auto initial = select_initial_uri(opts.launch_url, opts.pair_uri, allow_local_dev_);
        initial.has_value()) {
      (void)route_uri(*initial);
    }
  }
  (void)poll();
  if (auto* host = this->primary_host(); host != nullptr) (void)host->pump();
  return true;
}

#endif  // defined(NV_COMPANION_WITH_GTK4)

}  // namespace nv::companion::gtk
