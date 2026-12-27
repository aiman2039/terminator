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

## iPhone app (beta)

The companion iPhone app (iOS 17+) is in beta on TestFlight. It pairs with Terminator over the end-to-end encrypted phone relay: see working agents and notices, peek at a terminal, reply, answer permission prompts with Face ID, browse projects, and review changes.

<table align="center">
<tr>
<td><img src="docs/screenshots/iphone/now.png" width="200" alt="Now tab with working, waiting and completed agents on iPhone"></td>
<td><img src="docs/screenshots/iphone/terminal.png" width="200" alt="Live terminal with key bar and keyboard on iPhone"></td>
<td><img src="docs/screenshots/iphone/projects.png" width="200" alt="Project sessions on iPhone"></td>
<td><img src="docs/screenshots/iphone/chat.png" width="200" alt="Agent chat and composer on iPhone"></td>
</tr>
<tr>
<td><img src="docs/screenshots/iphone/permission.png" width="200" alt="Permission prompt with Allow once and Deny on iPhone"></td>
<td><img src="docs/screenshots/iphone/swarm.png" width="200" alt="Swarm board on iPhone"></td>
<td><img src="docs/screenshots/iphone/pair.png" width="200" alt="Pair this iPhone by QR code"></td>
<td><img src="docs/screenshots/iphone/settings.png" width="200" alt="Settings for a paired computer on iPhone"></td>
</tr>
</table>

**TestFlight beta:** request an invite by [opening a GitHub issue](https://github.com/aiman2039/terminator/issues/new?title=TestFlight%20invite%20request) titled “TestFlight invite request”. We will send you a TestFlight invitation for the iPhone app.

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

| Channel | Command |
| --- | --- |
| macOS (Apple Silicon), Homebrew cask | `brew install --cask aiman2039/tap/terminator-workspace` |
| macOS (Apple Silicon), DMG | Download the DMG from [Releases](https://github.com/aiman2039/terminator/releases/latest) |
| Windows x86-64, Setup | Run `terminator-vVERSION-x86_64-pc-windows-msvc-setup.exe` from [Releases](https://github.com/aiman2039/terminator/releases/latest) |
| Windows x86-64, WinGet | `winget install --id aiman2039.Terminator -e` |
| Windows x86-64, Scoop | `scoop bucket add terminator https://github.com/aiman2039/scoop-bucket` then `scoop install terminator/terminator-workspace` |
| Windows x86-64, Chocolatey | `choco install terminator-workspace` |
| Ubuntu 24.04+, Debian 13+, APT | Add the [APT repository](https://aiman2039.github.io/terminator/apt/terminator-workspace.list), then `sudo apt update && sudo apt install terminator-workspace` |
| Ubuntu 22.04, Debian 12, portable APT | Use the [portable APT list](https://aiman2039.github.io/terminator/apt/terminator-workspace-portable.list) instead |
| Fedora 40+, RHEL 9+, DNF | Add the [DNF repository](https://aiman2039.github.io/terminator/rpm/terminator-workspace.repo), then `sudo dnf install terminator-workspace` |
| CentOS Stream 9/10, portable DNF | Use the [portable DNF repository](https://aiman2039.github.io/terminator/rpm/terminator-workspace-portable.repo) instead |
| Arch Linux, Omarchy, AUR | `yay -S terminator-workspace-bin` (or `paru -S terminator-workspace-bin`) |
| Linux, AppImage | Download and run `terminator-vVERSION-x86_64-unknown-linux-gnu.AppImage` from [Releases](https://github.com/aiman2039/terminator/releases/latest) |
| Linux, Snap | `sudo snap install --classic terminator-workspace` |
| Linux, Nix | `nix profile install github:aiman2039/terminator` |
| Linux, Homebrew | `brew install aiman2039/tap/terminator-workspace-linux` |
| Any Linux, release archive | `tar xzf terminator-vVERSION-x86_64-unknown-linux-gnu.tar.gz && ./terminator/terminator` |
| From source | the [build guide](docs/REFERENCE.md#build-and-run) |
| iPhone app (iOS 17+, beta) | Request a [TestFlight invite](https://github.com/aiman2039/terminator/issues/new?title=TestFlight%20invite%20request) |

The APT and DNF repositories are GPG-signed. Install the keyring and source files with `curl`, then install the package:

```sh
# Ubuntu / Debian: install the keyring, choose ONE list, then install.
sudo curl -fsSL https://aiman2039.github.io/terminator/apt/terminator-archive-keyring.gpg \
  -o /usr/share/keyrings/terminator-archive-keyring.gpg
sudo curl -fsSL https://aiman2039.github.io/terminator/apt/terminator-workspace.list \
  -o /etc/apt/sources.list.d/terminator-workspace.list
# On Ubuntu 22.04 or Debian 12, use terminator-workspace-portable.list instead.
sudo apt update && sudo apt install terminator-workspace

# Fedora / RHEL / CentOS Stream: choose ONE repo, then install.
sudo curl -fsSL https://aiman2039.github.io/terminator/rpm/terminator-workspace.repo \
  -o /etc/yum.repos.d/terminator-workspace.repo
# On CentOS Stream 9/10, use terminator-workspace-portable.repo instead.
sudo dnf install terminator-workspace
```

Updates: use the channel that installed it. macOS Sparkle, Windows Setup/WinSparkle, and the Linux release archive update themselves (Settings → Updates). Plain `.deb` and `.rpm` files install newer versions with `sudo apt install ./NEW.deb` or `sudo dnf install ./NEW.rpm`. APT, DNF, AUR, Snap, Nix, the Linux Homebrew formula and AppImage installs update through their own tool (`apt upgrade`, `dnf upgrade`, `yay -Syu`, `snap refresh`, `nix profile upgrade`, `brew upgrade terminator-workspace-linux`, AppImageUpdate with the embedded zsync feed). The macOS Homebrew cask updates through Sparkle, not `brew upgrade`, because the cask sets `auto_updates true`.

The release also provides direct `.deb` and `.rpm` files (normal and portable) and `-portable.tar.gz` archives. Normal Linux packages need Ubuntu 24.04+/Debian 13+/Fedora 40+ and WebKitGTK 4.1. Portable packages use glibc 2.17 and have no in-app Browser tabs or dictation.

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
