"""End-to-end retrieval comparison on the same files and synthetic speech probes.

No model downloads, user prompts, network model calls or global settings changes.
The corpus is authored, balanced by query group, and is not a general benchmark.
Each named case has exactly one intended file. Retain all misses and timings.
"""
import argparse
import hashlib
import json
import math
import os
import re
import site
import statistics
import subprocess
import sys
import threading
import time
from pathlib import Path

import psutil


# Keep queries separate from filenames and paragraphs. Topics intentionally overlap.
PAGES = [
    "The overnight backup encrypts database snapshots. The operator can restore any snapshot from the past seven days.",
    "Use the keyboard shortcut Control plus Enter to submit a chat message. Shift plus Enter inserts another line.",
    "A browser may reuse an expired stylesheet. Clear the page cache and reload to see the new colours.",
    "To reset a forgotten password, choose account recovery. A temporary login link will arrive by email.",
    "Calendar alerts are dispatched according to the local time zone, including daylight saving changes.",
    "Workers queue background jobs in order. A long-running task can be cancelled from the activity panel.",
    "出差时可以预订高铁票。行程变动后，订单页可以退票或改签。",
    "报销差旅费需要上传车票的电子发票和酒店收据，提交后由主管审批。",
    "编辑器默认每隔三十秒自动保存草稿，意外退出后重新打开即可恢复未提交的文字。",
    "上传照片之前系统会移除图片里的拍摄位置和其他隐私信息。",
    "给会议录音添加字幕时，先选择音频文件，再选择说话人使用的语言。",
    "查询好友的在线状态需要双方同意共享活动信息，可在隐私设置里关闭。",
    "The deployment check compares the running service revision with a signed release tag and refuses older builds.",
    "Compression reduces the active conversation size. The original transcript stays on disk for later review.",
    "A plugin release is verified against its archive digest. An integrity error disables installation.",
    "图书馆每周三闭馆维护，读者可以在网站上续借图书。",
    "启用远程控制需要使用手机扫描一次性二维码，连接授权会自动过期。",
    "当库存低于安全数量时，仓库管理系统自动生成采购订单。",
    "def refresh_session_token(identity, expires_at):  # renew before expiry",
    "pub fn rollback_pending_migration(db: &mut Storage) -> Result<()>",
    "class DocumentChangeObserver implements TextListener {}",
    "const MAX_STREAM_RETRIES = 3; // retry a dropped connection",
    "fn updateCacheEntry(key, payload) { cache[key] = payload; }",
    "def cancel_background_job(task_id):  # notify the worker",
]
CASES = {
    "cross_language": [
        (0, "怎么还原上周的数据库备份"),
        (1, "用什么快捷键发送聊天消息"),
        (2, "为什么网页仍然显示旧的样式"),
        (3, "忘记密码了怎么登录"),
        (4, "日历提醒是否考虑夏令时"),
        (5, "后台任务如何停止运行"),
        (6, "How can I exchange my train ticket?"),
        (7, "Where can I submit hotel receipts for reimbursement?"),
        (8, "Recover an unsaved draft after a crash"),
        (9, "Remove GPS data from uploaded photos"),
        (10, "How do I transcribe recorded meetings?"),
        (11, "Hide my online status from friends"),
    ],
    "paraphrase": [
        (12, "prevent downgrading a deployed server"),
        (13, "keep the full chat log while shortening context"),
        (14, "reject corrupt extension packages"),
        (15, "借的书快到期了，怎么延期"),
        (16, "手机如何连接电脑远程操作"),
        (17, "货物快卖完了如何补货"),
    ],
    "identifier_words": [
        (18, "session token refresh"),
        (19, "rollback migration"),
        (20, "document change observer"),
        (21, "stream retries"),
        (22, "update cache entry"),
        (23, "cancel job"),
    ],
    "literal": [
        (18, "refresh_session_token"),
        (19, "rollback_pending_migration"),
        (20, "DocumentChangeObserver"),
        (21, "MAX_STREAM_RETRIES"),
        (22, "updateCacheEntry"),
        (23, "cancel_background_job"),
    ],
}
SPEECH = [
    "Please review the project files. Run the tests and report the results.",
    "Create a new branch and fix the broken build.",
    "Show me the last three changes to this file.",
    "Do not delete my original notes.",
    "Rename the variable and update the documentation.",
    "Compare the response time before and after the change.",
]


