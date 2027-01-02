# Styling Support Reference

This document specifies the utility classes, variant prefixes, semantic color tokens, and CSS `@theme` / `@variant` constructs parsed at compile time by `nativeview-style-syntax`.

All examples in this file are verified mechanically by `packages/core/style-syntax/tests/suite/support_doc.rs` against `parse_classes` and `parse_css_theme`. Utility and stylesheet parsing runs at Rust compile time or in CLI tooling only (`[INV:zero-runtime-class-parsing]`); no string parser ships in app runtime binaries.

---

## 1. Utility Families

### Layout, Display & Scopes

| Feature | Examples |
| :--- | :--- |
| Display | `flex` `inline-flex` `grid` `block` `contents` `hidden` |
| Group & peer scopes | `group` `group/card` `peer` `peer/toggle` |
| Container query host | `@container` `@container/sidebar` `@container-size` `@container-size/panel` |

### Positioning, Insets & Z-Index

| Feature | Examples |
| :--- | :--- |
| Position | `relative` `absolute` `fixed` `sticky` `static` |
| Physical & logical insets | `inset-0` `inset-x-4` `inset-y-2` `top-4` `right-2` `bottom-0` `left-1/2` `start-4` `end-0` `-top-2` `top-[12px]` `inset-auto` |
| Z-index | `z-0` `z-10` `z-50` `-z-10` `z-auto` `z-[100]` |

### Flexbox & Alignment

| Feature | Examples |
| :--- | :--- |
| Direction | `flex-row` `flex-col` `flex-row-reverse` `flex-col-reverse` |
| Wrap | `flex-wrap` `flex-nowrap` `flex-wrap-reverse` |
| Shorthand | `flex-1` `flex-auto` `flex-initial` `flex-none` |
| Grow & shrink | `grow` `grow-0` `grow-2` `grow-[1.5]` `shrink` `shrink-0` `shrink-2` `shrink-[0.5]` |
| Flex basis | `basis-auto` `basis-full` `basis-1/2` `basis-64` `basis-[240px]` |
| Cross-axis alignment | `items-start` `items-end` `items-center` `items-baseline` `items-stretch` |
| Self alignment | `self-auto` `self-start` `self-end` `self-center` `self-baseline` `self-stretch` |
| Main-axis distribution | `justify-start` `justify-end` `justify-center` `justify-between` `justify-around` `justify-evenly` `justify-stretch` `justify-normal` |
| Gap | `gap-2` `gap-x-4` `gap-y-3` `gap-px` `gap-[10px]` `gap-(--gutter)` |

### CSS Grid

| Feature | Examples |
| :--- | :--- |
| Column & row tracks | `grid-cols-3` `grid-cols-none` `grid-cols-subgrid` `grid-cols-[200px_1fr]` `grid-cols-[repeat(auto-fill,minmax(min(240px,100%),1fr))]` `grid-cols-[repeat(auto-fit,minmax(120px,1fr))]` `grid-rows-2` `grid-rows-none` `grid-rows-subgrid` `grid-rows-[auto_1fr]` |
| Auto tracks & flow | `auto-rows-auto` `auto-rows-fr` `auto-rows-[minmax(60px,auto)]` `auto-cols-auto` `auto-cols-fr` `grid-flow-row` `grid-flow-col` `grid-flow-row-dense` `grid-flow-col-dense` |
| Track spans | `col-span-2` `col-span-full` `col-span-auto` `col-span-[3]` `row-span-2` `row-span-full` `row-span-auto` |
| Grid line placement | `col-start-1` `col-end-4` `col-start-auto` `-col-end-1` `col-start-[2]` `row-start-1` `row-end-3` `row-end-auto` `-row-end-1` |

### Sizing, Viewport/Intrinsic Units, `calc()` & Aspect Ratio

