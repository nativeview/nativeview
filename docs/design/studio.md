# Studio: designing and editing an app in its own source

> **Status:** Direction approved (2026-12-24). Two prototypes on the branch `feat/design-studio` answered the open technical questions (§ 3.5, § 5.3). Nothing is shipped.
> **Scope:** `packages/core/{style,view,view-macros,style-macros,reactive}` (origins, live structure), new `packages/tools/edit` (edit engine), new `packages/tools/studio` (the app), `packages/tools/cli` (project service, MCP), new `packages/modules/graphic` (drawing)
> **Backlog:** Studio

---

## 1. One rule

**Every value on screen is written in one place. Selecting finds that place, editing changes it there, and everything that uses it follows.**

| Somebody changes | It is written in | What follows |
| :-- | :-- | :-- |
| the padding inside a button | the component | every button |
| the label, icon, or variant of one button | the place that uses it | that button |
| the brand color | the theme | everything that names it |
| a curve of an icon | the graphic | every place that shows it |
| a headline from a content store | the store | the live page |

The scope of an edit is therefore never a question to the user. It is where the value is written.

Designers, developers, and agents work on the same thing through the same edits. What differs is what they see (§ 9).

### What is not in here

No design file, no export step, no second component model. A tool with a document of its own has to translate it into code and back, and the two drift apart. The source is the document.

## 2. What a project consists of

| Thing | Stored as | Today |
| :-- | :-- | :-- |
| Component: props, slots, body | `#[component]` + `view!` | exists |
| Variants of a component | `recipe!` (slots, base, variants, compound variants, defaults) | exists |
| Theme, tokens | theme CSS (`include_css_theme!`), `define_tokens!` | exists |
| Graphic | elements in `view!` (§ 7); `.svg` for import and export | new; baked `.svg` pictures exist |
| Motion | springs, keyframes, choreography on elements | exists |
| Example: a component with props, data, and state | `#[story]` | new |
| Canvas page: frames at positions | a component that places frames | new |
| Text in several languages, content | message catalogs, content store | catalogs exist |

Everything is a component or something a component names. A canvas page is a component whose children are frames, so moving a frame and moving a button are one operation with one undo. A sketch is a component that nothing uses yet; turning it into a real one is giving it a name and props.

### 2.1 Components are the unit

- The tree shows components. Selecting picks the outermost one, entering shows what is inside.
- An edit inside a component changes the component. The header says how many places use it, and all visible ones change while the pointer moves.
- **New variant** copies the current look under a name, switches this use to it, and later edits go to that variant only.
- There is no "only here". One use that differs is a variant. Its size and position belong to the parent, which is where they are written.

Of 240 components in four example apps, 1 has a prop that selects a variant and 2 take a style. So the first variant of a component is the common case: it moves the fixed classes of the body into a new `recipe!`, adds the prop with a default, and must not change a pixel at any existing use.

### 2.2 Components from the library

`nativeview-ui` belongs to a dependency, and its variants are closed enums (`ButtonVariant`). The first edit inside such a component copies it into the app, as `nv add` does, and points the app's uses to the copy. The copy is marked as customized, and a new library version is offered as a diff against the version it was copied from. Theme and recipe changes need no copy.

`nv add` templates and the library components have different props today. They become one source, or the copy breaks its callers.

## 3. From the screen to the source

### 3.1 Recorded, not inferred

The tools never search for the origin of a value. Whatever writes a value records where it stands, in development builds:

| What is written | Who records it |
| :-- | :-- |
| an element | the call that creates it (`Node::new()`, an element in `view!`) |
| a use of a component | `Component::new()` / `::builder()` |
| a component | the `fn` under `#[component]` |
| a style value | each `TypedStyle` builder, each class literal, each layer of a `recipe!` |
| a standalone modifier (`.width(..)`) | the modifier |
| a prop passed down (`Text(title)`) | the value: `Prop` and `TextProp` carry the use and the name of the prop (not built in the prototype) |
| a token | the class or `use_theme()` read that names it, and the theme entry it resolved to |

