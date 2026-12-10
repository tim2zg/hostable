"""Regression tests for generating and reopening the local gateway configuration."""

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import os
import stat
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "secureweb.py"


@unittest.skipUnless(os.name == "posix", "the gateway setup targets POSIX hosts")
class SecureWebSetupTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.directory = Path(temp.name) / "My manager's $config"

    def init(self, target="10.10.30.0/24", *options):
        return subprocess.run(
            [sys.executable, SCRIPT, "init", "--directory", self.directory,
             "--allow-target", target, *options], text=True, capture_output=True,
        )

    def test_generated_pair_is_private_shell_compatible_and_repeatable(self):
        first = self.init()
        self.assertEqual(first.returncode, 0, first.stderr)
        token = (self.directory / "control.token").read_text().strip()
        self.assertRegex(token, r"^[a-f0-9]{64}$")
        paths = ["gateway.env", "hostable.env", "control.token"]
        for name in paths:
            self.assertEqual(stat.S_IMODE((self.directory / name).stat().st_mode), 0o600)
        self.assertNotIn(token, first.stdout + first.stderr)
        self.assertEqual((self.directory / ".gitignore").read_text(), "*\n")
        args = ["sh", "-eu", "-c", '. "$1/gateway.env"; . "$1/hostable.env"; '
                'test "$SECUREWEB_HOSTABLE_TOKEN_FILE" = "$1/control.token"; '
                'test "$SECUREWEB_GATEWAY_TOKEN_FILE" = "$SECUREWEB_HOSTABLE_TOKEN_FILE"; '
                'test "$SECUREWEB_GATEWAY_URL" = "http://$SECUREWEB_HOSTABLE_BIND"', "check", self.directory]
        subprocess.run(args, check=True)
        state = self.directory / "routes.sqlite"
        state.write_bytes(b"existing state")
        self.assertEqual(self.init().returncode, 0)
        self.assertEqual((self.directory / "control.token").read_text().strip(), token)
        self.assertEqual(state.read_bytes(), b"existing state")

    def test_concurrent_initialization_keeps_one_pair(self):
        with ThreadPoolExecutor(max_workers=4) as pool:
            results = list(pool.map(lambda _: self.init(), range(4)))
        for result in results:
            self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.init().returncode, 0)

    def test_refuses_to_replace_user_settings_and_lost_credentials(self):
        self.assertEqual(self.init().returncode, 0)
        contents = {path.name: path.read_bytes() for path in self.directory.iterdir()}
        result = self.init("10.10.31.0/24")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(contents, {path.name: path.read_bytes() for path in self.directory.iterdir()})
        (self.directory / "control.token").unlink()
        self.assertNotEqual(self.init().returncode, 0)
        self.assertFalse((self.directory / "control.token").exists())

    def test_refuses_unsafe_directory_and_symlinked_token(self):
        self.directory.mkdir(mode=0o755)
        os.chmod(self.directory, 0o755)
        self.assertNotEqual(self.init().returncode, 0)
        self.assertFalse((self.directory / "control.token").exists())
        self.directory.chmod(0o700)
        other = self.directory.parent / "other"
        other.write_text("keep")
        (self.directory / "control.token").symlink_to(other)
        self.assertNotEqual(self.init().returncode, 0)
        self.assertEqual(other.read_text(), "keep")

    def test_existing_unrelated_files_and_linked_database_are_preserved(self):
        self.directory.mkdir(mode=0o700)
        unrelated = self.directory / "operator-settings"
        unrelated.write_text("keep")
        self.assertNotEqual(self.init().returncode, 0)
        self.assertEqual(list(self.directory.iterdir()), [unrelated])
        unrelated.rename(self.directory.parent / "outside")
        self.assertEqual(self.init().returncode, 0)
        (self.directory / "routes.sqlite").symlink_to(self.directory.parent / "outside")
        self.assertNotEqual(self.init().returncode, 0)
        self.assertEqual((self.directory.parent / "outside").read_text(), "keep")

    def test_rejects_invalid_network_and_colliding_ports_before_writing(self):
        for target in ("0.0.0.0/0", "10.128.0.1/24", "127.0.0.1/32", "fe80::/10", "not-a-network"):
            self.assertNotEqual(self.init(target).returncode, 0)
        self.assertNotEqual(self.init("10.128.0.0/24", "--control-port", "4180").returncode, 0)
        self.assertFalse(self.directory.exists())


if __name__ == "__main__":
    unittest.main()