| Feature | Examples |
| :--- | :--- |
| Width & height | `w-full` `w-auto` `w-screen` `w-fit` `w-min` `w-max` `w-px` `w-1/2` `w-64` `w-md` `w-[280px]` `w-(--rail-width)` `h-full` `h-screen` `h-10` `h-[44px]` `size-8` `size-full` `size-screen` |
| Viewport & intrinsic bounds | `min-w-0` `min-w-min` `min-w-full` `max-w-max` `max-w-3xs` `max-w-lg` `max-w-prose` `max-w-none` `min-h-screen` `min-h-dvh` `min-h-svh` `max-h-lvh` `max-h-[80vh]` `max-h-none` |
| Layout expressions (`calc()` / `clamp()`) | `w-[calc(100%-24px)]` `h-[clamp(32px,4vh,44px)]` `top-[calc(100%-24px)]` `pt-[clamp(12px,4vw,32px)]` |
| Aspect ratio | `aspect-square` `aspect-video` `aspect-auto` `aspect-[4/3]` `aspect-[1.5]` |

### Spacing (Padding & Margin)

| Feature | Examples |
| :--- | :--- |
| Padding (physical & logical) | `p-4` `px-4` `py-2.5` `pt-2` `pr-3` `pb-2` `pl-3` `ps-4` `pe-4` `p-px` `p-[13px]` `p-(--card-pad)` |
| Safe-area & keyboard insets | `p-safe` `pt-safe` `pr-safe` `pb-safe` `pl-safe` `pb-kb` |
| Margin (physical, logical & negative) | `m-4` `mx-auto` `my-2` `mt-4` `mr-2` `mb-4` `ml-2` `ms-2` `me-2` `-mt-2` `-mx-4` `m-[10px]` |

### Borders, Corner Radius, Outline, Focus Ring & Dividers

| Feature | Examples |
| :--- | :--- |
| Border width & hairline | `border` `border-0` `border-2` `border-4` `border-hairline` `border-[3px]` |
| Per-side borders & styles | `border-t-4` `border-r-2` `border-b-4` `border-l-2` `border-x-2` `border-y-2` `border-s-2` `border-e-2` `border-t-primary` `border-solid` `border-dashed` `border-dotted` `border-double` `border-none` `border-t-dashed` |
| Border radius (uniform, side, corner, logical) | `rounded` `rounded-none` `rounded-xs` `rounded-sm` `rounded-md` `rounded-lg` `rounded-xl` `rounded-2xl` `rounded-3xl` `rounded-full` `rounded-[10px]` `rounded-t-2xl` `rounded-b-lg` `rounded-l-md` `rounded-r-md` `rounded-s-xl` `rounded-e-xl` `rounded-tl-xl` `rounded-tr-xl` `rounded-br-xl` `rounded-bl-xl` `rounded-ss-lg` `rounded-se-lg` `rounded-ee-lg` `rounded-es-lg` |
| Composable corner shape | `corner-round` `corner-squircle` `corner-bevel` `corner-scoop` `corner-notch` `corner-square` `corner-tl-scoop` `hover:corner-scoop` |
| Outline (layout-neutral focus ring) | `outline` `outline-none` `outline-0` `outline-1` `outline-2` `outline-[3px]` `outline-solid` `outline-dashed` `outline-dotted` `outline-double` `outline-ring` `outline-offset-2` `-outline-offset-1` `outline-offset-[3px]` |
| Decoupled ring & inset ring | `ring` `ring-0` `ring-1` `ring-2` `ring-4` `ring-[3px]` `ring-inset` `ring-ring` `ring-primary` `ring-offset-0` `ring-offset-2` `ring-offset-[3px]` `ring-offset-background` |
| Child dividers (`divide-*`) | `divide-x` `divide-x-2` `divide-y` `divide-y-2` `divide-y-reverse` `divide-solid` `divide-dashed` `divide-dotted` `divide-double` `divide-none` `divide-border` |

### Typography

