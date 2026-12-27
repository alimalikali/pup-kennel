"""A pretend dev server for the end-to-end test.

server.py <port> [habits]

Every page says "hello from $E2E_WORD". Habits:
  helpers   starts two helpers in sessions of their own, as some build tools do
  stubborn  ignores the request to end
  colours   prints colours, and a progress bar that draws over itself
  loud      prints 11 MB
"""

import http.server
import os
import signal
import subprocess
import sys

port, habits = int(sys.argv[1]), sys.argv[2:]

if "stubborn" in habits:
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
if "helpers" in habits:
    for _ in range(2):
        subprocess.Popen(["sleep", f"9999.{port}"], start_new_session=True)
if "colours" in habits:
    print("\033[1m\033[32mready\033[0m in 12 ms")
    print("building 0%\rbuilding 50%\rbuilding 100%")
if "loud" in habits:
    for number in range(11 * 1024):
        print(f"{number:08} ".ljust(1023, "x"))


class Page(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        text = f"hello from {os.environ.get('E2E_WORD', 'nobody')}".encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(text)))
        self.end_headers()
        self.wfile.write(text)

    def log_message(self, form, *values):
        print(f"visit to {self.path}")


sys.stdout.flush()
sys.stdout.reconfigure(line_buffering=True)
http.server.ThreadingHTTPServer(("127.0.0.1", port), Page).serve_forever()
