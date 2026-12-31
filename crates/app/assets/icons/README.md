Lucide 0.468.0 SVGs (ISC/Feather MIT), tinted at render time. See LICENSE.
SVG currentColor is replaced with white for egui multiplicative tinting.
Colored per-language file glyphs live in `../langs/` (Material Icon Theme,
MIT) and are painted untinted.
The flat UI also bundles Lucide 0.468.0 action/navigation icons for copy, paste,
selection, splits, close, search, external opening, settings and sidebar tools.

Menu action additions use [Lucide 0.577.0](https://github.com/lucide-icons/lucide/tree/0.577.0/icons):
`panel-{right,bottom,left,top}-close`, `panel-left`, `panel-right`, `pencil`,
`text-select`, `clipboard`, `eraser`, and `save`. These use the same ISC/Feather
MIT licensing (see LICENSE) and white-stroke tint adaptation. `panel-left` and
`panel-right` are the header sidebar toggles.
Right/down splits, rename, select-all, left/up extend the same pane icon family.

`refresh-cw.svg` also comes from Lucide 0.577.0, with the same license and
white-stroke adaptation, for the native Markdown refresh control.

`chevron-left.svg` is the Lucide `chevron-left` icon with the same license and
white-stroke adaptation, for scrolling the workspace tab strip.

`trash-2.svg` comes from Lucide 0.577.0 with the same license and white-stroke
adaptation, for removing saved entries such as VNC hosts.

`moon.svg` comes from Lucide 0.577.0 with the same license and white-stroke
adaptation, for the notification snooze action.

`eye.svg` and `eye-off.svg` come from Lucide 0.577.0 with the same license and
white-stroke adaptation, for the explorer's show-ignored-files toggle.

`funnel.svg` comes from Lucide 0.577.0 with the same license and white-stroke
adaptation, for the Find in Files filter toggle.

Agent inbox status icons also come from Lucide 0.577.0 with the same license
and white-stroke adaptation: `message-circle-question-mark` (needs input),
`shield-question-mark` (needs permission), `circle-check` (done),
`circle-alert` (failed), `loader-circle` (working), `circle-stop` (stopped),
and `circle-question-mark` (unknown).

`audio-lines.svg`, `skip-back.svg`, `play.svg`, `pause.svg`, `skip-forward.svg`,
`list-music.svg`, `square.svg`, `shuffle.svg`, `repeat.svg`, `radio.svg`, and
`volume-2.svg` come from
Lucide 0.577.0 with the same license and white-stroke adaptation, for the chrome
player.

`keyboard.svg` comes from Lucide 0.577.0 with the same license and white-stroke
adaptation, for the VNC viewer's send-Ctrl+Alt+Del action. `circle.svg` is a
local filled dot in the same folder style, tinted to show VNC tab connection
state in the tab bar.

`menu.svg` comes from Lucide 0.577.0 with the same license and white-stroke
adaptation, for the header overflow menu.

`layout-dashboard.svg` comes from Lucide 0.577.0 with the same license and
white-stroke adaptation, for the IDE mode header action. Its four-pane grid
stays distinct from the single-divider sidebar toggles at 16px.

`columns-3.svg` comes from Lucide 0.577.0 with the same license and
white-stroke adaptation, for the IDE status-bar control that lets the
sidebars run full height beside the terminal strip.

`archive.svg` comes from Lucide 0.577.0 with the same license and white-stroke
adaptation, for the removed-projects control.

`locate-fixed.svg` comes from Lucide 0.577.0 with the same license and
white-stroke adaptation, for Explorer's Reveal current file action.

Agent identity icons are official vendor marks, used only to identify the
agent running in a terminal (nominative use; all marks are trademarks of
their owners: OpenAI, Anthropic, SST, xAI, Meta, Anysphere, Mario Zechner/pi.dev):

- `agent-codex.svg`: `OpenAI-white-monoblossom.svg` verbatim from the
  official bundle at <https://cdn.openai.com/brand/OpenAI-Logos-2025.zip>
  (brand terms: <https://openai.com/brand/>).
- `agent-claude.svg`: `favicon.svg` verbatim from <https://claude.com/>.
- `agent-pi.svg`: `favicon.svg` from <https://pi.dev/>, theme media query
  replaced with a fixed white fill for the tint pipeline; paths verbatim.
- `agent-opencode.svg`: `opencode-logo-dark.svg` verbatim from the MIT
  repo at <https://github.com/sst/opencode>
  (`packages/console/app/src/asset/brand/`).
- `agent-grok.png`: xAI mark from the official `xai-org` GitHub avatar
  (<https://github.com/xai-org>), black background converted to
  transparency (luminance alpha); mark pixels otherwise unchanged.
- `agent-muse.svg`: Meta loop mark (Muse Code has no separate public
  vector mark) via <https://cdn.simpleicons.org/meta> (CC0 reproduction).
- `agent-cursor.svg`: Cursor cube from <https://cdn.simpleicons.org/cursor>
  (CC0 reproduction). Fill changed from black to white for the tint pipeline.
- `agent-connor.svg`: local mark drawn here for Connor (a capital C arc,
  stroke white for the tint pipeline); Connor has no public logo yet.
- `agent-generic.svg` (`bot`) and `agent-multiple.svg` (`copy`) come from
  Lucide 0.577.0 with the same license and white-stroke adaptation, for
  custom hook agents and multi-agent terminals.

Tooltips and the Agents sidebar always pair a glyph with the agent name.

`scissors.svg` (Explorer Cut), `bookmark.svg` (Explorer bookmarks), and
`folder-git-2.svg`, `folder-code.svg`,
`folder-check.svg`, and `folder-x.svg` (Explorer folder roles) come from
Lucide 0.460.0 (`lucide-static`) with the same license and white-stroke
adaptation.

`lock.svg` and `ellipsis-vertical.svg` are Lucide 0.468.0 icons with the same
license and white-stroke adaptation, for the browser address bar and menu.

`download.svg`, `upload.svg` and `archive-restore.svg` come from Lucide 0.577.0
with the same license and white-stroke adaptation, for the Perforce sync,
submit and unshelve actions.

`maximize.svg` and `zoom-in.svg` come from Lucide 0.577.0 with the same license
and white-stroke adaptation, for the image preview Fit and Actual size actions.

`chevrons-up-down.svg` comes from Lucide 0.577.0 with the same license and
white-stroke adaptation, for the Git panel Expand all action.

`plug.svg` and `gauge.svg` come from Lucide 0.577.0 with the same license and
white-stroke adaptation, for the Ports and Usage tools.

`minus.svg`, `undo-2.svg`, `message-square-plus.svg` and `send.svg` come from
Lucide 0.468.0 with the same license and white-stroke adaptation, for the diff
viewer's Unstage and Undo actions and its review notes.

`workflow.svg` comes from Lucide 0.468.0 with the same license and
white-stroke adaptation, for the Flows tool window stripe.

`square-dashed-mouse-pointer.svg` comes from Lucide 0.468.0 with the same license
and white-stroke adaptation, for the Browser Pick element (design mode) action.

`mic.svg` comes from Lucide 0.468.0 with the same license and white-stroke
adaptation, for the prompt composer's dictation button.

`reply.svg` comes from Lucide 0.468.0 with the same license and white-stroke
adaptation, for the Agents inbox Reply action.
