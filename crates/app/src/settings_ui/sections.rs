//! Settings sections, grouped by subject, and the text a search matches
//! for each one.
use crate::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsSection {
    Appearance,
    Terminal,
    Editor,
    Languages,
    Git,
    Browser,
    Keymap,
    Notifications,
    Agents,
    /// Older deep link to the hooks part of Agents; it opens Agents.
    AgentHooks,
    Dictation,
    Remote,
    History,
    /// Data-only plugins: install, enable and remove.
    Plugins,
    Updates,
}

impl SettingsSection {
    /// The sections in nav order. [`Self::AgentHooks`] is only an alias.
    pub const ALL: [Self; 14] = [
        Self::Appearance,
        Self::Terminal,
        Self::Editor,
        Self::Languages,
        Self::Git,
        Self::Browser,
        Self::Keymap,
        Self::Notifications,
        Self::Agents,
        Self::Dictation,
        Self::Remote,
        Self::History,
        Self::Plugins,
        Self::Updates,
    ];

    /// The section that shows: an alias shows its owner.
    pub(crate) const fn canonical(self) -> Self {
        match self {
            Self::AgentHooks => Self::Agents,
            section => section,
        }
    }

    pub fn title(self) -> &'static str {
        match self.canonical() {
            Self::Appearance => "Appearance",
            Self::Terminal => "Terminal",
            Self::Editor => "Editor",
            Self::Languages => "Languages",
            Self::Git => "Git & Diff",
            Self::Browser => "Browser",
            Self::Keymap => "Keymap",
            Self::Notifications => "Notifications",
            Self::Agents | Self::AgentHooks => "Agents",
            Self::Dictation => "Dictation",
            Self::Remote => "Remote",
            Self::History => "History",
            Self::Plugins => "Plugins",
            Self::Updates => "Updates",
        }
    }

    /// Older fixture ids that still name this section's nav row.
    /// "Terminal & Editor" held the editor mode and external editor rows,
    /// which are now in Editor.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn fixture_aliases(self) -> &'static [&'static str] {
        match self {
            Self::Editor => &["Terminal & Editor"],
            Self::Agents => &["Agent Hooks"],
            Self::Remote => &["SSH"],
            Self::Keymap => &["Shortcuts"],
            _ => &[],
        }
    }

    pub(super) fn icon(self) -> &'static str {
        match self.canonical() {
            Self::Appearance => "Eye",
            Self::Terminal => "Terminal",
            Self::Editor => "Pencil",
            Self::Languages => "FileBraces",
            Self::Git => "GitBranch",
            Self::Browser => "AppWindow",
            Self::Keymap => "Keyboard",
            Self::Notifications => "Bell",
            Self::Agents | Self::AgentHooks => "AgentGeneric",
            Self::Dictation => "Mic",
            Self::Remote => "Globe",
            Self::History => "History",
            Self::Plugins => "Plug",
            Self::Updates => "Download",
        }
    }

    /// Every row label and keyword of the section, so a search finds the
    /// section when one of its rows matches. A test paints each section and
    /// checks that its rows are here.
    pub(crate) fn keywords(self) -> &'static str {
        match self.canonical() {
            Self::Appearance => {
                "theme preset dark contrast accent selection density compact comfortable spacing \
                 terminal font family monospace nerd powerline cjk fallback font chinese japanese \
                 korean reset color hex interface window surface hover border text main button \
                 primary background foreground git added modified deleted agent status running \
                 waiting failed width pane divider interface size zoom scale text ui larger \
                 smaller plugin"
            }
            Self::Terminal => {
                "shell override zsh bash fish sh font size type terminal type-ahead typeahead \
                 prediction latency ssh echo folder access privacy files folders \
                 long command notice osc 133 shell integration notify done"
            }
            Self::Editor => {
                "editor mode embedded neovim nvim terminal external native editor executable \
                 vscode cursor zed rustrover custom binary test draft launch font size text points \
                 line spacing height leading caret cursor blink brackets rainbow bracket pair \
                 colorization nesting vim keybindings modal inlay hints types parameters lsp \
                 problems error lens inline diagnostics autosave auto save focus delay \
                 documentation quick hover mouse pointer docs"
            }
            Self::Languages => {
                "lsp language server path spell checking spelling typo harper dictionary"
            }
            Self::Git => {
                "git diff viewer native neovim review default layout unified split side by side \
                 editor close timeout seconds delay quit pull requests github gh metadata"
            }
            Self::Browser => {
                "browser search engine address bar url query developer tools devtools inspector \
                 web inspect"
            }
            Self::Keymap => {
                "keymap jetbrains intellij shortcuts keys double shift find action go to file \
                 command shortcut chord palette quick terminal project hotkey global scratch"
            }
            Self::Notifications => {
                "events waiting permission completed failed ntfy channel machine phone push alert \
                 server self-hosted access token click notice text \
                 os desktop dismiss notifications focus resolve manual position corner terminal osc \
                 test place notifications at the side play sound with desktop notifications \
                 phone page remote reply tunnel pair qr approve devices revoke \
                 iphone ios app relay terminal access scope view full control activity attached"
            }
            Self::Agents | Self::AgentHooks => {
                "agents presets preset launcher program arguments new agent session terminal \
                 installed path detected hooks claude codex opencode muse grok cursor gemini \
                 copilot droid factory qwen install hook \
                 hello test verify notification flow stall badge no activity stalled step \
                 device control allow agents to control devices mobile android ios mcp emulator"
            }
            Self::Dictation => {
                "dictation speech voice microphone mic whisper model file choose bundled \
                 language spoken en status engine push-to-talk transcribe"
            }
            Self::Remote => {
                "ssh remote host keep-alive keepalive serveraliveinterval idle drop keep shared \
                 connection reuse controlpersist multiplex master connect timeout connecttimeout \
                 unreachable command probe slow sign-in login detached vnc sessions minutes \
                 disconnect"
            }
            Self::History => {
                "history days age retain mib per session total disk scrollback local snapshots \
                 files revert size limit budget"
            }
            Self::Plugins => {
                "plugins plugin install zip folder enable disable remove themes tasks flows \
                 launch layouts commands extension"
            }
            Self::Updates => {
                "updates check automatic sparkle install installation repair session service \
                 relaunch archive"
            }
        }
    }

    /// The text a search matches for the section: its title, its keywords,
    /// and its generated rows (language servers, keymap actions).
    pub(super) fn haystack(self) -> String {
        let mut text = format!("{} {}", self.title(), self.keywords());
        match self.canonical() {
            Self::Appearance => text.push_str(super::body::THEME_FOLLOW_KEYWORDS),
            Self::Languages => {
                text.push_str(super::body::CUSTOM_SERVER_KEYWORDS);
                for family in terminator_native_edit::lsp::SERVER_FAMILIES {
                    text.push(' ');
                    text.push_str(family.id);
                    text.push(' ');
                    text.push_str(family.label);
                    for candidate in family.candidates {
                        text.push(' ');
                        text.push_str(candidate);
                    }
                }
            }
            Self::Keymap => {
                for action in Action::ALL {
                    text.push(' ');
                    text.push_str(action.label());
                    text.push(' ');
                    text.push_str(action.id());
                }
            }
            _ => {}
        }
        text
    }
}
