<p align="center">
  <img src="crates/app/assets/branding/terminator-512.png" alt="Terminator app icon" width="128" height="128">
</p>

<h1 align="center">Terminator</h1>

<p align="center">Your terminals, AI agents, and project files in one place.<br>For macOS and Linux.</p>

<p align="center">
  <a href="https://github.com/aiman2039/terminator/actions/workflows/ci.yaml"><img src="https://github.com/aiman2039/terminator/actions/workflows/ci.yaml/badge.svg" alt="CI"></a>
  <a href="https://github.com/aiman2039/terminator/actions/workflows/security.yaml"><img src="https://github.com/aiman2039/terminator/actions/workflows/security.yaml/badge.svg" alt="Security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT"></a>
  <a href="https://scorecard.dev/viewer/?uri=github.com/aiman2039/terminator"><img src="https://api.scorecard.dev/projects/github.com/aiman2039/terminator/badge" alt="OpenSSF Scorecard"></a>
</p>

## Features

- **Projects, tabs, and splits** — organize each project into its own workspace with tabs and side-by-side panes.
- **Persistent sessions** — close the app and return to your running terminals when you reopen it.
- **AI agent alerts** — see when an agent is waiting for you or has finished, with Claude Code, Codex, OpenCode, and more.
- **Files and editing** — browse project files and edit them in Neovim or your preferred editor, with a native editor fallback.
- **Git built in** — review changed files, compare diffs side by side, stage or discard hunks, and commit without leaving the app.
- **Local History** — automatic file snapshots with a timeline and revert, a safety net while agents edit.
- **Previews** — Markdown with live Edit/Preview/Split, images, HTML, audio, and CSV/PDF files open right in the workspace.
- **Remote work** — connect to hosts over SSH, run with Mosh, and open VNC sessions from the same window.
- **Make it yours** — themes, fonts, keybindings, and a command palette for everything.

## Install

**macOS (Apple Silicon), Homebrew:**

```sh
brew install --cask aiman2039/tap/terminator-workspace
```

**Linux:** download the latest release archive for `x86_64` from [GitHub Releases](https://github.com/aiman2039/terminator/releases/latest), then run:

```sh
tar xzf terminator-vVERSION-x86_64-unknown-linux-gnu.tar.gz
./terminator/terminator
```

`.deb`, `.rpm`, and AUR packages are available in `packaging/` and built with `cargo xtask package`.

**From source:** see the [build guide](docs/REFERENCE.md#build-and-run).

> On Linux, packages and launchers use the name `terminator-workspace` to avoid a conflict with the unrelated `terminator` terminal emulator.

## Get started

1. Add a project folder with **+** beside **Projects**.
2. Open a terminal tab. Right-click a terminal to split your workspace.
3. Click a file to open it, or launch your usual tools in the terminal.

For AI agent alerts, open **Settings → Agent hooks**, enable your agent, then start a fresh agent session in Terminator.

## Links

[Setup and reference](docs/REFERENCE.md) · [Agent setup](docs/INTEGRATIONS.md) · [Enterprise deployment](docs/ENTERPRISE_DEPLOYMENT.md) · [Security](SECURITY.md) · [What's new](CHANGELOG.md) · [Development and testing](scripts/README.md)
