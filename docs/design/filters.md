# Filters: `filter` and `backdrop-filter` on every host

Status: shipped on Web, Skia, UIKit, AppKit, SwiftUI, Android Views, Compose, Flutter, GTK 4, Qt Widgets and Windows Direct2D; open items in BACKLOG ("Filters follow-ups").

## Goal

`view.filters = [.gaussianBlur(30), .hueRotation(.pi)]` inside an animation block, on every host:
an ordered, animatable list of CSS filter functions for a node's own content (`filter`) and for the
pixels behind it (`backdrop-filter`), with CSS semantics (Filter Effects Module Level 1) so the Web
renders it natively and every other host draws the same pixels.

## Inventory (before this work)

| Where | What | Fate |
| :--- | :--- | :--- |
| `paint-effects` `DropShadow` (`nv.drop_shadow`) | one `drop-shadow()`; Web-only leaf | deleted → `Filter::DropShadow` in `Visual::filter` |
| `paint-effects` `BackdropFilter` (`nv.backdrop_filter`) | `blur()` + `saturate()`; Web-only leaf | deleted → `Visual::backdrop_filter` |
| `paint-effects/web` `filter:drop-shadow(` / `backdrop-filter:` emitters | CSS strings | deleted → web backend `css/filter.rs` |
| `chrono-archive` `wrap.rs` | reads `BackdropFilter`/`DropShadow` into SwiftUI `GraphicsFilter`s | migrated to `Visual` filter lists |
| `blur` module (`BlurSurface`, 12 leaves) | OS *material* (vibrancy, Mica/Acrylic, `UIBlurEffect`) + blur radius + tint | kept, see "Blur materials" |
| `svg/macros` `color_matrix.rs` | compile-time `feColorMatrix` → shadow tint extraction for Figma imports | kept (different job: proves a matrix is a tint, at build time) |
| `motion/web` keyframes `filter` | keyframe `blur` channel | migrated to the filter list (same CSS function writer) |
| `NvPublishOverride` | 196 bytes, 100 of them inline `border_shape` words | shrinks to 96 bytes; resources move to the generic resource override |

Nothing on Skia, Apple, Android, Compose, Flutter, GTK, Qt or Windows rendered `DropShadow` or
`BackdropFilter` before: both were Web-only tables.

## The root: three stages

Every CSS color filter function — `brightness`, `contrast`, `saturate`, `hue-rotate`, `grayscale`,
`sepia`, `invert`, `opacity` — is a 5×4 color matrix on unpremultiplied sRGB (the
`feColorMatrix` / `feComponentTransfer` equivalents in Filter Effects §13.1), and adjacent matrices
compose by multiplication. A filter list therefore lowers to a chain of three primitive stages:

| Stage | Parameters | Meaning |
| :--- | :--- | :--- |
| `Blur` | `sigma` (logical px) | Gaussian blur. Content filters use transparent edges; backdrop filters clamp edges. |
| `Matrix` | 20 floats, row-major 4 rows × 5 columns, bias column in `0..=1` units | `feColorMatrix` on unpremultiplied sRGB; output clamped to `0..=1`. |
| `DropShadow` | `dx`, `dy`, `sigma`, straight RGBA color | alpha silhouette, blurred, offset, tinted, drawn under the input. |

Hosts implement only these stages and their chaining. Spec matrices live once, in Rust.

Two more stages were added for die-cut sticker outlines and motion blur (not CSS functions):

| Stage | Parameters | Meaning |
| :--- | :--- | :--- |
| `Morphology` | `erode`, `rx`, `ry` | rectangular max (dilate) / min (erode), like `feMorphology` |
| `DirectionalBlur` | `sigma`, `angle_deg` | 1-D Gaussian along an angle |

and `DropShadow` carries a `spread` (silhouette dilate / erode before the blur). A sticker is a
white zero-offset, zero-blur shadow with a spread followed by a soft shadow.

### Folding and clamping