| Feature | Examples |
| :--- | :--- |
| Font size & inline leading | `text-xs` `text-sm` `text-base` `text-lg` `text-xl` `text-2xl` `text-3xl` `text-4xl` `text-5xl` `text-6xl` `text-7xl` `text-8xl` `text-9xl` `text-[15px]` `text-sm/6` `text-base/relaxed` `text-[15px]/[22px]` |
| Font weight | `font-thin` `font-extralight` `font-light` `font-normal` `font-medium` `font-semibold` `font-bold` `font-extrabold` `font-black` `font-[450]` |
| Font family & style | `font-sans` `font-serif` `font-mono` `italic` `not-italic` |
| Line height | `leading-none` `leading-tight` `leading-snug` `leading-normal` `leading-relaxed` `leading-loose` `leading-6` `leading-[1.4]` `leading-[22px]` |
| Letter spacing | `tracking-tighter` `tracking-tight` `tracking-normal` `tracking-wide` `tracking-wider` `tracking-widest` `tracking-[0.04em]` |
| Text alignment | `text-left` `text-center` `text-right` `text-justify` `text-start` `text-end` |
| Decoration, style & case | `underline` `line-through` `no-underline` `overline` `decoration-solid` `decoration-double` `decoration-dotted` `decoration-dashed` `decoration-wavy` `decoration-primary/40` `decoration-current` `decoration-2` `decoration-[0.1em]` `decoration-auto` `underline-offset-4` `-underline-offset-1` `underline-offset-auto` `uppercase` `lowercase` `capitalize` `normal-case` |
| Wrapping, truncation & selection | `whitespace-normal` `whitespace-nowrap` `whitespace-pre` `whitespace-pre-line` `whitespace-pre-wrap` `whitespace-break-spaces` `break-normal` `break-words` `break-all` `break-keep` `truncate` `select-none` `select-text` `select-all` `select-auto` |

### Effects, Overflow, Interaction, 2D/3D Transforms & Visibility

