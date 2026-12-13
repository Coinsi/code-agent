"""Public examples for the local task suite. Only this module is used by the
verification integration. No case definition or private check is imported.
All proposed Python code executes in a separate offline container.
"""
import argparse,hashlib,json,re,subprocess,sys,uuid
from pathlib import Path
if sys.flags.isolated:sys.path.insert(0,str(Path(__file__).resolve().parent))
from bounded_output import bounded

# Small demonstrations of the public task requirements. A green example
# does not replace independent grading on different inputs.
EXAMPLES={
 "last-page":"assert app.page_count(17, 4)==5, 'partial last page should count'",
 "fresh-lists":"app.record('jam'); assert app.record('tea')==['tea'], 'calls must use separate defaults'",
 "half-open":"assert not app.overlaps((7,10),(8,8)), 'empty interval inside another must not overlap'\nassert not app.overlaps((4,7),(7,8)), 'touching boundaries do not overlap'\nassert not app.overlaps((8,4),(2,10)), 'reversed input should be treated as empty'",
 "move-zero":"v=[0,5,9]; assert app.stable(v)==[5,9,0] and v==[0,5,9], 'preserve original list'",
 "null-fallback":"assert app.setting({'k':None},'k',17)==17, 'explicit None must use the fallback'\nassert app.setting({'k':False},'k',17) is False, 'False is a real setting'",
 "csv-escaping":r"""v=app.row(['a,a','x'])
assert v.endswith('\n') and v.count('\n')==1 and '\r' not in v, 'expected exactly one LF terminator and no CR, got %r'%v
assert v.startswith('"a,a",'), 'embedded comma must be quoted'""",
 "median":"assert app.median([20,4])==12 and app.median([]) is None, 'average the middle pair and support empty list'",
 "query-string":"""import urllib.parse as u
out=app.make_url('https://test.invalid/data?sort=a#table','X+Y Z')
p=u.urlsplit(out)
assert p.fragment=='table' and u.parse_qsl(p.query)==[('sort','a'),('q','X+Y Z')], 'malformed URL, q must be before the fragment and encoded exactly once: '+out""",
 "round-price":"assert app.cost('9.995')=='10.00', '请保留两位小数并按 ROUND_HALF_UP 进位'",
 "group-orders":"assert app.group([{'sku':'Q'},{'sku':'Q','qty':2},{'sku':''}])=={'Q':3}, '同一个 sku 需要累加并忽略空 sku'",
 "dedup-key":"assert app.tags(['FOO  ',' foo','BaR'])==['FOO','BaR'], '保留首次出现的拼写和顺序'",
 "unicode-count":r"""out=app.width('中文z\u0308')
assert out==5, '中文各占两列，组合符不占列，实际总宽度 %r'%out""",
 "stream-chunks":"""it=iter([7,8,9,10])
parts=app.chunks(it,3)
assert next(parts)==[7,8,9] and list(parts)==[[10]], 'expected lazy iterator of lists'""",
 "iso-week":"""from datetime import date
v=app.week_id(date(2016,1,2))
assert v=='2015-W53', 'expected ISO week year 2015-W53, got %r'%v""",
 "matrix-flat":"assert app.flatten(iter([iter([7]),iter([4,5])]))==[7,4,5], 'support generators'",
 "version-flag":"assert app.run(['--version'])=='rain 2.4.3' and app.run(['-v'])=='rain', 'check --version handling'",
 "new-module":"import geom\nassert geom.area(6,9)==54 and app.quote(6,9)==162, 'new module needs to preserve the old API'",
 "config-loader":"assert app.limit({'page_size':False})==25 and app.limit({'page_size':3})==3, 'booleans must use the fallback'",
 "dispatch":"assert app.apply('*',6,9)==54 and app.apply('+',6,9)==15, 'keep both operations'",
 "cache-upgrade":"assert app.get('example')==('example',60), 'preserve expiry when changing call signature'",
 "codec-upgrade":"""assert app.wire({'id':7})=='{"id":7}', 'compact output must be a string, not bytes'""",
 "discount-boundary":"assert app.ship(58,False)==0 and app.ship(21,True)==0 and app.ship(48,False)==6, 'free cutoffs for regular and member prices differ'",
 "parse-port":"assert all(app.port(v) is None for v in ('+37','8_8','７')), 'reject signs, underscores and non-ASCII decimal digits'\nassert app.port(' 3306 ')==3306, 'accept surrounding spaces'",
 "collaborator-comment":"assert app.total([5,None,1])==6, 'ignore None elements'",
 "collaborator-method":"assert app.label(123)=='123' and app.label(' e ')=='e', 'convert and strip'",
}

