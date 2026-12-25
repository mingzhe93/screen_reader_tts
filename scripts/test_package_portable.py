#!/usr/bin/env python3
"""Tests the Windows packaging steps in a temporary folder. Run: npm run test:packaging"""
from __future__ import annotations

import contextlib
import io
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock
from zipfile import ZipFile

import package_portable


@unittest.skipUnless(sys.platform == "win32", "packages the Windows build")
class PackageTests(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        tauri = self.root / "src-tauri"
        self.release = tauri / "target" / "release"
        self.folder = self.release / "portable" / "VoiceReader-portable-win-x64"
        self.zip = self.release / "bundle" / "portable" / "VoiceReader_1.0.0_x64_portable.zip"
        self.models = tauri / "binaries" / "models"
        self.models.mkdir(parents=True)
        self.release.mkdir(parents=True)
        meta = {"package": {"productName": "VoiceReader", "version": "1.0.0"}}
        (tauri / "tauri.conf.json").write_text(json.dumps(meta))
        # A real program, so a test can run it from the portable folder.
        shutil.copy2(Path(os.environ["SystemRoot"]) / "System32" / "PING.EXE", self.release / "VoiceReader.exe")

    def package(self, build: str, *args: str) -> str:
        (self.models / "model.bin").write_text(build)
        output = io.StringIO()
        with (
            mock.patch.object(package_portable, "_repo_root", return_value=self.root),
            mock.patch.object(sys, "argv", ["package_portable.py", "--variant", "base", *args]),
            contextlib.redirect_stdout(output),
        ):
            self.assertEqual(package_portable.main(), 0)
        return output.getvalue()

    def folder_model(self) -> str:
        return (self.folder / "binaries" / "models" / "model.bin").read_text()

    def zip_model(self) -> str:
        with ZipFile(self.zip) as archive:
            self.assertIsNone(archive.testzip())
            return archive.read("VoiceReader-portable-win-x64/binaries/models/model.bin").decode()

    def test_a_new_build_replaces_the_folder_and_the_zip(self) -> None:
        for build in ("one", "two"):
            self.package(build)
            self.assertEqual((self.folder_model(), self.zip_model()), (build, build))
        self.assertEqual([p.name for p in self.folder.parent.iterdir()], [self.folder.name])

    def test_an_open_app_keeps_its_files_and_the_zip_is_new(self) -> None:
        self.package("one")
        app = subprocess.Popen([self.folder / "VoiceReader.exe", "-n", "60", "127.0.0.1"], stdout=subprocess.DEVNULL)
        try:
            output = self.package("two")
        finally:
            app.kill()
            app.wait()
        self.assertIn("is in use", output)
        self.assertEqual((self.folder_model(), self.zip_model()), ("one", "two"))

    def test_a_failure_leaves_the_folder_but_no_zip(self) -> None:
        self.package("one")
        with mock.patch.object(package_portable, "_zip_dir", side_effect=OSError("disk full")):
            with self.assertRaises(OSError):
                self.package("two")
        self.assertEqual(self.folder_model(), "one")
        self.assertFalse(self.zip.exists())

    def test_the_zip_is_removed_before_a_build_starts(self) -> None:
        self.package("one")
        other = self.zip.with_name("VoiceReader_0.9.0_x64_portable.zip")
        other.write_text("an earlier release")
        self.package("one", "--discard-old-zip")
        self.assertFalse(self.zip.exists())
        self.assertTrue(other.exists())


if __name__ == "__main__":
    unittest.main()