| Feature | Examples |
| :--- | :--- |
| Opacity | `opacity-0` `opacity-50` `opacity-100` `opacity-[0.45]` `opacity-[80%]` |
| Box shadow | `shadow` `shadow-none` `shadow-2xs` `shadow-xs` `shadow-sm` `shadow-md` `shadow-lg` `shadow-xl` `shadow-2xl` |
| Filter | `blur-sm` `blur-[6px]` `blur-none` `brightness-125` `contrast-150` `grayscale` `grayscale-50` `hue-rotate-90` `-hue-rotate-15` `invert` `saturate-150` `sepia` `drop-shadow-md` `drop-shadow-none` `filter-none` |
| Backdrop filter | `backdrop-blur-md` `backdrop-brightness-110` `backdrop-saturate-150` `backdrop-grayscale` `backdrop-opacity-50` `backdrop-filter-none` |
| Overflow & overscroll | `overflow-auto` `overflow-hidden` `overflow-clip` `overflow-visible` `overflow-scroll` `overflow-x-auto` `overflow-y-hidden` `overscroll-auto` `overscroll-contain` `overscroll-none` `overscroll-x-contain` `overscroll-y-none` `scrollbar-auto` `scrollbar-always` `scrollbar-none` |
| Scroll snap | `snap-none` `snap-x` `snap-y` `snap-both` `snap-mandatory` `snap-proximity` `snap-start` `snap-center` `snap-end` `snap-align-none` `snap-normal` `snap-always` `scroll-p-4` `scroll-px-6` `scroll-py-4` `scroll-pt-2` `scroll-pr-2` `scroll-pb-2` `scroll-pl-2` |
| Fading scroll edges | `fading-edge-none` `fading-edge-0` `fading-edge-4` `fading-edge-6` `fading-edge-[24px]` `fading-edge-[1.5rem]` `fading-edge-(--fade)` |
| Cursor | `cursor-auto` `cursor-default` `cursor-pointer` `cursor-text` `cursor-grab` `cursor-grabbing` `cursor-not-allowed` `cursor-col-resize` `cursor-row-resize` `cursor-wait` `cursor-move` `cursor-crosshair` |
| Pointer & touch policy | `pointer-events-none` `pointer-events-auto` `touch-auto` `touch-none` `touch-pan-x` `touch-pan-y` `touch-manipulation` `touch-pinch-zoom` |
| Conic gradients & stops | `bg-conic` `bg-conic-90` `-bg-conic-45` `bg-conic-[from_45deg,#ef4444_0%,#3b82f6_100%]` `from-red-500` `via-emerald-500` `to-blue-500` `from-10%` `via-50%` `to-90%` |
| Blend modes | `mix-blend-normal` `mix-blend-multiply` `mix-blend-screen` `mix-blend-overlay` `mix-blend-darken` `mix-blend-lighten` `mix-blend-color-dodge` `mix-blend-color-burn` `mix-blend-hard-light` `mix-blend-soft-light` `mix-blend-difference` `mix-blend-exclusion` `mix-blend-hue` `mix-blend-saturation` `mix-blend-color` `mix-blend-luminosity` `mix-blend-plus-lighter` |
| Masks (alpha & luminance) | `mask-none` `mask-alpha` `mask-luminance` `mask-b-from-40%` `mask-t-to-80%` `mask-x-from-20%` `mask-y-from-15%` `mask-linear-45` `-mask-linear-45` `mask-radial` `mask-radial-at-center` `mask-conic` `mask-b-from-white` `mask-b-to-black` |
| 2D & 3D transforms & skew | `scale-95` `scale-110` `scale-x-90` `scale-y-105` `-scale-100` `scale-[1.15]` `rotate-45` `-rotate-90` `rotate-[12deg]` `rotate-x-45` `-rotate-x-12` `rotate-y-180` `-rotate-y-[30deg]` `rotate-z-90` `skew-x-6` `-skew-y-3` `skew-x-[12deg]` `translate-x-4` `-translate-y-2` `translate-x-1/2` `translate-y-[12px]` `translate-z-4` `-translate-z-[24px]` |
| Perspective & 3D context | `perspective-dramatic` `perspective-near` `perspective-normal` `perspective-midrange` `perspective-distant` `perspective-none` `perspective-500` `perspective-[800px]` `perspective-origin-center` `perspective-origin-top-left` `transform-3d` `transform-flat` `backface-hidden` `backface-visible` |
| Transform origin | `origin-center` `origin-top` `origin-top-right` `origin-right` `origin-bottom-right` `origin-bottom` `origin-bottom-left` `origin-left` `origin-top-left` |
| Visibility & isolation | `visible` `invisible` `collapse` `isolate` `isolation-auto` |

### Declarative Transitions (`tw!` & `TypedStyle` + `nativeview-motion`)

| Feature | Examples |
| :--- | :--- |
| Transition target | `transition` `transition-colors` `transition-opacity` `transition-transform` `transition-shadow` `transition-shape` `transition-filter` `transition-all` `transition-none` |
| Duration | `duration-75` `duration-150` `duration-300` `duration-[250ms]` `duration-[0.25s]` |
| Delay | `delay-0` `delay-75` `delay-150` `delay-300` `delay-[250ms]` `delay-[0.25s]` |
| Easing | `ease-linear` `ease-in` `ease-out` `ease-in-out` `ease-[cubic-bezier(0.4,0,0.2,1)]` |
| Entry starting state | `starting:opacity-0` `starting:scale-95` `starting:translate-x-4` `starting:-translate-y-2` |
| Keyframe animation preset | `animate-none` `animate-spin` `animate-pulse` `animate-bounce` `animate-ping` |

