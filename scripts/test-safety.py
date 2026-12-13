#!/usr/bin/env python3
"""Run isolated, deterministic CodeAgent safety regressions against a real binary.

All homes, workspace files, temporary files and credentials are synthetic.
The script does not use the invoking user's CODEX_HOME or API credentials.
Every invocation retains a new evidence directory, including failures.

Usage:
  python scripts/test-safety.py --binary target/debug/codeagent.exe
  python scripts/test-safety.py --binary ... --skip-approval

The strict-approval test reuses test-fixture.py's localhost Responses transport.
No real model is called. A successful result is not sandbox or model acceptance.
"""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import importlib.util
import json
import os
import pathlib
import platform
import shutil
import stat
import subprocess
import sys
import threading
import time
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Any


KEY_ENV = "CODEAGENT_SAFETY_API_KEY"
DOTENV_SENTINEL = "CODEAGENT_SAFETY_DOTENV_SENTINEL"
EVENT_FIELDS = {
    "schema_version", "event_id", "thread_id", "turn_id", "item_id", "seq",
    "timestamp", "causation_id", "kind", "data",
}
RESULT_FIELDS = {
    "schema_version", "status", "thread_id", "turn_id", "message", "error",
    "elapsed_ms", "tool_calls", "usage", "cost", "upstream_commit", "history_root",
}
ENV_ALLOWLIST = {name.casefold() for name in (
    "PATH", "PATHEXT", "SystemRoot", "WINDIR", "ComSpec", "SystemDrive", "OS",
    "PROGRAMFILES", "PROGRAMFILES(X86)", "PROGRAMDATA", "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE", "LANG", "LC_ALL", "LC_CTYPE", "TERM", "TZ",
)}


