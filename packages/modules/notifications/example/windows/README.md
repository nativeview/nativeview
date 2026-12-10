# Windows Notifications Showcase

A Win32 window that drives `nv::notifications::windows::WindowsNotificationsHost` directly from C++.

It starts in balloon mode (`Shell_NotifyIconW`), which needs no registration. **Register toasts**
calls `configureToasts` with the showcase's AppUserModelID (`NativeView.NotificationsShowcase`) and
activator CLSID. After that, the buttons send WinRT toasts:

| Button | What it shows |
| :--- | :--- |
| Simple | Title and body. Each press uses a new id. |
| Actions + reply | Subtitle, an inline reply box with **Send**, **Open**, and a red **Delete** button. |
| Schedule in 10 s | One-shot schedule. **List pending** shows it until it fires. |
| Hero image | Uses `C:\Windows\Web\Screen\img100.jpg` as a `file://` hero image. |
| Cancel message / Cancel all | Remove from Action Center and from the schedule. |
| Badge +1 / Clear badge | Packaged (MSIX) builds only; unpackaged builds log error `-2` (unsupported). |
| Register WNS | Packaged builds only; logs the channel URI. |

Clicks, button presses, replies, and dismissals are polled every 250 ms and logged with whether
they brought the app to the foreground, for example
`event: replied id=message-1 action=reply index=0 reply="On my way" url=nvshowcase://inbox source=windows-showcase background`.

After **Register WNS**, raw notifications sent to the channel URI are logged too. A JSON object
payload such as `{"id":"order-7","title":"Order shipped","url":"nvshowcase://orders/7","data":{"order":"7"}}`
logs `push id=order-7 title="Order shipped" url=nvshowcase://orders/7 order=7`; any other payload
is logged as a silent message with the text as its body.

## Build

Run `cargo xtask codegen abi` once from the repository root, then build with MSVC:

```powershell
cmake -S packages/modules/notifications/example/windows -B build/notifications-windows
cmake --build build/notifications-windows --config Debug
build/notifications-windows/Debug/notifications_windows_showcase.exe
```

Or cross-compile with MinGW-w64 from macOS or Linux:

```bash
cmake -S packages/modules/notifications/example/windows -B build/notifications-windows-mingw -G Ninja \
  -DCMAKE_TOOLCHAIN_FILE=$PWD/cxx/cmake/toolchains/mingw-w64-x86_64.cmake
cmake --build build/notifications-windows-mingw
```

## Command-line modes

```powershell
notifications_windows_showcase.exe --self-test   # headless checks in balloon mode; writes no registry keys
notifications_windows_showcase.exe --unregister  # deletes the showcase's toast registration
```

`--self-test` checks the balloon-mode capabilities and permission, the shared policy limits, that
scheduling, badges, channels, and WNS report unsupported, that invalid toast configurations are
rejected, and that showing, listing, and cancelling a balloon works. It also runs as the
`notifications_windows_self_test` CTest.

Clicking a showcase toast in Action Center after the window was closed relaunches the executable
with `-Embedding`. The showcase registers toasts at startup and logs the activation.
