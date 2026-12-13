"""Use a test container. Never install the fixture on a developer machine."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile

def main(binary):
    assert sys.platform == "linux"
    binary = binary.resolve()
    with binary.open("rb") as f:
        print("sha256", hashlib.file_digest(f, "sha256").hexdigest())
    system = Path("/etc/codeagent/policy.toml")
    assert system.read_bytes() == (Path(__file__).parent / "fixtures/policy/system.toml").read_bytes()
    with tempfile.TemporaryDirectory() as root:
        work = Path(root) / "repo"
        (work / ".codeagent").mkdir(parents=True)
        (work / ".codeagent/policy.toml").write_text("allow_network=true\n")
        (work / "private").mkdir()
        for restricted in [True, False]:
            home = Path(root) / f"home-{restricted}"
            home.mkdir()
            if restricted:
                (home/"policy.toml").write_text('version=1\nallow_network=true\nrequire_approval=false\ndeny_paths=["secret/**"]\n')
            cmd = [binary, "--home", home, "-C", work]
            result = json.loads(subprocess.check_output(cmd + ["policy"], timeout=20))
            assert result["system_policy"] and result["user_policy"] == restricted, result
            assert result["require_approval"] and not result["allow_network"]
            assert result["deny_paths"] == 1 + int(restricted) and result["deny_tools"] == 1
            print("PASS system policy and home selection", result)
            for path in (["private","secret"] if restricted else ["private"]):
                (work/path).mkdir(exist_ok=True)
                denied = subprocess.run(cmd + ["edit","create",path+"/write.txt","--text","test"],
                                        capture_output=True,timeout=20)
                assert denied.returncode and b"policy_denied" in denied.stderr + denied.stdout, (denied.stderr,denied.stdout)
                assert not (work/path/"write.txt").exists()
            print("PASS denied writes", int(restricted)+1)
if __name__ == "__main__":
    main(Path(sys.argv[1]))
