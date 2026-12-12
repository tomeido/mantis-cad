"""Install/update/uninstall ownership checks using temporary user directories."""

import importlib.util
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("installer", Path(__file__).with_name("install-addon.py"))
installer = importlib.util.module_from_spec(spec)
spec.loader.exec_module(installer)


class InstallTests(unittest.TestCase):
    def test_upgrade_uninstall_preserves_unknown_files_and_gh(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source, target = root / "source", root / "target"
            source.mkdir()
            (source / "compat.py").write_text("version1")
            (target / "grasshopper").mkdir(parents=True)
            gh = target / "grasshopper/.mantis-gh-pack"
            gh.write_text("MantisCAD Grasshopper archive pack 0.2.0\n")
            installer.install(source, target)
            (target / "project.3dm").write_bytes(b"preserve user data")
            (source / "compat.py").write_text("version2")
            installer.install(source, target)
            self.assertEqual((target / "compat.py").read_text(), "version2")
            installer.uninstall(target)
            self.assertFalse((target / "compat.py").exists())
            self.assertEqual((target / "project.3dm").read_bytes(), b"preserve user data")
            self.assertTrue(gh.exists())

    def test_unowned_directory_and_symlinks_are_rejected(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source, target = root / "source", root / "target"
            source.mkdir()
            (source / "compat.py").write_text("app")
            target.mkdir()
            sentinel = target / "precious.txt"
            sentinel.write_text("preserve")
            with self.assertRaises(ValueError):
                installer.install(source, target)
            link = root / "link"
            if os.name == "nt":
                # NTFS junctions do not require Windows Developer Mode and
                # exercise reparse-point handling separately from symlinks.
                subprocess.run(["cmd", "/c", "mklink", "/J", str(link), str(target)], capture_output=True, check=True)
            else:
                link.symlink_to(target, target_is_directory=True)
            with self.assertRaises(ValueError):
                installer.install(source, link)
            self.assertEqual(sentinel.read_text(), "preserve")

    def test_upgrade_checks_local_changes_before_copying_any_files(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source, target = root / "source", root / "target"
            (source / "lib").mkdir(parents=True)
            (source / "compat.py").write_text("version1")
            (source / "lib/bridge.py").write_text("original")
            installer.install(source, target)
            marker = (target / installer.MANIFEST).read_bytes()
            (source / "compat.py").write_text("version2")
            (source / "lib/bridge.py").write_text("updated")
            edited = target / "lib/bridge.py"
            edited.write_text("local changes")

            with self.assertRaisesRegex(ValueError, "bridge[.]py"):
                installer.install(source, target)
            self.assertEqual(edited.read_text(), "local changes")
            self.assertEqual((target / "compat.py").read_text(), "version1")
            self.assertEqual((target / installer.MANIFEST).read_bytes(), marker)

            # Moving the modified file aside lets a retry restore the missing file.
            backup = edited.with_suffix(".bak")
            edited.rename(backup)
            installer.install(source, target)
            self.assertEqual(edited.read_text(), "updated")
            self.assertEqual((target / "compat.py").read_text(), "version2")
            installer.uninstall(target)
            self.assertEqual(backup.read_text(), "local changes")
            self.assertFalse(edited.exists())

    def test_modified_owned_file_survives_uninstall_and_reinstall(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source, target = root / "source", root / "target"
            source.mkdir()
            (source / "compat.py").write_text("original")
            installer.install(source, target)
            (target / "compat.py").write_text("user modification")
            installer.uninstall(target)
            self.assertEqual((target / "compat.py").read_text(), "user modification")
            with self.assertRaisesRegex(ValueError, "compat[.]py"):
                installer.install(source, target)
            self.assertEqual((target / "compat.py").read_text(), "user modification")


if __name__ == "__main__":
    unittest.main()
