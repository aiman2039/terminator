"""Inline Mosh foreground process. No remote installation or TCP listener."""
import collections
import json
import os
import re
import shutil
import socket
import stat
import subprocess
import sys
import termios
import threading
import tty
import uuid

session = sys.argv[1]
directory = "/tmp/terminator-agent-" + session
folder = os.path.join(os.path.dirname(os.getcwd()), "terminator-" + session)
state = dict(session=session, provider=None, thread="", folder=folder, head="", current_head="",
             phase="Connected", challenge="", reply="", turn="", result="", error="")
condition = threading.Condition()
clients = threading.BoundedSemaphore(8)
probes = collections.deque(maxlen=32)
turns = collections.OrderedDict()
busy = ("SettingUp", "Verifying", "Running")
worktree = None
MAX_RECORD = 1024 * 1024


def require(ok, message):
    if not ok:
        raise ValueError(message)


def display(text):
    print("\n" + "".join(c for c in text if c.isprintable() or c == "\n"))
    print("› ", end="", flush=True)


def read_record(stream):
    data = stream.read(MAX_RECORD + 1)
    require(len(data) <= MAX_RECORD, "Command output over 1 MiB.")
    return data


def command(args, cwd=None):
    return capture(args, cwd, read_record, timeout=30)


def head(cwd):
    return command(["git", "rev-parse", "--verify", "HEAD"], cwd).decode().strip()


def identity(path):
    info = os.stat(path)
    return info.st_dev, info.st_ino


def inspect_worktree(repository):
    problem = "Worktree or branch changed. Start a new agent."
    require(stat.S_ISDIR(os.lstat(folder).st_mode) and os.path.realpath(folder) == folder, problem)
    root, admin, common, branch = os.fsdecode(command([
        "git", "rev-parse", "--show-toplevel", "--absolute-git-dir",
        "--git-common-dir", "--symbolic-full-name", "HEAD"], folder)).splitlines()
    require(root == folder and identity(os.path.join(folder, common)) == repository
            and identity(admin) != repository and branch == "refs/heads/terminator/" + session, problem)
    return identity(folder), identity(admin), repository


def check_worktree(expected, allow_commits=False):
    require(worktree and inspect_worktree(worktree[2]) == worktree,
            "Worktree replaced. Start a new agent.")
    current = head(folder)
    if current != expected:
        require(allow_commits, "Worktree HEAD changed outside this turn. Check the worktree.")
        try:
            command(["git", "merge-base", "--is-ancestor", expected, current], folder)
        except subprocess.CalledProcessError:
            raise ValueError("Worktree history changed. Check the worktree before starting a new agent.")
    return current


def setup(provider):
    global worktree
    require(shutil.which(provider), provider + " is missing from the SSH PATH.")
    try:
        if provider == "codex":
            command(["codex", "login", "status"])
        else:
            require(json.loads(command(["claude", "auth", "status", "--json"])).get("loggedIn"),
                    "Sign in to Claude Code on this host.")
    except subprocess.SubprocessError:
        raise ValueError("Sign in to " + provider + " on this host, then try Start again.")
    base = head(".")
    repository = identity(os.fsdecode(command(["git", "rev-parse", "--git-common-dir"])).rstrip("\n"))
    command(["git", "-c", "core.hooksPath=/dev/null", "worktree", "add", "--no-track",
             "-b", "terminator/" + session, folder, base])
    worktree = inspect_worktree(repository)
    require(head(folder) == base, "Unexpected worktree revision.")
    return dict(provider=provider, head=base, current_head=base, phase="Started")


def codex_result(stream):
    thread, text, complete = "", "", False
    while line := stream.readline(MAX_RECORD + 1):
        require(len(line) <= MAX_RECORD, "Codex event over 1 MiB.")
        event = json.loads(line)
        kind = event["type"]
        if kind == "thread.started":
            thread = event["thread_id"]
        if kind == "item.completed" and event["item"]["type"] == "agent_message":
            text = event["item"]["text"]
        if kind == "turn.completed":
            complete = True
        require(kind != "turn.failed", "Codex turn failed.")
    require(complete, "Codex did not finish the turn.")
    return thread, text


