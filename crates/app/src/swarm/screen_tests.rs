//! The swarm screens as painted: what stays visible in a small pane, and
//! what a click on a sidebar row opens.
use super::*;
use crate::app::tests::support::{fixture, header_target};
use terminator_core::{
    swarm::{BoardConfig, ClaimRequest, SettleInput, worktree::worktree_name},
    worktrees::Registration,
};

const BOARD: &str = "swarm-1798268932";

struct Screen {
    app: App,
    ctx: egui::Context,
    dir: tempfile::TempDir,
    size: egui::Vec2,
}

impl Screen {
    fn new(size: egui::Vec2) -> Self {
        let (app, ctx, dir) = fixture();
        Self {
            app,
            ctx,
            dir,
            size,
        }
    }

    fn paint(&mut self, events: &[egui::Event], page: impl Fn(&mut App, &mut egui::Ui)) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
            events: events.to_vec(),
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| page(&mut self.app, ui));
        output.textures_delta.clear();
    }

    fn click(&mut self, target: &str, page: impl Fn(&mut App, &mut egui::Ui) + Copy) {
        let pos = header_target(&self.ctx)(target).expect(target).center();
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        self.paint(&[egui::Event::PointerMoved(pos), button(true)], page);
        self.paint(&[button(false)], page);
    }

    /// A stopped board with one failed task and its worktree under project
    /// `a`.
    fn add_board(&mut self) -> PathBuf {
        let config = BoardConfig {
            id: BOARD.into(),
            name: BOARD.into(),
            goal: "review the relay for security issues".into(),
            project_id: "a".into(),
            project_path: "/a".into(),
            lead_command: None,
            worker_command: "claude".into(),
            reviewer_command: None,
            max_workers: 2,
            lease_secs: 300,
            auto_worktree: true,
            lead_session: None,
            created_at: 0,
            ended: true,
        };
        let board = db::create_board(&self.app.paths.data, &config).unwrap();
        let mut conn = db::open_db(&board).unwrap();
        let task = CreateTask {
            key: "daemon-ops".into(),
            channel: CHANNEL_WORK.into(),
            role: "worker".into(),
            brief: "Review the daemon".into(),
            labels: BTreeMap::new(),
            needs: Vec::new(),
            created_by: "lead".into(),
        };
        tasks::create_task(&mut conn, &task).unwrap();
        let claim = ClaimRequest {
            channel: CHANNEL_WORK.into(),
            role: None,
            actor: "worker-1".into(),
            lease_secs: 300,
            worktree_name: None,
            remote: None,
        };
        tasks::claim_next(&mut conn, &claim).unwrap().unwrap();
        let failed = SettleInput {
            task_key: "daemon-ops",
            done: false,
            actor: "worker-1",
            note: Some("sh: claude: command not found"),
        };
        transitions::settle_task(&mut conn, &failed).unwrap();
        let path = self
            .dir
            .path()
            .join(format!("terminator-{}", worktree_name(BOARD, "daemon-ops")));
        std::fs::create_dir_all(&path).unwrap();
        let mut state = self.app.state.clone();
        state.projects.push(Project {
            id: "tree".into(),
            name: "tree".into(),
            path: path.clone(),
            layout: serde_json::Value::Null,
        });
        state.worktrees.push(Registration {
            project_id: "tree".into(),
            common_dir: "/a/.git".into(),
            path,
            created: 0,
            removed: false,
        });
        self.app.apply_state(state);
        board
    }

    /// Paints `page` until `done`; background reads need a moment.
    fn wait(&mut self, page: impl Fn(&mut App, &mut egui::Ui) + Copy, done: impl Fn(&App) -> bool) {
        let start = Instant::now();
        while !done(&self.app) {
            assert!(start.elapsed() < Duration::from_secs(10), "timed out");
            self.paint(&[], page);
            std::thread::sleep(Duration::from_millis(10));
        }
        self.paint(&[], page);
    }
}

fn sidebar(app: &mut App, ui: &mut egui::Ui) {
    app.projects(ui);
}

#[test]
fn start_swarm_stays_visible_in_every_pane_size() {
    for (width, height) in [(1400.0, 900.0), (900.0, 420.0), (460.0, 300.0)] {
        let mut screen = Screen::new(egui::vec2(width, height));
        screen.app.swarm.new_form.open = true;
        screen.app.swarm.new_form.goal = "one line\n".repeat(30);
        for _ in 0..3 {
            screen.paint(&[], App::swarm_board_view);
        }
        let start = header_target(&screen.ctx)("swarm-start").expect("start button");
        let pane = egui::Rect::from_min_size(egui::Pos2::ZERO, screen.size);
        let card = appearance::center_card_rect(pane);
        assert!(
            card.contains_rect(start),
            "{width}x{height}: {start:?} is outside {card:?}"
        );
    }
}

