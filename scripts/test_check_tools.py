"""Tests of check-tools.sh, run with a PATH of stand-in programs only: which tools are
"installed" and which package manager the system has are up to each test."""

import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("check-tools.sh")

# Programs the script itself runs, taken from the system.
BASICS = ["sh", "grep"]

# Each prerequisite and what stands in for it.
PREREQUISITES = {
    "git": "exit 0",
    "rustup": 'case "$*" in "component list --installed") echo clippy-x; echo rustfmt-x;; esac',
    "cargo": "exit 0",
    "x86_64-w64-mingw32-gcc": "exit 0",
    "python3": "exit 0",
}


class CheckTools(unittest.TestCase):
    def setUp(self):
        self.dir = Path(tempfile.mkdtemp())
        self.bin = self.dir / "bin"
        self.bin.mkdir()
        for name in BASICS:
            found = shutil.which(name)
            assert found, name
            (self.bin / name).symlink_to(found)

    def tearDown(self):
        shutil.rmtree(self.dir)

    def stub(self, name, body="exit 0"):
        path = self.bin / name
        path.write_text(f"#!{shutil.which('sh')}\n{body}\n")
        path.chmod(0o755)

    def run_script(self, *args):
        # From a folder of its own: no .venv there.
        return subprocess.run(
            [str(self.bin / "sh"), str(SCRIPT), *args],
            env={"PATH": str(self.bin), "HOME": str(self.dir)},
            cwd=self.dir,
            capture_output=True,
            text=True,
        )

    def test_prerequisites_missing_stop_dev_setup(self):
        result = self.run_script("--prerequisites")
        self.assertEqual(result.returncode, 1, result.stdout)
        self.assertIn("missing  git", result.stdout)
        self.assertIn("missing", result.stderr)
        # Only the prerequisites: not what make dev-setup installs itself.
        self.assertNotIn("clippy", result.stdout)

    def test_prerequisites_installed_let_dev_setup_go_on(self):
        for name, body in PREREQUISITES.items():
            self.stub(name, body)
        result = self.run_script("--prerequisites")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertNotIn("missing", result.stdout)

    def test_a_required_tool_missing_fails_the_check(self):
        for name, body in PREREQUISITES.items():
            self.stub(name, body)
        result = self.run_script()
        self.assertEqual(result.returncode, 1)
        # Every check is there, those installed by make dev-setup and the optional ones.
        for line in [
            "ok       rustfmt",
            "ok       clippy",
            "missing  llvm-tools",
            "missing  Windows target",
            "missing  cargo-zigbuild",
            "missing  Docker or Podman",
        ]:
            self.assertIn(line, result.stdout)
        self.assertNotIn("all required tools are installed", result.stdout)
        self.assertIn("required tool(s) missing", result.stderr)

    def hints(self, manager):
        if manager:
            self.stub(manager)
        return self.run_script("--prerequisites").stdout

    def test_install_hints_follow_the_package_manager(self):
        for manager, hints in {
            "apt-get": ["sudo apt install git", "sudo apt install mingw-w64",
                        "sudo apt install python3-venv"],
            "pacman": ["sudo pacman -S git", "sudo pacman -S mingw-w64-gcc",
                       "sudo pacman -S python"],
            "dnf": ["sudo dnf install git", "sudo dnf install mingw64-gcc",
                    "sudo dnf install python3"],
            "zypper": ["sudo zypper install git", "sudo zypper install mingw64-cross-gcc"],
            "brew": ["brew install git", "brew install mingw-w64"],
        }.items():
            with self.subTest(manager):
                for other in ["apt-get", "pacman", "dnf", "zypper", "brew"]:
                    (self.bin / other).unlink(missing_ok=True)
                out = self.hints(manager)
                for hint in hints:
                    self.assertIn(f"install: {hint}\n", out)

    def test_without_a_known_package_manager_it_still_checks(self):
        result = self.run_script("--prerequisites")
        self.assertEqual(result.returncode, 1)
        self.assertIn("install: git, with the system's package manager", result.stdout)
        self.assertNotIn("Unsupported", result.stdout + result.stderr)


if __name__ == "__main__":
    unittest.main()
