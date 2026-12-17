#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Disposable TLS fixture: opaque sync bytes, closed header and route allowlists."""
import hashlib
import http.client
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import ipaddress
import json
import os
from pathlib import Path
import socket
import ssl
import subprocess
import threading
import time
from urllib.parse import urlsplit

from preflight import read_secret, require, validate

LIMIT = 64 * 1024 * 1024
REQUEST_SECONDS = 90
RUN_SECONDS = 1200  # Six existing 180-second phase deadlines plus startup.
RESPONSE_HEADERS = {"content-type", "content-encoding", "anki-original-size",
                    "meguri-media-download-concurrency"}
ROUTES = {"/sync/" + name for name in (
    "hostKey", "meta", "start", "applyGraves", "applyChanges", "chunk", "applyChunk",
    "sanityCheck2", "finish", "abort", "upload", "download",
)} | {"/msync/" + name for name in (
    "begin", "mediaChanges", "uploadChanges", "downloadFiles", "mediaSanity",
)}


class Audit:
    def __init__(self, path):
        self.path = Path(path)
        self.lock = threading.Lock()
        self.value = dict(format=1, ready=False, failed=False, completed=0, sync=0, msync=0,
                          inflight=0, redirects=0, peer_certificate_sha256=None,
                          last_status=None, last_error=None)
        self.record()

    def record(self, **changes):
        with self.lock:
            for key, value in changes.items():
                if key in {"completed", "sync", "msync", "inflight", "redirects"}:
                    self.value[key] += value
                else:
                    self.value[key] = value
            temporary = self.path.with_suffix(".tmp")
            temporary.write_text(json.dumps(self.value))
            temporary.replace(self.path)

    def fail(self, category, stage, status=None):
        # All callers supply literals and numeric status, never exception text.
        self.record(failed=True, last_error=dict(category=category, stage=stage, status=status))


class PinnedHTTPS(http.client.HTTPSConnection):
    def __init__(self, hostname, address, audit):
        super().__init__(hostname, 443, timeout=30, context=ssl.create_default_context())
        self.address, self.audit = address, audit

    def connect(self):
        # Preserve hostname verification/SNI; no proxy environment or IP fallback.
        def remaining():
            left = self.deadline - time.monotonic()
            if left <= 0:
                raise TimeoutError()
            return min(self.timeout, left)
        plain = socket.create_connection((self.address, 443), timeout=remaining())
        try:
            # Expose the TLS socket before handshaking so the absolute watchdog
            # can interrupt it, including after a slow TCP connection.
            self.sock = self._context.wrap_socket(plain, server_hostname=self.host,
                                                 do_handshake_on_connect=False)
            self.sock.settimeout(remaining())
            self.sock.do_handshake()
        except Exception:
            plain.close()
            self.close()
            raise
        self.audit.record(peer_certificate_sha256=hashlib.sha256(
            self.sock.getpeercert(binary_form=True)).hexdigest())


def printable(value):
    return len(value) <= 8192 and all(32 <= ord(c) <= 126 for c in value)


def nominated(headers):
    return {token.strip().lower() for value in headers.get_all("Connection", [])
            for token in value.split(",")}


