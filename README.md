# CodeAgent

**在自己的项目里读代码、审查改动、验证结果。** CodeAgent 是一款本地优先的 Rust 编程助手。桌面应用、网页、终端和 VS Code 使用同一套执行引擎。可以接入自己的模型服务，也可以用 llama.cpp 在本机运行 GGUF 模型。

[下载预览版](https://github.com/Coinsi/code-agent/releases/tag/v0.1.0-dev.1) · [第一次修复](docs/quickstart.md#第一次修复和恢复) · [配置与权限](docs/operator-guide.md) · [VS Code](editors/vscode/README.md) · [构建记录](https://github.com/Coinsi/code-agent/actions/workflows/packages.yml)

![在对话右侧检查工作区中的实际变更](docs/images/workbench.png)

## 下载与启动

点击下表中的文件即可下载 [0.1.0-dev.1 预览版](https://github.com/Coinsi/code-agent/releases/tag/v0.1.0-dev.1)，也可在[所有版本](https://github.com/Coinsi/code-agent/releases)展开 **Assets**。GitHub 自动生成的 Source code 需要自行编译。

旧版安装包里的登录提示适用于当时的私有预览。现在可以直接从网页下载。请同时保留发布说明中的[第三方许可补充](docs/releases/v0.1.0-dev.1.md#第三方许可补充)。

| 系统 | 选择文件 | 解压后运行 |
| --- | --- | --- |
| Windows x64 | [CodeAgent-windows-x64.zip](https://github.com/Coinsi/code-agent/releases/download/v0.1.0-dev.1/CodeAgent-windows-x64.zip) | 双击 `CodeAgent Desktop.exe`，也可以把一个项目文件夹拖到该图标 |
| Mac，Apple 芯片 | [CodeAgent-macos-arm64-app.zip](https://github.com/Coinsi/code-agent/releases/download/v0.1.0-dev.1/CodeAgent-macos-arm64-app.zip) | 打开 `CodeAgent.app` 并选择项目 |
| Mac，Intel 芯片 | [CodeAgent-macos-x64-app.zip](https://github.com/Coinsi/code-agent/releases/download/v0.1.0-dev.1/CodeAgent-macos-x64-app.zip) | 打开 `CodeAgent.app` 并选择项目 |
| Linux，x86-64 | [CodeAgent-linux-x64.zip](https://github.com/Coinsi/code-agent/releases/download/v0.1.0-dev.1/CodeAgent-linux-x64.zip) | `./codeagent desktop --view setup` |
| VS Code | [codeagent-local-0.5.0.vsix](https://github.com/Coinsi/code-agent/releases/download/v0.1.0-dev.1/codeagent-local-0.5.0.vsix) | 从 VSIX 安装，再把 `codeagent.executable` 指向上面下载的程序 |

**Mac 命令行包**　[CodeAgent-macos-arm64.zip](https://github.com/Coinsi/code-agent/releases/download/v0.1.0-dev.1/CodeAgent-macos-arm64.zip) · [CodeAgent-macos-x64.zip](https://github.com/Coinsi/code-agent/releases/download/v0.1.0-dev.1/CodeAgent-macos-x64.zip)。芯片类型可在“关于本机”查看。App 已包含命令行程序，无需重复下载。

下载后请对照 [SHA256SUMS.txt](https://github.com/Coinsi/code-agent/releases/download/v0.1.0-dev.1/SHA256SUMS.txt) 校验对应行，一致后解压到新目录。Windows 的 PowerShell 用 `Get-FileHash .\CodeAgent-windows-x64.zip -Algorithm SHA256`。macOS 用 `shasum -a 256 文件名`，Linux 用 `sha256sum 文件名`。系统要求、启动排错和离线示例见[本地上手](docs/quickstart.md)。

- Windows 包未使用发行者证书签名。Mac App 要求 macOS 13 或更高版本，使用本地签名，未使用 Developer ID 或 Apple 公证，首次运行可能受系统限制。请先核对来源和校验值，再查阅 [Apple 的打开说明](https://support.apple.com/guide/mac-help/open-a-mac-app-from-an-unknown-developer-mh40616/mac)。
- Linux x64 构建使用 Ubuntu 22.04，依赖 glibc 2.35 和 OpenSSL 3。桌面需要图形会话、OpenGL 和系统窗口库。没有图形会话时可用终端。
- **桌面无法启动时**，若系统提示显卡或 OpenGL 版本过低，可在解压目录运行 `.\codeagent.exe -C "D:\Projects\demo" ui`（Windows）或 `./codeagent -C "$HOME/Projects/demo" ui`（macOS 和 Linux）。请替换项目路径。该方式在本机浏览器打开工作台，请勿分享含访问凭据的地址。

<details>
<summary>用 GitHub CLI 下载指定文件</summary>

登录 GitHub CLI 后，执行以下命令下载 Windows x64 包和校验表。其他平台请替换表中的文件名。

```sh
gh release download v0.1.0-dev.1 --repo Coinsi/code-agent --pattern CodeAgent-windows-x64.zip --pattern SHA256SUMS.txt
```

此版本在 Releases 中标记为 Pre-release，请使用命令中的完整标签。

</details>

### 从旧版升级

使用便携包时，先关闭应用，备份[数据目录](docs/operator-guide.md#数据目录配置和权限)和项目。把新包完整解压到另一个目录，保留原安装文件夹。用同一项目路径及数据目录启动新程序，核对历史会话和配置。确认无误后再处理旧安装。如需回退，先退出新程序，再用旧文件夹启动。切换程序不会自动还原数据库或项目文件。预览版已验证同版本号的不同构建间升级和回退，跨版本迁移仍需单独确认。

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

**记忆和压缩**　项目笔记通过 `features.memory` 启用，可查看、修改、固定和删除。`features.auto_memory` 控制自动写入，本机快捷启动默认关闭自动写入。用 `compact last` 手动压缩，或通过 `provider.auto_compact_token_limit` 配置自动压缩。原始对话保留，重要要求请固定到任务目标。详见[对话、记忆与上下文](docs/operator-guide.md#对话记忆与上下文)。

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

当前下载包对应 [`v0.1.0-dev.1` 标签](https://github.com/Coinsi/code-agent/tree/v0.1.0-dev.1)。以下结果仅适用于这个版本。主分支包含后续修复，复核安装包时请使用[标签中的校验脚本和记录](docs/development.md#从已发布版本复核下载)。

预览版在[项目的 120 项验收条件](docs/verification.md)中通过 **117 项**。工作树操作记录的快速点击测试未通过，详见[专项记录](docs/validation/worktree.md)。OpenAI Responses 和 Anthropic Messages 这两项完成了协议模拟和本地推理测试，尚未用官方在线账号验收。

[Linux 下载包与本机模型](docs/validation/linux-model.md)在 40 道独立任务中通过 28 道。[开发阶段的 Windows 本机模型评测](docs/validation/local-models.md)使用 50 题、每题 3 轮，两批分别通过 135/150 和 131/150。两套测试使用不同题集和配置，结果只反映对应环境。

**工作树操作记录**　打开「Git 记录 → 工作树」后，等分支列表出现再点「工作树操作记录」。过早点击可能提示 `workspace_busy`。关闭对话框、等当前操作结束后重新打开即可。请先核对原操作的实际结果，避免重复提交或合并。[主分支修复](https://github.com/Coinsi/code-agent/commit/dc4f78b39ad81af25a056b2ba31ebad4b4359991)已在 Windows 浏览器复测，未包含在此标签的下载包里。

- [四个安装目标的测试和截图](docs/verification.md#github-原生构建) · [响应时间与长会话](docs/validation/runtime.md) · [复核下载包](docs/development.md#从已发布版本复核下载)
- [逐项验收和剩余问题](docs/verification.md) · [120 项范围](docs/feature-matrix.md) · [阶段计划](PLAN.md)
- [版本验证记录](docs/implementation-status.md) · [本地模型逐题结果](docs/validation/local-models.md) · [客户端对照](docs/validation/reference.md)
- [插件兼容性](docs/plugin-compatibility.md) · [协议边界](docs/provider-adapter-boundary.md) · [上游版本](upstream.lock.json)
- [下载与安装](docs/quickstart.md) · [权限、隔离与恢复](docs/operator-guide.md)

CodeAgent 是独立项目，使用固定提交的 [OpenAI Codex Rust 源码](https://github.com/openai/codex/tree/a3d93e1e692f1144cf8685175a5d1f6bf7294f57)。项目代码采用 [Apache-2.0](LICENSE)，保留[上游声明](NOTICE)。内置中文字体改自 [Noto Sans SC](https://github.com/google/fonts/tree/97b86ff6f36da243cc5de16185f9e82eebec2970/ofl/notosanssc)，适用 [SIL OFL 1.1](crates/codeagent-cli/assets/OFL.txt)。

预览包中的 `THIRD-PARTY-NOTICES.txt` 与 `inventory.json` 保留构建时的记录。两项 MIT 依赖的署名和条款见 [debugserver-types](licenses/debugserver-types.txt) 和 [dispatch](licenses/dispatch.txt)。
