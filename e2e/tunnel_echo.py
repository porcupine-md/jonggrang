"""A TCP echo server standing in for sshd in e2e/37-tunnel.yaml.

Listens on 127.0.0.1 (a free port), writes the port to argv[1] atomically,
and answers every chunk it reads with b"sshd-echo:" + the chunk.
"""

import os
import socket
import sys
import threading


def serve(c):
    with c:
        while True:
            d = c.recv(4096)
            if not d:
                return
            c.sendall(b"sshd-echo:" + d)


def main():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    s.listen()
    out = sys.argv[1]
    with open(out + ".t", "w") as f:
        f.write(str(s.getsockname()[1]))
    os.rename(out + ".t", out)
    while True:
        c, _ = s.accept()
        threading.Thread(target=serve, args=(c,), daemon=True).start()


if __name__ == "__main__":
    main()
