import hashlib
import tempfile
import unittest
from pathlib import Path

from update_homebrew import update


class HomebrewTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.formula = Path(temp.name) / "blood-status-line.rb"
        self.formula.write_text(self.release("0.9.0"))

    def release(self, version):
        self.assets = self.formula.parent / version
        self.assets.mkdir()
        text = 'class BloodStatusLine < Formula\n  license "MIT"\n'
        sums = []
        for platform in ("macos-arm64", "linux-arm64", "linux-x86_64"):
            name = f"blood-status-line-{version}-{platform}.tar.gz"
            data = name.encode()
            digest = hashlib.sha256(data).hexdigest()
            (self.assets / name).write_bytes(data)
            sums.append(f"{digest}  {name}\n")
            text += f'  url "https://github.com/danibram/blood-status-line/releases/download/v{version}/{name}"\n'
            text += f'  sha256 "{digest}"\n'
        (self.assets / "SHA256SUMS").write_text("".join(sorted(sums)))
        return text + "end\n"

    def reject(self, tag):
        original = self.formula.read_bytes()
        with self.assertRaises((ValueError, FileNotFoundError)):
            update(tag, self.assets, self.formula)
        self.assertEqual(self.formula.read_bytes(), original)

    def test_upgrade_and_retry(self):
        expected = self.release("0.10.0")
        update("v0.10.0", self.assets, self.formula)
        self.assertEqual(self.formula.read_text(), expected)
        before = self.formula.stat().st_ino
        update("v0.10.0", self.assets, self.formula)
        self.assertEqual(self.formula.stat().st_ino, before)

    def test_invalid_or_older_version(self):
        for tag in ("v0.9.1-beta", "0.9.1", "v0.10.0/../invalid", "v01.0.0"):
            self.reject(tag)
        self.release("0.8.9")
        self.reject("v0.8.9")

    def test_corrupt_or_missing_archive(self):
        self.release("1.0.0")
        archive = self.assets / "blood-status-line-1.0.0-macos-arm64.tar.gz"
        archive.write_bytes(b"corrupt")
        self.reject("v1.0.0")
        archive.unlink()
        self.reject("v1.0.0")

    def test_extra_archive(self):
        self.release("1.0.0")
        (self.assets / "extra.tar.gz").write_bytes(b"extra")
        self.reject("v1.0.0")

    def test_duplicate_manifest_entry(self):
        self.release("1.0.0")
        sums = self.assets / "SHA256SUMS"
        sums.write_text(sums.read_text() * 2)
        self.reject("v1.0.0")

    def test_changed_release_or_unexpected_formula(self):
        original = self.formula.read_text()
        checksum = original.split('sha256 "')[1][:64]
        self.formula.write_text(original.replace(checksum, "a" * 64))
        self.reject("v0.9.0")
        self.release("1.0.0")
        self.formula.write_text(original.replace("danibram", "another", 1))
        self.reject("v1.0.0")


if __name__ == "__main__":
    unittest.main()
