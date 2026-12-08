# `nativeview-share-web`

Browser leaf of `nativeview-share` bridging `ShareSpec` onto the Web Share API (`navigator.share` and `navigator.canShare`).

## Behavior

- `can_share()` returns `true` when `navigator.share` is available (and `navigator.canShare` accepts text when present) and `false` otherwise.
- `share(payload)` forwards `{ title, text, url }` to `navigator.share(...)`.
- `AbortError` maps to `Ok(ShareResult { outcome: ShareOutcome::Dismissed, activity_type: None })`.
- `NotAllowedError` maps to `Err(NvModStatus::PermissionDenied)`.
- Non-empty `file_paths` returns `Err(NvModStatus::Unsupported)` because browser contexts cannot read arbitrary local file paths.
- On non-`wasm32` targets, `WebShare` aliases `nativeview_share::MemoryShare` so cross-platform hosts compile against one type.
