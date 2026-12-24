# Style IR v2 — Unified Rules, Universal Patches, Multi-Axis Tokens, Layout Expressions & Box Decorations

Status: **Implemented (Slices S0a–S9 landed & reviewed; S10a showcase & docs landed; S10b live multi-OS QA next)**

Supersedes incremental piecemeal extensions over [styling-system.md](./styling-system.md) by factoring the styling, rule cascade, token/theme, layout-expression, and box-decoration stack down to five orthogonal universal roots — preserving `[INV:core-tables-minimal-box-set]` (exact 15 core tables), `[INV:interaction-zero-word-growth]` (restoring `Interaction` to 5 words), `[INV:single-style-cascade]`, `[INV:single-scene-abi]`, and `[INV:zero-runtime-class-parsing]`.

---

## 1. Problems Unfolded to Their Universal Roots

1. **Three disjoint rule resources across two tables** (`Interaction::state_rules`, `Responsive::rules`, `Responsive::container_rules`) prevent compound variants (`md:hover:*`, `@md:hover:*`, `md:@lg:*`, `@sm/a:@lg/b:*`), duplicate flat-resource framing 3×, and leave a live bug in `TaffyStoreLayout` (`LayoutView::style()` ignores non-box `Layout` fields in `StateRules`, so `hover:p-4` / `open:h-auto` skip relayout).
2. **Three parallel style representations** (`TypedStyle`, `PendingStylePatch`, `PackedStyle::bake_row_patch`) duplicate ~80 field lowerings, causing silent drops (`shadow-*`, `font-*`, `text-overflow` tokens, `ring-offset-<color>`), rejecting `transition-*`/`animate-*` under variants, freezing semantic colors inside patches, and emitting runtime `OnceLock<TypedStyle>` instead of `const` `RowPatchView` slices.
3. **Non-patchable `Str` fields & monolithic shapes**: `RowPatch` skips `Str` words (`font_family`, `text_overflow_token`, `list_marker`), and `ShapeEdit` bakes `BoxShapeRes` monotonically at commit so two rules (`@md:rounded-t-xl` + `hover:corner-scoop`) clobber each other.
4. **Three theme/skin silos + 1D CSS theming**: `ui::Theme` (`AppBrand × Polarity`), `StylePreset` (mixing skin + `HighContrast`, causing `use_theme()` vs `use_theme_values()` divergence on `Shadcn`), and `RecipeBase` drift apart; `css_theme!` parses only 1D `[data-theme="..."]`; OKLCH math is duplicated; `ColorExpr` lacks `oklch(from ...)`; `compute_theme_epoch` omits font contents, shadows, and custom tokens; theme toggles lack switch-frame transition suppression.
5. **Layout value & visual packing limits**: `Length(u32)` has only 3 free sub-tags (blocking `vw`/`vh`/`dvh`/`fit-content`/`min-content`/`max-content`/`calc()`), `taffy` `calc` is disabled, `GridTracks` lacks `auto-fill`/`auto-fit`/`subgrid`, and dense `Visual`/`Layout` cannot absorb 8 per-side border words without bloating every node in the tree.

---

## 2. Exact Core Table & Bit-Packing Budget (Zero New Core Tables)

All 15 tables in `CORE_TABLE_DESCS` remain unchanged (`[INV:core-tables-minimal-box-set]`).

