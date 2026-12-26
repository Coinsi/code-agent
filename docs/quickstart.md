# CodeAgent 本地上手

CodeAgent 使用本机 Rust 引擎。桌面、网页、终端和 VS Code 共享同一个项目的数据。**先用一个独立的小项目走完修改和恢复**。安装包不包含模型、推理程序、API 凭据或系统沙箱。

## 选择安装包

在 [GitHub Releases](https://github.com/Coinsi/code-agent/releases) 展开 **Assets**，下载对应系统的文件和 `SHA256SUMS.txt`，校验一致后解压到新目录。GitHub 自动生成的 Source code 需要编译。预览包的[第三方许可补充](releases/v0.1.0-dev.1.md#第三方许可补充)随发布说明提供。

| 平台 | 文件 | 启动方式 |
| --- | --- | --- |
| Windows x64 | `CodeAgent-windows-x64.zip` | 双击 `CodeAgent Desktop.exe` |
| macOS Apple 芯片 | `CodeAgent-macos-arm64-app.zip` | 完整解压后打开 `CodeAgent.app`，选择项目 |
| macOS Intel 芯片 | `CodeAgent-macos-x64-app.zip` | 使用同架构的 `CodeAgent.app` |
| macOS 命令行 | `CodeAgent-macos-arm64.zip` 或 `CodeAgent-macos-x64.zip` | 在解压目录运行 `./codeagent --version` |
| Linux x64 | `CodeAgent-linux-x64.zip` | 图形会话中运行 `./codeagent desktop --view setup` |

仅以下方 Release 实际列出的文件为准。macOS 在“关于本机”查看芯片，或用 `uname -m`，其中 `arm64` 是 Apple 芯片，`x86_64` 为 Intel 进程。桌面 App 使用本地签名，未使用 Developer ID，也没有 Apple 公证。系统可能阻止首次运行。仅在你信任发布者且核验了文件后，按 [Apple 的打开应用说明](https://support.apple.com/guide/mac-help/open-a-mac-app-from-an-unknown-developer-mh40616/mac) 操作。App 内的命令行入口为 `CodeAgent.app/Contents/MacOS/codeagent`。

macOS 用 `shasum -a 256 文件名`，Linux 用 `sha256sum 文件名`。若解压工具没有保留可执行权限，可在确认校验通过后对便携包内的主程序运行 `chmod +x ./codeagent`。先运行 `./codeagent build-info` 查看实际架构和版本。可用 `./codeagent -C "/项目的完整路径" ui` 启动本机网页，或在终端里运行 `./codeagent -C "/项目的完整路径" tui`。这两个入口需要先在设置或配置文件中指定模型。本地模型模式可直接用 `./codeagent -C "/项目的完整路径" local --server "/可信路径/llama-server" --model "/模型路径/model.gguf" --edit` 打开网页。

## 打开工作台

1. 对照可信渠道给出的压缩包 SHA-256。Windows 可用 `Get-FileHash .\codeagent.zip -Algorithm SHA256`。校验完成后解压到个人可写目录。请勿在压缩包里直接运行。
2. Windows 桌面包可双击 `CodeAgent Desktop.exe`，也可把**一个项目文件夹**拖到该图标上。普通包用 `.\codeagent.exe desktop --view setup`。Linux 图形会话可运行 `./codeagent desktop --view setup`。没有图形会话时可用下文的终端入口。
3. 如果已有可信的 llama.cpp 和 GGUF 模型，选择项目、`llama-server.exe`（macOS 与 Linux 为 `llama-server`）和权重文件。保留推理程序同目录的动态库。默认设备 `auto`，内存不足时可试 `cpu` 和 8192。推理预算默认关闭。支持推理的模型可选择 768 或 1536 个 token，耗时可能增加。先不勾选视觉文件。只有使用匹配的视觉投影模型时才添加它。
4. 要修改文件，选择「每次写入前确认」。先点「检查启动选项」，核对完整路径，再点「确认并启动」。程序以当前用户权限运行，请只选择可信文件。勾选记住模型和设备后，同一数据目录下次可手动填入路径，启动前会核对程序、权重和投影文件指纹。更换文件时先清除记录。项目路径、临时口令和写入权限不会保存在这条记录里。
5. 需要网页全功能面板时，在桌面左下角点「网页工作台」。浏览器和桌面看到同一任务。连接地址带有完整访问凭据，**请勿转发或粘到聊天里**。断开网页连接保留桌面任务，退出持有服务的窗口会停止服务。

本机启动会临时使用文件工具，关闭模型的命令、联网、MCP、Hooks 和插件入口，默认只读。全局或组织策略可能进一步收紧权限。文件工具会在当前用户权限下读取项目，**没有创建操作系统沙箱**。项目不可信时先使用已经隔离的环境。请把程序、模型和数据目录放在项目外。

此版本实测过 [llama.cpp](https://github.com/ggml-org/llama.cpp/releases) 的 b13171 和 [Qwen3.5-4B GGUF](https://huggingface.co/unsloth/Qwen3.5-4B-GGUF) 的 Q5_K_M 权重。兼容性还取决于工具模板、驱动、可用内存与服务版本。已有模型 API 的用户也可返回工作台，在「设置」中选择协议、服务地址、模型和凭据**环境变量名**。详见 [操作手册](operator-guide.md)。

## 第一次修复和恢复

在新建的项目文件夹里创建 UTF-8 文件 `calc.py`，内容如下。

```python
def add(a, b):
    return a - b
```

选中该项目，用「执行」模式发送下面的任务。

> 修复 calc.py 里的 add 函数。先读取文件，再用 edit_file 的 splice 把 a - b 改成 a + b。只改这一个表达式。完成后简短回复。请记住本次工单号 CA-7814。

检查审批里只有 `calc.py` 的一行从减法改成加法，再选「允许一次」。核对磁盘上的文件和「变更」记录。若模型未提出正确补丁，拒绝后指出具体偏差。仅当你自己创建了上面这个小项目、确认代码安全且有 Python 时，可在该目录运行下面的检查。

```powershell
python -I -c "import runpy; assert runpy.run_path('calc.py')['add'](7, 3) == 10; print('OK')"
```

退出后使用同一程序、模型、投影文件、数据目录和项目重新启动。在侧栏打开之前的对话，发送「只回复上一轮工单号，保持原样」。这一步测试**历史恢复**。另开一条对话自动取回项目知识，需要另行启用项目记忆。

## 终端和 VS Code

PowerShell 里先把下面四条路径换成本机位置，保留引号。默认数据目录为 `%LOCALAPPDATA%\CodeAgent`。**下列示例使用单独的数据目录**，不会显示其他目录里的会话。

```powershell
$ca = "D:\CodeAgent\codeagent.exe"
$project = "D:\Projects\demo"
$server = "D:\llama\llama-server.exe"
$model = "D:\Models\Qwen3.5-4B-Q5_K_M.gguf"
$state = Join-Path $env:LOCALAPPDATA "CodeAgent-Demo"
$base = @("--home", $state, "-C", $project)
$gguf = @("local", "--server", $server, "--model", $model)
& $ca @base doctor
& $ca @base @gguf --edit desktop
& $ca @base sessions
& $ca @base @gguf resume last "只回复上一轮工单号，保持原样" --no-tools --json
```

每个 `local` 命令会独立启动和释放推理服务。要持续交互，选一个入口运行即可。

| 使用方式 | PowerShell 命令 |
| --- | --- |
| 网页，逐次确认编辑 | `& $ca @base @gguf --edit` |
| 终端全屏 | `& $ca @base @gguf --edit tui` |
| 启用推理的只读规划 | `& $ca @base @gguf --reasoning-budget 768 plan "分析失败的原因"` |
| 只读规划 | `& $ca @base @gguf plan "梳理测试入口"` |
| 压缩最近的会话 | `& $ca @base @gguf compact last` |
| 检查本地会话的上下文 | `& $ca @base context last` |

VS Code 另装 CodeAgent 的 VSIX。使用「从 VSIX 安装」，在用户设置中指定程序与模型的完整路径，再打开受到信任的项目。不需要另开网页服务。配置示例和启动故障处理见 [操作手册](operator-guide.md)。

## 遇到问题

- **程序找不到模型**。检查 GGUF 文件、配套动态库和程序版本。不同服务的命令行参数不通用。先关闭自己不用的模型窗口，或切换 CPU。
- **只读或无法启动**。先运行 `codeagent config explain`、`codeagent policy`、`codeagent doctor`。如果显式要求沙箱，请使用配置好的沙箱和服务。请勿为规避策略而改动受管配置。
- **找不到会话**。核对项目的实际路径和数据目录，检查归档。模型内容、供应方或权限改变可能使原会话无法继续。可在新会话使用审阅过的导出文本。
- **工具执行被中断**。先检查文件、Git 和任务记录，核实实际结果，再决定是否重试。不要把“连接断开”理解成“操作未发生”。
- **升级与卸载**。便携版先关闭窗口，保留旧文件夹并解压到新位置。使用版本化安装器时请按 [安装与回退](operator-guide.md#安装与回退) 操作。项目和数据目录独立保留。
