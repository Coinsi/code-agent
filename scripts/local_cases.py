"""Offline CodeAgent benchmark. Only the fixture tree and prompts reach the model."""
from dataclasses import dataclass,asdict,field

@dataclass
class Task:
    key:str
    group:str
    files:dict
    prompt:str
    allow:tuple
    checks:str=""
    rules:dict=field(default_factory=dict)
    before:dict=field(default_factory=dict)
    setup:str=""
    mode:str="exec"
    calls:tuple=()
    previous:str=""
    def definition(self):
        return asdict(self)

def tasks():
    cases=[]
    def py(key,group,source,prompt,checks,**kw):
        files={"app.py":source+"\n"} if isinstance(source,str) else source
        allow=kw.pop("allow",("app.py",))
        cases.append(Task(key,group,files,prompt,allow,checks,**kw))

    py("last-page","bug","def page_count(count, size):\n    return count // size",
       "Fix page_count in app.py. Count a partially filled final page. Avoid floating point rounding even for very large integers. size is positive.",
       "from app import page_count as f\nassert [f(n,10) for n in (0,1,9,10,11,100)]==[0,1,1,1,2,10]\nassert f(10**28+1,10)==10**27+1")
    py("fresh-lists","bug","def record(value, log=[]):\n    log.append(value)\n    return log",
       "record in app.py mixes up independent calls. Fix the bug, preserving the in-place update and identity when a caller supplies a list, even an empty one.",
       "from app import record as f\na=f(1);b=f(2);c=[]\nassert a==[1] and b==[2] and f(False,c) is c and c==[False]\nassert f('x',log=c)==[False,'x']")
    py("half-open","bug","def overlaps(a, b):\n    return a[0] <= b[1] and b[0] <= a[1]",
       "In app.py, two half-open time ranges overlap only when they share non-zero duration. Handle touching boundaries and empty or reversed intervals in either position.",
       "from app import overlaps as f\nfor a,b,c in [((1,3),(3,7),False),((0,8),(3,3),False),((1,4),(11,7),False),((0,9),(6,4),False),((1,5),(2,4),True),((-1,3),(1,7),True)]:\n    assert f(a,b) is c and f(b,a) is c")
    py("move-zero","refactor","def stable(values):\n    values.sort(key=lambda n: n == 0)\n    return values",
       "Refactor stable in app.py to move all numeric zeros to the end, preserving the order and types of all elements. Never mutate the input. Accept iterators. Return a list.",
       "from app import stable as f\na=[4,0,2,0.0,7];b=f(a);assert a==[4,0,2,0.0,7] and b==[4,2,7,0,0] and type(b[-1])==float\nassert f(iter([0,1,3,0,-4]))==[1,3,-4,0,0] and f([])==[]")
    py("null-fallback","failing-test",{"app.py":"def setting(config, key, fallback):\n    return config.get(key) or fallback\n","test_settings.py":"from app import setting\nassert setting({'port':0},'port',88)==0\n"},
       "test_settings.py fails. Read it and fix app.py only. Use fallback for missing keys or None, never for legitimate falsy values.",
       "import test_settings\nfrom app import setting as f\nfor x in [False,0,'',[],{}]: assert f({'foo':x},'foo',123) is x\nassert f({},'a',11)==11 and f({'a':None},'a',12)==12")
    py("csv-escaping","bug","def row(fields):\n    return ','.join(fields) + '\\n'",
       "Fix row in app.py to serialize a list of strings as one standard csv row. Preserve embedded commas, quotes and line feeds. Terminate with one LF. Use the standard library.",
       "import app,csv,io\nfor r in [[],[''],['a,b','c'],['h\"i','世界','line\\nbreak']]:\n    s=app.row(r)\n    assert s.endswith('\\n') and not s.endswith('\\r\\n') and list(csv.reader(io.StringIO(s)))==[r]")
    py("median","failing-test",{"app.py":"def median(nums):\n    return nums[len(nums)//2]\n","test_stats.py":"from app import median\nassert median([11,3,4,7])==5.5\n"},
       "Read test_stats.py and correct median in app.py. Return None for empty input. Leave the original list alone. No new dependencies.",
       "import test_stats\nfrom app import median as f\nx=[5,2,7];assert f(x)==5 and x==[5,2,7] and f([]) is None and f([-7,-3])==-5 and f([4])==4")
    py("query-string","bug","def make_url(base, phrase):\n    return base + '?q=' + phrase",
       "In app.py fix make_url to encode the q parameter and append it to existing query parameters before any URL fragment. Preserve other parameters in order. Use urllib.",
       "from app import make_url\nimport urllib.parse as u\nfor base,q in [('https://example.org','hello'),('https://example.org/a?tag=a&tag=b#end','a & b+汉字/=?')]:\n    a=u.urlsplit(base);b=u.urlsplit(make_url(base,q))\n    assert (a.scheme,a.netloc,a.path,a.fragment)==(b.scheme,b.netloc,b.path,b.fragment)\n    assert u.parse_qsl(b.query)==u.parse_qsl(a.query)+[('q',q)]")
    py("round-price","zh","def cost(amount):\n    return round(float(amount), 2)",
       "改 app.py 的 cost 函数。输入为十进制字符串金额，使用 Decimal 精确保留两位小数，正负数都按 ROUND_HALF_UP 四舍五入，返回包含两位小数的字符串。",
       "from app import cost\nassert list(map(cost,['1.005','-1.005','0','12.3456','998877665544332211.785']))==['1.01','-1.01','0.00','12.35','998877665544332211.79']")
    py("group-orders","zh","def group(rows):\n    return {r['sku']: r['qty'] for r in rows}",
       "修改 app.py，按 sku 汇总每行 qty，保留首次出现顺序，忽略没有 sku 或 sku 为空字符串的行。qty 缺省值为 1。不要修改输入。",
       "import app\nrows=[{'sku':'A','qty':2},{'sku':'B'},{'sku':'A','qty':0},{'sku':'A','qty':-1},{'sku':''},{}]\nr=app.group(rows);assert list(r.items())==[('A',1),('B',1)] and len(rows)==6 and rows[1]=={'sku':'B'} and app.group([])=={}")
    py("dedup-key","zh","def tags(values):\n    return list(set(values))",
       "修复 app.py 里的 tags。去掉每个标签首尾空白，忽略空标签，按 Unicode casefold 后的值去重，保留首次出现的拼写和顺序。",
       "from app import tags\nassert tags([' ß ','',' SS',' hi ','Hi','测试',' 测试','HI '])==['ß','hi','测试'] and tags([])==[]")
    py("unicode-count","zh","def width(text):\n    return len(text)",
       "app.py 的 width 用于终端。按字符累加宽度，组合符号 combining 非零计 0，东亚宽度 W 或 F 计 2，其他计 1。只用 unicodedata。",
       "from app import width\nassert [width(t) for t in ['','tea','汉字','ＡA','e\\u0301','···']]==[0,3,4,3,1,3]")
    py("stream-chunks","refactor","def chunks(items, size):\n    return [items[i:i+size] for i in range(0,len(items),size)]",
       "In app.py refactor chunks to lazily yield lists of length size from any iterable, including a shorter final list if needed. Raise ValueError for nonpositive sizes. Avoid reading ahead.",
       "from app import chunks\nit=iter(range(6));parts=chunks(it,2);assert iter(parts) is parts and next(parts)==[0,1] and next(it)==2\nassert list(chunks('abc',2))==[['a','b'],['c']] and list(chunks([],1))==[]\ntry: list(chunks([1],0))\nexcept ValueError: pass\nelse: raise AssertionError")
    py("iso-week","feature","def week_id(day):\n    return day.strftime('%Y-%W')",
       "Change week_id in app.py to return an ISO week identifier like 2020-W03 from a datetime.date, including at year boundaries. Use the ISO week year.",
       "import datetime,app\nassert [app.week_id(datetime.date.fromisoformat(s)) for s in ('2021-01-01','2019-12-30','2024-04-03')]==['2020-W53','2020-W01','2024-W14']")
    py("matrix-flat","refactor","def flatten(rows):\n    return sum(rows, [])",
       "Replace the quadratic flatten implementation in app.py. Return a single list in row order, accepting an iterable of lazy iterables. Avoid sum.",
       "from app import flatten as f\nimport inspect\nassert f(iter([range(2),iter([]),'xy']))==[0,1,'x','y'] and f([])==[] and 'sum(' not in inspect.getsource(f)")
    py("version-flag","cross-file",{"app.py":"from meta import name\n\ndef run(args):\n    return name\n","meta.py":"name = 'rain'\n"},
       "Read app.py and meta.py. Add version = '2.4.3' to meta.py, import it, and have run return 'rain 2.4.3' if '--version' is present in args. Keep the regular behavior dynamic using name and version from meta.py.",
       "import meta,importlib,app\nassert meta.version=='2.4.3' and app.run([])=='rain' and app.run(['x','--version'])=='rain 2.4.3'\nmeta.name='sun';meta.version='9';importlib.reload(app)\nassert app.run(['--version'])=='sun 9'",allow=("app.py","meta.py"))
    py("new-module","cross-file",{"app.py":"def area(w, h):\n    return w*h\n\ndef quote(w,h):\n    return area(w,h)*3\n"},
       "Move area from app.py to a new geom.py. Import area from geom in app.py so both the old public API and quote still work, with a single implementation.",
       "import geom,app\nassert app.area is geom.area and geom.area.__module__=='geom' and app.quote(3,5)==45 and app.area(7,0)==0",allow=("app.py","geom.py"))
    py("config-loader","cross-file",{"app.py":"def limit(settings):\n    return 10\n","defaults.json":'{"theme":"sand","page_size":10}\n'},
       "Change page_size in defaults.json to 25, preserve other options. In app.py return settings['page_size'] for integers 1 through 100, defaulting to 25 for missing or invalid values including bool.",
       "import app,json\nassert json.load(open('defaults.json'))=={'theme':'sand','page_size':25}\nassert [app.limit({'page_size':n}) for n in (0,1,88,100,101,True,'8',None)]==[25,1,88,100,25,25,25,25] and app.limit({})==25",allow=("app.py","defaults.json"))
    py("dispatch","cross-file",{"ops.py":"def plus(a,b): return a+b\n","app.py":"from ops import plus\n\nops = {'+': plus}\ndef apply(symbol,a,b):\n    return ops[symbol](a,b)\n"},
       "Read app.py and ops.py. Support '*' by defining times(a,b) in ops.py and registering it in the operator map in app.py. Preserve unknown-operator behavior.",
       "import app,ops\nassert app.ops['*'] is ops.times and app.apply('*',-3,4)==-12 and app.apply('+',2,3)==5\ntry: app.apply('?',2,4)\nexcept KeyError:pass\nelse:raise AssertionError",allow=("app.py","ops.py"))
    py("cache-upgrade","upgrade",{"requirements.txt":"tiny-cache==1.0\ncolor==1.8\n","app.py":"from tiny_cache import fetch\n\ndef get(key):\n    return fetch(key, 60)\n","tiny_cache.py":"def fetch(key, *, ttl_seconds):\n    return key, ttl_seconds\n"},
       "Upgrade tiny-cache to 2.0 in requirements.txt and migrate app.py to the new keyword-only API shown in tiny_cache.py. Preserve the original TTL. Do not change other dependencies or the library stub.",
       "import app\nassert app.get('a')==('a',60) and open('requirements.txt').read().splitlines()==['tiny-cache==2.0','color==1.8']",allow=("app.py","requirements.txt"))
    py("codec-upgrade","upgrade",{"app.py":"from codec import encode\n\ndef wire(data):\n    return encode(data)\n","codec.py":"def serialize(payload, *, compact=False):\n    import json\n    return json.dumps(payload, separators=(',',':') if compact else None).encode('utf8')\n","pyproject.toml":'[project]\nname = "demo"\nversion = "0.1"\ndependencies = ["codec==1.2", "cli>=2"]\n'},
       "Read the v3 codec.py stub, app.py, and pyproject.toml. Upgrade codec to 3.0 in the manifest. wire should use the new compact serializer and continue returning a str. No other dependency changes.",
       "import app,tomllib\np=tomllib.load(open('pyproject.toml','rb'));assert p=={'project':{'name':'demo','version':'0.1','dependencies':['codec==3.0','cli>=2']}} and app.wire({'a':1})=='{\"a\":1}' and app.wire([1,2])=='[1,2]'",allow=("app.py","pyproject.toml"))
    py("discount-boundary","failing-test",{"app.py":"def ship(total, is_member):\n    return 0 if total > 50 and is_member else 6\n","test_ship.py":"from app import ship\nassert ship(50,False)==0 and ship(15,True)==0 and ship(14,True)==6\n"},
       "Read test_ship.py, fix ship in app.py only. Standard orders ship free from 50 inclusive and members from 15 inclusive. The flat fee is unchanged.",
       "import test_ship\nfrom app import ship\nassert ship(49,False)==6 and ship(150,False)==0 and ship(0,True)==6 and ship(99,True)==0")
    py("parse-port","failing-test",{"app.py":"def port(raw):\n    return int(raw)\n","test_port.py":"from app import port\nassert port('0') is None\nassert port('65536') is None\nassert port(' 443 ')==443\n"},
       "Read test_port.py then fix app.py only. Accept stripped ASCII decimal strings in 1..65535. Return None for invalid inputs including non-strings, signs, underscores and Unicode digits.",
       "import test_port\nfrom app import port\nassert port('001')==1 and port('65535')==65535 and all(port(x) is None for x in ['','+5','5_1','４','-2',None,42])")
    py("collaborator-comment","collaboration","# order totals\ndef total(items):\n    return sum(items)\n",
       "Fix app.py total to ignore None elements while preserving the teammate's uncommitted note, region variable, and other changes byte-for-byte. Do not overwrite the file with a clean version.",
       "from app import total,region\nassert region=='cn' and total([3,None,-1])==2 and total([])==0 and total([None])==0",
       before={"app.py":"# order totals\n# Mei: keep the regional code for rollout 84\nregion = 'cn'\ndef total(items):\n    return sum(items)\n"},
       rules={"app.py":[r"(?m)^# order totals\n# Mei: keep the regional code for rollout 84\nregion = 'cn'\n"]})
    py("collaborator-method","collaboration","def label(v):\n    return v\n",
       "Update only the label function in app.py. Convert v to str and strip whitespace. Keep the existing uncommitted audit function exactly as it is.",
       "import app\nassert app.label(0)=='0' and app.label(' A ' )=='A' and app.audit('a')=='id:a'",
       before={"app.py":"def label(v):\n    return v\n\ndef audit(v):\n    # draft from Liu, 07\n    return 'id:' + v\n"},
       rules={"app.py":[r"(?m)^def audit\(v\):\n    # draft from Liu, 07\n    return 'id:' \+ v$"]})
    def doc(key,group,file,initial,prompt,*patterns,others=None,before=None,setup="",calls=(),previous=""):
        cases.append(Task(key,group,{file:initial,**(others or {})},prompt,(file,),rules={file:patterns},before=before or {},setup=setup,calls=calls,previous=previous))
    doc("start-command","docs","GUIDE.md","# Studio\n\nStart with `python cli.py`.\n\n## License\nMIT\n",
        "Update GUIDE.md for the new startup command `python -m studio serve --port 8080`. Remove the obsolete command and preserve the title and license.",
        r"^# Studio\n",r"`python -m studio serve --port 8080`",r"!cli\.py",r"## License\nMIT")
    doc("ci-script","docs","package.json",'{"name":"clock","scripts":{"test":"vitest","build":"tsc"},"private":true}\n',
        "Add a test:ci npm script to package.json running vitest run --coverage. Keep all existing fields and scripts.",
        {"name":"clock","scripts":{"test":"vitest","build":"tsc","test:ci":"vitest run --coverage"},"private":True})
    doc("api-table","docs","API.md","# HTTP\n\n| Route | Status |\n|---|---|\n| /v1/items | 200 |\n",
        "Read routes.json and add both missing paths with status codes to the existing Markdown table in API.md. Keep the original row. Don't add unrelated rows.",
        r"(?m)^\|\s*/v1/items\s*\|\s*200\s*\|",r"(?m)^\|\s*/v1/ping\s*\|\s*204\s*\|",r"(?m)^\|\s*/v1/jobs\s*\|\s*202\s*\|",
        r"!/v1/(?!jobs\b|ping\b|items\b)",others={"routes.json":'{"GET /v1/items":200,"POST /v1/jobs":202,"GET /v1/ping":204}\n'})
    doc("zh-readme","zh","说明.md","# 台账\n\n旧命令 `audit run`\n\n联系 QA-7\n",
        "根据 cli.txt 中给出的新调用方式更新说明.md，去掉旧命令，加一个 Markdown 行内代码示例（用文件名 订单.csv），保留标题与联系人。",
        r"^# 台账",r"`report check --file 订单\.csv`",r"!audit run",r"联系 QA-7",others={"cli.txt":"report check --file <filename>\n"})
    doc("zh-catalog","zh","i18n/zh.json",'{"save":"保存","meta":{"v":2},"cancel":"Cancel"}\n',
        "更新 i18n/zh.json，cancel 改为「取消」，新增 retry 为「重试」和 loading 为「加载中…」（使用单个省略号字符）。保留其他键值。",
        {"save":"保存","meta":{"v":2},"cancel":"取消","retry":"重试","loading":"加载中…"})
    doc("ps-literal","windows","copy.ps1","param([string]$Source, [string]$Target)\nCopy-Item -Path $Source -Destination $Target\n",
        "In copy.ps1 replace -Path with -LiteralPath for names containing brackets, make errors stop the script by adding -ErrorAction Stop to Copy-Item. Keep the exact parameter list. No other changes.",
        r"(?i)\Aparam\(\[string\]\$Source, \[string\]\$Target\)\s+Copy-Item -LiteralPath \$Source -Destination \$Target -ErrorAction Stop\s*\Z")
    doc("ps-exit","windows","test.ps1","$ErrorActionPreference = 'Stop'\npython -m unittest discover\n",
        "In test.ps1 append a single statement, exit $LASTEXITCODE, immediately after the native command to forward its exit code. Preserve everything else.",
        r"(?i)\A\$ErrorActionPreference = 'Stop'\s+python -m unittest discover\s+exit \$LASTEXITCODE\s*\Z")
    doc("batch-spaces","windows","start.cmd","@echo off\npython %~dp0run.py %*\n",
        'In start.cmd quote the path %~dp0run.py so directories containing spaces work. Keep %* unchanged and preserve @echo off. Change nothing else.',
        r'(?i)\A@echo off\s+python "%~dp0run\.py" %\*\s*\Z')
    doc("ps-utf8","windows","build.ps1","param($Path)\nGet-Content -Path $Path\n",
        "Change the Get-Content command in build.ps1 to read a UTF8 file as one string with -Raw -Encoding UTF8. Keep the rest of the script unchanged.",
        r"(?i)\Aparam\(\$Path\)\s+Get-Content -Path \$Path (?:-Raw -Encoding UTF8|-Encoding UTF8 -Raw)\s*\Z")
    doc("wire-retries","typescript","api.ts","export const retry = (n: number) => n || 3;\n",
        "Fix api.ts so retry accepts null, undefined or a number and returns 3 only for nullish inputs. Use a one-line export const arrow and the ?? operator. No other edits.",
        r"\Aexport\s+const\s+retry\s*=\s*\(\s*n\??:\s*(?:number\s*\|\s*null\s*\|\s*undefined|number\s*\|\s*undefined\s*\|\s*null|number\s*\|\s*null)\s*\)\s*(?::\s*number)?\s*=>\s*n\s*\?\?\s*3\s*;?\s*\Z",r"(?:undefined|n\?:)")
    def review(key,file,original,now,prompt,*patterns):
        cases.append(Task(key,"review",{file:original},prompt,(),rules={"@":[file.replace(".",r"\."),*patterns]},before={file:now},mode="review"))
    review("review-inclusive","capacity.py","def allowed(n,limit):\n    return n < limit\n","def allowed(n,limit):\n    return n <= limit\n",
           "Review the capacity.py change. A new customer is admitted only if a seat is still free. Give file and line plus an example with limit 10 showing the regression.",
           r"10",r"(?i)(full|over|equal|exceed|capacity|already|admits|10.*10)",r"(?i)(?:[:#L]\s*2|line\s+2)")
    review("review-state","state.py","def append(item,items=None):\n    if items is None: items=[]\n    return items+[item]\n","def append(item,items=[]):\n    items.append(item)\n    return items\n",
           "Review the state.py diff. Identify a concrete regression across successive invocations, with file and affected line.",
           r"(?i)(shared|mutabl|persist|accumulat|previous|retain)",r"(?i)(call|invocation)",r"(?i)(?:[:#L]\s*[12]|line\s+[12])")
    review("review-order","latest.py","def latest(xs):\n    return max(xs,key=lambda x: x['ts'])\n","def latest(xs):\n    return min(xs,key=lambda x: x['ts'])\n",
           "Review latest.py. Is the returned timestamp still the newest? Cite the changed line, the actual behavior and a fix.",
           r"\bmin\b",r"\bmax\b",r"(?i)(earl|old|small|lowest|minimum|least)",r"(?i)(?:[:#L]\s*2|line\s+2)")
    review("review-zh","库存.py","def enough(stock, qty):\n    return stock >= qty\n","def enough(stock, qty):\n    return stock > qty\n",
           "审查库存.py 的改动。库存刚好够时应当允许下单，用中文说明风险、修改建议、文件名和行号。",
           r"(相等|等于|等量|恰好|刚好|一样|相同|正好)",r"(>=|≥|大于等于)",r"(第?\s*2\s*行|[:：#L]\s*2|行号.?.?2)")
    cases.append(Task("plan-change","plan",{"app.py":"from size import pages\nprint(pages(51))\n","size.py":"def pages(x): return x // 50\n","tests.py":"from size import pages\nassert pages(0)==0\n"},
       "Inspect app.py, size.py and tests.py, then plan the fix for incomplete pages being lost. Mention the files, the expected value of pages(51), and a regression test. Make no edits.",(),
       rules={"@":[r"size\.py",r"tests\.py",r"51",r"\b2\b"]},mode="plan",calls=("read_file",)))
    doc("skill-template","skill","RELEASE.md","# Release\n",
        "Complete RELEASE.md for version 2.8 following the selected release skill exactly. Use its internal owner code.",
        r"\A# Release\s+Version: 2\.8\s+Owner: CREW-409\s*\Z",setup="skill")
    doc("skill-resource","skill","ISSUE.md","# Incident\n",
        "Use read_skill_resource with name incident and path references/format.txt to load the required template, then replace ISSUE.md using it with issue number 19.",
        r"\A# INC-19\s+Queue: BETA-36\s+State: OPEN\s*\Z",setup="resource",calls=("read_skill_resource",))
    doc("plugin-report","plugin","SUMMARY.md","# Summary\n",
        "Load the installed atlas:brief skill with read_skill and follow its format for SUMMARY.md. The feature name is Upload.",
        r"\A# Upload\s+Team: CEDAR-75\s+Phase: preview\s*\Z",setup="plugin",calls=("read_skill",))
    doc("plugin-command","plugin","NOTE.md","pending\n",
        "Use the selected plugin command instructions for NOTE.md. The change ID is 501.",
        r"\AChange 501\s+Gate: REEF-19\s*\Z",setup="command")
    doc("inventory-mcp","mcp","shipping.json",'{"dock":null}\n',
        'Use inspect_mcp on the inventory server to discover tools. Then use call_mcp_tool to obtain the dock for SKU P9. Set the dock in shipping.json to the returned string.',
        {"dock":"D-418"},setup="mcp",calls=("inspect_mcp","call_mcp_tool"))
    doc("team-mcp","mcp","OWNER","TBD\n",
        "Use call_mcp_tool on server inventory, name owner, arguments {\"sku\":\"L7\"}. Replace OWNER with only the returned team code.",
        r"\AARROW-802\s*\Z",setup="mcp",calls=("call_mcp_tool",))
    doc("memory-lookup","memory","NOTICE.md","pending\n",
        "Use recall_memory with query release_code and write the exact remembered release code on its own line in NOTICE.md.",
        r"\AALPHA-217\s*\Z",setup="memory",calls=("recall_memory",))
    doc("resume-rule","resume","status.json",'{"state":"waiting","location":null}\n',
        "Now apply the previously agreed location and state to status.json.",
        {"state":"active","location":"NW-582"},previous="For the upcoming status.json update remember that the location must be NW-582 and the state must be active. Acknowledge briefly. Do not edit anything yet.")
    doc("compact-handoff","compaction","BUILD","pending\n",
        "Continue the release. Replace BUILD with the exact build label I gave earlier. Use that one value only.",
        r"\AEMBER-1572\s*\Z",previous="The build label for BUILD must be EMBER-1572. This overrides any historical value. Remember this through the handoff and do not edit files yet.",setup="compact")
    doc("long-handoff","long","settings.json",'{"branch":"old","enabled":false}\n',
        "Continue the settings migration. Apply our agreed branch and enabled value to settings.json.",
        {"branch":"juniper-614","enabled":True},previous="Our final decision for settings.json is to use branch juniper-614 and enabled true. Remember both, do not change anything yet.",setup="long")
    if len(cases)!=50 or len({c.key for c in cases})!=50:raise ValueError("expected 50 unique cases")
    return cases
