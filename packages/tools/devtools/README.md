# `nativeview-devtools`

Interactive Elements and Styles DevTools UI driven over the binary `NV_DEVTOOLS` protocol.

Renders inside its own isolated `ReactiveSurface` / `NodeStore` and communicates with the inspected application solely through `nativeview_engine::devtools::DevToolsTransport`, avoiding observer effects.

Supports both docked inspection (`DevToolsDockMode::Right` / `DevToolsDockMode::Bottom`) and detached pop-out windows (`DevToolsDockMode::Detached`).

## Usage

- Mount `DevToolsApp` against any `DevToolsTransport` client from `nativeview-engine`.
- Uses `nativeview-ui` tokens and components for inspector layout and styling.
