"""Non-sensitive randomized browser screenshots sent only to loopback llama.cpp."""
from pathlib import Path
import subprocess, sys, json, re, secrets
import local_model as lm

def options(p):
    p.add_argument("--projector",type=Path,required=True)
    p.add_argument("--browser",type=Path,default=Path("C:/Program Files/Google/Chrome/Application/chrome.exe"))

def run(args):
    if any(args.output.iterdir()):raise ValueError("use an empty output")
    args.projector=args.projector.resolve(strict=True)
    args.extra=["--mmproj",str(args.projector),*(args.extra or [])]
    rows=[]
    with lm.local(args) as url:
        for index,(color,css) in enumerate([("blue","#0059ff"),("red","#f5120c"),("green","#05ab28")]):
            number=str(1000+secrets.randbelow(9000))
            path=args.output/str(index)
            project=path/"project"
            project.mkdir(parents=True)
            lm.config(path/"home",url,write=False,stream=not args.no_stream)
            cfg=path/"home/config.toml"
            cfg.write_text(cfg.read_text().replace("[provider]","[provider]\nimages=true"),encoding="utf8")
            subprocess.run(["node",str(Path(__file__).with_name("vision.cjs")),project,args.browser,number,css],timeout=90,check=True,env=lm.environment())
            prompt="Look at the attached screenshot. Reply with the four digits of the build number followed by the color of the circle in English. No other words."
            turn=lm.invoke(args.binary,path,"exec",prompt,"--image","screen.png",only_tools=["read_file"])
            answer=turn.get("message") or ""
            check=dict(complete=turn["status"]=="completed",no_tools=turn["tools"]==[],number=re.findall(r"\d+",answer)==[number],color=re.findall("red|blue|green",answer.lower())==[color])
            row=dict(check=check,passed=all(check.values()),expected=[number,color],prompt=prompt,input_sha=lm.sha(project/"screen.png"),result=turn)
            print(index,check,turn.get("error"),answer[:90],flush=True)
            rows.append(row)
            lm.save(args.output/"vision.json",{"rows":rows,"passed":sum(r["passed"] for r in rows),"projector":lm.sha(args.projector)})
    return int(not all(r["passed"] for r in rows))
if __name__=="__main__":sys.exit(run(lm.parse(options)))
