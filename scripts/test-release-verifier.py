"""Run the release verifier's archive checks on synthetic, offline files."""
import hashlib
import importlib.util
import io
import json
from pathlib import Path
import stat
import struct
import tempfile
import unittest
from unittest.mock import patch
import warnings
import zipfile


spec = importlib.util.spec_from_file_location("release", Path(__file__).with_name("verify-release.py"))
release = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release)


def member(name="codeagent", mode=stat.S_IFREG | 0o755):
    item = zipfile.ZipInfo(name)
    item.create_system = 3
    item.external_attr = mode << 16
    return item


def macho(cpu=0x0100000C, minimum=13 << 16, code=b"example", signature=b"signature"):
    header = struct.pack("<8I", 0xFEEDFACF, cpu, 0, 2, 2, 24 + 152, 0, 0)
    build = struct.pack("<6I", 0x32, 24, 1, minimum, minimum, 0)
    segment = struct.pack("<II16s4Q4I", 0x19, 152, b"__TEXT", 0, 8192, 0, 8192, 5, 5, 1, 0)
    section = struct.pack("<16s16sQQI", b"__text", b"__TEXT", 0, len(code), 4096)
    return (header + build + segment + section).ljust(4096, b"\0") + code + signature


def archive(entries):
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as z, warnings.catch_warnings():
        warnings.simplefilter("ignore", UserWarning)
        for path, content in entries:
            z.writestr(path, content)
    return zipfile.ZipFile(data)


class Release(unittest.TestCase):
    def test_reject_link_traversal_and_duplicate_names(self):
        for items in ([member(mode=stat.S_IFLNK | 0o777)], [member("../codeagent")],
                      [member("other")], [member(), member()]):
            with self.subTest(items=items), archive([(f, b"a") for f in items]) as z:
                with self.assertRaises(ValueError):
                    release.check_members(z, {"codeagent"})

    def test_reject_duplicate_manifest_keys(self):
        with archive([(member("manifest.json"), b'{"a":1,"a":2}')]) as z:
            with self.assertRaises(ValueError):
                release.read(z, "manifest.json")

    def test_signed_code_comparison(self):
        digest = hashlib.sha256(b"example").hexdigest()
        for arch, cpu in [("macos-arm64", 0x0100000C), ("macos-x64", 0x01000007)]:
            for sig in (b"", b"adhoc"):
                with archive([(member(), macho(cpu, signature=sig))]) as z:
                    self.assertEqual(release.machine(z, "codeagent", arch), digest)
            with archive([(member(), macho(cpu, code=b"changed"))]) as z:
                self.assertNotEqual(release.machine(z, "codeagent", arch), digest)

    def test_reject_dependencies_from_build_machine(self):
        for name, allowed in [(b"/usr/lib/libSystem.B.dylib", True),
                              (b"/opt/homebrew/lib/example.dylib", False),
                              (b"@rpath/example.dylib", False)]:
            data = bytearray(macho())
            data[208:272] = struct.pack("<6I40s", 12, 64, 24, 0, 0, 0, name)
            struct.pack_into("<II", data, 16, 3, 24 + 152 + 64)
            if allowed:
                release.mach_text(io.BytesIO(data), len(data))
            else:
                with self.assertRaisesRegex(ValueError, "Non-system macOS library"):
                    release.mach_text(io.BytesIO(data), len(data))

    def test_reject_malformed_or_incompatible_archives(self):
        broken = bytearray(macho())
        struct.pack_into("<I", broken, 36, 0)
        offset = bytearray(macho())
        struct.pack_into("<I", offset, 32 + 24 + 72 + 48, 0xffffff00)
        for blob in (macho(minimum=15 << 16), macho(0x01000007), macho()[:4097], broken, offset):
            with archive([(member(), blob)]) as z:
                with self.assertRaises(ValueError):
                    release.machine(z, "codeagent", "macos-arm64")
        with archive([(member(mode=stat.S_IFREG | 0o644), macho())]) as z:
            with self.assertRaisesRegex(ValueError, "executable bit"):
                release.machine(z, "codeagent", "macos-arm64")

    def test_only_write_checksums_for_tested_archives(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            note = root / "index.json"
            note.write_text(json.dumps({}), encoding="utf8")
            directory = root / "archives"
            directory.mkdir()
            names = set(release.FILES) | set(release.APPS) | {release.VSIX}
            for name in names:
                (directory / name).write_text(name, encoding="utf8")
            sums = directory / release.SUMS
            hashes = {p.name: release.file_digest(p) for p in directory.iterdir()}
            def inspect(path, pair):
                self.assertTrue(pair)
                return {"asset": path.name, "sha256": release.file_digest(path)}
            with patch.object(release, "inspect", inspect), patch.object(release, "checked_digests", return_value=hashes):
                ext = directory / release.VSIX
                ext.write_bytes(b"other")
                with self.assertRaisesRegex(ValueError, "differs from tested archive"):
                    release.verify(directory, True, note)
                self.assertFalse(sums.exists())
                ext.write_text(release.VSIX, encoding="utf8")
                rows = release.verify(directory, True, note)
                self.assertEqual(release.verify(directory, False, note), rows)
                self.assertEqual(len(sums.read_bytes().splitlines()), len(names))
                sums.write_bytes(b"wrong")
                with self.assertRaisesRegex(ValueError, "SHA256SUMS"):
                    release.verify(directory, False, note)
                self.assertEqual(sums.read_bytes(), b"wrong")

    def test_reject_draft_evidence(self):
        with self.assertRaisesRegex(ValueError, "completed"):
            release.checked_digests(release.ROOT, {"schema": 2, "draft": True})


if __name__ == "__main__":
    unittest.main()
