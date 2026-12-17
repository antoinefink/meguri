#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Offline admission of a disposable synthetic account; never print its data."""
import argparse
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import time


def require(ok):
    if not ok:
        raise ValueError("admission refused")


def decode(raw):
    def unique(pairs):
        result = {}
        for key, value in pairs:
            require(key not in result)
            result[key] = value
        return result
    require(len(raw) <= 16384)
    return json.loads(raw, object_pairs_hook=unique)


def validate(value, allowed, now):
    require(type(value) is dict and set(value) == {
        "format", "scope", "test_id", "target_origin", "username", "password",
        "expires_at", "fresh_account", "isolated_site",
    })
    require(type(value["format"]) is int and value["format"] == 1)
    require(value["scope"] == "disposable-synthetic-only")
    test_id = value["test_id"]
    require(type(test_id) is str and re.fullmatch(r"[0-9a-f]{32}", test_id))
    origin = value["target_origin"]
    require(type(origin) is str and origin == allowed)
    require(re.fullmatch(
        r"https://meguri-u1-" + test_id +
        r"\.[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.workers\.dev", origin))
    require(value["username"] == "u1-" + test_id)
    password = value["password"]
    require(type(password) is str and re.fullmatch(r"[A-Za-z0-9_-]{43,128}", password))
    require(type(value["expires_at"]) is int and now < value["expires_at"] <= now + 86400)
    require(value["fresh_account"] is True and value["isolated_site"] is True)
    return value


def read_secret(path):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    try:
        info = os.fstat(fd)
        require(stat.S_ISREG(info.st_mode) and stat.S_IMODE(info.st_mode) == 0o600
                and info.st_uid == os.getuid() and info.st_nlink == 1)
        with os.fdopen(fd, "rb", closefd=False) as stream:
            return decode(stream.read(16385))
    finally:
        os.close(fd)


def admitted_path(root, supplied):
    root = Path(root).resolve(strict=True)
    path = Path(os.path.abspath(supplied))
    # Inspect only the designated machine-local synthetic credentials area.
    relative = path.relative_to(root / ".local" / "cloudflare-provider")
    require(len(relative.parts) == 1 and relative.suffix == ".json")
    for parent in (root / ".local", root / ".local" / "cloudflare-provider"):
        require(not parent.is_symlink() and parent.is_dir())
        require(parent.stat().st_uid == os.getuid())
        require(parent.stat().st_mode & 0o022 == 0)
    require(not path.is_symlink())
    tracked = subprocess.run(["git", "-C", str(root), "ls-files", "--error-unmatch", "--", str(path)],
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=5)
    require(tracked.returncode == 1)
    ignored = subprocess.run(["git", "-C", str(root), "check-ignore", "-q", "--", str(path)],
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=5)
    require(ignored.returncode == 0)
    return path


def selftest(scratch):
    # No Docker, DNS, HTTP or real credentials. All negatives must refuse.
    import tempfile
    test_id = "a" * 32
    origin = "https://meguri-u1-" + test_id + ".synthetic.workers.dev"
    base = dict(format=1, scope="disposable-synthetic-only", test_id=test_id,
                target_origin=origin, username="u1-" + test_id, password="x" * 43,
                expires_at=1500, fresh_account=True, isolated_site=True)
    validate(base, origin, 1000)
    total = 0

    def refuses(action):
        nonlocal total
        try:
            action()
        except (ValueError, OSError):
            total += 1
            return
        raise RuntimeError("negative admitted")

    for bad in (
        "http://" + origin[8:], origin + "/", origin + "/sync", origin + "?q=1",
        origin + "#x", origin + ":443", origin.replace("https://", "https://user@"),
        origin + ".invalid", origin.replace("workers.dev", "example.com"),
        origin.replace("a" * 32, "b" * 32), "https://localhost", "https://127.0.0.1",
        "https://ordinary.synthetic.workers.dev", "https://meguri-u1-" + test_id + ".workers.dev",
    ):
        refuses(lambda bad=bad: validate(dict(base, target_origin=bad), bad, 1000))
    refuses(lambda: validate(base, origin + ".invalid", 1000))
    for change in (dict(scope="real"), dict(fresh_account=False), dict(isolated_site=False),
                   dict(expires_at=999), dict(expires_at=100000), dict(password="short"),
                   dict(username="owner"), dict(extra="secret"), dict(format=True)):
        refuses(lambda change=change: validate(dict(base, **change), origin, 1000))
    refuses(lambda: validate(dict(base, target_origin="http://127.0.0.1:18080"),
                             "http://127.0.0.1:18080", 1000))
    refuses(lambda: decode(b'{"format":1,"format":1}'))
    with tempfile.TemporaryDirectory(dir=scratch) as directory:
        path = Path(directory) / "account.json"
        path.write_text(json.dumps(base))
        path.chmod(0o600)
        require(read_secret(path) == base)
        path.chmod(0o644)
        refuses(lambda: read_secret(path))
        path.chmod(0o600)
        link = Path(directory) / "link.json"
        link.symlink_to(path)
        refuses(lambda: read_secret(link))
        link.unlink()
        os.link(path, link)
        refuses(lambda: read_secret(path))
    return total


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--selftest", metavar="SCRATCH")
    parser.add_argument("--root")
    parser.add_argument("--credentials")
    parser.add_argument("--allow-origin")
    parser.add_argument("--output")
    args = parser.parse_args()
    stage = "selftest" if args.selftest else "path"
    try:
        if args.selftest:
            print(selftest(args.selftest))  # Count only, never fixture values.
            return
        path = admitted_path(args.root, args.credentials)
        stage = "credentials"
        value = read_secret(path)
        stage = "schema"
        validate(value, args.allow_origin, int(time.time()))
        stage = "snapshot"
        fd = os.open(args.output, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(fd, "w") as stream:
            json.dump(value, stream)
    except Exception:
        # A closed stage is useful without exposing a path or credential.
        raise SystemExit("cloudflare-provider: offline admission refused at " + stage) from None


if __name__ == "__main__":
    main()
