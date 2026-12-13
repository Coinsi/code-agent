"""Opt-in CodeAgent channel client using python-tuf.

The release operator distributes the bootstrap root and its fingerprint
out-of-band. The workspace, shell profile and model never choose a feed.
"""
import http.client
import json
import re
import ssl
import tempfile
import time
from pathlib import Path
from urllib.parse import urlsplit


def feed_url(address):
    if not address.isascii() or "\\" in address or any(ord(c) < 33 for c in address):
        raise ValueError("invalid update URL")
    base = urlsplit(address)
    if not base.hostname or base.username is not None or base.password is not None or base.query or base.fragment:
        raise ValueError("no credentials, query parameters or fragment allowed")
    if base.scheme != "https" and not (base.scheme == "http" and base.hostname in ("127.0.0.1", "::1")):
        raise ValueError("updates require HTTPS or literal loopback")
    if not re.fullmatch(r"[-a-zA-Z0-9_./]*", base.path) or any(p in (".","..") for p in base.path.split("/")):
        raise ValueError("invalid feed path")
    return base.geturl().rstrip("/") + "/"


def make_fetcher(address):
    from tuf.api.exceptions import DownloadError, DownloadHTTPError
    from tuf.ngclient.fetcher import FetcherInterface

    class DirectFetcher(FetcherInterface):
        def _fetch(self, url):
            if not url.startswith(address):
                raise DownloadError("untrusted download origin")
            parsed = urlsplit(url)
            if parsed.query or parsed.fragment or not re.fullmatch(
                    r"(?:metadata|targets)/[a-zA-Z0-9_.-]+", url[len(address):]):
                raise DownloadError("untrusted update path")
            if parsed.scheme == "https":
                conn = http.client.HTTPSConnection(parsed.hostname, parsed.port, timeout=20,
                                                  context=ssl.create_default_context())
            else:
                conn = http.client.HTTPConnection(parsed.hostname, parsed.port, timeout=20)
            # No redirect following, system proxy, URL credentials or content decoding.
            deadline = time.monotonic() + (360 if "/targets/" in parsed.path else 30)
            try:
                conn.request("GET", parsed.path, headers={"User-Agent": "CodeAgent-update/1"})
                response = conn.getresponse()
                if response.status != 200:
                    raise DownloadHTTPError(f"update feed status {response.status}", response.status)
                if response.getheader("Content-Encoding", "identity") != "identity":
                    raise DownloadError("unexpected content encoding")
                while chunk := response.read1(128 << 10):
                    if time.monotonic() > deadline:
                        raise DownloadError("channel timeout")
                    yield chunk
            except (OSError, http.client.HTTPException) as exc:
                raise DownloadError("failed to read feed") from exc
            finally:
                conn.close()

    return DirectFetcher()


def channel(release, root, base_url, name, bootstrap, root_sha256, approval=None):
    try:
        from tuf.ngclient import Updater, UpdaterConfig
    except ImportError as exc:
        raise SystemExit("Channel support requires scripts/requirements-update.txt") from exc
    if not re.fullmatch(r"[a-z][a-z0-9-]{0,31}", name):
        raise ValueError("invalid channel")
    address = feed_url(base_url)
    if bootstrap.stat().st_size > 512000:
        raise ValueError("oversized root")
    trust = bootstrap.read_bytes()
    if release.digest(trust) != release.identity(root_sha256):
        raise ValueError("untrusted bootstrap root")
    cache = root / "channels" / name
    cache.mkdir(mode=0o700, parents=True, exist_ok=True)
    with (cache / "update.lock").open("a+b") as guard:
        release.lock_install(guard)
        metadata = cache / "metadata"
        metadata.mkdir(exist_ok=True)
        pin = cache / "source.json"
        origin = {"schema": 1, "url": address, "root_sha256": root_sha256}
        if pin.exists() and json.loads(pin.read_bytes()) != origin:
            raise ValueError("channel URL or trust anchor changed")
        updater = Updater(str(metadata), address + "metadata/", target_base_url=address + "targets/",
                          bootstrap=trust, fetcher=make_fetcher(address),
                          config=UpdaterConfig(max_delegations=0, max_root_rotations=64))
        if not pin.exists():
            release.publish(pin, json.dumps(origin).encode())
        updater.refresh()
        target_path = f"{name}-{release.abi()}.zip"
        target = updater.get_targetinfo(target_path)
        if target is None or target.path != target_path or not 0 < target.length <= 768 << 20:
            raise ValueError("missing package or invalid target size for this platform")
        digest = release.identity(target.hashes.get("sha256", ""))
        sequence = (target.custom or {}).get("sequence")
        if type(sequence) is not int or not 1 <= sequence < 2**63:
            raise ValueError("missing or invalid signed release sequence")
        highest = cache / "highest.json"
        if highest.exists():
            seen = json.loads(highest.read_bytes())
            if sequence < seen["sequence"] or (sequence == seen["sequence"] and digest != seen["sha256"]):
                raise ValueError("release rollback or conflicting sequence")
        result = {"schema": 1, "channel": name, "target": target_path,
                  "sha256": digest, "sequence": sequence, "bytes": target.length}
        # Preserve the anti-rollback floor even if download or self-test fails.
        # An explicit local rollback only changes the active binary.
        release.publish(highest, json.dumps(result).encode())
        if approval is None:
            return {**result, "status": "verified_metadata"}
        if release.identity(approval) != digest:
            raise ValueError("release changed since review")
        with tempfile.TemporaryDirectory(dir=cache) as tmp:
            archive = Path(tmp) / "package.zip"
            updater.download_target(target, str(archive))
            installed = release.install("install", root, archive, digest)
        return {**result, "status": "installed", "installation": installed}
