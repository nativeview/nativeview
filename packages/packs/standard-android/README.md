# Standard Android pack

`nv build -t android --shell compose` uses `NvHostActivity` from `io.github.nativeview:nativeview-standard-android`. The activity loads the bundled app, registers Android services before the first surface starts, and forwards chooser results and configuration changes. It also supports hot reload and `nv pair`.

## Sharing and playback

Resolve the clients from the active Rust view with `use_direct_host()`.

- Call `DirectShareClient` with a `SharePayload` containing text, a URL, `content://` URIs, or absolute paths to regular files staged under `cacheDir/nv_share/` in `file_paths`. The standard Compose pack maps staged files through `NvShareFileProvider` with read-only grants and rejects arbitrary paths and `file://` attachments. See the [share example](../../modules/share/example/src/actions.rs).
- Create a session with `DirectVideoClient::create_session`, then bind its ID to the node with `tx.edit::<VideoPlayer>(node).session_id(id)`. For local media, use an encoded URL such as `file:///data/user/0/com.example.app/files/My%20clip.mp4` pointing to an app-readable file. Close the session when playback is no longer needed. See the [video example](../../modules/video/example/src/app.rs).

When embedding a custom Compose surface, acquire `NvAndroidDirectHosts.acquireForActivity(this)` during `onCreate`. Use `lease.hosts.composeRegistry()` for each surface so its video views use the registered player. Forward share results to `lease.hosts.share.onActivityResult` and pass unhandled results to the superclass. Close the lease after all of the activity's runtime surfaces have closed.

## JVM tests

Run from the repository root with an Android SDK installed.

```bash
./scripts/test-android.sh :nativeview-standard-android:testDebugUnitTest :nativeview-video-compose:testDebugUnitTest
```
