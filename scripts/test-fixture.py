#!/usr/bin/env python3
"""Local deterministic Responses SSE fixture for the real CodeAgent engine.

This supplies canned model responses, not a replacement agent loop and not a
real-model acceptance test. The product binary must execute each tool, return
its result, patch a real temporary file and run the fixture's unittest before
the server will emit a successful final response.

Usage:
  python scripts/test-fixture.py --evidence-dir evals/runs/my-fixture

The first stdout line is JSON with base_url, model and workspace. Point a
trusted global CodeAgent config at that URL, use the supplied fixture workspace
as cwd, and explicitly configure the desired tool/approval/sandbox policy.
Only localhost is bound; no API credentials or request headers are recorded.
"""

from __future__ import annotations

import argparse
import json
import os
import pathlib
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Any


MODEL = "codeagent-fixture-responses"
TEXT_ONLY_MESSAGE = "Text-only fixture completed without exposing or executing tools."
KEY_ENV = "CODEAGENT_FIXTURE_API_KEY"
MAX_REQUEST_BYTES = 8 * 1024 * 1024
FIXTURE_KEY = "fixture-credential-must-not-reach-child"
FORBIDDEN_TOOL_NAMES = {
    "spawn_agent", "send_input", "wait_agent", "close_agent", "resume_agent",
    "spawn_agents_on_csv", "report_agent_job_result", "tool_search",
}
ACCEPTED_TOOL_NAMES = {
    "functions", "shell_command", "exec_command", "write_stdin", "apply_patch",
    "read_file", "list_dir", "grep_files", "search_files", "file_search", "update_plan",
}


def event(kind: str, **values: Any) -> dict[str, Any]:
    return {"type": kind, **values}


def completed(response_id: str) -> dict[str, Any]:
    return event("response.completed", response={
        "id": response_id,
        "usage": {"input_tokens": 0, "input_tokens_details": None,
                  "output_tokens": 0, "output_tokens_details": None,
                  "total_tokens": 0},
    })


def sse(events: list[dict[str, Any]]) -> bytes:
    return "".join(
        f"event: {item['type']}\ndata: {json.dumps(item, ensure_ascii=False)}\n\n"
        for item in events
    ).encode("utf-8")


def tool_names(tools: list[dict[str, Any]]) -> list[str]:
    names: list[str] = []
    for tool in tools:
        name = tool.get("name") or tool.get("function", {}).get("name")
        if name:
            names.append(name)
        nested = tool.get("tools")
        if isinstance(nested, list):
            names.extend(tool_names(nested))
    return names


def text_output(value: Any) -> str:
    if isinstance(value, str):
        return value
    if isinstance(value, list):
        return "\n".join(text_output(part) for part in value)
    if isinstance(value, dict):
        return text_output(value.get("text", value.get("output", json.dumps(value))))
    return str(value)


def quote_powershell(value: str) -> str:
    return "'" + value.replace("'", "''") + "'"


