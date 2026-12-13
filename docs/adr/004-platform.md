# ADR-004: 平台隔离与显式限制

## 2026-12-14 更新

预览版按平台显式选择 AppContainer、WSL2、Docker、bubblewrap 或 Seatbelt。诊断会展示实际选择与探测结果。当前平台检查的边界见[版本记录](../implementation-status.md)与[操作手册](../operator-guide.md)。

## 2026-10-23 原始决策

2026-10-23。Windows 平台夹具证明部分 PowerShell/ConPTY/Job Object 机制可用，不能自动归因到产品内核完整行为。详见 platform-baseline.md。

上游 Windows 沙箱 provisioning 使用系统级账户、服务与网络策略。仅重命名 home 不足以证明与现有 Codex 安装隔离。首轮产品将 OS sandbox 报告为 unavailable，`sandbox.required=true` 失败关闭，不静默降级。

可信全局配置可明确设置 `required=false`，表示以宿主用户权限执行。shell 的 workspace_write 只是功能开启门槛，绝不意味着文件系统被限制到工作区；无隔离 shell 不能提供 read_only 保证。项目只能收紧全局上限。

上游 PTY/进程创建存在 Job Object 兼容回退。M2 必须验证产品取消、异常退出和子孙进程回收，必要时补丁改为失败关闭；本轮不宣称这项验收通过。Linux/macOS 尚需独立 CI 和实机证据。