| Table | Storage | Before | After | Exact Delta |
| :--- | :--- | ---: | ---: | :--- |
| `Interaction` (`nv.interaction`) | Sparse | 6 w | **5 w** | Delete `state_rules: Res<StateRules>` (-1 w, **restoring `[INV:interaction-zero-word-growth]`**); pack `is_peer: bool` (1 bit) into W0 (`paint`, 26 free bits). |
| `Responsive` (`nv.responsive`) | Sparse | 12 w | **12 w** | Replace `rules` + `container_rules` (2 w) with `style_rules: Res<StyleRules>` (1 w) + `selector_meta: Res<NodeSelectors>` (1 w, sparse: named `group/<name>`, named `peer/<name>`, custom `data-*` attrs). |
| `Typography` (`nv.typography`, inherited) | Sparse | 17 w | **14 w** | Migrate `font_family`, `list_marker`, `text_overflow_token` from `Str` (2 w each) → `Res<TextRes>` (1 w each, **-3 w**); pack `text_decoration_style: TextDecorationStyle` (3 bits) into W9 (`paint`, 18 free bits, 25/32 inherited slots). |
| `Layout` (`nv.layout`) | Dense | 29 w | **30 w** | Add `calc_exprs: Res<CalcTable>` (+1 w; `0` on 99% of nodes, 2 w headroom left under 32-word ABI cap). |
| `GridLayout` (`nv.grid`) | Sparse | 2 w | **5 w** | Add `auto_columns: Res<GridTracks>`, `auto_rows: Res<GridTracks>`, `auto_flow: GridAutoFlow` (+3 w; 27 w headroom). |
| `Visual` (`nv.visual`) | Dense | 18 w | **20 w** | Pack `mix_blend_mode: BlendMode` (5 bits) into W5 (`composite`, 31 free bits); pack `corner_shape: CornerShapeKind` (3 bits) + `border_style: BorderStyle` (2 bits) + `outline_style: BorderStyle` (2 bits) into W8 (`paint`, 28 free bits); add `box_borders: Res<BoxBorders>` (+1 w, `#[effect(layout, paint)]`) and `mask_image: Res<MaskImageRes>` (+1 w, `#[effect(paint)]`). |
| `Transform` (`nv.transform`) | Sparse | 14 w | **16 w** | Add `skew_x: f32` + `skew_y: f32` (+2 w; fits exact `TRANSFORM_WORDS <= 16` lock). |

---

## 3. Five Orthogonal Pillars

### Pillar 1 — Unified `StyleRules`, Typed Selectors & Universal `RowPatch`

#### 1.1 `StyleRules` (`nv.res.style_rules`)
Replaces `StateRules`, `ResponsiveRules`, and `ContainerRules` with one flat `[u32]` `FlatResource`:

```
[rule_count: u32, summary_mask: u32, (rule_header, predicate_words..., patch_len, patch_words...)*]
```

- **`summary_mask: u32`** (O(1) fast-path skip without decoding rules):
  `HAS_MEDIA | HAS_PRINT | HAS_CONTAINER | HAS_SELF_STATE | HAS_GROUP | HAS_PEER | HAS_DATA_ATTR | HAS_CHILD_HAS | HAS_NOT_FIRST_CHILD | AFFECTS_LAYOUT | AFFECTS_TYPOGRAPHY | AFFECTS_MOTION`.
- **Composable `RulePredicate`** (conjunction of present atoms, bit-flagged in `rule_header`):
  1. `media: Option<MediaQuery>` — uses free bits in `MediaQuery::flags` / `_pad` for `PRINT` (bit 4), `NOT_PRINT` (bit 5), `ORIENTATION_LANDSCAPE`/`PORTRAIT`, `FORCED_COLORS`, `PREFERS_CONTRAST`, and optional height/hover capability. `MediaEnv` gains `is_print`, `viewport_height_px`, `dvh_px`, `svh_px`, `lvh_px`, `contrast`, `forced_colors`.
  2. `containers: SmallSlice<(Option<Key64>, ContainerQuery)>` (`0..=4` atoms; unlocks `md:@lg:*`, `@sm/a:@lg/b:*`, `@4xl`/`@5xl`, `@max-[...]/name:`).
  3. `state: StatePredicate`:
     - `self_mask: InteractionState` (wired to all existing `Accessibility` booleans too: `aria-pressed`, `aria-busy`, `aria-required`, `aria-current`, `aria-haspopup`, plus custom named variant bits),
     - `group: Option<(Option<Key64>, InteractionState)>` (unnamed `.group` uses 1-bit `Interaction::is_group` with 0 resource allocation; named `group/<name>` matches `NodeSelectors::group_name`),
     - `peer: Option<(Option<Key64>, InteractionState)>` (preceding sibling scan; unnamed `.peer` uses 1-bit `Interaction::is_peer`, named `peer/<name>` matches `NodeSelectors::peer_name`),
     - `attrs: SmallSlice<AttrMatch>` (`(attr_key_xxh64, Option<value_xxh64>)` matched against sparse `NodeSelectors::data_attrs`),
     - `has_child: Option<HasChildPredicate>` (bounded 0-alloc `:has()` matching direct-child or marked-descendant state/attr flags; dirty propagation bounded to ancestors carrying `HAS_CHILD_HAS`),
     - `structural: StructuralFlags` (`NOT_FIRST_CHILD` for `divide-x`/`divide-y` — zero host paint code for `divide-*`!).
