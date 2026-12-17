# `nativeview-primitives`

Unstyled, accessible, compound headless UI primitives for [Native View Engine](https://nativeview.org), modeled after Radix Primitives and Base UI.

## What It Provides

- **Zero visual styling**: Primitives own ARIA roles/relations, keyboard navigation, focus trapping, roving focus, typeahead, overlay close-request routing, `data-slot` attributes, and semantic state bits (`open`, `checked`, `selected`, `disabled`, `invalid`).
- **Native platform semantics underneath**: Uses `nv.pressable` (`<button>` on Web, native button a11y + haptics on OS hosts), `Overlay` top-layer & `CloseRequest` routing, and optional `nv.web_html` (`<dialog>`, `popover`, `<details>`).
- **Composable `PresentationPolicy`**: Zero-allocation, `Copy`, media-query/platform/size-class/pointer rules (`Custom`, `NativePopup`, `Native`) with automatic host capability fallback.
- **Namespaced compound primitives**:
  - `pressable::Pressable`
  - `dialog::{Root, Trigger, Backdrop, Content, Title, Description, Close}`
  - `popover::{Root, Trigger, Content, Close}` (supports arbitrary custom trigger bodies)
  - `sheet::{Root, Trigger, Backdrop, Content, Title, Description, Close}`
  - `collapsible::{Root, Trigger, Content}`
  - `accordion::{Root, Item, Trigger, Content}`
  - `tabs::{Root, List, Trigger, Panel}`
  - `checkbox::{Root, Indicator}`
  - `switch::{Root, Thumb}`
  - `radio_group::{Root, Item, Indicator}`
  - `select::{Root, Trigger, Value, Content, Item, ItemIndicator}`
  - `tooltip::{Root, Trigger, Content}` and `hover_card::{Root, Trigger, Content}` (feature `overlays`): both use `hover_intent::use_hover_intent`, so the pointer can move from the trigger onto the content without it closing
  - `menu::{Root, Trigger, Content, Item, Separator}`
  - `slider::{Root, Track, Range, Thumb}`

Both `nativeview-ui` (styled `recipe!`-driven design system) and `nv add` copy-in components compose directly over `nativeview-primitives`.
