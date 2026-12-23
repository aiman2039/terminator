import { useEffect, useState } from "react";

const REPO = "https://github.com/aiman2039/terminator";
const DOWNLOAD = `${REPO}/releases/latest`;
const BREW = "brew install --cask aiman2039/tap/terminator-workspace";

type Feature = { title: string; text: string; icon: string };

const FEATURES: Feature[] = [
  {
    icon: "M3 4h7v7H3zM14 4h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z",
    title: "Projects, tabs, and splits",
    text: "Give each project its own workspace. Arrange terminals and editors side by side, with per-tab layouts.",
  },
  {
    icon: "M12 3v18M5 8l-4 4 4 4M19 8l4 4-4 4",
    title: "Sessions that survive",
    text: "Close the app and reconnect to your running terminals when you reopen it. Nothing stops in the background.",
  },
  {
    icon: "M18 8a6 6 0 0 0-12 0c0 7-3 7-3 9h18c0-2-3-2-3-9M10 21h4",
    title: "AI agent alerts",
    text: "See when Claude Code, Codex, OpenCode, or another agent needs attention or finishes work. Jump straight to it.",
  },
  {
    icon: "M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8zM14 2v6h6M8 13h8M8 17h5",
    title: "Files and editing",
    text: "Browse project files and edit in Neovim or your preferred editor. Markdown, images, HTML, audio, and more open in place.",
  },
  {
    icon: "M6 3v12a3 3 0 1 0 3 3M6 9h9a3 3 0 0 0 3-3V3M18 9v12",
    title: "Git built in",
    text: "Review changed files, compare diffs side by side, stage or discard hunks, and commit without leaving the app.",
  },
  {
    icon: "M3 12a9 9 0 1 0 3-6.7L3 8M3 3v5h5M12 7v5l3 2",
    title: "Local History",
    text: "Automatic snapshots of every file change, with a timeline, diff, and revert. A safety net while agents edit.",
  },
  {
    icon: "M2 12h20M12 2a15 15 0 0 1 0 20 15 15 0 0 1 0-20M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20",
    title: "Remote ready",
    text: "Connect to hosts over SSH, run terminals with Mosh, and open VNC sessions from the same window.",
  },
  {
    icon: "M4 6h16M4 12h16M4 18h10",
    title: "Search everything",
    text: "Search terminal scrollback and past sessions. Jump to files, tools, and actions with the command palette.",
  },
  {
    icon: "M12 2l2.4 7.6L22 12l-7.6 2.4L12 22l-2.4-7.6L2 12l7.6-2.4z",
    title: "Make it yours",
    text: "Themes, fonts, keybindings, and shell settings. New installs start with the Carbon theme.",
  },
];

const SHOTS = [
  {
    src: "/assets/agents.png",
    alt: "Terminator Agents sidebar showing a terminal waiting for input",
    title: "Know when an agent needs you",
    text: "Supported agent hooks report when an agent is running, waiting, or done. The Agents inbox and OS notifications bring you back at the right moment.",
  },
  {
    src: "/assets/git-diff.png",
    alt: "Side-by-side Git diff with hunk actions and commit panel",
    title: "Review and commit Git changes",
    text: "See uncommitted changes at a glance, compare staged and working diffs side by side, and stage, discard, or commit selected hunks.",
  },
  {
    src: "/assets/markdown.png",
    alt: "Markdown editor with live preview split beside source",
    title: "Edit and preview in one workspace",
    text: "Write Markdown with a live side-by-side preview, or open images, HTML, audio, CSV, and PDF files without switching apps.",
  },
];

function Icon({ d }: { d: string }) {
  return (
    <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={d} />
    </svg>
  );
}

function CopyButton({ value, label }: { value: string; label: string }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const t = setTimeout(() => setCopied(false), 1600);
    return () => clearTimeout(t);
  }, [copied]);
  return (
    <button
      className="copy"
      onClick={() => {
        navigator.clipboard?.writeText(value).then(
          () => setCopied(true),
          () => setCopied(false),
        );
      }}
    >
      {copied ? "Copied" : label}
    </button>
  );
}

