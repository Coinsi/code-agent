# CodeAgent · VS Code

在受信任的本机工作区中使用 CodeAgent。扩展通过标准输入输出与本机程序通讯。无需编辑器令牌或云中转。默认使用 CodeAgent 用户配置选择的模型服务，也可以单独指定本机模型。

## 初次使用

1. 用 VS Code 的 **扩展 → 从 VSIX 安装** 选择 `codeagent-local-0.5.0.vsix`。
2. 在用户设置中搜索 `codeagent.executable`，选择本机程序的绝对路径。单独使用 Rust 程序的模型、网络、写入和审批配置。未配置模型时仍可浏览原有会话。扩展不自动接管独立 `local` 窗口的临时模型服务。
3. 打开并信任一个本机文件夹。在资源管理器中展开 **CodeAgent 会话**。多根工作区会按文件夹分组。点击会话打开只读记录，顶部向上箭头可翻看较早的消息。悬停会话并点击对话图标可继续。切换归档只改变列表，不会恢复归档状态。
4. 保存文件后选中代码，在右键菜单选择 **CodeAgent**。没有选区时会附上当前文件。诊断命令附带选区内诊断，最多 48 条。先确认内容适合发给已配置的模型。
5. 命令面板搜索 **CodeAgent** 可制定计划、审查 Git 变更、补充要求、取消或压缩。模型文字出现在 **输出 → CodeAgent**，完成时会打开 Markdown 结果。审批窗口可逐个查看待改文件差异，关闭视为拒绝。请在运行时保留此窗口。
6. 意外关闭窗口后使用会话列表核对已保存的内容。外部命令、钩子和远端请求可能已生效。请先确认结果，不要直接重复提交。

## 用本机 GGUF 模型

在 **用户设置** 搜索 `codeagent.local`。把 `mode` 设为 `gguf`，分别在 `server` 和 `model` 填写可信 llama-server 可执行文件和 GGUF 的**绝对路径**。`device` 默认 `auto`。只有配套的视觉模型才填写 `projector`。支持的 llama.cpp 版本请参考主程序的本机使用指南。

对支持推理的模型，可以在用户设置中将 `codeagent.local.reasoningBudget` 设为 768。每次回答可配置 0 到 2048 个推理 token，0 表示关闭。较大的推理预算会增加等待时间和上下文用量。需要支持 `--reasoning-budget` 的 llama.cpp 版本。

扩展不接受项目设置里的模型程序、权重或编辑权限。每次确认任务后，会通过 `local … rpc` 单独加载模型，完成后退出。浏览历史只读取本机记录。启动时可取消，启动期间若选区变化须重新提交。需要文件编辑时，在用户设置中开启 `codeagent.local.edit` 并单独批准每次修改。工具权限受到现有全局和项目策略限制，无法运行终端命令。独立桌面、网页和编辑器各自加载模型，显存有限时请先关闭另一个窗口。

## Local setup

Install the VSIX, set `codeagent.executable` in **User Settings** to the absolute path of a configured CodeAgent binary, and open a trusted local workspace. Expand **CodeAgent sessions** in Explorer. Use the Command Palette to plan, review, resume, compact, cancel or steer. Save documents before sharing a selection or diagnostics. Only explicitly configured model endpoints should receive project data. Review each proposed file before granting a one-time approval. Changes to external systems are outside file undo.

For a managed local model, set `codeagent.local.mode` to `gguf` and set `codeagent.local.server` and `codeagent.local.model` to absolute paths in User Settings. Each task starts a private process. The default is read-only. Set `codeagent.local.edit` to offer one-time file approvals. Command execution remains off.
