# 开发记录与当前验收状态

## 2026-12-14 · 主分支

[工作树页面修复](https://github.com/Coinsi/code-agent/commit/dc4f78b39ad81af25a056b2ba31ebad4b4359991)在读取列表时暂时禁用「工作树操作记录」。工作区忙时页面会提示等待，用户可以选择「重新加载」。重新加载只会重试读取。Windows 浏览器已验证列表延迟返回和工作区占用两种情况。

这一改动尚未打进 [`v0.1.0-dev.1` 下载包](https://github.com/Coinsi/code-agent/releases/tag/v0.1.0-dev.1)。下方通过数、截图和安装记录对应[发布标签](https://github.com/Coinsi/code-agent/tree/v0.1.0-dev.1)。

## 2026-12-14 · 预览版

`0.1.0-dev.1` 已提供 Rust 桌面、网页、TUI、命令行和 VS Code 入口。[入门指南](quickstart.md)提供隔离小项目修复与恢复步骤。[本机验收映射](acceptance-map.json)记录每项实现、验收脚本和已知边界。阶段规划和历史证据保留在下文。

Windows x64、Linux x64、Apple 芯片和 Intel Mac 的安装包来自[同一份产品源码](https://github.com/Coinsi/code-agent/commit/0d9e274f50714c9207d23ea63f591fa97a87157f)。在四个原生构建环境中分别验证了启动、文件修改、命令隔离、读取旧会话、升级、回退和卸载。桌面截图与各包校验值见[分平台记录](verification.md#github-原生构建)。

**工作树操作记录**　打开「Git 记录 → 工作树」后，等分支列表出现再点「工作树操作记录」。过早点击可能提示 `workspace_busy`。关闭对话框、等当前操作结束后重新打开即可。请先核对原操作的实际结果，避免重复提交或合并。[主分支修复](https://github.com/Coinsi/code-agent/commit/dc4f78b39ad81af25a056b2ba31ebad4b4359991)已在 Windows 浏览器复测，未包含在此标签的下载包里。

- 从最终 ZIP 提取主程序后，在本机 Windows 通过 484 个检查点，在 Linux 容器中通过 351 个检查点。以上 Windows 计数来自在工作树列表加载完成后点击的回归。另一次快速点击测试连续两次遇到工作区忙，见[专项记录](validation/worktree.md)。本机还验证了 Windows 下载包的升级与回退，三个阶段读取的 16 个会话 ID 一致。GitHub 的 Windows 构建机使用临时软件渲染器验证桌面启动，该渲染器没有打入用户下载包。macOS 由 GitHub 托管环境验证至设置页，个人 Mac 首次下载的系统提示未测试。
- Linux 下载包配合本机 Qwen3.5-4B 完成[独立的 40 题评测](validation/linux-model.md)，单轮通过 28/40。另有[响应时间和长会话记录](validation/runtime.md)，其中 8 小时测试用的是更早的开发程序。
- Windows 本机 Qwen3.5-4B 的固定 50 题、每题三次，计划模式调整后通过 135/150。启用可选文件限定的批次通过 131/150。两轮所有试验均有效，分别有 40 和 39 道题连续三次通过。
- 本机三协议的严格 SDK 类型模拟服务完成同一读取、修改、验证任务。未使用官方模型账号，不能推断线上服务可用性、定价或质量。
- [下载](https://github.com/Coinsi/code-agent/releases)以实际资产、目标架构和校验值为准。桌面程序和模型分开提供。开发分支与已发布的版本可能不同。

---

## 2026-12-09 及更早的记录

以下内容按当时阶段原样保留。`evals/runs/` 是本机工作目录，未随仓库上传。预览版的支持范围请看[逐项验收](verification.md)。

2026-12-09 更新。本轮增加了工作树验证、可回退编辑、会话管理、持久任务、HTTP MCP 和本机集成。逐项边界和使用示例见 [本轮 50 项](roadmap-50.md)。先前接入的记忆、压缩和编辑器能力见 [主流能力接入记录](mainstream-capabilities.md)。完整的 120 项状态见 [逐项矩阵](feature-status.json)。

## 2026-10-23 历史快照

以下计数、平台限制和阶段结论记录 10 月版本。该版本已完成首个本地确定性工具闭环。

完整 120 条状态位于 [feature-status.json](feature-status.json)，原始范围与通过条件保留在 [功能矩阵](feature-matrix.md)。本记录是当前工作区快照；产品尚无 Git commit，逐条 `product_commit` 为 `null`，不能把上游 commit 当成产品版本。

### 2026-10-23 的逐项状态

当前计数为：**部分通过 23、实现中 6、受限 5、计划中 86、通过 0、延期 0**。共 120 条：P0 62、P1 42、P2 15、P3 1；不因此改变原来的 M0–M7 阶段归属。M2/M3/M5 中有少量工作提前实施，不代表阶段提前完成。

JSON 保留原矩阵 ID、名称、优先级、阶段、U/A/N 路径和通过条件。每条还包含 owner、产品/上游 commit、平台、证据路径、已做工作、缺口及源码候选。owner 只记录建议工作包，长期负责人尚未指定。

所有列出的源码候选均已检查实际路径存在；`verification: path_exists_only` 只证明可进一步审阅的文件或目录存在。上游模块存在、上游样例构建、独立平台夹具和产品功能通过是不同层次的证据。没有直接候选的能力保留空列表，不虚构模块。各条 `evidence_kind` 标明证据性质，`known_gap` 保留未覆盖的通过条件。

### 当时留存的验收记录

| 范围 | 当前结果 | 证据与边界 |
| --- | --- | --- |
| 固定上游 | 完整源码已取得，commit/tree 与关键 SHA-256 已核验；Rust 1.99.1，Apache-2.0 LICENSE/NOTICE 保留 | [锁文件](../upstream.lock.json)、[上游审计](upstream-audit.md)。未修改 vendor；依赖/许可和各平台支持仍需继续审计 |
| 原版最小二进制 | `codex-thread-manager-sample` 构建成功，日志耗时 13 分 11 秒，`--help` 成功 | 构建日志（`evals/runs/m0-build/upstream-build.log`）、help（`evals/runs/m0-build/upstream-help-2.txt`）、二进制 hash（`evals/runs/m0-build/upstream-binary.json`）。不是原版真实模型任务或完整上游测试通过 |
| 产品二进制 | `codeagent` 构建成功，最终增量构建日志耗时 58.45 秒，含共享 target 锁等待 | product-build-5.log（`evals/runs/m0-build/product-build-5.log`）。首次闭环使用的构建 product-build-3.log（`evals/runs/m0-build/product-build-3.log`）为 32.80 秒；两者都不是干净构建性能，不能与上游首轮构建直接比较 |
| Rust 测试 | 最终源码 24 个测试通过：配置 17、协议 1、CLI 3、引擎 3 | 最终完整产品测试（`evals/runs/m1-tests/product-tests-final.log`）；首轮配置/协议（`evals/runs/m1-tests/config-protocol-tests.log`）、首轮引擎/CLI（`evals/runs/m1-tests/engine-cli-tests.log`）仍保留。覆盖配置上限、协议版本、工具白名单、子进程环境、patch 元数据、helper 分派与终端过滤；并未覆盖全部功能矩阵 |
| 静态检查 | 四个产品 crate 的格式检查及 Clippy `--all-targets -- -D warnings` 通过 | Clippy 复查（`evals/runs/m1-tests/clippy-2.log`）。首轮发现并修正一处嵌套条件写法；原日志（`evals/runs/m1-tests/clippy.log`）保留。Cargo 仍提示未使用的 crossterm patch，与产品 Clippy 结果分别记录 |
| 工具闭环 | 最终二进制复验通过：5 次响应、4 次工具调用、2.575 秒；实际修复 Python 文件并运行 3 个 unittest；新进程读回 34 条历史 | 最终结果（`evals/runs/m1-tool-loop-20261023-02/integration-result.json`）、事件（`evals/runs/m1-tool-loop-20261023-02/product-events.ndjson`）、[fixture 断言实现](../scripts/test-fixture.py)。首次运行（`evals/runs/m1-tool-loop-20261023-01/integration-result.json`）为 5.501 秒，两次不是稳定性能统计。预设模型行为，不是实际模型质量评测；显式无隔离 |
| 纯文本 | JSON 模式一次响应、0 个工具、2.143 秒；工具列表为空，新进程读回 14 条历史 | integration-result.json（`evals/runs/m1-text-only-20261023-01/integration-result.json`）。没有真实模型、费用或多模态验证 |
| 截断工具参数 | 0.972 秒受控失败，0 次工具执行，哨兵文件未创建；退出码 1 符合失败场景预期 | integration-result.json（`evals/runs/m1-truncated-tool-20261023-01/integration-result.json`）。只覆盖该断流场景，不是完整网络重试矩阵 |
| Headless 严格审批 | 0.971 秒返回 `approval_required`、退出码 3；0 次工具执行，无未授权写入 | integration-result.json（`evals/runs/m1-strict-approval-20261023-01/integration-result.json`）。未覆盖交互批准、动作变化后的重新审批 |
| 产品安全前置检查 | 10 case、77 个断言通过；该 suite 跳过的 1 个审批 case 由上行独立 fixture 验证 | result.json（`evals/runs/m1-safety/20261022T185127879859Z-1c6aeee6/result.json`）。覆盖无副作用 help/version/doctor/config、required sandbox 拒绝、不可兑现网络策略拒绝、engine junction 保护、凭据引用；不能证明完整工具沙箱 |
| 最终状态路径回归 | 2 case、32 个断言通过，HTTP 请求 0 次 | result.json（`evals/runs/m1-safety/20261022T190913067447Z-42d828db/result.json`）。最终二进制拒绝 engine 和 sessions junction；exec/history 不读取假 Codex 历史，目标目录保持不变。未覆盖恶意竞态 |
| 独立 Windows 平台夹具 | 4 pass、1 observed、1 blocked、1 not_tested | result.json（`evals/runs/m0-platform/20261022T183339802Z/result.json`）、[平台报告](platform-baseline.md)。中文参数/输出、合成环境过滤、Job 树回收与 ConPTY 输出有证据；输入/resize、产品完整进程树与 OS 文件/网络隔离未验收 |
| 上游 MCP 协议 | 7/7 精确测试通过，覆盖新旧 stdio、HTTP discovery、版本选择及拒绝无证据降级 | result.json（`evals/runs/m0-mcp-20261023-01/result.json`）、[逐例边界](mcp-baseline.md)。真实上游 Rust 客户端连接本机确定性服务；不是产品 MCP 集成或真实外部服务业务验收。逐例耗时包含构建与锁等待，不能当协议性能 |

最终二进制 SHA-256 为 `4deca783c4d205c828f5bfb62cb8aa9f67a0adcfe4bb73106c47af39569a86fc`；来源记录（`evals/runs/m1-final-20261023-01/provenance.json`）保存构建日志、Rust 版本、干净上游身份与 25 个产品源码/配置/构建文件的哈希。最终工具闭环和状态路径回归使用此二进制。

首轮四场景和基础安全 suite 使用的二进制 SHA-256 为 `f4e4a211e06d158d6a0a293b86a77bc6d9997ee503b3b40ce6c43f50d48f0489`。之后仅补充历史目录检查和等价条件写法，并完成上述定向复验；没有把旧运行改标为新二进制全量通过。旧失败与中间构建日志继续保留，不用最新结果覆盖历史。

### 当时的产品边界

产品通过 `codex-core-api` 在进程内连接固定内核；不调用外部 Codex/Claude CLI。产品自己的配置、协议、CLI 和 EngineAdapter 在四个 crate 中，权威会话历史仍使用引擎 store/rollout；NDJSON 是输出投影，不能形成第二份权威状态。当前 `history` 可读取重启后的记录，尚不能把它等同于 `resume` 继续执行。

默认要求 sandbox，而当前没有已验收的产品 OS 后端，因此会在模型请求与工具执行前明确拒绝。测试中显式选择了 `required=false`；这使用无隔离执行，工具继承宿主用户的实际文件权限。配置中的权限上限、工具白名单、环境过滤和 Job Object 不是 OS 文件/网络沙箱。无隔离 exec 无法兑现 `network=false` 或独立禁止读取/搜索时，产品拒绝该组合。

运行时 ToolPolicy 只注册明确选择的 `exec_command`、`write_stdin`、`apply_patch` 子集。独立 read/search 工具尚未接入；工具闭环中的读取和搜索通过显式启用的 shell 完成。未知模型使用上游元数据 fallback，并提示能力/上下文未经端点验证；`patch=true` 明确选择 Freeform 工具契约，仍需真实端点证明兼容。

MCP、hooks、plugins、skills、subagents、goal、Code Mode 等产品扩展未启用；配置会拒绝不受支持的开关，包括未选中的 profile。为避免隐式扩展与其他产品配置加载，当前采用 `SessionIsolation::Isolated`。它同时关闭自动 AGENTS.md 发现，因此 **F053 当前受限**，不能声称目录指令已按作用域加载。

### 当时尚未验收的 M0/M1 出口

- **真实任务**：Responses 真实端点的修改+测试任务、真实用量、错误分类和模型纠错未运行。本地 fixture 的工具执行是真实的，模型决策是预设的；真实 usage/费用保持 unknown。
- **Anthropic**：已定位原生 adapter 所需边界并写出 [语义 fixture 计划](provider-adapter-boundary.md)，尚未实现或运行。现有 ModelProvider 不提供可直接替换的 Messages 流接口，仅配置 base_url 不足以支持该协议。
- **MCP**：[7 个精确上游协议测试](mcp-baseline.md)已经通过，覆盖 2026-07-28 discovery 和主要 2025 旧握手/版本选择。产品集成、真实外部服务和旧 HTTP+SSE 桥接仍待验收，产品 MCP 继续关闭。
- **平台与隔离**：Windows 文件/网络 sandbox、实际产品取消/孙进程回收、主动 breakaway、Linux/WSL/macOS 均需验证。PowerShell 5 的 `-File` 在本机被现有 execution policy 阻止，未改变机器策略。
- **权限与恢复**：完整路径逃逸/竞态、审批失效、dispatch 前后崩溃、`outcome_unknown`、重复事件去重及恢复不能靠基础持久化替代；初始化也尚未统一纳入执行 deadline。
- **发布与运行质量**：当前 24 个 Rust 测试和产品 Clippy 已通过；完整故障矩阵、跨平台 runner/干净安装、长会话和性能基线仍需形成证据。M1 的局部工具回路不构成 v0.1/v1.0 发布完成。

后续按 [里程碑和验收](roadmap-and-acceptance.md) 推进：完成真实模型任务及 M0 风险出口后，再按 M2 的工具/权限/恢复和 M3 的日常 CLI/TUI 验收。更新某条状态时保留原通过条件、测试范围和剩余缺口；只把完整通过条件有对应证据的条目标为“通过”。
