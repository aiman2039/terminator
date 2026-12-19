use super::attention::*;
use super::explorer_rows::*;
use super::git_panel::*;
use crate::agent_presence::attention_status_icon;
use crate::{appearance, file_actions::FileAction, icons};
#[cfg(feature = "test-support")]
use crate::{preferences::ExplorerSearchMode, services::ContextData, workspace_ops};
use eframe::egui::{self};
use std::path::Path;
#[cfg(feature = "test-support")]
use std::path::PathBuf;
use terminator_core::appearance::AppearanceConfig;
use terminator_core::{AgentState, Notification, ReviewMode};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attention_badge_label_covers_the_count_matrix() {
        assert_eq!(attention_badge_label(0, 0), "");
        assert_eq!(attention_badge_label(0, 2), "2 unread");
        assert_eq!(attention_badge_label(3, 0), "3 waiting");
        assert_eq!(attention_badge_label(3, 2), "3 waiting · 2 unread");
    }

    #[test]
    fn agents_summary_joins_attention_and_activity() {
        assert_eq!(activity_label(0, 0), "");
        assert_eq!(activity_label(2, 0), "2 working");
        assert_eq!(activity_label(0, 1), "1 done");
        assert_eq!(activity_label(2, 1), "2 working · 1 done");
        assert_eq!(join_labels("", ""), "");
        assert_eq!(join_labels("1 waiting", ""), "1 waiting");
        assert_eq!(join_labels("", "2 working"), "2 working");
        assert_eq!(
            join_labels("1 waiting", "2 working · 1 done"),
            "1 waiting · 2 working · 1 done"
        );
    }

    #[test]
    fn session_row_state_shows_wait_age_and_hides_unknown() {
        use crate::agent_presence::row_state;
        let state = |s, since| row_state(s, since, 1_000);
        assert_eq!(
            state(AgentState::WaitingInput, Some(988)).as_deref(),
            Some("waiting 12s")
        );
        assert_eq!(
            state(AgentState::WaitingPermission, Some(880)).as_deref(),
            Some("waiting 2m")
        );
        assert_eq!(
            state(AgentState::WaitingInput, None).as_deref(),
            Some("waiting")
        );
        assert_eq!(
            state(AgentState::Running, Some(0)).as_deref(),
            Some("working")
        );
        assert_eq!(state(AgentState::Completed, None).as_deref(), Some("done"));
        assert_eq!(state(AgentState::Failed, None).as_deref(), Some("failed"));
        assert_eq!(state(AgentState::Unknown, None), None);
        assert_eq!(state(AgentState::Stopped, None), None);
    }

    #[test]
    fn state_counters_go_waiting_failed_working_done_and_keep_waiting() {
        use crate::agent_presence::StateCounts;
        let theme = AppearanceConfig::default();
        let counts = StateCounts::of([
            AgentState::Running,
            AgentState::Completed,
            AgentState::WaitingInput,
            AgentState::Failed,
            AgentState::Running,
            AgentState::Unknown,
        ]);
        let counters = state_counters(counts, &theme);
        let shown: Vec<_> = counters.iter().map(|c| (c.icon, c.count, c.keep)).collect();
        assert_eq!(
            shown,
            vec![
                ("ShieldQuestion", 1, true),
                ("CircleAlert", 1, false),
                ("LoaderCircle", 2, false),
                ("CircleCheck", 1, false),
            ]
        );
        assert_eq!(counters[0].color, appearance::color(&theme.status_waiting));
        assert!(state_counters(StateCounts::default(), &theme).is_empty());
    }

    /// "waiting 2m" keeps the waiting color; other spaced trailing text
    /// (outside session rows) stays weak.
    #[test]
    fn a_waiting_session_row_shows_its_words_in_the_waiting_color() {
        let ctx = egui::Context::default();
        appearance::install(&ctx);
        let amber = egui::Color32::from_rgb(221, 184, 120);
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 200.0),
                )),
                ..Default::default()
            },
            |ui| {
                appearance::session_row_spec(
                    ui,
                    appearance::SessionRowSpec {
                        label: "Terminal 1",
                        icon: "ShieldQuestion",
                        selected: false,
                        trailing: "waiting 2m",
                        tint: amber,
                        icon_tint: Some(amber),
                        spin: false,
                        subtitle: None,
                        brand: None,
                        current: false,
                        status_dot: Some(egui::Color32::GREEN),
                    },
                );
            },
        );
        let color = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text() == "waiting 2m" => {
                    Some(text.galley.job.sections[0].format.color)
                }
                _ => None,
            });
        output.textures_delta.clear();
        assert_eq!(color, Some(amber));
    }

    #[test]
    fn explorer_query_filter_is_case_insensitive_and_keeps_directories() {
        let pattern = |query: &str| crate::name_search::NamePattern::new(query);
        let keeps = |label: &str, directory: bool, query: &str| {
            explorer_query_keeps_file(label, directory, pattern(query).as_ref())
        };
        assert!(explorer_query_keeps_file("README.md", false, None));
        assert!(keeps("README.md", false, "read"));
        assert!(keeps("MAIN.RS", false, "main"));
        assert!(keeps("domain.rs", false, "main"));
        assert!(!keeps("main.rs", false, "test"));
        assert!(keeps("main.rs", false, "*.RS"));
        assert!(!keeps("domain.rs", false, "main*"));
        assert!(keeps("src", true, "test"));
        assert!(explorer_query_keeps_file("src", true, None));
    }

    #[test]
    fn inbox_rows_fold_notices_per_session() {
        struct NoticeInput<'a> {
            id: &'a str,
            session: &'a str,
            invocation: &'a str,
            created: u64,
        }

        fn notice(input: NoticeInput<'_>) -> Notification {
            let NoticeInput {
                id,
                session,
                invocation,
                created,
            } = input;
            Notification {
                id: id.into(),
                session_id: session.into(),
                invocation_id: invocation.into(),
                request_id: None,
                state: AgentState::WaitingInput,
                summary: String::new(),
                details: String::new(),
                created,
                read: false,
                dismissed: false,
                resolved: false,
                snoozed_until: 0,
                prompt_key: None,
                turn_id: None,
                passive: false,
                uncertain: false,
            }
        }
        let groups = group_notices(vec![
            notice(NoticeInput {
                id: "n1",
                session: "s",
                invocation: "a",
                created: 3,
            }),
            notice(NoticeInput {
                id: "n2",
                session: "s",
                invocation: "a",
                created: 2,
            }),
            notice(NoticeInput {
                id: "n3",
                session: "s",
                invocation: "b",
                created: 1,
            }),
            notice(NoticeInput {
                id: "n4",
                session: "t",
                invocation: "a",
                created: 0,
            }),
        ]);
        // Repeated agent runs in one session fold into a single row.
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].notices.len(), 3);
        assert_eq!(groups[0].notices[0].id, "n1");
        assert_eq!(groups[0].notices[1].id, "n2");
        assert_eq!(groups[0].notices[2].id, "n3");
        assert_eq!(groups[1].notices[0].id, "n4");
        assert!(group_notices(vec![]).is_empty());
    }

    #[test]
    fn git_click_actions_route_by_viewer_preference_and_capability() {
        use FileAction::*;
        assert_eq!(ReviewMode::default(), ReviewMode::Native);
        for (deleted, staged, clicked, mode, advertised, expected) in [
            (false, None, true, ReviewMode::Native, false, Some(Open)),
            (false, None, true, ReviewMode::Neovim, true, Some(Open)),
            (true, None, true, ReviewMode::Native, false, None),
            (
                false,
                Some(false),
                true,
                ReviewMode::Native,
                false,
                Some(NativeWorkingDiff),
            ),
            (
                false,
                Some(true),
                true,
                ReviewMode::Native,
                true,
                Some(NativeStagedDiff),
            ),
            (
                false,
                Some(false),
                true,
                ReviewMode::Neovim,
                false,
                Some(NativeWorkingDiff),
            ),
            (
                false,
                Some(true),
                true,
                ReviewMode::Neovim,
                false,
                Some(NativeStagedDiff),
            ),
            (
                false,
                Some(false),
                true,
                ReviewMode::Neovim,
                true,
                Some(WorkingDiff),
            ),
            (
                false,
                Some(true),
                true,
                ReviewMode::Neovim,
                true,
                Some(StagedDiff),
            ),
            (
                true,
                Some(false),
                true,
                ReviewMode::Neovim,
                true,
                Some(WorkingDiff),
            ),
            (false, Some(false), false, ReviewMode::Neovim, true, None),
        ] {
            assert_eq!(
                git_click_action(GitClickActionInput {
                    deleted,
                    staged,
                    clicked,
                    review_mode: mode,
                    neovim_review: advertised
                }),
                expected,
                "deleted={deleted} staged={staged:?} clicked={clicked} mode={mode:?} advertised={advertised}"
            );
        }
    }

    #[test]
    fn clipped_attention_cards_keep_the_same_height_as_visible_cards() {
        let notice = Notification {
            id: "notice".into(),
            session_id: "session".into(),
            invocation_id: "agent".into(),
            request_id: None,
            state: AgentState::WaitingInput,
            summary: "waiting".into(),
            details: String::new(),
            created: 1,
            read: false,
            dismissed: false,
            resolved: false,
            snoozed_until: 0,
            prompt_key: None,
            turn_id: None,
            passive: false,
            uncertain: false,
        };
        let theme = AppearanceConfig::default();
        for selected in [false, true] {
            let measure = |clipped: bool| {
                let ctx = egui::Context::default();
                appearance::install(&ctx);
                let mut height = 0.0;
                let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                    if clipped {
                        ui.set_clip_rect(egui::Rect::NOTHING);
                    }
                    let start = ui.next_widget_position().y;
                    attention_card(
                        ui,
                        AttentionCard {
                            theme: &theme,
                            notice: &notice,
                            session: None,
                            selected,
                            highlight: false,
                            brand_icon: None,
                            brand_label: None,
                            pinned: false,
                            triage: false,
                            usage: &[],
                            group_extra: &[],
                        },
                    );
                    height = ui.next_widget_position().y - start;
                });
                output.textures_delta.clear();
                if clipped {
                    assert!(
                        output
                            .shapes
                            .iter()
                            .all(|s| !matches!(s.shape, egui::Shape::Text(_)))
                    );
                }
                height
            };
            assert_eq!(measure(false), measure(true));
        }
    }

    #[test]
    fn variable_cards_reuse_measured_height_but_remeasure_after_resize() {
        let ctx = egui::Context::default();
        let mut draws = 0;
        let mut heights = Vec::new();
        for (width, clipped) in [(300.0, false), (300.0, true), (150.0, true)] {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_width(width);
                if clipped {
                    ui.set_clip_rect(egui::Rect::NOTHING);
                }
                let start = ui.next_widget_position().y;
                cached_variable_card(ui, 42, |ui| {
                    draws += 1;
                    ui.group(|ui| {
                        ui.label(
                            "A long terminal message that wraps to multiple lines when resized",
                        );
                    })
                    .response
                    .rect
                });
                heights.push(ui.next_widget_position().y - start);
            });
            output.textures_delta.clear();
        }
        assert_eq!(draws, 2);
        assert_eq!(heights[0], heights[1]);
        assert!(heights[2] > heights[1]);
    }

    #[test]
    fn large_git_sidebar_only_builds_visible_rows() {
        let ctx = egui::Context::default();
        let mut rendered = 0;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_clip_rect(egui::Rect::from_min_size(
                    ui.next_widget_position(),
                    egui::vec2(300.0, 400.0),
                ));
                let start = ui.next_widget_position().y;
                let stride = GIT_TREE_ROW_HEIGHT + ui.spacing().item_spacing.y;
                for _ in 0..23_315 {
                    if skip_clipped_git_row(ui) {
                        continue;
                    }
                    rendered += 1;
                    appearance::file_row(appearance::FileRowInput {
                        ui,
                        label: "file.rs",
                        icon: icons::file_icon(std::path::Path::new("file.rs")),
                        selected: false,
                        height: GIT_TREE_ROW_HEIGHT,
                        trailing: "M",
                        tint: egui::Color32::WHITE,
                    });
                }
                assert!((ui.next_widget_position().y - start - stride * 23_315.0).abs() < 2.0);
            });
        });
        output.textures_delta.clear();
        assert!(rendered > 0 && rendered < 40, "built {rendered} rows");
    }

    #[test]
    fn message_preview_preserves_words_and_punctuation_without_markdown() {
        assert_eq!(
            notice_preview("**No.** A different user or a `mini-VM` does not help."),
            "No. A different user or a mini-VM does not help."
        );
        assert_eq!(
            notice_preview("**Ready**.\n\n[Open](https://example.com)"),
            "Ready. Open"
        );
    }

    #[test]
    fn resolved_permission_requests_do_not_count_as_waiting() {
        let mut notice = Notification {
            id: "notice".into(),
            session_id: "session".into(),
            invocation_id: "agent".into(),
            request_id: None,
            state: AgentState::WaitingPermission,
            summary: String::new(),
            details: String::new(),
            created: 0,
            read: false,
            dismissed: false,
            resolved: false,
            snoozed_until: 0,
            prompt_key: None,
            turn_id: None,
            passive: false,
            uncertain: false,
        };
        assert!(notice_waiting(&notice));
        assert!(notice_pending(&notice, 10));
        notice.snoozed_until = 11;
        assert!(!notice_pending(&notice, 10));
        notice.snoozed_until = 0;
        notice.dismissed = true;
        assert!(!notice_pending(&notice, 10));
        notice.dismissed = false;
        notice.resolved = true;
        assert!(!notice_pending(&notice, 10));
        assert!(!notice_waiting(&notice));
        notice.state = AgentState::WaitingInput;
        assert!(!notice_waiting(&notice));
        notice.resolved = false;
        assert!(notice_waiting(&notice));
    }

    #[test]
    fn attention_status_icon_is_unique_per_state() {
        let states = [
            AgentState::Unknown,
            AgentState::Running,
            AgentState::WaitingInput,
            AgentState::WaitingPermission,
            AgentState::Completed,
            AgentState::Failed,
            AgentState::Stopped,
        ];
        let icons: Vec<_> = states.into_iter().map(attention_status_icon).collect();
        let unique: std::collections::HashSet<_> = icons.iter().copied().collect();
        assert_eq!(unique.len(), icons.len());
        for state in states {
            assert!(!attention_status_detail(state).is_empty());
            assert!(!state.label().is_empty());
        }
    }

    #[test]
    fn change_tree_nests_directories_and_counts_files() {
        let a = terminator_git::Change {
            path: "/repo/src/a.rs".into(),
            status: " M".into(),
        };
        let b = terminator_git::Change {
            path: "/repo/src/deep/b.rs".into(),
            status: "??".into(),
        };
        let c = terminator_git::Change {
            path: "/repo/root.rs".into(),
            status: " M".into(),
        };
        let entries = vec![&a, &b, &c];
        let tree = build_change_tree(&entries, Some(Path::new("/repo")));
        assert_eq!(tree.files.len(), 1);
        assert_eq!(tree.dirs["src"].files.len(), 1);
        assert_eq!(tree.dirs["src"].dirs["deep"].files.len(), 1);
        assert_eq!(tree.dirs["src"].count_files(), 2);
        assert_eq!(tree.count_files(), 3);
        let mut all = Vec::new();
        tree.collect(&mut all);
        assert_eq!(all.len(), 3);
    }

    #[cfg(feature = "test-support")]
    fn recorded_target(ctx: &egui::Context, name: &str) -> Option<egui::Rect> {
        ctx.data(|data| data.get_temp(egui::Id::unique(("fixture-target", name))))
    }

    #[cfg(feature = "test-support")]
    fn click(rect: egui::Rect, mut draw: impl FnMut(Vec<egui::Event>)) {
        let pos = rect.center();
        draw(vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            draw(vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
    }

    #[cfg(feature = "test-support")]
    #[test]
    fn git_panel_renders_icon_controls_stats_and_committed_section() {
        let ctx = egui::Context::default();
        crate::appearance::install(&ctx);
        let context = ContextData {
            cwd: "/repo".into(),
            root: Some("/repo".into()),
            perforce: None,
            git_dirs: vec![],
            branch: "main".into(),
            changes: vec![
                terminator_git::Change {
                    path: "/repo/a.rs".into(),
                    status: " M".into(),
                },
                terminator_git::Change {
                    path: "/repo/new.rs".into(),
                    status: "??".into(),
                },
            ],
            decorations: std::collections::HashMap::default(),
            stats: std::collections::HashMap::from([(PathBuf::from("/repo/a.rs"), (4, 2))]),
            error: None,
        };
        let compare = workspace_ops::CompareData {
            root: Some("/repo".into()),
            upstream: Some("origin/main".into()),
            ahead: 1,
            behind: 0,
            base: Some("origin/main".into()),
            files: vec![workspace_ops::CommittedFile {
                path: "/repo/lib.rs".into(),
                letter: 'M',
                added: 3,
                deleted: 1,
            }],
            pr_ahead: None,
        };
        let branches = vec!["main".to_string(), "dev".to_string()];
        let theme = AppearanceConfig::default();
        let mut outcome = GitPanelOutcome::default();
        let draw = |events: Vec<egui::Event>, outcome: &mut GitPanelOutcome| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(360.0, 700.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let mut draft = String::new();
                    let mut input = GitPanelInput {
                        context: &context,
                        prepared: None,
                        review_mode: ReviewMode::Native,
                        neovim_review: false,
                        theme: &theme,
                        tab: GitTab::Commit,
                        view_list: false,
                        commits: &[],
                        shelves: &[],
                        branches: &branches,
                        commit_draft: &mut draft,
                        recent_messages: &[],
                        amend: &mut false,
                        signoff: &mut false,
                        collapse_generation: 0,
                        tree_open: true,
                        open_shortcut: "",
                        compare: Some(&compare),
                        base_ref: None,
                        focus_message: false,
                        commit_run: None,
                        commit_lock: Default::default(),
                        commit_failure: None,
                        list_error: None,
                    };
                    *outcome = git_panel(ui, &mut input);
                },
            );
            output.textures_delta.clear();
        };
        draw(vec![], &mut outcome);
        assert!(recorded_target(&ctx, "git-changes").is_some());
        assert!(recorded_target(&ctx, "git-history").is_some());
        assert!(recorded_target(&ctx, "git-collapse").is_some());
        assert!(recorded_target(&ctx, "git-file-a.rs").is_some());
        assert!(recorded_target(&ctx, "git-file-new.rs").is_some());
        assert!(recorded_target(&ctx, "git-committed-lib.rs").is_some());
        let stage_all = recorded_target(&ctx, "git-stage-all").expect("stage all is painted");
        click(stage_all, |events| draw(events, &mut outcome));
        assert!(outcome.stage_all);
    }

    #[cfg(feature = "test-support")]
    #[test]
    fn git_header_tabs_toolbar_and_more_menu_report_their_actions() {
        let make_context = || ContextData {
            cwd: "/repo".into(),
            root: Some("/repo".into()),
            perforce: None,
            git_dirs: vec![],
            branch: "main".into(),
            changes: vec![],
            decorations: std::collections::HashMap::default(),
            stats: std::collections::HashMap::default(),
            error: None,
        };
        let compare = workspace_ops::CompareData {
            root: Some("/repo".into()),
            upstream: Some("origin/main".into()),
            ahead: 1,
            behind: 0,
            base: Some("origin/main".into()),
            files: vec![],
            pr_ahead: None,
        };
        let branches = vec!["main".to_string(), "dev".to_string()];
        let theme = AppearanceConfig::default();
        let context = make_context();
        let draw = |ctx: &egui::Context,
                    width: f32,
                    events: Vec<egui::Event>,
                    outcome: &mut GitPanelOutcome| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 700.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let mut draft = String::new();
                    let mut input = GitPanelInput {
                        context: &context,
                        prepared: None,
                        review_mode: ReviewMode::Native,
                        neovim_review: false,
                        theme: &theme,
                        tab: GitTab::Commit,
                        view_list: false,
                        commits: &[],
                        shelves: &[],
                        branches: &branches,
                        commit_draft: &mut draft,
                        recent_messages: &[],
                        amend: &mut false,
                        signoff: &mut false,
                        collapse_generation: 0,
                        tree_open: true,
                        open_shortcut: "",
                        compare: Some(&compare),
                        base_ref: None,
                        focus_message: false,
                        commit_run: None,
                        commit_lock: Default::default(),
                        commit_failure: None,
                        list_error: None,
                    };
                    *outcome = git_panel(ui, &mut input);
                },
            );
            output.textures_delta.clear();
        };
        let wide = egui::Context::default();
        crate::appearance::install(&wide);
        let mut outcome = GitPanelOutcome::default();
        draw(&wide, 360.0, vec![], &mut outcome);
        for name in ["git-view-list", "git-expand", "git-collapse", "git-more"] {
            assert!(recorded_target(&wide, name).is_some(), "{name}");
        }
        // Base ref and branch compare wait in the ⋮ menu.
        assert!(recorded_target(&wide, "git-base-ref").is_none());
        assert!(recorded_target(&wide, "git-compare-refresh").is_none());
        let clicked = |name: &str| {
            let rect = recorded_target(&wide, name).unwrap_or_else(|| panic!("{name}"));
            let mut last = GitPanelOutcome::default();
            click(rect, |events| draw(&wide, 360.0, events, &mut last));
            last
        };
        assert!(clicked("git-view-list").toggle_list);
        assert_eq!(clicked("git-expand").expand_all, Some(true));
        assert_eq!(clicked("git-collapse").expand_all, Some(false));
        assert_eq!(
            clicked("git-stash").tab,
            Some(crate::sidebar_ui::GitTab::Stash)
        );
        assert_eq!(
            clicked("git-history").tab,
            Some(crate::sidebar_ui::GitTab::History)
        );
        assert_eq!(clicked("git-changes").tab, None, "Commit is already open");
        let _ = clicked("git-more");
        draw(&wide, 360.0, vec![], &mut outcome);
        assert!(recorded_target(&wide, "git-base-ref").is_some());
        assert!(clicked("git-compare-refresh").refresh_compare);
        // A narrow sidebar keeps every toolbar icon on its one row.
        let narrow = egui::Context::default();
        crate::appearance::install(&narrow);
        let mut outcome = GitPanelOutcome::default();
        draw(&narrow, 200.0, vec![], &mut outcome);
        let list = recorded_target(&narrow, "git-view-list").expect("list toggle");
        let collapse = recorded_target(&narrow, "git-collapse").expect("collapse");
        assert!((list.center().y - collapse.center().y).abs() < 1.0);
        assert!(collapse.right() <= 200.0, "{collapse:?}");
    }

    #[test]
    fn sidebar_groups_live_sessions_per_workspace_tab_in_layout_order() {
        use super::super::explorer_projects::group_session_ids_by_tab;
        let tabs = vec![
            (
                "tab-a".to_string(),
                vec!["s2".to_string(), "s1".to_string()],
            ),
            ("tab-b".to_string(), vec!["s3".to_string()]),
            ("tab-empty".to_string(), vec!["gone".to_string()]),
        ];
        // Live order differs from layout order; s4 is in no tab (background).
        let live = vec![
            "s1".to_string(),
            "s2".to_string(),
            "s3".to_string(),
            "s4".to_string(),
        ];
        let (groups, overflow) = group_session_ids_by_tab(&tabs, &live);
        // Layout order wins inside each tab; empty tabs are skipped.
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].0, "tab-a");
        assert_eq!(groups[0].1, vec!["s2".to_string(), "s1".to_string()]);
        assert_eq!(groups[1].0, "tab-b");
        assert_eq!(groups[1].1, vec!["s3".to_string()]);
        assert_eq!(overflow, vec!["s4".to_string()]);
    }

    #[test]
    fn sidebar_dedupes_a_session_listed_in_two_tabs() {
        use super::super::explorer_projects::group_session_ids_by_tab;
        let tabs = vec![
            ("tab-a".to_string(), vec!["s1".to_string()]),
            (
                "tab-b".to_string(),
                vec!["s1".to_string(), "s2".to_string()],
            ),
        ];
        let live = vec!["s1".to_string(), "s2".to_string()];
        let (groups, overflow) = group_session_ids_by_tab(&tabs, &live);
        assert_eq!(groups[0].1, vec!["s1".to_string()]);
        assert_eq!(groups[1].1, vec!["s2".to_string()]);
        assert!(overflow.is_empty());
    }

    #[cfg(feature = "test-support")]
    #[test]
    fn explorer_segmented_switches_to_contents_mode() {
        let ctx = egui::Context::default();
        crate::appearance::install(&ctx);
        let mut mode = ExplorerSearchMode::Names;
        let draw = |events: Vec<egui::Event>, mode: &mut ExplorerSearchMode| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320.0, 80.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| explorer_segmented(ui, mode),
            );
            output.textures_delta.clear();
        };
        draw(vec![], &mut mode);
        let contents = recorded_target(&ctx, "explorer-mode-contents").expect("contents cell");
        click(contents, |events| draw(events, &mut mode));
        assert_eq!(mode, ExplorerSearchMode::Contents);
    }
}
