# CodeAgent 操作手册

本手册与软件一起提供。新用户先阅读包里的 README 或仓库里的 `docs/quickstart.md`。以下命令假设已将程序目录加入当前终端的搜索路径，或把 `codeagent` 替换为程序的完整路径。所有示例都以用户自己选择的项目为工作目录。

## 安装与回退

便携包解压即可运行。Windows 有两种程序，`codeagent.exe` 提供命令行，`CodeAgent Desktop.exe` 是可选的桌面启动器，需与主程序放在同一目录。Linux 选择匹配的 CPU 和系统库，执行权限丢失时可对核验过的 `codeagent` 设置 `chmod u+x codeagent`。图形界面需要可用的图形会话、OpenGL 和支持中文的字体。

要保存多个版本，可选用 Python 3.11 及以上版本和包内的 `package-release.py`。**脚本先从可信来源获取并校验**。切换及卸载前关闭该目录的程序和服务，命令在解压目录执行。建议把下载、安装、数据和项目分别放在不同目录。

```powershell
$root = Join-Path $env:LOCALAPPDATA "Programs\CodeAgent"
$zip = "D:\Downloads\codeagent.zip"
$sha = Read-Host "粘贴可信渠道给出的 64 位小写 SHA-256"
python -I -B .\package-release.py install $root $zip --sha256 $sha
$current = python -I -B .\package-release.py status $root | ConvertFrom-Json
& $current.binary --version
& $current.binary desktop --view setup
```

升级时使用**新包的安装脚本和对应摘要**再执行一次 `install`。`status` 会复查当前版本文件。若上一版本仍在，可用 `python -I -B .\package-release.py rollback $root` 切换。升级前另备份私有数据，程序回退不自动还原用户文件或数据库。

卸载先运行 `python -I -B .\package-release.py uninstall $root`，查看 `plan` 和 `approval_sha256`。确认计划后用原命令加 `--approve <审核过的摘要>`。只有登记过且未修改的版本文件会被移除。意外文件会阻止删除。卸载中断后重新预览，核对摘要再继续。配置、推理程序、项目、会话和更新记录都独立保留。

可选更新源需由运维提供 TUF 元数据、可信根文件和独立取得的根摘要。管理员可在独立的 Python 环境安装 `requirements-update.txt` 中的依赖。运行 `python -B package-release.py check <安装根> --url <HTTPS地址> --channel stable --bootstrap <根文件> --root-sha256 <摘要>` 查看目标。确认后用 `update` 和相同参数再加 `--approve <包摘要>`。无内置公共更新站点，不自动联网或自行重启。离线演练使用临时签名密钥和回环服务。

### 核对程序来源

进入网页设置的“配置来源”，查看“版本与构建信息”。命令行的 `codeagent build-info` 不需要打开项目、加载配置或启动模型。它会显示上游提交、工具链、目标平台、编译配置、依赖锁摘要与构建输入摘要。相同源码的不同平台或优化级别，构建输入摘要可以相同，可执行文件摘要会不同。校验安装包时，请使用可信渠道提供的整个 ZIP 的 SHA-256。`build-info` 是程序自报信息，无法独立证明发行者身份。

## 数据目录、配置和权限

| 位置 | 内容 |
| --- | --- |
| Windows 的 `%LOCALAPPDATA%\CodeAgent` | 默认用户数据目录 |
| Linux 的 `$XDG_CONFIG_HOME/codeagent`，未设置时为 `~/.config/codeagent` | 默认用户数据目录 |
| macOS 的 `~/Library/Application Support/CodeAgent` | 预设路径，实机支持待确认 |
| `--home <目录>` 或 `CODEAGENT_HOME` | 选择其他私有目录，前者优先 |
| 数据目录的 `config.toml`、`policy.toml` | 用户设置、权限上限 |
| `<项目>/.codeagent/config.toml` | 受限项目覆盖，不能提升全局权限 |
| 数据目录下的 `engine` | 会话、检查点、索引、审计与运行数据。可选本机模型记录在 `engine/local-model.json` |

`-C <目录>` 指向工作区。不要把私有目录置于项目内，不要混用其他产品的隐藏目录。以当前机器上可被当前账号读取的敏感数据管理本机文件，尤其是命令输出、记忆、历史、截图、终端原始输出和导出包。默认脱敏不能识别所有敏感内容。

无模型也可运行以下命令。

```text
codeagent --version
codeagent config example
codeagent config schema
codeagent config check --all
codeagent config profiles
codeagent config explain
codeagent doctor
codeagent policy
```