The spec clamps every primitive's result to `0..=1`. Folding `B·A` is exact only when `A` maps the
unit RGBA cube into itself (then no clamp happens between them). `ColorMatrix::preserves_unit_cube`
checks that per output row (`bias + Σ negative coefficients >= 0` and
`bias + Σ positive coefficients <= 1`). Lowering folds a matrix into the previous matrix stage only
when the previous one preserves the cube; otherwise it starts a new stage. `grayscale`, `sepia`,
`invert`, `opacity`, `brightness <= 1`, `contrast <= 1`, `saturate <= 1` fold; `brightness(2)`,
`saturate(3)` and most `hue-rotate`s do not, so `brightness(2) contrast(0.5)` keeps the intermediate
clamp like a browser does.

Identity matrices (`brightness(1)`, `hue-rotate(0)` …) and zero blurs / transparent shadows lower
to nothing, so an animation that settles on identity values costs nothing.

## Types (`nativeview_tables::filter`)

```rust
pub enum Filter {
    Blur(f32),                // CSS length = standard deviation
    Brightness(f32), Contrast(f32), Grayscale(f32), HueRotate(f32 /* deg */),
    Invert(f32), Opacity(f32), Saturate(f32), Sepia(f32),
    DropShadow { x: f32, y: f32, blur: f32 /* std deviation */, color: Rgba },
    Matrix(ColorMatrix),      // not CSS: an arbitrary 5x4 matrix
}
pub struct FilterList { len: u8, items: [Filter; FilterList::CAPACITY] } // CAPACITY = 8, Copy, no heap
pub struct FilterStages { len: u8, items: [FilterStage; 8] }            // lowered chain, Copy
```

`FilterList` is a bounded inline list (8 functions; CSS lists in practice have 1–4). `push` /
`upsert` past the capacity return `false` and drop the extra function.