`tw!` and `TypedStyle` directly support `.transition_colors()`, `.transition_transform()`, `.transition_opacity()`, `.transition_layout()`, `.transition_all()`, `.transition_none()`, `.duration_ms(u32)`, `.delay_ms(u32)`, `.ease_*()`, `.spring_snappy()`, `.spring_gentle()`, `.spring_bouncy()`, `.starting_opacity(f32)`, `.starting_scale(f32)`, `.starting_translate_x(f32)`, and `.starting_translate_y(f32)`. Installing `DeclarativeMotionTickHook`, `MotionWebSystem`, or `MotionDriver` (or calling `nativeview_motion::register_motion_style_hook()`) wires `nv.motion` writes automatically; `TypedStyleMotionExt::starting_pose()` extracts the entry `MotionPose`. Custom keyframes (`AnimationSpec` with `KeyframeStep`s) attach through `nativeview_motion::write_animations` or the `view!` modifier `.animate(...)` (`NodeMotionExt`, `feature = "view"`).

`animate-*` lowers to `.animate_none()`, `.animate_spin()`, `.animate_pulse()`, `.animate_bounce()`, `.animate_ping()` (or `.animate_preset(AnimationPreset)`) and is stored as `MotionStyleSpec::animation`; a later `animate-none` layer overrides an earlier preset in `cn(...)`. `nativeview-motion` writes the preset to the node's `nv.motion` animations (`AnimationSpec::spin()` / `pulse()` / `bounce()` / `ping()`), which play on every native host, on Skia, and as CSS `@keyframes` on the Web. `animate-bounce` moves by 25 % of the node's own height, as in Tailwind CSS. Under reduced motion the infinite presets are removed (`ReducedMotionBehavior::InstantEnd`). As in Tailwind CSS, `duration-*`, `delay-*`, and `ease-*` set the transition timing only; they do not change the timing of `animate-*` presets.

`starting:*` utilities are written as the node's `nv.motion` starting pose: a node created with that style shows the pose on its first frame and transitions to its authored values (CSS `@starting-style` on the Web), with no `trigger_enter` call. The starting channels also add their `opacity` / `transform` transitions automatically.

Motion utilities (`transition-*`, `duration-*`, `delay-*`, `ease-*`, `animate-*`) work both unconditionally and under any variant — including state (`hover:transition-colors`, `hover:animate-pulse`, `data-[state=open]:duration-300`), viewport (`md:duration-300`), container (`@md/card:transition-transform`), compound (`md:hover:transition-colors`), media (`motion-reduce:animate-none`, `motion-safe:animate-bounce`), and theme/environment (`dark:`, `ios:`, `rtl:`) guards. When `nativeview-motion` is installed, conditional transitions and animations emit CSS `transition`/`animation` + `@keyframes` on Web and animate natively on Skia and desktop/mobile hosts.

---

## 2. Semantic Tokens & Color Syntax

All color prefixes (`bg-*`, `text-*`, `border-*`, `outline-*`, `ring-*`, `ring-offset-*`) accept semantic tokens, keywords, Tailwind v4 palette shades, arbitrary CSS color literals, custom variable references, and `/opacity` alpha modifiers.

### Built-In Semantic Color Tokens

| Role Group | Examples |
| :--- | :--- |
| Canvas & surfaces | `bg-background` `text-foreground` `bg-surface` `text-surface-foreground` `bg-card` `text-card-foreground` `bg-popover` `text-popover-foreground` `bg-sunken` |
| Muted & subtle surfaces | `bg-muted` `text-muted-foreground` `bg-subtle` `text-subtle-foreground` |
| Interactive roles | `bg-primary` `text-primary-foreground` `bg-secondary` `text-secondary-foreground` `bg-accent` `text-accent-foreground` `border-accent-border` `bg-destructive` `text-destructive-foreground` `bg-destructive-subtle` `border-destructive-border` `text-destructive-text` |
| Status roles | `bg-success` `text-success-foreground` `bg-success-subtle` `border-success-border` `text-success-text` `bg-warning` `text-warning-foreground` `bg-warning-subtle` `border-warning-border` `text-warning-text` `bg-info` `text-info-foreground` `bg-info-subtle` `border-info-border` `text-info-text` |
| Structure & focus | `border-border` `border-border-subtle` `border-border-strong` `border-input` `ring-ring` |

