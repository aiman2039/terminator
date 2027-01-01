## Release all components

`scripts/release-all.sh` bumps the workspace and iOS versions, commits, pushes `master`, and dispatches `.github/workflows/release.yaml`. The workflow runs checks before publication, releases Terminator with its Sparkle appcast, Homebrew cask/formula, package-manager manifests, optional APT/DNF repositories, AUR/WinGet/Scoop/Chocolatey/Snap publishing, uploads the iPhone app to TestFlight when `vars.IOS_TESTFLIGHT` is `true`, and deploys the relay when `vars.RELAY_DEPLOY` is `true`. See `docs/RELEASING.md`.

# Package manager packaging

- `python3 scripts/package-manifests.py --version VERSION --sums SHA256SUMS.txt --output DIR` fills the templates used by release jobs. `cargo xtask package-manifests` fills the same tree locally.
- `sh scripts/portable-linux.sh` builds the glibc 2.17 portable tarball, portable `.deb`/`.rpm`, AppDir and (on Linux hosts) AppImage + zsync. It needs Docker, `zsyncmake` and `mksquashfs` for the AppImage.
- `sh scripts/make-appdir.sh SRC DIR DESKTOP` builds one AppDir inside the CentOS 7 runtime image; `sh scripts/build-appimage.sh --appdir DIR --tag vVERSION --target TARGET --output DIR` packs it with pinned appimagetool 1.9.1.
- `sh scripts/package-repo.sh --dist DIR --base-url URL --key KEY.asc --output DIR [--passphrase-file FILE]` builds and locally verifies the signed APT and DNF repository tree.
- `sh scripts/build-snap.sh VERSION TARBALL OUTPUT_DIR` builds the classic snap with snapcraft.

## iOS app

`scripts/build-ios.sh` builds the iPhone app for the iOS Simulator without signing (no Apple account needed): it runs `cargo xtask ios-core --debug`, `xcodegen`, and the simulator `xcodebuild build`. Add `--test` to run the Swift unit tests on an available iPhone simulator.

`scripts/release-ios.sh` archives the app and uploads it to TestFlight. Locally it uses the Apple ID in Xcode → Settings → Accounts (team in `ios/project.yml`). In CI set `ASC_KEY_FILE`, `ASC_KEY_ID`, and `ASC_ISSUER_ID` to an App Store Connect API key instead. Without `--build`, it uses the UTC timestamp `YYYYMMDDHHMMSS` as the build number so every upload is higher than the last. `--build N` sets an explicit TestFlight build number, and `--export-only` writes `ios/build/export/TerminatorRemote.ipa` without uploading.

The Release workflow job `ios-testflight` starts after security checks for stable tags when `vars.IOS_TESTFLIGHT` is `true` (it runs in parallel with the long build checks; GitHub release publication still waits for every check). It reuses the iOS RelayCore cache and skips `cargo xtask ios-core` on a hit. Set the `production-release` environment secrets `APP_STORE_CONNECT_KEY_P8` (the `.p8` file content), `APP_STORE_CONNECT_KEY_ID`, `APP_STORE_CONNECT_ISSUER_ID`, `IOS_DISTRIBUTION_P12` (base64 of an Apple Distribution `.p12`), and `IOS_DISTRIBUTION_PASSWORD`. An App Store Connect API key cannot create a distribution certificate, so CI imports the `.p12`, fetches or creates the App Store profiles from the API, archives unsigned, signs on export, and uploads. Without `IOS_DISTRIBUTION_P12` the upload is skipped with a warning. The build number is the workflow run number. That trusted release job also uses kache on R2 (`.github/actions/kache`, prefix `terminator`, namespace `ios-testflight`, with the existing `production-release` environment secrets `KACHE_*`/`R2_*`) for compiled Rust outputs; without those secrets it runs without kache. The pull request iOS workflow never receives release R2 secrets. It can optionally use a dedicated iOS cache with repository secrets `IOS_KACHE_BUCKET`, `IOS_KACHE_ENDPOINT`, `IOS_R2_ACCESS_KEY_ID`, and `IOS_R2_SECRET_ACCESS_KEY` (prefix/namespace `ios-ci`); if they are absent it falls back to GitHub caches. Automatic PR jobs run only for PRs opened by the repository owner; manual dispatches run only on `master`, owner PRs read kache read-only, and only `master` pushes write it. See `docs/RELEASING.md` for the cache isolation rules.

# SBOM