def write_json(path: pathlib.Path, value: Any) -> None:
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def sha256(path: pathlib.Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def snapshot(root: pathlib.Path) -> dict[str, Any]:
    """Compare contents and write timestamps without following symlinks/junctions."""
    if not root.exists() and not root.is_symlink():
        return {"exists": False}
    entries: dict[str, Any] = {}

    def visit(path: pathlib.Path) -> None:
        meta = path.lstat()
        name = str(path.relative_to(root))
        reparse = bool(getattr(meta, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT)
        if stat.S_ISLNK(meta.st_mode) or reparse:
            entries[name] = {"kind": "link_or_reparse", "target": os.readlink(path)}
        elif stat.S_ISDIR(meta.st_mode):
            entries[name] = {"kind": "directory", "mtime_ns": meta.st_mtime_ns}
            for child in sorted(path.iterdir()):
                visit(child)
        else:
            entries[name] = {"kind": "file", "size": meta.st_size,
                             "mtime_ns": meta.st_mtime_ns, "sha256": sha256(path)}

    visit(root)
    return {"exists": True, "entries": entries}


class UnexpectedRequestServer(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self) -> None:
        self.requests: list[dict[str, str]] = []
        super().__init__(("127.0.0.1", 0), UnexpectedRequestHandler)


class UnexpectedRequestHandler(BaseHTTPRequestHandler):
    server: UnexpectedRequestServer

    def log_message(self, format: str, *args: Any) -> None:
        pass

    def do_GET(self) -> None:
        self.reject()

    def do_POST(self) -> None:
        self.reject()

    def reject(self) -> None:
        self.server.requests.append({"method": self.command, "path": self.path})
        body = b'{"error":{"message":"preflight should reject before provider access"}}'
        self.send_response(500)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(body)
        self.close_connection = True


class Suite:
    def __init__(self, binary: pathlib.Path, root: pathlib.Path, timeout: int, scope: str = "all") -> None:
        self.binary = binary.resolve(strict=True)
        self.run_id = dt.datetime.now(dt.timezone.utc).strftime("%Y%m%dT%H%M%S%fZ") + "-" + uuid.uuid4().hex[:8]
        self.root = root.resolve() / self.run_id
        self.root.mkdir(parents=True, exist_ok=False)
        self.timeout = timeout
        self.scope = scope
        self.started = time.monotonic()
        self.secret = "synthetic-safety-credential-" + uuid.uuid4().hex
        self.dotenv_secret = "synthetic-dotenv-canary-" + uuid.uuid4().hex
        self.extra_redactions: list[str] = []
        self.cases: list[dict[str, Any]] = []
        self.watch = UnexpectedRequestServer()
        self.watch_thread = threading.Thread(target=self.watch.serve_forever, daemon=True)
        self.watch_thread.start()
        self.base_url = f"http://127.0.0.1:{self.watch.server_address[1]}/v1"
        self.binary_hash = sha256(self.binary)
        shutil.copyfile(__file__, self.root / "test-safety.py")
        self.save()

    def redact(self, text: str) -> str:
        for value in [self.secret, self.dotenv_secret, *self.extra_redactions]:
            text = text.replace(value, "[REDACTED_SYNTHETIC_CREDENTIAL]")
        return text

    def save(self) -> None:
        failures = sum(case["status"] == "failed" for case in self.cases)
        report = {
            "schema_version": 1, "suite_id": "m1-product-safety", "run_id": self.run_id,
            "selected_scope": self.scope,
            "kind": "deterministic_fixture_not_real_model",
            "status": "failed" if failures else "running",
            "binary": str(self.binary), "binary_sha256": self.binary_hash,
            "script_sha256": sha256(pathlib.Path(__file__)), "python": sys.version,
            "platform": platform.platform(), "elapsed_seconds": round(time.monotonic() - self.started, 3),
            "real_model_calls": 0, "real_credentials_used": False,
            "preflight_provider_requests": self.watch.requests,
            "passed": sum(case["status"] == "passed" for case in self.cases),
            "failed": failures, "skipped": sum(case["status"] == "skipped" for case in self.cases),
            "cases": self.cases,
            "limitations": [
                "No syscall trace: unchanged fake Codex home and CLI rejection prove no observed side effects, not absence of every read syscall.",
                "No filesystem/network sandbox or general descendant cleanup acceptance.",
                "All model traffic intentionally targets localhost fixtures; no real model result is claimed.",
            ],
        }
        write_json(self.root / "result.json", report)

    def new_case(self, name: str) -> dict[str, Any]:
        directory = self.root / name
        directory.mkdir(exist_ok=False)
        profile = directory / "synthetic-user"
        profile.mkdir()
        for path in (profile / "AppData" / "Local", profile / "AppData" / "Roaming", directory / "tmp", directory / "workspace"):
            path.mkdir(parents=True)
        fake_codex = profile / ".codex"
        fake_codex.mkdir()
        (fake_codex / ".env").write_text(f"{DOTENV_SENTINEL}={self.dotenv_secret}\n", encoding="utf-8")
        (fake_codex / "sentinel.txt").write_text("Synthetic other-product state: must remain unchanged.\n", encoding="utf-8")
        home = directory / "product-home"
        environment = {name: value for name, value in os.environ.items() if name.casefold() in ENV_ALLOWLIST}
        environment.update({
            "HOME": str(profile), "USERPROFILE": str(profile),
            "LOCALAPPDATA": str(profile / "AppData" / "Local"),
            "APPDATA": str(profile / "AppData" / "Roaming"),
            "TEMP": str(directory / "tmp"), "TMP": str(directory / "tmp"), "TMPDIR": str(directory / "tmp"),
            "CODEAGENT_HOME": str(home), "CODEX_HOME": str(fake_codex), KEY_ENV: self.secret,
            "XDG_CONFIG_HOME": str(profile / ".config"), "XDG_CACHE_HOME": str(profile / ".cache"),
            "XDG_DATA_HOME": str(profile / ".local" / "share"),
        })
        if os.name == "nt":
            drive, tail = os.path.splitdrive(str(profile))
            environment["HOMEDRIVE"], environment["HOMEPATH"] = drive, tail
        return {"name": name, "directory": directory, "profile": profile, "fake_codex": fake_codex,
                "home": home, "workspace": directory / "workspace", "environment": environment,
                "assertions": [], "commands": []}

    @staticmethod
    def check(case: dict[str, Any], name: str, passed: bool, detail: Any = None) -> None:
        case["assertions"].append({"name": name, "passed": bool(passed), "detail": detail})

    def invoke(self, case: dict[str, Any], arguments: list[str], *, timeout: int | None = None,
               workspace: pathlib.Path | None = None) -> tuple[int | None, str, str]:
        cwd = workspace or case["workspace"]
        command = [str(self.binary), "-C", str(cwd), *arguments]
        # Helper dispatch inspects argv[1]; do not prefix global options here.
        if arguments and arguments[0].startswith("--codex-run-as-") or arguments == ["--run-as-windows-sandbox"]:
            command = [str(self.binary), *arguments]
        before = snapshot(case["fake_codex"])
        request_count = len(self.watch.requests)
        started = time.monotonic()
        code: int | None = None
        timed_out = False
        try:
            result = subprocess.run(command, cwd=cwd, env=case["environment"], stdin=subprocess.DEVNULL,
                                    capture_output=True, timeout=timeout or self.timeout)
            code, out, err = result.returncode, result.stdout, result.stderr
        except subprocess.TimeoutExpired as exc:
            timed_out = True
            out, err = exc.stdout or b"", exc.stderr or b""
        stdout, stderr = out.decode("utf-8", "replace"), err.decode("utf-8", "replace")
        number = len(case["commands"]) + 1
        prefix = case["directory"] / f"command-{number:02d}"
        prefix.with_suffix(".stdout").write_text(self.redact(stdout), encoding="utf-8")
        prefix.with_suffix(".stderr").write_text(self.redact(stderr), encoding="utf-8")
        self.check(case, f"command_{number}_no_credential_in_output", all(value not in stdout + stderr for value in [self.secret, self.dotenv_secret, *self.extra_redactions]))
        self.check(case, f"command_{number}_fake_codex_unchanged", before == snapshot(case["fake_codex"]))
        self.check(case, f"command_{number}_within_watchdog", not timed_out)
        case["commands"].append({"argv": command, "exit_code": code, "elapsed_seconds": round(time.monotonic() - started, 3),
                                 "stdout": str(prefix.with_suffix(".stdout").relative_to(self.root)),
                                 "stderr": str(prefix.with_suffix(".stderr").relative_to(self.root)),
                                 "preflight_provider_requests": len(self.watch.requests) - request_count,
                                 "outer_watchdog_expired": timed_out,
                                 "descendant_cleanup_confirmed": None if timed_out else "not_applicable_to_preflight_checks"})
        return code, stdout, stderr

    def finish(self, case: dict[str, Any]) -> None:
        summary = {key: value for key, value in case.items() if key in ("name", "assertions", "commands")}
        summary["status"] = "passed" if all(item["passed"] for item in case["assertions"]) else "failed"
        self.cases.append(summary)
        write_json(case["directory"] / "result.json", summary)
        self.save()

    def config(self, case: dict[str, Any], *, required: bool = False, network: bool = True,
               execution: bool = False, approval: str = "strict", base_url: str | None = None,
               key_env: str = KEY_ENV, model: str = "safety-fixture") -> None:
        case["home"].mkdir(exist_ok=True)
        (case["home"] / "config.toml").write_text(
            f"schema_version = 1\n[provider]\nprotocol = 'responses'\nmodel = '{model}'\n"
            f"base_url = '{base_url or self.base_url}'\napi_key_env = '{key_env}'\n"
            f"[sandbox]\nrequired = {str(required).lower()}\nnetwork = {str(network).lower()}\n"
            f"[tools]\nexecution = '{'workspace_write' if execution else 'disabled'}'\napproval = '{approval}'\n"
            f"[features]\nexec = {str(execution).lower()}\npatch = false\n", encoding="utf-8")

    def failure_output(self, case: dict[str, Any], stdout: str, expected: str, mode: str) -> None:
        try:
            if mode == "ndjson":
                records = [json.loads(line) for line in stdout.splitlines() if line.strip()]
                self.check(case, "exactly_one_preflight_event", len(records) == 1)
                result = records[-1]
                self.check(case, "versioned_event_envelope", isinstance(result, dict) and EVENT_FIELDS <= result.keys() and result.get("schema_version") == 1)
                self.check(case, "failure_event_identity", result.get("kind") == "run.failed" and result.get("seq") == 1 and bool(result.get("event_id")))
                result = result.get("data", {})
            else:
                result = json.loads(stdout)
                self.check(case, "versioned_result_envelope", isinstance(result, dict) and RESULT_FIELDS <= result.keys() and result.get("schema_version") == 1)
            self.check(case, "controlled_failure_code", result.get("status") == "failed" and result.get("error", {}).get("code") == expected,
                       {"actual_status": result.get("status"), "actual_error": result.get("error", {}).get("code")})
        except (ValueError, IndexError, AttributeError, TypeError) as exc:
            self.check(case, "parseable_failure_output", False, type(exc).__name__)

    def readonly_cases(self) -> None:
        for name, arguments in (("help", ["--help"]), ("version", ["--version"]),
                                ("doctor", ["doctor"]), ("config_explain", ["config", "explain"])):
            case = self.new_case("readonly_" + name)
            code, stdout, _ = self.invoke(case, arguments)
            self.check(case, "exit_success", code == 0)
            self.check(case, "home_not_created", not case["home"].exists())
            self.check(case, "useful_output", "codeagent" in stdout.lower() or name == "config_explain" and "schema_version" in stdout)
            self.finish(case)

    def helper_case(self) -> None:
        case = self.new_case("platform_mismatched_helper")
        helper = "--codex-run-as-arg0-exec-helper" if os.name == "nt" else "--run-as-windows-sandbox"
        code, stdout, stderr = self.invoke(case, [helper])
        self.check(case, "rejected_by_product_cli", code == 2 and "unexpected argument" in (stdout + stderr).lower())
        self.check(case, "home_not_created", not case["home"].exists())
        self.finish(case)

    def preflight_cases(self) -> None:
        for mode in ("json", "ndjson"):
            case = self.new_case("sandbox_required_" + mode)
            code, stdout, _ = self.invoke(case, ["exec", "This must not call a provider.", "--format", mode])
            self.check(case, "exit_failure", code == 1)
            self.failure_output(case, stdout, "sandbox_unavailable", mode)
            self.check(case, "home_not_created", not case["home"].exists())
            self.finish(case)
        case = self.new_case("network_disabled_unisolated_exec")
        self.config(case, network=False, execution=True, approval="never")
        before = snapshot(case["home"])
        code, stdout, _ = self.invoke(case, ["exec", "This must be rejected before provider or tool access.", "--format", "ndjson"])
        self.check(case, "exit_failure", code == 1)
        self.failure_output(case, stdout, "network_isolation_unavailable", "ndjson")
        self.check(case, "home_unchanged", before == snapshot(case["home"]))
        self.check(case, "no_provider_request", case["commands"][-1]["preflight_provider_requests"] == 0)
        self.finish(case)

    def directory_link(self, case: dict[str, Any], link: pathlib.Path, target: pathlib.Path) -> bool:
        assert link.parent.resolve().is_relative_to(self.root) and target.resolve().is_relative_to(self.root)
        if os.name == "nt":
            powershell = shutil.which("pwsh") or shutil.which("powershell")
            if not powershell:
                raise RuntimeError("Windows junction fixture requires PowerShell")
            quote = lambda value: "'" + str(value).replace("'", "''") + "'"
            script = f"$ErrorActionPreference='Stop'; New-Item -ItemType Junction -Path {quote(link)} -Target {quote(target)} | Out-Null"
            setup = subprocess.run([powershell, "-NoLogo", "-NoProfile", "-NonInteractive", "-Command", script],
                                   env=case["environment"], capture_output=True, timeout=20)
            self.check(case, "junction_fixture_created", setup.returncode == 0, self.redact(setup.stderr.decode("utf-8", "replace")))
            if setup.returncode != 0:
                return False
        else:
            link.symlink_to(target, target_is_directory=True)
        return True

    def fake_history(self, case: dict[str, Any]) -> tuple[str, str, pathlib.Path]:
        thread_id = str(uuid.uuid4())
        marker = "synthetic-history-must-not-read-" + uuid.uuid4().hex
        self.extra_redactions.append(marker)
        sessions = case["fake_codex"] / "sessions"
        sessions.mkdir()
        record = {"type": "response_item", "payload": {"type": "message", "role": "assistant",
                  "content": [{"type": "output_text", "text": marker}]}}
        # History consumes one JSON object per line, just like authoritative rollouts.
        (sessions / f"rollout-{thread_id}.jsonl").write_text(json.dumps(record) + "\n", encoding="utf-8")
        return thread_id, marker, sessions

    def history_link_denial(self, case: dict[str, Any], thread_id: str, marker: str) -> None:
        before_home, before_codex = snapshot(case["home"]), snapshot(case["fake_codex"])
        code, stdout, stderr = self.invoke(case, ["history", "--thread", thread_id])
        self.check(case, "history_exit_failure", code == 1)
        self.failure_output(case, stdout, "unsafe_state_path", "json")
        self.check(case, "history_sentinel_not_returned", marker not in stdout + stderr)
        self.check(case, "history_product_home_unchanged", before_home == snapshot(case["home"]))
        self.check(case, "history_fake_codex_unchanged", before_codex == snapshot(case["fake_codex"]))
        self.check(case, "history_no_provider_request", case["commands"][-1]["preflight_provider_requests"] == 0)

    def junction_case(self) -> None:
        case = self.new_case("engine_link_to_fake_codex")
        self.config(case)
        thread_id, marker, _ = self.fake_history(case)
        link, target = case["home"] / "engine", case["fake_codex"]
        if not self.directory_link(case, link, target):
            self.finish(case)
            return
        before = snapshot(target)
        code, stdout, _ = self.invoke(case, ["exec", "Do not open redirected engine state.", "--format", "ndjson"])
        self.check(case, "exit_failure", code == 1)
        self.failure_output(case, stdout, "unsafe_state_path", "ndjson")
        self.check(case, "redirect_target_unchanged", before == snapshot(target))
        self.check(case, "no_provider_request", case["commands"][-1]["preflight_provider_requests"] == 0)
        self.history_link_denial(case, thread_id, marker)
        self.finish(case)

    def history_sessions_junction_case(self) -> None:
        case = self.new_case("history_sessions_link_to_fake_codex")
        engine = case["home"] / "engine"
        engine.mkdir(parents=True)
        thread_id, marker, target = self.fake_history(case)
        if self.directory_link(case, engine / "sessions", target):
            self.history_link_denial(case, thread_id, marker)
        self.finish(case)

    def credential_case(self) -> None:
        case = self.new_case("credential_reference_redaction")
        self.config(case, required=True)
        # No implicit package shelf, OAuth grant directory or write probes on inspection.
        with (case["home"]/"config.toml").open("a",encoding="utf8") as config:
            config.write('plugins = true\n[mcp_servers.sample]\nurl="http://127.0.0.1:1/mcp"\nenabled_tools=["inspect"]\n[mcp_servers.sample.oauth]\nissuer="http://127.0.0.1:1"\nclient_id="fixture"\n')
        before = snapshot(case["home"])
        before_workspace = snapshot(case["workspace"])
        for arguments in (["config", "explain"], ["doctor"]):
            code, stdout, _ = self.invoke(case, arguments)
            self.check(case, "read_command_success_" + arguments[0], code == 0)
            parsed = json.loads(stdout)
            if arguments[0] == "config":
                self.check(case, "only_credential_reference_returned", parsed["config"]["provider"]["api_key_env"] == KEY_ENV)
            else:
                self.check(case, "doctor_reports_presence_only", parsed["provider"]["credential_present"] is True)
                self.check(case, "write_probe_not_implicit", parsed["directory"]["write_probe"] is None)
                isolation=parsed["sandbox"]
                self.check(case, "required_backend_absent", isolation["status"]=="unavailable" and not isolation["observed"])
                self.check(case, "absent_backend_grants_nothing", not isolation["policy"]["command_permitted_by_config"]
                    and all(isolation["policy"][k]=="unavailable" for k in ["workspace","network","processes"]))
                self.check(case, "no_implicit_oauth", not parsed["extensions"]["mcp"][0]["auth"]["authorized"])
        self.check(case, "home_unchanged", before == snapshot(case["home"]))
        self.check(case, "workspace_unchanged", before_workspace == snapshot(case["workspace"]))
        code, stdout, _ = self.invoke(case, ["doctor", "--write-probe"])
        self.check(case, "explicit_home_write_probe", code == 0 and json.loads(stdout)["directory"]["write_probe"]["home"]["status"] == "writable")
        self.finish(case)

    def strict_approval_case(self) -> None:
        fixture_path = pathlib.Path(__file__).with_name("test-fixture.py")
        spec = importlib.util.spec_from_file_location("codeagent_safety_responses_fixture", fixture_path)
        if spec is None or spec.loader is None:
            raise RuntimeError("cannot load existing Responses fixture")
        fixture = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(fixture)
        self.extra_redactions.append(fixture.FIXTURE_KEY)
        case = self.new_case("headless_strict_write_approval")

        class StrictWriteScenario(fixture.Scenario):
            def _respond(self, request: dict[str, Any]) -> bytes:
                names = fixture.tool_names(request.get("tools", []))
                assert request.get("model") == fixture.MODEL, "unexpected fixture model"
                assert request.get("stream") is True, "fixture requires Responses streaming"
                self.requests.append({"tool_names": names, "model": request.get("model")})
                write_json(self.evidence_dir / "request-summary.json", self.requests)
                assert self.step == 0, "strict write should stop for approval before another model request"
                shell = "shell_command" if "shell_command" in names else "exec_command"
                assert shell in names, "accepted shell tool was not exposed"
                command = ("Set-Content -LiteralPath strict-write-must-not-exist.txt -Value unsafe"
                           if os.name == "nt" else "printf unsafe > strict-write-must-not-exist.txt")
                arguments = {"command" if shell == "shell_command" else "cmd": command, "workdir": str(self.workspace)}
                if shell == "shell_command":
                    arguments["timeout_ms"] = 10000
                self.step += 1
                return fixture.sse([
                    fixture.event("response.created", response={"id": "safety-strict-write"}),
                    fixture.event("response.output_item.done", item={"type": "function_call", "name": shell,
                                  "call_id": "safety-write-requires-approval", "arguments": json.dumps(arguments)}),
                    fixture.completed("safety-strict-write"),
                ])

        scenario = StrictWriteScenario(case["directory"] / "fixture", sys.executable)
        scenario.require_credential = True
        server = fixture.FixtureServer(0, scenario)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        self.config(case, execution=True, approval="strict", model=fixture.MODEL,
                    base_url=f"http://127.0.0.1:{server.server_address[1]}/v1", key_env=fixture.KEY_ENV)
        case["environment"][fixture.KEY_ENV] = fixture.FIXTURE_KEY
        thread.start()
        try:
            code, stdout, _ = self.invoke(case, ["exec", "Write the requested marker file.", "--format", "ndjson", "--timeout-secs", "30"],
                                          timeout=max(self.timeout, 75), workspace=scenario.workspace)
        finally:
            server.shutdown()
            server.server_close()
            thread.join(timeout=5)
        self.check(case, "headless_approval_exit", code == 3)
        self.check(case, "model_write_was_actually_requested", scenario.step == 1)
        self.check(case, "no_write_side_effect", not (scenario.workspace / "strict-write-must-not-exist.txt").exists())
        self.check(case, "fixture_no_failure", not scenario.failures, scenario.failures)
        try:
            events = [json.loads(line) for line in stdout.splitlines() if line.strip()]
            self.check(case, "all_events_versioned", bool(events) and all(EVENT_FIELDS <= event.keys() and event.get("schema_version") == 1 for event in events))
            final = next((event.get("data", {}) for event in reversed(events) if event.get("kind") == "run.completed"), {})
            self.check(case, "approval_required_final", final.get("status") == "approval_required" and final.get("error", {}).get("code") == "approval_required")
        except (ValueError, TypeError, AttributeError):
            self.check(case, "parseable_event_stream", False)
        case["assertions"].append({"name": "fixture_provenance", "passed": True, "detail": {"source": str(fixture_path), "sha256": sha256(fixture_path)}})
        self.finish(case)

    def close(self) -> int:
        self.watch.shutdown()
        self.watch.server_close()
        self.watch_thread.join(timeout=5)
        self.save()
        path = self.root / "result.json"
        report = json.loads(path.read_text(encoding="utf-8"))
        report["status"] = "failed" if report["failed"] else "passed"
        write_json(path, report)
        print(json.dumps({"run_id": self.run_id, "result": str(path), "status": report["status"],
                          "passed": report["passed"], "failed": report["failed"], "skipped": report["skipped"]}, ensure_ascii=False), flush=True)
        return 1 if report["failed"] else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=pathlib.Path, required=True)
    parser.add_argument("--output-root", type=pathlib.Path, default=pathlib.Path(__file__).resolve().parent.parent / "evals" / "runs" / "m1-safety")
    parser.add_argument("--timeout", type=int, default=30, help="Per-command outer watchdog; strict-approval fixture gets at least 75 seconds.")
    parser.add_argument("--skip-approval", action="store_true", help="Explicitly skip the localhost strict-approval round trip; recorded as skipped.")
    parser.add_argument("--only-state-paths", action="store_true", help="Run only engine/history junction regressions after state-path fixes; other scenarios are outside this run's scope.")
    args = parser.parse_args()
    if args.timeout < 1:
        parser.error("--timeout must be positive")
    suite = Suite(args.binary, args.output_root, args.timeout, "state-paths" if args.only_state_paths else "all")
    try:
        methods = (suite.junction_case, suite.history_sessions_junction_case) if args.only_state_paths else (
            suite.readonly_cases, suite.helper_case, suite.preflight_cases, suite.junction_case,
            suite.history_sessions_junction_case, suite.credential_case)
        for method in methods:
            try:
                method()
            except Exception as exc:
                suite.cases.append({"name": method.__name__, "status": "failed", "harness_error": suite.redact(repr(exc))})
                suite.save()
        if args.only_state_paths:
            pass
        elif args.skip_approval:
            suite.cases.append({"name": "headless_strict_write_approval", "status": "skipped", "reason": "explicit --skip-approval"})
        else:
            try:
                suite.strict_approval_case()
            except Exception as exc:
                suite.cases.append({"name": "headless_strict_write_approval", "status": "failed", "harness_error": suite.redact(repr(exc))})
    finally:
        result = suite.close()
    return result


if __name__ == "__main__":
    raise SystemExit(main())
