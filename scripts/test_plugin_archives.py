"""Offline regression tests for the packaged plugin verifier. Run from the repo root."""
import contextlib
import hashlib
import io
from pathlib import Path
import stat
import tarfile
import tempfile
import unittest
import zipfile

from verify_plugin_archives import verify


class PluginArchives(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.enterContext(contextlib.chdir(scratch.name))
        self.source = Path("plugins/example/plugin.toml")
        self.source.parent.mkdir(parents=True)
        self.source.with_name("Cargo.toml").touch()
        self.source.write_text('[plugin]\nentrypoint = "example"\n')
        self.stage = Path("plugins-linux-arm64")
        self.make_bundle("libexample.so")

    def make_bundle(self, artifact):
        package = self.stage / "example"
        package.mkdir(parents=True)
        payloads = {"plugin.toml": self.source.read_bytes(), artifact: b"binary"}
        checksums = ["[files]"]
        for name, data in payloads.items():
            (package / name).write_bytes(data)
            checksums.append(f'"{name}" = "{hashlib.sha256(data).hexdigest()}"')
        (package / "checksums.toml").write_text("\n".join(checksums))
        with zipfile.ZipFile(self.stage.with_suffix(".zip"), "w") as archive:
            for path in package.iterdir():
                archive.write(path, path.relative_to(self.stage))
        if not self.stage.name.startswith("plugins-windows-"):
            with tarfile.open(self.stage.with_suffix(".tar.gz"), "w:gz") as archive:
                archive.add(package, "./example")

    def test_extracted_runtime_uses_a_fresh_copy(self):
        dest = Path("probe")
        verify(self.stage, dest)
        self.assertEqual((dest / "example/libexample.so").read_bytes(), b"binary")
        (dest / "plugin-grants.toml").touch()
        self.assertFalse((self.stage / "plugin-grants.toml").exists())
        with self.assertRaises(FileExistsError):
            verify(self.stage, dest)

    def test_windows_only_requires_zip(self):
        self.stage = Path("plugins-windows-amd64")
        self.make_bundle("example.dll")
        verify(self.stage, None)

    def test_checksums_cannot_substitute_a_different_binary(self):
        self.stage = Path("plugins-macos-amd64")
        self.make_bundle("wrong.dylib")
        with self.assertRaisesRegex(SystemExit, "checksum inventory"):
            verify(self.stage, None)

    def test_missing_manifest(self):
        self.source.unlink()
        with self.assertRaisesRegex(SystemExit, "must have a manifest"):
            verify(self.stage, None)

    def test_stale_manifest(self):
        self.source.write_text('[plugin]\nentrypoint = "renamed"\n')
        with self.assertRaisesRegex(SystemExit, "Stale manifest"):
            verify(self.stage, None)

    def test_tampered_payload(self):
        (self.stage / "example/libexample.so").write_bytes(b"different")
        with self.assertRaisesRegex(SystemExit, "Checksum mismatch"):
            verify(self.stage, None)

    def test_missing_zip_file(self):
        with zipfile.ZipFile(self.stage.with_suffix(".zip"), "w"):
            pass
        with self.assertRaisesRegex(SystemExit, "ZIP is missing"):
            verify(self.stage, None)

    def test_unix_requires_matching_tar(self):
        with tarfile.open(self.stage.with_suffix(".tar.gz"), "w:gz") as archive:
            data = b"modified"
            info = tarfile.TarInfo("example/libexample.so")
            info.size = len(data)
            archive.addfile(info, io.BytesIO(data))
        with self.assertRaisesRegex(SystemExit, "Archived bytes differ"):
            verify(self.stage, None)

    def test_duplicate_normalized_entry(self):
        with zipfile.ZipFile(self.stage.with_suffix(".zip"), "a") as archive:
            archive.writestr("./example/libexample.so", b"binary")
        with self.assertRaisesRegex(SystemExit, "duplicate"):
            verify(self.stage, None)

    def test_reject_escape(self):
        with zipfile.ZipFile(self.stage.with_suffix(".zip"), "a") as archive:
            archive.writestr("../escape", b"unexpected")
        with self.assertRaisesRegex(SystemExit, "Unexpected"):
            verify(self.stage, Path("probe"))
        self.assertFalse(Path("escape").exists())

    def test_reject_links(self):
        with zipfile.ZipFile(self.stage.with_suffix(".zip"), "a") as archive:
            entry = zipfile.ZipInfo("example/link")
            entry.external_attr = stat.S_IFLNK << 16
            archive.writestr(entry, "libexample.so")
        with self.assertRaisesRegex(SystemExit, "ZIP link"):
            verify(self.stage, None)


if __name__ == "__main__":
    unittest.main()
