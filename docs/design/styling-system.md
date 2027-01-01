# General Styling System Architecture

Status: **Implemented (Slices S0–S7 landed)** — see [Styling & Theming Guide](../content/guides/styling.mdx) for app-developer usage and [docs/STYLE-SUPPORT.md](../STYLE-SUPPORT.md) for the mechanically verified utility, variant, token, and CSS `@theme` support reference.

## 1. Thesis & Goals

`native-view-engine` already has a fast, data-oriented binary style IR (`TypedStyle`, `NodeStore` word tables, `RowPatch`, `StyleCascade`, `StateRules`, `ResponsiveRules`, `ContainerRules`, `AdaptivePaint`) and compile-time OKLCH `Theme` presets across Web DOM/SSR, Skia GPU, Headless, and 9 native OS hosts.

What is missing is an ergonomic, open, composable **styling system** on top of that IR that removes per-node `move || { let t = use_theme(); ... }` closure boilerplate, unifies utility and typed-Rust authoring, provides multi-part component slot recipes, and scales from quick prototypes to reskinnable design systems — **without sacrificing zero-alloc hot paths, binary size, or all-platform parity**.

### Agreed Architectural Decisions

1. **Dual compile-time authoring frontends → one IR**: Both compile-time Tailwind/Uniwind utility syntax (`class: "..."` in `view!` / `tw!("...")`) and an enhanced token-aware `TypedStyle` Rust builder compile down to the exact same binary `TypedStyle` / `PackedStyle` / `RowPatch` IR and compose via O(1) bitmask merge.
2. **Hybrid staged token resolution**: Introduce typed `TokenRef` / `TokenId` cleanly now; ship reactive `Theme`-cached `PackedStyle` across all 9+ hosts first (zero ABI/backend churn, zero manual `use_theme()` closures), then optionally lower hot tokens to store-native `TokenTable` + Web CSS `var(--nv-*)` in Phase 2.
3. **Rust-first token/theme DSL + compile-time CSS `@theme` / `@variant` importer**: Author tokens and themes in strongly typed Rust (`define_tokens!`, `create_theme!`) with `const fn` OKLCH contrast math, and support `include_css_theme!("theme.css")` / `nv theme import` so shadcn and Tailwind v4 CSS themes paste directly in at compile time.
4. **Layered component customization (HeroUI Native + shadcn)**: Separate maintained headless primitives (a11y, focus, keyboard, positioning, state machines) from `recipe!`-driven skins in `nativeview-ui` (swappable via `RecipeTheme` and per-slot overrides), plus an optional `nv add <component>` copy-in CLI for teams that want direct source ownership.

---

## 2. Ecosystem Synthesis: What We Take & What We Reject

| Reference | Adopt | Reject |
| :--- | :--- | :--- |
| **Tailwind CSS v4** | Utility vocabulary & scales (`px-4`, `gap-2`, `rounded-lg`, `grid-cols-3`, arbitrary `[13px]`), composable variant prefixes (`hover:`, `focus-visible:`, `dark:`, `md:`, `@md/card:`, `rtl:`, `motion-reduce:`), OKLCH alpha color-mix (`bg-primary/80`), `@theme` token namespaces | Runtime CSS specificity wars, string concatenation + regex `tailwind-merge`, Node/PostCSS source scanning |
| **Uniwind** | Ahead-of-time parsing → binary native styles (0 runtime string parsing), platform variants (`ios:`, `android:`, `macos:`, `windows:`, `linux:`, `web:`, `tv:`), safe-area & keyboard inset utilities (`pt-safe`, `pb-kb`), `ScopedTheme` without prop drilling, `use_token(...)` escape hatch for canvas/charts/shaders | Metro/Vite JS bundler coupling; RN `StyleSheet` limitations (NV already has CSS Grid, `:hover`, `:focus-visible`, `@container`, squircles, outlines) |
| **Unistyles 3** | Ambient runtime values (`hairline` = `1 / dpr`, `fontScale`, `safeAreaInsets`, `orientation`, `colorScheme`) and ergonomic typed builder/object authoring | C++ JSI bridge overhead |
| **shadcn/ui (+ Radix / Base UI / RNR)** | Paired semantic color roles (`primary`/`primary-foreground`, `card`/`card-foreground`, `muted`/`muted-foreground`, `destructive`, `border`, `input`, `ring`), headless primitives decoupled from visual skins, `data-slot` & semantic state hooks (`open`, `checked`, `selected`, `invalid`), optional `nv add` ownership CLI | Copy-pasting complex focus-trap, ARIA, and overlay positioning state machines into user apps |
| **Tailwind Variants (`tv`) & Panda CSS (`sva`)** | Multi-part **Slot Recipes** (`slots`, `base`, `variants`, `default_variants`, `compound_variants`, `compound_slots`, `extend`) and per-slot overrides | Runtime JS string merging (`twMerge` per render) — replaced by O(1) bitmask `TypedStyle::merge` |
| **StyleX & HeroUI Native** | Open typed token contracts (`define_tokens!` / `create_theme!`) with partial subtree overrides + swappable component skins without touching call sites | Closed runtime-only CSS-in-JS or external `.css` file dependencies on native builds |
| **`sakhnyuk/nucss`** | Zero-rerender reactive engine states (`focus-within:`, `group-*`, `[data-state=open]`), typed `light-dark()` + `color-mix(in oklab, ...)` + `env(safe-area-inset-*)` + `rem` scaling with OS text size, declarative transitions + `@starting-style` via `nativeview-motion`, and generated support/parity docs (`STYLE-SUPPORT.md`) | Full runtime CSS selector matcher (`css-match`), dynamic `var()` token-stream substitution + runtime CSS value re-parser (`css-vars`/`css-values`), full cascade sorting, and forked Taffy (+3.2–3.3 MB binary bloat and +20–23% mount / +32% single-card update overhead) |

