# 逐项验收报告

2026-12-14 更新 · [原始验收标准](feature-matrix.md) · [逐项证据](feature-status.json) · [校验摘要](verification-index.json)

本地回归覆盖 Windows、Linux 隔离容器和 WSL2，另在 GitHub 的 Windows、Ubuntu 及两种架构的 macOS 上做原生验收。各平台安装包另见[版本记录](implementation-status.md)。脚本响应、真实本地模型和外部系统分别验收。未使用 OpenAI 或 Anthropic 托管模型。

| 优先级 | 通过 | 部分通过 | 受限 | 总计 | 通过比例 |
| --- | ---: | ---: | ---: | ---: | ---: |
| P0 | 60 | 2 | 0 | 62 | 96.8% |
| P1 | 41 | 1 | 0 | 42 | 97.6% |
| P0+P1 | 101 | 3 | 0 | 104 | 97.1% |
| P2+P3 | 16 | 0 | 0 | 16 | 100.0% |
| 全部 | 117 | 3 | 0 | 120 | 97.5% |

通过比例按原矩阵条目计算。一个条目可以复用多个场景，一份报告也能支撑多个条目。通过比例不代表模型完成任务的概率。

## 两个平台的本地回归

本次核对的源码摘要 `7429f15d018648c4d34153e432b30b0922dbd9d0fa0e6d8fe24503b3d5051d1f`，包含 120 个构建输入。

- Windows 61 组，484 个检查点，程序指纹 `2d02333466beeabd`。
- Linux 47 组，351 个检查点，程序指纹 `78ae6c18b737cb4f`。

## GitHub 原生构建

每行对应最终下载包的一个平台。功能列统计命令行回归的检查点。安装、隔离、更新和桌面启动单列。Windows 的默认隔离测试验证未选择后端时拒绝执行，AppContainer 另做实测。