- **Single cascade & layout integration**:
  - `StyleCascade::visit` evaluates `StyleRules` in deterministic `(layer_rank, decl_order)` order.
  - `TaffyStoreLayout`'s `LayoutView::style()` folds **all** matching `StyleRules` whenever `summary_mask & AFFECTS_LAYOUT != 0` — closing the bug where `StateRules` layout patches (`hover:p-4`, `open:h-auto`) were skipped.
  - `Responsive::show_on` remains separate because it enforces `EffectiveBox::FORCED_HIDDEN` (`display: none !important`).
  - *Note*: `before:` / `after:` pseudo-elements remain explicitly deferred for separate evaluation.

#### 1.2 Web Option-5 Hybrid CSS Determinism
`StyleSheetCache` deduplicates rules across nodes and appends new rules in *first-seen* order inside each `@layer`. To guarantee 100% parity with Rust `StyleCascade` across arbitrary compound rules:

- Define a fixed, total `@layer` hierarchy in `NV_BASE_RESET_CSS`:
  ```css
  @layer nv-base, nv-s, nv-m, nv-cq, nv-mcq,
         nv-st0, nv-st0-m, nv-st0-cq, nv-st0-mcq,
         ...,
         nv-st8, nv-st8-m, nv-st8-cq, nv-st8-mcq;
  ```
  Each rule's `layer_rank = state_tier * 4 + media_container_axis_rank` (`0=none`, `1=media`, `2=container`, `3=media+container`).
- Compound rules nest `@media { @container { <selector> { <decls> } } }` inside their exact layer, conjoining `@media (hover: hover)` cleanly whenever `HOVER | GROUP_HOVER | PEER_HOVER` is present.
- `NOT_FIRST_CHILD` (`divide-*`) emits `:where(.cls > :not([hidden]) ~ :not([hidden]))` on Web and resolves via `StyleCascade` sibling check natively.

#### 1.3 Universal `RowPatch` (`TextRes`, `WordOpKind::SemanticColor`, Module Tables)
- **`TextRes` (`nv.res.text`)**: Flat UTF-8 byte `FlatResource` validated as UTF-8 on ingress. `Typography::{font_family, list_marker, text_overflow_token}` become `Res<TextRes>` — reusing `WordOpKind::Resource` + refcounting + wire dedup with **0 new string op kinds**, shrinking `Typography` from 17 → 14 words, and making `font-*`, `text-overflow-[...]`, and `list_marker` patchable everywhere.
- **`WordOpKind::SemanticColor = 2`**: Encodes `word_idx | (2 << 16)`, `clear_mask = u32::MAX`, `set_bits = SemanticColorSlot::raw() as u32`.
  - In `StyleCascade` / `PublishOverrideBuffers`: resolves `slot.resolve(active_palette)` in O(1) (0 alloc) straight into the resolved table word.
  - In Web CSS (`write_patch_decls_opts`): emits `var(--nv-<role>)` or `color-mix(in oklab, var(--nv-<role>) <pct>%, transparent)`.
  - Unlocks live zero-reconcile theme flips for `hover:bg-primary/80`, `md:text-muted`, and `const PackedStyle`.
- **Module-table patches (`nv.motion`)**: `RowPatch` is already `TableKey`-generic. Add a `PatchExtension` lowering hook in `PendingStylePatch` so `transition-*`, `duration-*`, `delay-*`, `ease-*`, and `animate-*` lower into `nv.motion` `RowPatch` ops inside any conditional rule, read by `nativeview-motion` via `StyleCascade::resolve_table::<Motion>(...)` with zero core→module dependency.
- **`shadow-*` in patches**: Wire `tw/lower.rs` `UtilityDecl::Shadow(_)` directly into `PendingStylePatch::box_shadows_arc`.
- **Shared flat-list codecs**: Factor `FlatStrideList` / `FlatRuleList` validation & `child_resources` walking into `nativeview-store`.

---

### Pillar 2 — Single Style Payload & AOT `const PackedStyle`