#[test]
fn an_open_task_and_the_board_controls_stay_in_the_pane() {
    for (width, height) in [(1200.0, 900.0), (760.0, 900.0), (380.0, 520.0)] {
        let mut screen = Screen::new(egui::vec2(width, height));
        let board = screen.add_board();
        let question = terminator_core::swarm::EscalateInput {
            key: "scope",
            actor: "lead",
            question: "Include the browser reply page in this review? Options: Yes | No",
            recommendation: Some("Yes"),
        };
        transitions::escalate_decision(&mut db::open_db(&board).unwrap(), &question).unwrap();
        screen.wait(App::swarm_board_view, |app| {
            app.swarm.selected_board.is_some()
        });
        let pane = egui::Rect::from_min_size(egui::Pos2::ZERO, screen.size);
        let card = header_target(&screen.ctx)("swarm-card:daemon-ops").expect("card");
        assert!(
            width < 700.0 || pane.contains_rect(card),
            "{width}: {card:?}"
        );
        let banner = header_target(&screen.ctx)("swarm-decisions").expect("decisions");
        assert!(banner.right() <= width, "{width}: decisions {banner:?}");
        for target in ["swarm-status", "swarm-resume"] {
            let rect = header_target(&screen.ctx)(target).expect(target);
            assert!(pane.contains_rect(rect), "{width}: {target} {rect:?}");
            assert!(rect.height() < 40.0, "{width}: {target} wraps: {rect:?}");
        }
        screen.app.swarm.selected_task = Some("daemon-ops".into());
        // The page scrolls to the thread, with an animation.
        for _ in 0..60 {
            screen.paint(&[], App::swarm_board_view);
        }
        let post = header_target(&screen.ctx)("swarm-post").expect("post button");
        assert!(pane.contains_rect(post), "{width}: {post:?}");
    }
}

#[test]
fn a_swarm_row_opens_the_board_and_a_task_row_opens_its_task() {
    let mut screen = Screen::new(egui::vec2(360.0, 600.0));
    screen.add_board();
    let row = format!("swarm-row:{BOARD}");
    screen.wait(sidebar, |app| app.swarm.known_glance(BOARD).is_some());
    let glance = screen.app.swarm.known_glance(BOARD).unwrap();
    assert_eq!(glance.title, "review the relay for security issues");
    // One row for the swarm; its checkouts are folded away.
    let target = header_target(&screen.ctx);
    assert!(target("worktree-row:tree").is_none() && target("swarm-task-row:tree").is_none());
    drop(target);

    screen.click(&row, sidebar);
    assert_eq!(screen.app.selected.as_deref(), Some("a"));
    screen.wait(App::swarm_board_view, |app| {
        app.swarm.selected_board.as_deref() == Some(BOARD) && app.swarm.reveal.is_none()
    });
    assert_eq!(screen.app.swarm.selected_task, None);

    let open = egui::Id::unique(("sidebar-swarm-open", BOARD));
    screen.ctx.data_mut(|data| data.insert_temp(open, true));
    screen.paint(&[], sidebar);
    screen.click("swarm-task-row:tree", sidebar);
    assert_eq!(screen.app.selected.as_deref(), Some("a"));
    assert_eq!(
        screen.app.swarm.selected_task.as_deref(),
        Some("daemon-ops")
    );
}

#[test]
fn a_removed_board_leaves_only_its_checkout_row() {
    let mut screen = Screen::new(egui::vec2(360.0, 600.0));
    let board = screen.add_board();
    std::fs::remove_dir_all(board).unwrap();
    screen.wait(sidebar, |app| app.swarm.glance_read(BOARD));
    let target = |name: &str| crate::diagnostics::current_rect(&screen.ctx, name);
    assert!(target(&format!("swarm-row:{BOARD}")).is_none());
    assert!(target("swarm-task-row:tree").is_none());
    assert!(target("worktree-row:tree").is_some());
    screen.click("worktree-row:tree", sidebar);
    assert_eq!(screen.app.selected.as_deref(), Some("tree"));
}

#[test]
fn retry_returns_every_failed_task_to_ready() {
    let mut screen = Screen::new(egui::vec2(1200.0, 800.0));
    let board = screen.add_board();
    screen
        .app
        .reopen_tasks(board.clone(), vec!["daemon-ops".into()]);
    screen.wait(App::swarm_board_view, |app| {
        !app.swarm.has_pending_actions()
    });
    let conn = db::open_db(&board).unwrap();
    let task = tasks::get_task(&conn, "daemon-ops").unwrap();
    assert_eq!(task.state, terminator_core::swarm::TaskState::Ready);
}