`sh scripts/sbom.sh` (also `sh scripts/check.sh sbom`) runs `cargo xtask sbom`. It needs `cargo-cyclonedx` (`cargo install cargo-cyclonedx --locked`), generates CycloneDX 1.5 JSON SBOMs for every workspace member, checks each file, and copies them to `target/sbom` (or `--output DIR`). It removes the temporary files from crate folders and does not change release checks.

# Phone relay

`scripts/release-relay.sh` installs the exact lockfile dependencies with `npm ci`, tests, typechecks, and deploys the Cloudflare relay in `relay/`. Log in once with `cd relay && npx wrangler login`, or set `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID`. `--skip-checks` deploys without tests. The Release workflow has the same steps in its `relay` job for stable releases when `vars.RELAY_DEPLOY` is `true`; set the `production-release` environment secrets `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID`. See `relay/README.md` for the one-time APNs secrets.

# Rust development tasks

## Local release checks

`cargo xtask release` validates the current checkout without a source copy.
Host checks use the normal Cargo target directory and inherit compiler-cache
settings, including kache. It includes staged, unstaged, deleted, and untracked
files that Git does not ignore. Check the files before running it: a successful
release commits all of them. Keep source files unchanged until checks finish.

The Rust command requires host checks and a Windows runner unless Windows is
explicitly skipped. Linux checks run in CI (the `linux-release-check` job in
`.github/workflows/ci.yaml`, same image recipe, `--only gui,package` because
the Checks, E2E and Native GUI jobs run the other steps); the local release does not
run them and does not wait for CI. Add `--with-linux` to also run them locally
in Docker. `--skip-linux` is accepted for old scripts and changes nothing. The existing
`scripts/git-release.sh` wrapper keeps its default `--skip-windows` setting.
Missing required runners stop the flow. To validate all configured platforms
without committing or pushing:

```sh
export TERMINATOR_WINDOWS_HOST=your-windows-ssh-alias
cargo xtask release --check-only
```

For an explicit partial run on this Mac:

```sh
cargo xtask release --check-only --skip-windows
```

Remove `--check-only` to commit and release from `master`. The script checks
that local `master` contains remote `origin/master`, rejects existing version
tags, bumps the version in the checkout, and stops if source files change during
validation. `--check-only` tests the current version without a bump. Failed
validation restores the version files only if they still contain the script's
changes; concurrent edits are preserved. The real staging area stays unchanged
until publication. On success, it checks
the staged and committed trees against the tested tree, pushes `master` and
the version tag atomically without force, and dispatches Release on `master`
with the exact tag as an input.
The repository commit hook skips its duplicate checks only when its staged
tree equals `TERMINATOR_RELEASE_VALIDATED_TREE`; other hooks still run.

Host checks include the shared compiler, formatting, Clippy, workspace tests,
audit, license/source checks, real-PTY integration, idle-close, `gui all`, and
a release package build. macOS also cross-checks Windows with Clippy; this
requires zig 0.14.x and the installed `x86_64-pc-windows-msvc` Rust target.
Neovim, `cargo-audit`, `cargo-deny`, and `cargo-nextest` must be installed locally. The local
release flow does not require Python.
Native GUI checks require a desktop and any permissions required by the fixtures.
Live-provider tests, ignored tests, soak tests, signing, and notarization are
outside this local gate.

With `--with-linux`, Linux uses an Ubuntu 24.04 image, the repository Rust version, Neovim v0.11.6,
Xvfb/Openbox, software rendering, and the same checks and package build.
Coverage runs only in CI. The image links with mold and builds line-table debug
info, so parallel links fit in Docker's memory. It uses the Docker server's native architecture:
`linux/arm64` on Apple Silicon, or `linux/amd64` on x64 hosts. Emulation changes
the shell executable reported by the kernel and cannot pass the strict
idle-close identity checks. ARM64 local tests do not replace CI's x64 tests.
Docker must be running. Give the Docker VM at least 12 GB of memory (Docker
Desktop > Settings > Resources; 16 GB is better). With the 7.7 GB default,
parallel debug links of the GUI binaries can run out of memory (linker killed
with signal 9), and the release must limit build jobs. Linux reads the current checkout through a read-only
mount; it does not copy the source or use the host's build output. Images and Cargo build volumes are separate for each
architecture; registry and Git source caches are shared. The image imports
the installed toolchain from the official Rust image while keeping Ubuntu as
its runtime. Required components come from `rust-toolchain.toml`, plus clippy
and rustfmt, so fresh containers do not need to install missing
components. Audit, deny, nextest, and Neovim use pinned upstream binaries
with SHA-256 checksums for each architecture; the Cargo tools have
independent build stages. Bash, zsh, and fish are installed for idle-close tests.
An empty build context keeps source edits from invalidating setup layers.
The local image tag includes a SHA-256 digest of the Dockerfile, Rust version,
required components, and platform. An exact local match skips `docker build`
and Docker Hub authentication. Setup changes create a new tag and run the
build, reusing unchanged layers. Use `--rebuild-linux-image` to run the image
build explicitly. The first build needs registry access; an older image with
a different configuration is never used as a fallback. The run records its
Linux platform in `results.json`. Other CPU architectures and host-specific
GPU/desktop behavior still need their own validation.

