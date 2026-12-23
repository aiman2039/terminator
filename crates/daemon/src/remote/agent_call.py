"""Short-lived OpenSSH client. Prompt and response travel over stdio only."""
import os
import socket
import stat
import sys

directory = "/tmp/terminator-agent-" + sys.argv[1]
advice = "Python 3" if sys.argv[2] == "ssh" else "UDP, mosh-server and Python 3"
try:
    info = os.lstat(directory)
    if info.st_uid != os.getuid() or not stat.S_ISDIR(info.st_mode) or stat.S_IMODE(info.st_mode) != 0o700:
        sys.exit("Unsafe remote agent directory")
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(6)
        client.connect(directory + "/control")
        client.sendall(sys.stdin.buffer.read(262145))
        client.shutdown(socket.SHUT_WR)
        sys.stdout.buffer.write(client.makefile("rb").read(1048576))
except OSError as exc:
    print("Agent unavailable. Check the agent terminal, " + advice + ".", file=sys.stderr)
    # 3: no worker owns this session on this host (see `WORKER_GONE`).
    sys.exit(3 if isinstance(exc, (FileNotFoundError, ConnectionRefusedError)) else 1)
