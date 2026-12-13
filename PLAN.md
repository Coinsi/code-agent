# Rust CodeAgent 复刻总计划

编制日期：2026-10-23。保留最初的目标范围和阶段出口。2026-12-14 已进入本地预览版验收，最新支持平台、安装方式和证据见 [README](README.md) 和[开发记录](docs/implementation-status.md)。

## 1. 目标与口径

在本目录建设一个自己的 **Rust 编码 Agent**：能理解项目、搜索和编辑代码、执行命令与测试、管理长会话、接入模型和工具，并具备可扩展、可恢复、可观测的运行机制。

用户已确认没有原项目源码，因此本计划采用 **Codex + Claude Code 的公开能力并集**作为参考基线，不声称已经盘点或逐行还原某个现存 codeagent。用户原文中的“claude codex”按 Claude Code 理解。

“复刻”以可观察行为和真实任务结果为标准：能否完成修改、测试、恢复、审批和协作，而不仅是界面上有同名按钮。全部功能列入[覆盖矩阵](docs/feature-matrix.md)，按阶段交付，不把首个聊天 Demo 当完整产品。

范围约定：

- **Rust 必须覆盖**：Agent 内核、CLI/TUI、配置、工具执行、权限、存储、MCP、扩展运行时、本地服务与调度。
- 模型通过合法可用的 API 或本地模型服务接入；不训练或复制 Codex/Claude 的模型，不依赖获取闭源源码。
- CLI/TUI 为第一交付面；IDE、桌面、远程和自动化进入完整路线图。
- IDE 薄客户端若受宿主要求使用 TypeScript，只承担 UI/协议适配；默认桌面方案采用 Rust egui/eframe。若未来选择 Web/Tauri，需单独记录其前端语言，不隐称全栈纯 Rust。
- 首先支持 Windows 原生 PowerShell 和 Windows Terminal，同时建立 Linux CI；macOS 在 v1.0 前完成核心功能与隔离验收。
- 初始方案阶段仅创建计划。后续用户已授权开始实现、获取固定源码和准备 Rust 工具链；当前执行状态见开发记录。真实模型调用须有明确配置，fixture 不能替代其验收。

## 2. 技术路线：Codex Rust 派生版 + 自有产品层

**采用固定版本 Codex Rust workspace 作为实现基础，通过自有 EngineAdapter 隔离上游，在其扩展点实现 CodeAgent 的产品功能。** 最终分发自己的二进制，运行不要求用户另装 Codex CLI 或 Claude CLI。

本次核验的参考 commit 为 `a3d93e1e692f1144cf8685175a5d1f6bf7294f57`。源码中已有核心运行时、TUI、命令执行、MCP、扩展、历史和沙箱模块；这仅证明实现入口存在，尚不证明本产品已构建或验证。[源码与选型依据](docs/references.md)

选择此路线的原因是功能覆盖优先：从零编写所有会话、PTY、取消、压缩、权限、恢复与协议细节，成本明显更高。不会一开始强行抽出少量上游 crate 并假设它们具有独立稳定 API。

实施规则：

1. 固定上游快照、构建工具链、依赖锁文件和 feature flags，保留许可/NOTICE/第三方声明。
2. 使用独立产品名称、配置目录、数据目录和凭据命名，避免写入用户现有 `.codex` 或 `.claude` 数据。
3. 优先通过扩展注册、provider 适配和 EngineAdapter 增加能力；确实需要修改核心时，将补丁按主题隔离并配回归测试。
4. 上游升级先在验证分支执行契约测试、数据迁移和真实任务回归，再更新基线；模型名称、价格和私有服务地址不硬编码。
5. 不直接继承所有账号/云端/实验性功能。M0/M1 建立可启用功能白名单：尚未经过产品 policy/state/adapter 验证的入口不注册或明确拒绝，旧配置不能绕过。到对应阶段通过产品二进制回归后才开启；缺失依赖的功能显示明确状态。
6. 仅当 M0 证明某个上游边界无法支撑需求时替换该模块；整体从零重写属于需记录依据的架构变更，不作为默认双线开发。

## 3. 版本目标