A record is a `&'static core::panic::Location`: file, line, column, put there by the compiler. No registry, no hashes, nothing in release builds.

A style is a list of *writes* in the order they ran, each with its location and the piece of style it sets. There is no table that says which builder sets which field: applied alone to an empty node, a write shows it, because the store records what is written. The last write of a field is where its value comes from. A branch that did not run left no write, so `if selected { a } else { b }` needs no analysis: the branch on screen is the one in the list.

### 3.2 Where origins got lost

- **`ThemeStyleCache` is keyed by class text.** Two places with the same classes share one resolved style. A location stored in the result names whichever resolved first. The location belongs to the literal, outside the cached value.
- **`recipe!` folds base, variant, and compound layers into one constant.** Development builds keep the layers apart.
- **A class literal may be a constant** (`const CARD: StyleSpec = tw!("..")`). So its location is part of the constant itself. Development builds then also take the same path through the engine as release builds.
- **Effects run later.** `.tab_index(move || ..)` writes again long after the modifier was applied. An effect keeps the location that was current when it was created.
- **There is more than one way to write a style**: builders, class literals, recipes, hand-built constants, modifiers. A list of them is never complete, so the last check sits below all of them: `RowWriter`, through which every value reaches the store, also notes who opened the row. A value that no style claims shows up there, with a place, and as an error in the test.

### 3.3 Recording must not change what it records

The first version ran each builder on an empty style and merged the result. Six tests of `nativeview-style` failed: logical padding, `add_padding_insets`, and radii on a custom border shape read what is already set, so a builder is not the same as merging a style with one field. Now every builder runs on the real style, exactly as without recording, and a second run on an empty style only tells which fields it sets.

### 3.4 What a value can be

Finding the place always works. Changing it by dragging needs a value that is written there:

| At that place stands | Studio offers |
| :-- | :-- |
| a literal, a class | change it |
| a token | choose another one, or go to the token |
| a prop | go to the use that passed it (one step, recorded) |
| an item of a list | edit the item, or the row for all items |
| a calculation (`progress * 100.0`) | shows the expression, does not pretend it can be dragged; a developer or an agent changes it |

### 3.5 Measured (prototype A)

Every view of `studio-workspace` (8, at 1280 × 800 and 390 × 844) and every section of the kitchen sink (9, before layout). Checked is each field of each core style table that differs from its default, on each live node.

| | `studio-workspace` | kitchen sink |
| :-- | --: | --: |
| elements with their place | 3,536 of 3,536 | 4,427 of 4,427 |
| values with their place | **25,854 of 25,854** | **28,150 of 28,150** |
| … the write at that place, applied alone, gives the same value | 23,802 | 26,421 |
| … a theme color, by name | 534 | 14 |
| … put together from several writes (hover rules, filters) | 396 | 506 |
| … a modifier on the element, seen by the store | 1,122 | 1,209 |

The third row is the proof that a place is the right one, not just some place: the check takes only the piece of style recorded there, applies it to an empty node of another store, and compares.

What this does not show:

- **A component passed as a function** (`.map(Separator::new)`) has no caller; its use is reported inside the standard library (1 element of the kitchen sink). Studio then leads to the component around it.
- **Values put together from several writes** need an origin per rule, not per field: `hover:` from the recipe and `focus:` from the app are one field in the store.
- Rows that modules add (charts, icons, motion) were not checked, nor were props that travel through a component (`Text(title)`, the row “a prop passed down” in § 3.1).
- The price in development builds was not measured.

**Without the feature** nothing is recorded, and 652 tests of the six changed packages pass; one compile-fail snapshot test (`macro_compile_fail_diagnostics`) fails on untouched code as well, because rustc orders its messages differently from run to run. The 13 benchmarks of `nativeview-style` show no difference beyond their noise, which was up to about 20 % on the busy machine. WebAssembly size was not compared.

**With the feature** four tests of `nativeview-style` fail by design: a `TypedStyle` is larger than 256 bytes, and three paths that allocate nothing otherwise do.

## 4. Edits