def claude_result(stream):
    answer = json.loads(read_record(stream))
    require(answer.get("is_error") is False, "Claude Code turn failed.")
    return answer["session_id"], answer["result"]


def write_prompt(pipe, prompt):
    # Drain stdout concurrently even if the provider writes before reading.
    try:
        with pipe:
            pipe.write(prompt.encode())
    except BrokenPipeError:
        pass


def capture(args, cwd, read, prompt=None, timeout=None):
    stdin = subprocess.PIPE if prompt is not None else subprocess.DEVNULL
    with subprocess.Popen(args, cwd=cwd, stdin=stdin, stdout=subprocess.PIPE,
                          stderr=subprocess.DEVNULL) as child:
        expired = threading.Event()

        def stop():
            expired.set()
            child.kill()

        timer = threading.Timer(timeout, stop) if timeout else None
        writer = None
        try:
            if timer:
                timer.start()
            if prompt is not None:
                writer = threading.Thread(target=write_prompt, args=(child.stdin, prompt), daemon=True)
                writer.start()
            result = read(child.stdout)
            if child.wait() != 0:
                raise subprocess.CalledProcessError(child.returncode, args)
            return result
        finally:
            if timer:
                timer.cancel()
            if child.poll() is None:
                child.kill()
            if writer and writer.is_alive():
                writer.join()
            if expired.is_set():
                raise subprocess.TimeoutExpired(args, timeout)


def invoke(prompt, verify):
    previous = state["thread"]
    codex = state["provider"] == "codex"
    if codex:
        args = ["codex", "exec"]
        if previous:
            args.extend(["resume", previous])
        args.extend(["--json", "-"])
    else:
        args = ["claude", "-p", "--output-format", "json"]
        if previous:
            args.extend(["--resume", previous])
    # Only the active turn can advance the tip. The setup base stays pinned
    # to the local project for assignment checks and historical reports.
    expected = state["current_head"]
    check_worktree(expected)
    reader = codex_result if codex else claude_result
    thread, result = capture(args, folder, reader, prompt, 120 if verify else None)
    current = check_worktree(expected, allow_commits=not verify)
    require(re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_-]{0,127}", thread)
            and (not previous or previous == thread), "Wrong agent conversation.")
    result = result.strip()
    require(result and len(result.encode()) <= 131072, "Empty reply or reply over 128 KiB.")
    if verify:
        require(result == "PONG " + state["challenge"], "Reply code did not match. Try Verify again.")
        return dict(thread=thread, reply=result, phase="Ready")
    return dict(result=result, current_head=current, phase="Done")


def work(request):
    try:
        if request["op"] == "Setup":
            update = setup(request["provider"])
        else:
            update = invoke(request["prompt"], request["op"] == "Verify")
    except Exception as exc:
        message = "Check Git, the worktree and agent sign-in. The command failed."
        if type(exc) is ValueError:
            message = str(exc)
        if isinstance(exc, subprocess.TimeoutExpired):
            message = "Command timed out. Check the worktree before sending more work."
        update = dict(phase="Failed", error=message)
    with condition:
        state.update(update)
        remember()
        message = state["error"] or state["result"] or state["reply"] or "Started in " + folder
    display(message)


def remember():
    if state["turn"]:
        turns[state["turn"]] = state.copy()
        if len(turns) > 32:
            turns.popitem(last=False)


def start(request):
    op = request["op"]
    require(state["phase"] not in busy, "An agent command is already running.")
    if op == "Setup":
        require(not state["provider"] and request["provider"] in ("codex", "claude"),
                "Agent already set up or unsupported.")
        state.update(phase="SettingUp", turn="")
    elif op == "Verify":
        require(state["provider"], "Start the agent first.")
        key = str(uuid.UUID(request["challenge"]))
        request["prompt"] = "Do not use tools. Reply with exactly PONG " + key
        state.update(phase="Verifying", turn="", challenge=key, reply="")
    else:
        require(op == "Run" and state["phase"] in ("Ready", "Done") and state["thread"]
                and state["reply"] == "PONG " + state["challenge"], "Verify this agent first.")
        require(all(request["target"][k] == state[k] for k in
                    ("provider", "session", "folder", "head", "thread", "challenge")), "Agent assignment changed.")
        turn = str(uuid.UUID(request["turn"]))
        require(turn not in turns and request["prompt"].strip(), "Duplicate or empty turn.")
        # Reserve this turn before any blocking work. The worker checks
        # the checkout before it starts the provider, including follow-ups.
        state.update(phase="Running", turn=turn)
    state.update(error="", result="")
    remember()
    display(state["phase"] + (" · " + state["turn"] if state["turn"] else ""))
    threading.Thread(target=work, args=(request,), daemon=True).start()
    return state.copy()


