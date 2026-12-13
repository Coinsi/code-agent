# 参考资料与架构取舍依据

核对日期：2026-10-23。优先使用官方文档与官方源码；动态文档后续可能变化。以下事实用于确定能力范围，具体 Rust 分层、阶段和验收阈值属于本项目设计。

## 1. Codex：可检查的 Rust 内核与协议

本次只读检查的源码快照：`openai/codex`，commit `a3d93e1e692f1144cf8685175a5d1f6bf7294f57`。实施时记录该快照的编译结果、平台要求、feature flags 和依赖锁文件；不要自动跟随 `main`。

| 编号 | 官方来源 | 已确认事实 / 本计划用途 |
| --- | --- | --- |
| O1 | [Codex 官方源码快照](https://github.com/openai/codex/tree/a3d93e1e692f1144cf8685175a5d1f6bf7294f57)；[Rust workspace](https://github.com/openai/codex/blob/a3d93e1e692f1144cf8685175a5d1f6bf7294f57/codex-rs/Cargo.toml) | Rust workspace 已包含 CLI、TUI、exec、核心运行时、app-server、MCP、存储、扩展和沙箱等模块。以此为候选基础，实际功能须运行验证。 |
| O2 | [Codex App Server](https://learn.chatgpt.com/docs/app-server) | Thread/Turn/Item 生命周期、事件、续接、中断和审批可通过客户端协议暴露。借鉴协议边界；本项目自定义协议需单独版本化，不能自动宣称 wire-compatible。 |
| O3 | [Agent approvals & security](https://learn.chatgpt.com/docs/agent-approvals-security) | 审批策略与 OS 沙箱是不同层；不同操作系统使用不同隔离实现。用于统一执行入口与权限验收。 |
| O4 | [Windows sandbox](https://learn.chatgpt.com/docs/windows/windows-sandbox) | Windows 实现存在后端、设备、安装及策略前提；不能因上游有实现就声称所有 Windows 环境等价支持。 |
| O5 | [MCP](https://learn.chatgpt.com/docs/extend/mcp) | 外部工具连接、配置和认证属于编码 Agent 的扩展面。 |
| O6 | [AGENTS.md](https://learn.chatgpt.com/docs/agent-configuration/agents-md) | 项目与目录指令需要作用域与加载规则；用于设计指令来源追踪。 |
| O7 | [Subagents](https://learn.chatgpt.com/docs/agent-configuration/subagents) | 子代理需要角色、上下文、模型与工具限制，并纳入调度。 |
| O8 | [Build skills](https://learn.chatgpt.com/docs/build-skills) | Skills 作为可复用指令与资源，按需发现和加载。 |
| O9 | [Non-interactive mode](https://learn.chatgpt.com/docs/non-interactive-mode) | 自动化入口应提供机器可读事件和结构化结果，区别于终端交互呈现。 |
| O10 | [Open-source components](https://learn.chatgpt.com/docs/open-source)；[Codex as a platform](https://developers.openai.com/blog/codex-as-a-platform) | 开源范围包括 CLI、app-server 和 SDK 等；官方列明 IDE 扩展和 Codex cloud 不开源。开源执行框架不等于模型、账号服务或整个桌面/云产品。 |
| O11 | [LICENSE](https://github.com/openai/codex/blob/a3d93e1e692f1144cf8685175a5d1f6bf7294f57/LICENSE) | 根许可为 Apache-2.0；派生时逐项保留适用声明、NOTICE、第三方说明和修改记录。此处仅记录仓库事实，不代替发行审核。 |
| O12 | [OpenAI function calling](https://developers.openai.com/api/docs/guides/function-calling) | 适配时保留 tool call/result 对应关系；流式数据和模型能力不能仅按聊天文本处理。 |
| O13 | [ExtensionRegistry](https://github.com/openai/codex/blob/a3d93e1e692f1144cf8685175a5d1f6bf7294f57/codex-rs/ext/extension-api/src/registry.rs)；[ModelProvider](https://github.com/openai/codex/blob/a3d93e1e692f1144cf8685175a5d1f6bf7294f57/codex-rs/model-provider/src/provider.rs) | 存在 typed 扩展注册与 provider 抽象；这是候选适配面，不证明所有模型协议天然可互换。 |

本项目采用 O1 的实现基础与 O2 的接口分离思路；不会照抄所有上游产品策略。上游实验性功能、账号专属功能、云服务依赖和特定模型优化，必须在 M0/M1 分别识别。

## 2. Claude Code：公开产品行为与扩展格式

| 编号 | 官方来源 | 本计划参考的行为 |
| --- | --- | --- |
| C1 | [How Claude Code works](https://code.claude.com/docs/en/how-claude-code-works) | 收集上下文、使用工具、验证结果的循环；上下文管理、会话恢复和中断。 |
| C2 | [Permissions](https://code.claude.com/docs/en/permissions) | allow/ask/deny、工具和参数规则、工作目录约束，权限由运行时强制。 |
| C3 | [Sandboxing](https://code.claude.com/docs/en/sandboxing) | Shell 沙箱有平台和执行范围限制；不能把文件工具、hooks、MCP 等默认视为受同一沙箱保护。其 native Windows shell 与 WSL2 的隔离能力不同。 |
| C4 | [MCP](https://code.claude.com/docs/en/mcp) | 外部工具、资源、认证、连接状态和工具发现。 |
| C5 | [Skills](https://code.claude.com/docs/en/skills) | SKILL.md、frontmatter、附属资源、显式调用与按需加载；标准部分与 Claude 扩展分开适配。 |
| C6 | [Hooks reference](https://code.claude.com/docs/en/hooks) | 生命周期事件、JSON 输入输出、阻止动作、超时和错误处理。 |
| C7 | [Subagents](https://code.claude.com/docs/en/sub-agents) | 独立上下文、工具限制、前后台任务、worktree 隔离等。 |
| C8 | [Plugins](https://code.claude.com/docs/en/plugins) | skills、agents、hooks、MCP 等的打包、命名空间和安装作用域。 |
| C9 | [Headless / Agent SDK](https://code.claude.com/docs/en/headless) | 非交互调用、JSON/流式输出、结构化结果与续接；不是可复用的 Rust 内核文档。 |
| C10 | [Code intelligence plugins](https://code.claude.com/docs/en/plugins/code-intelligence) | LSP 的诊断、定义、引用等编码支持。 |
| C11 | [VS Code](https://code.claude.com/docs/en/vs-code) | IDE 上下文与 diff 审阅，作为后续客户端范围。 |
| C12 | [Remote Control](https://code.claude.com/docs/en/remote-control) | 控制本地运行中的会话与云端执行任务是两种不同生命周期。 |
| C13 | [Scheduled tasks](https://code.claude.com/docs/en/scheduled-tasks) | 定时任务要区分会话内、独立本地调度与云调度。 |
| C14 | [Chrome integration](https://code.claude.com/docs/en/chrome) | 浏览器操作作为可选工具接入，不能等同普通 WebFetch。 |
| C15 | [Agent teams](https://code.claude.com/docs/en/agent-teams) | 协作团队为额外能力；官方标记实验性，不能直接等同稳定子代理功能。 |

Claude Code 作为公开行为和文件格式的参考，不假设其未公开实现、模型权重或账户服务可复制。不承诺所有 Claude/Codex 插件原样兼容；兼容清单必须细到字段、事件与执行语义。

## 3. Rust 与协议基础

| 编号 | 官方来源 | 使用方式 |
| --- | --- | --- |
| R1 | [MCP 规范 2026-07-28](https://modelcontextprotocol.io/specification/2026-07-28)；[Streamable HTTP](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http) | 固定协议版本和协商测试，避免把旧 session 模式写死为唯一实现。 |
| R2 | [官方 Rust MCP SDK](https://github.com/modelcontextprotocol/rust-sdk) | 优先评估 rmcp；核验 SDK 版本对目标协议、transport 和扩展的实际支持。旧 HTTP+SSE transport 是否支持单独列项。 |
| R3 | [Tokio](https://tokio.rs/)；[Ratatui](https://ratatui.rs/) | 异步执行与 TUI 候选基础，优先沿用上游已验证组合。 |
| R4 | [SQLite WAL](https://www.sqlite.org/wal.html) | 本地持久化与并发读取；WAL 不解决工具副作用的 exactly-once 问题。 |
| R5 | [Microsoft Job Objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects) | Windows 子进程树与资源生命周期管理，不当作完整文件/网络安全沙箱。 |
| R6 | [Cargo workspaces](https://doc.rust-lang.org/cargo/reference/workspaces.html)；[eframe](https://docs.rs/eframe/latest/eframe/) | 统一 Rust workspace；桌面候选采用 egui/eframe 原生客户端，具体版本在 M6 固定并验证。 |

依赖版本、MSRV、target triples 和安装方案在 M0 随锁文件固定。本计划不把未经编译测试的版本号写成保证可用的组合。

## 4. 选型结论

| 路线 | 优点 | 代价 | 结论 |
| --- | --- | --- | --- |
| 仅包装 Codex/Claude CLI | 原型快 | 核心行为与分发依赖其他产品，不能算自己的 Rust 执行内核 | 仅作评测对照或临时验证 |
| 从零重写全部 Rust 内核 | 抽象自由 | 会话、沙箱、PTY、恢复、上下文和协议细节需全部重做，覆盖速度慢 | 作为明确技术障碍下的局部替代方案 |
| Codex Rust 派生 + 独立产品层 | 可复用成熟执行和交互基础，更符合功能覆盖优先 | 上游耦合、升级冲突、多模型适配和兼容测试仍需投入 | **主路线** |

M0 先用固定快照完成编译和两种模型协议的最小验证。若某个上游模块过度耦合，仅替换该边界；只有明确证明核心不可维护时才重审整套路线。整个项目不依赖获取闭源源码。