### Why We Reject a Runtime CSS Engine (`nucss` Perf Analysis)

`nucss` achieves browser-like CSS on native by embedding a selector matcher (`css-match`), custom-property token-stream engine (`css-vars`), cascade sorter, and **linking the CSS value grammar into the runtime binary to re-parse declarations after `var()` substitution**. On its own published benchmarks (1000 cards, iPad Pro M2 release build):

- Binary size: **+3.2 MB** on iOS, **+3.3 MB** on arm64 Android.
- Mount latency: **236 ms** with CSS classes vs **192–196 ms** direct layout (**+20–23%**).
- Single-card update: **16.8 ms** vs **12.7 ms** (**+32%**).

In `native-view-engine`, every non-Web host already reads one `StyleCascade` (`packages/core/layout/src/scene/style_cascade.rs`), and Web emits content-addressed native CSS (`packages/backends/web/src/css/`). We can capture `nucss`'s highest-value zero-rerender capabilities (`focus-within:`, `group-*`, `open:`/`checked:`/`selected:`/`invalid:`, `light-dark()`, OKLab `color-mix`, safe-area/rem lengths, declarative transitions) using **O(1) bitwise masks + typed `TokenId`s + compile-time parsing** with zero runtime selector engine and zero runtime value parsing.

---

## 3. Five-Layer Architecture & Crate Placement

All five layers preserve `[INV:core-tables-minimal-box-set]` (exact 14 core tables), `[INV:core-zero-native-cxx]`, `[INV:single-scene-abi]`, `[INV:single-style-cascade]`, and `[INV:module-and-host-boundaries]`.

```
┌──────────────────────────────────────────────────────────────────────┐
│ Layer 5: Headless Primitives, Recipe Skins & CLI (ui + tools/cli)   │
│   Headless controls + ThemeRecipes + Presets + `nv add` / `nv theme` │
├──────────────────────────────────────────────────────────────────────┤
│ Layer 4: Typed Multi-Part Slot Recipes (`recipe!` in core/style)     │
│   slots · variants · compound_variants · compound_slots · extend     │
├──────────────────────────────────────────────────────────────────────┤
│ Layer 3: Dual Compile-Time Authoring Frontends                       │
│   A) `tw!("...")` & `view!` `class: "..."` (core/style-syntax/macros)│
│   B) Enhanced token-aware `TypedStyle` Rust builder (core/style)     │
├──────────────────────────────────────────────────────────────────────┤
│ Layer 2: Engine Primitives (core/tables + core/style + core/layout)  │
│   Widened InteractionState · group-* · platform/env · PackedStyle    │
├──────────────────────────────────────────────────────────────────────┤
│ Layer 1: Open Typed Token Contracts & Scoped Themes                  │
│   TokenId · TokenRef · ColorExpr (OKLCH mix) · ThemeTable · CSS in   │
└──────────────────────────────────────────────────────────────────────┘
            │                                            │
            ▼ (zero-alloc NodeStore word tables)         ▼ (Option 5 CSS)
   Skia / Headless / libnv_runtime (9 native hosts)   WebBackend / SSR
```

### Crate Boundaries