Sanitizing (on construction and again on lowering, since springs extrapolate): non-finite values
become the function's identity; `blur`, `brightness`, `contrast`, `saturate` floor at `0`;
`grayscale`, `invert`, `opacity`, `sepia` clamp to `0..=1` (spec: "UAs must clamp the values to
1"); `hue-rotate` is not normalized (animations beyond 360° are allowed).

### Blur and shadow units

Both `blur()` and the third `drop-shadow()` length are a Gaussian **standard deviation** (Filter
Effects §13: "the standard deviation instead of blur radius"). Stages carry `sigma`; each host
converts to its own convention:

| Host | Blur API | Conversion |
| :--- | :--- | :--- |
| Web | CSS `blur()` / `drop-shadow()` | none (typed list emitted as CSS) |
| Skia | `image_filters::blur`, `drop_shadow` | none |
| Apple | `CAFilter gaussianBlur` / `CIGaussianBlur` `inputRadius` | `inputRadius = sigma` |
| Android / Compose | `RenderEffect.createBlurEffect(radius)` | `radius = (sigma - 0.5) / 0.57735` (Skia's radius→sigma inverse) |
| Flutter | `ImageFilter.blur(sigmaX)` | none |
| GTK | `gtk_snapshot_push_blur(radius)`, `GskShadow.radius` | `radius = 2 * sigma` |
| Qt | software Gaussian on the layer image | none |
| Direct2D | `CLSID_D2D1GaussianBlur` / `CLSID_D2D1Shadow` `StandardDeviation` | none |

## Storage and wire encoding

Two new `Visual` fields (core table; `filter` is a box property like `opacity` and
`box-shadow`, so no new table is needed and `[INV:core-tables-minimal-box-set]` is unchanged):

```rust
#[effect(paint)] pub filter: Res<FilterListRes>,
#[effect(paint)] pub backdrop_filter: Res<FilterListRes>,
```

`FilterListRes` (`nv.res.filter_list`) words:

```
[0] function count     [1] stage count     [2] word offset of the first stage     [3] material hint
functions: tag word + params (Blur..Sepia, HueRotate: 1 f32; DropShadow: x, y, blur, rgba; Matrix: 20 f32)
stages:    fixed stride of 22 words: [kind, f0..f19, rgba]
```

The typed functions are the single source (the Web emits them as CSS so browsers animate them).
The stages are the lowered form, computed in Rust when the resource is written (store intern or
per-frame override), so hosts read data, never re-derive matrices. Stage kinds and material hints
come from `abi_consts!` (`NV_FILTER_STAGE_*`, `NV_BLUR_MATERIAL_*`). The layout, bounds and rules are
`FILTER_LIST_RECORD`, from which every host's reader is generated. Hosts skip the functions, so only
Rust checks them. All 20 parameters of a stage are finite; the ones its kind does not use are `0`.

## Interpolation (Filter Effects §14.1)

`FilterList::interpolate(from, to, t) -> Option<FilterList>`:

1. Same length and same function type at every index: interpolate each pair.
2. Different lengths, and the shorter list's types match the longer list's prefix: pad the shorter
   list with the longer list's remaining functions at their *initial value for interpolation*,
   then interpolate pairwise. `none` (empty list) is the case of a zero-length prefix.
3. Otherwise `None`: discrete. Like a browser without `transition-behavior: allow-discrete`, the
   native transition does not start and the new list applies at once.

Pairs: numbers and lengths lerp linearly (hue angles too, no shortest-path wrap); `drop-shadow`
lerps offsets, deviation and the color (straight RGBA, like the existing color channels);
`Matrix` pairs lerp per element. Initial values: `blur(0)`, `brightness(1)`, `contrast(1)`,
`grayscale(0)`, `hue-rotate(0deg)`, `invert(0)`, `opacity(1)`, `saturate(1)`, `sepia(0)`,
`drop-shadow(0 0 0 transparent)`, identity matrix. `t` outside `0..=1` extrapolates (spring
overshoot); lowering sanitizes the result.

Authoring guidance (documented in the styling guide): lists animate when they keep the same
function order; toggling a function on and off animates when the "off" state keeps it at its
identity value (`blur(0)`, `saturate(1)`), or when it is the last function (padding).

## Styling API

- `TypedStyle::filter(FilterList)` / `backdrop_filter(FilterList)` set whole lists;
  `TypedStyle::blur(px)`, `brightness(x)`, `contrast(x)`, `grayscale(x)`, `hue_rotate(deg)`,
  `invert(x)`, `saturate(x)`, `sepia(x)`, `drop_shadow(x, y, blur, color)`,
  `filter_opacity(x)` and the `backdrop_*` equivalents upsert one function into the list at its
  Tailwind slot order (`blur, brightness, contrast, grayscale, hue-rotate, invert, saturate,
  sepia, drop-shadow`), so builder order does not matter and two states built from the same
  helpers line up pairwise.
- State rules (`hover` / `pressed` / `focus` / `@media` / `@container`) patch the resource field
  like `box_shadows`.
- `tw!`: `blur-{none,xs,sm,md,lg,xl,2xl,3xl}`, `blur-[<px>]`, `brightness-<n>`, `contrast-<n>`,
  `grayscale`, `grayscale-<n>`, `hue-rotate-<n>`, `-hue-rotate-<n>`, `invert`, `invert-<n>`,
  `saturate-<n>`, `sepia`, `sepia-<n>`, `drop-shadow-{none,xs,sm,md,lg,xl,2xl}`, `filter-none`,
  and `backdrop-` versions of each (+ `backdrop-opacity-<n>`), with Tailwind v4 values. A variant
  (`hover:grayscale`) lowers to the base filter utilities of the same `tw!` call plus the variant's,
  in slot order, which is what Tailwind's `--tw-*` variable composition produces.

## Motion

- `TransitionProperty::Filter` / `BackdropFilter`, `TypedStyle::transition_filter()`,
  `tw!("transition-filter")` (Tailwind's `transition-[filter]` equivalent); `transition-all`
  covers both.
- Native hosts: a `FilterAnim` channel per list (like `CornerAnim`): scalar progress `0 → 1`
  between two `FilterList`s through `FilterList::interpolate`; eased, timed or spring progress;
  retargeting mid-flight starts from the presented list; scrub/fraction drive the same progress.
  Keyframes get a `filter` track over the same interpolation.
- Web: native CSS `transition` on `filter` / `backdrop-filter` (`-webkit-` prefixed too), WAAPI
  keyframes write the same CSS function strings.

### Generic resource overrides (replaces the inline border-shape words)

A frame hook cannot create store resources, and the corner-shape step solved that by growing
`NvPublishOverride` by 100 bytes of inline `nv.res.box_shape` words. Filters would need two
346-word lists more. Instead, resource-valued channels become one generic mechanism:

- `ScenePublishOverrides::resources` (engine): `(node, table field, kind, words)` records over one
  reusable word arena. Hooks push encoded payloads; C tick hooks emit them through a new
  `NvEmitResourceOverrideFn(sink_ctx, node, field_key, kind, words, len)` callback; the WASM guest
  codec carries them as a second section.
- The runtime's `override_shapes.rs` becomes `override_resources.rs`: it validates each payload
  against the field's declared resource kind, publishes it under the reserved
  `ResourceId::PUBLISHED_GENERATION` (double-buffered per node and field, rewritten ids listed in
  `dirty_resources`) and patches the published row word.
- `NV_OVERRIDE_BORDER_SHAPE`, `border_shape_len` and `border_shape[25]` are deleted;
  `NvPublishOverride` returns to 96 bytes. The corner channel pushes its `RectShape` words through
  the same path as the filter channels.

## Hosts

| Host | `filter` | `backdrop-filter` |
| :--- | :--- | :--- |
| Web | CSS `filter` from the typed list; `Matrix` → inline SVG `<filter><feColorMatrix>` referenced as `url(#nv-cm-<xxh64>)` | `backdrop-filter` + `-webkit-backdrop-filter`; `Matrix` via the same SVG `url()` (Chromium only; other engines drop it) |
| Skia (desktop, iOS, Android) | `save_layer` with a cached `image_filters` chain (`blur` decal, `color_filter(matrix)`, `drop_shadow`) around the node's scope | `SaveLayerRec::backdrop` with the chain (clamp edges) clipped to the border shape, before the background |
| Apple UIKit | private `CAFilter` (`gaussianBlur`, `colorMatrix`) on `layer.filters`, gated at runtime; drop shadow through the layer's shadow when it is the last stage | private `CABackdropLayer` with the same filters as the node's bottom sublayer |
| Apple AppKit | public `CIFilter` (`CIGaussianBlur`, `CIColorMatrix`, `CIColorClamp`) on `layer.filters` with `layerUsesCoreImageFilters` | `layer.backgroundFilters` |
| SwiftUI | per stage: `.blur(radius:)`, `.colorEffect` is avoided; matrices through the UIKit/AppKit layer of the hosting view | same as UIKit/AppKit |
| Android Views | API 31+: `RenderEffect` chain (`createBlurEffect`, `createColorFilterEffect(ColorMatrixColorFilter)`, shadow = offset + blur + tint blended under the source); API < 31: folded matrix on a hardware layer `Paint`, blur and shadow skipped | not available on Android Views (documented) |
| Compose | `graphicsLayer { renderEffect = … }` with the same chain | not available (documented) |
| Flutter | `ImageFiltered(ImageFilter.compose(…))` with `ColorFilter.matrix` (bias × 255) | `BackdropFilter` with the same chain |
| GTK 4 | `gtk_snapshot_push_blur` / `push_color_matrix` / `push_shadow` | not available in GSK (documented) |
| Qt | layer image + software stages | not available (documented) |
| Windows D2D | the subtree recorded into an `ID2D1CommandList` in the node's own space, drawn through a per-node effect chain: `GaussianBlur`, `ColorMatrix` (premultiplied in, `ClampOutput`), `Morphology`, `DirectionalBlur`, and drop shadow = optional spread `Morphology` → `Shadow` → `2DAffineTransform` under the input (`Composite`) | the scene below the node replayed into a command list (the walk stops at the node; reading the target back would miss content inside ancestor layers), `Crop` (hard edges) + the same chain, drawn clipped to the border shape before the background; damage under a backdrop repaints the whole backdrop |

### Direct2D notes (Windows)

- Effects need the target's `ID2D1DeviceContext` (Windows 8+). Recordings use extra contexts on
  the same `ID2D1Device`, one per nesting depth, so no target is swapped while layers are pushed.
  Cached brushes, shadow graphs and paint-component bitmaps stay keyed on the frame's target
  (`WinPaintContext::resource_target()`), which shares the device.
- Direct2D evaluates a drawn effect graph only when the frame or the command list holding it plays
  back. A graph's input therefore stays connected until after `EndDraw`, and each use within a
  frame has its own graph: a filtered node under a backdrop is drawn twice (main pass and the
  backdrop's replay). Sharing one graph returned `D2DERR_INVALID_GRAPH_CONFIGURATION` and lost the
  rest of the frame.
- `DirectionalBlur` measures its angle counterclockwise; stages are clockwise in y-down space, so
  the leaf negates it. Morphology kernels are `2 * round(r) + 1` DIPs wide (Direct2D caps them at
  99).

### Private API gating (Apple)

`CAFilter` and `CABackdropLayer` are gated by the single shared private-API switch
`NV_ALLOW_PRIVATE_APIS` (`nv/host/private_api.h`: compile-time `-DNV_ALLOW_PRIVATE_APIS=0` strips
all private lookups; runtime `NV_ALLOW_PRIVATE_APIS=0` disables them on the fly). When enabled,
`CAFilter` and `CABackdropLayer` are looked up at runtime (`NSClassFromString`,
`respondsToSelector:`, `+[CAFilter filterTypes]`) with no private symbol linked. When disabled or
missing, UIKit skips private `CAFilter`s and both platforms skip `CABackdropLayer` cleanly; AppKit
content filters use only public Core Image.

## Blur materials (`nativeview-blur`)

`BlurSurface` stays a separate module: its job is the OS *material* (AppKit
`NSVisualEffectView`, UIKit `UIBlurEffect`, WinUI Acrylic/Mica), which adapts to appearance,
vibrancy and accessibility settings and is not a filter chain. On hosts without materials its leaf
draws a backdrop blur plus a tint, which is `backdrop_filter: [blur(r)]` plus a background color;
those leaves can become a preset over `Visual::backdrop_filter` in a follow-up (BACKLOG) once
every host renders backdrop filters.

## Performance budget

- Lowering a full 8-function list: < 1 µs, zero allocations; interpolation: < 0.5 µs, zero
  allocations (`CountingAlloc` tests, criterion benches in `nativeview-tables`).
- Steady animation frames allocate nothing on the native publish path (existing motion
  zero-alloc suite extended).
- Hosts cache effect objects by stage hash (Skia `ImageFilter`, `CAFilter` arrays, `RenderEffect`).

## Tests

- Spec matrices against values computed from the spec formulas (independent f64 reference).
- Folding: identity laws, associativity, cube-preservation guard, `brightness(2) contrast(.5)`
  keeps two stages.
- Interpolation: pairwise, padding both directions, `none`, mismatch → `None`, hue beyond 360,
  extrapolation, NaN/inf sanitizing, capacity bounds.
- Resource word round trip and corrupt payload rejection; ABI constant parity.
- Web CSS snapshots (functions, `url()` matrices, prefixes, state rules, transitions).
- Skia pixel tests (grayscale/invert/blur/backdrop) against reference pixel values.
- Motion runtime e2e on the published scene; zero-alloc frames.
- Host unit tests where suites exist (Swift, Robolectric, Flutter, C++).

## Migration

`paint-effects`: delete `DropShadow`, `BackdropFilter`, their builders, patch traits, web CSS and
tests; `BackgroundPattern` stays. Callers (`examples/studio-workspace`, `chrono-archive`, docs)
move to `Visual` filter lists.
