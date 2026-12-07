# nativeview_button_flutter

Flutter component leaf for NativeView's `nv.button` primitive.

Provides:
- `NvButtonFlutterOverlay`: interactive `NvTableOverlay` mounting Material `FilledButton`,
  `FilledButton.tonal`, `OutlinedButton`, and `TextButton` widgets with `CircularProgressIndicator`
  loading state and `RuntimeEvent.press` dispatch.
- `NvButtonTablePainter`: headless / non-overlay `NvTablePainter` canvas fallback matching
  `nativeview-button-skia`.
