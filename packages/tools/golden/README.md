# `nativeview-golden`

Renderer-agnostic golden pixel diffing, used from `[dev-dependencies]` only.

- Inputs are borrowed straight-alpha `RgbaView`s (`width`, `height`, `stride`, bytes), so Skia
  CPU/GPU readbacks, host screenshots and decoded PNGs compare the same way.
- `diff_rgba`: strict L∞ or perceptual YIQ ΔE with a 3×3 anti-aliasing detector and `MaskRegion`
  exclusion; zero heap allocations on the comparison path.
- `assert_golden!("name", image.view(), config)` compares against
  `<crate>/tests/goldens/name.png`. `NV_UPDATE_GOLDENS=1` blesses locally and is refused under
  `CI`; a within-tolerance re-bless keeps the reference bytes.
- Failure artifacts (`.expected.png`, `.actual.png`, `.diff.png`) go only to
  `GoldenArtifactDir` (temp dir or `<workspace>/target/`), never into tracked trees
  (`[INV:golden-artifacts-out-of-tree]`).

```rust
use nativeview_golden::{GoldenDiffConfig, RgbaImage, diff_rgba};

let expected = RgbaImage::new(4, 4, [15, 23, 42, 255]);
let mut actual = expected.clone();
actual.set_pixel(1, 2, [255, 0, 0, 255]);
let report = diff_rgba(expected.view(), actual.view(), &GoldenDiffConfig::strict(), None).unwrap();
assert_eq!((report.passed, report.mismatched_pixels), (false, 1));
```
