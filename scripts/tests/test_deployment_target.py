import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


class DeploymentTarget(unittest.TestCase):
    def test_cargo_builds_use_the_mac_app_deployment_target(self) -> None:
        with (ROOT / ".cargo/config.toml").open("rb") as config:
            target = tomllib.load(config)["env"]["MACOSX_DEPLOYMENT_TARGET"]
        app = (ROOT / "clients/macos/Config/macOSDeploymentTarget").read_text(encoding="utf-8").strip()
        self.assertEqual(target["value"], app)
        self.assertIs(target.get("force"), True)


if __name__ == "__main__":
    unittest.main()
