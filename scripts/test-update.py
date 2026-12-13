"""Check an offline update between two distinct real binaries and rollback across a saved session."""
import argparse
import importlib.util
import json
from pathlib import Path
import subprocess
import tempfile

HERE=Path(__file__).resolve().parent
spec=importlib.util.spec_from_file_location("release",HERE/"package-release.py")
release=importlib.util.module_from_spec(spec)
spec.loader.exec_module(release)


def main():
    cli=argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--previous",type=Path,required=True);cli.add_argument("--candidate",type=Path,required=True)
    cli.add_argument("--home",type=Path,required=True);cli.add_argument("--workspace",type=Path,required=True)
    cli.add_argument("--report",type=Path,required=True)
    a=cli.parse_args()
    events=[]
    with tempfile.TemporaryDirectory() as tmp:
        d=Path(tmp)
        root=d/"install"
        archives=[d/"old.zip",d/"new.zip"]
        packages=[release.pack(b.resolve(),p) for b,p in zip([a.previous,a.candidate],archives)]
        assert packages[0]["manifest"]["sha256"]!=packages[1]["manifest"]["sha256"]
        def sessions(binary):
            result=subprocess.run([binary,"--home",a.home.resolve(),"-C",a.workspace.resolve(),"sessions"],capture_output=True,check=True)
            return sorted(v["id"] for v in json.loads(result.stdout))
        state=release.install("install",root,archives[0],packages[0]["sha256"])
        expected=sessions(state["binary"])
        assert expected
        events.append("installed_previous_and_read_history")
        try:
            release.install("install",root,archives[1],"0"*64)
        except ValueError as e:
            assert "checksum mismatch" in str(e)
        else:raise AssertionError("invalid checksum accepted")
        assert release.install("status",root)["active"]==state["active"]
        events.append("invalid_update_preserved_active")
        new=release.install("install",root,archives[1],packages[1]["sha256"])
        assert new["previous"]==state["active"] and sessions(new["binary"])==expected
        events.append("installed_candidate_and_read_same_history")
        rollback=release.install("rollback",root)
        assert rollback["active"]==state["active"] and sessions(rollback["binary"])==expected
        events.append("rolled_back_and_read_same_history")
        # The active marker must also reject modified bytes on subsequent status checks.
        with open(rollback["binary"],"ab") as binary:binary.write(b"corrupt")
        try:release.install("status",root)
        except ValueError as e:assert "checksum mismatch" in str(e)
        else:raise AssertionError("corrupted installed image accepted")
        events.append("detected_installed_binary_corruption")
    a.report.write_text(json.dumps({"schema":1,"events":events,"session_count":len(expected),
        "platform":release.abi(),"packages":[{"archive_sha256":p["sha256"],**p["manifest"]} for p in packages]},indent=2)+"\n",encoding="utf8")


if __name__=="__main__":main()
