import hashlib
import io
import json
from pathlib import Path
import tarfile
import tempfile
import unittest
import sys

from sync import manifest, RECEIPT, update, link_feedback


def fixture(run, prefix="", extras=()):
    stream = io.BytesIO()
    with tarfile.open(fileobj=stream, mode="w:gz") as archive:
        files = {
            "index.html": f'<a href="{prefix}/demo/">demo</a>'.encode(),
            "demo/index.html": b"demo",
        }
        for name, data in files.items():
            item = tarfile.TarInfo(name)
            item.size = len(data)
            archive.addfile(item, io.BytesIO(data))
        for item in extras:
            archive.addfile(item, io.BytesIO(b"x" * item.size))
    data = stream.getvalue()
    digest = hashlib.sha256(data).hexdigest()
    metadata = {
        "commit": "1" * 40, "run": run, "attempt": 1,
        "bytes": len(data), "sha256": digest, "file": f"site-{digest}.tar.gz",
    }
    return metadata, data


@unittest.skipUnless(sys.platform.startswith("linux"), "The VPS updater uses Linux symlinks")
class WebsiteSyncTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        releases = self.root / "releases"
        releases.mkdir()
        self.manual = releases / "existing"
        self.manual.mkdir()
        self.current = self.root / "current"
        self.current.symlink_to(self.manual, target_is_directory=True)

    def promote(self, metadata, body):
        self.requests = []

        def download(file, limit):
            self.requests.append(file)
            return json.dumps(metadata).encode() if file == "manifest.json" else body

        return update(self.root, download)

    def test_feedback_entry_is_local_and_idempotent(self):
        with tempfile.TemporaryDirectory() as build:
            root = Path(build)
            (root / "en").mkdir()
            for page in (root / "index.html", root / "en/index.html"):
                page.write_text('<head></head><a href="https://github.com/ALittlePandaMan/mijia-desktop/issues">')
            link_feedback(root)
            link_feedback(root)
            self.assertIn('href="/feedback/"', (root / "index.html").read_text())
            self.assertIn('href="/feedback/?lang=en"', (root / "en/index.html").read_text())
            self.assertEqual((root / "index.html").read_text().count("entry.js"), 1)

    def test_switch_keeps_existing_site_on_failures_and_skips_old_publishes(self):
        metadata, data = fixture(2)
        with self.assertRaisesRegex(ValueError, "does not match"):
            self.promote(metadata, b"bad")
        self.assertEqual(self.current.resolve(), self.manual)
        self.assertTrue(self.promote(metadata, data))
        active = self.current.resolve()
        self.assertEqual(manifest((active / RECEIPT).read_bytes()), metadata)
        self.assertFalse(self.promote(metadata, data))
        self.assertEqual(self.requests, ["manifest.json"])
        self.assertFalse(self.promote(*fixture(1)))
        self.assertEqual(self.current.resolve(), active)
        self.assertTrue(self.manual.is_dir())

    def test_foreign_paths_links_and_subpath_exports_leave_live_site_intact(self):
        link = tarfile.TarInfo("link")
        link.type = tarfile.SYMTYPE
        link.linkname = "/etc/passwd"
        escape = tarfile.TarInfo("../outside")
        escape.size = 1
        for metadata, data in (fixture(1, extras=[escape]), fixture(1, extras=[link]), fixture(1, "/mijia-desktop")):
            with self.assertRaises(ValueError):
                self.promote(metadata, data)
            self.assertEqual(self.current.resolve(), self.manual)
        self.assertFalse((self.root / "outside").exists())

    def test_retain_three_managed_releases_and_preserve_manual_releases(self):
        for run in range(1, 5):
            self.assertTrue(self.promote(*fixture(run)))
        releases = self.root / "releases"
        self.assertEqual(len(list(releases.glob("gh-*"))), 3)
        self.assertTrue(self.manual.is_dir())


if __name__ == "__main__":
    unittest.main()
