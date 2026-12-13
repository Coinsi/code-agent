# CodeAgent 能力对照与使用说明

> 本文记录当时的功能与限制。预览版请看[下载与启动](../README.md#下载与启动)和[逐项验收](verification.md)。文内 `evals/runs/` 为本机记录，仓库仅保留核对摘要。

2026 年 12 月 9 日。对照范围是本地编码 Agent，同时列出主流产品延伸到编辑器和云端的能力。CodeAgent 已经可以在一次任务中读代码、改文件、运行测试、审查差异，再从已有会话继续工作。所有产品运行证据来自 Windows。模型决策由本机确定性服务提供，真实模型调用次数为 0。

## 对照依据

| 参照产品 | 用来对照的公开工作流 | CodeAgent 当前对应入口 |
| --- | --- | --- |
| Codex | 终端任务、非交互输出、恢复、分叉、审查、扩展与审批。[官方 CLI 说明](https://learn.chatgpt.com/docs/codex/cli) | `chat`、`exec`、`resume`、`fork`、`review`、MCP、严格审批 |
| Claude Code | 项目说明、技能、子代理、生命周期钩子和插件包。[功能总览](https://code.claude.com/docs/en/features-overview) · [Hooks](https://code.claude.com/docs/en/hooks) · [Plugins](https://code.claude.com/docs/en/plugins) | 目录规则、`skills`、并行只读调查、两个轮次钩子、本地技能包 |
| Cursor | 在编写代码前搜索与制订计划，利用仓库规则和工具推进任务。[Agent 使用指南](https://cursor.com/blog/agent-best-practices) · [Plan Mode](https://cursor.com/blog/plan-mode) | 正则、glob、只读 `plan`、`update_plan`、工作区编辑与测试、常驻规则 |
| GitHub Copilot | 在 IDE 内发起可使用工具的任务、自定义仓库指令并检查改动。[IDE Agent](https://docs.github.com/en/copilot/how-tos/copilot-in-your-ide/use-copilot-agents/use-agent-mode) · [自定义能力](https://docs.github.com/en/copilot/reference/customization-cheat-sheet) | VS Code 命令、选区或当前文件、工作树审查、仓库说明。云端开 PR 和远程任务仍有缺口 |

## 运行一项任务

从 [配置示例](../config.example.toml) 开始。Windows 在 `%LOCALAPPDATA%\CodeAgent\config.toml` 读取全局配置，也可传 `--home`。项目可以通过 `.codeagent/config.toml` 收紧全局权限。以下示例假定 `codeagent` 在 PATH 中，也可以直接使用构建出的 `target/debug/codeagent.exe`。

```powershell
codeagent plan "找出订单校验的入口，给出修改计划"
codeagent exec "修复失败用例并运行相关测试" --file src/orders.rs --format ndjson
codeagent review "关注刚才的改动是否破坏旧数据兼容"
codeagent sessions
codeagent resume last "把上一轮发现的问题解释给我"
codeagent fork last "沿用同一上下文，评估另一个实现"
codeagent compact last
```

`chat` 和无子命令启动都进入行式多轮终端。支持 `/new`、`/resume`、`/fork`、`/sessions`、`/compact`、`/plan`、`/review`、`/diff`、`/exit`。普通终端可以逐次批准工具请求。脚本执行遇到审批会返回退出码 3。会话按 CodeAgent home 和当前工作目录查找，`last` 按最近修改时间选择。未结束的轮次可以分叉出已提交的对话前缀。进程退出后，后台终端会关闭。

工作区工具包括按行读取、按 glob 列文件、正则搜索。搜索跳过隐藏目录、忽略文件和目录链接，返回文件名、行号、截断标记。计划和审查轮次关掉编辑、宿主命令、容器命令、MCP 和子代理。审查会向模型交付 Git 暂存差异、未暂存改动和未跟踪文本，在超出大小预算时报告原因。支持显式传 `--file`、`--image`、`--skill`、`--output-schema`，以及从标准输入读取提示。

## 模型与结构化输出

| `provider.protocol` | 端点和方式 | 当前覆盖 |
| --- | --- | --- |
| `responses` | 在 `base_url` 下请求 `/responses`，使用原生流 | 文本、函数和自由格式工具、工具结果、内联图片、输出 schema |
| `chat_completions` | 在 `base_url` 下请求 `/chat/completions`，完整 JSON 响应 | 文本、工具调用与结果、兼容图片与结构化输出映射、用量字段 |
| `anthropic_messages` | 在 `base_url` 下请求 `/messages`，完整 JSON 响应 | 系统指令、文本块、`tool_use` 和 `tool_result`、图片与输出配置映射、停止原因 |

兼容适配器与 Rust 引擎在同一进程内，通过每个运行独有的回环地址传递已解析事件。外部提供商凭据只发送到配置的端点。适配器在完整响应解析通过后分发工具，遇到长度截断、未知内容块或非法工具参数会终止该轮。供应商原生增量流、思考块、缓存续接语义和真实服务兼容程度仍需分别验证。协议细节见 [Anthropic Messages](https://platform.claude.com/docs/en/api/messages/create) 和 [Chat Completions](https://platform.openai.com/docs/api-reference/chat/create)。

`--output-schema schema.json` 会在发请求前检查 schema，同时在收到最终回答后本地校验。支持 `type`、`properties`、`required`、`additionalProperties`、`items`、`enum`、`const`、`anyOf` 以及标题、描述。错误响应返回 `invalid_structured_output`。该子集以外的约束会在启动前报错。

## 网页检索与引用

在可信全局配置启用 `features.web=true` 和 `sandbox.network=true`，工具权限至少为 `read_only`。`web.search_url` 可指定支持 SearXNG JSON 格式的搜索端点，`web.allowed_origins` 填写允许读取的来源，例如 `["https://docs.python.org"]`。搜索返回标题、摘要和来源链接，读取返回最终 URL、MIME、UTF-8 正文及截断标记。每一步重定向都重新检查来源，工具请求使用独立客户端。HTML 以源码交付。搜索服务部署、登录网站和浏览器渲染另有环境依赖。[SearXNG 搜索接口](https://docs.searxng.org/dev/search_api.html)

## Docker 和权限

以下配置适用于本机已有 Linux Docker 镜像的环境。工具执行需要显式授权。生产模型配置独立放在 `[provider]` 中。

```toml
[sandbox]
required = true
docker_image = "alpine:latest"
network = false

[tools]
execution = "workspace_write"
approval = "strict"

[features]
exec = true
read = true
search = true
```

镜像必须已经存在于本地，启动时解析到镜像 ID。每次命令使用单独的容器，将工作区挂载在 `/workspace`，以 UID 65534 运行，根文件系统只读，移除 capabilities。只读 profile 将工作区也挂载为只读。网络关闭时容器只具有回环接口。文件读取和搜索由宿主按路径边界执行。宿主还负责 Git、模型网络、会话和明确选择的附件。Linux 上工作区的写权限需允许该 UID 写入。本轮验证平台为 Windows 上的 Docker Desktop Linux 容器。原生 Linux、macOS、Windows 内核沙箱及针对恶意并发文件替换的防护需要另行验收。

## 项目上下文与扩展

### 对话压缩和项目记忆

- **继续同一段对话**。对话接近模型的上下文上限时，引擎可以自动请求摘要，并带着摘要和当前项目规则继续。手动触发用聊天中的 `/compact`，或从终端运行 `codeagent compact <会话 ID 或 last>`。省略参数时选择当前目录最近的会话。用 `resume` 可以在重启后继续。原始对话和压缩记录都可以从 `history --thread <会话 ID>` 查阅。全局配置中的 `provider.auto_compact_token_limit` 可设置提前触发的 token 数，默认取模型元数据。
- **让新对话记得项目约定**。在全局配置的 `[features]` 节开启 `memory = true`，即可用 `codeagent memory set 测试约定 "提交前运行单测"` 保存，`memory list` 查看，`memory forget 测试约定` 删除。模型有当前目录的读取权限时，可通过 `recall_memory` 按关键字查找。记忆按规范化工作目录隔离。
- **让 Agent 维护笔记**。额外开启 `auto_memory = true` 后，每轮有读取权限的对话会收到一份约 4 KiB 以内的笔记预览，可按需读取全文。具备 `workspace_write` 权限的工作会话可调用 `remember_memory` 保存约定或更正已有笔记。更正需要提供已有值，避免其他会话的修改被覆盖。严格审批时会先询问用户。计划、审查和调查会话只读。两个记忆开关默认关闭。

### 项目规则与扩展工具

- `rules` 显示实际送入模型的规则。先应用仓库的 `.github/copilot-instructions.md`、`.cursor/rules/*.mdc` 中 `alwaysApply: true` 的规则，再从 Git 根到当前目录加载每层的 `AGENTS.override.md`、`AGENTS.md`、`CLAUDE.md` 中优先级最高的一份。Cursor 按文件选择规则仍待接入。
- `features.skills=true` 后，读取全局 `skills`、项目 `.agents/skills` 和 `.codeagent/skills`。模型可以查看技能名称与描述，按需调用 `read_skill`，用户也可以通过 `--skill` 显式加载正文。
- `features.plugins=true` 后，`plugins` 列出全局 `plugins/<目录>/.claude-plugin/plugin.json` 的本地包。配合技能开关可使用 `plugins/<目录>/skills/<技能>/SKILL.md`，完整名称为 `包名:技能名`。当前支持技能包这一部分，市场安装、升级、插件脚本及完整第三方插件兼容仍待开发。
- `features.subagents=true` 开放 `delegate_tasks`。每批 1–3 个调查并行运行，每轮最多 6 个。子任务使用同一个 CodeAgent 程序、单独会话和只读工具，父任务收到报告与会话 ID。子任务上下文由给它的题目、仓库规则和显式授权的只读工具构成。写入型协作、独立 worktree 合并、跨进程总 token 账本仍待开发。
- MCP 和生命周期钩子都由可信全局配置登记。因为它们在宿主运行，需要显式选择宿主执行、联网和 `workspace_write` 权限。MCP 只开放列入 `enabled_tools` 的 stdio 工具。钩子接收一条 JSON 的标准输入。`before_turn` 失败会在模型请求前终止，`after_turn` 收到终态，失败会反映在运行结果中。远程 MCP HTTP、OAuth、工具变更通知和逐工具钩子仍待产品验收。

```toml
[features]
mcp = true
hooks = true

[mcp_servers.localdocs]
command = 'C:\tools\localdocs.exe'
args = ["--stdio"]
enabled_tools = ["lookup"]

[[hooks.before_turn]]
command = 'C:\tools\check-project.exe'
args = ["--check"]
```

## VS Code

可以将 `target/codeagent-local-0.1.0.vsix` 安装到 VS Code，构建命令为 `python editors/vscode/package.py target/codeagent-local-0.1.0.vsix`。在用户设置的 `codeagent.executable` 填写本机 CodeAgent 可执行文件路径。在可信工作区打开命令面板，搜索 **CodeAgent**，可以提问、制订计划、审查工作树，或继续最近一次会话。扩展将选中的内容或当前已保存文件交给 CLI，以 Markdown 文档显示回答。Windows 编辑器内的运行取消和内嵌逐块接受差异仍待接入。

## 验收与剩余范围

含记忆和压缩的 Windows 版本通过了 15 组工作流、12 项安全回归、4 个 Responses 场景和 24 个 Rust 测试。三种模型协议均验证了手动压缩后续聊，Responses 还验证了达到阈值时的自动压缩、摘要中断后恢复，以及重启后用摘要续接。运行使用本地模拟模型。真实模型识别哪些约定值得保存、多轮压缩后能保留多少细节，仍需实测。本版验收索引（`evals/runs/memory-context-20261209/provenance.json`） · 工作流结果（`evals/runs/memory-context-20261209/cli/result.json`） · 上一版验收索引（`evals/runs/mainstream-20261209-release/provenance.json`）

运行 `python scripts/test-mainstream.py --evidence <新目录>` 可以用编译出的产品重跑测试。本地需要 Git、Windows 版 VS Code 和已有 `alpine:latest` 的 Docker，可通过 `--image` 指定其他带有 POSIX Shell 的 Linux 镜像。编辑器测试使用单独的用户数据和扩展目录。

云端后台 Agent、远程接管、自动开 PR、持久定时任务、原生浏览器操作、LSP 语义索引、全屏 TUI、工作树级撤销与多平台分发仍有缺口。真实模型能否自主选对工具、定位根因并在复杂任务上修复成功，需要另行用真实任务测量。各功能的原始条件和产品证据分别见 [120 项全量矩阵](feature-matrix.md) 与 [逐项验收状态](feature-status.json)。

