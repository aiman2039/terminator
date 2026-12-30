use super::super::super::*;
use super::super::tabs::{TabFace, TabLeading, tab_tooltip};
use crate::workspace::WorkspaceTab;

/// A completed agent left notices the user has not read yet.
pub(in super::super) fn unread_completion(lifecycle: Option<AgentState>, unread: usize) -> bool {
    unread > 0 && lifecycle == Some(AgentState::Completed)
}

impl TabFace {
    /// A face with no session, brand, or status: just a label and icon.
    fn plain(label: String, icon: &'static str) -> Self {
        Self {
            label,
            icon,
            image: None,
            sid: None,
            brand: None,
            status: None,
            hint: None,
            unread: false,
        }
    }

    fn file_name(path: &std::path::Path) -> String {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
}

impl App {
    /// The tab a top-level group shows on the strip: its remembered
    /// primary while still in the layout, else its first pane.
    pub(crate) fn group_primary(group: &WorkspaceTab) -> Option<&Tab> {
        group
            .primary
            .as_ref()
            .filter(|tab| group.layout.find_tab(tab).is_some())
            .or_else(|| group.layout.iter_all_tabs().next().map(|(_, tab)| tab))
    }

    /// Folder hints for strip tabs, by tab index: a tab named after its
    /// file gets one when another strip tab shows the same file name.
    pub(super) fn strip_folder_hints(&self, workspace: &Workspace) -> Vec<Option<String>> {
        let files: Vec<Option<&std::path::Path>> = workspace
            .tabs
            .iter()
            .map(|group| Self::group_primary(group).and_then(|tab| self.tab_file(tab)))
            .collect();
        files
            .iter()
            .map(|file| {
                file.and_then(|path| self.tab_folder_hint(path, files.iter().flatten().copied()))
            })
            .collect()
    }