- **Delete the 3× duplicate mapping**: Unify `TypedStyle`, `PendingStylePatch`, and `PackedStyle::bake_row_patch` around a single `StylePayload` (`RowPatch` scalar/semantic words + `PendingResources` bag) so every property added once works identically in base styles, state/media/container patches, merges, diffs, and clears.
- **True AOT `const PackedStyle(&'static [u32])`**:
  - `RowPatchView::from_validated_words` and `WordOp::{scalar, semantic_color}` are `const fn`.
  - Pure-static `tw!("...")` / `class: "..."` (including pure semantic-color styles via `WordOpKind::SemanticColor`!) compile to `StyleSpec::ConstPacked(&'static [u32])` — zero `OnceLock`, zero `TypedStyle` construction, zero heap allocation on mount, O(1) `ptr::eq` skip, and direct word-level diff/clear via `tx.apply_row_patch`.
- **`Theme`-cached UI presets**: Route `nativeview-ui` controls through per-`(Skin, Polarity, Accent)` cached `Arc<PackedStyle>` / `StyleSpec::ConstPacked`, eliminating per-render `use_theme()` closure allocations.

---

### Pillar 3 — Multi-Axis Theming (`Skin × Polarity × Tenant`) & Extended Tokens

- **Orthogonal 2D + Tenant model**: Collapse `AppBrand`, `StylePreset`, and `RecipeBase` into:
  ```rust
  pub struct ThemeConfig {
      pub skin: Skin,                  // Precision, Shadcn, Editorial, Soft
      pub mode: ThemeMode,             // System, Light, Dark (resolves with contrast -> Polarity)
      pub contrast: Option<ContrastLevel>,
      pub tenant: Option<TenantBrand>, // Runtime OKLCH contrast-clamped brand override
      // plus accent, density, chrome_material
  }
  ```
  Eliminates the `use_theme()` vs `use_theme_values()` split on `Shadcn`, removes `bridge.rs` double-normalization drift, and fixes `compute_theme_epoch` to hash full font stacks, shadows, and custom tokens.
- **2D `css_theme!` & `@property`**:
  - Support compound 2D selectors (`[data-skin="editorial"].dark`, `[data-skin="editorial"][data-polarity="high-contrast-dark"]`) in `style-syntax` `css/parser.rs`, `ScopeBuckets`, and `CssThemePack`.
  - Parse CSS `@property --name { syntax; inherits; initial-value; }` into typed custom-property descriptors emitted on Web (`nv-base`) and registered in `TokenTable` / `MotionValue` natively.
- **Single OKLCH core + CSS Relative Color Syntax**:
  - Delete duplicate `f64` OKLCH math in `style-syntax/src/eval/color.rs`; share one `const fn` OKLCH/OKLab core.
  - Support `oklch(from <origin> l c h / a)` (with channel expressions `calc(l + 0.08)`, `c * 0.8`, etc.) in both `CssColorExpr` and runtime `ColorExpr`.
- **Broadened `TokenValue`**: Add `BackgroundFill`, `BorderStyle`, `TextTransform`, `FontWeight`, `LineHeight`, and `RadiusScale` alongside `Color | Length | FontFamily | Shadow`.
- **Switch-frame transition suppression**: Add a 1-frame `suppress_transitions` bit on `Transaction` / `ChangeSet` when `ScopedTheme` flips skin or polarity; Web applies a temporary `.nv-no-transition` frame class, Skia/native motion drivers snap instead of interpolating on that commit.

---

### Pillar 4 — Unified Layout Values (`Length` + `CalcTable`) & Dynamic Grid (`auto-fill`/`auto-fit`/`subgrid`)

#### 4.1 6-Bit Extended `Length(u32)` (0 Extra Words on `Layout`)
Widen `NV_LENGTH_EXT_MASK` from `0x1F` (5 bits, 8 slots) → `0x3F` (6 bits, 16 slots; 17-bit mantissa = exact integers up to `131,072`), keeping 2-bit primary tags (`00` `Points`, `01` `Percent`, `10` `Ext`, `11` `Option<Length>` `TagXor` niche) intact across Rust and generated C/Swift/Java/Dart/TS ABI constants:

| Sub-tag (`bits 2..=5`) | Hex (`sub<<2 \| 0b10`) | Unit / Keyword | Payload |
| ---: | :--- | :--- | :--- |
| 0 | `0x02` | `Auto` | 0 |
| 1–4 | `0x06..=0x12` | `Cqw`, `Cqh`, `Cqi`, `Cqb` | 17-bit float |
| 5–11 | `0x16..=0x2E` | `Vw`, `Vh`, `Dvh`, `Svh`, `Lvh`, `Vmin`, `Vmax` | 17-bit float |
| 12 | `0x32` | `MinContent` | 0 |
| 13 | `0x36` | `MaxContent` | 0 |
| 14 | `0x3A` | `FitContent` | 17-bit float (`0` = unconstrained, `>0` = px limit) |
| 15 | `0x3E` | `Calc` | slot index `u16` in upper bits → `Layout::calc_exprs` |

#### 4.2 `CalcTable` (`nv.res.calc_table`) & Taffy `0.17.0` `calc`
- Upgrade `taffy` from `=0.16.1` → `=0.17.0` (which ships `#1455` fixing `ResolveOrZero` for `calc()` against indefinite bases) and enable `features = ["std", "flexbox", "grid", "content_size", "calc"]`.
- `Layout::calc_exprs: Res<CalcTable>` stores keyed per-field flat RPN bytecode programs (`Px`, `Pct`, `Vw`, `Vh`, `Dvh`, `Svh`, `Lvh`, `Vmin`, `Vmax`, `Cqw..Cqb`, `SafeTop/Right/Bottom/Left`, `KbBottom`, `Add`, `Sub`, `Mul`, `Div`, `Min`, `Max`, `Clamp`) evaluated with a fixed 16-entry stack (0 heap allocations) inside `LayoutPartialTree::resolve_calc_value(handle, basis)`.
- `StyleCascade` merges `CalcTable` entries by `field_id` so two rules patching different `calc()` fields compose cleanly.
- Track `SUBTREE_VP_UNIT` alongside `SUBTREE_CQ_UNIT` in `TaffyStoreLayout` so viewport resizes invalidate only dependent subtrees.

#### 4.3 Dynamic Grid (`auto-fill`/`auto-fit`, `grid-auto-*`, `subgrid`)
- Upgrade `GridTracks` (`nv.res.grid_tracks`) to support:
  - `RepeatCount::{Fixed(u16), AutoFill, AutoFit}` + multi-track patterns + nested `min(...)`/`max(...)`/`calc(...)` inside `minmax(...)`,
  - `GridTracks::Subgrid` sentinel (optionally with line names),
  - `GridLayout::{auto_columns, auto_rows, auto_flow}`.
