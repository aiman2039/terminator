<h1 align="center">
  <img src="crates/app/assets/branding/terminator-512.png" alt="" width="64" valign="middle"> Terminator
</h1>

<p align="center">
  <a href="https://github.com/aiman2039/terminator/stargazers"><img src="https://img.shields.io/github/stars/aiman2039/terminator?label=★&amp;color=08C" alt="GitHub stars"></a>
  <a href="https://github.com/aiman2039/terminator/releases"><img src="https://img.shields.io/github/downloads/aiman2039/terminator/total?color=08C" alt="Downloads"></a>
  <a href="https://github.com/aiman2039/terminator/actions/workflows/ci.yaml"><img src="https://github.com/aiman2039/terminator/actions/workflows/ci.yaml/badge.svg" alt="CI"></a>
  <a href="https://github.com/aiman2039/terminator/actions/workflows/security.yaml"><img src="https://github.com/aiman2039/terminator/actions/workflows/security.yaml/badge.svg" alt="Security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT"></a>
  <a href="https://scorecard.dev/viewer/?uri=github.com/aiman2039/terminator"><img src="https://api.scorecard.dev/projects/github.com/aiman2039/terminator/badge" alt="OpenSSF Scorecard"></a>
</p>

<h2 align="center">One terminal for all your agents</h2>

<p align="center">Run Claude Code and Codex side by side on macOS and Linux.<br>Close Terminator and return to your running sessions later.</p>

<h3 align="center"><a href="https://github.com/aiman2039/terminator/releases/latest"><ins>Download Terminator</ins></a> &nbsp;·&nbsp; <a href="#install"><ins>Install →</ins></a></h3>

<p align="center">
  <img src="landing-page/public/assets/workspace.png" width="960" alt="Projects and split terminals in Terminator">
</p>

## Features

<p align="center">
  <img src="docs/demo.gif" width="960" alt="Terminator walkthrough: Persistent Agent Terminals, Agents Inbox, Visual Flows, Agent Swarm Board, and Git Diff with PR Quick Tasks">
</p>

<table>
<tr>
<td width="50%" valign="middle">

### Agent alerts

Get an alert when an agent needs input or finishes a task. Open its terminal from the Agents inbox.

</td>
<td width="50%"><img src="landing-page/public/assets/agents.png" alt="Agent alerts in Terminator"></td>
</tr>
<tr>
<td width="50%"><img src="landing-page/public/assets/git-diff.png" alt="Git and Local History in Terminator"></td>
<td width="50%" valign="middle">

### Git and Local History

Compare changes side by side. Stage or discard a hunk and commit. Use Local History to restore a previous file.

</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Files and previews

Edit Markdown beside its preview. Open images, HTML, audio, CSV and PDF files in the same workspace.

</td>
<td width="50%"><img src="landing-page/public/assets/markdown.png" alt="Files and previews in Terminator"></td>
</tr>
</table>

- **Projects, tabs, and splits** — organize each project into its own workspace with tabs and side-by-side panes.
- **Files and editing** — browse project files and edit them in Neovim or your preferred editor, with a native editor fallback.
- **Remote work** — connect to hosts over SSH, run with Mosh, and open VNC sessions from the same window.
- **Make it yours** — themes, fonts, keybindings, and a command palette for everything.

## How Terminator compares

| Capability | Terminator | Terminal multiplexers (`tmux` / `Zellij`) | AI IDEs (`Cursor` / `VS Code`) | Agent wrappers (`Conductor` / `Termic`) |
| --- | --- | --- | --- | --- |
| Native Rust GUI (no Electron) | Yes | TUI only | Electron | Varies (Electron / native) |
| Persistent daemon PTYs | Yes | Yes | No (tied to window) | Limited |
| Hook-based Agent Inbox & Alerts | Yes | No | IDE-only agents | Partial |
| Visual Flows + Objectives & Verification | Yes | No | No | No |
| Multi-Agent Swarm Board | Yes | No | No | No |
| Built-in SSH / Mosh / VNC | Yes | Manual CLI | Remote SSH extension | No |
| Native Git Diff & Local History | Yes | External tools | Yes | Diff only |
| iPhone E2E-encrypted Remote Relay | Yes | No | No | No |

## Install

**macOS (Apple Silicon), Homebrew:**

```sh
brew install --cask aiman2039/tap/terminator-workspace
```

| Channel | Command |
| --- | --- |
| macOS (Apple Silicon), Homebrew cask | `brew install --cask aiman2039/tap/terminator-workspace` |
| Windows x86-64 | Run `terminator-vVERSION-x86_64-pc-windows-msvc-setup.exe` from [Releases](https://github.com/aiman2039/terminator/releases/latest) |
| Debian 13+, Ubuntu 24.04+ `.deb` | `sudo apt install ./terminator-workspace_VERSION_amd64.deb` |
| Fedora 40+ `.rpm` | `sudo dnf install ./terminator-workspace-VERSION-1.x86_64.rpm` |
| Arch Linux, AUR (template) | `yay -S terminator-workspace-bin` |
| Any Linux, release archive | `tar xzf terminator-vVERSION-x86_64-unknown-linux-gnu.tar.gz && ./terminator/terminator` |
| From source | the [build guide](docs/REFERENCE.md#build-and-run) |

```sh
tar xzf terminator-vVERSION-x86_64-unknown-linux-gnu.tar.gz
./terminator/terminator
```

Get the `.deb` and `.rpm` files (x86-64 and ARM64) from [Releases](https://github.com/aiman2039/terminator/releases/latest). They are not signed. To update, install the newer file. On an older Linux, use the `-portable` archive. The AUR package is a template in `packaging/`. A release archive whose parent folder is writable can also update itself from **Settings → Updates → Install updates and relaunch automatically** (off by default).

**From source:** see the [build guide](docs/REFERENCE.md#build-and-run).

> On Linux, packages and launchers use the name `terminator-workspace` to avoid a conflict with the unrelated `terminator` terminal emulator.

Windows Setup checks PowerShell 7, Git with Git Bash, Neovim, and WebView2, then installs the
missing tools you select. It shows each step and lets you retry a failed step.
Windows updates use WinSparkle with signed installers. **Settings → Updates**
has **Check for Updates…** and optional automatic install and restart (off by
default). Running terminal sessions continue during app updates.

## Get started

1. Add a project folder with **+** beside **Projects**.
2. Open a terminal tab. Right-click a terminal to split your workspace.
3. Click a file to open it, or launch your usual tools in the terminal.

For AI agent alerts, open **Settings → Agent hooks**, enable your agent, then start a fresh agent session in Terminator.

## Links

[Setup and reference](docs/REFERENCE.md) · [Agent setup](docs/INTEGRATIONS.md) · [Enterprise deployment](docs/ENTERPRISE_DEPLOYMENT.md) · [Security](SECURITY.md) · [What's new](CHANGELOG.md) · [Development and testing](scripts/README.md)
