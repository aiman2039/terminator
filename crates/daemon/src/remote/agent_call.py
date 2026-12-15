"""Short-lived OpenSSH client. Prompt and response travel over stdio only."""
import os
import socket
import stat
import sys

directory = "/tmp/terminator-agent-" + sys.argv[1]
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
except OSError:
    sys.exit("Agent unavailable. Check the Mosh terminal, UDP, mosh-server and Python 3.")