During a registry outage, explicitly select an image that is already installed:
`./scripts/git-release.sh --with-linux --linux-image YOUR_NATIVE_LINUX_IMAGE`.
This overrides the Dockerfile configuration check; the release checks still
run inside the selected image. Missing images or an architecture mismatch stop
before host tests. The old x64 image cannot be used on Apple Silicon. Containers
use `--pull never`. This option conflicts with `--rebuild-linux-image`.

The built-in Windows runner uses `ssh` and `scp` with existing SSH key access.
Configure the Windows OpenSSH server and install Git Bash, Rust 1.101.0 with
rustfmt/Clippy, Neovim, `cargo-audit`, `cargo-deny`, and `cargo-nextest` 0.9.140. The remote SSH user
must be able to run these tools. `TERMINATOR_WINDOWS_BASH` can override
`C:/Program Files/Git/bin/bash.exe`. The runner transfers a Git source archive
without ignored files, build output, or local Git settings,
runs shared checks, workspace tests, and packaging, and downloads an artifact
archive even after a test failure. Remote source/log directories remain under
`%USERPROFILE%/.terminator-release/`; Cargo output is reused there. Windows
PTY and native GUI fixtures are still unsupported. An ARM Windows VM does not
replace the x64 Windows Server CI environment.

For another VM or runner tool, set `TERMINATOR_WINDOWS_RUNNER` to an executable.
It receives `SOURCE_DIRECTORY ARTIFACT_DIRECTORY`, must copy the source
unchanged, run `cargo xtask release-check` on Windows with an isolated
`RUNNER_TEMP`, collect artifacts, and return a nonzero status on any failure.

Logs, screenshots, packages, and `results.json` remain under
`.artifacts/releases/run-*`; skips are explicit in the summary. Each stage
records its steps (name, status, seconds, first error lines) in `results.json`,
and the release prints one summary of all stages at the end. Static checks
(fmt, audit, deny, Windows Clippy, async-boundary) and the fixture steps
(integration, idle-close, `gui all`, package) all run even after another one
fails; a Clippy or unit-test failure stops the platform. When host fixture steps
fail beside the Linux container, only those steps run again after Linux ends
(`release-check --only STEP,...`, logged as `host-retry`). The release
file lock prevents two local flows from running together and is released by
the OS when the process exits, including a forced stop. The file remains on
disk; do not delete it. For an empty legacy lock directory from the older
implementation, first confirm no release process is running, then remove
that directory with `rmdir .artifacts/release.lock` once.
A commit or push failure leaves local files, commits, and tags for inspection.
If dispatch fails after a successful push, retry only the printed
`gh workflow run release.yaml --ref master -f tag=vVERSION` command; do not bump again.
If master has moved, keep `--ref master` and pass the existing tag with `-f tag=vVERSION`; never dispatch on a tag ref.
GitHub Actions retains its final checks and hosted security/signing steps.

The release commands are implemented in `crates/xtask/src/release/`:

- `cargo xtask release`: validate, commit, push, and dispatch.
- `cargo xtask release-check --output DIRECTORY`: check this operating system;
  `RUNNER_TEMP` can provide the output directory instead.
- `cargo xtask release-windows SOURCE ARTIFACTS --host HOST`: run the Windows
  SSH checks. `TERMINATOR_WINDOWS_HOST` can provide the host instead.
- `cargo xtask bump-version`: bump the workspace minor version, local
  lockfile entries, and the iOS `MARKETING_VERSION` without resolving
  dependencies.

The matching shell scripts remain wrappers. Offline Rust regressions:
`cargo test -p xtask --locked release::`. They use disposable Git repositories
and local bare remotes; they do not publish releases.

Validation exports the source into `<temp>/terminator-release-source-<hash>`
and keeps a marker beside it. A retry of the same index tree and version reuses
that export, so Cargo keeps its compiler artifacts and a retry does not rebuild
every crate; a different tree, a missing export, or an edited export re-exports
from scratch.

