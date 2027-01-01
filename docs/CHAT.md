# Chat

A chat tab shows a conversation with an agent as messages, not as a
terminal. The agents run through [Connor](https://github.com/aiman2039/connor),
which can move one conversation between Claude Code, Codex and OpenCode.

```
chat tab → session daemon → connor acp → Claude Code / Codex / OpenCode
```

## Use

Select the book in the chat header or an agent terminal caption to read
the latest completed reply. In a narrow terminal use the pane menu.
Right-click the book for settings. Choose Full text or Speed, set words
per minute and select Play. Previous and Next change replies. Esc returns
to the pane. Bind Reader mode in Settings → Keymap if needed.
Terminal replies need a supported Transcript source. The reader takes a
local snapshot. Open it again for newer replies.

On iPhone, tap the book in Chat. Tap Done to return. Playback pauses
when the app leaves the foreground.

- Open: **New chat** in the `+` menu, on the empty workspace, or in Find
  Action. The key is Cmd+Alt+J (Ctrl+Shift+Alt+J on Linux); change it in
  Settings → Keymap.
- Enter sends. Shift+Enter starts a new line. **Stop** ends the reply.
- Open **Chats** from either tool stripe (under **More** for existing layouts).
  Search titles in the selected project. Select an open chat to focus its tab
  or a closed chat to resume it. Drafts stay in open tabs only.
  The GUI keeps up to 200 thread IDs, short titles and activity times per
  project in ui-preferences.json. Connor stores the conversation.
  If a closed chat still has a reply in progress, wait for it to finish
  and select **Try again**. Chat focus hides the sidebars temporarily.
- The list below the message changes the agent or model. The conversation goes with
  it; the next message goes to the new agent.
- A tool call is one line; a click opens its input and output. A file change
  has its own line with the patch.
- When the agent asks for permission, a card shows the command or the patch.
  Only a click answers it. The tab title gets a `●`.

## Needs

- `connor` on `PATH`, a version whose `connor acp` runs CLI instances. An
  older one starts but shows no agent list.
- A project on this computer. SSH projects have no chat.
- A folder that Connor trusts. For another folder the tab asks first.
  **Trust and start** sets `CONNOR_TRUST_REPO=1` for that start and keeps the
  answer for the project folder in Terminator's own trust answers
  (`ui-preferences.json`, `lsp_trust`), so later starts and Try again do not
  ask again. Connor's trust store (`connor check` in a terminal) is neither
  read nor written.

Terminator starts Connor with `CONNOR_WORKTREES=off` (changes show in the Git
panel) and `CONNOR_PERMISSIONS=ask`, unless the environment of the daemon has
these variables. Connor's managed settings win over both: with
`"permissions": "auto"` there, commands run without a card. An agent also asks
only when its own settings tell it to.

## How it works

- Capability `chat-v1`. One request, `Chat(ChatRequest)`: Open, State, Send,
  Answer, Cancel, Model, Close (`crates/core/src/chat`).
- The daemon owns each chat (`crates/daemon/src/chat`): `worker.rs` runs the
  process, `runtime.rs` is the conversation and the Agent Client Protocol, and
  `parse.rs` reads its JSON. Chats are in memory only; Connor saves the thread.
- The tab polls State with the last revision it saw and gets only the changed
  items, at most 1 MiB per reply. An idle chat is not polled.
- The layout (version 19) keeps the tab ID, the Connor thread ID and the
  title. After a daemon restart the tab opens the thread again
  (`session/load`). A message that did not arrive stays in the field.
- The GUI can close while a reply runs. A closed tab lets the reply finish,
  refuses new permission requests, and then ends the agent.
- The daemon does not stop while a reply runs.

## Limits

- Threads closed before the GUI recorded them remain in Connor only
  (`connor chat --list`).
- No images or files in a message.
