# Docs guidelines

Rules for every page under `docs/content/` and `packages/modules/*/docs/`, and for the docs site UI. Rules marked **[lint]** are checked by `nativeview-docs-site check`; a violation fails the build.

## Reader

The reader is an app developer who wants to build something. They do not know the engine internals and should not need to. Engine internals live in `docs/architecture.md`, not on the public site.

## Page types

Each page is exactly one type, set in frontmatter as `type:` **[lint]**.

| Type | Job | Headings |
|---|---|---|
| `tutorial` | Teach by building one thing step by step. | Numbered steps, imperative ("Add a button"). |
| `how-to` | Get one task done. | Imperative verb first ("Show a toast"). |
| `reference` | List facts: props, options, defaults. | Noun phrases ("Button props"). |
| `explanation` | Explain why something works the way it does. | Noun phrases ("How theming works"). |

## Writing

- Open with one or two sentences that say what the reader can do after reading. No history, no "this page covers".
- Address the reader as "you". Active voice, present tense, contractions are fine.
- Headings: sentence case, at most 6 words, no code spans, no lists of type names, no parentheses **[lint]**.
- At most 2 inline code spans per sentence **[lint]**. Name a type only when the reader will type it.
- No internal terms on public pages: zero-copy, FFI, ABI, SceneView, NodeStore, CommandBuffer, EventRing, runtime tier, layer N, word table **[lint]** (list in the validator).
- No promotional words: flagship, seamless, blazing, powerful, robust, world-class, native-speed, zero-overhead **[lint]**.
- No counts as selling points ("30+ components", "100,000 rows") in titles, headings or badges **[lint]**.
- Prefer one short example over a paragraph of explanation. Prefer a table over a list of bolded labels.
- Link to the API reference for full prop lists instead of repeating them in prose.

## Code

- Every Rust snippet comes from a compiled file through ` ```rust file=… region=… ` **[lint]**, so it cannot drift from the API.
- Show the smallest complete example for the task. One concept per snippet.
- Use realistic names from an app ("Save", "Email", "Delete project"), never engine words ("GPU swapchain", "Aether Surface").

## Demos

- A demo shows the component doing its real job, the way an app would use it.
- No status chips, counters, "target" labels, telemetry or engine toggles inside demos.
- Controls appear only when they change the demo in a way the page explains.
- One demo per concept, placed right after the paragraph that introduces it.
- Frame: `Preview | Code`, neutral canvas, no title bar inside the frame.

## Visual design

Stripe/Linear-style restraint.

| Token | Rule |
|---|---|
| Type | Inter for text, JetBrains Mono for code. Body 15–16 px / 1.6. Four sizes only: body, small, h2, h1. Weights 400, 500, 600. |
| Spacing | 4 px grid; section gap 48 px; paragraph gap 16 px. |
| Color | Neutral grays plus one accent for links, focus and the active nav item. Status colors only in callouts. |
| Surfaces | 1 px borders, no drop shadows, radius 8 px (frames) / 6 px (controls). |
| Inline code | Plain monospace with a faint background; no border. |
| Badges | Only `beta` and the version number. No item counts in the sidebar. |
| Width | Reading column 680–720 px; demos and tables may extend to 840 px. |

## Navigation

- At most 7 top-level groups: Get started, Guides, Components, Modules, Platforms, SDKs, Reference.
- Sidebar labels are plain words, sentence case, no code formatting, no counts.
- "On this page" shows h2 only.