| Crate | Layer | Responsibility |
| :--- | :--- | :--- |
| `packages/core/tables` | L2 | Widen `InteractionState` (`u8` → `u32`, wire-compatible with `StateRules`!), add `is_group: bool` + semantic state bits into existing packed `Interaction` word (still 5 words, 0 new core tables), add platform/contrast/RTL predicates to `MediaQuery` if needed or evaluate platform at compile/host-trait boundary |
| `packages/core/style` | L1, L2, L3B, L4 | `TokenId`, `TokenRef`, `ColorExpr` (`Fixed`, `Token`, `Mix`, `LightDark`, `System`), `LengthExpr` (`Px`, `Pct`, `Rem`, `SafeArea`, `Keyboard`, `Hairline`, `Token`, `Calc`), `ThemeValues` / `TokenContract`, `PackedStyle` (`RowPatch` cache), unified `TypedStyle` builder, `StyleRuleSet`, `SlotRecipe` traits |
| `packages/core/style-syntax` *(new pure-Rust, zero-proc-macro crate)* | L3A, L1 | Deterministic Tailwind/Uniwind utility parser (`px-4`, `dark:md:hover:bg-primary/80`, `@md/card:`, `ios:`, `group-hover:`, `[arbitrary]`), fuzzy typo diagnostics, and CSS `@theme` / `@variant` parser (shared by proc-macros, CLI, and doc parity generator) |
| `packages/core/style-macros` *(new proc-macro crate)* | L1, L3A, L4 | `tw!(...)`, `define_tokens!`, `create_theme!`, `include_css_theme!(...)`, `recipe!{ ... }` |
| `packages/core/view-macros` + `packages/core/view` | L3A, L1 | `class: "..."` / `class: (...)` first-class prop in `view!` (literal strings compiled AOT via `nativeview-style-syntax`; token-referencing styles auto-subscribe to `ThemeScope` via cached `Arc<PackedStyle>`), `ThemeScope` context, `use_token(...)`, `group()` / `ui_state(...)` node helpers |
| `packages/core/layout` + `packages/core/engine` + `packages/core/runtime` | L2 | Evaluate `FOCUS_WITHIN`, `OPEN`/`CHECKED`/`SELECTED`/`INVALID`, and `GROUP_*` bits in `InteractionTracker` + `StyleCascade` (automatically propagates to Skia, Headless, and all 9 native hosts via `libnv_runtime`) |
| `packages/backends/web` | L2 | Emit CSS selectors for `:focus-within`, `[data-state=...]`, `[aria-checked=true]`, `[aria-selected=true]`, `[aria-expanded=true]`, `[aria-invalid=true]`, `.nv-grp:hover .nv-s-...`; Phase 2: emit `--nv-*` CSS custom properties |
| `packages/framework/ui` | L1, L5 | Migrate `Theme` onto the open `TokenContract` (shadcn-compatible semantic roles + existing OKLCH WCAG/APCA invariants), expose `RecipeTheme` + presets (`Precision`, `Shadcn`, `Editorial`), port controls onto headless primitives + `recipe!` skins |
| `packages/tools/cli` | L5 | `nv add <component>` (copy-in recipe/component scaffold) and `nv theme import <theme.css>` |

---

## 4. Detailed Layer Design

### Layer 1: Open Typed Token Contracts & Scoped Themes

#### 1.1 Built-In Semantic Token Contract (shadcn + Precision Instrument)

Built-in semantic tokens live in `nativeview_style::tokens` (moving token identifiers down from `ui` into `core/style` while keeping OKLCH presets and WCAG/APCA suites in `ui` or a lightweight color module):

- **Surfaces & Paired Foregrounds** (every surface guarantees a paired readable foreground):
  - `background` / `foreground` (outer canvas + primary ink)
  - `surface` / `surface_foreground` (primary content surface)
  - `card` / `card_foreground` (raised cards/panels)
  - `popover` / `popover_foreground` (floating overlays, menus, dialogs)
  - `sunken` (recessed inputs, code wells)
  - `muted` / `muted_foreground` (subtle fills, secondary text)
  - `subtle` / `subtle_foreground` (chips, segmented tracks)
- **Interactive & Status Roles**:
  - `primary` / `primary_foreground` (brand accent fill + ink)
  - `secondary` / `secondary_foreground`
  - `accent` / `accent_foreground` (hover/selected highlight)
  - `destructive` / `destructive_foreground`
  - `success`, `warning`, `info` (each with `solid`, `foreground`, `subtle`, `border`, `text`)
- **Structure & Focus**:
  - `border`, `border_subtle`, `border_strong`, `input`, `ring`
- **Scales**:
  - **Spacing**: `0..96` on Tailwind's 4px base (`spacing-unit` token, density-scaled via `UiDensity`: Compact `0.8x`, Comfortable `1.0x`, Spacious `1.15x`)
  - **Radius**: `none`, `xs`, `sm`, `md`, `lg`, `xl`, `2xl`, `full` (derived from one `--radius` base token like shadcn!)
  - **Typography**: `xs`, `sm`, `base`, `lg`, `xl`, `2xl`, `3xl`, `4xl` + `font-sans`, `font-serif`, `font-mono` (automatically tapered by `TextScale` / Dynamic Type)
  - **Elevation / Shadow**: `none`, `xs`, `sm`, `md`, `lg`, `xl`
  - **Z-Layer**: `base`, `sticky`, `overlay`, `modal`, `popover`, `toast`, `tooltip`