```text
Edit = SetProp | RemoveProp | SetStyle | SetText | SetToken
     | Insert | Remove | Move | Wrap | Unwrap
     | AddVariant | SetVariantStyle | ExtractComponent | CopyFromLibrary
     | SetPath | CombineShapes | …
target = a thing in the project (component, element, variant, token, …), never a line number
```

`nativeview-edit` is a headless crate: source in, edits in, text changes out.

- **Smallest change.** An edit replaces the bytes of one value or inserts one element in the style of its neighbors. Comments and formatting around it stay. Undo restores the exact bytes.
- **Checked before it is written.** Props, their types, and their defaults come from `#[component]`. An unknown prop, a wrong type, or a missing required prop is refused with a reason.
- **Same meaning everywhere.** A class is parsed by `nativeview-style-syntax`, the parser of the macros. The service lowers it to the same `RowPatch` words the macro would emit.
- **One undo step per gesture.** While the pointer moves, only the running app changes. Releasing writes the source once.

### 4.1 Identity

A location is exact for the build that recorded it and wrong after the next keystroke above it. The project service therefore gives every element an identity that lives as long as the service:

1. It keeps the source of each build. A location from a running app is looked up in the source of *that* build.
2. After every change, by Studio or in a text editor, it matches the old and the new tree and carries identities over. Its own edits need no matching: it knows what it did.
3. An element it cannot match is new. It never guesses: selection and comments on a lost element are reported as lost.

No identities are written into the source.

**The same identity names saved state.** `Signal::new` is keyed by file, line, column, and the path of its scope, and a scope is named by its position among its siblings. Inserting a line above, or swapping two components, therefore renames state. After a rebuild the service sends the app the list of renamed places, and the snapshot is renamed before it is restored.

### 4.2 Order

The service applies edits one after another, whoever sends them. Two people changing different properties both succeed; the later change of the same property wins; an edit of something that was deleted is refused and reported. Undo reverts one's own edits. This is the model of [Figma](https://www.figma.com/blog/how-figmas-multiplayer-technology-works/). A CRDT over source text is not needed, because nobody edits text while offline from the service: a text editor saves files, and a saved file is one edit.

## 5. The running app follows at once

### 5.1 Three speeds

| Change | How | Needs a compiler |
| :-- | :-- | :-- |
| value: class, style, text, number | `RowPatch` onto the live nodes | no |
| structure: move, wrap, insert, remove, known component with literal props | new template for the running `view!` (§ 5.2) | no |
| logic: a new expression, handler, or prop | rebuild and swap; state is kept | yes, in the background |

Hot reload patches text, numbers, and `TypedStyle` chains today. It does not patch class literals, although they are the most frequent way styles are written in the example apps (593 of 1,342 style arguments, against 235 chains).

Studio only sends edits that are correct by construction, and every edit is still compiled in the background. If that fails, the edit is taken back and explained. A designer never sees a compiler message.

### 5.2 Structure is data

`view!` already lowers static parts to a table that a small interpreter runs (`StaticTemplate`, `mount_template`), with compiled *slots* for everything dynamic. In development builds the table can be replaced:

- Expressions, handlers, loops, and components stay compiled and are named by slot. A new table may put a slot elsewhere, wrap it, or leave it out.
- A slot can be used once. A second copy of an expression needs a build.
- A component that was not used at this place before is built by name: `#[component]` registers a constructor from literal props in development builds.
- A table is checked completely before the app sees it.
- State belongs to the slot, not to its position. The state of a removed slot is kept as long as its removal can be undone.