- Wire `RepetitionCount::{AutoFill, AutoFit}` and `grid_auto_*` straight into Taffy `0.17.0` + Web CSS.
- **CSS `subgrid` resolution (Path T1 — locked)**:
  - Upstream `DioxusLabs/taffy#1248` (`Subgrid`, +3,374/-338 lines) is open and unmerged as of `taffy v0.17.0`.
  - Implement a clean CSS Grid Level 2 subgrid layout pass inside `packages/core/layout/src/taffy_store/subgrid/` over crates.io `taffy 0.17.0` (adapting `#1248`'s track-inheritance & item-hoisting algorithm over `LayoutGridContainer`), keeping `v0.1.0` crates.io publishing clean and swapping straight onto upstream once `taffy 0.18.0` merges `#1248`.

---

### Pillar 5 — Composable Box Decorations & Visual Effects (All 9 Native Hosts + Web + Skia + SVG + TUI)

1. **Per-corner radii & composable `corner_shape` (zero-host-code)**:
   - Wire `rounded-{t,b,l,r,s,e,tl,tr,br,bl}-*` in `style-syntax`/`tw!`/`TypedStyle` onto `BoxShape::Rect { corners: [CornerSpec; 4] }`.
   - Store `corner_shape: CornerShapeKind` (3 bits) in `Visual` W8 (`paint`, 0 extra words); resolve `BoxShape::Rect` dynamically from `(border_radius, corner_shape, per_corner_overrides)` during `StyleCascade` / `OverrideResources` instead of baking monolithically at commit time so `@md:rounded-t-xl` + `hover:corner-scoop` compose cleanly.
2. **`BoxBorders` (`nv.res.box_borders`, `Visual::box_borders`, 1 word, `#[effect(layout, paint)]`)**:
   - Compact flat `[u32]` resource carrying:
     - Optional per-side borders (`side_mask: u8`, `widths: [f32; 4]`, `colors: [Rgba; 4]`, `styles: [BorderStyle; 4]` — `Solid | Dashed | Dotted | Double`; unset sides inherit `Visual::border_{width,color,style}`),
     - Decoupled focus/accent ring (`ring_width: f32`, `ring_color: Rgba`, `ring_offset_width: f32`, `ring_offset_color: Rgba`, `ring_inset: bool` — never collides with `outline_*`, layout-neutral per `[INV:ui-focus-ring-outline]`).
   - `TaffyStoreLayout` reads per-side border widths from `BoxBorders` when non-zero; `Visual::border_style` & `Visual::outline_style` pack in W8 (0 extra words) for uniform dashed/dotted/double borders without allocating `BoxBorders`.
   - `divide-x` / `divide-y` lowers to `NOT_FIRST_CHILD` rule + per-side left/top border (0 host divider code).
3. **Element Visual Effects & Skew**:
   - `Visual::mix_blend_mode: BlendMode` (5 bits in W5, 0 extra words; creates stacking context when `!= Normal`).
   - `BackgroundFillRes` tag `4 = Conic { cx, cy, start_angle_rad, stops[] }` (0 extra table words).
   - `Transform::{skew_x, skew_y}` (degrees; words 14–15 of `Transform`, folded into `Mat4` / `Transform2D`).
   - `Typography::text_decoration_style: TextDecorationStyle` (`Solid | Double | Dotted | Dashed | Wavy`, 3 bits in W9, 0 extra words).
   - `Visual::mask_image: Res<MaskImageRes>` (`Linear | Radial | Conic | Image`, `MaskMode::{Alpha, Luminance}`, 1 word on `Visual`).
   - **All-platform parity matrix** (every item implemented across Web CSS/WASM/SSR, Skia GPU/CPU, SVG export, TUI fallback, Apple AppKit/UIKit, SwiftUI, Android Views, Jetpack Compose, Flutter, GTK4, Qt 6 Widgets/Quick, and Windows Direct2D, with shared C++/Swift/Java/Dart decoders in `packages/core/host-*`).

---

## 4. Phased Vertical Delivery Plan (Small Landable Slices `S0`–`S11`)

Every slice compiles, passes affected tests (`test_changed`), adds `CountingAlloc` zero-alloc guards + Criterion benches where applicable, and lands immediately onto `origin/main`.

| Slice | Scope | Zero-Host? | Verification |
| :--- | :--- | :---: | :--- |
| **S0a** | `TextRes` (`nv.res.text`) + migrate Rust-only `Typography::{list_marker, text_overflow_token}` (-2 w) + `WordOpKind::SemanticColor` (zero-alloc cascade + Web `var(--nv-*)`) + `FlatStrideList`/`FlatRuleList` helpers + wire `shadow-*`, `text-overflow` tokens, `list_marker`, and live semantic colors in `tw/lower.rs` & `PendingStylePatch` | Yes | `store`, `tables`, `style`, `style-macros`, `layout`, `runtime`, `compositor`, `web` |
| **S0b** | Migrate `Typography::font_family` (`Str` → `Res<TextRes>`, shrinking `Typography` to 14 w), `cargo xtask codegen abi`, update Rust + all 9 native host `font_family` readers, and wire `font-*` in `PendingStylePatch` & `tw/lower.rs` | Host ABI regen | `tables`, `text`, `layout`, `skia`, `svg`, `web`, `host-runtimes`, all 9 native hosts |
| **S1** | Unified `StyleRules` (`nv.res.style_rules`) + `NodeSelectors` (`nv.res.node_selectors`) + remove `Interaction::state_rules` (**restores 5-word `Interaction`**) & collapse `Responsive::{rules, container_rules}` + `MediaQuery` (`print:`, contrast, forced-colors) + fix `TaffyStoreLayout` `StateRules` layout folding | Yes (ABI regen) | `tables`, `layout`, `runtime`, `web`, `skia`, `CountingAlloc` cascade guards |
| **S2** | Compound variants (`md:hover:*`, `@md:hover:*`, `md:@lg:*`), `print:`, named `group/<name>`, `peer-*`, `data-[*]`, full `aria-*`, bounded `:has()`, `NOT_FIRST_CHILD`, `nv.motion` module-table patches (`hover:transition-*`), and deterministic Web `@layer` compiler | Yes | `style-syntax`, `style-macros`, `layout`, `motion`, `web` CSS/SSR + Chrome CDP live |
| **S3** | Single `StylePayload` lowering (delete `bake_row_patch` drift) + AOT `const PackedStyle(&'static [u32])` in `tw!`/`class:`/`recipe!` + `Theme`-cached `nativeview-ui` presets | Yes | `style`, `style-macros`, `view`, `ui`, `CountingAlloc` mount = 0 allocs + Criterion bench |
| **S4** | Multi-axis `Skin × Polarity × Tenant` unification (delete `StylePreset`/`RecipeBase` silos), 2D `css_theme!` + `@property`, unified `const fn` OKLCH + `oklch(from ...)`, broadened `TokenValue`, switch-frame transition suppression | Yes | `style-syntax`, `style-macros`, `style`, `ui`, `web`, `skia` + live theme-flip QA |
| **S5** | 6-bit `Length` (`vw`/`vh`/`dvh`/`svh`/`lvh`/`vmin`/`vmax`/`min-content`/`max-content`/`fit-content`/`Calc`) + `CalcTable` + Taffy `0.17.0` (`features = ["calc"]`) + dynamic `GridTracks` (`auto-fill`/`auto-fit`, `grid-auto-*`) | Yes (ABI regen) | `abi`, `store`, `layout`, `style*`, `web`, `skia`, `host-runtimes` |
| **S6** | CSS `subgrid` (Taffy path per user choice T1 or T2) + Web CSS `subgrid` + `tw!` `grid-cols-subgrid`/`grid-rows-subgrid` | Yes | W3C subgrid test suite in `layout` + Web/Skia parity |
| **S7** | Composable `corner_shape` in `Visual` W8 + `rounded-{t,b,l,r,s,e,tl,tr,br,bl}-*` + `BoxBorders` (`nv.res.box_borders`: per-side borders/styles + decoupled `ring`/`ring-offset`/`ring-inset`) + `divide-*` across Core, Web, Skia, SVG, TUI, and **all 9 native hosts** | Host-touching | `host-runtimes`, `host-conformance`, live Web/Skia/macOS/iOS/Android/Flutter QA |
| **S8** | `Transform::{skew_x, skew_y}` (14→16 w) + `BackgroundFillRes::Conic` + `Typography::text_decoration_style` across Core, Web, Skia, SVG, TUI, and **all 9 native hosts** | Host-touching | `host-runtimes`, `host-conformance`, live multi-OS QA |
| **S9** | `Visual::mix_blend_mode` (W5) + `Visual::mask_image` (`MaskImageRes`) across Core, Web, Skia, SVG, TUI, and **all 9 native hosts** | Host-touching | `host-runtimes`, `host-conformance`, live multi-OS QA |
| **S10** | Kitchen Sink showcase cards (compound variants, 2D themes, `calc()`/viewport/auto-fit/subgrid, per-side borders/rings/divide, blend/mask/conic/skew/decoration-style), live visual dogfooding on all runnable hosts, docs (`STYLE-SUPPORT.md`, `styling.mdx`), and multi-pass adversarial review | Full stack | Live Chrome CDP, Skia, macOS, iOS Sim, Android Emu, Flutter |

---

## 5. Measured Performance Results (Slice S3 Criterion Benchmarks)

Measured locally with Criterion (`packages/core/style/benches/` and `CountingAlloc` zero-alloc guards):

| Benchmark | Style IR v2 (`ConstPackedStyle` / `tw!`) | Legacy / Runtime Path | Heap Allocs |
| :--- | ---: | ---: | ---: |
| Compile-time `tw!` style construction | **5.18 µs** | 152.15 µs | 0 |
| Node style mount (`ConstPackedStyle::apply_to_tx`) | **161 ns** | 182 ns / 224 ns | 0 |
| Steady-state style switch (`apply_with_prev`) | **367 ns** | 441 ns | 0 |