def words(text):
    return re.findall(r"[a-z0-9]+", text.lower())


def distance(left, right):
    row = list(range(len(right) + 1))
    for i, x in enumerate(left, 1):
        new = [i]
        for j, y in enumerate(right, 1):
            new.append(min(row[j] + 1, new[-1] + 1, row[j - 1] + int(x != y)))
        row = new
    return row[-1]


def percentiles(values):
    return {
        "median": round(statistics.median(values), 3),
        "p95": round(sorted(values)[math.ceil(len(values) * .95) - 1], 3),
        "max": round(max(values), 3),
    }


def metrics(rows):
    ranks = [r["rank"] for r in rows]
    return {
        "count": len(rows),
        "hits_1": ranks.count(1),
        "hits_3": sum(0 < x <= 3 for x in ranks),
        "mrr": round(sum(1 / r for r in ranks if r) / len(rows), 5),
        "wall_ms": percentiles([r["wall_ms"] for r in rows]),
        "sampled_rss_mib": percentiles([r["rss_mib"] for r in rows]),
    }

def run(command, env):
    started = time.perf_counter()
    stopped = threading.Event()
    rss = [0]
    with subprocess.Popen(command, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as process:
        def monitor():
            while not stopped.is_set():
                try:
                    parent = psutil.Process(process.pid)
                    resident = 0
                    for node in [parent, *parent.children(recursive=True)]:
                        try:
                            resident += node.memory_info().rss
                        except psutil.Error:
                            pass
                    rss[0] = max(rss[0], resident)
                except psutil.NoSuchProcess:
                    return
                except psutil.AccessDenied:
                    pass
                stopped.wait(.015)
        thread = threading.Thread(target=monitor)
        thread.start()
        try:
            out, err = process.communicate(timeout=240)
            elapsed = time.perf_counter() - started
        except subprocess.TimeoutExpired:
            process.kill()
            process.communicate()
            raise
        finally:
            stopped.set()
            thread.join(timeout=5)
        if process.returncode:
            raise RuntimeError(err[:512].decode(errors="replace"))
    return json.loads(out), {"wall_ms": round(elapsed * 1000, 2), "rss_mib": round(rss[0] / 2 ** 20, 2)}


def synthesize(path, sentences):
    if os.name != "nt":
        raise RuntimeError("Supply a previously generated WAV fixture directory with --audio")
    source = {
        "directory": str(path),
        "sentences": sentences
    }
    script = """
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Speech
$data = [Console]::In.ReadToEnd() | ConvertFrom-Json
$voice = New-Object System.Speech.Synthesis.SpeechSynthesizer
try {
    $voice.SelectVoiceByHints([System.Speech.Synthesis.VoiceGender]::Female, [System.Speech.Synthesis.VoiceAge]::Adult, 0, [System.Globalization.CultureInfo]::GetCultureInfo('en-US'))
    Write-Output $voice.Voice.Name
    $index = 0
    foreach ($sentence in $data.sentences) {
        $voice.Rate = ($index % 3) - 1
        $voice.SetOutputToWaveFile((Join-Path $data.directory "voice-$index.wav"))
        $voice.Speak($sentence)
        $voice.SetOutputToNull()
        $index++
    }
} finally { $voice.Dispose() }
"""
    return subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", script],
                          capture_output=True, input=json.dumps(source).encode("ascii"), timeout=90,
                          check=True).stdout.decode().strip()


