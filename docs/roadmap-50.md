# 50 项路线图实施与本地验收

> 本文记录当时的功能与限制。预览版请看[下载与启动](../README.md#下载与启动)和[逐项验收](verification.md)。文内 `evals/runs/` 为本机记录，仓库仅保留核对摘要。

2026-12-09。本批纳入上轮全部 42 项「计划中」，并补入 F003、F004、F010、F011、F030、F066、F083、F107。每个编号沿用 120 项原始矩阵。下表写明本批交付和完整验收还需要的条件。真实模型调用为 0。

按原矩阵的通过条件，本批有 **5 项通过、43 项部分通过、2 项实现中**。通过的五项是 F017 文件新建、删除与重命名，F030 会话管理，F063 检索索引失效，F072 旧版 HTTP+SSE 桥接，以及 F084 工作树差异检查、合并与复验。验收平台为 Windows，协议对端为回环夹具。两个实现中的条目分别是 Linux 和 macOS 原生隔离。

## 本地验收结果

- 最终 Windows 构建通过 15 组新增验收，留下 140 条编号命令记录。另行启动的会话、控制服务和压力测试记录在相应的专用文件中。逐组结果（`evals/runs/roadmap50-final-20261209/result.json`）
- 原有 15 组功能、12 项权限回归和 24 个 Rust 测试通过。记忆、压缩、真实 VS Code 扩展宿主和 Docker 均在功能回归中执行。原有功能（`evals/runs/roadmap-baseline-verified-20261209/result.json`） · 权限检查（`evals/runs/roadmap-permissions-verified-20261209/20261209T104020937793Z-3a4856b1/result.json`）
- 同一会话经过 30 个 CLI 进程连续续接。每次都验证了终态和轮次答案，单轮耗时中位数约 0.39 秒，采样到的进程树内存峰值约 107 MiB，结束时登记的子进程均已退出。时间来自本机回环模型。逐轮采样（`evals/runs/roadmap50-final-20261209/soak.json`）
- 固定的 4 个任务同时在本轮的两个构建上跑通。修复计算器的用例实际修改了源码并运行了 3 个单测。两个构建的离线运行时间与完整失败记录均可查看。任务对照（`evals/runs/roadmap-tasks-verified-20261209/summary.json`）
- Windows 包安装、损坏拒绝、升级和回退通过。升级和回退前后读回同一批 16 个会话 ID。本地固定上游的 4 道回归也通过。更新结果（`evals/runs/roadmap-update-verified-20261209.json`） · 上游回归（`evals/runs/roadmap-gates-verified-20261209.json`）
- 在 WSL2 Ubuntu 上直接检查了 bubblewrap 的 shell、只读系统文件、网络和 PID 命名空间。该环境缺少构建 Linux 产品所需的 Rust 与 C 工具链。macOS 仅配置了后端与 CI。WSL2 后端探测（`evals/runs/roadmap-wsl-namespace-20261209.json`）

Windows ZIP 包的 SHA-256 为 `d1d309b779e00bca4beed9ef708ff59dbda457d6597b310f220fad8b3cc912d2`。包内 CLI 的哈希和各项验收边界见运行记录。Windows 包（`evals/runs/roadmap50-final-20261209/codeagent-windows-x64.zip`） · 构建与验收记录（`evals/runs/roadmap50-final-20261209/provenance.json`）

## 文件、运行与会话

| 编号 | 可用能力与入口 | 验收范围及剩余边界 |
|---|---|---|
| F003 | 在第二个终端用 `control list/steer/cancel` 向指定线程的当前轮次发送指令 | 两个实际 CLI 进程完成补充输入和取消。等待原生工具或人工审批期间的及时中断仍需单独验证。 |
| F004 | 单轮时限、已报告的会话累计 token 上限、产品工具次数上限、任务队列尝试次数上限 | 超限返回结构化终态。按调用前计量的工具可执行硬次数上限。实际费用预算和实时流式 token 限制待接。 |
| F010 | HTTP 适配器保留上游状态，区分认证与服务错误，并可在 429/503 时按配置切换 | 模拟端点验证认证拒绝和服务不可用。跨协议退避、断流续接和 Retry-After 还缺覆盖。 |
| F011 | `model plan 模型名` 等命令按项目、端点和协议保存角色模型，续接时检查端点身份 | 离线请求验证了实际使用的模型。早期缺少身份记录的会话走兼容路径，跨供应商历史迁移待做。 |
| F012 | Chat Completions 和 Messages 适配器可在同一端点使用 `model fallback 模型名`，每次请求最多回退一次 | 回退事件含初始模型、备用模型和状态码。已测 Chat 503 后成功并核对 401 不重试。Responses 流式回退及真实计费待验。 |
| F017 | `edit create/replace/delete/rename` 和模型工具 `edit_file`。修改已有文件须提供先前读取的 SHA-256 | 已验证文件字节、重命名两端、撤销、权限拒绝和保留后续编辑。单文件原子替换，多文件意图单独持久化。 |
| F019 | `terminal` 在原生伪终端运行程序，可设置行列、输入、等待并读取退出码 | Windows ConPTY 实际收发和退出。Unix PTY 及跨命令重新附接待验。 |
| F023 | `worktree stage/commit/compare/merge/pr-preview` 管理本地分支和提交 | 实际 Git 提交、快进合并和脏树拒绝通过。本地可生成 PR 预览，远端创建 PR 尚未接入。 |
| F027 | `lsp` 调用已登记的语言服务，支持符号、定义、引用和诊断请求 | 在真实 HTML、CSS 服务验证符号和修改后刷新。各服务对定义、引用和诊断的完整支持需逐项验收。 |
| F030 | `session search/rename/archive/restore` 支持中文、内容搜索和分页，常规列表与 `resume last` 排除归档会话 | 验收覆盖导出、新建、跨进程恢复、归档和恢复后的会话 ID。 |
| F034 | `checkpoint` 显示单次文件操作的前后版本和文本差异，`rewind` 逐文件检查冲突 | 已测路径属于 `edit` 和 `edit_file`。原生 `apply_patch`、任意 shell 和外部副作用尚无统一快照。 |
| F035 | 文件编辑记录 `pending/applied/undo_pending/undone`，任务在执行前保存意图 | 复现部分重命名和结果未知的任务，恢复时保护现有文件。任意外部工具的执行意图、断电持久性尚未完整验收。 |
| F037 | `session export/import-preview` 提取对话消息、遮盖常见凭据模式、校验版本并预览 | 用当前内核实际消息验证。导入预览能读文本，附件打包、完整诊断包和可续接导入待补。脱敏仅覆盖已定义的模式。 |
| F038 | `backup` 为会话标题与归档信息建立校验过的版本，恢复前校验对象 | 实测备份与恢复。完整历史、工作区文件、索引迁移和磁盘满故障尚未覆盖。 |
| F039 | `artifact put/get` 存储并检查 SHA-256、长度和对象内容，编辑、文档与截图复用同一对象库 | 已测读取的原始字节。当前保留全部对象，引用追踪、按策略清理和 MIME 元数据待补。 |
| F040 | 写入型会话和直接文件编辑共享操作系统锁，控制指令绑定线程、运行实例和轮次 | 实际并发进程验证写入冲突。进程退出后由操作系统释放租约。跨产品 home 和绕过产品的外部写入不在此锁范围内。 |
| F047 | `sandbox.native=true` 在 Linux 选择 bubblewrap。受控 runner 与模型调用共享执行入口 | 已提供平台测试覆盖工作区写入、外部文件和网络。Windows 验证了缺少原生后端时拒绝执行。Linux 产品二进制仍待运行。 |
| F048 | macOS 原生后端采用 sandbox-exec 和独立工作区策略，同一平台测试接入 CI | 尚无 macOS runner 执行记录。Windows 上的运行结果不计入 macOS 验收。 |
| F063 | `search` 优先精确文本，再按词频余弦排序。缓存按文件内容哈希保存，每次在当前工作区枚举 | 已测内容改写、重命名、删除、精确行号和词项相似检索。大仓库扫描受字节与条目预算限制。 |

## 工具、扩展与协作

| 编号 | 可用能力与入口 | 验收范围及剩余边界 |
|---|---|---|
| F066 | `mcp <服务> <操作>` 支持 2025 初始化和会话头、2026 按请求声明版本并发现能力、JSON/SSE 响应 | 两版分别在回环服务验证。模型内置 MCP 路径使用固定内核，其协议覆盖仍需独立验证。 |
| F068 | HTTP MCP 支持资源列表、读取、模板列表、提示词列表和带参数取提示词 | 回环服务器验证请求和返回内容。多页游标自动遍历、嵌入资源和跨服务模板展开待补。 |
| F069 | HTTP 服务可指定专用 bearer 环境变量，连接区分认证失败，禁用重定向 | 已测授权与 401。OAuth 授权、刷新、交互取消和真实远端互操作待做。 |
| F070 | MCP 命令接收进度，并对 2025 请求在超时或取消时发送通知，结束后关闭会话 | 回环长请求验证了进度、超时和服务端收到的取消通知。结果在 CLI 结束时汇总，实时 UI 和网络重连待补。 |
| F071 | 2025 任务操作与 2026 Tasks 扩展分别检查能力。2026 查询通过逐请求声明扩展 | 已测扩展状态查询与不支持的能力拒绝。sampling、elicitation、多轮输入与完整任务生命周期待补。 |
| F072 | `mcp … --legacy-sse` 在当前 CLI 进程内通过旧 SSE 流获取同源 POST 地址，进程退出时连接关闭 | 独立夹具验证初始化、携带凭据的同源 POST 和工具列表。另一个回环服务验证跨来源端点遭拒，收到的请求为零。外部旧服务的兼容性仍需按服务验证。 |
| F076 | `package install/enable/disable/rollback/uninstall` 管理本机声明式技能包 | 实测两个版本的切换、回退、停用和卸载。在线注册表、签名与可选数据清理待补。 |
| F083 | `worktree create` 产生独立 Git 工作树，worker 可通过自己的 `-C` 使用普通产品写入入口 | 实测 worker 改文件时原树保持原样。自动分配写入型子代理和跨平台并发验收待补。 |
| F084 | `worktree compare/verify/merge` 检查变更，按已验证的提交快进合并，再在主工作树运行同一测试 | 实测失败测试、脏原树和成功合并。合并后的测试输出包含主工作树路径、提交和退出码。需要手工解决的分支分歧保留给操作者。 |
| F085 | `job retry/reconcile` 管理失败和结果未知的步骤，工作树清理会检查未提交文件 | 已验显式恢复后重试。进程树和外部副作用的父任务取消传播待补。 |
| F087 | `job run/pause/resume/status` 持久化完成、暂停、阻塞、等待和预算耗尽 | 已验证有限尝试次数与依赖报告。完成判定基于步骤成功，开放式目标的独立质量判断待补。 |
| F088 | DAG 校验循环和重复节点，调度器获取工作者锁。步骤可接收前置报告及用户留言 | 实测多步真实 CLI 子进程。当前每个任务串行执行，动态团队与多 worker 并行调度待补。 |
| F092 | `chat` 支持 `/paste` 到 `/send` 的多行输入、`/history` 和 `/complete` | 已测 UTF-8 中文、换行和命令补全。原生输入法组合态、窄终端布局与跨重启输入历史待验。 |
| F095 | `usage` 读取会话实际记录的 token 样本、时间和线程，未知费用保持 null | 已测离线 token 样本。逐模型定价、费用面板和子任务汇总待补。 |
| F098 | `serve rpc` 提供版本协商、会话查询、文件读取、搜索和运行控制 | 通过真实 stdio 验证了握手、错误和权限拒绝。流式订阅、审批通道、重连回放待补。 |
| F100 | `desktop` 在 Windows 打开原生项目查看器，显示会话、差异、文件和设置。`--snapshot` 输出同一数据 | 实测创建和关闭 Win32 窗口、四个视图的数据。采用 Win32；跨平台交互客户端、内嵌终端和会话编辑待补。 |

## 验收、发布与其他入口

| 编号 | 可用能力与入口 | 验收范围及剩余边界 |
|---|---|---|
| F105 | `scripts/benchmark.py` 固定四个任务、超时、数据集指纹和每题证据，可对比参考报告 | 本机修改了真实样例文件并运行测试。模型决策为脚本，真实模型和与主流产品的同题质量比较尚未执行。 |
| F106 | `test-roadmap.py --only soak --turns N` 在同一线程持续发起新进程续接，检查终态、序号、历史和进程采样 | 本机完成 30 轮并记录耗时、采样峰值及遗留子进程。数小时常驻进程的泄漏和长期负载待验。 |
| F107 | CI 增加 Windows、Linux、macOS 构建与平台检查。`package-release.py` 生成按系统架构校验的安装包 | 当前机器验证 Windows 安装与启动。三系统干净机器、签名发行和远端 CI 记录尚缺。 |
| F108 | 本地安装器校验外部提供的包摘要、内部二进制、版本和架构，原子切换激活记录并支持回退 | Windows 使用两个不同的真实构建验证升级、原会话可读、损坏拒绝和回退。联网渠道和签名密钥轮换待接。 |
| F110 | `check-upstream.py` 核对上游提交、树与文件校验值。`--current` 验证固定版本，`--regress` 在独立副本测试其他候选 | 固定版本执行了 Rust、产品构建、协议与历史、权限四项回归。本地仅有这一个提交，缺少不同候选版本的升级演练。 |
| F111 | `serve control` 监听回环地址，使用专用 bearer 验证身份后可查询、补充和取消本机会话 | 验证了鉴权、跨来源拒绝以及本机控制。外网中继、设备配对、逐用户授权和断线重放待接。 |
| F112 | `runner docker` 在配置的本地镜像执行命令，`runner ssh` 使用已登记目的地和严格主机密钥验证 | Docker 真实执行并检查输出。SSH 仅验证权限拒绝，尚无远程主机、文件同步及端口转发验收。 |
| F113 | `job tick/serve` 读取磁盘任务，支持 UTC 开始时间、重复间隔、错过触发合并和总尝试预算 | 实测一次调度后持久化下次触发时间并阻止立即重跑。系统自启、通知和人类时区表达式待接。 |
| F114 | `browser` 在独立 Chromium 配置中渲染本地页面，保存截图、最终 DOM 及控制台日志 | 真实 Chrome 执行页面脚本并生成 PNG。当前输入为单个 HTML 文档，登录、点击、跨页和相对资源处理待补。 |
| F115 | `document` 提取 Markdown 标题，`transform` 调用管理员登记的转换器，结果按哈希保存 | 实际子进程转换和字节校验通过。托管生成服务、进度和成本核算尚未接入。 |
| F116 | `serve mcp` 以 stdio 提供只读工作区工具、资源、提示词和受限计划入口 | 已验真实客户端请求格式、读取响应和未知方法。外部 SDK、并发取消与交互审批待补。 |
| F117 | `app-view` 把工作区 HTML 嵌入受限 iframe，输出独立 HTML artifact | 已检查沙箱属性和无脚本权限。交互式 MCP Apps 消息协议、工具授权与来源协商待接。 |
| F118 | 复用全局配置权限上限，`audit` 导出固定字段的时间、事件类型及线程标识 | 已测项目配置越权拒绝及审计字段。组织身份、集中策略下发、签名日志和集中留存待补。 |
| F119 | 本地检索支持稀疏词频向量相似度，可用 UTF-8 文本，不要求外部模型 | 已用词序不同的查询验证检索。训练型语义嵌入、语音、移动客户端及效果对照尚缺。 |
| F120 | `workflow` 运行有版本和步数上限的只读 JSON 工具序列，每步复用原有工具权限 | 已测文件读取、搜索、结果溯源和拒绝未开放的方法。通用代码执行、运行中取消和持久化逐步审计待补。 |

## 从 CLI 复现

常用入口可通过 `codeagent --help` 查看。直接文件编辑要求全局配置启用 `features.patch`、`features.read` 和 `tools.execution = "workspace_write"`。已有文件可通过 `artifact put` 或模型的 `read_file` 获得当前版本的 SHA-256。

```powershell
codeagent edit create note.txt --text "draft"
codeagent checkpoint
codeagent checkpoint <操作ID>
codeagent rewind <操作ID>
codeagent session search --text "预算"
codeagent usage
```

任务文件的 `needs` 引用同文件内的步骤名。`max_runs` 是整项任务含重试和重复调度的总预算。工作者以只读 `plan` 运行，在后续步骤输入中附上前置步骤报告。`job serve` 要求进程持续运行。

```json
{
  "max_runs": 4,
  "timeout_secs": 60,
  "steps": [
    {"name": "inspect", "prompt": "定位订单校验入口"},
    {"name": "review", "prompt": "检查该入口的边界条件", "needs": ["inspect"]}
  ]
}
```

```powershell
codeagent job create job.json
codeagent job run <任务ID>
codeagent job status <任务ID>
```

外部工具注册在全局 CodeAgent home 的 `integrations.json`，条目形如 `{"css":{"command":"绝对路径","args":["语言服务脚本","--stdio"]}}`。外部可执行程序需要全局授权的宿主执行权限。浏览器、LSP、转换器和工作树测试使用相同登记机制。原生 Unix 后端需要 `sandbox.required=true` 和 `sandbox.native=true`，Linux 另需本机 bubblewrap，且运行环境允许创建其使用的命名空间。

MCP 的 2025 和 2026 客户端在会话初始化与任务能力声明上走各自协议，扩展按能力启用。[2025 Tasks](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/tasks) · [2026 版本与兼容](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning) · [Tasks 扩展](https://modelcontextprotocol.io/extensions/tasks/overview)
