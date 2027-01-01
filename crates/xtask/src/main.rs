//! Repository automation in Rust. No Python interpreter or downloaded test runner.
#![forbid(unsafe_code)]
// The harness fails the process on a broken fixture. That is an assertion, not a library error.
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "Dev tool: a failed step aborts the task"
)]
// xtask is a developer CLI; its stdout/stderr is the task report.
#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "xtask is a developer CLI; its output is the task report"
)]
mod browser_fixture;
#[cfg(test)]
mod guards;
mod harness;
mod idle_fixture;
mod integration;
mod ios_core;
mod launch;
mod linux;
mod native;
mod notification_perf;
mod package;
#[cfg(unix)]
mod phone_e2e;
#[cfg(not(unix))]
mod phone_e2e {
    use anyhow::Result;
    use std::path::Path;

    pub fn run(_parent: &Path, _runs: u32) -> Result<()> {
        anyhow::bail!("phone-e2e runs only on Unix hosts")
    }
}
mod regressions;
mod release;
mod sbom;
mod ssh_fixture;
mod zip_writer;
use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::{path::PathBuf, time::Duration};

#[derive(Parser)]
#[command(about = "Terminator build, packaging, and isolated regression tasks")]
struct Args {
    #[command(subcommand)]
    task: Task,
}
#[derive(Subcommand)]
enum Task {
    /// Validate the current checkout, then commit, push and release it.
    #[command(args_override_self = true)]
    Release(release::Options),
    /// Run the local platform's isolated release checks.
    ReleaseCheck {
        #[arg(long, env = "RUNNER_TEMP")]
        output: PathBuf,
        /// Rerun only these fixture steps (comma-separated), after the build.
        #[arg(long, value_delimiter = ',')]
        only: Vec<String>,
    },
    /// Execute release checks on a Windows OpenSSH host.
    ReleaseWindows {
        source: PathBuf,
        artifacts: PathBuf,
        #[arg(long, env = "TERMINATOR_WINDOWS_HOST")]
        host: String,
        #[arg(
            long,
            env = "TERMINATOR_WINDOWS_BASH",
            default_value = "C:/Program Files/Git/bin/bash.exe"
        )]
        bash: String,
    },
    /// Bump the workspace minor version without resolving dependencies.
    BumpVersion,
    /// Compose local launch assets from validated native captures.
    LaunchAssets,
    /// Verify idle shells close without confirmation using isolated real shells.
    IdleClose,
    BrowserCheck,
    /// Install test dependencies and validate inside a disposable Linux container.
    LinuxCheck {
        #[arg(long)]
        browser: bool,
        #[arg(long)]
        wayland: bool,
    },
    #[command(hide = true)]
    LinuxDesktop {
        #[arg(value_parser=["x11","wayland"])]
        backend: String,
        #[arg(long)]
        case: Option<String>,
        #[arg(long)]
        browser: bool,
    },
    /// Package local binaries; does not install or publish.
    Package {
        #[arg(long)]
        debug: bool,
        /// Emit Cargo HTML timing reports for the application build.
        #[arg(long)]
        timings: bool,
        #[arg(long)]
        output: Option<PathBuf>,
        /// Build without the OS webview (no WebKitGTK link) for older Linux distributions.
        #[arg(long)]
        portable: bool,
    },
    /// Fill package-manager templates in `packaging/` (Homebrew, AUR,
    /// WinGet, Scoop, Chocolatey, APT, DNF and Snapcraft) for a release from
    /// its SHA256SUMS file. Writes local files only.
    PackageManifests {
        #[arg(long)]
        version: String,
        #[arg(long)]
        sums: PathBuf,
        #[arg(long)]
        output: Option<PathBuf>,
        /// Base URL for the APT and DNF repositories.
        #[arg(long)]
        repo_url: Option<String>,
    },
    /// Build and package a local DMG without installing it.
    LocalDmg {
        #[arg(long)]
        release: bool,
        #[arg(long)]
        styled: bool,
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long)]
        timings: bool,
    },
    /// Create a drag-to-Applications DMG from a prebuilt app (requires create-dmg).
    Dmg {
        #[arg(long)]
        app: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Embed Sparkle into a prebuilt Apple Silicon app.
    Assemble {
        #[arg(long)]
        app: PathBuf,
        #[arg(long)]
        sparkle: PathBuf,
        #[arg(long)]
        build_number: u64,
        #[arg(long)]
        output: PathBuf,
    },
    /// Real-PTY, auth, hooks, reconnect, and daemon-recovery checks.
    Integration {
        /// Run one group only: run, controls, hook_controls, flows or
        /// regressions.
        #[arg(long)]
        only: Option<String>,
    },
    /// Opt-in live SSH checks against the Docker fixture (host keys,
    /// `ControlMaster` reuse, forwards, transfers). Skips without Docker.
    Ssh {
        /// Fail instead of skipping when Docker or the fixture is unavailable.
        #[arg(long)]
        require: bool,
    },
    /// Quiet Glow GUI fixtures. Requires a desktop and test-support build.
    Gui(GuiArgs),
    /// Bounded daemon transport/PTY load (does not measure GUI FPS).
    Load {
        #[arg(long, default_value = "10")]
        seconds: u64,
        #[arg(long)]
        conditional: bool,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Compare two load-report JSON files.
    CompareLoad {
        before: PathBuf,
        after: PathBuf,
    },
    /// Isolated A/B benchmark of the daemon notification path.
    NotificationPerf(notification_perf::Options),
    /// Count Git/PR subprocesses in an isolated native refresh fixture.
    CommandCounts {
        #[arg(long, default_value = "5")]
        seconds: u64,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Opt-in real Muse offline echo fixture (no model calls).
    MuseEcho {
        #[arg(long)]
        muse: PathBuf,
    },
    /// Generate and check CycloneDX 1.5 SBOMs for the workspace (cargo-cyclonedx).
    Sbom {
        /// Folder for the SBOM files (default target/sbom).
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Build the relay protocol core for iOS: Swift bindings and ios/RelayCore.xcframework.
    IosCore {
        /// Debug build instead of release.
        #[arg(long)]
        debug: bool,
    },
    /// iPhone relay end to end without an iPhone: local `wrangler dev`
    /// relay, isolated debug daemon and a software phone. Build the
    /// workspace and run `npm ci` in relay/ first.
    PhoneE2e {
        /// Parent folder for the temp state (keep the path short).
        #[arg(long, default_value = "/tmp")]
        dir: PathBuf,
        /// How many full runs (fresh relay and daemon each).
        #[arg(long, default_value_t = 1)]
        runs: u32,
    },
}
fn main() -> Result<()> {
    if invoked_as(|name| name == "terminator-test-shell") {
        return test_shell_sink();
    }
    if invoked_as(|name| name == "git" || name == "ps" || name == "gh") {
        return integration::git_shim();
    }
    dispatch(Args::parse().task)
}
/// Whether this executable was started under a file name matching `matches`.
fn invoked_as(matches: impl Fn(&std::ffi::OsStr) -> bool) -> bool {
    std::env::args_os()
        .next()
        .and_then(|p| {
            PathBuf::from(p)
                .file_name()
                .map(std::borrow::ToOwned::to_owned)
        })
        .is_some_and(|name| matches(&name))
}
fn test_shell_sink() -> Result<()> {
    // Native-input fixtures use a non-executing PTY sink, so desktop typing
    // can never become shell commands or appear in their captures.
    #[cfg(unix)]
    {
        let mut attributes = rustix::termios::tcgetattr(std::io::stdin())
            .map_err(|_| anyhow::anyhow!("Fixture sink requires a PTY"))?;
        attributes
            .local_modes
            .remove(rustix::termios::LocalModes::ECHO | rustix::termios::LocalModes::ECHONL);
        rustix::termios::tcsetattr(
            std::io::stdin(),
            rustix::termios::OptionalActions::Now,
            &attributes,
        )
        .map_err(|_| anyhow::anyhow!("Cannot disable fixture echo"))?;
    }
    #[cfg(not(unix))]
    anyhow::ensure!(
        false,
        "Fixture sink requires a Unix PTY; Windows fixtures are not implemented yet"
    );
    std::io::copy(&mut std::io::stdin(), &mut std::io::sink())?;
    Ok(())
}
fn dispatch(task: Task) -> Result<()> {
    match task {
        Task::Release(options) => release::run(options),
        Task::ReleaseCheck { output, only } => release::checks::run(&output, &only),
        Task::ReleaseWindows {
            source,
            artifacts,
            host,
            bash,
        } => release::windows::run(release::windows::RunInput {
            source: &source,
            artifacts: &artifacts,
            host: &host,
            bash: &bash,
        }),
        Task::BumpVersion => release::version::bump(&harness::root()).map(|_| ()),
        Task::LaunchAssets => launch::run(),
        Task::IdleClose => idle_fixture::run(),
        Task::BrowserCheck => browser_fixture::run(),
        Task::LinuxCheck { browser, wayland } => linux::check(browser, wayland),
        Task::LinuxDesktop {
            backend,
            browser,
            case,
        } => linux::desktop(&backend, browser, case.as_deref()),
        Task::Package {
            debug,
            timings,
            output,
            portable,
        } => package::run(debug, timings, output, portable),
        Task::PackageManifests {
            version,
            sums,
            output,
            repo_url,
        } => package::manifests(&version, &sums, output, repo_url),
        Task::LocalDmg {
            release,
            styled,
            output,
            timings,
        } => package::local_dmg(package::LocalDmgInput {
            release,
            styled,
            destination: output,
            timings,
        }),
        Task::Dmg { app, output } => package::dmg(&app, &output),
        Task::Assemble {
            app,
            sparkle,
            build_number,
            output,
        } => package::assemble(package::AssembleInput {
            app: &app,
            sparkle: &sparkle,
            build_number,
            destination: &output,
        }),
        Task::Integration { only } => integration_all(only.as_deref()),
        Task::Ssh { require } => ssh_fixture::run(require),
        Task::Gui(args) => args.run(),
        Task::Load {
            seconds,
            output,
            conditional,
        } => integration::load(Duration::from_secs(seconds), output, conditional),
        Task::CompareLoad { before, after } => compare_load(&before, &after),
        Task::NotificationPerf(options) => notification_perf::run(options),
        Task::CommandCounts { seconds, output } => integration::command_counts(seconds, output),
        Task::MuseEcho { muse } => integration::muse(&muse),
        Task::Sbom { output } => sbom::run(output.as_deref()),
        Task::IosCore { debug } => ios_core::run(debug),
        Task::PhoneE2e { dir, runs } => phone_e2e::run(&dir, runs),
    }
}
/// One integration group: its `--only` name and its checks.
type Group = (&'static str, fn() -> Result<()>);

fn integration_all(only: Option<&str>) -> Result<()> {
    let groups: [Group; 6] = [
        ("run", integration::run),
        ("controls", integration::controls),
        ("hook_controls", integration::hook_controls),
        ("flows", integration::flows),
        ("swarm", integration::swarm),
        ("regressions", regressions::run),
    ];
    anyhow::ensure!(
        only.is_none_or(|only| groups.iter().any(|(name, _)| *name == only)),
        "Unknown integration group"
    );
    std::thread::scope(|scope| -> Result<()> {
        let tasks: Vec<_> = groups
            .into_iter()
            .filter(|(name, _)| only.is_none_or(|only| *name == only))
            .map(|(name, group)| (name, scope.spawn(group)))
            .collect();
        let mut failures = Vec::new();
        for (name, task) in tasks {
            match task.join() {
                Ok(Ok(())) => {}
                Ok(Err(error)) => failures.push(format!("{name}: {error:#}")),
                Err(_) => failures.push(format!("{name}: panicked")),
            }
        }
        anyhow::ensure!(
            failures.is_empty(),
            "Integration failures:\n{}",
            failures.join("\n")
        );
        Ok(())
    })
}
fn compare_load(before: &std::path::Path, after: &std::path::Path) -> Result<()> {
    let a: serde_json::Value = serde_json::from_slice(&std::fs::read(before)?)?;
    let b: serde_json::Value = serde_json::from_slice(&std::fs::read(after)?)?;
    let mut comparison = serde_json::Map::new();
    for key in ["snapshot_p95_ms", "daemon_peak_rss_kib", "bytes_received"] {
        let old = a
            .get(key)
            .and_then(serde_json::Value::as_f64)
            .with_context(|| format!("Missing baseline metric {key}"))?;
        let new = b
            .get(key)
            .and_then(serde_json::Value::as_f64)
            .with_context(|| format!("Missing current metric {key}"))?;
        comparison.insert(key.into(),serde_json::json!({"before":old,"after":new,"ratio":if old==0.0 {None}else{Some(new/old)}}));
    }
    println!("{}", serde_json::to_string_pretty(&comparison)?);
    Ok(())
}
#[derive(clap::Args)]
struct GuiArgs {
    #[arg(default_value = "all")]
    case: String,
    #[arg(long, default_value = "1")]
    scale: f32,
    #[arg(long)]
    narrow: bool,
    #[arg(long)]
    output: Option<PathBuf>,
    #[arg(long, default_value = "50")]
    sessions: usize,
    #[arg(long, default_value = "5")]
    seconds: u64,
    /// Parallel quiet GUI workers; native-input cases always run alone.
    #[arg(long, default_value = "8")]
    jobs: usize,
}
impl GuiArgs {
    fn run(self) -> Result<()> {
        let Self {
            case,
            scale,
            narrow,
            output,
            sessions,
            seconds,
            jobs,
        } = self;
        native::run(
            &case,
            native::Options {
                scale,
                narrow,
                output: output.unwrap_or(harness::artifacts().join("native")),
                sessions,
                seconds,
                jobs,
            },
        )
    }
}
