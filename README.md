# CodeAgent

**在自己的项目里读代码、审查改动、验证结果。** CodeAgent 是一款本地优先的 Rust 编程助手。桌面应用、网页、终端和 VS Code 使用同一套执行引擎。可以接入自己的模型服务，也可以用 llama.cpp 在本机运行 GGUF 模型。

[下载版本](https://github.com/Coinsi/code-agent/releases) · [第一次修复](docs/quickstart.md#第一次修复和恢复) · [配置与权限](docs/operator-guide.md) · [VS Code](editors/vscode/README.md) · [构建记录](https://github.com/Coinsi/code-agent/actions/workflows/packages.yml)

![在对话右侧检查工作区中的实际变更](docs/images/workbench.png)

## 下载与启动

从 [Releases](https://github.com/Coinsi/code-agent/releases) 打开最新预览版，展开 **Assets**。选择你使用的系统，下载对应包和 `SHA256SUMS.txt`。GitHub 自动生成的 Source code 是源码。

| 系统 | 选择文件 | 解压后运行 |
| --- | --- | --- |
| Windows x64 | `CodeAgent-windows-x64.zip` | 双击 `CodeAgent Desktop.exe`，也可以把一个项目文件夹拖到该图标 |
| Mac，Apple 芯片 | `CodeAgent-macos-arm64-app.zip` | 打开 `CodeAgent.app` 并选择项目 |
| Mac，Intel 芯片 | `CodeAgent-macos-x64-app.zip` | 打开 `CodeAgent.app` 并选择项目 |
| Linux，x86-64 | `CodeAgent-linux-x64.zip` | `./codeagent desktop --view setup` |
| VS Code | `codeagent-local-0.5.0.vsix` | 从 VSIX 安装，再把 `codeagent.executable` 指向上面下载的程序 |

以每个 Release 列出的已验证架构为准。macOS 的便携包文件名不含 `-app`。Apple 芯片与 Intel 可在“关于本机”区分。Linux 需要兼容的 glibc 和桌面库。没有图形环境时可使用终端或本机网页。校验方法、系统要求和启动排错见[本地上手](docs/quickstart.md)。

### 第一次使用

1. **选择项目**。建议先打开一个可以丢弃的小项目。在模型设置页选择本机的 `llama-server` 程序及 GGUF 文件，或者配置自己的模型服务。安装包不附带权重、API 密钥或付费账号。
2. **先只读**。输入“找到测试入口，列出失败最可能涉及的文件和验证方法”。在「计划」里核对拟采取的步骤。长对话可固定目标、手动压缩或继续原会话。
3. **限定改动**。启用逐次确认后，在「预算与用量」中选择允许改动的文件。可指定必须有实质变更的文件、文本条件和已登记的验证命令。审批前核对 diff。遇到断线，先看历史和文件状态。
4. **核对结果**。从变更面板查看文件和检查点，运行项目测试，按需回退。在[入门示例](docs/quickstart.md#第一次修复和恢复)里可以验证修改前后的加法结果和重启后的会话恢复。

<details>
<summary>查看窄屏对话与文件限制</summary>

<p>
  <img src="docs/images/mobile.png" width="285" alt="深色对话界面和压缩后的历史">
  <img src="docs/images/limits.png" width="285" alt="限制允许修改的文件与单轮预算">
</p>

截图来自隔离示例项目和本机模拟服务，界面展示的数据不涉及在线账号。网页服务默认仅在本机回环地址可用。请勿公开访问链接。

</details>

## 日常操作

| 任务 | 入口 |
| --- | --- |
| 对话与编程 | 原生桌面 `desktop`、本地网页 `ui`、终端 `tui`、非交互 `exec`、`plan`、`review` |
| 长会话 | `resume`、`fork`、`compact`、`context`、项目记忆、目标、归档、导出与检查点 |
| 编辑和验证 | 版本校验、单文件与批量编辑、审批、Git 差异与 worktree、`verify`、条件回退 |
| 协作与扩展 | 只读子任务、独立工作树、MCP、Skills、插件、Hooks、语言服务和 VS Code |
| 自动化 | 任务依赖、运行预算、暂停、恢复、收件箱和执行记录 |
| 诊断 | `doctor`、`build-info`、`config check --all`、运行追踪、用量与审计 |

部分工具需要另装可信程序、配置权限或接入外部服务。模型使用 Responses、Chat Completions 或 Anthropic Messages 协议。对外服务的权限、网络与费用由使用者配置。模型输出需要验证，尤其是生成的命令及依赖更新。

### 命令行

在解压目录执行。Windows 使用 `.\codeagent.exe`，macOS 和 Linux 使用 `./codeagent`。前两条命令不需要模型。

```powershell
.\codeagent.exe build-info
.\codeagent.exe doctor
.\codeagent.exe -C "D:\Projects\demo" desktop --view setup
```

已有本机推理程序和权重时，可直接启动网页。替换命令中的路径，默认以只读模式运行。追加 `--edit` 开启带审批的文件编辑。

```sh
./codeagent -C "$HOME/Projects/demo" local \
  --server "$HOME/llama/llama-server" \
  --model "$HOME/Models/model.gguf"
```

使用自备模型 API 时请参阅[配置示例](config.example.toml)和[操作手册](docs/operator-guide.md)。把凭据放在服务进程的环境变量中，配置文件里只填写变量名。使用第三方模型可能将你选择的项目内容发送至该服务。本地文件范围只限制受控编辑工具，不能约束另行授权的主机程序。请先信任项目、模型运行程序和工具，再启用执行权限。

## 从源码构建

需要 Git、PowerShell 7、Rust 1.99.1 及对应平台的原生编译工具。Windows 使用 MSVC 与 Windows SDK，Linux 需要 CMake、pkg-config、DBus、OpenSSL 和图形库，macOS 使用 Xcode 命令行工具。首次获取依赖需要联网。

```powershell
git clone https://github.com/Coinsi/code-agent.git
Set-Location code-agent
./scripts/fetch-upstream.ps1
./scripts/build.ps1 -Action release
```

产物在 `target/optimized/release`。Windows 可再运行 `./scripts/build.ps1 -Action launcher`。开发调试、模拟服务与测试说明见[开发手册](docs/development.md)。维护者可在 Actions 手动选择 [Native downloads](https://github.com/Coinsi/code-agent/actions/workflows/packages.yml) 和目标架构。每次构建核对上游提交、依赖锁、可执行文件、安装与卸载。

## 版本和验收范围

当前版本为 **0.1.0-dev.1 预览版**。最近两轮 Windows 本机模型评测分别通过 135/150 和 131/150，后者在适用的任务上启用更严格的编辑范围。小型任务集的结果只能说明该配置下的表现。在线 OpenAI 和 Anthropic 服务没有做真实账号验收。

- [验收记录](docs/implementation-status.md) · [120 项范围](docs/feature-matrix.md) · [阶段计划](PLAN.md)
- [插件兼容性](docs/plugin-compatibility.md) · [协议边界](docs/provider-adapter-boundary.md) · [上游版本](upstream.lock.json)
- [下载与安装](docs/quickstart.md) · [权限、隔离与恢复](docs/operator-guide.md)

CodeAgent 是独立项目，使用固定提交的 [OpenAI Codex Rust 源码](https://github.com/openai/codex/tree/a3d93e1e692f1144cf8685175a5d1f6bf7294f57)。本项目采用 [Apache-2.0](LICENSE)，保留[上游声明](NOTICE)。便携包包含第三方许可文本、依赖清单与待人工核对项，详见 `THIRD-PARTY-NOTICES.txt` 和 `inventory.json`。
