"""The published server Docker image (issue #19271): native per-arch builds, GHCR tags and scoped tokens.

The workflow is a machine-consumed contract (docs/hosting.md, section 9 names the image and its tags), so
these tests pin its triggers, runners, permissions and the nightly-build call, not its comments.
`tests/test_ci_pinned_actions.py` and `tests/test_ci_call_permissions.py` cover the pinning and the caller
grant in general.
"""
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools/ci/vendor/pyyaml-6.0.3.zip"))
import yaml

IMAGE = "ghcr.io/horizon-rust/horizon-server"


def load(name):
    return yaml.safe_load((ROOT / ".github/workflows" / name).read_text(encoding="utf-8"))


def triggers(workflow):
    # PyYAML reads the bare `on:` key as boolean True.
    return workflow.get("on", workflow.get(True)) or {}


class DockerServerWorkflowTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.workflow = load("docker-server.yml")
        cls.jobs = cls.workflow["jobs"]

    def test_it_runs_as_a_call_a_hand_start_and_a_stable_tag(self):
        on = triggers(self.workflow)
        self.assertEqual(set(on), {"workflow_call", "workflow_dispatch", "push"})
        self.assertEqual(on["push"], {"tags": ["v*"]})
        call = on["workflow_call"]["inputs"]
        self.assertEqual({name: spec.get("required") for name, spec in call.items()},
                         {"ref": True, "primary_tag": True, "moving_tags": False, "publish": True})
        self.assertFalse(on["workflow_dispatch"]["inputs"]["publish"]["default"])

    def test_each_architecture_builds_natively_for_linux(self):
        matrix = self.jobs["build"]["strategy"]["matrix"]["include"]
        self.assertEqual(
            [(leg["arch"], leg["platform"], leg["runner"]) for leg in matrix],
            [("amd64", "linux/amd64", "ubuntu-latest"),
             ("arm64", "linux/arm64", "ubuntu-22.04-arm")])
        self.assertFalse(self.jobs["build"]["strategy"]["fail-fast"])
        steps = self.jobs["build"]["steps"]
        build = next(step for step in steps if str(step.get("uses", "")).startswith("docker/build-push-action@"))
        self.assertEqual(build["with"]["file"], "packaging/server/Dockerfile")
        self.assertEqual(build["with"]["outputs"].split(",")[0], "type=docker")
        self.assertIn(IMAGE, build["with"]["tags"])
        self.assertNotIn("setup-qemu", "\n".join(str(step.get("uses", "")) for step in steps))

    def test_only_the_publish_job_can_write_packages(self):
        self.assertEqual(self.workflow["permissions"], {"contents": "read"})
        self.assertEqual(self.jobs["plan"]["permissions"], {"contents": "read"})
        # The jobs that compile the commit hold no registry token at all.
        self.assertEqual(self.jobs["build"]["permissions"], {"contents": "read"})
        checkout = self.jobs["build"]["steps"][0]
        self.assertEqual(checkout["with"]["persist-credentials"], False)
        # Only the job that loads the finished tars (and runs nothing from them) may push.
        self.assertEqual(self.jobs["publish"]["permissions"], {"packages": "write"})
        self.assertEqual(self.jobs["publish"]["needs"], ["plan", "build"])
        self.assertNotIn("checkout", "\n".join(str(step.get("uses", "")) for step in self.jobs["publish"]["steps"]))

    def test_the_nightly_call_publishes_the_signed_version_after_publish(self):
        nightly = load("nightly-build.yml")
        job = nightly["jobs"]["docker-server"]
        self.assertEqual(job["uses"], "./.github/workflows/docker-server.yml")
        self.assertEqual(job["needs"], ["pick", "publish"])
        self.assertEqual(job["permissions"], {"contents": "read", "packages": "write"})
        withs = job["with"]
        self.assertEqual(withs["publish"], True)
        self.assertEqual(withs["moving_tags"], "nightly,latest")
        self.assertEqual(withs["primary_tag"],
                         "nightly-${{ needs.pick.outputs.date }}-${{ needs.pick.outputs.short }}")
        self.assertEqual(withs["ref"], "${{ needs.pick.outputs.sha }}")
        self.assertIn("dry_run != 'true'", job["if"])


if __name__ == "__main__":
    unittest.main()