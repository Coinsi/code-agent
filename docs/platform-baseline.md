# M0 Windows 平台基线

> 本文记录当时的功能与限制。预览版请看[下载与启动](../README.md#下载与启动)和[逐项验收](verification.md)。文内 `evals/runs/` 为本机记录，仓库仅保留核对摘要。

核验日期：2026-10-23（Asia/Shanghai）。固定上游：`a3d93e1e692f1144cf8685175a5d1f6bf7294f57`。本报告是独立平台夹具和源码审阅，不代表 CodeAgent 产品二进制已通过 Windows/沙箱验收。

## 本机实测与证据

运行入口（PowerShell 7）：

```powershell
& .\scripts\probe-platform.ps1
```

脚本每次创建独立的 `evals/runs/m0-platform/<UTC run_id>/`，保留夹具、JSON 结果和脚本 SHA-256；自第三次运行起同时保存完整探测脚本和上游锁文件 hash。脚本不安装软件、不更改 execution policy、不配置用户/服务/防火墙、不访问真实模型凭据。环境测试只注入虚构密钥；输出仅记录子进程环境变量名称，不保存值。

| 检查 | 结果 | 证据及边界 |
| --- | --- | --- |
| Windows | 已观察 | Windows 11 家庭版，`10.0.26200`，64 位；不能据 OS 名称断言 sandbox 后端可用 |
| PowerShell | 已观察 | 当前宿主 PowerShell `7.6.5`；系统 `powershell.exe` 同时存在 |
| MSVC/SDK | 已观察 | VS Build Tools `18.6.2` 安装于 `C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools`；MSVC `14.51.36231` 的 x64 `cl.exe`/`link.exe` 存在；SDK `10.0.26100.0` 存在。初始 PATH 无 cl/link/cmake/ninja；文件存在不等于构建成功 |
| Rust 初始状态 | 已观察 | 初查 PATH 无 cargo/rustc/rustup，用户 `.cargo`/`.rustup` 不存在；并行工具链准备后目录出现。脚本按运行时快照记录，Rust 构建结果应以构建日志为准 |
| PowerShell 7 中文/参数 | 通过 | 带中文与空格的工作目录、UTF-8 BOM 脚本、中文 stdout、空格参数、含双引号参数均按值往返；使用 `ProcessStartInfo.ArgumentList` |
| Windows PowerShell 文件执行 | 受限 | `-File` 被当前 execution policy 以 `UnauthorizedAccess` 拒绝；没有修改策略。首轮 stderr 被 UTF-8 解码时出现乱码，原始失败保留 |
| Windows PowerShell inline | 通过 | 使用 UTF-16LE `-EncodedCommand` 的独立 inline 夹具，中文和字符串值往返成功；这不证明 `-File` 可用，也不等于其原生 argv 与 PowerShell 7 完全一致 |
| 子进程环境白名单 | 通过 | 先 `Environment.Clear()`，仅复制报告中的基础变量，虚构 `CODEAGENT_PROBE_SECRET` 在两个 shell 中均不可见；PowerShell 自行添加了 `PSModulePath`。不代表阻止同用户读取父进程内存或磁盘密钥 |
| Job Object 进程树 | 通过 | suspended 创建根进程 → assign 到不允许 breakaway 的 kill-on-close job → resume；生成根/子/孙共 3 进程；持有真实进程句柄后关闭 job，3 个句柄全部收到退出信号；无按复用 PID 清理 |
| ConPTY 中文输出 | 通过 | 原生 `CreatePseudoConsole` → `STARTUPINFOEX` → PowerShell → UTF-8 VT 输出捕获 → 退出及输出 drain；未测试输入、resize、Ctrl+C、长期压力、产品集成 |
| 文件/网络 sandbox | 未测试 | 未构建或配置 CodeAgent 隔离后端；不能标注 sandboxed。`sandbox.required=true` 必须在后端不可用时拒绝执行 |
| WSL/Linux/macOS | 未测试 | 仅观察 `wsl.exe` 存在，不推断发行版已安装或 Linux 隔离可用 |

最近可重复通过结果：20261022T183339802Z/result.json（`evals/runs/m0-platform/20261022T183339802Z/result.json`）：4 项 pass、1 项 observed、1 项 blocked、1 项 not_tested，进程退出码 0 只表示本探测脚本没有未解释失败。

故障保留：首次失败（`evals/runs/m0-platform/20261022T183035327Z/result.json`）、修复后首次通过（`evals/runs/m0-platform/20261022T183140757Z/result.json`）。不得删除失败记录或用最后一次的结果覆盖历史。

## 发现并复现的 ConPTY 边界

首轮未设置 `STARTF_USESTDHANDLES`，在当前 stdout 被重定向的宿主环境中，子进程退出码虽然为 0，`CONPTY_OK 中文终端` 却写到宿主 stdout，PTY 管道只有终端控制序列，断言失败。第二轮将 `STARTF_USESTDHANDLES` 置位并让标准句柄为空，输出进入 PTY 管道，中文 UTF-8 字节和退出状态均通过。

此问题与 [Microsoft Terminal 官方仓库讨论 #15814](https://github.com/microsoft/terminal/discussions/15814) 描述一致。固定上游已在 [`utils/pty/src/win/psuedocon.rs`](https://github.com/openai/codex/blob/a3d93e1e692f1144cf8685175a5d1f6bf7294f57/codex-rs/utils/pty/src/win/psuedocon.rs) 的 `spawn_command` 设置该 flag 和 invalid 标准句柄，复用时必须保留；本夹具使用 null 句柄，不宣称两种形式已完成产品等价测试。

捕获的输出包含 OSC title 等 VT 序列；产品 headless 输出不能直接转发原始终端控制内容，TUI 的过滤策略仍需单独测试。

## 固定上游源码审阅

这些结论来自本地源码，不代表模块已编译运行。

| 复用点 | 源码证据 | 产品要求 |
| --- | --- | --- |
| ConPTY 创建 | `utils/pty/src/win/psuedocon.rs:170–205`，PTY + job 被放入 attribute list，UTF-16 环境块传给 CreateProcessW | 复用成熟启动流程，验证 headless 宿主和中文路径；不要删除标准句柄设置 |
| Job 默认参数 | `utils/pty/src/win/job.rs:44–66`，`create()` 同时允许 `BREAKAWAY_OK`，`create_without_breakaway()` 才关闭 | 声明强制进程树回收的模式使用不允许 breakaway 的路径，并测试主动 breakaway 尝试 |
| Job 兼容回退 | 同文件 `assign_and_resume_process` 在 assign 失败后仍 resume 并返回 false；`spawn_background` 可无 job 重试 | 产品必须检查 containment 状态；required 模式不能把这种兼容回退当作成功隔离。可评估 `create_without_breakaway + spawn_contained` 并拒绝错误 |
| 非 TTY exec-server 进程路径 | `exec-server/src/local_process.rs:423` → `sandboxing/src/spawn.rs:121/131` → `utils/pty/src/pipe.rs:174–206`，先 spawn 再 assign；注释明确允许后代逃逸竞态，失败后保留 `Process(pid)` | 需要产品内受控进程树测试和收紧补丁；回退 kill 在 `pipe.rs` 中按 PID 重新 OpenProcess，不能作为重启身份核验实现 |
| legacy shell/user-shell 路径 | `core/src/exec.rs:960` → `core/src/spawn.rs` 使用 Tokio child + kill_on_drop；`utils/pty/src/process_group.rs` 的 non-Unix 清理函数为 no-op | 关闭 UnifiedExec 后不能据此宣称取消会清理孙进程。具体产品选择路径仍需运行 trace 验证 |
| Job 非 sandbox | Job 限制的是生命周期；参照 [Microsoft Job Objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects) | 不能据 kill-on-close 成功声明文件或网络隔离 |
| legacy sandbox | `windows-sandbox-rs/src/lib.rs:744–752` 明确拒绝 restricted read 和 deny-read overrides | 不用 legacy 写限制包装成完整读写沙箱；按实际能力矩阵映射 policy |
| elevated sandbox | `windows-sandbox-rs/src/setup_provisioning.rs` 涉及用户、ACL、firewall/WFP；`setup_error.rs` 定义 elevation/firewall 失败 | 安装前提和失败路径需要专门评估，doctor 不应自动安装或悄悄降级 |
| 产品隔离 | `windows-sandbox-rs/src/setup.rs:53–54` 固定 `CodexSandboxOffline`/`CodexSandboxOnline`；setup 会传递这些名称 | 仅更改 `codex_home` 不足以保证与现有 Codex 沙箱用户/服务互不影响，品牌化/资源命名与迁移必须单独审计 |

## M1/M2 必须保持的边界

1. 配置采用显式功能白名单；MCP、hooks、plugins、skills、subagents 未验收时拒绝启用，包含旧配置及未选择的 profile，不能仅隐藏 CLI 命令。
2. 执行层用 `env_clear` 和最小白名单建立子进程环境，provider/control-plane 凭据默认不传给 shell/build/hook/LSP/MCP。扩展凭据按扩展单独授权；环境过滤和 OS 隔离分别报告。
3. Windows 使用明确的 program/argv，只有 shell 语法才传脚本；PowerShell 5.1 与 7 的脚本编码、执行策略和 native argv 差异分别测。不要自动修改机器策略。
4. 取消/超时要持有 job/进程句柄；先 containment 再执行，无法 containment 时 required 路径拒绝。重启清理核验进程创建身份，不根据孤立 PID 终止。
5. `sandbox.required=true` 且 backend 未经过文件/网络逃逸回归时明确失败；显式 trusted-global 选择无隔离模式时必须在事件/doctor 中保留该事实。
6. 对真实 shell/MCP 写入先持久化 dispatch 意图；崩溃后缺少终态的调用变为 `outcome_unknown`，不能自动重放。此平台夹具不验证状态存储。
7. 后续需补：产品内 Rust PTY/pipe tests、主动 breakaway/timeout/大输出、Windows Terminal 交互、junction/ADS/UNC/长路径、sandbox 文件及网络拒绝、Linux CI 和真实模型编码任务。

## 首轮产品源码审阅反馈

2026-10-23 对 `codeagent-engine`、`codeagent-cli`、`codeagent-config` 做了只读审阅，已把下列事项交给实现者。本列表记录发现，最终修复/验收应以产品测试报告为准，不能把静态反馈写成已修复。

- `ApprovalPolicy::Strict` 最初映射为 `AskForApproval::OnRequest + PermissionProfile::Disabled`；上游会允许普通非危险命令直接执行。实现者已调整为 `UnlessTrusted`，仍须以写命令无副作用、结构化 `approval_required` 夹具确认。
- helper 参数分派需要按目标平台匹配：Windows 不应把 Unix-only `--codex-run-as-arg0-exec-helper` 交给上游通用 arg0 初始化，否则未命中 helper 后会继续 `load_dotenv` 和别名目录准备，触碰现有 Codex home。非 Windows 的 sandbox helper 同理。
- 只 canonicalize 产品 home 不足以覆盖已存在的 `home/engine` junction；引擎及其权威存储路径需要拒绝或明确约束链接，避免写入现有其他产品目录。回归应使用合成目标，禁止触碰真实 `.codex`。
- 初版 `request.timeout` 仅包围提交 turn 后的循环，配置、数据库、鉴权与 start-thread 初始化在预算外；应使用统一 deadline 或明确区分初始化、执行、清理的时间边界。