#### 1.2 Open Extensibility (`define_tokens!` + `create_theme!`)

Inspired by StyleX's `defineVars` / `createTheme` and Tailwind v4's `@theme`, apps and modules define domain tokens with the exact same compile-time mechanism:

```rust
define_tokens! {
    pub mod studio_tokens {
        colors {
            sidebar: Color = oklch(0.97, 0.005, 250.0),
            sidebar_foreground: Color = oklch(0.18, 0.01, 250.0),
            xray_panel: Color = oklch(0.65, 0.22, 260.0),
        }
        spacing {
            rail_width: Length = 240.0,
        }
        radius {
            pill: Length = 9999.0,
        }
    }
}

pub const MIDNIGHT_STUDIO: ThemeOverride = create_theme! {
    semantic {
        background: oklch(0.11, 0.015, 260.0),
        primary: oklch(0.72, 0.19, 250.0),
        radius: 10.0,
    }
    studio_tokens {
        sidebar: oklch(0.14, 0.015, 260.0),
        sidebar_foreground: oklch(0.94, 0.005, 260.0),
    }
};
```

Each token gets a deterministic compile-time `TokenId(Key64)` (`const fn xxh64`) plus dense slot index for built-in semantic tokens (O(1) array lookup; zero hashing on hot paths!).

#### 1.3 Compile-Time CSS `@theme` / `@variant` Importer

Users can paste any shadcn or Tailwind v4 CSS theme directly:

```rust
pub const MY_THEME: ThemePack = include_css_theme!("assets/theme.css");
```

Supported CSS subset parsed at compile time by `nativeview-style-syntax`:
- `@theme` and `@theme inline` token declarations (`--color-*`, `--radius*`, `--spacing*`, `--font-*`, `--text-*`, `--shadow-*`)
- `:root`, `.dark`, `[data-theme="..."]`, and `@variant <name>` (Uniwind / Tailwind v4 style)
- Color literals: `oklch(...)`, `oklab(...)`, `hsl(...)`, `rgb(...)`, `#hex`, `light-dark(a, b)`, `color-mix(in oklch|oklab|srgb, a pct%, b)`, and `var(--other-token)` (resolved/validated at compile time!)
- Unknown/unsupported CSS constructs produce clear compile-time diagnostics (file:line:col).

#### 1.4 Scoped Themes & Token Escape Hatch

```rust
view! {
    ScopedTheme(theme: ThemePreset::SHADCN_LIGHT) {
        Node(class: "bg-background text-foreground p-4") {
            ScopedTheme(override_with: MIDNIGHT_STUDIO) {
                // Nearest ScopedTheme wins — zero prop drilling!
                Node(class: "bg-background text-foreground rounded-lg p-4") {
                    "Isolated dark card"
                }
            }
        }
    }
}
```

For Canvas / SVG / Charts / Shaders (Uniwind `useCSSVariable` equivalent):

```rust
let primary = use_token(tok::PRIMARY); // ColorRgba, subscribes to nearest ThemeScope
```

#### 1.5 Hybrid Two-Phase Resolution Strategy

- **Phase 1 (Immediate, all 9+ hosts, zero ABI churn)**:
  - A compiled style is a `StyleSpec`: either `StyleSpec::Static(&'static PackedStyle)` (zero theme tokens, zero reactive subscription, written in one `apply_row_patch` with O(1) `ptr_eq` skip) or `StyleSpec::Themed(StyleExprId, fn(&ThemeEnv) -> TypedStyle)`.
  - Each `ThemeScope` maintains an epoch `u64` and a small `RefCell<FxHashMap<(StyleExprId, u64), Arc<PackedStyle>>>` cache (keyed by style ID + variant bits + theme epoch).
  - 1,000 identical cards sharing the same `class:` / `recipe!` compute the resolved `PackedStyle` **once per theme switch** and reuse the same `Arc<PackedStyle>` with zero per-node closure allocation!
- **Phase 2 (Optional Store/CSS-Var Lowering, profile-gated)**:
  - Lower built-in `TokenId` references into a flat `ThemeTable` resource + Web `:root` / `[data-nv-theme]` CSS custom properties (`--nv-primary`, etc.) for zero-JS Web SSR theme switching and zero-Rust-reconciliation theme flips on Skia/Native.
  - Because `ColorExpr` and `TokenRef` are already first-class in Phase 1, Phase 2 is a pure internal lowering optimization with zero public API breakage.

---

### Layer 2: Engine Primitives (`core/tables`, `core/style`, `core/layout`, `backends/web`)

#### 2.1 Zero-Rerender Interactive, Semantic & Group States

`StateRules` ALREADY serializes its rule mask as `u32` (`[count, (state_bits_u32, patch_words_len, patch_words...)*]`). Widening `InteractionState` from `u8` to `u32` requires **zero wire format break** and **zero extra core tables**:

```rust
// Existing bits 0..=5 (unchanged bit positions & cascade order!)
const HOVER          = 1 << 0;
const FOCUS          = 1 << 1;
const FOCUS_VISIBLE  = 1 << 2;
const ACTIVE         = 1 << 3;
const DRAG_OVER      = 1 << 4;
const DISABLED       = 1 << 5;

// New live engine bit (bit 6): true when self or any descendant has focus
const FOCUS_WITHIN   = 1 << 6;

// New semantic UI state bits (bits 8..=13): driven by node ARIA/state flags
const CHECKED        = 1 << 8;  // checked:
const SELECTED       = 1 << 9;  // selected:
const OPEN           = 1 << 10; // open: / data-[state=open]:
const INVALID        = 1 << 11; // invalid: / aria-invalid:
const READ_ONLY      = 1 << 12; // read-only:
const INDETERMINATE  = 1 << 13; // indeterminate:

// New ancestor group bits (bits 16..=21): propagated from nearest `is_group` ancestor
const GROUP_HOVER         = 1 << 16; // group-hover:
const GROUP_FOCUS         = 1 << 17; // group-focus:
const GROUP_FOCUS_VISIBLE = 1 << 18; // group-focus-visible:
const GROUP_FOCUS_WITHIN  = 1 << 19; // group-focus-within:
const GROUP_ACTIVE        = 1 << 20; // group-active:
const GROUP_OPEN          = 1 << 21; // group-open:
const GROUP_DISABLED      = 1 << 22; // group-disabled:
```

- **Storage cost on `Interaction` table**: `Interaction` currently packs 30/32 bits in its `semantics|events` word (5 words total). Adding `is_group: bool` (1 bit) keeps it at **31/32 bits — literally 0 extra words!** Semantic UI states (`CHECKED`, `SELECTED`, `OPEN`, `INVALID`) are already stored on `Accessibility` (`aria_checked`, `aria_selected`, `aria_expanded`, `aria_invalid`) and can also be mirrored via a lightweight helper so headless controls set ARIA + visual state in one atomic write!
- **Evaluation cost**:
  - `InteractionTracker` already tracks focused node + ancestor chain; updating `FOCUS_WITHIN` walks at most tree depth (~10 hops) on focus change.
  - `StyleCascade` propagates a single `u8` group-state mask down the tree when crossing `is_group == true` nodes — O(1) bitwise ops, 0 heap allocations.
  - `WebBackend` (`packages/backends/web/src/css/state/mod.rs`) compiles these directly to native CSS selectors (`:focus-within`, `[aria-checked="true"]`, `[aria-selected="true"]`, `[aria-expanded="true"]`, `[aria-invalid="true"]`, `.nv-grp:hover .nv-s-xxxx`).

#### 2.2 Platform, Environment & Adaptive Modifiers

- **Platform prefixes**: `ios:`, `android:`, `macos:`, `windows:`, `linux:`, `web:`, `desktop:`, `mobile:`, `tv:`
  - Resolved statically via `#[cfg(target_os = ...)]` / `#[cfg(target_arch = "wasm32")]` where compile-time known, OR against host `RuntimePlatform` trait (for headless/preview emulation & cross-host testing) with zero overhead on the compiled target!