| 版本 | 阶段 | 应达到的结果 |
| --- | --- | --- |
| 技术基线 | M0 | 固定源码可编译，最小模型/工具链可运行，Windows 与多模型主要风险有验证结果 |
| v0.1 可日常使用 | M1–M3 | CLI/TUI、读搜改跑测、权限与隔离、会话恢复、上下文压缩、三类模型协议、基础 Git 与后台命令 |
| v1.0 完整编码工具 | M4–M5 | MCP、Skills、Hooks、插件、子代理、worktree、LSP、记忆、完整评测与分发 |
| 产品扩展版 | M6–M7 | IDE、Rust 桌面、远程控制/执行、自动化、浏览器及高级工具接入 |

P0 是 v0.1 必做，P1 是 v1.0 必做，P2 是后续产品覆盖，P3 是可选探索。所有层级都登记在矩阵中；延期需说明原因，不能用 MVP 的范围掩盖完整目标。

## 4. Rust 模块与依赖边界

以下为**目标逻辑模块及拟新增 crate**，不要求把已有上游模块全部重写一遍。M0 确定最终物理目录；既有 `codex-rs` workspace 保留原有依赖关系，自有模块增量加入。

| 自有模块 | 主要职责 | 上游候选复用点 |
| --- | --- | --- |
| `codeagent-protocol` | 产品命令/事件、版本、DTO、错误分类、JSON Schema | protocol、app-server-protocol；产品协议与上游版本做显式映射 |
| `codeagent-engine` | EngineAdapter、运行生命周期、上游事件转译、扩展注入 | core/core-api、runtime-agent-instance、ext/extension-api |
| `codeagent-config` | TOML、profile、作用域、来源、密钥引用、能力开关 | config 及模型配置入口；隔离用户数据命名 |
| `codeagent-providers` | Responses、Anthropic Messages、OpenAI-compatible 适配 | model-provider 等；验证语义后复用，不假定原生 Anthropic 已兼容 |
| `codeagent-policy` | 权限决策、审批绑定、实际隔离能力、信任与规则追踪 | execpolicy、sandboxing、network-proxy、平台 sandbox |
| `codeagent-tools` | 工具注册、schema、文件/命令/Git/Web/图片/LSP 适配 | tools、apply-patch、file-system、file-search、exec-server、utils/pty |
| `codeagent-state` | 会话与执行记录的统一访问、产品元数据、迁移、导出 | rollout/history/thread-store/state；保留单一权威写入链 |
| `codeagent-extensions` | Skills、Hooks、插件、MCP 兼容层与加载审计 | skills、hooks、plugin、rmcp-client、ext/* |
| `codeagent-cli` / `codeagent-tui` | 命令行、headless、终端展示与输入 | cli、exec、tui；不在 UI 里复制 Agent loop |
| `codeagent-testkit` | fake provider/MCP、录制回放、故障注入、场景评测 | 上游测试 harness + 产品契约套件 |
| `codeagent-app-server` | M6 产品 RPC、客户端鉴权、订阅与重连 | app-server；先本地 stdio，远程另行验证 |
| `codeagent-desktop` / `codeagent-jobs` | M6–M7 Rust 桌面、本地调度与远程任务 | 复用同一协议与引擎，不建立第二套业务状态机 |

约束：协议层不依赖 UI/provider；UI 不能绕过 engine 直接执行模型工具；provider 不持有文件写入权限；所有能产生外部副作用的扩展经过 policy 和 runtime；子代理使用相同入口。

候选依赖优先沿用上游已验证版本：Tokio/tokio-util、serde/serde_json、schemars、reqwest/rustls、tracing、clap、ratatui/crossterm、PTY 封装、rmcp。SQLite 访问库沿用上游方案，避免同时引入两套 ORM。Git 首先使用明确 `argv` 调用系统 Git。具体版本与 MSRV 在 M0 锁定，不在计划阶段宣称最新版本组合已可编译。[Rust 与协议依据](docs/references.md#3-rust-与协议基础)

## 5. Agent 执行与模型接入

每轮执行顺序：接收输入 → 保存输入与配置快照 → 构建上下文 → 请求模型 → 组装并校验完整工具参数 → 权限判断 → 审批/执行 → 保存结果 → 验证任务 → 继续循环或结束。工具错误不是整个任务自动成功；任务结束须区分完成、失败、取消、预算耗尽和等待用户。

关键要求：

- 同一 thread 的权威状态由一个 writer/actor 更新，不同 thread 可并发；只读工具可并行，冲突写入要串行或工作树隔离。
- 流式 tool arguments 必须完整且通过 schema 校验后才能执行；不从半截 JSON 猜参数。
- 模型循环有步数、时间、token 和费用预算；费用无法估算时标为未知。上下文窗口和模型能力由配置/探测提供。
- `CancellationToken` 贯穿模型流、工具、MCP、hooks 和子代理；取消协程不等于回收进程树。
- Plan 模式只允许读取与规划工具，必须在执行层限制；编辑模式支持修改后 diff、测试和总结。
- 支持用户中途补充、排队输入、打断及继续；明确何时新建 turn、何时 steer 当前 turn。

### Provider 契约

统一表示包含文本、图片引用、tool call/result、结构化输出、用量及必要的 provider opaque 状态，而非只有 `role/content`。每个请求保存 provider/model、请求 ID、工具 call ID、完成原因、配置与原始用量。

| 协议 | 目标 | 必须单独验证 |
| --- | --- | --- |
| OpenAI Responses | 首个真实模型接入 | 文本与工具流、续接、结构化输出、图片、错误与 usage |
| Anthropic Messages | v0.1 原生支持 | content blocks、tool_use/tool_result、stop reason、缓存与必要 continuation 数据 |
| OpenAI-compatible Chat Completions | 第三方网关与本地模型服务 | tools/stream/usage/schema 实际子集；不能等同完整 Responses |

只使用 API Key、正式支持的 OAuth 或本地服务。模型价格与权限来自可更新配置；不假定个人订阅凭据可用于自建产品。模型切换必须验证历史转换；无法安全转换的厂商专用状态保留在原记录中，并明确要求新分支/摘要迁移。只显示服务实际返回的推理摘要，不声称获取私有思维链。

## 6. 会话、事件与恢复

核心对象：`Workspace`、`Thread`、`Turn`、`Item`、`ToolInvocation`、`Approval`、`Job`、`Subagent`、`Artifact`、`Usage`、`Checkpoint`。名称属于产品协议设计，映射到上游真实对象。

事件包含 `schema_version/event_id/thread_id/turn_id/item_id/seq/timestamp/causation_id`。同一会话序号单调；消费者可以去重、从序号恢复和分页读取。慢客户端有背压；可合并显示增量，但不能丢失终态、工具结果或审批事件。

| 对象 | 状态要求 |
| --- | --- |
| Turn | queued、running、waiting_approval、waiting_input、completed、failed、cancelled、interrupted |
| 工具调用 | proposed、validated、awaiting_approval、dispatched、running、succeeded、failed、cancelled、outcome_unknown |
| 后台任务 | 独立于 turn，运行期间能查询、等待、写 stdin、终止和回收；应用重启后的恢复范围另行声明 |
| 子代理 | 记录父子关系、目标、上下文来源、模型、预算、工作目录、权限上限和结果 |

**单一事实来源**：优先复用上游持久化链。`codeagent-state` 是统一门面，产品索引与 UI 视图可重建；不能同时维护两套互不一致的权威历史。若确需额外数据库，它只存自有元数据和带去重键的投影，不与引擎分别宣布同一工具“已完成”。

存储设计以 SQLite 本地事务与追加事件为基础，附件/长输出用 hash 引用独立 blob，保留完整内容及截断位置；具体落表沿用或扩展上游模型。备份、schema migration、磁盘满、损坏日志和附件缺失都要有错误路径。WAL 数据库不放共享网络盘。[SQLite WAL](https://www.sqlite.org/wal.html)

恢复约束：

1. 持久化执行意图后才 dispatch，工具结束后记录结果；必要时在上游执行入口补丁实现，而非只在 UI 侧记日志。
2. 崩溃发生在外部操作完成与结果落盘之间时，标记 `outcome_unknown`，检查实际状态或请求用户处理；不自动重放任意 shell/MCP 写入/提交。
3. 幂等工具可以带 idempotency key 重试；不承诺外部副作用通用 exactly-once。
4. 恢复审批时检查工具、完整参数 hash、cwd、文件版本、策略版本与有效期；参数变化导致旧审批失效。
5. 文件 rewind 只撤销本 Agent 可证明的修改，先检测用户后续改动；不自动 reset 整个工作树，不把文件回滚说成撤销远程副作用。
6. resume/fork 的正确性由恢复测试证明，不以“历史列表还能打开”作为验收。

M2 默认不承诺应用崩溃后重接原 PTY：恢复时把未确认退出的任务标为 interrupted/outcome_unknown，按进程创建身份核验后清理，禁止只按可能已复用的 PID 杀进程。需要跨应用重启继续运行的任务，在 M7 交由持久 supervisor 持有句柄并验证重连；不能仅保存 PID 就宣称可恢复 stdin。

## 7. 工具、权限和跨平台执行

基础工具：文件列举/读取/搜索、精确编辑/apply_patch、Shell/PTY、Git 状态与 diff、计划与用户输入、图片读取；扩展工具包括 WebFetch/WebSearch、LSP、MCP、子代理、浏览器与媒体服务。

执行入口统一完成：参数验证 → 真实路径解析 → 权限判断 → hook → 若参数改变则重新校验 schema、解析真实路径、执行 allow/ask/deny 判断并核算 sandbox capability → 生成当前动作的审批绑定 → 执行/隔离 → 输出限额 → 结果持久化。hook 不得在审批后修改动作却沿用原批准，也不能把明确 deny 的动作变成可通过普通审批放行的动作。

权限由 `allow/ask/deny` 与实际 sandbox capability 共同决定。安全策略的组织约束为不可放宽的上限；项目配置、技能、模型和远程工具不能提升此上限。普通偏好与安全约束使用不同合并规则；来源能通过 `config explain` 查询。

原生文件工具自身执行路径策略；Shell、hooks、LSP、MCP 子进程都显式绑定其执行策略。远程 MCP 服务的内部行为不能由本机 OS 沙箱控制，只能约束调用权限、凭据、目标和参数。MCP annotation 作为提示，不作为可信授权。

| 平台 | 交互执行 | 隔离策略与发布要求 |
| --- | --- | --- |
| Windows 原生 | PowerShell + pipes/ConPTY；验证中文、UTF-8/UTF-16、CRLF、引号、长路径 | 先验证固定上游 Windows 后端与设备前提；原生隔离未通过时不得标注为 sandboxed |
| WSL2 | Linux shell/PTY，明确 Windows 与 Linux 路径边界 | 验证 Linux 隔离及挂载目录访问范围，不自动扩大主机权限 |
| Linux | shell、进程组、PTY | 复用并验证上游隔离实现，覆盖 namespace/网络/读写约束失败路径 |
| macOS | shell、进程组、PTY | 核验上游平台策略、运行权限和文件/网络限制，不能直接套用 Linux 结论 |

Windows Job Object 负责进程树与资源生命周期，不是文件/网络沙箱。`sandbox.required=true` 且后端不可用时必须失败；允许用户显式选择有清楚标识的非隔离模式，但不静默降级。[Windows 依据](docs/references.md)

文件操作特别处理 symlink/junction、UNC、大小写、长路径、ADS 与检查后路径变化。Patch 绑定读取版本/hash，用户或其他代理改动后应报冲突，不能覆盖。非交互进程用 `program + argv`；只有确需 shell 语法时传脚本并记录解释器。取消必须验证孙进程和管道均已回收。

## 8. 上下文、扩展与多代理

### 上下文与记忆

加载 AGENTS.md 的目录作用域；CLAUDE.md 作为可开启兼容入口，同一目录冲突时显示明确优先级。上下文记录文件/指令/工具/技能来源和 hash，按重要性与预算组装。压缩保留用户约束、未完成工作、工具状态和关键证据，原始记录仍可检索；反复压缩失败应明确退出。

长期记忆支持查看、编辑、删除、关闭与工作区作用域，不跨项目默认泄漏内容；记忆和技能文本均不能自动成为权限授权。先做好精确搜索、路径检索与 LSP，再考虑向量索引。

### MCP 与插件

- MCP 优先 stdio 与 Streamable HTTP；实现固定版本和能力协商、认证、分页、工具变化、resources/templates/prompts、超时/取消/重连与健康状态。
- 2026-07-28 与 2025 系列协议的连接/会话语义不同，分别用 fixtures 验证；旧 HTTP+SSE transport 需要单列桥接策略。SDK 支持旧协议不等于支持所有旧 transport。[规范与 SDK](docs/references.md#3-rust-与协议基础)
- Skills 支持 SKILL.md、frontmatter、按需加载、资源相对路径、显式/自动触发；Claude/Codex 扩展字段逐项兼容，未知字段报告而非忽略重要语义。
- Hooks 覆盖 SessionStart/End、UserPromptSubmit、PreToolUse/PostToolUse、Stop 等事件，定义 JSON schema、超时、输出限制、失败策略、取消与防递归。
- 插件支持 manifest、命名空间、目录/Git/registry 安装来源、版本锁、启停、卸载与回滚；安装动作不隐式执行任意脚本。
- 提供 `plugin doctor`、`mcp doctor`、`skills explain`，显示加载来源、版本、路径、工具 schema 与生效配置，便于真实排错。

### 子代理和任务

实现 spawn/send/wait/cancel 的父子任务模型，隔离上下文、设定共享总预算与并发上限、明确错误传播。子代理只能继承相同或更窄权限。只读任务可共享工作区；并行代码修改默认独立 worktree，主任务汇总 diff、处理冲突并统一验证。工作树清理前检查未提交文件，保存可恢复结果。

协作团队、共享任务 DAG、跨会话调度作为进阶能力，不与基础子代理混在一起；需要独立验收死锁、循环依赖、孤儿任务与取消传播。

## 9. 用户入口与配置

以下是**拟定命令接口**，不是当前可执行的命令：

```text
codeagent                         # 交互 TUI
codeagent exec "修复失败测试" --json
codeagent resume <thread-id>
codeagent fork <thread-id>
codeagent review --base <ref>
codeagent config explain
codeagent models list
codeagent mcp list|doctor
codeagent skills list|explain
codeagent plugin install|list|disable|remove|doctor
codeagent doctor
codeagent app-server              # M6：产品协议
```

TUI 提供流式消息、工具状态、折叠输出、diff、审批、模型切换、输入历史、多行粘贴、文件引用、会话搜索、token/费用/预算。终端控制字符须过滤，不能让工具输出触发剪贴板等终端副作用。

Headless 模式 stdout 只输出约定 text/JSON/NDJSON，诊断走 stderr；无交互审批时返回 `approval_required`，不永久等待。统一退出码和错误对象，最终结果附修改文件、测试结果、未完成事项与 artifact 引用。

配置建议使用 `CODEAGENT_HOME`，Windows 默认 `%LOCALAPPDATA%\CodeAgent`，其他平台遵循对应配置/数据目录规范；项目配置 `.codeagent/config.toml`。API Key 仅引用环境变量或 OS credential store，日志、配置导出与备份默认脱敏。内置诊断检查 Git、shell、模型连通性、MCP、沙箱能力与目录可写性。

子进程环境必须显式构建：provider 与控制平面凭据默认不透传给 shell、构建脚本、hooks、LSP 或 MCP；每个扩展只注入其配置且获授权的凭据。环境过滤不等于完整隔离，所需文件/网络约束仍由真实 sandbox 执行。M2 用恶意测试脚本验证不能读取父进程中隔离的测试密钥。

M6 的产品 RPC 优先本地 stdio/受控 IPC，提供版本协商、事件重放、审批和多客户端一致性。上游 app-server 部分接口/transport 当前具有实验性限制，不能继承后直接宣传成生产远程服务。[官方协议](https://learn.chatgpt.com/docs/app-server)

## 10. 实施顺序、验收和完成定义

按 M0 基线 → M1 内核产品化 → M2 工具/权限/恢复 → M3 日常交互 → M4 扩展生态 → M5 协作与稳定版 → M6 多客户端 → M7 远程自动化推进。每个阶段的任务、时间估算与出口见[里程碑与验收](docs/roadmap-and-acceptance.md)。

必须同时通过两类验收：

1. **确定性系统验收**：mock 模型/MCP、流边界、路径、审批、取消、崩溃恢复、迁移、协议、打包；涉及丢数据、重复副作用、越权执行的测试必须全部通过。
2. **真实模型任务验收**：固定任务、仓库基线、模型与预算，完成 bug 修复、跨文件功能、重构、测试修复、长会话、Windows 命令与 MCP 工作流；记录成功率、耗时、工具调用、用量、费用和人工介入。

覆盖率按矩阵计算，分别报告完整覆盖、部分覆盖、平台受限和未实现；不能把“源码有模块”“mock 跑通”“CLI 返回成功”混同业务任务成功。已知限制必须进入发行说明。

完整编码工具版本的完成条件是：P0/P1 功能全部有可追溯验收证据，目标平台通过兼容矩阵，故障恢复与数据迁移可用，真实编码任务达到预先声明的门槛。P2/P3 独立报告进度，不计入首版完成率。