| 架构与运行日志 | 功能 | 安装 | 隔离 | 升级与回退 | 桌面截图 | 核对摘要 |
| --- | ---: | ---: | --- | --- | --- | --- |
| [Windows x64](https://github.com/Coinsi/code-agent/actions/runs/49158186498) | 110 | 10 | 12 + 6 AppContainer | 通过 | [1024 × 768](../docs/images/setup-windows-x64.png) | [JSON](../docs/validation/windows-x64.json) |
| [Linux x64](https://github.com/Coinsi/code-agent/actions/runs/49158194328) | 110 | 10 | 12 | 通过 | [1280 × 820](../docs/images/setup-linux-x64.png) | [JSON](../docs/validation/linux-x64.json) |
| [macOS Apple 芯片](https://github.com/Coinsi/code-agent/actions/runs/49158190373) | 110 | 10 | 12 | 通过 | [1024 × 653](../docs/images/setup-macos-arm64.png) | [JSON](../docs/validation/macos-arm64.json) |
| [macOS Intel](https://github.com/Coinsi/code-agent/actions/runs/49158182541) | 110 | 10 | 12 | 通过 | [1280 × 820](../docs/images/setup-macos-x64.png) | [JSON](../docs/validation/macos-x64.json) |

专项报告可能来自先前构建。各项下方列出测试名称，原始报告和模型输入输出保留在本地。可通过[校验摘要](verification-index.json)查找对应的本地文件名、指纹与检查数。

## 待验收和受限项

- [F005 OpenAI Responses 原生接入](#f005)　未调用 OpenAI 官方服务。兼容端点不能替代官方鉴权、服务端状态与计费验证。
- [F006 Anthropic Messages 原生接入](#f006)　未调用 Anthropic 官方服务。实际服务的扩展字段、限流与计费待验收。
- [F084 Diff 汇总、冲突处理和统一验证](#f084)　Windows 浏览器快速打开工作树记录时，两次测试均提示工作区忙。关闭对话框，重新打开并等待分支出现再查看记录。主分支的修复未包含在这些下载包中。

## 全部 120 项

### F001

**多轮模型—工具—验证循环**　P0 · M1 · 通过

实际修改文件，收到失败测试的输出后继续修复。无变化、超时、审批拒绝和预算用尽分别处理。通过针对循环和工具反馈。模型在整套任务中仍会出错。

Windows · verification　Linux · verification　Windows · loop-tool-loop　Linux · loop-tool-loop　Windows · 50 项三轮本地任务　Windows · 首次运行与恢复

### F002

**Thread/Turn/Item 与流式事件**　P0 · M1 · 通过

支持逐条增量、工具事件、交互请求 ID、游标与终态回放。实测终态前能看到首段文本。重连须处理缓冲区缺口，原始事件可查本机记录。

Windows · workbench　Linux · workbench　Windows · sdk　Windows · providers　Linux · providers　Windows · follow-up

### F003

**取消、中断、用户补充输入**　P0 · M2 · 通过

区分本轮补充和后续排队。按轮次校验请求，取消传播至任务和命令，终态后拒绝迟到输入。服务重启不会自动重跑待确认的队列。

Windows · follow-up　Windows · agents　Linux · agents　Windows · terminal　Linux · terminal　Windows · sdk

### F004

**步数、时间、token、费用预算**　P0 · M2 · 通过

按响应计量并为并行任务预留和返还预算。缺失单价、缺失用量与零用量分开处理。已发出的模型请求可在收到下一次用量时才触发停止，无法预先保证最终账单。

Windows · meter　Linux · meter　Windows · agents　Linux · agents　Windows · goals　Linux · goals　Windows · 本机模型委派

### F005

**OpenAI Responses 原生接入**　P0 · M1 · 部分通过

Responses 文本、函数调用、续接、流式事件、错误和用量已测。本地兼容端点完成真实推理。严格模拟端点按 SDK 类型检验参数，拒绝未知顶层字段。未调用 OpenAI 官方服务。兼容端点不能替代官方鉴权、服务端状态与计费验证。

Windows · providers　Linux · providers　Windows · loop-tool-loop　Linux · loop-tool-loop　Windows · Responses 兼容服务　Windows · 官方 SDK 类型与严格本地协议端点

### F006

**Anthropic Messages 原生接入**　P0 · M3 · 部分通过

Messages 的工具块、流式交错、异常顺序和结果续接已测。本地推理经 Messages 运行。SDK 类型校验下与两种 OpenAI 格式完成同一修复。未调用 Anthropic 官方服务。实际服务的扩展字段、限流与计费待验收。

Windows · providers　Linux · providers　Windows · Messages 兼容服务　Windows · 官方 SDK 类型与严格本地协议端点

### F007

**OpenAI-compatible / 本地模型**　P0 · M3 · 通过

Chat Completions 接入本机 llama-server，用真实 GGUF 完成编辑、检查和跨进程续接。仅声明文档中的协议子集。多模态与推理预算取决于模型模板。

Windows · providers　Linux · providers　Windows · 50 项三轮本地任务　Windows · 本地模型各入口　Windows · 首次运行与恢复

### F008

**图片输入与多模态内容块**　P0 · M3 · 通过

校验图片来源、大小、媒体类型和模型能力。多轮恢复及压缩后仍检查，实测本机视觉模型读取三张随机编号图片。视觉投影文件须与模型匹配。

Windows · basic　Linux · basic　Windows · portable　Linux · portable　Windows · providers　Linux · providers　Windows · 图像读取

### F009

**结构化输出与 schema 校验**　P0 · M3 · 通过

校验受支持的 JSON Schema 子集，拒绝非法规则、越界参数和不符合结构的输出。不支持的关键字会报错。未实现任意 JSON Schema 方言。

Windows · context　Linux · context　Windows · providers　Linux · providers　Windows · tools

### F010

**网络超时、限流、重试与错误分类**　P0 · M1 · 通过

按认证、限流、服务错误、断流区分失败。在允许范围有限重试，已开始的写操作与结果不明的命令不会盲目重放。不能控制第三方服务内部重试。

Windows · providers　Linux · providers　Windows · faults　Linux · faults　Windows · verification　Linux · verification

### F011

**模型能力、模型切换与协议历史转换**　P0 · M3 · 通过

恢复、派生和压缩校验模型与端点身份。身份缺失、变化或图片不兼容时停止续接。跨协议仅支持显式导入经过检查的文本及附件，不迁移供应商私有会话。

Windows · providers　Linux · providers　Windows · browsing　Windows · basic　Linux · basic

### F012

**模型 fallback 与多模型角色路由**　P1 · M5 · 通过

角色模型与显式备用模型的选择、路由记录及费用归属均通过本地验证。仅允许已配置的路由，不自动切换到其他账号。

Windows · providers　Linux · providers　Windows · meter　Linux · meter　Windows · agents　Linux · agents　Windows · compat　Linux · compat

### F013

**文件列举、glob、ignore 规则**　P0 · M2 · 通过

按嵌套 ignore 规则、用户优先级、隐藏文件和目录范围列举并翻页，大目录遍历设有上限。超出目录或规则预算会提示限制。

Windows · workspace　Linux · workspace　Windows · paths　Linux · paths

### F014

**文本读取、行号、范围与二进制识别**　P0 · M2 · 通过

按范围显示行号，处理 UTF-8、UTF-16、BOM、长行与多字节边界。已测超长文件和无效编码。二进制和超上限正文不作为可编辑文本。

Windows · workspace　Linux · workspace　Windows · context　Linux · context

### F015

**全文/正则搜索与定位**　P0 · M2 · 通过

支持正则、字面量和多行搜索，提供位置与匹配上下文，处理无效表达式。遵守项目和用户的可见范围。

Windows · workspace　Linux · workspace　Windows · compat　Linux · compat

### F016

**精确编辑与多文件 apply_patch**　P0 · M2 · 通过

将补丁和批量编辑绑定内容版本、审批和检查点。拒绝有歧义的匹配，区分预检与实际写入。多文件无全局文件系统事务，部分失败依赖逐文件记录及受保护回退。

Windows · patch　Linux · patch　Windows · workbench　Linux · workbench　Windows · context　Linux · context　Windows · paths　Linux · paths

### F017

**新建、删除、重命名文件**　P0 · M2 · 通过

验证新建、删除、移动、替换与版本回退。处理并发修改、路径别名和受保护文件。不跨文件系统强制覆盖。

Windows · patch　Linux · patch　Windows · paths　Linux · paths　Windows · workspace　Linux · workspace　Windows · basic　Linux · basic

### F018

**非交互 Shell / program+argv**　P0 · M2 · 通过

参数向量执行、工作目录、环境、标准输入、分离的输出和退出码经过实测。直接执行主机程序需要可信权限，Shell 和 argv 入口语义不同。

Windows · process　Linux · process　Windows · appcontainer　Windows · wsl　Linux · Linux 产品的 bubblewrap 实测

### F019

**PTY、stdin、resize 与交互进程**　P0 · M2 · 通过

Windows ConPTY 和 Linux PTY 上完成交互输入、窗口调整、超时、退出和终止。会话关闭后不能重连已销毁的 PTY。

Windows · terminal　Linux · terminal　Windows · workbench　Linux · workbench

### F020

**后台命令与进程树管理**　P0 · M2 · 通过

后台监督、等待、终止、自然退出和父进程异常结束均测过。已失联记录不按旧 PID 杀进程。主机强制断电后只能核对历史，不能恢复进程内存。

Windows · process　Linux · process　Windows · terminal　Linux · terminal　Windows · faults　Linux · faults

### F021

**大输出、分页与完整 artifact**　P0 · M2 · 通过

受限预览与原始输出文件分开。并发排空两路输出，按字节范围读回，完整性有校验。磁盘与输出限额仍然适用。

Windows · process　Linux · process　Windows · artifacts　Linux · artifacts　Windows · terminal　Linux · terminal

### F022

**Git status/diff/log/blame 与仓库上下文**　P0 · M2 · 通过

读取工作树差异、提交、历史和行归属。比较暂存区、工作树和指定提交，保留用户已有修改。仅支持 Git 本地可读取的历史。

Windows · basic　Linux · basic　Windows · compat　Linux · compat　Windows · comparison　Linux · comparison　Windows · workbench　Linux · workbench

### F023

**Git 提交/分支/冲突/PR 流程**　P1 · M5 · 通过

已验证独立分支、提交、冲突处理和合并复测。在隔离的 Gitea 实例中检查草稿审批、只读权限、去重和结果复查。GitHub.com 仅使用回环模拟接口。预览版浏览器需等待工作树列表显示后再点操作记录，过早点击可能返回 workspace_busy。

Windows · worktrees　Linux · worktrees　Windows · sync　Linux · sync　Windows · pulls　Linux · pulls　Windows · git-recovery　Linux · git-recovery　Linux · 真实 Gitea 私有仓库及 PR

### F024

**测试、构建、lint 与验证摘要**　P0 · M2 · 通过

命名检查分开记录测试、构建与 lint 的调用、退出、失败证据及跳过状态，支持显式可重复检查。只运行可信目录已授权的程序。

Windows · process　Linux · process　Windows · verification　Linux · verification　Windows · worktrees　Linux · worktrees

### F025

**WebFetch 与 WebSearch**　P1 · M4 · 通过

搜索和读取有独立设置。同源跳转、总超时、正文限额、权限变化、取消和逐条来源在回环服务与浏览器实测。没有向公网搜索引擎发送查询。

Windows · web　Linux · web　Windows · policy　Linux · policy

### F026

**图片读取与 artifact 展示**　P0 · M3 · 通过

展示受权限约束的图片和附件，校验签名、大小和类型，处理不兼容模型、错误格式及失效资源。图像支持受解码器和模型能力限制。

Windows · workbench　Linux · workbench　Windows · portable　Linux · portable　Windows · basic　Linux · basic　Windows · 图像读取

### F027

**LSP 定义/引用/符号/诊断**　P1 · M5 · 通过

TypeScript 与 Python 使用真实语言服务器。定义、引用、符号、诊断、修改后刷新和服务异常有独立检查。需要用户授权的可执行文件及项目依赖，编辑入口不接收服务器主动改写。

Windows · roadmap　Windows · TypeScript 与 Python 语言服务

### F028

**工具发现、schema、并发与调用调度**　P0 · M2 · 通过

工具动态发现及参数校验、受限并行读取、写入串行、未知工具和失效目录均有检查。仅声明支持的 schema 子集和明确允许并行的只读操作。

Windows · workflow　Linux · workflow　Windows · mcp　Linux · mcp　Windows · agents　Linux · agents　Windows · context　Linux · context　Windows · patch　Linux · patch

### F029

**历史持久化与单一权威状态**　P0 · M1 · 通过

以会话历史为权威，按需重建列表和分页显示。真实重启后继续操作，损坏记录需确认修复。临时前端状态和断开的终端不属于持久化历史。

Windows · recovery　Linux · recovery　Windows · browsing　Windows · workbench　Linux · workbench　Windows · 本地模型各入口

### F030

**会话列表、搜索、重命名与归档**　P0 · M3 · 通过

超过 200 个会话的分页查找、重命名、归档和恢复可用。桌面、手机与终端验证历史定位。早期大段记录按需加载。

Windows · browsing　Windows · editor　Windows · basic　Linux · basic　Windows · tui　Linux · tui

### F031

**Resume / continue**　P0 · M3 · 通过

实测中断后恢复同一线程、约束和工具结果。模型身份和待核对的外部动作都会在恢复前检查。不自动重放未确认写入和未完成的服务进程。

Windows · basic　Linux · basic　Windows · recovery　Linux · recovery　Windows · follow-up　Windows · sdk　Windows · 本地模型各入口　Windows · 首次运行与恢复

### F032

**Fork 与历史分支**　P0 · M3 · 通过

从指定已完成轮次派生，保留父子关系与目标快照，跨页恢复不包含分叉以后的消息。只能在有效的历史边界分叉。

Windows · browsing　Windows · recovery　Linux · recovery　Windows · brief　Linux · brief　Windows · memory-lifecycle　Linux · memory-lifecycle

### F033

**手动/自动上下文压缩**　P0 · M3 · 通过

自动与手动压缩、目标和原文固定、最近证据、原历史回看均有检查。真实模型完成四种连续压缩场景。自由文本摘要仍可能遗漏细节，需要逐字保留的信息可固定。压缩不会抹除历史。

Windows · brief　Linux · brief　Windows · context　Linux · context　Windows · memory-lifecycle　Linux · memory-lifecycle　Windows · 连续真实压缩

### F034

**编辑 checkpoint、diff 与 rewind**　P0 · M3 · 通过

逐项展示差异和撤回确认。反向写入前核对目标版本，冲突时停止。仅限有检查点的版本化操作，不能撤回已执行的任意命令。

Windows · patch　Linux · patch　Windows · workbench　Linux · workbench　Windows · workspace　Linux · workspace

### F035

**执行意图、未知结果与崩溃恢复**　P0 · M2 · 通过

在钩子调用和实际落盘后强制停止，重启标为待确认。核对回执、重复调用与磁盘写满经过验证。无法凭空确定外部系统的最终状态。

Windows · faults　Linux · faults　Windows · recovery　Linux · recovery　Linux · 受限 tmpfs 磁盘满故障

### F036

**事件去重、排序与回放**　P0 · M2 · 通过

按事件 ID 去重，使用有序游标回放和终态记录。包含重复与乱序事件、长时间运行测试。发现缺口时需要重新取快照，无法从已丢失的外部服务补齐事件。

Windows · sdk　Windows · meter　Linux · meter　Windows · faults　Linux · faults　Windows · follow-up　Windows · 8 小时长会话与进程回收

### F037

**会话导入、导出与诊断包**　P1 · M5 · 通过

支持带校验的版本化会话包、附件显式导出、脱敏预览和独立诊断包。拒绝损坏和未知字段。导入默认是非执行文本，不恢复原工具权限。

Windows · portable　Linux · portable　Windows · recovery　Linux · recovery

### F038

**数据迁移、备份与损坏恢复**　P0 · M3 · 通过

项目记忆可先预览和备份，再执行升级。实测中断、磁盘满、备份损坏、内容已变化、恢复和逐字节回退，会话另有快照与跨版本读取验证。恢复仅支持明确的数据类型和状态。不会自动覆盖已有新记忆，项目源码仍由版本控制或另行备份保护。

Windows · recovery　Linux · recovery　Windows · memory　Linux · memory　Windows · 候选上游回归　Linux · 受限 tmpfs 磁盘满故障　Windows · migration　Linux · migration　Linux · 项目记忆升级磁盘写满与回退

### F039

**Artifact 内容寻址与保留策略**　P0 · M2 · 通过

哈希去重、类型与长度校验、范围读取、固定、保留期和受引用文件的清理保护均有测试。原始输出属于私有数据，下载前仍需核对敏感信息。

Windows · artifacts　Linux · artifacts　Windows · process　Linux · process　Windows · terminal　Linux · terminal

### F040

**多会话并发和工作区锁**　P0 · M3 · 通过

同一检出目录与子路径跨数据目录互斥，读任务和不同项目可并行。审批和取消按会话隔离。仅协调参与该机制的本机进程，不能阻止外部编辑器写入。

Windows · leases　Linux · leases　Windows · workbench　Linux · workbench　Windows · agents　Linux · agents　Windows · shared

### F041

**工作区信任与配置优先级**　P0 · M1 · 通过

用户、系统、项目和配置档共同决定权限。项目不能提权，配置与界面可查看实际生效的来源和调整。机器策略须由部署方维护，管理员保护不在应用控制范围内。

Windows · cli　Linux · cli　Windows · policy　Linux · policy　Windows · audit　Linux · audit　Linux · 机器策略加载和上限

### F042

**文件/工具/域名 allow/ask/deny**　P0 · M2 · 通过

文件、工具和来源在入口与调用前校验。可为一轮指定允许修改的文件，越界改动、批量混写与跨界改名整次拒绝，支持审批和单独选择验收程序。允许主机执行的可信程序本身具有用户权限，不属于文件工具隔离范围。

Windows · policy　Linux · policy　Windows · agents　Linux · agents　Windows · goals　Linux · goals　Windows · web　Linux · web　Windows · workbench　Linux · workbench　Windows · verification　Linux · verification

### F043

**审批绑定与失效规则**　P0 · M2 · 通过

审批关联操作、参数、目录、工具、目标版本及一次性请求，配置改变、过期、重复答复均拒绝。修改提案后须重新核对。

Windows · workbench　Linux · workbench　Windows · patch　Linux · patch　Windows · workflow　Linux · workflow　Windows · follow-up　Windows · goals　Linux · goals

### F044

**Plan 只读模式与编辑模式**　P0 · M2 · 通过

只读计划和审阅模式下尝试写入会失败，任务计划可独立记录进度。计划标记完成不能证明文件通过检查。

Windows · basic　Linux · basic　Windows · patch　Linux · patch　Windows · brief　Linux · brief　Windows · agents　Linux · agents

### F045

**OS sandbox 能力探测**　P0 · M0 · 通过

CLI 和网页都展示配置及现场探测结果。实测 Windows AppContainer、WSL2、Docker、Linux bubblewrap 和 macOS Seatbelt。要求隔离而后端不可用时拒绝运行。探测只覆盖所列后端和观测项。AppContainer 使用只读副本，Docker 诊断不启动任意镜像。

Windows · appcontainer　Windows · wsl　Windows · safety　Windows · tools　Linux · Linux 产品的 bubblewrap 实测　[Windows · Windows x64](../docs/validation/windows-x64.json)　[Linux · Linux x64](../docs/validation/linux-x64.json)　[macOS · macOS Apple 芯片](../docs/validation/macos-arm64.json)　[macOS · macOS Intel](../docs/validation/macos-x64.json)

### F046

**Windows / WSL2 执行与隔离**　P0 · M2 · 通过

本机与英文 Windows 构建机实测中文路径、表情、混合子进程输出、引号、后代回收与权限拒绝。本机另测 WSL2 和执行中取消。Windows 仅声明已测的 AppContainer 和 WSL2 配置，不默认启用主机命令。

Windows · appcontainer　Windows · wsl　Windows · process　Linux · process　Windows · terminal　Linux · terminal　[Windows · Windows x64](../docs/validation/windows-x64.json)

### F047

**Linux 执行与隔离**　P0 · M2 · 通过

同一份 Linux 二进制在 GitHub Ubuntu 和本机 WSL2 Ubuntu 执行 bubblewrap 测试，覆盖工作区写入、禁止越界和网络限制。仅覆盖已测内核及权限组合。使用者所在系统需要允许非特权用户命名空间和相关挂载。

Linux · Linux 产品的 bubblewrap 实测　[Linux · Linux x64](../docs/validation/linux-x64.json)

### F048

**macOS 执行与隔离**　P1 · M5 · 通过

Apple 芯片与 Intel 的 macOS 15 构建机均实测核心任务和进程清理。两种权限模式下检查 Seatbelt 的工作区访问、项目外文件读写、网络限制和 shell 启动。原生桌面验证至启动和设置页。未在个人 Mac 上验证浏览器下载后的首次打开、系统拦截提示或真实模型推理。

[macOS · 原生构建定义](../.github/workflows/packages.yml)　[macOS · macOS Apple 芯片](../docs/validation/macos-arm64.json)　[macOS · macOS Intel](../docs/validation/macos-x64.json)

### F049

**路径逃逸与文件竞态**　P0 · M2 · 通过

在 Windows 和 Linux 对静态链接、硬链接、路径别名、并发重定向和撤回执行测试，覆盖 UNC、ADS 和 junction。竞态压力测试不能证明所有外部进程调度都安全，不支持任意文件系统的原子比较替换。

Windows · paths　Linux · paths　Windows · patch　Linux · patch　Windows · workspace　Linux · workspace

### F050

**密钥、脱敏与凭据作用域**　P0 · M1 · 通过

用合成凭据检查模型连接、诊断、导出、构建脚本、孙进程、工具前后钩子和两类 MCP 进程。拒绝借用 PATH 等运行变量名。验证了进程环境和授权范围。同一系统用户的文件、内存以及模型主动复述内容需另作防护。

Windows · safety　Windows · mcp　Linux · mcp　Windows · process　Linux · process　Windows · audit　Linux · audit　Windows · portable　Linux · portable　Windows · scopes　Linux · scopes

### F051

**Headless 审批与无人值守策略**　P0 · M2 · 通过

非交互严格模式在写入或启动程序前返回审批状态，不能等候不存在的用户。无人值守写入还需独立授权。

Windows · safety　Windows · loop-strict-approval　Linux · loop-strict-approval　Windows · goals　Linux · goals　Windows · process　Linux · process　Windows · server　Linux · server

### F052

**网络出口、远端内容与终端输出边界**　P0 · M2 · 通过

正文作为工具数据进入上下文，跳转重新授权。过滤跨块终端控制字符，嵌入资源与父窗口隔离。不保证模型永远忽略恶意文档内容，最终动作仍经过权限检查。

Windows · web　Linux · web　Windows · terminal　Linux · terminal　Windows · apps　Windows · context　Linux · context

### F053

**AGENTS.md 目录作用域**　P0 · M1 · 通过

目录覆盖、父级合并、通配范围、读取与写入目的地检查，以及新指令触发后的重新决策均有测试。同批模型提出的其他操作不能代替重新确认。

Windows · context　Linux · context　Windows · patch　Linux · patch

### F054

**CLAUDE.md / 项目规则兼容**　P1 · M4 · 通过

兼容 CLAUDE.md、Cursor 和 Copilot 项目规则，分别受开关、目录与优先级控制。仅支持已列出的项目规则语法。

Windows · context　Linux · context

### F055

**文件、选区、diff 与诊断引用**　P0 · M3 · 通过

按版本绑定文件、选区、行号、Git 差异和编辑器诊断。变更后会拒绝过期提交。诊断质量来自实际语言服务器。

Windows · context　Linux · context　Windows · comparison　Linux · comparison　Windows · sdk　Windows · workbench　Linux · workbench　Windows · VS Code 安装、使用及卸载

### F056

**上下文预算与按需读取**　P0 · M3 · 通过

按预算加载规则、选中内容与工具资源，分片避免多字节丢失，压缩后重新附加固定约束。超长历史和超大文件按限制分段。

Windows · context　Linux · context　Windows · brief　Linux · brief　Windows · 连续真实压缩

### F057

**指令/技能/工具加载来源审计**　P1 · M4 · 通过

记录规则与技能加载的来源、内容指纹、选择顺序和事件时间，扩展绑定能定位到版本。审计记录默认不输出全部私密正文。

Windows · context　Linux · context　Windows · skills　Linux · skills　Windows · catalog　Linux · catalog　Windows · 文件系统 MCP 与真实回执

### F058

**SKILL.md 与基础 frontmatter**　P1 · M4 · 通过

读取技能说明、基础 frontmatter 和相对资源。实测调用策略、缺参、非法引用与真实技能目录。不执行技能自带的任意脚本。

Windows · skills　Linux · skills　Windows · context　Linux · context　Windows · plugins　Linux · plugins

### F059

**显式技能调用与自动发现**　P1 · M4 · 通过

显式指定、近似匹配、否定句、歧义和缺参分别处理。支持中文和英文的离线激活预览。自动选择默认关闭，有限样本不能保证所有自然语言触发准确。

Windows · skills　Linux · skills　Windows · context　Linux · context

### F060

**渐进加载与资源访问**　P1 · M4 · 通过

先索引后按需读取技能与引用资料，限制目录、大小与版本，验证超长正文完整性。仅访问已批准技能范围内的文件。

Windows · context　Linux · context　Windows · skills　Linux · skills　Windows · plugins　Linux · plugins

### F061

**斜杠命令与提示模板**　P1 · M4 · 通过

支持命名空间斜杠调用、参数替换和终端命令，重复展开、越权调用和非法参数会被拦截。仅执行已声明模板语义，不展开 Shell。

Windows · skills　Linux · skills　Windows · plugins　Linux · plugins　Windows · tui　Linux · tui

### F062

**长期/项目记忆与检索**　P1 · M5 · 通过

可查询、修改、固定、忘记和停用项目记忆。检查来源变化、跨会话隔离、派生和压缩后的失效。删除阻止后续注入，不会改写过去的对话或模型已复述的内容。

Windows · memory　Linux · memory　Windows · memory-lifecycle　Linux · memory-lifecycle　Windows · workbench　Linux · workbench　Windows · 记忆语义搜索

### F063

**上下文检索与索引失效**　P1 · M5 · 通过

支持精确搜索、中文片段与标识符匹配。按文件摘要重查，删除或修改后不会继续提供旧引用。语义搜索需显式选择本机模型。检索结果不是完整代码理解的证明。

Windows · workspace　Linux · workspace　Windows · memory　Linux · memory　Windows · 本机推理进程与语音　Windows · 跨语言检索和语音

### F064

**Skill 质量与加载回归**　P1 · M5 · 通过

完整技能包独立加载，覆盖误触发、负例与资源读取。真实文件系统 MCP 的业务回执由本机模型取回。样本限于已记录包和场景。

Windows · skills　Linux · skills　Windows · plugins　Linux · plugins　Windows · 文件系统 MCP 与真实回执

### F065

**MCP stdio 进程管理**　P1 · M4 · 通过

独立管理 stdio 进程、协议流与错误流，验证初始化、取消、超时、重新连接和真实服务器读写边界。外部服务器必须单独授权。

Windows · mcp　Linux · mcp　Windows · plugins　Linux · plugins　Windows · 文件系统 MCP 与真实回执

### F066

**MCP Streamable HTTP 与版本适配**　P1 · M4 · 通过

Streamable HTTP 分开验证 2025 会话头与 2026 元数据协商。真实文件服务器另测两版 stdio。HTTP 使用本地协议服务，不能推断任意托管服务兼容。

Windows · compat　Linux · compat　Windows · mcp　Linux · mcp　Windows · 文件系统 MCP 与真实回执

### F067

**MCP 工具分页、发现与动态变化**　P1 · M4 · 通过

分页、能力变化通知、重连刷新、工具允许列表和插件命名空间均有实测。调用前仍会重新校验绑定。

Windows · mcp　Linux · mcp　Windows · plugins　Linux · plugins　Windows · catalog　Linux · catalog　Windows · 文件系统 MCP 与真实回执

### F068

**MCP resources/templates/prompts**　P1 · M4 · 通过

列出资源和模板、读取、展开提示参数并检查能力。未授权资源不可显示。不把资源内容自动视为高优先级指令。

Windows · compat　Linux · compat　Windows · mcp　Linux · mcp　Windows · apps

### F069

**MCP OAuth/密钥与连接健康**　P1 · M4 · 通过

本地授权服务实测 PKCE、资源绑定、取消、过期刷新、重新连接、注销以及错误 state。未使用第三方真实用户令牌。

Windows · mcp　Linux · mcp　Windows · 文件系统 MCP 与真实回执

### F070

**MCP progress/cancel/超时**　P1 · M4 · 通过

进度关联调用令牌，支持工具中断、超时通知和迟到结果隔离。外部服务是否及时终止其内部操作需由该服务确认。

Windows · mcp　Linux · mcp　Windows · server　Linux · server　Windows · compat　Linux · compat

### F071

**MCP sampling/elicitation/tasks 等扩展**　P2 · M7 · 通过

按版本和能力开关协商表单、文本采样与任务，采样请求和结果分别确认，拒绝敏感字段。只实现明确列出的扩展子集。

Windows · mcp　Linux · mcp　Windows · compat　Linux · compat

### F072

**旧 HTTP+SSE 桥接**　P2 · M7 · 通过

显式旧式 HTTP 加 SSE 传输经过单独夹具，验证同源认证、工具列表和跨来源拒绝。不默认回退到旧协议，外部旧服务仍需单独联调。

Windows · compat　Linux · compat　Windows · roadmap

### F073

**Hook 生命周期与 schema**　P1 · M4 · 通过

对会话开始和结束、轮次开始和结束、工具前后六种事件检查结构、次数、错误和阻断。仅支持文档中的本地事件集。

Windows · catalog　Linux · catalog　Windows · plugins　Linux · plugins　Windows · policy　Linux · policy

### F074

**Hook 阻止/修改/超时/防递归**　P1 · M4 · 通过

钩子修改参数后再次校验权限和审批。限制输入输出、超时、递归与重复副作用。受信钩子是主机程序。

Windows · policy　Linux · policy　Windows · catalog　Linux · catalog　Windows · faults　Linux · faults

### F075

**Plugin manifest 与命名空间**　P1 · M4 · 通过

同包提供命名空间技能、角色与命令，钩子和 MCP 通过本地固定摘要绑定。来源、版本、工具范围均可查。不会根据第三方清单自动执行安装命令。

Windows · plugins　Linux · plugins　Windows · catalog　Linux · catalog　Windows · skills　Linux · skills　Windows · 文件系统 MCP 与真实回执

### F076

**插件安装、锁定、启停、升级和卸载**　P1 · M4 · 通过

支持目录、固定 Git 提交、登记归档、锁定、升级、回滚、启停、保留数据卸载与单独清理确认。可变来源必须重新预览，独立保留用户数据。

Windows · plugins　Linux · plugins　Windows · catalog　Linux · catalog

### F077

**Codex/Claude 插件格式兼容表**　P1 · M4 · 通过

命令行和界面逐项报告清单字段、事件状态和本机映射。核对两份真实包的布局与摘要，另测绑定后的钩子与 MCP。支持标准目录和本地绑定。自定义安装脚本、外部钩子命令和应用声明不会自动执行。

Windows · plugins　Linux · plugins　Windows · catalog　Linux · catalog　Windows · skills　Linux · skills

### F078

**MCP/Skills/Plugins 诊断命令**　P1 · M4 · 通过

本机连接诊断检查工具、依赖、schema、授权状态与配置。验证损坏包和真实本机扩展。联网探测须显式开启。

Windows · plugins　Linux · plugins　Windows · skills　Linux · skills　Windows · mcp　Linux · mcp　Windows · 文件系统 MCP 与真实回执

### F079

**Spawn / send / wait / cancel**　P1 · M5 · 通过

异步启动、状态、发信、等待、取消与父子关联经脚本响应和真实本地调度验证。停止父任务会取消所属工作单元。

Windows · agents　Linux · agents　Windows · workbench　Linux · workbench　Windows · 本机模型委派

### F080

**独立上下文、角色和模型**　P1 · M5 · 通过

不同任务使用独立线程、明确的输入和模型角色，验证父任务私有内容隔离。继承已启用的项目规则和可见项目文件。

Windows · agents　Linux · agents　Windows · context　Linux · context　Windows · 本机模型委派

### F081

**子代理权限继承上限**　P1 · M5 · 通过

只读调查和独立编辑工具分别受父级权限约束，不能隐式继承主机程序、钩子或扩展。写入委派需要独立工作树与显式开启。

Windows · agents　Linux · agents　Windows · worktrees　Linux · worktrees　Windows · policy　Linux · policy

### F082

**并发数、总预算与公平调度**　P1 · M5 · 通过

超过 8 个并发名额时排队，多会话交错执行且取消等待任务不会消耗模型调用，18 个子任务完成后按父会话核对用量及终态。限于单进程调度和实际覆盖的负载。受限预算不足会拒绝启动，未承诺分布式公平性。

Windows · agents　Linux · agents　Windows · scheduler　Linux · scheduler　Windows · meter　Linux · meter　Windows · fairness　Linux · fairness

### F083

**独立 worktree 与共享只读模式**　P1 · M5 · 通过

两个写入任务在独立工作树并行修改同一路径，审批可分别接受或拒绝，原目录保持不变。合并需另行授权与检查。

Windows · worktrees　Linux · worktrees　Windows · workbench　Linux · workbench

### F084

**Diff 汇总、冲突处理和统一验证**　P1 · M5 · 部分通过

完成列表加载后，可以预览冲突、保留草稿、手动解决、暂存、提交和合并。合并后会重新验证。Windows 浏览器快速打开工作树记录时，两次测试均提示工作区忙。关闭对话框，重新打开并等待分支出现再查看记录。主分支的修复未包含在这些下载包中。

Windows · worktrees　Linux · worktrees　Windows · sync　Linux · sync　Windows · git-recovery　Linux · git-recovery　Windows · Git 强制退出、错误与超时恢复　Linux · Git 强制退出、错误与超时恢复

### F085

**子任务失败、重试、崩溃与回收**　P1 · M5 · 通过

父任务取消、失败回收、挂起结果确认与显式重试均有验证。保留含用户修改的工作树。异常退出后不自动再次执行可能已完成的外部操作。

Windows · agents　Linux · agents　Windows · worktrees　Linux · worktrees　Windows · scheduler　Linux · scheduler　Windows · faults　Linux · faults

### F086

**计划/Todo/验收项与进度**　P0 · M3 · 通过

持久化目标、约束、步骤和验收条件。检查并发更新、派生、压缩及独立的文件验证状态。进度和客观检查结果分别展示。

Windows · brief　Linux · brief　Windows · goals　Linux · goals　Windows · 连续真实压缩

### F087

**Goal 持续执行与停止条件**　P1 · M5 · 通过

限次修复支持按文件和规则验收、超时、预算、暂停和重新授权。拒绝越权写入及无限重试。持续写入仅限明确批准的终结步骤。

Windows · goals　Linux · goals　Windows · scheduler　Linux · scheduler　Windows · verification　Linux · verification

### F088

**Agent teams / 任务 DAG / 消息协作**　P2 · M7 · 通过

任务依赖图、并发握手、循环检测、消息、单一调度所有者、重复领取与共享预算经过测试。实验性本机协作，只支持有限并发与明确依赖，不提供跨机器调度。

Windows · scheduler　Linux · scheduler　Windows · agents　Linux · agents　Windows · goals　Linux · goals　Windows · compat　Linux · compat　Windows · 本机模型委派

### F089

**CLI 子命令、帮助与配置 profile**　P0 · M1 · 通过

离线帮助、退出码、配置档、全量校验及绑定编辑器 schema 已测。配置损坏时可读取示例。配置校验不测试模型连接。

Windows · cli　Linux · cli　Windows · schema　Windows · safety

### F090

**Headless text/json/NDJSON**　P0 · M1 · 通过

文本、JSON 与逐行 JSON 输出有契约，参数错误、权限拒绝和运行错误分别检查。非正常断电时尾行可能需要恢复。

Windows · cli　Linux · cli　Windows · safety　Windows · sdk　Windows · basic　Linux · basic

### F091

**TUI 消息/工具状态与流式显示**　P0 · M3 · 通过

全屏界面实测首个流式片段、工具状态、大输出与历史分页、正常退出和终态。终端字体和配色由用户环境控制。

Windows · tui　Linux · tui　Windows · terminal　Linux · terminal　Windows · 本地模型各入口

### F092

**多行输入、历史、补全与中文**　P0 · M3 · 通过

Windows ConPTY、Unix PTY 测中文、多行、粘贴、历史和缩放。Linux 虚拟屏幕的真实拼音输入法完成候选、选词、取消、窄屏粘贴及精确单次提交。真实组合输入使用 Linux IBus 和 GTK VTE。Windows 验证已提交的多字节文本，未操作 Windows 系统输入法候选窗。

Windows · tui　Linux · tui　Windows · roadmap　Windows · 本地模型各入口　Linux · 真实拼音输入法与终端

### F093

**文件引用、图片附件、快捷命令**　P0 · M3 · 通过

文件选择、路径与范围、图片附件、快捷命令和图片能力拒绝经多个入口验证。终端不内嵌所有图像格式，可用桌面或网页查看。

Windows · tui　Linux · tui　Windows · workbench　Linux · workbench　Windows · basic　Linux · basic　Windows · 图像读取

### F094

**Diff 审阅、审批与用户问题**　P0 · M3 · 通过

展示文件操作、真实差异和参数，拒绝过期、重复或串线答复。桌面和网页对同一请求只能生效一次。部分扩展表单在网页工作台处理。

Windows · workbench　Linux · workbench　Windows · shared　Windows · tui　Linux · tui　Windows · patch　Linux · patch　Windows · server　Linux · server　Windows · mcp　Linux · mcp

### F095

**用量、费用、时间与预算面板**　P0 · M3 · 通过

核对轮次用量、缓存和价格、预算及工具耗时，区分未报告与零。费用取决于用户登记的价格表，非供应商正式账单。

Windows · meter　Linux · meter　Windows · workbench　Linux · workbench　Windows · agents　Linux · agents　Windows · tui　Linux · tui

### F096

**会话切换、查找与后台任务面板**　P0 · M3 · 通过

手机与桌面会话分页、任务追踪、排队与取回。草稿只保存在本机工作台服务的内存里。用真实浏览器复现服务已收到请求、发送方尚未收到回执时刷新，恢复到原任务且只发送一次。草稿有容量和时限，服务退出后不保留。服务重启不会自动重放未确认请求或继续运行已结束的终端。

Windows · browsing　Windows · tui　Linux · tui　Windows · follow-up　Windows · scheduler　Linux · scheduler　Windows · workbench　Linux · workbench　Windows · 提交过程中刷新和恢复

### F097

**Code review 工作流**　P1 · M5 · 通过

选择指定差异，验证中英文路径行号并标记无法核对的引用，审阅不修改文件。引用匹配不证明问题判断正确，仍需人工复核。

Windows · comparison　Linux · comparison　Windows · basic　Linux · basic　Windows · 50 项三轮本地任务

### F098

**产品 app-server 与版本化 RPC**　P2 · M6 · 通过

版本握手、错误返回、流式游标、审批和重连经客户端测试。支持产品自有 v1 协议，不保证兼容其他厂商的客户端。

Windows · sdk　Windows · compat　Linux · compat　Windows · server　Linux · server

### F099

**IDE 客户端和编辑器上下文**　P2 · M6 · 通过

真实 VS Code 在隔离配置安装扩展，测试选区、诊断、审阅、恢复、归档和卸载。本机模型实际完成审批编辑。未发布到扩展商店。

Windows · editor　Windows · sdk　Windows · VS Code 安装、使用及卸载

### F100

**Rust 原生桌面客户端**　P2 · M6 · 通过

原生桌面使用共享 Rust 服务，具备模型选择、会话、文件、差异、审批、终端和设置。实测与网页同步。原生桌面的完整交互以 Windows 为主。其他系统核对设置页截图。高级管理功能由本机网页提供。

Windows · shared　Windows · workbench　Linux · workbench　Windows · 本地模型各入口　Linux · 原生桌面与网页同步　[Windows · Windows x64](../docs/validation/windows-x64.json)　[Linux · Linux x64](../docs/validation/linux-x64.json)　[macOS · macOS Apple 芯片](../docs/validation/macos-arm64.json)　[macOS · macOS Intel](../docs/validation/macos-x64.json)

### F101

**源码/工具链/依赖/许可基线**　P0 · M0 · 通过

二进制、命令行与设置页可追溯上游提交、Rust 工具链、最低版本、平台及输入摘要。依赖图、SPDX 与通知文件逐件校验并关联安装包。此项只判定可追溯性。部分依赖没有声明最低 Rust 版本，debugserver-types 与 macOS 目标中的 dispatch 缺少上游原始许可文本，公开分发前需人工复核。

Windows · Windows 构建、依赖及第三方声明　Windows · 候选上游回归　Windows · 交叉检查 macOS 依赖图　Windows · cli　Linux · cli　Windows · 便携包、桌面启动及本机模型　Linux · Linux 构建、依赖及第三方声明　Linux · 便携包、文件编辑与重装　[Windows · Windows x64](../docs/validation/windows-x64.json)　[Linux · Linux x64](../docs/validation/linux-x64.json)　[macOS · macOS Apple 芯片](../docs/validation/macos-arm64.json)　[macOS · macOS Intel](../docs/validation/macos-x64.json)

### F102

**配置、依赖与运行诊断**　P0 · M1 · 通过

诊断分别区分目录、Git、命令、模型配置、后端和服务状态，写入探测与连接探测单独启用。未开启探测时不把配置存在报告为已连通。

Windows · safety　Windows · cli　Linux · cli　Windows · plugins　Linux · plugins　Windows · wsl　Windows · 文件系统 MCP 与真实回执

### F103

**Trace、日志与统计**　P0 · M1 · 通过

线程、轮次、工具和模型请求关联，验证重复事件、价格、用量、未知值与统计回放。缺失的供应商计量保持未知。

Windows · meter　Linux · meter　Windows · sdk　Windows · workbench　Linux · workbench　Windows · audit　Linux · audit

### F104

**Mock、录制回放与故障注入**　P0 · M2 · 通过

回环服务与真实进程故障注入覆盖断流、审批变更、退出、磁盘满、重复事件和取消。模拟协议场景用于机制复测。

Windows · providers　Linux · providers　Windows · faults　Linux · faults　Windows · workbench　Linux · workbench　Windows · sdk　Linux · 受限 tmpfs 磁盘满故障

### F105

**真实任务评测与参考对比**　P1 · M5 · 通过

固定本地基准 50 题，每题三次。最近两批分别通过 135/150 和 131/150。另对三个客户端执行 40 题各三次的共同任务，保留失败原因和不确定区间。三个客户端的对照使用历史构建。Linux 下载包单独执行 40 题一轮。协议、提示和计量各有差异，无法据此推断产品整体等价。

Windows · 50 项三轮本地任务　Linux · 同一模型三客户端共同任务　Windows · 本地 50 项三轮，768 token 推理预算　Windows · 本地 50 项三轮，规划工具后直接作答　Windows · 限定编辑文件的 50 题三轮运行　Linux · Linux 发行程序与本机模型独立编码任务

### F106

**性能与长会话 soak 测试**　P1 · M5 · 通过

开发构建持续运行 8 小时，1,440 轮，检查事件回放、终态、资源占用与进程回收。另在发布程序上验证历史分页和本机响应时间。长稳使用可控的本机响应与较早的开发程序，驻留内存在对比窗口间增长约 107 MiB，低于本次 192 MiB 上限。更长会话的趋势尚待观察。

Windows · 8 小时长会话与进程回收　Windows · 历史分页与本机响应　Linux · 历史分页与本机响应

### F107

**Windows/Linux/macOS CI 与安装包**　P1 · M5 · 通过

四个原生构建均验证全新安装、启动、模拟模型调用、实际文件修改、读取旧会话、更新、回退及卸载。Windows 另测包含本机模型的使用流程和 VS Code 安装。升级在同一预览版本号的不同提交间执行。macOS 未调用真实模型。Windows 未做发行者签名，Mac App 未经 Apple 公证。

Windows · 便携包、桌面启动及本机模型　Windows · VS Code 安装、使用及卸载　[macOS · 原生构建定义](../.github/workflows/packages.yml)　Linux · 便携包、文件编辑与重装　Windows · 旧版本升级、回退与会话兼容　Windows · 本机更新源及回退　[Windows · Windows x64](../docs/validation/windows-x64.json)　[Linux · Linux x64](../docs/validation/linux-x64.json)　[macOS · macOS Apple 芯片](../docs/validation/macos-arm64.json)　[macOS · macOS Intel](../docs/validation/macos-x64.json)

### F108

**更新渠道、校验与版本回退**　P1 · M5 · 通过

本地更新仓验证签名、摘要、版本回退防护、密钥轮换、安装失败与显式回滚。读回旧会话验证兼容性。仅在本地更新源测试，未配置公开信任根或上线更新服务。

Windows · 本机更新源及回退　Windows · 便携包、桌面启动及本机模型　Windows · 候选上游回归　Windows · 旧版本升级、回退与会话兼容　Linux · 便携包、文件编辑与重装

### F109

**产品上手、配置、扩展与排错文档**　P1 · M5 · 通过

入门和操作手册配套可执行示例。测试样本、权限、技能、日程、命名检查与本机首次编辑和恢复。Windows 为主要上手环境，需另备模型文件和推理程序。

Windows · guide　Linux · guide　Windows · 首次运行与恢复　Windows · 本地模型各入口

### F110

**上游升级与兼容回归流程**　P1 · M5 · 通过

在临时副本上验证候选版本构建、协议、权限、跨版本状态和一次真实本地修复。候选仅达到复核条件，未更换锁定版本。

Windows · 候选上游回归

### F111

**远程控制本机现有会话**　P2 · M7 · 通过

会话绑定的设备邀请、一次兑换、到期与撤销、只读和控制角色、断开及重连经过两个独立浏览器测试。只监听本机。异地使用需自备受信隧道，没有托管中转。

Windows · companion　Windows · shared

### F112

**SSH/容器/远程 runner 执行**　P2 · M7 · 通过

真实 OpenSSH 与容器执行，固定身份、项目副本、端口、取消、输出与状态可核验。测试使用隔离网络内的一次性主机，未连接用户生产服务器。

Windows · tools　Windows · OpenSSH 和媒体任务

### F113

**持久化定时任务和 loop**　P2 · M7 · 通过

日历、时区、错过合并、重叠保护、暂停、重启、预算、授权和本地通知确认经验证。需要本机调度进程运行，不保证关机期间按时执行。

Windows · scheduler　Linux · scheduler　Windows · goals　Linux · goals

### F114

**浏览器自动化与截图/控制台**　P2 · M7 · 通过

受控 Chromium 访问批准的静态资源与本机站点，可操作、读取日志和截图。测试独立登录态和失败证据。无通用桌面接管，不复用个人浏览器登录态。

Windows · browser　Windows · roadmap

### F115

**多媒体生成/文档处理插件**　P2 · M7 · 通过

可信程序实际完成媒体生成和文档转换，回环网关检查异步进度、费用上限、下载、取消和未知结果。未调用收费媒体服务。

Windows · OpenSSH 和媒体任务

### F116

**对外 MCP server / SDK**　P2 · M6 · 通过

提供受控只读工具、可选逐次审批编辑、进度、并行 ping、取消与 EOF 清理，以及可用的客户端接口。对外服务仅公开白名单功能。

Windows · server　Linux · server　Windows · sdk　Windows · compat　Linux · compat

### F117

**MCP Apps/嵌入式工具 UI**　P2 · M7 · 通过

嵌入资源需要允许列表、摘要与协商。浏览器隔离来源、父页面存储和未授权消息经检查。仅支持明确声明的消息子集，非任意网页宿主。

Windows · apps　Windows · mcp　Linux · mcp

### F118

**团队/企业策略与审计出口**　P2 · M7 · 通过

用户与系统策略合并，仓库无法放宽。验证范围受限的签名导出、密钥固定、篡改及不完整记录拒绝。部署方自行管理系统策略和公钥分发，没有托管企业控制台。

Windows · audit　Linux · audit　Windows · policy　Linux · policy　Linux · 机器策略加载和上限

### F119

**向量检索、语音与移动入口**　P3 · M7 · 通过

实际本机向量检索、语音草稿和移动浏览器分别测试。记录效果、缓存、进程占用、释放以及断线恢复。检索为小型中英文测试集。语音仅测合成英语样本。移动为窄屏浏览器，未在实体手机安装应用。

Windows · 跨语言检索和语音　Windows · 本机推理进程与语音　Windows · 记忆语义搜索　Windows · companion

### F120

**Code Mode / 程序化工具编排**　P2 · M7 · 通过

受限 Starlark 支持条件、循环和并行只读操作。限时、取消、预算和拒绝越权有验证。写入需独立预览与批准。实验功能，只支持受限语法与明确授权的工具。

Windows · workflow　Linux · workflow　Windows · context　Linux · context
