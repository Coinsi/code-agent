"""Exercise old -> candidate -> old history on a disposable workspace only."""
import argparse
import hashlib
import importlib.util
import json
from pathlib import Path

spec = importlib.util.spec_from_file_location("base", Path(__file__).with_name("test-mainstream.py"))
base = importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def test(old, new, previous_id, candidate_id, out):
    out.mkdir(exist_ok=False, parents=True)
    steps = []
    suite = base.Suite(old, out, "")
    target = suite.workspace / "calc.py"
    target.write_bytes(b"marker_alpha = 41\n")
    manifest = {"schema": 1, "previous": previous_id, "candidate": candidate_id,
                "previous_sha256": digest(old), "candidate_sha256": digest(new),
                "real_model_calls": 0, "checks": steps}

    def run(binary, revision, *args, replies):
        suite.binary = binary
        data, requests = suite.invoke(*args, "--format", "json", steps=replies)
        result = json.loads(data)
        assert result["upstream_commit"] == revision and result["status"] == "completed", result
        assert result["schema_version"] == 1
        steps.append({"revision": revision, "command": args[0], "thread": result["thread_id"],
                      "requests": len(requests), "tools": result.get("tool_calls")})
        return result["thread_id"], json.dumps(requests[0].get("input"))

    try:
        suite.config("patch=true", "workspace_write")
        thread, _ = run(old, previous_id, "exec", "Remember request Z-460. Read calc.py.",
                        replies=[("read_file", {"path": "calc.py"}), "Confirmed Z-460"])
        source = Path(next(v["path"] for v in json.loads(suite.invoke("sessions")[0]) if v["id"] == thread))
        baseline = source.read_bytes()
        assert "Z-460" in baseline.decode("utf8")
        edit = ("edit_file", {"operation": "splice", "path": "calc.py", "old_text": "41",
                              "text": "42", "expected_sha256": "last_read"})
        current, feed = run(new, candidate_id, "resume", thread, "Update earlier calculation to 42.",
                            replies=[("read_file", {"path": "calc.py"}), edit, "Applied Z-460 value 42"])
        assert thread == current and "Confirmed Z-460" in feed
        assert target.read_bytes() == b"marker_alpha = 42\n" and source.read_bytes().startswith(baseline)
        amended = source.read_bytes()
        forked, feed = run(old, previous_id, "fork", thread, "Test a separate branch.", replies=["Branch B-882"])
        assert forked != thread and "Applied Z-460 value 42" in feed and source.read_bytes() == amended
        current, feed = run(old, previous_id, "resume", thread, "Check what changed.", replies=["Rollback R-310"])
        assert "Applied Z-460 value 42" in feed and "B-882" not in feed and thread == current
        current, _ = run(new, candidate_id, "compact", thread, replies=["CONTINUE R-310 Z-460 value 42"])
        assert current == thread
        current, feed = run(old, previous_id, "resume", thread, "Continue from summary.", replies=["Accepted"])
        assert "CONTINUE R-310 Z-460 value 42" in feed and current == thread
        assert target.read_bytes() == b"marker_alpha = 42\n"
        assert {s["id"] for s in json.loads(suite.invoke("sessions")[0])} == {thread, forked}
        manifest["status"] = "passed"
        print("PASS bidirectional resume, checkpointed splice, unchanged parent on fork, compaction and rollback")
    finally:
        base.write(out / "compatibility.json", manifest)
        suite.server.shutdown()
        suite.server.server_close()


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("--previous", type=Path, required=True)
    p.add_argument("--binary", type=Path, required=True)
    p.add_argument("--pinned", required=True)
    p.add_argument("--candidate", required=True)
    p.add_argument("--evidence", type=Path, required=True)
    a = p.parse_args()
    test(a.previous.resolve(), a.binary.resolve(), a.pinned, a.candidate, a.evidence.resolve())