def preflight():
    with condition:
        require(state["phase"] in ("Ready", "Done"), "Agent is not ready.")
        snapshot = state.copy()
    check_worktree(snapshot["current_head"])
    with condition:
        require(state == snapshot, "Agent changed during preflight. Check the agent again.")
    return snapshot


def dispatch(probe, request):
    with condition:
        if not condition.wait_for(lambda: probe in probes, timeout=4):
            return "", None, "Mosh did not reply."
        probes.remove(probe)
    try:
        if request["op"] == "Preflight":
            return probe, preflight(), ""
        with condition:
            if request["op"] == "Check":
                report = state.copy()
            elif request["op"] == "Poll":
                report = turns.get(request["turn"])
                if not report:
                    report = dict(state, phase="Failed", turn=request["turn"], result="",
                                  error="Unknown turn. Check the original session before sending more work.")
            else:
                report = start(request)
            return probe, report, ""
    except (ValueError, KeyError, OSError, subprocess.SubprocessError) as exc:
        return probe, None, str(exc)


def handle(client):
    try:
        with client:
            client.settimeout(5)
            request = json.loads(client.makefile("rb").read(262145))
            client.sendall(json.dumps(dispatch(*request), ensure_ascii=False).encode())
    except (OSError, ValueError, TypeError):
        pass
    finally:
        clients.release()


def serve(server):
    # A slow Git check must not block a Mosh probe or another turn's poll.
    while True:
        client, _ = server.accept()
        clients.acquire()
        threading.Thread(target=handle, args=(client,), daemon=True).start()


def followup(line):
    if not line.strip():
        return
    with condition:
        try:
            start(dict(op="Run", target=state.copy(), turn=str(uuid.uuid4()), prompt=line))
        except (ValueError, OSError, subprocess.SubprocessError) as exc:
            display(str(exc))


def terminal():
    line, probe, escape, pasting = "", None, "", False
    display("Mosh connected. Use Start and Verify in SSH Hosts. Then type a message here.")
    while True:
        char = sys.stdin.read(1)
        if not char or (char == "\x04" and not pasting):
            return
        if char == "\x02":
            probe = ""
        elif probe is not None:
            if char == "\x05":
                with condition:
                    probes.append(probe)
                    condition.notify_all()
                probe = None
            else:
                probe = probe + char if len(probe) < 36 else None
        elif char == "\x1b" or escape:
            escape = char if char == "\x1b" else escape + char
            if escape in ("\x1b[200~", "\x1b[201~"):
                pasting = escape == "\x1b[200~"
                escape = ""
            elif not any(marker.startswith(escape) for marker in ("\x1b[200~", "\x1b[201~")):
                escape = ""
        elif char in ("\n", "\r") and not pasting:
            followup(line)
            line = ""
        elif char in ("\x7f", "\b") and line:
            line = line[:-1]
            print("\b \b", end="", flush=True)
        elif (char.isprintable() or char in "\r\n\t") and len(line) < 32768:
            if char == "\r":
                char = "\n"
            line += char
            print(char, end="", flush=True)


if __name__ == "__main__":
    original = termios.tcgetattr(0)
    os.mkdir(directory, 0o700)
    try:
        tty.setcbreak(0)
        print("\x1b[?2004h", end="", flush=True)
        with socket.socket(socket.AF_UNIX) as server:
            server.bind(directory + "/control")
            server.listen(8)
            threading.Thread(target=serve, args=(server,), daemon=True).start()
            terminal()
    finally:
        termios.tcsetattr(0, termios.TCSANOW, original)
        shutil.rmtree(directory, ignore_errors=True)
        print("\x1b[?2004l", end="", flush=True)