### Keywords, Palette Ramps, Alpha & Arbitrary Colors

| Feature | Examples |
| :--- | :--- |
| Keywords | `bg-transparent` `bg-white` `text-black` `border-current` `text-inherit` |
| Neutral & warm grays (shades `50`–`950`) | `bg-slate-50` `bg-gray-100` `bg-zinc-200` `bg-neutral-300` `bg-stone-400` `bg-slate-950` |
| Chromatic ramps (shades `50`–`950`) | `bg-red-500` `bg-orange-600` `bg-amber-700` `bg-yellow-800` `bg-lime-900` `bg-green-950` `bg-emerald-500` `bg-teal-500` `bg-cyan-500` `bg-sky-500` `bg-blue-600` `bg-indigo-600` `bg-violet-600` `bg-purple-600` `bg-fuchsia-600` `bg-pink-600` `bg-rose-600` |
| Alpha modifiers | `bg-primary/80` `bg-accent/50` `bg-black/[0.45]` `bg-white/[25%]` |
| Arbitrary literals & custom vars | `bg-[#1e293b]` `bg-[oklch(0.65_0.22_260)]` `bg-[rgb(30_64_175)]` `bg-(--sidebar)` `bg-[--sidebar]` `bg-[var(--sidebar)]` |

---

## 3. Variant Prefixes

Variants compose left-to-right before the final utility token.

| Category | Examples |
| :--- | :--- |
| Live interactive states | `hover:bg-accent` `focus:outline-2` `focus-visible:ring-2` `focus-within:border-primary` `active:scale-95` `disabled:opacity-50` `drag-over:border-primary` |
| Semantic UI / ARIA / `data-*` | `open:bg-accent` `data-[state=open]:border-primary` `data-[active]:bg-accent` `aria-expanded:rotate-180` `checked:bg-primary` `aria-checked:bg-primary` `data-[state=checked]:bg-primary` `indeterminate:bg-primary` `selected:bg-accent` `aria-selected:font-semibold` `invalid:border-destructive` `aria-invalid:ring-destructive` `read-only:opacity-70` `aria-readonly:opacity-70` `aria-pressed:bg-accent` `aria-busy:opacity-60` `aria-required:border-primary` `aria-current:font-semibold` `aria-haspopup:border-border` `aria-disabled:opacity-50` |
| Ancestor group states | `group-hover:text-primary` `group-focus:underline` `group-focus-visible:ring-2` `group-focus-within:border-primary` `group-active:scale-95` `group-open:rotate-90` `group-checked:bg-primary` `group-selected:font-semibold` `group-aria-expanded:rotate-90` `group-disabled:opacity-50` `group-hover/card:text-primary` `group-open/menu:opacity-100` |
| Preceding-sibling peer states | `peer-hover:text-primary` `peer-focus:underline` `peer-focus-visible:ring-2` `peer-checked:bg-primary` `peer-invalid:border-destructive` `peer-disabled:opacity-50` `peer-open:rotate-90` `peer-checked/toggle:bg-primary` `peer-hover/row:bg-accent` |
| Bounded child `:has(...)` | `has-[:checked]:border-primary` `has-[:focus]:ring-2` `has-[:hover]:bg-accent` `has-[:disabled]:opacity-50` `has-[aria-invalid]:border-destructive` `has-[data-state=open]:border-primary` `has-[>:checked]:bg-accent` |
| Color scheme & contrast | `dark:bg-card` `light:bg-white` `hc:border-2` `high-contrast:border-border-strong` |
| Viewport breakpoints (`min` / `max`) | `sm:px-6` `md:flex-row` `lg:grid-cols-3` `xl:max-w-5xl` `2xl:px-12` `max-sm:flex-col` `max-md:hidden` `max-lg:p-4` `max-xl:gap-4` `max-2xl:gap-6` `min-[500px]:flex-row` `max-[900px]:hidden` |
| Container queries (`@xs`–`@7xl`, named, arbitrary) | `@xs:p-3` `@sm:flex-row` `@md:grid-cols-2` `@lg:gap-6` `@xl:p-8` `@2xl:grid-cols-4` `@3xl:px-10` `@4xl:grid-cols-4` `@5xl:gap-8` `@6xl:p-10` `@7xl:p-12` `@max-sm:flex-col` `@max-md:hidden` `@max-4xl:p-2` `@md/sidebar:gap-4` `@[420px]:flex-row` `@[420px]/card:p-6` `@max-[500px]/panel:hidden` |
| Anchored positioning fallbacks | `@anchored-flip-block:mt-2` `@anchored-flip-inline:ml-2` `@anchored-flip-both:p-2` `@anchored-any:shadow-lg` `@anchored-none:shadow-sm` |
| Platform selectors | `ios:pt-safe` `android:pb-safe` `macos:px-4` `windows:rounded-sm` `linux:px-4` `web:cursor-pointer` `desktop:text-sm` `mobile:text-base` `tv:p-8` |
| Environment, print & accessibility | `rtl:text-right` `ltr:text-left` `print:hidden` `not-print:flex` `portrait:flex-col` `landscape:flex-row` `contrast-more:border-2` `contrast-less:opacity-80` `forced-colors:outline-2` `motion-reduce:transition-none` `motion-safe:transition-colors` `pointer-coarse:min-h-11` `pointer-fine:min-h-8` |
| Compound & motion variants | `md:hover:bg-primary/80` `@md/card:hover:border-primary` `dark:md:group-hover/row:text-primary` `hover:transition-all` `hover:animate-pulse` `motion-reduce:transition-none` `motion-reduce:animate-none` |
| Entry transition (`@starting-style`) | `starting:opacity-0` `starting:scale-95` |