[Dioxus](https://github.com/DioxusLabs/dioxus/blob/main/notes/architecture/07-HOTRELOAD.md) reloads templates this way.

### 5.3 Measured (prototype B)

A page with two counters that share their code, rearranged while running, without a compiler:

| Step | Result |
| :-- | :-- |
| swap, wrap, insert a text, insert a component by name | both counters keep their values and stay live |
| remove one, bring it back | its value is back (saved per slot with `dump_scope_subtree`) |
| use a slot twice; a wrong prop type; an unknown component | refused with a reason, the page is unchanged |
| swap with today's naming of scopes by position | **the counters exchange their values** |

The last row is why § 4.1 names state by identity. `create_keyed_child_scope` already does that for a scope; `view!` has to use it.

The prototype mounts the whole page again. In an unoptimized build that takes 0.1 to 0.2 ms for the small page, 3.4 ms for 1,007 nodes, and 74 ms for 10,007 (median of 9). Mounting only the component that changed is therefore part of slice 4, not a later optimization.

Not shown yet: that `view!` can emit such a table for every element, that `#[component]` can register its constructor, and loops and conditions as slots inside a changed structure.

## 6. Variants of the world: examples and checks

An **example** (`#[story]`) is a component with props, data, and state, next to the component:

```rust
#[story]
fn long_title() -> impl View {
    view! { FileCard(title: "Meridian — Brand Guidelines for Partners", pages: 48) }
}
```

Without any example, a component still has a page: `recipe!` and the prop types say which variants, sizes, and states exist.

A **context** is what surrounds an example: width, theme, contrast, language, direction, text size, pointer, platform. `TraitScope`, `ThemeProvider`, and `ComponentWorkbench` already set these without remounting.

After an edit, the examples that show the changed thing run in the contexts that matter. One mechanism produces every kind of finding:

- **Break ruler.** Lay the example out at every width and note where a text gains a line, elements overlap, content is cut, or a target becomes too small. All widths, not a binary search: a layout can break at 340 and be fine at 330.
- Contrast, names for assistive technology, touch targets (exist in the DevTools audit).
- Values that bypass the theme.
- Pictures before and after.

Findings are marks on the canvas, answers to an agent, and failures in CI. They are the same data.

Examples replace `PlaygroundMeta` in the documentation, the samples in the workbench, and the hand-made scenes of visual tests.

## 7. Drawing

**A graphic is a component whose elements are shapes.**

```rust
#[component]
fn CloudIcon(#[prop(default = 1.5)] weight: Prop<f32>) -> impl View {
    view! {
        Graphic(width: 24, height: 24) {
            Stroke(width: weight, color: "currentColor") {
                Union {
                    Circle(cx: 9, cy: 12, r: 5)
                    Circle(cx: 15, cy: 11, r: 4)
                    Rect(x: 9, y: 12, width: 7, height: 5)
                }
            }
        }
    }
}
```

So drawings need no system of their own. Tokens color them, props change them (one icon in every stroke weight), variants and `hover:` states apply, motion animates a point or a path, and the tree, undo, drafts, checks, and agents work as for any component.

**Shapes.** `Rect`, `Ellipse`, `Polygon`, `Star`, `Path`, `Network`, `Text`, `Group`; `Union`, `Subtract`, `Intersect`, `Exclude`; `Stroke`, `Offset`, `RoundCorners`, `Repeat`, `Mirror`, `Mask`. The combining elements keep their inputs, so a cut-out can still be moved later.

**`Network`** is points, segments between any two points, and filled regions: a graph, as in [Figma's vector networks](https://www.figma.com/blog/introducing-vector-networks/). A path is the special case where every point has at most two segments. The pen tool always edits a network. Regions name the segments around them, as in [vector graphics complexes](https://www.borisdalstein.com/research/vgc/vgc.pdf), so a fill keeps its place when a point moves.

**On screen** a graphic becomes the `SvgPicture` every platform already draws. A graphic without props is evaluated at compile time and costs what a baked `.svg` costs today.

**SVG** is import and export. Import gives paths and groups. Export flattens networks and combinations, and says so.

**Combining shapes** exactly on curves is the hard part. [`linesweeper`](https://docs.rs/linesweeper/latest/linesweeper/) keeps curves but calls itself early beta. It is used behind our own interface, compared with Skia's path operations on random input, and never allowed to panic in the app.

## 8. The project service

`nv studio` is `nv dev` with the edit engine. One process per project:

- knows every component, variant, token, graphic, example, and use,
- applies edits, writes files, watches files,
- builds, and sends changes to every connected host,
- runs checks and keeps their results per content hash.

Studio, `nv mcp`, the command line, and an extension for code editors are clients. None of them parses source. A person without a toolchain opens a link to a service that runs elsewhere; pairing already carries screens and input to a browser.

### 8.1 Drafts and publishing

A draft is a git branch with a checkout of its own. Agents get one each. A draft shows each affected example before and after, and its text diff on request.

Publishing is set per project and per role, because it depends on the workflow:

```toml
[studio.publish]
default = "pull-request"
developers = "direct"      # rebase, checks, fast-forward
```

## 9. Three audiences, one tool

| | Designer | Developer | Agent |
| :-- | :-- | :-- | :-- |
| sees | canvas, tree, properties | the same, and the source beside it | names, trees, findings, pictures |
| code | hidden; never needed | selecting shows it, typing moves the canvas | as text, or as edits |
| works in | a draft | a draft or their checkout | a draft of its own |

Hiding code is a panel that is closed. It is not another mode, so nothing done in one view is missing in another.

An agent has no special path. It reads the same names and sends the same edits, which makes its proposals frames next to the original that somebody accepts or rejects.

## 10. Editing a published app

Content that comes from a store was written in the store. The same selection and the same edits, limited to content, work in the app itself when the signed-in person may change it. No source, no service, and no Studio code is involved; text uses [the block editor](block-editor.md).

## 11. What it replaces

| Today | Becomes |
| :-- | :-- |
| `SetFieldOverride` (changes that vanish) | an edit, previewed and written |
| `view_diff` and `hot_diff` lowering | `nativeview-edit`, one lowering for both |
| `AnchorKey` as address of an element | the recorded location, looked up in the source of the build |
| `PlaygroundMeta`, workbench samples | examples |
| `ThemeStudio` export as text to paste | edits of the theme |
| `nv add` templates beside `nativeview-ui` | one source for both |

## 12. Slices

Each one is a complete path from a click to the source, with an agent able to do the same, and is usable by itself.

| # | Slice | Done when |
| --: | :-- | :-- |
| 1 | **Origins.** § 3 for elements, components, styles, props | in every example app, each value that differs from its default has a place, checked by a test; release builds contain nothing of it; its price in development builds is known |
| 2 | **Change a component.** Edit engine for values, class patches, identity, undo, component tree in DevTools, MCP tools | random edits keep all other bytes; undo restores the file; a change shows in all uses before the pointer is released |
| 3 | **Variants.** Derive the first and further variants, component page, copy from the library | a derived variant changes no pixel elsewhere, on every example |
| 4 | **Structure.** Live templates, stable state, insert, move, wrap, extract | no compiler for any of them; state survives all of them |
| 5 | **Examples and checks.** `#[story]`, contexts, break ruler | planted faults are found at the exact pixel; the documentation uses examples |
| 6 | **Studio.** The app: canvas pages, properties, drafts, publishing | a designer makes and publishes a change without seeing code |
| 7 | **Graphics.** Shapes, networks, pen, combining, SVG import and export | an icon set is drawn, given weights, and used on every platform |
| 8 | **Together.** Several people, comments, agent proposals, real devices as frames | two people and an agent edit one component at once |
| 9 | **Published apps.** § 10 | after the block editor |

## 13. Rejected

- **A design file with code generation.** Two documents, one of which is always out of date.
- **Finding origins by analysis or by an attribute per element.** Analysis fails at the first helper function; attributes say where an element is, not where its padding is.
- **Asking the user which scope an edit has.** Where the value is written already answers it.
- **An override for a single use.** It hides variants that nobody can find later.
- **Identities in the source.** Noise in every file, and copies duplicate them.
- **Paths as the only shape, with `.svg` files as the source.** Simple at first, but a drawing would then have no props, tokens, states, or motion, and joined lines would need a second format later.
- **A CRDT for source text.** See § 4.2.

## 14. Open

- How `#[component]` registers constructors on `wasm32`, where linker-collected lists are not available. A list the build script writes is the fallback.
- What a frame costs. A page with 60 live frames needs a budget; frames outside the view become pictures.
- Whether examples run in the app's process or in one of their own. Their own is safer when an example panics.
