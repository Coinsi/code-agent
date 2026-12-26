# 从源码构建和验证 CodeAgent

普通使用请直接[下载安装包](../README.md#下载与启动)。本页适合准备修改代码或复核某次发布的人。所有示例都从仓库根目录执行，命令默认使用 PowerShell 7。macOS 和 Linux 用 `pwsh` 运行 `.ps1` 脚本，用 `./target/debug/codeagent` 替换示例中的 Windows 程序名。

要复核现有安装包，请先按[从已发布版本复核下载](#从已发布版本复核下载)取得对应标签的源码。`v0.1.0-dev.1` 发布后，主分支更新了工作树页面。直接从主分支运行 `verify-release.py --evidence` 或 `report-features.py --check` 对照旧包时，源码摘要会不匹配。

## 依赖和构建

准备 Git、PowerShell 7、Rustup 和可用的原生工具链。以 [rust-toolchain.toml](../rust-toolchain.toml) 和 [Cargo.lock](../Cargo.lock) 为准。当前工具链为 Rust 1.99.1。依赖图比较大，需要留出额外的编译空间。一般只需要构建 `codeagent-cli`。

| 系统 | 本机编译要求 |
| --- | --- |
| Windows x64 | MSVC C++ Build Tools、Windows SDK、CMake。构建脚本会查找 Visual Studio 安装内的 CMake 和 Ninja。 |
| Linux x64 | C++ 工具链、CMake、Ninja、pkg-config、OpenSSL、D-Bus 和 X11 开发包。桌面自动检查使用 Xvfb 与 xauth。Ubuntu 的包名见[构建流程](../.github/workflows/packages.yml)。 |
| macOS | Xcode 命令行工具、CMake 和 pkg-config。打包使用系统的 codesign、plutil 和 ditto。 |

```powershell
./scripts/fetch-upstream.ps1
./scripts/fetch-upstream.ps1 -VerifyOnly
./scripts/build.ps1 -Action product
./scripts/build.ps1 -Action test
./scripts/build.ps1 -Action lint
cargo fmt -p codeagent-config -p codeagent-protocol -p codeagent-engine -p codeagent-cli -- --check
```

首次获取依赖需要联网。`fetch-upstream.ps1` 按 [upstream.lock.json](../upstream.lock.json) 获取固定版 Codex 到 `vendor/codex`，核对远端、提交、Git 树和文件摘要。已有修改时它会停止，先保留本地修改。该目录独立于产品 Git 仓库。普通构建使用 `--locked`。仅在有意重新解析依赖时使用 `-Unlocked`。格式检查指定四个产品 crate，可避免改动本机的上游目录。

```powershell
./scripts/build.ps1 -Action release
if ($IsWindows) { ./scripts/build.ps1 -Action launcher }
$program = if ($IsWindows) { "target/optimized/release/codeagent.exe" } else { "target/optimized/release/codeagent" }
& $program build-info
```

可执行文件在 `target/optimized/release`。Windows 启动器需要与 `codeagent.exe` 放在同一目录。调试构建在 `target/debug`。仓库的打包工作流针对托管机器设置了发布优化等级和编译并行数。两次构建可能有相同的源码指纹、不同的程序摘要。分发前请检查诊断信息中可能存在的本地构建目录。

### 中文字体

桌面程序内置 [CodeAgent CJK Regular](../crates/codeagent-cli/assets/CodeAgentCJK-Regular.ttf)，无须在系统目录额外安装字体。原始文件为 [Noto Sans SC](https://github.com/google/fonts/tree/97b86ff6f36da243cc5de16185f9e82eebec2970/ofl/notosanssc) 的可变字体。使用 [build-fallback-font.py](../scripts/build-fallback-font.py) 和 FontTools 4.65.0 生成静态常规体，保留 30,890 个字符映射，并改用独立的字体名称。脚本校验上游文件摘要。普通构建不运行字体转换。

生成的字体 SHA-256 为 `74edac22a2eb92c63e147258aa0ce3487494d672b56d4a9207c047368a2edc85`。发布包中的 `OFL.txt` 对应[字体许可](../crates/codeagent-cli/assets/OFL.txt)。Rust 测试和截图命令均检查中文界面文字能否在正文和等宽字体中显示。

## 离线功能回归

验收脚本使用 Python 3.11 以上、Node.js、Git、PowerShell 7 和本机回环连接。下列示例使用 Python 3.13 和 Node.js 24。先在独立的 Python 环境中安装 `psutil==7.2.2` 和 `fastjsonschema==2.21.2`。`scripts/accept.py` 会记录测试输入快照、各组终态、报告摘要和程序指纹。可对同一目录使用 `--resume`，只重试失败和中断的测试。程序、测试输入或参数变化时要使用新的结果目录。

```powershell
$program = if ($IsWindows) { "target/debug/codeagent.exe" } else { "target/debug/codeagent" }
$proof = "evals/runs/check-" + [guid]::NewGuid().ToString("N")
python -B -X utf8 scripts/accept.py --binary $program --out $proof --only schema guide verification memory providers basic policy cli
Get-Content "$proof/acceptance-public.json"
```

- 使用 `--suite ci` 扩大到协议、恢复、工具、文件、Git、调度和模拟服务。`--suite unix` 增加 Unix PTY 验收。完整列表见 [accept.py](../scripts/accept.py)。
- `--suite desktop` 需要通过 `--browser` 提供已安装的 Chromium 系浏览器，并在本机提供 Playwright。`--suite windows` 还需要 VS Code、WSL2、Docker 等环境。可用 `--only` 选择可用的专项脚本。测试会创建临时项目，部分会实际运行子进程。
- `scripts/test-native.py --binary <路径> --report <新文件>` 检查本机后端。Linux 需可用的 bubblewrap 和系统允许的命名空间，macOS 需可用的 Seatbelt。Windows 的 `native` 缺省测试验证未选后端时能否正确拒绝，真正的 AppContainer 检查见 [test-appcontainer.py](../scripts/test-appcontainer.py)。
- `scripts/test-typed-providers.py` 使用 `openai`、`anthropic` 和 `pydantic` 的协议类型，对三个回环端点完成同一编码任务。它不会调用在线模型。受控模型响应能检查请求、权限和实际文件变化。推理能力另见[本地模型评测](validation/local-models.md)。

使用自己的可信 llama.cpp 和 GGUF 文件时，可显式运行桌面模型测试。环境变量只对当前终端和子进程生效。不要把凭据、模型、用户主目录或原始会话放进仓库和发布包。

```powershell
$env:CODEAGENT_TEST_LLAMA_SERVER = (Resolve-Path "D:/Models/llama/llama-server.exe").Path
$env:CODEAGENT_TEST_GGUF = (Resolve-Path "D:/Models/model.gguf").Path
cargo test --locked -p codeagent-cli --bin codeagent start_explicit_model_in_desktop -- --ignored
```

## 可复核的 Git 服务测试

[scripts/run-gitea.py](../scripts/run-gitea.py) 运行真实的 Gitea 1.27.3、临时私有仓库和本机临时生成的测试令牌。只在内存文件系统内创建数据，容器结束后销毁。它会实际推送测试分支和创建拉取请求。不会读取当前项目、挂载主机 Git 配置或连接 GitHub。提供本机已有的 Linux x64 镜像，其中包含 Debian 12、Git、Python 3.11+、xz-utils、coreutils、OpenSSL 3 和 nobody 用户，以及 Linux 的 CodeAgent 二进制。

```sh
python3 -B scripts/run-gitea.py --binary /path/to/codeagent \
  --gitea-xz /path/to/gitea-1.27.3-linux-amd64.xz \
  --image codeagent-gitea:debian12 --evidence evals/runs/gitea-check
```

压缩包和解压后程序的 SHA-256 分别为 `acdc052132d7abea16353e41ac83227685e616ec844170043d8dc1cea83eba2e` 与 `4da93c2c10b6980c359bcb86d5573ebfd7770e2e151756534edee24c8c12d971`。安装文件、镜像和令牌均不随本仓库分发。

## 构建下载包

在 GitHub 的 [Native downloads](https://github.com/Coinsi/code-agent/actions/workflows/packages.yml) 中手动选择架构。工作流仅有读取仓库内容的权限，自动核对平台、构建、安装、修改文件、恢复、卸载、命令隔离和桌面截图。工作流产物只保留几天，正式的预览包在 [Releases](https://github.com/Coinsi/code-agent/releases) 中。CI 没有向仓库写入或发布版本的步骤。

需要验证升级时，将同架构上次缓存的可信二进制 SHA-256 填入 `previous_sha256`。工作流会在编译前核对并保留该程序，测试旧程序读取会话、拒绝错误校验值、安装本次便携包、回退与篡改检测。缓存已过期或校验值有误时会失败。首次构建可留空，此次报告不会标注已验证升级。缓存只用于本仓库的受信任提交。

Windows 托管构建机的服务会话缺少桌面所需的图形能力。[绘图脚本](../scripts/runner-graphics.ps1)只在一次性目录下载并核验固定版本的 Mesa，复制与待发布文件 SHA-256 相同的主程序后截图。程序包中没有这个 DLL。图形测试和命令隔离相互独立。

- [Windows 兼容性检查](../.github/workflows/windows-compatibility.yml)可对已知可信的缓存程序做快速诊断。需输入对应 SHA-256，会检查嵌套命令、临时目录、引号、UTF-8 和桌面截图。工作流不修改系统图形设置。
- 原生包的每次运行都会检查刚编译的程序。Windows AppContainer 使用独立临时目录保存编码切换的状态文字。有的服务账号不能打开 `NUL` 设备，执行自定义命令时请注意该区别。

在本地试打包时，复制独立的可执行文件。Cargo 常会把最终程序与 `deps` 里的文件创建为硬链接，版本化安装器拒绝硬链接和符号链接。目标目录要是新目录。

```powershell
$out = "evals/runs/package-" + [guid]::NewGuid().ToString("N")
New-Item -ItemType Directory -Path $out | Out-Null
$exe = if ($IsWindows) { "codeagent.exe" } else { "codeagent" }
$bin = Join-Path $out $exe
Copy-Item -LiteralPath "target/optimized/release/$exe" -Destination $bin
$launcher = @()
if ($IsWindows) { $launcher = @("--launcher","target/optimized/release/CodeAgent Desktop.exe") }
python -B scripts/inventory.py --binary $bin --out "$out/inventory"
python -B scripts/test-package.py --binary $bin --inventory "$out/inventory" --evidence "$out/installation" @launcher
```

Mac 上再执行 `python3 scripts/macos/bundle.py 路径/codeagent.zip 路径/CodeAgent-macos-arm64-app.zip`，Intel 版本相应使用 `x64`。该流程只做本地签名与校验。VS Code 扩展用 `python editors/vscode/package.py dist/codeagent-local-0.5.0.vsix` 构建。

把六个 ZIP 和一个 VSIX 放在同一个空目录。`verify-release.py` 静态读取 ZIP 结构、可执行文件头、资源、源码与 SPDX 摘要，不执行下载的程序。同时核对 Mac 两种包的系统版本要求、动态库引用、App 资源摘要以及签名前后的程序指令区。可先执行 `python3 -B scripts/test-release-verifier.py` 跑离线回归。发布前生成校验文件，下载后在匹配的源码标签中校验完整目录。`--evidence` 还会和标签里的四份原生验收摘要、VS Code 实际安装记录对照，适合用于复核下载的文件。请先确认源码标签来自你信任的仓库。

```sh
python3 -B scripts/verify-release.py dist/v0.1.0-dev.1 --write-sums
python3 -B scripts/verify-release.py dist/v0.1.0-dev.1 --evidence
python3 -B scripts/verify-release.py --asset dist/v0.1.0-dev.1/CodeAgent-linux-x64.zip
```

在 macOS 上执行 `python3 -I -B scripts/macos/check-profile.py` 能先验证系统 shell、工作区、外部文件、链接和回环连接的权限。该脚本读取产品内的规则，完整的编译版入口仍需由 `scripts/test-native.py` 验证。

### 从已发布版本复核下载

下列步骤适合没有本地构建缓存、模型或原始评测文件的机器。登录 GitHub CLI 后，在一个新的目录中执行。源码和下载包使用同一个版本标签。校验脚本需要 Python 3.11 或更高版本，使用标准库。

`v0.1.0-dev.1` 的校验脚本检查原有 8 个附件。输出的 `notices_to_review` 反映构建时的记录。请单独保留[补充署名和许可条款](releases/v0.1.0-dev.1.md#第三方许可补充)，放在校验目录之外。

```powershell
$tag = 'v0.1.0-dev.1'
$repo = 'Coinsi/code-agent'
gh repo clone $repo source -- --branch $tag --depth 1
if ($LASTEXITCODE) { throw '读取标签失败' }
gh release download $tag --repo $repo --dir downloads
if ($LASTEXITCODE) { throw '下载未完成' }
python -B source/scripts/verify-release.py downloads --evidence
if ($LASTEXITCODE) { throw '有文件缺失或与记录不符' }
```

全部通过时会输出七条 JSON 记录，对应六个 ZIP 和一个 VSIX。校验表单独比对。只下载一个便携包时可用 `python -B source/scripts/verify-release.py --asset downloads/CodeAgent-linux-x64.zip --evidence`。完整目录模式还会比对 Mac App 与同架构便携包中的代码。脚本验证内容与仓库记录是否一致，无法代替发行者签名或系统公证。

### 核对 GitHub 构建记录

工作流产物仍可用时，在同一份源码的干净检出中运行以下命令。替换运行编号和架构名，需要 GitHub CLI 已登录。`native_evidence.py` 验证检查组、安装报告、依赖清单、可执行文件、隔离结果、桌面截图和可选的升级记录。它不会执行下载的二进制。运行记录由 GitHub 提供，摘要用于复核文件一致性。

```powershell
$run = Read-Host 'GitHub Actions 运行编号'
$arch = 'linux-x64'
$out = "evals/runs/github-$run"
gh run download $run --repo Coinsi/code-agent --dir $out --pattern '*'
gh run view $run --repo Coinsi/code-agent --json databaseId,attempt,displayTitle,headBranch,headSha,conclusion,event,url,jobs |
  Set-Content "$out/run.json" -Encoding utf8NoBOM
python -B scripts/native_evidence.py $out $arch --out "$out/verified.json"
```

### 只使用下载的 Linux 程序做本地模型验收

在已安装 Docker、并已准备好本地模型和推理程序的机器上，用 `--standalone --client codeagent` 可直接使用解压后的 Linux x64 文件。脚本先检查只读挂载内的程序摘要，再在无外部网络的容器内运行独立任务。通过标准输入与输出把模型请求转给本机推理程序。模型与镜像需自行提供。下例的本机测试镜像需要 Linux x64、Python 3、Git 及运行程序的动态库，隐藏断言使用另一个 Python 镜像。两个镜像均需事先存在。

```powershell
python -B scripts/eval-reference.py --standalone --client codeagent --binary ./codeagent --model ./model.gguf --server ./llama-server.exe --device Vulkan1 --tag codeagent-desktop-local:1.99.1 --image python:3.13-slim --output evals/runs/my-linux-model
python -B scripts/report-reference.py evals/runs/my-linux-model --output evals/runs/my-linux-report
```

把 `--device` 改为本机 llama.cpp 支持的设备。`--only last-page fresh-lists` 可先跑两题。补跑时保持原参数并加 `--resume`，脚本会检查配置、任务与程序摘要，仅补跑缺失或无效记录。测试执行完毕仍可能有未通过的题目，请查看 `report.md`。

## 记录与边界

[逐项报告](verification.md)按[功能矩阵](feature-matrix.md)原始条件统计。`docs/verification-index.json` 中保留源码、测试、服务与构建指纹，`docs/validation` 提供已精简的可分享摘要。`scripts/report-features.py --check` 要求原验收工作区有[索引配置](verification-sources.json)中列出的完整本地证据。干净克隆中可用 `accept.py` 重跑回归，无法重新读取未上传的原始会话。

上游参考入口 `./scripts/build.ps1 -Action upstream` 只用于对照。运行上游时给子进程单独指定临时 `CODEX_HOME`。产品配置、项目策略、工具授权和退出后的恢复见[操作手册](operator-guide.md)。