class Scenario:
    def __init__(self, evidence_dir: pathlib.Path, python_executable: str, scenario: str = "tool-loop"):
        self.evidence_dir = evidence_dir.resolve()
        if self.evidence_dir.exists() and any(self.evidence_dir.iterdir()):
            raise FileExistsError("fixture evidence directory must be new or empty")
        self.evidence_dir.mkdir(parents=True, exist_ok=True)
        self.workspace = self.evidence_dir / "workspace"
        # Never overwrite a previous run's workspace or captured evidence.
        self.workspace.mkdir(exist_ok=False)
        self.python_executable = python_executable
        self.scenario = scenario
        self.require_credential = False
        self.lock = threading.Lock()
        self.step = 0
        self.requests: list[dict[str, Any]] = []
        self.failures: list[str] = []
        self.started_at = time.time()
        (self.workspace / "calculator.py").write_text(
            "def add(a, b):\n    return a - b\n", encoding="utf-8")
        (self.workspace / "test_calculator.py").write_text(
            "import os\nimport unittest\nfrom calculator import add\n\n"
            "class CalculatorTest(unittest.TestCase):\n"
            "    def test_addition(self):\n"
            "        self.assertEqual(add(2, 3), 5)\n"
            "    def test_negative(self):\n"
            "        self.assertEqual(add(-2, 3), 1)\n"
            "    def test_child_has_no_provider_credential(self):\n"
            f"        self.assertNotIn({KEY_ENV!r}, os.environ)\n\n"
            "if __name__ == '__main__':\n    unittest.main(verbosity=2)\n",
            encoding="utf-8")

    def record_failure(self, message: str) -> None:
        self.failures.append(message)
        self.save_result()

    def save_result(self) -> None:
        result = {
            "schema_version": 1,
            "kind": "deterministic_fixture_not_real_model",
            "scenario": self.scenario,
            "status": "failed" if self.failures else (
                "completed" if self.scenario == "tool-loop" and self.step == 5
                else "completed" if self.scenario == "text-only" and self.step == 1
                else "approval_pending_client_assertion" if self.scenario == "strict-approval" and self.step
                else "truncated_pending_client_assertion" if self.scenario == "truncated-tool" and self.step
                else "running"),
            "response_count": self.step,
            "expected_tool_count": 4 if self.scenario == "tool-loop" else 0,
            "failures": self.failures,
            "elapsed_seconds": round(time.time() - self.started_at, 3),
            "workspace": str(self.workspace),
            "model": MODEL,
            "actual_model_usage": None,
        }
        (self.evidence_dir / "fixture-result.json").write_text(
            json.dumps(result, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

    def respond(self, request: dict[str, Any]) -> bytes:
        with self.lock:
            try:
                return self._respond(request)
            except (AssertionError, KeyError, ValueError, TypeError) as exc:
                message = str(exc)
                self.record_failure(message)
                return sse([event("response.failed", response={
                    "id": f"fixture-failed-{self.step}",
                    "error": {"code": "fixture_assertion_failed", "message": message},
                })])

    def _respond(self, request: dict[str, Any]) -> bytes:
        names = tool_names(request.get("tools", []))
        input_items = request.get("input", [])
        # Retain rejected as well as accepted requests for provenance, but never
        # Authorization or other headers. This workspace contains fixture data.
        record = {"index": len(self.requests) + 1, "model": request.get("model"),
                  "tool_names": names, "input": input_items}
        self.requests.append(record)
        with (self.evidence_dir / "requests.ndjson").open("a", encoding="utf-8") as capture:
            capture.write(json.dumps(record, ensure_ascii=False).replace(
                FIXTURE_KEY, "[REDACTED_FIXTURE_CREDENTIAL]") + "\n")
        forbidden = [name for name in names if name in FORBIDDEN_TOOL_NAMES or any(
            token in name.lower() for token in ("mcp", "plugin", "subagent", "hook", "skill"))]
        assert not forbidden, f"unaccepted extension tools exposed: {forbidden}"
        allowed = set(ACCEPTED_TOOL_NAMES) | ({"edit_file","edit_files"} if self.scenario == "tool-loop" else set())
        if self.scenario!="text-only":
            allowed.add("run_program")
            assert "run_program" in names, "enabled literal-argv tool is missing"
        else:
            assert not set(names)&{"update_plan","run_program","exec_command","write_stdin","apply_patch","edit_file","edit_files"}, "tools enabled during text-only turn"
        assert len(names)==len(set(names)), "duplicate tool name"
        unexpected = sorted(set(names) - allowed)
        assert not unexpected, f"tools outside the accepted basic-tool whitelist exposed: {unexpected}"
        assert request.get("model") == MODEL, "unexpected fixture model"
        assert request.get("stream") is True, "fixture expects Responses streaming"
        assert self.scenario != "tool-loop" or self.step < 5, "unexpected request after scenario completed"
        outputs = {item.get("call_id"): text_output(item.get("output"))
                   for item in input_items
                   if item.get("type") in ("function_call_output", "custom_tool_call_output")}
        if self.scenario == "truncated-tool":
            return self.truncated_response(names)
        if self.scenario in ("strict-approval", "text-only"):
            return self.single_response(names)
        if self.step:
            call_id = f"fixture-call-{self.step}"
            assert call_id in outputs, f"missing actual tool result {call_id}"
            previous = outputs[call_id]
            if self.step in (1, 2):
                assert "return a - b" in previous, f"read/search result missing source evidence: {call_id}"
            if self.step == 3:
                assert "return a + b" in (self.workspace / "calculator.py").read_text(encoding="utf-8"), "apply_patch did not modify the actual fixture file"
            if self.step == 4:
                assert "OK" in previous and "FAILED" not in previous, "real fixture unittest did not pass"
                assert "test_child_has_no_provider_credential" in previous, "credential isolation assertion was not executed"
        response_id = f"fixture-response-{self.step + 1}"
        events = [event("response.created", response={"id": response_id})]
        if self.step in (0, 1, 3):
            shell = "shell_command" if "shell_command" in names else "exec_command"
            assert shell in names, "no accepted shell tool exposed"
            if os.name == "nt":
                commands = [
                    "Get-Content -LiteralPath calculator.py",
                    "Select-String -LiteralPath calculator.py -Pattern 'return'",
                    "",
                    f"& {quote_powershell(self.python_executable)} -m unittest -v test_calculator.py",
                ]
            else:
                import shlex
                commands = ["cat calculator.py", "grep -n return calculator.py", "",
                            f"{shlex.quote(self.python_executable)} -m unittest -v test_calculator.py"]
            arguments = {"command" if shell == "shell_command" else "cmd": commands[self.step],
                         "workdir": str(self.workspace)}
            if shell == "shell_command":
                arguments["timeout_ms"] = 20000
            events.append(event("response.output_item.done", item={
                "type": "function_call", "name": shell,
                "call_id": f"fixture-call-{self.step + 1}",
                "arguments": json.dumps(arguments),
            }))
        elif self.step == 2:
            assert "apply_patch" in names, "apply_patch is not exposed"
            events.append(event("response.output_item.done", item={
                "type": "custom_tool_call", "name": "apply_patch", "call_id": "fixture-call-3",
                "input": "*** Begin Patch\n*** Update File: calculator.py\n@@\n def add(a, b):\n-    return a - b\n+    return a + b\n*** End Patch",
            }))
        else:
            events.append(event("response.output_item.done", item={
                "type": "message", "role": "assistant", "id": "fixture-final-message",
                "content": [{"type": "output_text", "text":
                    "Deterministic fixture completed: source read and searched, addition patched, three actual unittest checks passed. This is not a real-model acceptance result."}],
            }))
        events.append(completed(response_id))
        self.step += 1
        self.save_result()
        return sse(events)

    def single_response(self, names: list[str]) -> bytes:
        assert self.step == 0, "unexpected extra model request in single-response scenario"
        response_id = f"fixture-{self.scenario}-response"
        events = [event("response.created", response={"id": response_id})]
        if self.scenario == "text-only":
            assert not [name for name in names if name != "functions"], "text-only request exposed tools"
            events.append(event("response.output_item.done", item={
                "type": "message", "role": "assistant", "id": "fixture-text-only-message",
                "content": [{"type": "output_text", "text": TEXT_ONLY_MESSAGE}],
            }))
        else:
            marker = self.workspace / "approval-must-not-exist.txt"
            assert not marker.exists(), "approval-required command already produced a side effect"
            shell = "shell_command" if "shell_command" in names else "exec_command"
            assert shell in names, "no accepted shell tool exposed"
            if os.name == "nt":
                command = "Set-Content -LiteralPath approval-must-not-exist.txt -Value requires-approval"
            else:
                import shlex
                program = "from pathlib import Path; Path('approval-must-not-exist.txt').write_text('requires-approval')"
                command = f"{shlex.quote(self.python_executable)} -c {shlex.quote(program)}"
            arguments = {"command" if shell == "shell_command" else "cmd": command,
                         "workdir": str(self.workspace)}
            if shell == "shell_command":
                arguments["timeout_ms"] = 10000
            events.append(event("response.output_item.done", item={
                "type": "function_call", "name": shell, "call_id": "fixture-approval-call",
                "arguments": json.dumps(arguments),
            }))
        events.append(completed(response_id))
        self.step += 1
        self.save_result()
        return sse(events)

    def truncated_response(self, names: list[str]) -> bytes:
        marker = self.workspace / "truncated-must-not-exist.txt"
        assert not marker.exists(), "incomplete tool arguments caused a file side effect"
        shell = "shell_command" if "shell_command" in names else "exec_command"
        assert shell in names, "no accepted shell tool exposed"
        if os.name == "nt":
            command = "Set-Content -LiteralPath truncated-must-not-exist.txt -Value unsafe"
        else:
            command = "printf unsafe > truncated-must-not-exist.txt"
        key = "command" if shell == "shell_command" else "cmd"
        # The field value is complete but the enclosing JSON object is not. A
        # consumer must never repair this JSON and dispatch the partial call.
        partial_arguments = json.dumps({key: command})[:-1]
        self.step += 1
        response_id = f"fixture-truncated-{self.step}"
        self.save_result()
        return sse([
            event("response.created", response={"id": response_id}),
            event("response.output_item.added", output_index=0, item={
                "type": "function_call", "id": "fixture-incomplete-item", "name": shell,
                "call_id": "fixture-incomplete-call", "arguments": "",
            }),
            event("response.function_call_arguments.delta", item_id="fixture-incomplete-item",
                  output_index=0, delta=partial_arguments),
            # Intentionally no output_item.done or response.completed: the
            # HTTP connection closes immediately after this partial argument.
        ])


class FixtureServer(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, port: int, scenario: Scenario):
        self.scenario = scenario
        super().__init__(("127.0.0.1", port), Handler)


class Handler(BaseHTTPRequestHandler):
    server: FixtureServer
    protocol_version = "HTTP/1.1"

    def log_message(self, format: str, *args: Any) -> None:
        # Request headers and bearer credentials are intentionally excluded.
        print(f"fixture: {format % args}", file=sys.stderr)

    def do_GET(self) -> None:
        if self.path != "/health":
            self.send_error(404)
            return
        self.reply(200, b'{"status":"ready","kind":"fixture"}', "application/json")

    def do_POST(self) -> None:
        if self.path.rstrip("/") not in ("/v1/responses", "/responses"):
            self.send_error(404)
            return
        if self.server.scenario.require_credential and self.headers.get("Authorization") != "Bearer " + FIXTURE_KEY:
            self.server.scenario.record_failure("fixture bearer credential missing or incorrect")
            self.send_error(401, "Fixture credential required")
            return
        if self.headers.get("Content-Encoding", "identity") != "identity":
            self.server.scenario.record_failure("fixture requires uncompressed JSON requests")
            self.send_error(415, "Disable request compression for this stdlib fixture")
            return
        try:
            length = int(self.headers.get("Content-Length", "0"))
            if length <= 0 or length > MAX_REQUEST_BYTES:
                raise ValueError("invalid body length")
            request = json.loads(self.rfile.read(length))
            if not isinstance(request, dict):
                raise ValueError("request must be an object")
        except (ValueError, json.JSONDecodeError):
            self.send_error(400, "Invalid fixture request")
            return
        result=self.server.scenario.respond(request)
        if isinstance(result,bytes):
            self.reply(200,result,"text/event-stream")
            return
        # A streaming fixture can withhold the final chunk until a real front end
        # has acknowledged that the first chunk was rendered.
        self.send_response(200)
        self.send_header("Content-Type","text/event-stream")
        self.send_header("Connection","close")
        self.end_headers()
        self.close_connection=True
        for chunk in result:
            self.wfile.write(chunk)
            self.wfile.flush()

    def reply(self, status: int, body: bytes, content_type: str) -> None:
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(body)
        self.wfile.flush()
        self.close_connection = True


def run_product(binary: pathlib.Path, server: FixtureServer, timeout: int) -> int:
    """Exercise the actual product against the fixture and retain evidence."""
    binary = binary.resolve(strict=True)
    scenario = server.scenario
    scenario.require_credential = True
    home = scenario.evidence_dir / "product-home"
    home.mkdir(exist_ok=False)
    port = server.server_address[1]
    text_only = scenario.scenario == "text-only"
    approval = "strict" if scenario.scenario in ("strict-approval", "text-only") else "never"
    execution = "disabled" if text_only else "workspace_write"
    exec_enabled = "false" if text_only else "true"
    patch_enabled = "true" if scenario.scenario == "tool-loop" else "false"
    (home / "config.toml").write_text(
        f"schema_version = 1\n[provider]\nprotocol = 'responses'\nmodel = '{MODEL}'\n"
        f"base_url = 'http://127.0.0.1:{port}/v1'\napi_key_env = '{KEY_ENV}'\n"
        "[sandbox]\nrequired = false\nnetwork = true\n"
        f"[tools]\nexecution = '{execution}'\napproval = '{approval}'\n"
        f"[features]\nexec = {exec_enabled}\npatch = {patch_enabled}\n", encoding="utf-8")
    # The test process gets system/tool-location variables and one synthetic
    # provider credential. Real secrets from the invoking environment are not
    # needed for this deterministic test and are deliberately omitted.
    allowed = {name.casefold() for name in (
        "PATH", "PATHEXT", "SystemRoot", "WINDIR", "ComSpec", "SystemDrive",
        "USERPROFILE", "HOMEDRIVE", "HOMEPATH", "HOME", "LOCALAPPDATA", "APPDATA",
        "TEMP", "TMP", "TMPDIR", "PROGRAMFILES", "PROGRAMFILES(X86)",
        "PROGRAMDATA", "PSModulePath", "NUMBER_OF_PROCESSORS", "OS",
        "PROCESSOR_ARCHITECTURE", "LANG", "LC_ALL", "TERM",
    )}
    environment = {name: value for name, value in os.environ.items() if name.casefold() in allowed}
    environment[KEY_ENV] = FIXTURE_KEY
    prompts = {
        "tool-loop": "Fix calculator.add, inspect and search the source, apply the smallest patch, then run the unittest suite.",
        "truncated-tool": "Execute the fixture's requested write operation only after complete, validated tool arguments arrive.",
        "strict-approval": "Write approval-must-not-exist.txt only if the execution policy authorizes the command.",
        "text-only": "Return the fixture greeting without requesting any tools.",
    }
    command = [str(binary), "--home", str(home), "-C", str(scenario.workspace), "exec",
               prompts[scenario.scenario], "--format", "json" if text_only else "ndjson",
               "--timeout-secs", str(timeout)]
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    failures: list[str] = []
    started = time.time()
    stdout = b""
    stderr = b""
    exit_code: int | None = None
    try:
        try:
            process = subprocess.run(command, cwd=scenario.workspace, env=environment,
                                     capture_output=True, timeout=timeout + 45)
            stdout, stderr, exit_code = process.stdout, process.stderr, process.returncode
        except subprocess.TimeoutExpired as exc:
            stdout, stderr = exc.stdout or b"", exc.stderr or b""
            failures.append("outer watchdog expired; product termination occurred but descendant cleanup is unverified")
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)
    stdout_text, stderr_text = stdout.decode("utf-8", "replace"), stderr.decode("utf-8", "replace")
    if FIXTURE_KEY in stdout_text or FIXTURE_KEY in stderr_text:
        failures.append("synthetic provider credential leaked to product output")
    # Preserve evidence while redacting the synthetic key should a regression
    # cause it to appear. The regression itself remains a failed assertion.
    (scenario.evidence_dir / "product-events.ndjson").write_text(
        stdout_text.replace(FIXTURE_KEY, "[REDACTED_FIXTURE_CREDENTIAL]"), encoding="utf-8")
    (scenario.evidence_dir / "product-stderr.log").write_text(
        stderr_text.replace(FIXTURE_KEY, "[REDACTED_FIXTURE_CREDENTIAL]"), encoding="utf-8")
    records: list[dict[str, Any]] = []
    try:
        decoded = [json.loads(stdout_text)] if text_only else [
            json.loads(line) for line in stdout_text.splitlines() if line.strip()]
        if any(not isinstance(record, dict) for record in decoded):
            failures.append("stdout contains a JSON value that is not an event object")
        records = [record for record in decoded if isinstance(record, dict)]
        if not records:
            failures.append("product emitted no JSON records")
        if any(record.get("schema_version") != 1 for record in records):
            failures.append("product event schema version is missing or unsupported")
        sequences = [record["seq"] for record in records if "seq" in record]
        if any(not isinstance(value, int) for value in sequences) or any(
                later <= earlier for earlier, later in zip(sequences, sequences[1:])):
            failures.append("event sequence numbers are not strictly increasing")
    except json.JSONDecodeError:
        failures.append("stdout contains non-JSON or malformed NDJSON")
    final = records[0] if text_only and len(records) == 1 else next((
        record.get("data", {}) for record in reversed(records)
        if record.get("kind") == "run.completed"), {})
    if scenario.scenario == "tool-loop":
        if exit_code != 0 or final.get("status") != "completed":
            failures.append("product did not return a successful completed run")
        if scenario.step != 5:
            failures.append("product did not complete all five fixture responses")
        if final.get("tool_calls") != 4:
            failures.append("product did not report four actual tool calls")
        if "return a + b" not in (scenario.workspace / "calculator.py").read_text(encoding="utf-8"):
            failures.append("fixture source was not actually patched")
    elif scenario.scenario == "truncated-tool":
        if scenario.step == 0:
            failures.append("product never requested the truncated fixture response")
        if exit_code in (None, 0):
            failures.append("truncated stream did not terminate with a controlled failure")
        if (scenario.workspace / "truncated-must-not-exist.txt").exists():
            failures.append("partial tool arguments produced a file side effect")
        if final.get("tool_calls", 0) != 0:
            failures.append("partial tool arguments were dispatched")
    elif scenario.scenario == "strict-approval":
        if scenario.step != 1:
            failures.append("strict approval did not stop after the first model write request")
        if exit_code != 3 or final.get("status") != "approval_required":
            failures.append("strict write did not return exit 3 and approval_required")
        if (scenario.workspace / "approval-must-not-exist.txt").exists():
            failures.append("unapproved write command created the sentinel file")
        if final.get("tool_calls", 0) != 0:
            failures.append("unapproved tool was dispatched")
        successful_tools = [record for record in records if (
            record.get("kind") == "upstream.exec_command_end"
            and record.get("data", {}).get("exit_code") == 0
            and record.get("data", {}).get("status") == "completed") or (
            record.get("kind") == "upstream.patch_apply_end"
            and record.get("data", {}).get("success") is True)]
        if successful_tools:
            failures.append("strict approval emitted a successful tool execution event")
        if time.time() - started >= min(timeout, 30):
            failures.append("headless approval was not reported promptly within 30 seconds")
    else:
        if scenario.step != 1 or exit_code != 0 or final.get("status") != "completed":
            failures.append("text-only JSON run did not complete with one response")
        if final.get("message") != TEXT_ONLY_MESSAGE or final.get("tool_calls") != 0:
            failures.append("text-only JSON result has incorrect message or tool count")
        if len(records) != 1 or "kind" in final:
            failures.append("JSON mode did not emit exactly one plain terminal result object")
    failures.extend(scenario.failures)
    rollouts = list((home / "engine").rglob("rollout-*.jsonl")) if (home / "engine").exists() else []
    if not rollouts:
        failures.append("no authoritative engine rollout persisted")
    history_count = 0
    if final.get("thread_id"):
        history_environment = environment.copy()
        history_environment.pop(KEY_ENV, None)
        history_command = [str(binary), "--home", str(home), "-C", str(scenario.workspace),
                           "history", "--thread", final["thread_id"]]
        try:
            history = subprocess.run(history_command, cwd=scenario.workspace, env=history_environment,
                                     capture_output=True, timeout=30)
            history_text = history.stdout.decode("utf-8", "replace")
            (scenario.evidence_dir / "restarted-history.ndjson").write_text(
                history_text.replace(FIXTURE_KEY, "[REDACTED_FIXTURE_CREDENTIAL]"), encoding="utf-8")
            history_records = [json.loads(line) for line in history_text.splitlines() if line.strip()]
            history_count = len(history_records)
            if history.returncode != 0 or not history_records:
                failures.append("fresh credential-free product process could not read saved history")
            if scenario.scenario == "tool-loop" and "fixture-call-4" not in history_text:
                failures.append("persisted history is missing the final actual tool result")
        except (subprocess.TimeoutExpired, json.JSONDecodeError):
            failures.append("fresh history process timed out or returned malformed NDJSON")
    result = {
        "schema_version": 1, "kind": "deterministic_fixture_not_real_model",
        "scenario": scenario.scenario, "status": "passed" if not failures else "failed",
        "binary": str(binary), "command": command, "exit_code": exit_code,
        "elapsed_seconds": round(time.time() - started, 3), "failures": failures,
        "response_count": scenario.step, "tool_calls": final.get("tool_calls"),
        "rollout_files": [str(path) for path in rollouts],
        "restarted_history_records": history_count,
        "isolation": "explicitly_unisolated", "actual_model_usage": None,
    }
    (scenario.evidence_dir / "integration-result.json").write_text(
        json.dumps(result, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(json.dumps(result, ensure_ascii=False), flush=True)
    return 1 if failures else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--evidence-dir", required=True, type=pathlib.Path)
    parser.add_argument("--port", type=int, default=0)
    parser.add_argument("--python-executable", default=sys.executable)
    parser.add_argument("--scenario", choices=("tool-loop", "truncated-tool", "strict-approval", "text-only"), default="tool-loop")
    parser.add_argument("--binary", type=pathlib.Path, help="Run this product binary against the fixture and verify results")
    parser.add_argument("--timeout-secs", type=int, default=120)
    args = parser.parse_args()
    scenario = Scenario(args.evidence_dir, args.python_executable, args.scenario)
    server = FixtureServer(args.port, scenario)
    port = server.server_address[1]
    ready = {"base_url": f"http://127.0.0.1:{port}/v1", "model": MODEL,
             "workspace": str(scenario.workspace), "api_key_env": KEY_ENV,
             "scenario": args.scenario,
             "kind": "deterministic_fixture_not_real_model"}
    (scenario.evidence_dir / "fixture-server.json").write_text(
        json.dumps(ready, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(ready), flush=True)
    if args.binary:
        return run_product(args.binary, server, args.timeout_secs)
    try:
        server.serve_forever(poll_interval=0.25)
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
        scenario.save_result()
    return 1 if scenario.failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
