//! Starts a new swarm board, or runs a stopped one again.
use super::*;

pub(super) fn start_swarm(paths: Paths, args: StartArgs) -> Result<()> {
    let project = project_of(&paths, &args.project)?;
    if ui_preferences::trust_answer(&paths.data, &project.path) == Some(false) {
        bail!("This project is not trusted; swarms stay off");
    }
    let commands = commands::Commands::of(&args)?;
    commands::check_programs(&commands.worker, commands.reviewer.as_deref())?;
    let remote = remote_start::select(&paths, &project, (args.remote.as_deref(), &commands))?;
    // Remote workers make worktrees on their own host. Local tasks still
    // check the local repository when their worktree is created.
    if !args.no_worktree && remote.is_empty() {
        worktrees::preflight(&project.path)?;
    }
    let now = terminator_core::now();
    let id = args.board.unwrap_or_else(|| format!("swarm-{now}"));
    let name = args
        .name
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| id.clone());
    let config = BoardConfig {
        id: id.clone(),
        name,
        goal: args.goal,
        project_id: project.id.clone(),
        project_path: project.path.clone(),
        lead_command: commands.lead,
        worker_command: commands.worker,
        reviewer_command: commands.reviewer,
        max_workers: args.workers,
        lease_secs: args.lease,
        auto_worktree: !args.no_worktree,
        lead_session: None,
        created_at: now,
        ended: false,
    };
    let dir = db::create_board(&paths.data, &config)?;
    placement::set_workers(&db::open_db(&dir)?, &remote)?;
    let lock = events::hold_runner(&dir)?;
    run_board((paths, project), (config, dir), (lock, "started"))
}

fn run_board(
    (paths, project): (Paths, Project),
    (config, dir): (BoardConfig, PathBuf),
    (lock, how): (std::fs::File, &str),
) -> Result<()> {
    let link = Box::new(DaemonLink(paths.clone()));
    let pool = remote::Pool::open(&dir, &config, link)?;
    let interrupted = runner::interrupt_flag()?;
    Output::line_or_drop(format_args!("Swarm {}: {how}", config.id));
    runner::SwarmRunner::new(paths, project, (config, pool), (dir, interrupted)).run(lock)
}

pub(super) fn resume_swarm(paths: Paths, board: &str) -> Result<()> {
    let dir = db::board_dir(&paths.data, board)?;
    let conn = db::open_db(&dir)?;
    let mut config = db::read_config(&conn)?;
    let project = project_of(&paths, &config.project_id)?;
    if ui_preferences::trust_answer(&paths.data, &project.path) == Some(false) {
        bail!("This project is not trusted; swarms stay off");
    }
    commands::check_programs(&config.worker_command, config.reviewer_command.as_deref())?;
    if config.auto_worktree && placement::workers(&conn)?.is_empty() {
        worktrees::preflight(&project.path)?;
    }
    // Hold the lock before touching the board, so a failed resume leaves
    // it as it was. `hold_runner` rides out brief status probes.
    let lock = events::hold_runner(&dir)
        .map_err(|_| anyhow::anyhow!("Swarm {board} is already running"))?;
    placement::read_all(&conn)?;
    events::clear_cancel(&dir)?;
    db::set_ended(&conn, false)?;
    config.ended = false;
    run_board((paths, project), (config, dir), (lock, "resumed"))
}