def framing(headers):
    lengths = headers.get_all("Content-Length", [])
    encodings = headers.get_all("Transfer-Encoding", [])
    require(not (lengths and encodings) and len(lengths) <= 1 and len(encodings) <= 1)
    if encodings:
        require(encodings[0].lower() == "chunked")
    if lengths:
        require(0 < len(lengths[0]) <= 20 and lengths[0].isascii() and lengths[0].isdigit())
        require(int(lengths[0]) <= LIMIT)
    return lengths, encodings


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def send_error(self, code, message=None, explain=None):
        # Even parser errors must not echo a request line or header into a body.
        self.server.audit.fail("request", "request")
        self.send_response_only(code)
        self.send_header("Content-Length", "0")
        self.send_header("Connection", "close")
        self.end_headers()
        self.close_connection = True

    def body(self):
        lengths, encodings = framing(self.headers)
        if encodings:
            result = bytearray()
            while True:
                line = self.rfile.readline(128)
                require(line.endswith(b"\r\n") and len(line) < 128)
                token = line[:-2]
                require(token and all(c in b"0123456789abcdefABCDEF" for c in token))
                size = int(token, 16)
                require(size <= LIMIT - len(result))
                if size == 0:
                    require(self.rfile.readline(3) == b"\r\n")  # No trailers.
                    return bytes(result)
                chunk = self.rfile.read(size)
                require(len(chunk) == size and self.rfile.read(2) == b"\r\n")
                result.extend(chunk)
        require(len(lengths) == 1)
        size = int(lengths[0])
        result = self.rfile.read(size)
        require(len(result) == size)
        return result

    def do_POST(self):
        upstream = None
        stage, status = "request", None
        audit = self.server.audit
        audit.record(inflight=1)
        try:
            require(time.time() < self.server.expires_at and self.path in ROUTES)
            require(self.headers.get_all("Host") == [self.server.expected_host])
            require(self.headers.get_all("Content-Type") == ["application/octet-stream"])
            sync = self.headers.get_all("anki-sync", [])
            require(len(sync) == 1 and printable(sync[0]))
            require(not (nominated(self.headers) & {"anki-sync", "content-type", "content-length",
                                                   "transfer-encoding", "host"}))
            body = self.body()
            stage = "connect"
            upstream = self.upstream = self.server.open_upstream()
            upstream.deadline = self.deadline_at
            if self.expired.is_set():
                raise TimeoutError()
            # Skip http.client's automatic Accept-Encoding: identity header.
            upstream.putrequest("POST", self.path, skip_accept_encoding=True)
            upstream.putheader("anki-sync", sync[0])
            upstream.putheader("Content-Type", "application/octet-stream")
            upstream.putheader("Content-Length", str(len(body)))
            upstream.putheader("Connection", "close")
            upstream.endheaders(body)
            self.upstream_socket = upstream.sock
            stage = "response-head"
            response = upstream.getresponse()
            status = response.status
            audit.record(last_status=status)
            if 300 <= status < 400:
                audit.record(redirects=1)
                audit.fail("redirect", stage, status)
                raise ValueError()
            require(200 <= status < 300 or 400 <= status < 600)
            require(not (nominated(response.headers) & RESPONSE_HEADERS))
            framing(response.headers)
            headers = [(name, value) for name, value in response.getheaders()
                       if name.lower() in RESPONSE_HEADERS]
            require(all(printable(value) for _, value in headers))
            stage = "response-body"
            content = response.read(LIMIT + 1)
            require(len(content) <= LIMIT)
            if response.length is not None:
                require(response.length == 0)  # Reject a truncated Content-Length body.
            if status >= 400:
                audit.fail("upstream-status", "response-head", status)
            stage = "client-response"
            self.send_response_only(status)  # Do not forward upstream reason text.
            for name, value in headers:  # Keep duplicates for client-side protocol checks.
                self.send_header(name, value)
            self.send_header("Content-Length", str(len(content)))
            self.send_header("Connection", "close")
            self.end_headers()
            self.wfile.write(content)
            audit.record(completed=1, **{"msync" if self.path.startswith("/msync/") else "sync": 1})
        except Exception as error:
            category = ("timeout" if self.expired.is_set() or isinstance(error, TimeoutError) else
                        "tls" if isinstance(error, ssl.SSLError) else
                        "network" if isinstance(error, OSError) else
                        "request" if stage == "request" else "response")
            if not (status is not None and 300 <= status < 400):
                audit.fail(category, stage, status)
            try:
                self.send_response_only(502)
                self.send_header("Content-Length", "0")
                self.send_header("Connection", "close")
                self.end_headers()
            except Exception:
                pass
        finally:
            if upstream is not None:
                upstream.close()
            self.close_connection = True
            audit.record(inflight=-1)

    def setup(self):
        super().setup()
        self.connection.settimeout(30)
        self.upstream = None
        self.upstream_socket = None
        self.expired = threading.Event()
        self.deadline_at = time.monotonic() + REQUEST_SECONDS
        self.deadline = threading.Timer(REQUEST_SECONDS, self.expire)
        self.deadline.daemon = True
        self.deadline.start()

    def expire(self):
        self.expired.set()
        self.server.audit.fail("timeout", "request-deadline")
        for connection in (self.connection, self.upstream_socket, getattr(self.upstream, "sock", None)):
            if connection is not None:
                try:
                    connection.shutdown(socket.SHUT_RDWR)
                except OSError:
                    pass
                connection.close()

    def finish(self):
        try:
            super().finish()
        finally:
            self.deadline.cancel()