- **Environment & accessibility prefixes**:
  - `dark:`, `light:` (respects nearest `ScopedTheme` polarity, NOT just OS media query — fixing Tailwind's classic dark-card-in-light-page mismatch!)
  - `hc:` / `high-contrast:` (follows `ContrastLevel::High`)
  - `motion-reduce:`, `motion-safe:` (existing `MediaQuery::reduced_motion()`)
  - `pointer-coarse:`, `pointer-fine:` (existing `MediaPointer`)
  - `rtl:`, `ltr:` (follows `LayoutDirection`)
- **Viewport & Container prefixes**:
  - Viewport: `sm:` (640), `md:` (768), `lg:` (1024), `xl:` (1280), `2xl:` (1536), `max-md:`, `min-[500px]:` → lowers directly to existing 8-byte `MediaQuery` / `ResponsiveRules`!
  - Container: `@container`, `@container/sidebar`, `@xs:`, `@sm:`, `@md:`, `@lg:`, `@md/sidebar:`, `@[420px]:`, `@anchored-flip-block:` → lowers directly to existing `ContainerQuery` / `ContainerRules`!
- **Runtime Environment Lengths**:
  - `pt-safe`, `pb-safe`, `pl-safe`, `pr-safe`, `p-safe`, `pb-kb` (safe-area & keyboard insets via `use_safe_area_insets` / `env(safe-area-inset-*)` on Web)
  - `border-hairline` (`1.0 / dpr` logical px, clamped to sensible min)
  - `rem` typography/spacing following OS `TextScale` (Dynamic Type)

#### 2.3 Declarative Transitions via `StyleExtension` (Zero Core→Motion Coupling)

To preserve `[INV:module-and-host-boundaries]` (`core/style` never depends on `packages/modules/motion`):
- `TypedStyle` already has `StyleExtension`!
- `nativeview-motion` registers a `MotionStyleExt` trait + `StyleExtension` payload for `transition-colors`, `transition-transform`, `transition-opacity`, `transition-all`, `duration-150`, `ease-out`, `spring-snappy`, and `starting:opacity-0` / `starting:scale-95`.
- When the `motion` feature is enabled in `nativeview` / `ui`, `tw!` / `class:` lowers transition utilities straight into `MotionStyleExt`; when disabled, it emits a clear compile-time feature diagnostic.

---

### Layer 3: Dual Compile-Time Authoring Frontends

#### 3.1 Frontend A — `class:` in `view!` & `tw!(...)` (Compile-Time Parsed)

```rust
view! {
    Node(
        class: "group flex-row items-center justify-between gap-3 px-4 py-2.5
                rounded-lg bg-card text-card-foreground border border-border
                hover:bg-accent/50 focus-visible:ring-2 focus-visible:ring-ring
                data-[state=open]:border-primary
                ios:pt-safe md:px-6 @md/sidebar:gap-4"
    ) {
        Text(
            "Workspace",
            class: "text-sm font-semibold text-foreground group-hover:text-primary"
        )
    }
}
```

**How it compiles (zero runtime string parsing):**
1. Inside `view!`, when `class:` receives a string literal, `view-macros` invokes `nativeview_style_syntax::parse_classes(...)` at compile time.
2. Every token is parsed, validated, and checked against the utility grammar:
   - Unknown classes fail compilation with span-accurate errors and edit-distance suggestions (`unknown utility 'item-center' — did you mean 'items-center'?`).
   - Unsupported CSS utilities (e.g. `float-left`) fail or warn cleanly with actionable alternatives.
3. Static-only classes (no theme tokens, no safe-area/env tokens) lower into a **`const` `PackedStyle`** (`&'static [u32]` `RowPatch` words) — **0 heap allocations, 0 closures, 1 `apply_row_patch` call**.
4. Token-referencing classes lower into a cached `StyleSpec::Themed(...)` resolved once per `(id, theme_epoch)` in `ThemeScope` — **0 manual `use_theme()` closures**.
5. Dynamic / conditional composition (`cn(...)` without string parsing!):
   ```rust
   Node(class: (
       tw!("flex-row items-center px-3 py-1.5 rounded-md"),
       is_active.then(|| tw!("bg-primary text-primary-foreground")),
       custom_style, // any TypedStyle or StyleSpec!
   ))
   ```
   Tuple / `StyleList` merges left-to-right via O(1) `TypedStyle::merge` bitmasks — deterministic last-writer-wins with zero regex or string allocation!

#### 3.2 Frontend B — Enhanced Typed Rust Builder (`TypedStyle`)

For developers who prefer pure Rust autocomplete, numeric math, or structured style helpers:

```rust
let card = TypedStyle::col()
    .p(4)                                     // spacing scale step (4 * unit = 16px, density-aware)
    .gap(3)
    .rounded(Radius::Lg)
    .bg(tok::CARD)                            // TokenRef (theme-aware!)
    .border(1.0, tok::BORDER)
    .hover(|s| s.bg(tok::ACCENT.alpha(0.5)))  // SAME builder API, not a different PendingStylePatch!
    .focus_visible(|s| s.ring(2.0, tok::RING))
    .on_open(|s| s.border_color(tok::PRIMARY))
    .md(|s| s.px(6))
    .ios(|s| s.pt_safe());
```

Because `tw!(...)` returns the exact same `StyleSpec` / `TypedStyle` family, developers can mix both freely:

```rust
tw!("flex-row items-center gap-2 rounded-lg").bg(tok::CARD).height_px(computed_h)
```

---

### Layer 4: Typed Multi-Part Slot Recipes (`recipe!`)

Combines `tailwind-variants` (`slots`, `variants`, `compound_variants`, `compound_slots`, `extend`) + Panda CSS (`sva`) with compile-time Rust enums and O(1) bitmask merges:

```rust
recipe! {
    pub struct ButtonRecipe {
        slots: { root, label, icon, spinner },
        base: {
            root: "inline-flex flex-row items-center justify-center gap-2 rounded-md
                   cursor-pointer focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2
                   disabled:opacity-50 disabled:pointer-events-none",
            label: "font-semibold text-center shrink min-w-0",
            icon: "shrink-0",
            spinner: "shrink-0",
        },
        variants: {
            variant: {
                Primary     => { root: "bg-primary hover:bg-primary/90 active:bg-primary/80", label: "text-primary-foreground" },
                Destructive => { root: "bg-destructive hover:bg-destructive/90", label: "text-destructive-foreground" },
                Secondary   => { root: "bg-secondary border border-border hover:bg-secondary/80", label: "text-secondary-foreground" },
                Outline     => { root: "bg-background border border-input hover:bg-accent", label: "text-foreground hover:text-accent-foreground" },
                Ghost       => { root: "hover:bg-accent", label: "text-foreground" },
            },
            size: {
                Sm => { root: "min-h-8 px-3 py-1", label: "text-xs" },
                Md => { root: "min-h-9 px-4 py-2", label: "text-sm" },
                Lg => { root: "min-h-11 px-6 py-2.5", label: "text-base" },
            },
            loading: {
                true => { root: "opacity-70 pointer-events-none" },
            },
        },
        compound_slots: [
            { slots: [label, icon], when: { variant: Primary, size: Lg }, class: "tracking-tight" },
        ],
        default_variants: {
            variant: Primary,
            size: Md,
            loading: false,
        },
    }
}
```

**Composition & overrides at every level:**
1. **Recipe inheritance (`extend`)**:
   ```rust
   recipe! {
       pub struct PillButtonRecipe extends ButtonRecipe {
           base: { root: "rounded-full" },
           variants: {
               variant: {
                   Brand => { root: "bg-brand hover:bg-brand/90", label: "text-brand-foreground" },
               }
           }
       }
   }
   ```
2. **Global or subtree skinning (`RecipeTheme`)**: Override `ButtonRecipe` (or an entire preset like `Preset::Shadcn` / `Preset::Editorial` / `Preset::Precision`) inside `ScopedTheme` without touching call sites.
3. **Call-site overrides**:
   ```rust
   view! {
       Button(
           variant: ButtonVariant::Primary,
           class: "w-full",
           slots: ButtonSlots { label: tw!("uppercase tracking-wider"), ..Default::default() },
       ) { "Deploy" }
   }
   ```
4. **Web `data-slot` emission**: Each slot emits `data-slot="button-root"` / `data-slot="button-label"` on Web DOM (and debug metadata in Inspector) for clean debugging and testing.

---

### Layer 5: Headless Primitives, Theme Presets & `nv add` CLI

1. **Headless Core (`nativeview_ui::primitives`)**:
   - Owns ARIA semantics, keyboard navigation, focus trapping, roving focus, typeahead, overlay positioning, gesture/press handling, and form state — and writes semantic UI states (`OPEN`, `CHECKED`, `SELECTED`, `INVALID`, `DISABLED`) onto nodes.
2. **Styled Components (`nativeview_ui::components`)**:
   - Thin wrappers binding each headless primitive's slots to its `Recipe` (fetched from the active `RecipeTheme`, defaulting to the built-in recipe).
   - Ships curated, contrast-verified presets (`Precision`, `Shadcn`, `Editorial`, `HighContrast`) so apps look sharp out-of-the-box and can switch aesthetic language in one line.
3. **CLI Ownership Workflow (`packages/tools/cli`)**:
   - `nv add button dialog select` — copies the clean `recipe!` + thin component wrapper into the user's `src/ui/` crate while continuing to import the maintained headless primitive from `nativeview_ui::primitives`.
   - `nv theme import globals.css` — validates and converts (or wires via `include_css_theme!`) a Tailwind v4 / shadcn CSS theme into Rust tokens, checking WCAG/APCA contrast ratios automatically.

---

## 5. Performance Budget & Mechanical Invariants

### Performance Budgets (Verified via Criterion + `CountingAlloc`)

- **Runtime CSS parsing**: **0 bytes / 0 cycles** (all `tw!`, `class:`, `include_css_theme!`, and `recipe!` parsing runs at Rust compile time).
- **Static `class:` mount**: **0 heap allocations**, single `RowPatch` apply via `const` `PackedStyle`.
- **Steady-state themed render & theme switch**: **O(unique recipes)** allocations on theme epoch change, **0 allocations** on steady-state frame/scroll/hover/open/group-hover transitions.
- **Interaction / semantic / group state transitions**: **0 component re-renders**, **0 heap allocations** in `StyleCascade` and `InteractionTracker`.
- **Binary size delta**: **< 80 KiB** release binary delta (vs `nucss`'s +3.2–3.3 MB) because parsers live in proc-macro/build crates and never link into app binaries.

### New Mechanical Invariants (`packages/tools/arch-invariants`)

- `[INV:zero-runtime-class-parsing]`: `nativeview-style-syntax` is never a runtime dependency of `nativeview-core` / `nativeview-ui` / backends (proc-macro & CLI only).
- `[INV:interaction-zero-word-growth]`: `Interaction` remains 5 words (`Interaction::DESC.defaults.len() == 5`).
- `[INV:style-cascade-zero-alloc]`: `CountingAlloc` test covering `FOCUS_WITHIN`, `OPEN`/`CHECKED`/`SELECTED`/`INVALID`, and `GROUP_*` cascade evaluation across Skia, Headless, and `libnv_runtime`.
- Generated parity matrix `docs/STYLE-SUPPORT.md` locked by an automated check test (every utility & modifier tested across Web + Skia + Headless).

---

## 6. Phased Delivery Plan (Small Landable Slices)

Each slice is independently shippable, tested across affected suites, and verified live on runnable hosts:

- **S0 — Engine State & Group Primitives (`core/tables`, `core/engine`, `core/layout`, `core/runtime`, `backends/web`)**:
  - Widen `InteractionState` (`u8` → `u32`, wire-compatible), add `FOCUS_WITHIN`, `CHECKED`, `SELECTED`, `OPEN`, `INVALID`, `READ_ONLY`, `INDETERMINATE`, `GROUP_*`.
  - Pack `is_group: bool` into `Interaction` (0 extra words).
  - Resolve in `InteractionTracker` + `StyleCascade` + Web CSS state compiler + `CountingAlloc` zero-alloc guards + live Web/Skia tests.
- **S1 — Open Token Contract & `PackedStyle` (`core/style`)**:
  - `TokenId`, `TokenRef`, `ColorExpr` (OKLCH `mix`, `light_dark`, `SystemColor`), `LengthExpr` (`SafeArea`, `Keyboard`, `Hairline`, `Rem`, `Calc`), `ThemeValues` / `TokenContract`, `PackedStyle` (`RowPatch` pre-bake), unified `TypedStyle` builder (`.hover(|s| ...)`, `.md(|s| ...)`, `.ios(|s| ...)`, `.on_open(|s| ...)`).
- **S2 — Compile-Time Utility & CSS Theme Parser (`core/style-syntax` + `core/style-macros`)**:
  - Full Tailwind v4 + Uniwind utility grammar (`layout`, `flex`, `grid`, `spacing`, `sizing`, `colors` + `/opacity`, `borders`, `radius`, `typography`, `shadows`, `transforms`, `overflow`, `cursor`, `ring`/`outline`, arbitrary `[...]`, variants `hover:`, `focus-visible:`, `active:`, `disabled:`, `open:`, `checked:`, `selected:`, `invalid:`, `group-*:`, `dark:`, `md:`, `@md/name:`, `ios:`/`android:`/`web:`/`macos:`/`windows:`/`tv:`, `rtl:`, `motion-reduce:`).
  - `tw!(...)`, `define_tokens!`, `create_theme!`, `include_css_theme!(...)`, plus fuzzy typo diagnostics and generated `docs/STYLE-SUPPORT.md`.
- **S3 — `view!` Integration & Theme-Cached Scoped Resolution (`core/view` + `core/view-macros`)**:
  - First-class `class:` prop in `view!`, `ScopedTheme`, `ThemeStyleCache` (O(1) per-epoch `Arc<PackedStyle>` reuse), `use_token(...)`, `StyleList` O(1) bitmask merge.
- **S4 — Typed Slot Recipes (`recipe!` in `core/style` + `core/style-macros`)**:
  - `slots`, `base`, `variants`, `default_variants`, `compound_variants`, `compound_slots`, `extend`, `RecipeTheme`, per-slot overrides, Web `data-slot` emission.
- **S5 — `nativeview-ui` Migration & Dogfooding**:
  - Bridge `nativeview_ui::Theme` onto `TokenContract` (keeping all WCAG/APCA contrast invariants green), migrate core components (`Button`, `Badge`, `Card`, `Input`, `Dialog`, `Tabs`, `Select`, `Switch`, `Checkbox`) to headless primitives + `recipe!` skins, ship `Precision` + `Shadcn` + `Editorial` + `Soft` + `HighContrast` presets, and visually verify live on Web Chrome CDP and Skia desktop.
- **S6 — CLI Ownership & Motion Integration (`packages/tools/cli` + `packages/modules/motion`)**:
  - `nv add <component>` and `nv theme import <file.css>` commands.
  - Opt-in `MotionStyleExt` for `transition-*`, `duration-*`, `ease-*`, `starting:*`.
- **S7 — Store-Native Semantic Token Palette & Web CSS `var(--nv-*)` Lowering (Landed)**:
  - Compact `TokenTable` (`TokenPalette`, `SemanticColorSlot`, `SemanticColorBindings`) owned by `NodeStore` with zero per-node core-table word growth; O(1) zero-alloc palette flips in `ScopedTheme`, `StyleSpec::Semantic` zero-effect mounting, `core/layout` + `core/compositor` resolution, and Web `:root` / diff-only `[data-nv-theme="<id>"]` + `var(--nv-*)` / `color-mix(...)` lowering across SSR, streaming SSR, and live DOM.