    /// Workspace strip tab face: the focused terminal's label, kind icon,
    /// stable agent brand, and hook lifecycle status, all from the shared
    /// agent presentation model.
    pub(crate) fn tab_face(&self, primary: Option<&Tab>) -> TabFace {
        match primary {
            Some(Tab::Terminal(sid)) => self.terminal_tab_face(sid),
            Some(Tab::Diff { path, .. }) => TabFace::plain(TabFace::file_name(path), "FileDiff"),
            Some(Tab::Document {
                path,
                kind: crate::document_view::DocumentKind::Run,
            }) => TabFace::plain(self.flow_run_title(path), "Play"),
            // A flow editor shows the flow's name and the flow glyph.
            Some(Tab::Document {
                path,
                kind: crate::document_view::DocumentKind::Flow,
            }) => TabFace::plain(self.flow_tab_title(path), crate::flows::FLOW_TAB_ICON),
            Some(Tab::Document {
                kind:
                    crate::document_view::DocumentKind::Track
                    | crate::document_view::DocumentKind::Swarm,
                ..
            }) => TabFace::plain(
                crate::swarm::SWARM_TAB_TITLE.into(),
                crate::swarm::SWARM_TAB_ICON,
            ),
            Some(Tab::Image { path } | Tab::NativeEditor { path } | Tab::Document { path, .. }) => {
                TabFace::plain(TabFace::file_name(path), icons::file_icon(path))
            }
            Some(Tab::Browser { id, target }) => TabFace {
                image: self.browser_favicon(id),
                ..TabFace::plain(self.browser_title(id, target), "Globe")
            },
            Some(Tab::Player) => TabFace::plain("Player".into(), "FileMusic"),
            Some(Tab::CommitLog { .. }) => TabFace::plain("Commit Log".into(), "FileDiff"),
            Some(Tab::Blame { path, .. }) => TabFace::plain(
                format!(
                    "Blame {}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                ),
                "FileDiff",
            ),
            Some(tab @ (Tab::RevisionDiff { .. } | Tab::FileHistory { .. })) => TabFace::plain(
                tab.git_title(),
                if matches!(tab, Tab::FileHistory { .. }) {
                    "History"
                } else {
                    "FileDiff"
                },
            ),
            Some(tab @ Tab::Merge { .. }) => TabFace::plain(tab.git_title(), "GitCompareArrows"),
            Some(tab @ Tab::ChangesDiff { .. }) => TabFace::plain(tab.git_title(), "FileDiff"),
            Some(Tab::Vnc {
                label,
                session,
                host,
                port,
                ..
            }) => TabFace {
                label: Self::vnc_tab_label(label, host, *port),
                icon: "Monitor",
                image: None,
                sid: None,
                brand: None,
                status: self.vnc_tab_status(session),
                hint: None,
                unread: false,
            },
            Some(Tab::RemoteApp { title, .. }) => {
                TabFace::plain(crate::remote_apps_ui::tab_title(title), "AppWindow")
            }
            Some(Tab::Chat { id, title, .. }) => {
                TabFace::plain(self.chat_title(id, title), "MessageSquarePlus")
            }
            None => TabFace::plain("Workspace".into(), "Terminal"),
        }
    }

    fn terminal_tab_face(&self, sid: &String) -> TabFace {
        self.state
            .sessions
            .iter()
            .find(|s| &s.id == sid)
            .map(|s| {
                let presented = self.present_session(sid);
                TabFace {
                    label: s.label.clone(),
                    icon: self.terminal_title_icon(sid, Self::session_kind_icon(s)),
                    image: None,
                    sid: Some(sid.clone()),
                    brand: presented.brand_icon,
                    status: presented.lifecycle.map(|lifecycle| {
                        (
                            lifecycle,
                            presented.status_icon,
                            crate::sidebar_ui::state_color(lifecycle, &self.theme),
                        )
                    }),
                    // The program's window title reads as a weak subtitle.
                    hint: self.terminal_program_title(sid).map(str::to_owned),
                    unread: unread_completion(presented.lifecycle, presented.unread),
                }
            })
            .unwrap_or(TabFace::plain("Terminal".into(), "Terminal"))
    }

    fn vnc_tab_label(label: &str, host: &str, port: u16) -> String {
        if !label.trim().is_empty() {
            label.to_owned()
        } else if !host.trim().is_empty() {
            format!("{host}:{port}")
        } else {
            "VNC Viewer".into()
        }
    }

    /// Connection state replaces the kind glyph, the way hook lifecycle
    /// does for terminals: one glance answers "is the remote still up"
    /// without reading the pane.
    fn vnc_tab_status(&self, session: &str) -> Option<(AgentState, &'static str, Color32)> {
        self.state
            .vnc_sessions
            .iter()
            .find(|candidate| candidate.id == session)
            .map(|candidate| {
                use terminator_core::vnc::VncSessionStatus;
                let (state, icon) = match candidate.status {
                    VncSessionStatus::Connected => (AgentState::Running, "Circle"),
                    VncSessionStatus::Connecting => (AgentState::Running, "LoaderCircle"),
                    VncSessionStatus::Failed => (AgentState::Failed, "CircleAlert"),
                    VncSessionStatus::Disconnected => (AgentState::Stopped, "CircleStop"),
                };
                (
                    state,
                    icon,
                    crate::sidebar_ui::state_color(state, &self.theme),
                )
            })
    }

    /// Resolved leading icons for a terminal tab. Process inspection supplies
    /// the brand before a hook exists. Hook lifecycle then replaces the
    /// session-kind glyph (spinning while running). Unknown sessions resolve
    /// to no icons.
    pub(in super::super) fn tab_leading(&self, sid: &str) -> TabLeading {
        let presented = self.present_session(sid);
        let kind = self
            .state
            .sessions
            .iter()
            .find(|s| s.id == sid)
            .map(Self::session_kind_icon);
        let status = presented.lifecycle.map(|lifecycle| {
            (
                presented.status_icon,
                crate::sidebar_ui::state_color(lifecycle, &self.theme),
                lifecycle == AgentState::Running,
            )
        });
        TabLeading {
            unread: unread_completion(presented.lifecycle, presented.unread),
            brand: presented.brand_icon,
            kind: status
                .is_none()
                .then_some(kind.map(|icon| self.terminal_title_icon(sid, icon)))
                .flatten(),
            status,
        }
    }

    /// Strip tab tooltip head: the label, the session folder, then the
    /// program's window title.
    pub(super) fn strip_tooltip_head(&self, face: &TabFace) -> String {
        let session = face
            .sid
            .as_ref()
            .and_then(|sid| self.state.sessions.iter().find(|s| &s.id == sid));
        let mut tooltip = tab_tooltip(&face.label, session.map(|s| s.cwd.as_path()));
        if let Some(title) = session.and_then(|s| self.terminal_program_title(&s.id)) {
            tooltip.push_str(&format!("\n{title}"));
        }
        tooltip
    }
}
