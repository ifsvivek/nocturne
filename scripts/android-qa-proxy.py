#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""A faulty network in front of the throwaway server of the Android tests (scripts/android-qa.sh starts it; loopback only).

18101 passes to the gateway on 18099, 18102 does the same behind a self-signed certificate (argv[1] cert, argv[2] key), 18104 answers every request with a redirect to 18102.
18103 is the switchboard the test on the emulator talks to:
  /mode?m=ok | down | slow | cut | 401 | 429 | 500 | 503 | html     what 18101 does with connections from now on (the open ones are cut)
  /restart        restarts the server          /stop and /start halves of it
  /emu?c=network+speed+gsm                     a console command of the emulator (only `network ...`)
  /count          requests seen on 18101 since the last call (one per connection or keep-alive request line)
"""
import http.server, os, re, socket, ssl, subprocess, sys, threading, time
from urllib.parse import parse_qs, urlparse

HERE = os.path.dirname(os.path.abspath(__file__))
state = {"mode": "ok", "count": 0}
live = set()
lock = threading.Lock()
CANNED = {
    "401": b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
    "429": b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 2\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
    "500": b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
    "503": b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
    "html": b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 27\r\nConnection: close\r\n\r\n<html>a captive wall</html>",
}


def seen(data, known=set()):
    """The tokens the app uses, for the search of its log and its files afterwards."""
    for t in set(re.findall(rb'Token="([^"]+)"', data)) - known:
        known.add(t)
        with open(os.path.join(os.path.dirname(sys.argv[2]), "tokens"), "ab") as f:
            f.write(t + b"\n")


def pump(a, b, up):
    sent = 0
    try:
        while data := a.recv(65536 if state["mode"] != "slow" else 4096):
            if up:
                seen(data)
                state["count"] += len(re.findall(rb"(?m)^(?:GET|POST|DELETE) \S+ HTTP/1\.1\r?$", data))
            elif state["mode"] == "slow":
                time.sleep(len(data) / 24_000)
            elif state["mode"] == "cut":
                sent += len(data)
                if sent > 40_000:
                    break
            b.sendall(data)
    except OSError:
        pass
    for s in (a, b):
        try:
            s.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass


def serve(c, tls, redirect):
    s = None
    try:
        c.settimeout(None)
        if tls:
            c = tls.wrap_socket(c, server_side=True)
        m = state["mode"] if not tls else "ok"
        if redirect:
            line = c.recv(65536).split(b"\r\n")[0].split(b" ")
            return c.sendall(b"HTTP/1.1 301 Moved\r\nLocation: https://10.0.2.2:18102" + line[1] + b"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        if m == "down":
            return
        if m in CANNED:
            c.recv(65536)
            state["count"] += 1
            return c.sendall(CANNED[m])
        s = socket.create_connection(("127.0.0.1", 18099), 5)
        s.settimeout(None)
        with lock:
            live.update((c, s))
        t = threading.Thread(target=pump, args=(s, c, False), daemon=True)
        t.start()
        pump(c, s, True)
        t.join()
    except (OSError, IndexError):
        pass
    finally:
        with lock:
            live.difference_update((c, s))
        for x in (c, s):
            if x:
                x.close()


def listen(port, tls=None, redirect=False):
    l = socket.create_server(("127.0.0.1", port), backlog=128)
    while True:
        c, _ = l.accept()
        threading.Thread(target=serve, args=(c, tls, redirect), daemon=True).start()


class Board(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        print(time.strftime("%H:%M:%S"), self.path, flush=True)

    def do_GET(self):
        u, out = urlparse(self.path), "ok"
        q = {k: v[0] for k, v in parse_qs(u.query).items()}
        server = lambda v: subprocess.run([HERE + "/android-test-server.sh", v], capture_output=True, text=True, timeout=90).stdout
        if u.path == "/mode":
            state["mode"] = q["m"]
            with lock:
                old = list(live)
            for s in old:
                try:
                    s.shutdown(socket.SHUT_RDWR)
                except OSError:
                    pass
        elif u.path == "/restart":
            out = server("restart")
        elif u.path == "/stop":
            out = server("stop")
        elif u.path == "/start":
            out = server("restart")
        elif u.path == "/count":
            out, state["count"] = str(state["count"]), 0
        elif u.path == "/emu" and re.fullmatch(r"network (speed|delay) [a-z0-9:]+", q.get("c", "")):
            out = subprocess.run(["adb", "-s", "emulator-5584", "emu", *q["c"].split()], capture_output=True, text=True, timeout=20).stdout
        else:
            return self.send_error(404)
        b = out.encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)


ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(sys.argv[1], sys.argv[2])
for a in ((18101,), (18102, ctx), (18104, None, True)):
    threading.Thread(target=listen, args=a, daemon=True).start()
http.server.ThreadingHTTPServer(("127.0.0.1", 18103), Board).serve_forever()
