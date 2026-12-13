# ADR-001: 固定内核与进程内适配

2026-10-23。采用 `openai/codex@a3d93e1e692f1144cf8685175a5d1f6bf7294f57`，保留完整 vendor checkout 与上游许可，不创建用户仓库提交。

CodeAgent 自有 workspace 使用 path dependency 编译 `codex-core-api`。`CodexEngineAdapter` 直接创建 ThreadManager/Thread；不启动外部 Codex/Claude CLI。自有二进制保留上游内部 helper 参数，用于自己的子进程 re-exec。

普通入口不使用上游 arg0 启动器，因为该启动器会读取 Codex dotenv 并创建 PATH 别名。产品配置显式投影至 CODEAGENT_HOME/engine，不读取 Codex/Claude 配置、登录或插件。上游默认 feature 并非产品白名单，必须逐项关闭并注入启动 ToolPolicy。

保留上游锁文件；产品锁文件以其为种子解析自有 crate。升级需更新 upstream.lock.json、协议/配置/权限契约与 fixture，不自动追踪 main。
