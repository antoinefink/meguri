#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Actual TLS proxy exchanges; MG runs this only in Docker with network none."""
import http.client
from http.server import BaseHTTPRequestHandler
import json
import os
from pathlib import Path
import ssl
import tempfile
import threading
import time

import proxy
from preflight import read_secret, validate


class Mock(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        self.server.seen.append((self.path, list(self.headers.items()), body))
        status, headers, content, chunked = self.server.reply
        self.send_response_only(status)
        for name, value in headers:
            self.send_header(name, value)
        self.send_header("Connection", "close")
        if chunked:
            self.send_header("Transfer-Encoding", "chunked")
        elif self.server.declared is not None:
            self.send_header("Content-Length", str(self.server.declared))
        else:
            self.send_header("Content-Length", str(len(content)))
        self.end_headers()
        if self.server.block is not None:
            self.server.block.wait(5)
        if chunked:
            self.wfile.write(f"{len(content):x}\r\n".encode() + content + b"\r\n0\r\n\r\n")
        else:
            self.wfile.write(content)
        self.close_connection = True


def run():
    total = 0
    with tempfile.TemporaryDirectory() as scratch:
        root = Path(scratch)
        output = root / "fixture"
        output.mkdir(mode=0o700)
        test_id = "a" * 32
        origin = "https://meguri-u1-" + test_id + ".synthetic.workers.dev"
        account = dict(format=1, scope="disposable-synthetic-only", test_id=test_id,
                       target_origin=origin, username="u1-" + test_id, password="x" * 43,
                       expires_at=int(time.time()) + 600, fresh_account=True, isolated_site=True)
        secret = root / "account.json"
        secret.write_text(json.dumps(account))
        assert read_secret(secret) == validate(account, origin, int(time.time()))
        tls = proxy.fixture(root / "tls", output, account)
        fixture = json.loads((output / "input.json").read_text())
        assert fixture["origin"] == "https://localhost:18443" and fixture["password"] == account["password"]
        assert (output / "input.json").stat().st_mode & 0o777 == 0o600
        trust = ssl.create_default_context(cafile=str(root / "tls/ca.pem"))
        assert ssl.DER_cert_to_PEM_cert((output / "ca.der").read_bytes()).strip() == (
            root / "tls/ca.pem").read_text().strip()
        total += 1
        audit = proxy.Audit(root / "audit.json")
        with proxy.Server(("127.0.0.1", 0), Mock) as mock, proxy.Server(("127.0.0.1", 0), proxy.Handler) as server:
            mock.tls, mock.audit, mock.seen, mock.declared, mock.block = tls, audit, [], None, None
            server.tls, server.audit, server.expires_at = tls, audit, account["expires_at"]
            server.expected_host = f"localhost:{server.server_port}"
            server.open_upstream = lambda: http.client.HTTPSConnection(
                "localhost", mock.server_port, timeout=2, context=trust)
            threads = [threading.Thread(target=item.serve_forever, daemon=True) for item in (mock, server)]
            for thread in threads:
                thread.start()
            try:
                request_body, response_body = b"\x28\xb5\x2f\xfd\x00request\xff", b"\x28\xb5\x2f\xfd\x00response\xff"
                sync = '{"v":11,"k":"synthetic-key","c":"Meguri","s":"synthetic-session"}'
                def exchange(path="/sync/meta", chunked=False, extra=()):
                    connection = http.client.HTTPSConnection("localhost", server.server_port, timeout=2, context=trust)
                    try:
                        connection.putrequest("POST", path, skip_accept_encoding=True)
                        connection.putheader("anki-sync", sync)
                        connection.putheader("Content-Type", "application/octet-stream")
                        for name, value in extra:
                            connection.putheader(name, value)
                        if chunked:
                            connection.putheader("Transfer-Encoding", "chunked")
                            connection.endheaders()
                            connection.send(f"{len(request_body):x}\r\n".encode() + request_body + b"\r\n0\r\n\r\n")
                        else:
                            connection.putheader("Content-Length", str(len(request_body)))
                            connection.endheaders(request_body)
                        response = connection.getresponse()
                        return response.status, response.getheaders(), response.read()
                    finally:
                        connection.close()

                # Both CoreHost request framings; both upstream response framings.
                for chunked in (False, True):
                    mock.reply = (200, [("Content-Type", "application/octet-stream"),
                                       ("Content-Encoding", "zstd"), ("Anki-Original-Size", "37"),
                                       ("Meguri-Media-Download-Concurrency", "4"),
                                       ("Set-Cookie", "synthetic-cookie"), ("Location", "https://example.invalid/"),
                                       ("Authorization", "synthetic-auth"), ("X-Untrusted", "synthetic-value")],
                                  response_body, chunked)
                    path = "/msync/downloadFiles" if chunked else "/sync/meta"
                    status, headers, body = exchange(path, chunked, (("Authorization", "synthetic-auth"),
                        ("Cookie", "synthetic-cookie"), ("Proxy-Authorization", "synthetic-proxy"),
                        ("Forwarded", "synthetic-peer"), ("X-Forwarded-Host", "example.invalid"),
                        ("Accept-Encoding", "gzip")))
                    assert status == 200 and body == response_body
                    received = {name.lower(): value for name, value in headers}
                    assert received == {"content-type": "application/octet-stream", "content-encoding": "zstd",
                        "anki-original-size": "37", "meguri-media-download-concurrency": "4",
                        "content-length": str(len(response_body)), "connection": "close"}
                    seen_path, seen_headers, seen_body = mock.seen[-1]
                    sent = {name.lower(): value for name, value in seen_headers}
                    assert seen_path == path and seen_body == request_body
                    assert sent == {"host": f"localhost:{mock.server_port}", "anki-sync": sync,
                        "content-type": "application/octet-stream", "content-length": str(len(request_body)),
                        "connection": "close"}
                    total += 1

                # Do not repair malformed or repeated protocol headers for the client.
                mock.reply = (200, [("anki-original-size", "37"), ("anki-original-size", "bad"),
                                    ("meguri-media-download-concurrency", "4"),
                                    ("meguri-media-download-concurrency", "bad")], response_body, True)
                status, headers, body = exchange()
                assert status == 200 and body == response_body
                assert [(n.lower(), v) for n, v in headers if n.lower() in proxy.RESPONSE_HEADERS] == mock.reply[1]
                total += 1
                for status in (403, 407, 429, 503):
                    mock.reply = (status, [("Content-Type", "text/plain")], b"synthetic failure", False)
                    got, headers, body = exchange()
                    assert got == status and body == b"synthetic failure"
                    assert not any(n.lower() == "anki-original-size" for n, _ in headers)
                    assert audit.value["failed"] and audit.value["last_error"] == dict(
                        category="upstream-status", stage="response-head", status=status)
                    total += 1
                # No redirect response, body or Location reaches the client; no second request.
                for status in (301, 302, 303, 307, 308):
                    mock.reply = (status, [("Location", "https://example.invalid/secret")], b"synthetic redirect", False)
                    before = len(mock.seen)
                    got, headers, body = exchange()
                    assert got == 502 and not body and len(mock.seen) == before + 1
                    assert not any(n.lower() == "location" for n, _ in headers)
                    assert audit.value["last_error"]["category"] == "redirect"
                    total += 1
                for headers in ([("Connection", "anki-original-size"), ("anki-original-size", "37")],
                                [("Connection", "meguri-media-download-concurrency")],
                                [("Content-Length", "1")], [("Transfer-Encoding", "gzip")]):
                    mock.reply = (200, headers, response_body, False)
                    assert exchange()[0] == 502
                    total += 1
                mock.declared = len(response_body) + 1
                mock.reply = (200, [], response_body, False)
                assert exchange()[0] == 502
                mock.declared = None
                total += 1
                for path, extra in (("/api/admin/accounts", ()), ("/sync/meta?secret=x", ()),
                                    ("/sync/meta", (("Host", "example.invalid"),)),
                                    ("/sync/meta", (("Connection", "anki-sync"),)),
                                    ("/sync/meta", (("Transfer-Encoding", "chunked"),))):
                    before = len(mock.seen)
                    assert exchange(path, extra=extra)[0] == 502 and len(mock.seen) == before
                    total += 1
                # Slow partial request must be cut off by an absolute deadline.
                proxy.REQUEST_SECONDS = 1
                connection = http.client.HTTPSConnection("localhost", server.server_port, timeout=2, context=trust)
                try:
                    connection.putrequest("POST", "/sync/meta", skip_accept_encoding=True)
                    connection.putheader("Content-Type", "application/octet-stream")
                    connection.putheader("anki-sync", sync)
                    connection.putheader("Content-Length", "100")
                    connection.endheaders(b"partial")
                    try:
                        connection.getresponse()
                        raise AssertionError()
                    except (http.client.RemoteDisconnected, ConnectionResetError):
                        pass
                finally:
                    connection.close()
                assert audit.value["last_error"]["category"] == "timeout"
                total += 1
                # The same deadline must interrupt a response body even after
                # http.client has detached a Connection: close response socket.
                mock.block = threading.Event()
                mock.reply = (200, [("anki-original-size", "37")], response_body, False)
                audit.record(last_status=None)
                try:
                    try:
                        exchange()
                        raise AssertionError()
                    except (http.client.RemoteDisconnected, ConnectionResetError):
                        pass
                    assert audit.value["last_status"] == 200
                    assert audit.value["last_error"]["category"] == "timeout"
                    total += 1
                finally:
                    mock.block.set()
            finally:
                for item in (server, mock):
                    item.shutdown()
                for thread in threads:
                    thread.join(timeout=3)
                    assert not thread.is_alive()
    return total


if __name__ == "__main__":
    os.umask(0o077)
    try:
        print(run())  # Count only; no request, credential or traceback output.
    except Exception:
        raise SystemExit("cloudflare-provider: isolated proxy exchange test failed") from None
