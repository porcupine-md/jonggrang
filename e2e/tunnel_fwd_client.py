"""A TCP client for e2e/42-tunnel-forward-cp.yaml.

`tunnel_fwd_client.py PORT WORD`: connects to 127.0.0.1:PORT, sends WORD
and a newline, prints what comes back within 5 seconds, or `closed` when
the far end closed without an answer (a refused forward stream closes the
connection), or `refused` when nothing listens.

`tunnel_fwd_client.py --free`: prints a free local TCP port.
"""

import socket
import sys


def main():
    if sys.argv[1] == "--free":
        s = socket.socket()
        s.bind(("127.0.0.1", 0))
        print(s.getsockname()[1])
        return
    port, word = int(sys.argv[1]), sys.argv[2]
    try:
        c = socket.create_connection(("127.0.0.1", port), timeout=5)
    except OSError:
        print("refused")
        return
    with c:
        c.settimeout(5)
        try:
            c.sendall(word.encode() + b"\n")
            d = c.recv(4096)
        except OSError:
            d = b""
        print(d.decode(errors="replace").strip() if d else "closed")


if __name__ == "__main__":
    main()
