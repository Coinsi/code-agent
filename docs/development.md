# 构建与验证

需要 Git、Rust 1.99.1；Windows 需要 MSVC C++ Build Tools/Windows SDK 与 CMake。本机已经检测到 VS Build Tools 2026 和 SDK 10.0.26100.0。Rust 安装在用户 `.cargo`/`.rustup`，没有修改系统 PATH；脚本按进程设置环境。

```powershell
.\scripts\fetch-upstream.ps1
.\scripts\fetch-upstream.ps1 -VerifyOnly
.\scripts\build.ps1 -Action upstream
.\scripts\build.ps1 -Action product
.\scripts\build.ps1 -Action test
.\scripts\build.ps1 -Action lint
cargo fmt -p codeagent-config -p codeagent-protocol -p codeagent-engine -p codeagent-cli -- --check
```

`cargo fmt --all` 会遍历 path dependencies，开发时只格式化四个产品 crate。依赖通过 Cargo.lock 锁定；正常构建使用 `--locked`，只在有意修改依赖时使用 `-Unlocked`。原版参考二进制为 `target/debug/codex-thread-manager-sample.exe`，产品为 `target/debug/codeagent.exe`。CI 配置已经创建；远端 Linux/Windows runner 结果仍待执行，不能当作本地通过。

原版参考入口会读取 CODEX_HOME 并创建辅助目录，跑基线时必须在子进程设为测试临时目录。产品入口不用它的普通启动路径，不读取已有 `.codex`/`.claude`。

## 不依赖凭据的使用

```powershell
.\target\debug\codeagent.exe --help
.\target\debug\codeagent.exe --version
.\target\debug\codeagent.exe doctor
.\target\debug\codeagent.exe config explain
python scripts/test-fixture.py --binary target/debug/codeagent.exe --evidence-dir evals/runs/local-tool-loop --scenario tool-loop
python scripts/test-fixture.py --binary target/debug/codeagent.exe --evidence-dir evals/runs/local-truncated --scenario truncated-tool
```

每个 fixture 目录必须是新目录。fixture 是本地 Responses SSE 服务，实际产品内核负责工具执行，Python 验证器独立检查文件修改、测试退出、凭据隔离及重启读取历史。它不是模型智能评测。合成 API key 不代表用户配置了真实凭据。

## 配置与执行范围

复制 `config.example.toml` 到 CODEAGENT_HOME/config.toml。Windows 默认目录为 `%LOCALAPPDATA%\CodeAgent`。CLI 的 `--home` 可以选择隔离测试目录，`-C` 指定工作区，`--profile` 选择配置 profile。项目 `.codeagent/config.toml` 只能收紧权限，不能重定向全局 provider 凭据。

默认 `sandbox.required=true`。指定本地已有的 `sandbox.docker_image` 后，产品在 Linux 容器内执行命令。使用原生宿主命令需要在可信全局配置启用 `sandbox.required=false`、`sandbox.network=true`、`tools.execution="workspace_write"` 和 `features.exec=true`。非交互模式遇到严格审批会返回退出码 3。配置、编辑器和扩展用法见 [主流能力接入记录](mainstream-capabilities.md)。

配置真实 Responses endpoint/model/api_key_env 后可执行：

```powershell
.\target\debug\codeagent.exe exec "修复失败测试并验证" --format ndjson
.\target\debug\codeagent.exe exec "解释这个项目" --format json
.\target\debug\codeagent.exe history
.\target\debug\codeagent.exe history --thread <thread-id>
```

text 输出过滤终端控制字符；JSON 返回单个 RunResult；NDJSON 返回 schema_version=1 的 Event。退出码：0 完成、1 失败、2 CLI 参数错误、3 需要审批、4 turn 时间预算耗尽、130 取消。`--timeout-secs` 限制 turn 执行阶段，初始化与最长 20 秒 shutdown 分开；端到端总预算和启动取消仍待补齐。

`history` 读取权威 rollout，`sessions` 列出当前工作目录的会话。`resume` 接续已结束的轮次，`fork` 创建独立分支。中断恢复、文件冲突防护以及不同平台的进程清理详见 [逐项状态](feature-status.json)。
