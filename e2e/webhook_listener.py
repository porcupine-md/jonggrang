#!/usr/bin/env python3
"""A local HTTP listener for jonggrang's push webhook, for
e2e/50-native-client-api.yaml (docs/notifications.md#webhook).

  webhook_listener.py PORT SECRET_ENV OUT

Listens on 127.0.0.1:PORT, answers every POST with 204 and appends one
line per delivery to OUT:

  event=<X-Jonggrang-Event> sig=ok|bad id=<X-Jonggrang-Delivery> body=<json>

sig is ok when X-Jonggrang-Signature is sha256=HMAC-SHA256(secret,
"<X-Jonggrang-Timestamp>.<body>") with the secret read from the env
variable SECRET_ENV. Standard library only.
"""
import hashlib
import hmac
import os
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer

PORT, SECRET_ENV, OUT = int(sys.argv[1]), sys.argv[2], sys.argv[3]
SECRET = os.environ[SECRET_ENV].encode()


class Hook(BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        ts = self.headers.get("X-Jonggrang-Timestamp", "")
        want = "sha256=" + hmac.new(SECRET, ts.encode() + b"." + body, hashlib.sha256).hexdigest()
        got = self.headers.get("X-Jonggrang-Signature", "")
        sig = "ok" if hmac.compare_digest(want, got) else "bad"
        line = "event=%s sig=%s id=%s body=%s\n" % (
            self.headers.get("X-Jonggrang-Event", "-"),
            sig,
            self.headers.get("X-Jonggrang-Delivery", "-"),
            body.decode("utf-8", "replace").replace("\n", " "),
        )
        with open(OUT, "a") as f:
            f.write(line)
        self.send_response(204)
        self.end_headers()

    def log_message(self, *a):
        pass


open(OUT, "a").close()
print("listening", flush=True)
HTTPServer(("127.0.0.1", PORT), Hook).serve_forever()
