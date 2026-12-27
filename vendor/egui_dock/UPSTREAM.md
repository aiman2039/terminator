# egui_dock local patch

Vendored crates.io egui_dock 0.21.1, retaining upstream MIT license.
Depends on egui 0.38 (the fade no longer touches `Visuals::code_bg_color`,
which egui 0.38 removed). The dev-dependency eframe leaves out its `default`
feature (accesskit) because accesskit_unix/atspi pins zbus 5 (RUSTSEC-2026-0724). Root ids use `Id::unique`. Scope ids use `Ui::scope_id`.
Removing the root leaf clears its focus so empty trees cannot save a stale pane index.
Adds default no-op `trailing_controls_width` and `trailing_controls` TabViewer callbacks.
The leaf reserves their width alongside the add button before clipping/scrolling tabs,
and renders the controls adjacent to it. Existing docking and scroll code is retained.

The flatter UI adds a default-true `show_tab_bar(NodePath)` callback. Terminator
uses split ancestry to hide headers below a vertical split's top edge. Policy-hidden
panes reserve no header height and do not show the upstream header-reveal control.
Tabs and focus remain in the dock state; lower-pane tab selection and creation are
available through the application context menu.

A default no-op `set_render_path(NodePath)` TabViewer callback reports the
leaf whose tab body is about to render. The leaf calls it immediately before
`TabViewer::ui` so the viewer knows which pane it is drawing; panes sharing
one file need their own identity. Terminator records it as the issuing pane
for close commands instead of sampling dock focus.

`TabViewer::on_close` takes the closing tab's owning `NodePath`. Every call
site knows it: the context-menu close button, the deferred tab-removal drain
(X buttons, middle-click), the leaf-removal drain (which already holds the
node), and the surface-removal drain (which resolves each tab's path via
`iter_all_tabs` first, since the tree iterator hides node indices).
Terminator stores that pane in dirty-editor close prompts so Save/Discard
close the clicked copy. A focus sample cannot work here: the deferred drain
runs after rendering, long after focus may have moved.

Leading tab icons add default `tab_leading_width` (0.0) and `paint_tab_leading`
(no-op) TabViewer callbacks. `tab_title` reserves the width before the title,
shifts the title right, and returns the icon rect; the leaf paints it through
the viewer after each tab button (including the drag ghost). Terminator paints
the agent brand plus hook lifecycle status there so native strip tabs match
the workspace strip and split-pane captions.

## Editor split identity (2026-10-21)

Report `set_render_path` before asking for a tab body ID. The host can then
scope same-file editor copies to their owning leaf before creating their UI.
This keeps editor controls and keyboard focus separate across split panes.

## Host-owned editor drags and exact tab addresses (2026-10-21)

Add defaulted `on_tab_button_at`, `context_menu_at`, and `set_render_tab` callbacks.
They retain the node and tab index for same-file views. A host can take a drag
from the dock; the dock then clears its own pending drag/drop data and releases
the egui drag ID. This prevents two drag systems from moving the same view.

## Modified-tab dot (2026-11-05)

Add a defaulted `tab_modified` callback (`false`). `tab_title` takes the flag and,
for a modified tab, paints a filled dot (`TAB_MODIFIED_DOT_RADIUS`) in the close
button's color in place of the X. When the pointer or keyboard focus is on the
close button, the X comes back. The close button keeps its size, hit area and
click behavior, so tab widths do not change. Terminator marks native editor
tabs with unsaved changes, like the `JetBrains` New UI editor tabs.