export default function App() {
  return (
    <div className="page">
      <header className="nav">
        <a className="brand" href="#top">
          <img src="/assets/icon.png" alt="" width={28} height={28} />
          <span>Terminator</span>
        </a>
        <nav className="nav-links">
          <a href="#features">Features</a>
          <a href="#screenshots">Screenshots</a>
          <a href="#install">Install</a>
          <a href={REPO} target="_blank" rel="noreferrer">GitHub</a>
          <a className="btn small" href={DOWNLOAD} target="_blank" rel="noreferrer">Download</a>
        </nav>
      </header>

      <main id="top">
        <section className="hero">
          <a className="eyebrow" href={`${REPO}/releases`}>What’s new in Terminator →</a>
          <h1>One terminal for all your agents</h1>
          <p className="lede">
            Run Claude Code and Codex side by side. Get an alert when an agent needs you, review its changes, and commit from the same window.
          </p>
          <div className="actions">
            <a className="btn" href={DOWNLOAD} target="_blank" rel="noreferrer">Download for macOS and Linux</a>
            <a className="btn ghost" href={REPO} target="_blank" rel="noreferrer">View on GitHub</a>
          </div>
          <div className="hero-shot">
            <img src="/assets/workspace.png" alt="Terminator workspace with projects, split terminals, and the file explorer" width={2000} height={1250} />
          </div>
        </section>

        <section id="features" className="section">
          <div className="section-head">
            <h2>Everything in one window</h2>
            <p>Close Terminator and reopen it later. Your sessions keep running.</p>
          </div>
          <div className="feature-grid">
            {FEATURES.map((f) => (
              <article className="feature" key={f.title}>
                <span className="feature-icon"><Icon d={f.icon} /></span>
                <h3>{f.title}</h3>
                <p>{f.text}</p>
              </article>
            ))}
          </div>
        </section>

        <section id="screenshots" className="section shots">
          <div className="section-head">
            <h2>A closer look</h2>
            <p>Native screenshots from sample projects.</p>
          </div>
          {SHOTS.map((s, i) => (
            <div className={`shot-row${i % 2 ? " reverse" : ""}`} key={s.title}>
              <div className="shot-copy">
                <h3>{s.title}</h3>
                <p>{s.text}</p>
              </div>
              <div className="shot-image">
                <img src={s.src} alt={s.alt} loading="lazy" width={2000} height={1250} />
              </div>
            </div>
          ))}
        </section>

        <section id="install" className="section install">
          <div className="section-head">
            <h2>Install</h2>
            <p>Available for macOS and Linux. Linux packages use the name <code>terminator-workspace</code> to avoid a conflict with an unrelated terminal emulator.</p>
          </div>
          <div className="install-grid">
            <article className="panel">
              <h3>macOS (Apple Silicon)</h3>
              <p>Install with Homebrew:</p>
              <div className="command">
                <code>{BREW}</code>
                <CopyButton value={BREW} label="Copy" />
              </div>
            </article>
            <article className="panel">
              <h3>Linux</h3>
              <p>Download the latest release archive, extract it, and run the binary:</p>
              <div className="command">
                <code>tar xzf terminator-vVERSION-x86_64-unknown-linux-gnu.tar.gz</code>
                <CopyButton value="tar xzf terminator-vVERSION-x86_64-unknown-linux-gnu.tar.gz" label="Copy" />
              </div>
              <p className="fine">
                <code>.deb</code>, <code>.rpm</code>, and AUR packaging templates live in <code>packaging/</code>.
              </p>
            </article>
            <article className="panel">
              <h3>From source</h3>
              <p>Build the workspace with Rust and Cargo by following the build guide in the repository.</p>
              <a className="btn ghost small" href={`${REPO}/blob/main/docs/REFERENCE.md#build-and-run`} target="_blank" rel="noreferrer">Build guide</a>
            </article>
          </div>
        </section>
      </main>

      <footer className="footer">
        <div className="footer-brand">
          <img src="/assets/icon.png" alt="" width={24} height={24} />
          <span>Terminator</span>
        </div>
        <nav className="footer-links">
          <a href={REPO} target="_blank" rel="noreferrer">GitHub</a>
          <a href={DOWNLOAD} target="_blank" rel="noreferrer">Releases</a>
          <a href={`${REPO}/blob/main/docs/REFERENCE.md`} target="_blank" rel="noreferrer">Docs</a>
          <a href={`${REPO}/blob/main/SECURITY.md`} target="_blank" rel="noreferrer">Security</a>
          <a href={`${REPO}/blob/main/LICENSE`} target="_blank" rel="noreferrer">MIT License</a>
        </nav>
      </footer>
    </div>
  );
}