Note: `data-[key=val]:` and `data-[key]:` match attributes attached via `.data_attr(key, val)` / `.data_flag(key)` (not ARIA disclosure state); use `open:`, `aria-expanded:`, `group-open:`, or `peer-open:` for semantic open/expanded state.

### Composed Utility Example

```tw
group flex-row items-center justify-between gap-3 px-4 py-2.5
rounded-lg bg-card text-card-foreground border border-border
hover:bg-accent/50 focus-visible:outline-2 focus-visible:outline-ring
data-[state=open]:border-primary dark:md:group-hover/card:bg-primary/80
ios:pt-safe md:px-6 @md/sidebar:gap-4 transition-colors duration-150 ease-out
```

---

## 4. CSS `@theme` & `@variant` Stylesheet Importer

`parse_css_theme` accepts Tailwind CSS v4, shadcn, and Uniwind theme files at compile time.

### Supported Constructs

- **Directives**: `@import "..."`, `@custom-variant <name> <condition>;`, `@property --name { syntax; inherits; initial-value; }`
- **Scoped blocks**: `@theme`, `@theme inline`, `:root`, `.light`, `.dark`, `[data-theme="<name>"]`, 2D `[data-skin="<skin>"]` × `[data-polarity="<polarity>"]` (and `.dark`), comma-separated selector lists (`.dark, [data-theme="dark"]`), `@layer theme`, and nested `@variant <name>`
- **Namespace resets**: `--color-*: initial;`
- **Token categories**: `--color-*`, `--radius` / `--radius-*`, `--spacing` / `--spacing-*`, `--font-*`, `--text-*`, `--shadow` / `--shadow-*`, custom `--*`, and standard properties such as `color-scheme`
- **Color expressions**: `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`, `hsl()`, `hsla()`, `oklch()`, `oklch(from <origin> <l> <c> <h> [/ <alpha>])`, `oklab()`, `light-dark()`, `color-mix(in oklch|oklab|srgb|srgb-linear|display-p3|hsl [<hue> hue], ...)`, `var(--name[, fallback])`, and CSS named colors
- **Lengths & expressions**: `px`, `rem`, `em`, `ch`, `%`, `vw`, `vh`, `svw`, `svh`, `lvw`, `lvh`, `dvw`, `dvh`, `cqw`, `cqh`, `cqi`, `cqb`, unitless `0`, `calc(...)`, and comma-separated font stacks