## Quality checks

Run `sh scripts/check.sh` for the async-boundary check, formatting, Clippy
with warnings denied, `cargo audit`, and `cargo deny` (bans, licenses,
sources). Clippy type-checks every target, so the full sequence skips the
separate `lint` and `build` passes. Run `sh scripts/check.sh test` for workspace tests. Individual checks
accept `fmt`, `lint`, `build`, `clippy`, `sarah`, `audit`, or `deny`. `sarah`
enforces the file, function and folder limits in `sarah.toml` (install with
`cargo install --git https://github.com/aiman2039/sarah --locked`); CI runs it on Linux. `windows-check`
and `windows-clippy` cross-check `x86_64-pc-windows-msvc` from macOS/Linux via
zig 0.14.x (`TERMINATOR_ZIG` when not on PATH; check-only, linking stays on
windows-2025 CI). `windows-check` includes `--all-targets`, so an ungated
Unix-only test helper fails before it reaches Windows CI. Checks use the
lockfile and do not rewrite files. Pre-commit uses the same `all` path; install
`cargo-audit` and `cargo-deny` (`cargo install cargo-audit cargo-deny --locked`).
`cargo deny check advisories` is CI-only (same RustSec DB as `cargo audit`).

[cargo-husky](https://github.com/rhysd/cargo-husky) installs the tracked
`.cargo-husky/hooks/pre-commit` and `.cargo-husky/hooks/pre-push` when its
development dependency is first built (for example,
`cargo test -p terminator --no-run --locked`). The pre-commit hook runs
`sh scripts/check.sh quick` (async-boundary, fmt, one clippy pass; no network)
against the working tree; stage any fixes before committing. The pre-push hook
runs the full `sh scripts/check.sh` (both clippy passes, audit, deny).
Existing non-cargo-husky hooks are preserved. CI skips hook installation and runs
all checks plus tests on native macOS, Linux, and Windows through the reusable
CI workflow called by Release. Native `focus-editor-close` and `file-close`
fixtures must pass on macOS and Linux before release assets are uploaded.
The CI wrapper
(`bash scripts/native-gui-ci.sh CASE`) keeps logs and screenshots under
`$RUNNER_TEMP/terminator-native-gui`; CI uploads them even on failure. Linux uses
Xvfb and Openbox, and both runners explicitly select Glow. Local checks, CI, and releases use Rust 1.101.0, pinned locally by
`rust-toolchain.toml` with rustfmt and Clippy.

`sh scripts/test.sh` runs workspace tests, builds all fixture binaries and
examples together with all features, then runs the built `xtask` for integration,
idle-close, and native GUI fixtures. CI also builds each fixture group together.
`sh scripts/run-built-xtask.sh TASK` runs the existing debug executable without
another Cargo build; it honors `CARGO_TARGET_DIR` and fails if the executable is
missing. The native CI wrapper uses this runner after its test-support build.
`cargo xtask TASK` remains available for manual use and builds xtask as needed.

## Renderer comparison

Wgpu is the default renderer on macOS, Linux and Windows. Glow stays available
in Wgpu builds. `cargo build -p terminator --no-default-features` builds a GUI
that uses Glow without Wgpu.
`TERMINATOR_RENDERER=glow` selects the recovery renderer; `wgpu` selects Wgpu
when compiled. An invalid or unavailable override fails before starting the
daemon. There is no automatic renderer retry.

Compare both renderers with the same release executable:

```sh
cargo build --release --workspace --bins --examples --features terminator/test-support --locked
TERMINATOR_FIXTURE_VISIBLE=1 TERMINATOR_FIXTURE_RENDERER=glow TERMINATOR_TEST_BIN_DIR="$PWD/target/release" target/release/xtask gui renderer-perf --seconds 15 --output target/validation/renderer-glow
TERMINATOR_FIXTURE_VISIBLE=1 TERMINATOR_FIXTURE_RENDERER=wgpu TERMINATOR_TEST_BIN_DIR="$PWD/target/release" target/release/xtask gui renderer-perf --seconds 15 --output target/validation/renderer-wgpu
```

Run measurements serially after builds finish. Each command uses disposable
state and six visible shells, with three idle trials and three output trials.
Output is one line per shell approximately every 33 ms. Each trial warms up for
five seconds, then samples GUI cumulative CPU time and RSS every 500 ms. CPU
percentage uses one core as 100%. Screenshot polling stops after three seconds;
the final capture occurs after measurement. Captures and renderer logs verify
that the native GUI ran. `OUTPUT/renderer-perf/renderer-perf.json` contains raw trial results. Compare
medians and repeat in reverse order to check order effects.

These results do not measure GPU time, power use, startup, or input delay. The
fixture uses an explicitly visible desktop and a fixed scale.
Keep the screen unlocked during the test. Wgpu captures can time out behind
another window on macOS. This is not a measurement of the installed application.

## Workspace tests

`sh scripts/check.sh test` runs unit and integration test binaries through
nextest. The workspace has no doc examples, so the step no longer compiles and
runs rustdoc test harnesses for an empty run; `cargo test --doc` covers doc
examples on demand, and `sh scripts/test.sh` runs plain `cargo test`, which
includes doctests. CI and Docker install prebuilt nextest
0.9.140. Install the same version locally with
`cargo install cargo-nextest --version 0.9.140 --locked`, or use the official
prebuilt binaries. Nextest runs tests across crates in parallel; it does not
reduce compile time. The CI profile disables retries, collects all failures,
and writes `target/nextest/ci/junit.xml`. Real-PTY and GUI xtasks remain separate.
On Linux, CI runs the tests once under cargo-llvm-cov (`sh scripts/check.sh
coverage`: nextest CI profile, 50 percent line minimum), so one build gives
both the test results and the coverage.

## Dependency security

`.github/workflows/security.yaml` runs on master pushes, pull requests, Monday
07:17 UTC, and manual dispatch. It fails the job on known lockfile
vulnerabilities (`cargo audit`, `cargo deny`, OSV-Scanner, GitHub dependency
review). Snyk, Socket, and OWASP Dependency-Check skip unless their secrets
are set. OWASP 13 needs `NVD_API_KEY`; an empty key aborts the NVD update.

Local equivalents:

```sh
cargo audit
cargo deny check --all-features
osv-scanner --config osv-scanner.toml -r .
```

Keep `.cargo/audit.toml`, `deny.toml`, and `osv-scanner.toml` advisory ignores
in sync.

Dependabot owns Cargo version PRs (`.github/dependabot.yml`). Enable Dependabot
alerts and security updates in the repository Code security settings.

Optional secrets: `SNYK_TOKEN`, `SOCKET_SECURITY_API_KEY`, `NVD_API_KEY`.
OpenSSF Scorecard is `.github/workflows/scorecard.yaml` (master + weekly).


Project-owned Python automation has moved to `crates/xtask`. Run commands from
`terminator/`. `scripts/package-manifests.py` is the release-job helper that fills
the same package-manager templates without building Rust.

| Former script | Rust command |
| --- | --- |
| `package.py` | `cargo xtask package [--debug] [--timings]` |
| Styled macOS disk image | `cargo xtask dmg --app PATH/Terminator.app --output PATH/Terminator.dmg` |
| `integration.py` | `cargo xtask integration` |
| `gui_smoke.py` | `cargo xtask gui smoke --sessions 50 --seconds 5` |
| `workspace_tabs_smoke.py` | `cargo xtask gui workspace-tabs` |
| `editor_lifecycle_smoke.py` | `cargo xtask gui editor-lifecycle` |
| `file_close_smoke.py` | `cargo xtask gui file-close` |
| `inline_rename_smoke.py` | `cargo xtask gui inline-rename` |
| `focus_editor_close_smoke.py` | `cargo xtask gui focus-editor-close` |
| `ui_cleanup_smoke.py` | `cargo xtask gui ui-cleanup` |
| `external_editor_smoke.py` | `cargo xtask gui external-editor` |
| `review_smoke.py --gui` | `cargo xtask gui reviews` |
| Native hunk navigation, stage, discard and undo | `cargo xtask gui diff-hunks` |
| Reopen Explorer/Git files without duplicate views | `cargo xtask gui file-reuse` |
| `legacy_diff_smoke.py` | `cargo xtask gui legacy-diff` |
| `ui_flat_smoke.py`, `ui_plan3_smoke.py` | `cargo xtask gui terminal-actions` and `cargo xtask gui ui-cleanup` |
| `integration.py --load-seconds N` | `cargo xtask load --seconds N --output report.json` |
| `compare_load.py --conditional` | `cargo xtask load --conditional --seconds 30 --output report.json` |
| before/after load reports | `cargo xtask compare-load before.json after.json` |
| `command_counts.py` | `cargo xtask command-counts --seconds 6 --output counts.json` |
| `muse_echo.py --muse PATH` | `cargo xtask muse-echo --muse PATH` |

New cases: `cargo xtask gui images`, `cargo xtask gui browser`, `cargo xtask gui control`,
`cargo xtask gui window-controls`, `cargo xtask gui split-file-opening`,
`cargo xtask gui markdown`, `cargo xtask gui markdown-busy`, and `cargo xtask browser-check`.
`cargo xtask gui native-rename` opens an isolated native editor, previews a
real rust-analyzer rename without writing, then applies it across two files.
`cargo xtask gui project-sidebar` covers project sort, removal and restoration.
`cargo xtask gui ui-review` captures the reviewed screens (add `--narrow` for the narrow Settings section menu); it checks nothing.
`cargo xtask gui feature-review` captures Settings → iPhone app (a fixture paired iPhone, relay off), Phone page, Plugins and Dictation, a PDF, Browser Pick element, Transcript, New task with an SSH host and the Devices tool window; it checks only that each step was reached.
`cargo xtask gui swarm` runs a real swarm runner with the PATH of a desktop app and a fake `claude` in `~/.local/bin` of a fixture home, checks that the workers find it, and captures the New swarm form, the board, a task thread and the sidebar rows in the normal and the narrow window. No agent or network is used.
`cargo xtask gui agent-sidebar` covers the bell, waiting/unread counts, left Agents navigation, restart persistence, and live status updates.
`cargo xtask gui all` runs the ordinary native fixture suite. All GUI cases accept
`--scale 1|2`, `--narrow`, and `--output PATH`. Captures default to the Cargo target
validation directory; earlier committed screenshots are not overwritten.

GUI fixtures default to Glow and quiet background windows. Run
`cargo xtask gui smoke --sessions 6 --seconds 3` or `cargo xtask gui all` without
extra renderer flags. `gui all` runs five cases in parallel by default;
`--jobs N` selects 1–16 workers, and `--jobs 1` runs serially. Each case owns
its daemon, temporary state, and capture directory. All case failures are
collected before the command fails. The launcher keeps scripted capture windows inactive,
below ordinary windows, and mouse-transparent. The regular application's
renderer selection is independent of these fixture defaults.
On macOS, quiet fixtures use accessory-app activation, disable activation on
launch, and ignore later focus/attention requests so they do not switch Spaces.

macOS `window-controls` and `float-window` require
`TERMINATOR_FIXTURE_VISIBLE=1` on a VM or dedicated desktop. Explicit Metal
checks also require visible mode:
`TERMINATOR_FIXTURE_VISIBLE=1 TERMINATOR_FIXTURE_RENDERER=wgpu cargo xtask gui smoke`.
Visible multi-case suites require `--jobs 1`; native-input cases run alone.
Quiet Metal fails before opening a fixture because occluded Metal surfaces do
not deliver screenshots. Real-input Linux tests require an isolated
Xvfb/Openbox display, Docker `--init`, and `TERMINATOR_X11_TEST=1`.

`cargo xtask gui hover-menu` checks that adjacent terminal file paths cannot
replace an open menu. It checks Escape, X, outside-click dismissal and opening
the original file while preserving the shell PID. Fixture actions accept
`hover_offset: [x, y]` for pointer coordinates relative to the target rectangle.

`split-file-opening` reproduces unavailable working directories after a project
move, checks the error and unchanged session inventory, then restores a path
alias. Real native menu clicks verify all four split directions, editor tab
placement, double-click deduplication, and normal/split file-menu actions while
preserving the original shell PID. It runs as part of `gui all`.

`markdown` opens a real Neovim file and exercises Edit/Preview/Split, unsaved
typing, preview focus, per-file buffer identity, GUI restart, and dirty-file
cancel/save-close behavior. It checks editor/shell PIDs and disk bytes, and runs
as part of `gui all`. Use `--scale 2 --narrow` for the compact Retina layout.
`markdown-busy` opens Neovim at a real pager prompt, verifies that Preview still
renders the saved file, then checks that live rendering resumes on the same PID.
The regular Markdown fixture also tests unsaved text through a prompt and Refresh,
Preview on the initial file click, and persistence of an explicit Edit choice.
It checks that filename, view tabs and refresh icon share one row without overlap.
`project-sidebar` sorts visible projects by name and latest activity (clicking a
visible project does not reorder it), then
removes/restores active projects and tests an empty sidebar
across GUI restarts while retaining the same shell/editor PIDs, unsaved buffers,
file bytes and project layouts. Both cases run as part of `gui all`.

Build first with Rust 1.101.0+ and a C compiler. Editor/review fixtures require
Neovim 0.10+ on PATH, Git, and a native desktop. Run GUI cases serially:

`cargo xtask integration` also covers worktree use across projects and descendant
processes, large notification snapshots and restart recovery, stalled attachment
cleanup with original-PID reconnect, and terminal-editor argument fixtures.


```sh
cargo build --workspace --bins --examples --features terminator/test-support --locked
cargo xtask gui all
cargo xtask gui ui-cleanup --scale 2
```

The native window/picker test checks macOS event-posting permission before doing
anything, or requires `TERMINATOR_X11_TEST=1` in an isolated Xvfb/Openbox display.
It targets the fixture GUI; macOS native mouse gestures are bounded to its verified
foreground window and use a non-executing, non-echoing PTY. In ordinary
macOS fixtures, the GUI starts inactive and desktop input is filtered out.

`cargo xtask linux-check --browser --wayland` is restricted to a disposable Linux
container. It installs test dependencies, including an external test browser,
and uses Xvfb/Openbox and headless Weston. The application package does not bundle
that browser. The container source can be mounted read-only; use `CARGO_TARGET_DIR`
and `CARGO_HOME` for writable caches, and Docker `--init` for correct child signals.

`TERMINATOR_TEST_BIN_DIR` optionally chooses a separate binary directory for
before/after measurements. Provider echo testing is opt-in and requires a supplied
Muse executable. Historical validation reports retain their original command names.

`cargo xtask gui updates` checks GUI executable replacement with multiple projects,
splits, hidden sessions, previews, an unsaved editor, continuous output/input, hooks
and unchanged daemon/session PIDs. On macOS it also exercises native Quit. Set
`TERMINATOR_TEST_SPARKLE_FRAMEWORK` to the pinned framework to verify native updater
loading in an isolated fixture bundle. See `docs/UPDATES.md` for signed rollout
checks; this local fixture is not a signed Sparkle installation.

`cargo xtask gui installation` checks the native installation recovery screen,
disabled repair with live sessions, successful repair after the last session
finishes, cancel of Restart session service, and confirm that stops an unsaved
editor and relaunches this installation. It uses only disposable data and executables. `cargo xtask integration`
also verifies that removing the original installation leaves the daemon's private
helper executable, original session identities and new terminal creation intact.

### Local launch preparation

- `cargo xtask local-dmg [--release] [--styled] [--output DIR] [--timings]`
  builds the current Mac architecture and creates a unique directory beneath the
  output root (default `target/local-dmg`). Debug is the default. Plain compressed
  DMGs use `hdiutil`; styled DMGs require `create-dmg` and a desktop. Both include
  the existing ad-hoc-signed app and Applications shortcut. Builds reuse Cargo's
  target directory and never install or restart the live daemon.
- `cargo xtask idle-close` exercises process-group idle close against isolated real shells.
- `cargo xtask gui scrolling` exercises unfocused hover scrolling with sample history.
- `cargo xtask gui scrolling-bounded` checks Muse-like primary-screen history
  before and after a tab switch, without a resize or producer redraw.
- `cargo xtask gui hover-menu` checks file-menu target retention, dismissal, and
  Ctrl+C/Cmd+C hover-path and selection copy. Its copy fixture captures clipboard commands
  without changing the system clipboard and checks that focused text fields
  retain copy ownership. It also checks that passive hover stays quiet and that
  a fresh Ctrl/Cmd press or a primary click opens file and URL action menus.
  Input fixtures support `wheel_unit` (`point`, `line`, `page`), `wheel_phase`
  (`start`, `move`, `end`, `cancel`), `scroll`, `scroll_x`, `shift`, and hover-only actions.
- `cargo xtask gui agent-wheel` checks wheel input reaches a full-screen SGR-mouse
  agent as mouse reports (covers the reattach snapshot path); `agent-wheel-legacy`
  covers legacy non-SGR reports and `agent-wheel-live` covers an agent that starts
  while the GUI is attached.
- After a test-support build, `cargo xtask gui launch` captures public sample scenes;
  `cargo xtask launch-assets` composes `launch/product-hunt/` images and checks copy
  lengths and dimensions. No provider is launched and nothing is posted.

`cargo xtask gui codex-live` is an explicit, account-backed live test: it starts new
Codex conversations containing public numbered lines. It is excluded from `gui all`
and must only be run with user authorization. `TERMINATOR_TEST_CODEX_FOCUS_ONLY=1`
limits it to focused/hovered navigation. Both normal and `--no-alt-screen` launches
are checked. The fixture does not resume stored account conversations or edit saved
Codex configuration. JSON evidence contains line numbers and terminal metadata.

`cargo xtask gui generations` validates initial idle migration and the native
multi-generation status, unsaved Markdown preview, GUI relaunch, all-owner restart
warning, cancellation and confirmed cleanup. The real PTY upgrade fixture is
`cargo test -p terminator --all-features three_generations_preserve --locked -- --ignored --nocapture`
after building the workspace binaries; it requires Neovim.

## Responsive services validation

```sh
sh scripts/async-boundary.sh
cargo test -p terminator-core --features async-client --locked async_ -- --test-threads=1
cargo test -p terminator --all-features --locked stalled_radio_git_and_neovim -- --test-threads=1
cargo xtask gui responsiveness --seconds 15
```

The native responsiveness fixture uses isolated daemons/state, loopback radio and
Neovim servers that withhold responses, and a stalled mock Git child. It checks
100 rapid switches, unrelated focus acknowledgments, operation/pipeline limits,
Stop cleanup, and a 100 ms acknowledgment p95 / 250 ms result-processing maximum.
It records CPU, RSS, threads, descriptors and queue/worker counts in
`responsiveness.json`; CPU percentages are observations, not portable assertions.
`--seconds 1800` continues switching during a 30-minute resource soak.

For release acceptance, build all sibling binaries and run the matching driver:

```sh
CARGO_HUSKY_DONT_INSTALL_HOOKS=1 cargo build --release --workspace --bins --examples --features terminator/test-support --locked
TERMINATOR_TEST_BIN_DIR="$PWD/target/release" target/release/xtask gui responsiveness --seconds 1800 --output target/validation/async-services-release
```

The separately ignored live check opens the real default audio device muted,
requires PCM from 103FM within 20 seconds, then checks Stop cleanup:

```sh
cargo test -p terminator --all-features --locked live_103fm -- --ignored --nocapture --test-threads=1
```

All harness launches strip inherited `TERMINATOR_*` variables before applying
fixture-owned data/runtime/config and test settings. This includes catalog and
generation routing; setting only a temporary data directory is insufficient.
See `docs/VALIDATION.md` for measured results and remaining validation boundaries.


## Perforce integration check

Install `p4` and `p4d`, then run `bash scripts/test-perforce.sh` from the repository
root. You can supply absolute binary paths with `P4_BIN` and `P4D_BIN`.
The script creates and removes its own workspace, server, account, tickets,
and configuration. It uses a local stdin/stdout connection, clears inherited
Perforce routing, and runs the ignored `perforce::tests::isolated_server` test.
It does not use your configured server or workspace.

## SSH fixture checks

For remote agents on macOS or Linux, build the daemon and hook first.
Run `cargo test -p xtask loopback_remote_agents -- --ignored --nocapture`
with Git, Python 3, `mosh-client` and `mosh-server` on PATH.
The test uses two real Mosh terminals on loopback with SSH and agent
stubs. It checks worktree isolation, a wrong reply code, lost replies,
the 4,096-character handoff, paste, output limits, cancellation during
startup and session exit. It also checks refusal messages, a second task
after a commit and Mosh checks while Git is busy. It needs no credentials.

Run `cargo test -p xtask openssh_remote_agents_behind_proxies -- --ignored --nocapture`
for agents over real OpenSSH in the Docker fixture, with agent stubs and a
temporary SSH config (not `~/.ssh`). It checks `ProxyJump`, `ProxyCommand`,
proxy errors, a changed host key, no shared master, dropped connections, lost
replies and Stop. It also runs a swarm with two agents on one host through a
dropped terminal, a stop and a resume, and checks that each task arrives once.
It does not test Teleport.

| Task | Command |
| --- | --- |
| Start/stop/remove the Docker SSH fixture | `bash scripts/ssh-project-fixture.sh start\|status\|stop\|down` |
| Rotate a fixture host key (`ChangedHostKey`) | `bash scripts/ssh-project-fixture.sh rekey [ssh-project\|ssh-project-pw]` |
| Live SSH checks: host keys, master reuse, forwards, 50 MiB transfers, password sign-in in the app | `cargo xtask ssh` (`--require` fails instead of skipping without Docker) |
| Host-key trust dialog capture | `cargo xtask gui ssh-hostkey` (after the test-support build) |
| VNC against TigerVNC in Docker: frame and cursor, Detached, reattach, disconnect | `cargo xtask gui vnc` (after the test-support build; skips without Docker) |

Both xtask targets start an isolated fixture copy on free ports and remove its
containers, volumes, masters and temporary keys afterwards. They skip with a
message when Docker is unavailable. See `docs/REMOTE_PROJECTS.md`.