`config example` 和 `config schema` 在配置损坏时也可查看。示例文件按保守权限初始化，**使用本机启动页时不需要复制它**。显式的 `required=true` 或 `patch=false` 可能限制本机启动。`doctor --connections` 会尝试连接或启动已配置的服务，`doctor --write-probe` 会使用临时文件检查写权限。先阅读诊断再决定是否启用。

### 本机模型的推理预算

桌面启动时在「推理预算」选择关闭、768 或 1536 个 token。终端在 `local` 和子命令之间加 `--reasoning-budget 768`，VS Code 在用户设置里改 `codeagent.local.reasoningBudget`。CLI 和扩展接受 0 到 2048 的整数。0 表示关闭。

参数对每次模型回答生效，受服务、上下文与任务总预算共同限制。多次工具调用可能产生多次推理。需要支持 [llama.cpp 推理选项](https://github.com/ggml-org/llama.cpp/blob/b13171/tools/server/README.md) 的服务和模型模板。启动时启用分离输出，工作台仅呈现最终回复和工具活动。推理增加耗时，短任务可以关闭。单独调整推理预算不会改变模型文件指纹。记住设备时还会保存上下文与推理预算。

本机启动器启用推理预算后，计划模式在最后一条消息为工具结果时，会通过兼容模板关闭这一轮的额外推理，避免小模型读完文件后耗尽回复预算而没有正文。自备 llama.cpp 服务可在 `[provider]` 设置 `llama_plan_direct=true`，限 Chat Completions 的 `127.0.0.1` 或 `[::1]` 地址。此选项依赖模板支持，工作、审查和调查模式不会注入该参数。

### 自备兼容服务

下例适用于你管理的本机回环推理服务。示例地址和模型别名需要替换。只有兼容服务要求时才填写密钥变量名。密钥由调用进程的环境提供，请勿写入配置、项目、脚本或命令历史。

```toml
schema_version = 1

[provider]
protocol = "chat_completions"
model = "local-model"
base_url = "http://127.0.0.1:8080/v1"
context_window = 16384
auto_compact_token_limit = 11468
concise_instructions = true
stream = true

[tools]
execution = "read_only"
approval = "strict"

[sandbox]
required = false
network = false

[features]
read = true
search = true
exec = false
patch = false
memory = false
auto_memory = false
```

对于需要凭据的服务，使用独立的环境变量名并配置 `provider.api_key_env`。只填写变量名。不能复用 `PATH`、`HOME`、`LANG` 等进程运行所需的变量名，大小写变体同样会拒绝。凭据只交给指定服务，不要把它们写进工具参数、任务、脚本或项目文件。

这份配置用于可信项目上的只读文件工具。`sandbox.required=false` 不提供操作系统级隔离。需要修改文件并有权启用时，在用户配置将 `tools.execution` 设为 `workspace_write`、`features.patch` 设为 `true`，保留逐次审批。不要在新项目里直接开启命令权限。

协议另外支持 `responses`、`anthropic_messages`。选择已实现所用内容块、工具调用和流式事件的服务。`single_system_message=true` 仅供要求合并系统消息的兼容实现使用。图片需要后端和模型都支持。设置页保存变化字段前会核对版本，新窗口配置变更后先重新加载。不同供应方、模型或图片权限无法安全继承时，请创建新对话。切换到外部服务可能把提示、附件、工具输出和项目片段发送给服务端。

### 受管策略与沙箱

权限由系统策略、用户策略、配置、项目约束、模式和当前请求共同限制。`policy` 可查看生效来源。以下为用户 `policy.toml` 的节选。

```toml
deny_paths = ["private/**", "**/*.env"]
ask_edits = ["**/*.txt"]
deny_tools = ["remember_memory"]
```

上例会同时停用命令执行、MCP 和钩子。外部程序无法逐项遵守文件、工具和来源限制。即便全局开关已开启，当前项目也会沿用这些限制。在设置的权限页查看实际值。`config check` 会标出 `policy_restricted`，`config explain` 的 `policy_overrides` 会逐项列出策略调整前后的值和 `sources` 中对应的策略文件。

- 已知可信的程序与固定参数可登记到私有 `integrations.json`。命令、语言服务、插件程序、浏览器和远程服务有各自的授权条件。主机命令可能访问用户文件和网络，文件过滤不能限制任意程序。
- 原生 Windows 可显式选择 `[sandbox]` 下的 `native=true`、`required=true`、`appcontainer=true`、`network=false`。AppContainer 中的命令使用受限的临时项目副本，写回项目需要单独的版本化编辑。此模式没有宿主的完整开发工具与依赖。
- WSL 选用注册的 `wsl_distribution`，例如 `"Ubuntu"`，需使用可用的 bubblewrap 和可映射项目路径。与 AppContainer 二选一。Linux 原生使用 bubblewrap。Docker 设置已有的 `docker_image`，需本机已有镜像和兼容引擎。macOS 后端仍需实机回归。
- 在 `sandbox.required=true` 时后端不可用会失败。普通文件读取、回环服务和子进程回收不能代替系统隔离。默认不要向不可信项目授权命令、凭据、插件或外部操作。
- 策略导出可用 `audit-key --create`、`audit-export` 和 `audit-verify --key-sha256 <独立核对的公钥摘要>`。签名说明导出来源和内容完整性，不代表每一步都正确。

在网页工作台的「设置 → 权限与工具 → 检查当前命令隔离」查看保存后的配置，或在项目目录运行 `codeagent doctor --sandbox-check`。若刚改过配置，先保存或重新加载，再发起检查。查看输出中的 `sandbox` 对象。

| 字段 | 怎么判断 |
| --- | --- |
| `policy` | 仅覆盖命令执行器。`backend` 为 `host` 时，已获准的主机命令可以使用宿主权限。`missing` 表示缺少后端。`configured` 为真只表示选择了隔离后端。 |
| `policy.workspace`、`network`、`processes` | 预期的文件、网络和进程作用域。`writes_back` 表示命令能否直接写回，文件编辑许可单独计算。 |
| `probe_kind`、`probe_passed`、`observed` | 实际检查内容和观察到的结果。原生探测只运行固定命令。`probe_passed=null` 表示没有实际执行探测命令。 |
| `revision` | 本次策略摘要。若网页打开期间修改了隔离设置，旧页面发起的检查会被拒绝，刷新后重试。 |

在 Linux 和 WSL 的只读检查中，会验证工作区只读挂载、宿主路径不可见、PID 1、有效能力和禁网时的接口。即使日常配置允许写入，诊断命令也使用只读挂载。Windows AppContainer 检查令牌类型、容器标识、能力和命令输出。Docker 的 `--sandbox-check` 只查询本地镜像摘要并核对路径，**不会启动容器**。实际命令还要满足本机运行条件、权限和审批要求。模型服务、SSH 和外部插件各有独立边界。

### 网页搜索和读取

普通服务的工作台在「设置 → 权限与工具 → 网页搜索与读取」保存搜索端点、允许的来源、总超时和正文限额。也可以在用户 `config.toml` 中单独添加下列配置段。将占位域名替换成信任的地址。数据目录里的设置会作用于多个项目，注意保留现有设置。

```toml
[web]
search_url = "https://search.example.org/search"
allowed_origins = ["https://docs.example.org"]
timeout_ms = 12000
max_bytes = 524288
```

还需要启用 `features.web`、`sandbox.network`，工具权限至少为只读。搜索使用 `features.search`，向指定服务发送 `q` 与 `format=json`，读取 `results` 数组中的 `url`、`title` 和 `content`。抓取使用 `features.read`，仅对允许来源进行 GET。服务地址和允许来源都不应含有访问凭据。优先使用 HTTPS。启用联网也会影响命令的网络权限，先核对隔离策略。

一次请求最多跟随 4 次同源跳转，共用 100 到 60000 毫秒的总时限。正文限额在 1024 到 524288 字节之间，抓取最多向模型返回前 32 KiB 的 UTF-8 文本。搜索返回至多 10 个去重来源。网页工具不会自动运行页面脚本。展开会话中的工具记录可以查看跳转状态、已接收的字节和复制来源地址。外部内容未经验证，阅读时请核对原文。持久 trace 仅记录网页地址摘要和请求元数据，原始会话与手动导出的完整内容仍可能含地址和正文。

## 对话、记忆与上下文

`codeagent` 在交互终端默认打开全屏工作台。`tui` 明确指定全屏，`chat` 提供逐行交互。在全屏界面用 Enter 发送，Alt+Enter 换行，Tab 补全，F2 查看详情，Ctrl+C 停止，Ctrl+D 退出。`/help` 查看当前命令。网页按 Ctrl+K 搜索操作，桌面用 Ctrl+Enter 发送。

| 场景 | 用法与边界 |
| --- | --- |
| 只读了解、规划、审查 | `investigate`、`plan`、`review`。审查可以选择 `--base main`、`--commit <提交>` 或 `--staged`，用 `--path <文件>` 缩小范围 |
| 本轮补充或另排一轮 | 运行中补充输入会尝试提交到当前轮。用「排队」或 `/queue 下一项任务` 等成功后继续。`/queue` 查看，`/unqueue 1` 取回。`/runs` 查看后台会话 |
| 查看与继续 | `sessions`、`session search --text 关键词`、`session page last --limit 20`、`resume last "继续"`。`fork <ID> "尝试另一方案"` 保留父会话 |
| 手动压缩与固定要求 | `compact last`、`context last`、`brief last`。网页的上下文和任务目标面板可以检查摘要、保留目标和关键字面值 |
| 会话归档与导出 | `session archive <ID>`、`session restore <ID>`、`session bundle <ID>`。图片只有 `--include-images` 时打包，像素未脱敏。先使用 `session import-preview <文件>`，再决定是否导入 |
| 只读回放 | `trace <ID>`、`history --thread <ID>`。回放不再次调用工具。排查时优先查看元数据，原始历史可能包含敏感内容 |

**本轮排队是进程内队列**。支持的普通任务可排 8 条，新一轮继承原模式和单轮预算。任务失败、拒绝、权限或运行条件变化时应检查暂停内容。退出进程前先取回草稿。需要跨重启排程请使用 `job`。

**压缩**会调用当前模型总结历史，摘要可能遗漏文字。涉及编号、不可触碰的文件、验收命令等关键要求时，用任务目标明确固定。自动压缩可设置 `provider.auto_compact_token_limit`。本机入口以所选上下文窗口的 70% 为触发阈值。原始对话仍保留在数据目录。

**项目记忆**需启用 `features.memory`。另开 `features.auto_memory` 时，工作模式可在权限范围内自动提取或维护笔记。本机快捷启动关闭自动记忆写入。用户可在项目记忆面板查看、固定、编辑或删除，或使用以下命令。

```text
codeagent memory set tests "单元测试使用 python -m unittest" --pin
codeagent memory inspect
codeagent memory search "测试"
codeagent memory forget tests
```

可用 `--source <文件> --source-sha256 <SHA256>` 给笔记绑定版本。来源过期时请重新核实。记忆按项目实际路径隔离。删除会影响以后注入的笔记与历史记忆工具结果，**不会从用户消息、模型已经写出的文字、旧摘要、导出包或备份里抹除信息**。不要保存凭据。

**备份与恢复**位于网页「项目记忆」面板。可手动保存当前项目的原始记录，相同内容复用已有备份，每个项目最多 24 份。读取、日常增删和遗忘不会自动备份。要保留旧版文件，请在首次编辑前选择「升级预览」并确认，升级完成前会先保存旧文件。

```text
codeagent memory backups
codeagent memory backup
codeagent memory migrate
codeagent memory migrate --approve <预览中的 approval_sha256>
codeagent memory restore <备份 ID>
codeagent memory remove-backup <备份 ID>
```

`restore` 和 `remove-backup` 先预览。核对目标后，在原命令后追加 `--approve <本次预览中的 approval_sha256>`。预览后资料若有变化，请重新检查。恢复仅适用于记录缺失、文件损坏或升级后字节未改变的旧版回退。已有不同内容或未来版本时保留当前记录。损坏的 JSON 会先在备份目录保留 `.quarantine` 文件。磁盘满时先腾出空间，再用 `memory backups` 核对当前记录和备份后重试。

备份在私有目录 `engine/workspaces/<项目摘要>/memory-backups` 下，含有可直接还原的原文。删除一份备份不会删除其他备份、隔离文件或笔记。它只覆盖当前项目记忆，另行保留项目文件和会话数据。

## 确认变更与处理失败

- 阅读提案里的文件、增加和删除的内容、命令参数及运行环境。审批绑定操作与版本。出现 `approval_expired` 或 `verification_conflict` 时重新查看磁盘和提案，再决定是否继续。
- `git status`、`git log`、`git blame <文件>` 为 CodeAgent 的 Git 入口。`codeagent diff --staged` 看已暂存变更。`checkpoint` 列出文件操作，`checkpoint <ID>` 查看，确认后 `rewind <ID>`。撤销会核验后续变动，不能撤销任意终端命令、远端请求或钩子。
- `apply-patch` 从标准输入预览多文件补丁，`edit-batch <文件>` 预览多文件编辑。确认文件、范围及摘要后，用原内容和 `--approve <摘要>` 提交。文件版本已变时重新预览。
- 中断后若出现待核实操作，查看 trace、文件、进程或远端收据。核实后使用 `acknowledge <线程> <事件> --outcome applied`，也可填 `not-applied` 或 `unknown`。记录不确定性不会自动重试副作用。
- `artifact list`、`artifact page <摘要>` 查看输出。`artifact cleanup --days 30` 只预览。核对可删文件后加 `--confirm <revision>`。`process list`、`process status <ID>`、`process wait <ID>`、`process cancel <ID>` 管理已登记的后台进程。
- `session snapshot <ID>`、`session snapshots` 可保存和查看会话快照。恢复时先看 `recover <备份>`，核对当前摘要并保管副本，最后才用 `--apply --expected-sha256 <摘要>`。

### 指定模型可以修改的文件

在网页“预算与用量”中勾选“仅允许模型修改指定文件”，每行填写一个项目相对路径，点击“应用”。原生桌面在“用量与预算”中填写路径。终端交互界面每次执行 `/only-edit 路径` 追加一个文件，`/clear-edits` 清空。只作用于下一次执行模式的任务，读取其他文件仍受原来的访问规则约束。运行期间无法通过补充指令扩大范围。

`codeagent exec "升级依赖并调整调用方" --only-edit app.py --only-edit pyproject.toml --require-change app.py` 允许模型编辑两个文件，要求其中的 `app.py` 有实质修改。`--require-change` 单独使用时只规定必须修改的目标。一次最多指定 32 个文件，目录用 `/` 分隔，父目录需要存在。批量编辑有一项超出允许列表会整批拒绝。移动文件时原路径和新路径都要列出。

此模式限制模型的编辑工具，关闭任意命令、委派、MCP 和自动记忆写入。启用了钩子的项目应先检查并关闭钩子。通过 `--require-check` 选择的可信检查程序按原来权限运行，它们仍可能生成文件或修改其他路径。需要限制这些进程时，请另外配置实际隔离。

### 草稿、刷新和发送确认

网页显示“草稿已存”后，同一个标签页刷新可以取回文字、模型模式、附件引用和单轮条件。点击状态可查找或清空本页草稿。草稿保留在当前服务进程的内存，关闭服务后清除，空闲超过两小时可能失效。图片只保存引用，发送前会重新核对文件内容。草稿过大、断线和未完成的保存不保证可恢复。提交之前请检查“正在保存”或“未保存”的提示。

预算与工具限制在本标签页各会话间共用。文件清单、完成条件和自动修正次数随各自的草稿切换。原生客户端在窗口内切换也会保留文件范围。消息排队沿用已启动任务的限制。开启单轮文件限制后不可排队。

网页为每次 `run.start` 生成一个 UUID v4，刷新时查询已接收的任务。RPC 调用者也可以传入 `request_id`。当前服务进程内，相同编号和原始参数返回相同的任务，参数不同会被拒绝。只保留最近的 48 个任务快照，已移除的编号再提交会报错。服务重启后要核对历史和磁盘，不可依赖旧编号重发。所有客户端均需检查运行终态和任务验证结果。

### 预算和自动验证

`exec` 等一次性命令接受 `--format text|json|ndjson`。NDJSON 每行一条事件，使用最后的 `run.completed` 判定终态。一般任务退出码为 0 完成、1 失败、2 参数无效、3 需要审批、4 超出预算、130 取消。无交互审批返回 `approval_required`，在桌面、网页、TUI 或交互式 `chat` 里审批。

`--max-tool-calls`、`--max-tokens`、`--max-cost-usd`、`--timeout-secs` 设置上限。`price <模型> --input <单价> --cached <单价> --output <单价>` 按每百万 token 的美元价登记，可另配 `--cache-write`。使用当前服务商的实际价格。计量依赖服务上报，缺失价格或用量时无法确定费用。`stats` 和 `usage` 可查实际记录。

**以下示例用于独立的可信项目。** 命名检查会在主机上执行代码，前面的受限策略示例会阻止这项操作。保留既有策略。如果权限不符，使用已获授权的检查环境。

先核对 `config explain`。主机检查需要 `tools.execution = "workspace_write"`，`features.exec`、`features.read`、`features.search` 与 `sandbox.network` 生效值均为 `true`，`sandbox.required` 和 `sandbox.native` 均为 `false`，且没有设置 Docker 镜像。主机程序可以读写当前用户有权访问的文件，也可以联网。只在核查过项目、程序和参数后使用。

在可信数据目录的 `integrations.json` 登记真正的 Python 路径和固定参数。

```json
{"unit":{"command":"D:\\Python\\python.exe","args":["-I","-m","unittest","discover"]}}
```

`checks.json` 中以名字关联程序。只有能安全重复的检查才能设为 `repeatable`。

```json
{"unit":{"integration":"unit","kind":"test","repeatable":true}}
```

先看 `verify --list`。手动运行 `verify unit`，用 `verify --last` 检查命令、退出码、输出与跳过项。在普通服务配置下，给任务加 `--require-change calc.py --require-check unit --repair-attempts 1 --max-tool-calls 12` 可要求真实变更、运行指定检查并允许一次修复。`--file-rule` 支持 `line`、`equals`、`contains`、`excludes`，需对应 `--require-change` 路径。未通过验证会明确失败。测试超时和审批拒绝后不会自动继续修复。

## VS Code 和外部客户端

通过「从 VSIX 安装」选择发行目录里的扩展。在用户设置中配置本机绝对路径，以下示例独立运行 GGUF。使用常规模型服务时只填 `codeagent.executable`。

```json
{
  "codeagent.executable": "D:\\CodeAgent\\codeagent.exe",
  "codeagent.local.mode": "gguf",
  "codeagent.local.server": "D:\\llama\\llama-server.exe",
  "codeagent.local.model": "D:\\Models\\Qwen3.5-4B-Q5_K_M.gguf",
  "codeagent.local.device": "auto",
  "codeagent.local.context": 16384,
  "codeagent.local.reasoningBudget": 0,
  "codeagent.local.edit": false
}
```

打开受信任的本机项目。保存当前文件，选中片段，右键打开 CodeAgent 或用命令面板。资源管理器的 CodeAgent 会话可阅读记录、翻页、查看归档和继续对话。打开编辑权限后用差异视图逐个核对。扩展任务会单独启动本机模型并在完成后释放。不要在工作区设置里配置程序或权限。

`serve rpc` 的通信走标准输入输出，`serve mcp` 默认只读。`serve mcp --allow-edits` 需客户端协商表单审批。`local … rpc` 也能使用同一 RPC。仅在信任客户端时把进程交给它。不要将含完整工作区权限的控制通道暴露到公共网络。


## 规则、工具和扩展

先在用户配置的 `[features]` 下开启相应开关，再用 `config check --all`、`doctor` 和操作面板核对。增加程序权限前要核实来源。项目文字、服务端返回内容与插件说明都不能授予主机执行权限。

| 功能 | 配置与检查方法 |
| --- | --- |
| 目录规则 | `rules --file src/main.rs` 查看作用顺序。支持 AGENTS.md、AGENTS.override.md，以及开启对应兼容项后的 CLAUDE.md、Cursor、Copilot 规则 |
| 技能 | 项目 `.agents/skills/名称/SKILL.md`，启用 `skills`。`skills list`、`skills show 名称`、`skills preview "请求"`，执行时可用 `--skill 名称`。自动选择需单独开启 `auto_skills` |
| 声明式插件 | `plugin inspect <相对目录>`、`plugin install <名称> <相对目录>`、`plugin diagnose`。可用 `pin`、`disable`、`rollback`。卸载保留数据，`plugin retained` 查看，`plugin purge <名称>` 先预览再确认 |
| 兼容格式与绑定 | `plugin.json`、`.codex-plugin`、`.claude-plugin` 可在「本地插件 → 检查安装包」逐项查看清单字段与钩子事件，或使用 `plugin inspect <相对路径>`。Hooks 和 MCP 程序需要本地可信配置与摘要绑定。不会直接运行包内安装脚本 |
| MCP | 使用 `mcp <名称> health`、`mcp <名称> tools`、`mcp <名称> resources`。按需启用 `sampling`、`elicitation` 或 `tasks`。旧版 HTTP+SSE 需明确的 `--legacy-sse` |
| 语言服务 | 私有 `language-servers.json` 引用 `integrations.json`。`lsp ts diagnostics src/main.ts`，定位参数使用从 0 开始的 UTF-16 行列，`--sha256` 可要求特定文件版本。只有明确允许的服务能供模型查询 |
| 语义检索与语音 | 私有 `models.json` 绑定本地模型与依赖。`local-models`、`local-search <模型> <查询> <文件>`、`memory search <查询> --model <名称>`、`transcribe`。网页的转写结果先放入输入框，发送前可编辑 |
| 浏览器、远程执行、媒体 | `browsers.json`、`runners.json`、`media.json` 设在私有数据目录，分别使用 `browser-flow`、`transfer ssh`、`transfer media`。先审阅主机、输入、权限、费用与预览摘要。`transfers list` 核对状态 |
| 程序化工具编排 | 启用 `code_mode`，用 `workflow <文件.star>` 查看结果。受限语法不加载外部模块，批量变更需额外确认。`flows` 查询执行记录 |

最小技能文件示例位于 `.agents/skills/check-readme/SKILL.md`。

```markdown
---
name: check-readme
description: 检查项目 README 中的安装步骤和命令
---
读取 README，检查列出的文件名是否存在。标出无法验证的外部依赖。
```

下例为 MCP 标准输入输出配置片段，需另行准备可信应用并在用户配置中启用 `mcp` 和所需的进程执行能力。使用绝对路径，按实际服务器的工具名列出允许项。示例使用 Windows 路径。Linux 或 macOS 请将 `command` 换成本机程序的绝对路径，例如 `/opt/tools/docs-server`。

```toml
[mcp_servers.docs]
command = "D:\\Tools\\docs-server.exe"
args = []
enabled_tools = ["read_document"]
```

Streamable HTTP 使用显式 `url` 取代 `command` 和 `args`。不要在 URL 中填写用户名或凭据。支持的版本、工具清单和能力协商以实际连接结果为准。`mcp <名称> auth` 查看凭据状态，`login` 走浏览器授权，`logout` 清理本机授权。远端服务、OAuth 和更新源需要独立的信任和访问条件。

## 多代理和自动化

只读子代理使用独立会话，父会话传递任务、接收结果和取消。共享预算时预留子任务份额。允许独立编辑还需要启用 `worktree_workers`、`subagents`、Git 及必要的执行与写入权限。建议在确认仓库干净并可恢复后操作。

| 操作 | 入口 |
| --- | --- |
| 查看或建立工作树 | `worktree list`、`worktree create <名称>`、`worktree compare <名称>` |
| 核对冲突 | `worktree sync <名称>` 先预览，`worktree conflict <名称> <路径>` 检查内容。分支出现分歧时审核范围，保留解决前后的证据 |
| 合并 | 先核实当前分支与变更，再使用 `worktree verify <名称> <检查>` 和 `worktree merge <名称> <检查>`。合并后查看复验结果，不会替你强制重置项目 |
| 创建拉取请求 | 配置私有 `pulls.json`，远端分支需先存在。`pr preview <文件>` 核对目标，明确批准后才能提交。连接异常先查 `pr receipts` 和 `pr reconcile` |
| 远程查看 | 网页中选择「连接设备」获取限时的一次性邀请。按会话单独授予查看、补充或停止权限。其他设备需要用户管理的安全通道。远程端不能接管完整工作台审批 |

计划更新和实际验收分开记录。自动化的 `job preview <计划.json>`、`job create <计划.json>`、`job list`、`job status <ID>`、`job pause <ID>` 和 `job inbox` 供人工检查与管理。`job tick` 处理一次到期检查，`job serve` 前台持续调度，需要进程在运行。持久化计划可在重启后继续检查。日历使用 IANA 时区，周一为 1。只读示例为

```json
{
  "goal": "梳理本周待处理项",
  "steps": [{"name": "review", "prompt": "检查 README 中仍标为待办的步骤，仅汇报。"}],
  "calendar": {"at": "09:45", "weekdays": [1, 3, 5]},
  "timezone": "Asia/Shanghai",
  "max_runs": 6,
  "max_tokens": 5000,
  "max_tool_calls": 12,
  "timeout_secs": 120,
  "notify": "all"
}
```

修复计划应另设一次性的最后写入步骤，明确目标文件、条件、预算和授权。网页可用 `/goal`。`job scope <ID>` 查看批准的范围，环境变化后需重新核对。普通计划不会默默取得后台编辑权限。遇到结果不明的外部操作，请先核对，再决定是否继续。

### Git 操作中断

网页的“Git → 独立工作树 → 工作树操作记录”或 `worktree receipts` 可以查看最近 64 次写入。若出现 `outcome_unknown`，先检查主目录和独立目录中的 `git status`、`git diff`、`git diff --cached`、`git log -1` 与 `git worktree list`。对比记录中的起始提交和实际分支。失败退出也可能留下新分支、暂存内容或索引锁。确认没有仍在进行的操作，保留原有改动，根据现场选择“已应用”“未应用”或“部分应用”。切勿因超时直接删除索引锁。

命令行使用 `worktree acknowledge <记录 ID> applied`，另外两种结果是 `not-applied` 与 `partial`。核对只登记结论，不会自动回滚、清理锁或重发命令。待核对记录会暂停同一数据目录内该项目的后续工作树写入和验证。另开的 Git 客户端及外部编辑器仍可更改现场。

### 预览与创建合并请求

在可信宿主的用户目录下建立 `pulls.json`。用实际的绝对项目根目录、同一仓库已存在的本地和远程分支、专用令牌环境变量名替换示例。目标配置只能由本机用户维护。令牌填在启动进程的环境中，不写进配置、项目、会话或请求文字。这里不需要模型服务的密钥。

```json
{
  "review": {
    "workspace": "C:\\work\\sample",
    "owner": "example",
    "repo": "sample",
    "base": "main",
    "token_env": "CODEAGENT_PR_SAMPLE"
  },
  "team": {
    "workspace": "C:\\work\\sample",
    "owner": "team",
    "repo": "sample",
    "base": "main",
    "token_env": "CODEAGENT_GITEA_TOKEN_TEAM",
    "gitea_origin": "https://git.example.org",
    "gitea_draft_prefix": "WIP:"
  }
}
```

- `review` 使用 [GitHub 的合并请求接口](https://docs.github.com/en/rest/pulls/pulls#create-a-pull-request)，服务地址固定。会检查本地和远程的目标提交、源提交及已有请求。
- `team` 使用 [Gitea API](https://docs.gitea.com/development/api-usage)。地址只接受规范 HTTPS 源，不含路径或末尾斜杠。单机测试可使用 `http://127.0.0.1:端口` 配合 `CODEAGENT_GITEA_LOCAL_` 开头的独立变量。请按服务器的 [草稿标题前缀配置](https://docs.gitea.com/administration/config-cheat-sheet) 设置 `gitea_draft_prefix`。预览会显示将发送的完整标题。服务端规则变化可能影响草稿状态，提交后还会校验返回结果。未配置前缀时只能明确选择正式请求。Gitea 最多核对十页、每页二十项，超过上限需先手动核对。
- 此操作需可信主机、工作区写入、读取、检索、执行和网络权限。不会自动推送、合并或重试。两端必须是同一仓库的已提交分支。请勿将机密贴入标题和说明。提交前请确认该仓库的 CI、通知及审批流程符合预期。

在工作台的 Git 面板点「新建合并请求」，也可输入 `/pr`。核对具体服务地址、提交与文件统计后再确认。命令行可保存以下内容为 `proposal.json`。

```json
{"target":"team","head":"fix/format","title":"保留文件行尾","body":"新增换行回归测试。","draft":true}
```

先运行 `pr list` 和 `pr preview proposal.json`。确认目标与文字后，在十分钟内用返回的 `scope_sha256` 执行 `pr create proposal.json --approve <摘要>`。每次写入只消耗一次授权。请求发出后若断线，先查 `pr receipts` 和 `pr status <摘要>`，再选择 `pr reconcile <摘要>` 只读核对。相同分支的已存在请求也可能属于他人。

## 快速排错

| 现象 | 核对内容 |
| --- | --- |
| 无法输入或启动 | 先运行 `--version` 和 `doctor`。终端模式需要交互式控制台。没有图形会话可用 `ui --no-open`，在可信浏览器打开输出的私有地址 |
| 网页无法访问 | 确认服务仍在，使用新链接，保留地址片段，不要混用上次的令牌。禁止把浏览器持有的完整链接写入工单 |
| 审批失效、会话只读 | 核对 `config explain`、当前模式、数据目录、组织策略、配置指纹、文件摘要和正在写入的其他会话 |
| 检查执行失败 | 查看 `verify --last`、退出码、stdout 和 stderr 的 artifact。输出截断时只在可信环境取回完整数据 |
| 对话卡住 | 看任务是否等待审批或用户回答。核对预算、模型服务和上下文用量。长会话可先固定关键目标再压缩 |
| 模型或程序记录失效 | 确认文件来源与版本。清除设置页的本机路径记录后手动重新选择。不要从项目或聊天里复制未知程序路径 |
| 需要报告问题 | 附上系统、程序版本、命令名、错误码、时间和脱敏摘要。不要直接发送原始日志、会话、模型键、工作台链接或客户项目 |
