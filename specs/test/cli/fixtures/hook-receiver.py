#!/usr/bin/env python3
"""A loopback webhook receiver for the subscriptions scenario: it writes its
port to PORTFILE, then appends every POST (the X-AO-Signature header and
the body) as one JSON line to OUT and answers 204."""
import http.server
import json
import sys

PORTFILE, OUT = sys.argv[1], sys.argv[2]


class H(http.server.BaseHTTPRequestHandler):
    def end_headers(self):
        # HTTP/1.0 without it: the caller may use the connection again before it sees the close
        self.send_header("Connection", "close")
        super().end_headers()

    def do_POST(self):
        n = int(self.headers.get("Content-Length", "0"))
        body = self.rfile.read(n).decode()
        with open(OUT, "a") as f:
            f.write(json.dumps({"signature": self.headers.get("X-AO-Signature", ""),
                                "timestamp": self.headers.get("X-AO-Timestamp", ""),
                                "body": json.loads(body)}) + "\n")
        self.send_response(204)
        self.end_headers()

    def log_message(self, *a):
        pass


srv = http.server.HTTPServer(("127.0.0.1", 0), H)
with open(PORTFILE, "w") as f:
    f.write(str(srv.server_address[1]))
srv.serve_forever()
