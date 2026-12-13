# M0 上游源码基线审计

核验日期：2026-10-23。本文区分“源码存在”“构建通过”“运行通过”；源码审计不能替代后两项。

## 固定来源与获取证据

- 仓库：[openai/codex](https://github.com/openai/codex)。固定 commit：[a3d93e1e692f1144cf8685175a5d1f6bf7294f57](https://github.com/openai/codex/commit/a3d93e1e692f1144cf8685175a5d1f6bf7294f57)，提交时间 `2026-10-22T17:49:53Z`。
- GitHub connector 返回该提交，标题为 `Make the code mode yield/resume test yield explicitly between phases (#56236)`；随后从官方 remote 执行 `git fetch --depth 1 origin <commit>` 并 detached checkout 成功。没有替换计划里的版本。
- 完整源码位于 `vendor/codex`，Git tree 为 `60905b6bb4702a07a89fada491c366d91ceb82cf`；该 checkout 起始无本地修改。父目录计划文件保留，未执行父仓库初始化、commit 或 push。
- `upstream.lock.json` 固定来源、commit/tree、工具链以及 Cargo.lock、Cargo.toml、toolchain、LICENSE、NOTICE 的 SHA-256。`scripts/fetch-upstream.ps1 -VerifyOnly` 已实际通过：5 个文件 hash 和 Git identity 全部相符。
- 获取脚本拒绝覆盖非 Git 目录、不同 origin 或已有本地修改；不自动跟随 main，不执行 reset/clean。可复现获取命令：`pwsh -NoProfile -File scripts/fetch-upstream.ps1`。

## 许可与构建输入

根 `LICENSE` 为 Apache-2.0；根 `NOTICE` 包含 OpenAI 以及 Ratatui 的归属声明。保留的其他声明包括 `third_party/wezterm/LICENSE`、`third_party/voice/NOTICE.md`、`codex-rs/vendor/bubblewrap/LICENSE` 以及内置示例技能的 LICENSE.txt。以上是已检查的仓库文件，不代表已完成整个依赖闭包的发行许可审核。

`codex-rs/rust-toolchain.toml` 固定 **1.99.1**，组件为 clippy、rustfmt、rust-src；workspace resolver 为 2，edition 为 2024。不能把 edition 2024 的最低版本当作该快照实际可构建版本。

Cargo workspace 保持原布局和 Cargo.lock。源码中没有顶层 AGENTS.md；存在两个局部 AGENTS.md（`exec-server/src/sandbox_integrity`、`tui/src/bottom_pane`），只有修改对应子目录时适用。

父 workspace 使用 path dependency 时，必须复制上游的根级 patches，因为 Cargo 不会自动采纳依赖 workspace 的 patch 配置：

| 依赖 | 固定 revision |
| --- | --- |
| crossterm | `ed1cdab335221515706178d68495bba2aed1924f` |
| tokio-tungstenite | `0e5b2d73aa18dd9f0a50ee9ff199d5aef7594186` |
| tungstenite | `4fffad30fe373adbdcffab9545e9e9bf4f2fc19f`，同时替换原 SSH Git source |
| rmcp | `98a54789b80110ad210495c4ad845c89e1980471`，声明 `=3.5.1` |
| mxc-sdk | `b21120168d70befe12356411423266bfef168446` |
| nucleo | `4253de9faabb4e5c6d81d946a5e35a90f87347ee` |
| runfiles | `b56cbaa8465e74127f1ea216f813cd377295ad81` |

workspace 中 V8 固定 `152.2.0`，由独立 `code-mode-runtime` 使用；`core -> code-mode` 不能直接等同“core 必然编译 V8”，应以构建依赖树验证。避免不加选择地编译全 workspace 和 `--all-features`。

上游 `docs/install.md` 的 OS 表仍只把 Windows 写作 WSL2，但 `.github/workflows/rust-ci-full.yml` 明确列出 native `x86_64-pc-windows-msvc` 与 `aarch64-pc-windows-msvc` 构建/测试矩阵及 MSVC SDK 环境准备。这一文档差异以真实 CI 和本机构建结果为准，不据此宣称本机原生隔离已通过。

原版最小入口构建命令为 `cargo build --locked -p codex-thread-manager-sample`（工作目录 `vendor/codex/codex-rs`）；这比整个 CLI/TUI 构建范围小，又保留真实内核。当前编译与运行结果由 `evals/runs/m0-build/` 的实际日志和主验收记录报告，本文不预判成功。

## EngineAdapter 的实际边界

优先依赖 **codex-core-api**，它是上游明确的公共 facade；`thread-manager-sample/src/main.rs` 是唯一 Codex dependency 为 core-api 的完整参考入口。无需启动外部 Codex CLI。

最小运行链为：

1. 构造受产品约束的 Config；初始化 state DB 和 thread store。
2. `AuthManager::shared_from_config`、`ExecServerRuntimeOptions`、`EnvironmentManager::from_codex_home`。
3. 创建空 `ExtensionRegistryBuilder<Config>`，安装已经验收的产品贡献者。
4. `ThreadManager::new` → `start_thread(StartThreadOptions::new(config))`。
5. `CodexThread::start_turn_if_idle(TurnInputRequest::user_input(...))` → `next_event()`。
6. 正确处理 TurnComplete、Error、TurnAborted、审批/输入请求；最终 `shutdown_and_wait` 与 `remove_thread`。

上游 sample 的手工 Config 字面量非常大，而且默认 ephemeral、安装 image-generation 扩展，不能整体照抄产品策略。更适合产品的初始化方法是 `Config::load_default_with_cli_overrides_for_codex_home(home, overrides)`：其源码明确跳过 user/project/system config layers。它允许传入独立产品 home 而不全局改 `CODEX_HOME`，然后补充 `cwd`、workspace roots、self executable 和产品白名单。产品自己的配置来源解释应由产品 loader 提供。

`Features::default()` 是空集合；`Features::with_defaults()` 会启用上游产品默认功能。M1 应选择前者加显式白名单，同时清空 MCP/插件入口、禁用 hooks/subagents/云服务，并限制工具 registry；只关闭某一个 UI 开关不构成执行限制。

真正的注册白名单是 `codex-extension-api::ToolPolicy`，通过 `StartThreadOptions.thread_extension_init` 注入；`Session` 启动时捕获，`ToolRegistry` 对内置/扩展注册、hosted specs 及派生工具逐项过滤。`ToolRegistryConfig` 只有冲突和 metadata 开关，不是授权表。`SessionIsolation::Isolated` 则控制继承，移除隐式 Apps、发现的 MCP、指令提供者和扩展；它**不是 OS 沙箱**。M1 产品投影同时使用这两个边界，只有 exec_command/write_stdin/apply_patch 进入可选白名单。独立原生 read/search 工具尚未暴露；启用 shell 可完成读取与搜索，但也拥有宿主用户命令权限，不能称为只读或 workspace-only 隔离。

## 可复用模块与尚未证明的能力

| 范围 | 实际源码 | 证据结论/缺口 |
| --- | --- | --- |
| 生命周期与事件 | `core/src/thread_manager.rs`、`core/src/codex_thread.rs`、`core-api`、`protocol` | 模块和公共调用链存在；产品版本化事件需映射和测试 |
| 执行与补丁 | `tools`、`core/src/tools`、`apply-patch`、`exec-server`、`utils/pty` | 实现存在；产品策略、凭据清洗、未知结果和 Windows 清理需验收 |
| 平台隔离 | `sandboxing`、`linux-sandbox`、`windows-sandbox-rs`、`mxc-sandbox` | 不能从模块存在推导本机隔离可用；required 模式必须失败关闭 |
| 扩展 | `ext/extension-api/src/registry.rs`、`skills`、`hooks`、`plugin`、`rmcp-client` | typed lifecycle/tool/model/context 贡献接口存在；全部默认未验收 |
| 存储 | `thread-store`、`rollout`、`history`、`state` | ThreadStore 为存储中立边界；RolloutRecorder 是追加记录 writer；不得另建竞争权威历史 |
| MCP | `rmcp-client/tests/mcp_2026_stdio.rs`、`mcp_2026_stdio_discovery.rs`、`mcp_2026_discovery.rs` | 2026-07-28 与 2025-06-18 fixtures 真实存在；尚需实际运行 |
| TUI/服务 | `tui`、`app-server`、`app-server-protocol` | 只证明源码入口；M1 不直接开放完整上游服务面 |

`core/src/tools/parallel.rs` 在 dispatch 前调用 executed_tool_calls recorder 和生命周期通知，`router.rs` 进入 handler；但这本身**不证明**执行意图已经 durable flush。M2 仍需沿 `ThreadStore`/`RolloutRecorder` 的持久化链验证：意图落盘、dispatch、结果落盘的边界，及完成副作用后崩溃的 outcome_unknown 行为。NDJSON 产品输出只能是可重建投影，不能成为第二套权威工具状态。

## Provider 和 MCP 的明确差距

`model-provider/src/provider.rs::ModelProvider` 提供认证、路由、能力与模型管理抽象，但 `model-provider-info/src/lib.rs::WireApi` 在该快照只有 **Responses**。反序列化 `chat` 会返回 `CHAT_WIRE_API_REMOVED_ERROR`。没有检查到可直接选用的 Anthropic Messages 原生 wire variant；不能仅换 base_url 就宣称三种协议都支持。

因此首个适配应走已有 Responses 流式客户端；Anthropic Messages 和 Chat Completions 需要独立规范化适配/受控局部内核扩展，以及工具 ID、完成原因、usage、图片和 provider 专用状态的契约测试。M0 双 provider 最小循环目前仍是缺口，不把 Responses fixture 替代 Anthropic 成功。

rmcp-client 编译 feature 包含 async-rw、child-process、Streamable HTTP client/server 和企业认证。现代协议的发现/降级逻辑及旧版本 fixtures 已在源码中看到；旧 HTTP+SSE 独立 transport 没有同等直接注册证据，须单列桥接或不支持，不与 Streamable HTTP 内部 SSE 流混同。

## 后续验收门槛

- 原版二进制实际构建、帮助/最小任务、平台相关测试，以及产品二进制中的同一循环。
- 无凭据情况下完成 deterministic Responses fixtures；真实模型调用另记模型、endpoint、usage、时长和业务结果。
- 产品功能白名单和旧配置绕过测试；凭据 canary、路径/沙箱、取消/孙进程回收。
- ThreadStore 权威链、durable dispatch 与崩溃未知结果测试。
- 双 MCP 协议 fixture 和 Anthropic spike；未通过的扩展保持关闭。