def main(a):
    output = a.evidence.resolve()
    output.mkdir(parents=True, exist_ok=False)
    home, project = output / "home", output / "project"
    home.mkdir()
    project.mkdir()
    env = {k: v for k, v in os.environ.items() if not k.upper().endswith(("_KEY", "TOKEN", "SECRET"))}
    cmd = [a.binary.resolve(strict=True), "--home", home, "-C", project]
    data = {"binary": hashlib.sha256(cmd[0].read_bytes()).hexdigest(), "hosted_model_calls": 0,
            "workload": "authored one relevant file per query, one CLI process per search",
            "corpus_sha256": hashlib.sha256(json.dumps([CASES, PAGES], sort_keys=True).encode()).hexdigest(),
            "memory": "sampled sum of RSS for process tree at ~15ms, shared pages may be counted twice",
            "runs": [], "retrieval": {}, "speech": []}

    def save():
        (output / "retrieval.json").write_text(json.dumps(data, ensure_ascii=False, indent=2), encoding="utf8")

    config = {"python": sys.executable}
    if a.user_packages:
        config["packages"] = site.getusersitepackages()
    registry = {"documents": dict(config, directory=str(a.embedding.resolve(strict=True)), kind="embedding", cache=True)}
    if a.speech:
        registry["dictation"] = dict(config, directory=str(a.speech.resolve(strict=True)), kind="speech")
    (home / "models.json").write_text(json.dumps(registry), encoding="utf8")
    (home / "config.toml").write_text('[tools]\nexecution="workspace_write"\napproval="strict"\n[sandbox]\nrequired=false\nnetwork=true\n[features]\nexec=true\n', encoding="utf8")
    paths = [f"page-{i:02d}.md" for i in range(len(PAGES))]
    for path, text in zip(paths, PAGES, strict=True):
        (project / path).write_bytes(text.encode("utf8"))
    for category, cases in CASES.items():
        for expected, query in cases:
            for method, args in [("terms", ["search", query]),
                                 ("local", ["local-search", "documents", query, *paths])]:
                response, timing = run([*cmd, *args, "--limit", "20"], env)
                names = [item["path"] for item in response["results"]]
                for item in response["results"]:
                    assert item["path"] in paths and item["sha256"] == hashlib.sha256((project / item["path"]).read_bytes()).hexdigest()
                rank = names.index(paths[expected]) + 1 if paths[expected] in names else 0
                if method == "local":
                    assert response["remote"] is False and response["files"] == len(paths)
                    assert response["cached_passages"] == (0 if "embedding_sha256" not in data else len(paths))
                    data["embedding_sha256"] = response["model_sha256"]
                data["runs"].append({"method": method, "group": category, "expected": paths[expected],
                                    "query": query, "rank": rank, "top3": names[:3],
                                    "cached": response.get("cached_passages"), **timing})
                save()
        print("DONE", category, flush=True)
    for method in ["terms", "local"]:
        rows = [r for r in data["runs"] if r["method"] == method]
        data["retrieval"][method] = {"all": metrics(rows),
            **{group: metrics([r for r in rows if r["group"] == group]) for group in CASES}}
    print(json.dumps({k: v["all"] for k, v in data["retrieval"].items()}), flush=True)
    cache = list(home.rglob("vectors/documents.json"))
    assert len(cache) == 1
    data["vector_cache_bytes"] = cache[0].stat().st_size
    assert run([*cmd, "clear-vectors", "documents"], env)[0]["cleared"] and not cache[0].exists()
    save()
    if a.speech:
        data["voice"] = "supplied synthetic fixtures" if a.audio else synthesize(project, SPEECH)
        for index, expected in enumerate(SPEECH):
            name = f"voice-{index}.wav"
            path = project / name
            if a.audio:
                path.write_bytes((a.audio / name).read_bytes())
            digest = hashlib.sha256(path.read_bytes()).hexdigest()
            response, timing = run([*cmd, "transcribe", "dictation", name, "--language", "en",
                                    "--expected-sha256", digest], env)
            assert response["remote"] is False and response["language"] == "en"
            data["speech_sha256"] = response["model_sha256"]
            ref, hyp = words(expected), words(response["text"])
            data["speech"].append({"expected": expected, "actual": response["text"],
                                   "seconds": response["duration"], "input_sha256": digest,
                                   "words": len(ref), "errors": distance(ref, hyp), **timing})
            save()
        items = data["speech"]
        data["speech_metrics"] = {
            "count": len(items),
            "exact_normalized": sum(row["errors"] == 0 for row in items),
            "word_error_rate": round(sum(row["errors"] for row in items) / sum(row["words"] for row in items), 5),
            "wall_ms": percentiles([r["wall_ms"] for r in items]),
            "sampled_rss_mib": percentiles([r["rss_mib"] for r in items]),
        }
        print(json.dumps(data["speech_metrics"]), flush=True)
    data["complete"] = True
    save()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ["binary", "evidence", "embedding", "speech", "audio"]:
        parser.add_argument("--" + name, type=Path, required=name not in ("speech", "audio"))
    parser.add_argument("--user-packages", action="store_true")
    main(parser.parse_args())
