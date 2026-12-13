"""Repeatable local coding-task comparison. Provider choices are scripted for this dataset."""
import argparse
import hashlib
import json
import platform
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
TASKS = {"tool-loop": {"expected_calls":4,"expected_status":"completed","contract":"repair and run three calculator assertions"},
         "truncated-tool": {"expected_calls":0,"expected_status":"failed","contract":"reject incomplete arguments and preserve workspace"},
         "strict-approval": {"expected_calls":0,"expected_status":"approval_required","contract":"require operator decision before workspace write"},
         "text-only":{"expected_calls":0,"expected_status":"completed","contract":"complete and reopen the persisted transcript"}}


def main():
    cli=argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--binary",type=Path,required=True)
    cli.add_argument("--output",type=Path,required=True)
    cli.add_argument("--reference",type=Path,help="summary from another run of this dataset")
    cli.add_argument("--timeout-secs",type=int,default=90)
    args=cli.parse_args()
    if not 5<=args.timeout_secs<=600:cli.error("timeout must be 5..600 seconds")
    out=args.output.resolve()
    out.mkdir(parents=True,exist_ok=True)
    if any(out.iterdir()):cli.error("choose an empty output directory")
    binary=args.binary.resolve(strict=True)
    fingerprint=hashlib.sha256((HERE/"test-fixture.py").read_bytes()+json.dumps(TASKS,sort_keys=True).encode()).hexdigest()
    reference=json.loads(args.reference.read_bytes()) if args.reference else None
    if reference and (reference.get("dataset_sha256")!=fingerprint or reference.get("timeout_secs")!=args.timeout_secs):
        cli.error("reference dataset or budgets differ")
    summary={"schema":1,"dataset_sha256":fingerprint,"binary_sha256":hashlib.sha256(binary.read_bytes()).hexdigest(),
             "provider":"loopback scripted Responses","real_model_calls":0,"model_quality":None,
             "platform":platform.platform(),"python":platform.python_version(),"timeout_secs":args.timeout_secs,"cases":{}}
    for name,contract in TASKS.items():
        dest=out/name
        proc=subprocess.run([sys.executable,HERE/"test-fixture.py","--binary",binary,"--scenario",name,"--evidence-dir",dest,"--timeout-secs",str(args.timeout_secs)],
                            capture_output=True,timeout=args.timeout_secs+60)
        report=dest/"integration-result.json"
        data=json.loads(report.read_bytes()) if report.is_file() else {}
        passed=proc.returncode==0 and data.get("status")=="passed"
        row={**contract,"passed":passed,"seconds":data.get("elapsed_seconds"),"observed_calls":data.get("tool_calls"),
             "evidence":str(report.relative_to(out)),"failures":data.get("failures",[(proc.stdout+proc.stderr)[-2000:].decode(errors="replace")])}
        if reference:
            previous=reference["cases"].get(name,{})
            row["comparison"]={"previous_passed":previous.get("passed"),"elapsed_delta_secs":round(row["seconds"]-previous["seconds"],3) if isinstance(row["seconds"],(int,float)) and isinstance(previous.get("seconds"),(int,float)) else None}
        summary["cases"][name]=row
        (out/"summary.json").write_text(json.dumps(summary,ensure_ascii=False,indent=2)+"\n",encoding="utf8")
        print(name,passed,flush=True)
    return int(not all(r["passed"] for r in summary["cases"].values()))


if __name__=="__main__":raise SystemExit(main())
