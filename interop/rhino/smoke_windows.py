"""Exercise the packaged Windows helper, including current-user DPAPI, in a temporary profile."""

import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile
import zipfile


def smoke(package):
    with tempfile.TemporaryDirectory() as directory:
        stage = Path(directory)
        with zipfile.ZipFile(package) as archive:
            archive.extractall(stage)
        helper = stage / "tools/mantis-review.exe"
        profile = stage / "test-profile"

        def call(op, *, reject=False, **fields):
            result = subprocess.run(
                [helper], input=json.dumps(dict(op=op, **fields)).encode("utf-8"),
                capture_output=True, env=dict(os.environ, LOCALAPPDATA=str(profile)),
                timeout=90,
            )
            if reject:
                assert result.returncode and not result.stdout, op
                return None
            assert not result.returncode, result.stderr.decode()
            return json.loads(result.stdout)

        assert not call("identity")["public_key"]
        owner = call("init", name="테스트")
        assert owner == call("identity")
        call("init", name="Collision", reject=True)
        backup = str(stage / "backup.mantis-key")
        password = secrets.token_urlsafe(24)
        call("backup", path=backup, password=password)
        call("backup", path=backup, password=password, reject=True)
        profile = stage / "restored"
        call("restore", path=backup, password=password + "x", reject=True)
        assert owner == call("restore", path=backup, password=password)
        call("restore", path=backup, password=password, reject=True)
        for name in ("lamp", "facade"):
            view = call("review", path=str(stage / f"samples/{name}.mantis"))
            path = str(stage / f"{name} 설계.mantis")
            for side in ("before", "after"):
                snapshot = view[side]
                capture = {k: snapshot[k] for k in ("objects", "variables", "source")}
                previous = None if side == "before" else saved["head"]
                saved = call("save", path=path, message=side, capture=capture, expected_head=previous)
                call("save", path=path, message="stale", capture=capture, expected_head=previous, reject=True)
            assert call("review", path=path) == saved
            assert saved["after"]["summary"]["object_count"] == view["after"]["summary"]["object_count"]
            assert len(saved["revisions"]) == 2
            assert saved["revisions"][1]["public_key"] == owner["public_key"]
            assert password not in Path(path).read_text(encoding="utf-8")
        print("Current-user DPAPI, backup, restore, both captures and stale saves passed.")


if __name__ == "__main__":
    if os.name != "nt":
        raise SystemExit("Run on Windows with the Yak file path as the argument.")
    smoke(sys.argv[1])
