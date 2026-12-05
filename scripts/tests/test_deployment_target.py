import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


class DeploymentTarget(unittest.TestCase):
    def test_cargo_builds_use_the_mac_app_deployment_target(self) -> None:
        config = (ROOT / ".cargo/config.toml").read_text(encoding="utf-8")
        cargo = re.search(r'^MACOSX_DEPLOYMENT_TARGET = \{ value = "([^"]+)"', config, re.MULTILINE)
        app = (ROOT / "clients/macos/Config/macOSDeploymentTarget").read_text(encoding="utf-8").strip()
        self.assertIsNotNone(cargo)
        self.assertEqual(cargo.group(1), app)


if __name__ == "__main__":
    unittest.main()