### Tailwind v4 / shadcn Theme Example

```css
@import "tailwindcss";
@custom-variant dark (&:is(.dark *));

@theme inline {
    --color-background: var(--background);
    --color-foreground: var(--foreground);
    --color-primary: var(--primary);
    --radius-sm: calc(var(--radius) - 4px);
    --radius-md: calc(var(--radius) - 2px);
    --radius-lg: var(--radius);
    --font-sans: "Inter", system-ui, sans-serif;
}

:root {
    --radius: 0.625rem;
    --background: oklch(1 0 0);
    --foreground: oklch(0.145 0 0);
    --primary: oklch(0.205 0 0);
}

.dark, [data-theme="dark"] {
    color-scheme: dark;
    --background: oklch(0.145 0 0);
    --foreground: oklch(0.985 0 0);
    --primary: oklch(0.922 0 0);
}
```

### 2D `Skin × Polarity`, `@property` & Relative `oklch(from ...)`

```css
@property --brand-accent {
    syntax: "<color>";
    inherits: true;
    initial-value: #2563eb;
}

:root {
    --radius: 8px;
    --primary: var(--brand-accent);
    --primary-hover: oklch(from var(--primary) calc(l + 0.08) calc(c * 0.85) h / 80%);
}

[data-skin="editorial"] {
    --radius: 4px;
    --background: #f0ede6;
    --primary: #171614;
}

[data-skin="editorial"].dark {
    --background: #0d0d0c;
    --primary: #e8e4dc;
}

[data-skin="editorial"][data-polarity="high-contrast-dark"] {
    --background: #000000;
    --primary: #f4f2ec;
}
```

### Nested `@layer theme` & `@variant` with `light-dark()` and `color-mix()`

```css
@layer theme {
    :root {
        @variant light {
            --color-brand: #2563eb;
            --color-brand-soft: color-mix(in oklch, var(--color-brand) 15%, white);
        }
        @variant dark {
            --color-brand: #60a5fa;
            --color-brand-soft: color-mix(in oklab, var(--color-brand) 25%, #09090b);
        }
    }
}

@theme {
    --color-surface-auto: light-dark(rgb(255 255 255), hsl(240 10% 10% / 95%));
    --color-tint: oklab(0.62 -0.08 0.05 / 0.8);
    --spacing-unit: 4px;
    --shadow-md: 0 4px 6px -1px rgb(0 0 0 / 0.1);
}
```

---

## 5. Known Non-Goals

These CSS features are intentionally outside the compile-time styling subset:

- **Runtime CSS selector matching and runtime `var()` re-parsing**: All utility parsing happens at compile time; runtime state cascades evaluate fixed bitmasks in `StyleCascade` and `InteractionTracker`.
- **Runtime string class merging (`tailwind-merge`)**: Compose conditional styles using typed tuples or `TypedStyle::merge` bitmask last-writer-wins.
- **Legacy document flow layouts**: CSS floats (`float-*`, `clear-*`), HTML table layout (`table-auto`, `table-fixed`), and multi-column flow (`columns-*`).
- **Unbounded arbitrary DOM selector combinators**: tag/class `has-[input]:...`, arbitrary `not-[...]`, and wildcard child combinators (`*:...`) are not supported; use bounded `has-[:checked]`/`has-[data-*]`, `peer-*`, `group-*`, and semantic state flags.

```unsupported
float-left
clear-both
table-auto
columns-2
has-[input]:border-primary
```