DRIVER=r"""
import json,sys,os
data=json.load(sys.stdin)
os.chdir('/tmp')
for name,text in data['files'].items():
    if not name.isidentifier() and not (name.endswith('.py') and name[:-3].isidentifier()):
        raise ValueError('not a source file')
    open(name,'wb').write(text.encode('utf8'))
sys.path.insert(0,'/tmp')
exec(compile('import app\n'+data['checks'],'examples.py','exec'),{})
print('EXAMPLES_PASS')
"""

def configure(home,case,image):
    if not re.fullmatch("sha256:[0-9a-f]{64}",image):raise ValueError("pin the Python image by sha256")
    import shutil
    docker=Path(shutil.which("docker")).resolve(strict=True)
    if not docker.is_absolute():raise ValueError("missing Docker CLI")
    script=Path(__file__).resolve()
    args=["-I","-B","-S",str(script),"--case",case.key,"--image",image,"--docker",str(docker),
        "--sources",*sorted(name for name in {*case.files,*case.allow} if name.endswith(".py"))]
    (home/"checks.json").write_text(json.dumps({"examples":{"kind":"test","integration":"examples","repeatable":True,"timeout_secs":35}}))
    (home/"integrations.json").write_text(json.dumps({"examples":{"command":sys.executable,"args":args}}))
    return hashlib.sha256(script.read_bytes()).hexdigest()

def run(a):
    if not re.fullmatch("sha256:[0-9a-f]{64}",a.image) or not Path(a.docker).is_absolute():raise ValueError("invalid sandbox")
    files={}
    for name in a.sources:
        if not re.fullmatch(r"[A-Za-z_]\w*\.py",name) or not Path(name).is_file():
            print("Missing source file",name);return 1
        path=Path(name)
        if path.is_symlink() or path.resolve(strict=True).parent!=Path.cwd().resolve() or path.stat().st_size>262144:raise ValueError("invalid file")
        files[name]=path.read_bytes().decode("utf-8-sig")
    data=json.dumps({"files":files,"checks":EXAMPLES[a.case]}).encode("utf8")
    name="codeagent-public-"+uuid.uuid4().hex
    cmd=[a.docker,"run","--pull=never","--name",name,"--rm","--init","-i","--read-only","--network","none","--cap-drop","ALL","--security-opt","no-new-privileges",
         "--user","65534:65534","--memory","192m","--pids-limit","16","--cpus","1","--ulimit","cpu=3:5","--ulimit","fsize=262144:262144",
         "--tmpfs","/tmp:rw,noexec,nosuid,nodev,size=4m,mode=1777","--log-driver=none",a.image,"python","-I","-S","-B","-c",DRIVER]
    try:
        # Bounded Docker output is collected independently from the hidden grader.
        resp=bounded(cmd,data=data,timeout=20,cwd=Path(__file__).resolve().parent)
    except subprocess.TimeoutExpired:
        subprocess.run([a.docker,"stop","-t","1",name],timeout=10,capture_output=True,cwd=Path(__file__).resolve().parent)
        print("example run exceeded 20s");return 1
    if resp.returncode in (125,126,127):
        print("public_test_environment_unavailable",resp.returncode)
        return 2
    if resp.returncode==0 and resp.stdout.strip().endswith(b"EXAMPLES_PASS"):
        print("EXAMPLES_PASS");return 0
    output=resp.stderr[-1100:].decode("utf8","replace")
    msg="Public regression example failed\n"+EXAMPLES[a.case]+"\n"+"\n".join(x for x in output.splitlines() if not x.startswith('  File "<string>'))
    sys.stdout.buffer.write(msg[:1800].encode("utf8"))
    return 1
if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--image",required=True)
    p.add_argument("--docker",required=True)
    p.add_argument("--case",choices=list(EXAMPLES),required=True)
    p.add_argument("--sources",nargs="+",required=True)
    raise SystemExit(run(p.parse_args()))