class Server(ThreadingHTTPServer):
    daemon_threads = True

    def get_request(self):
        plain, address = super().get_request()
        plain.settimeout(10)
        try:
            return self.tls.wrap_socket(plain, server_side=True), address
        except Exception:
            plain.close()
            self.audit.fail("tls", "handshake")
            raise

    def handle_error(self, *_):
        self.audit.fail("network", "handler")  # No tracebacks/request details.


def openssl(*args):
    subprocess.run(["openssl", *args], check=True, timeout=10,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def fixture(directory, output, account):
    tls = Path(directory)
    tls.mkdir(mode=0o700)
    output = Path(output)
    openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1", "-sha256",
            "-subj", "/CN=Meguri disposable test CA", "-addext", "basicConstraints=critical,CA:TRUE",
            "-addext", "keyUsage=critical,keyCertSign,cRLSign", "-keyout", str(tls / "ca.key"),
            "-out", str(tls / "ca.pem"))
    openssl("req", "-new", "-newkey", "rsa:2048", "-nodes", "-subj", "/CN=localhost",
            "-keyout", str(tls / "leaf.key"), "-out", str(tls / "leaf.csr"))
    extensions = tls / "leaf.ext"
    extensions.write_text("basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\n"
                          "extendedKeyUsage=serverAuth\nsubjectAltName=DNS:localhost\n")
    openssl("x509", "-req", "-in", str(tls / "leaf.csr"), "-CA", str(tls / "ca.pem"),
            "-CAkey", str(tls / "ca.key"), "-set_serial", "2", "-days", "1", "-sha256",
            "-extfile", str(extensions), "-out", str(tls / "leaf.pem"))
    openssl("x509", "-in", str(tls / "ca.pem"), "-outform", "DER", "-out", str(output / "ca.der"))
    (output / "input.json").write_text(json.dumps(dict(
        format=1, origin="https://localhost:18443", username=account["username"],
        password=account["password"], now_ms=int(time.time() * 1000))))
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.minimum_version = ssl.TLSVersion.TLSv1_2
    context.load_cert_chain(tls / "leaf.pem", tls / "leaf.key")
    return context


def main():
    import sys
    require(len(sys.argv) == 2)
    audit = Audit("/evidence/proxy.json")
    stage = "admission"
    try:
        account = read_secret("/secrets/account.json")
        validate(account, sys.argv[1], int(time.time()))
        target = urlsplit(account["target_origin"])
        stage = "dns"
        addresses = {item[4][0] for item in socket.getaddrinfo(target.hostname, 443, type=socket.SOCK_STREAM)}
        require(addresses and all(ipaddress.ip_address(item).is_global
                                  and not ipaddress.ip_address(item).is_multicast
                                  and not ipaddress.ip_address(item).is_reserved for item in addresses))
        address = sorted(addresses, key=lambda item: (ipaddress.ip_address(item).version, item))[0]
        stage = "fixture"
        context = fixture("/tmp/tls", "/fixture", account)
        stage = "listen"
        with Server(("127.0.0.1", 18443), Handler) as server:
            server.audit, server.tls = audit, context
            server.expires_at, server.expected_host = account["expires_at"], "localhost:18443"
            server.open_upstream = lambda: PinnedHTTPS(target.hostname, address, audit)
            # The marker follows readable fixture creation AND listener binding.
            audit.record(ready=True)
            print("MEGURI_PROVIDER_FIXTURE_READY", flush=True)
            def expired():
                audit.fail("timeout", "run-deadline")
                os._exit(1)
            deadline = threading.Timer(min(RUN_SECONDS, account["expires_at"] - time.time()), expired)
            deadline.daemon = True
            deadline.start()
            try:
                server.serve_forever()
            finally:
                deadline.cancel()
    except Exception:
        audit.fail("startup", stage)
        raise SystemExit("cloudflare-provider: fixture startup failed") from None


if __name__ == "__main__":
    os.umask(0o077)
    main()
