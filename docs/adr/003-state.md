# ADR-003: 单一权威历史与未知结果

2026-10-23。ThreadManager 与上游 thread store/rollout/SQLite 是唯一权威写入链。产品 NDJSON 是观察投影，评测脚本可捕获它，但产品不建立另一套工具完成账本。

`history` 只读上游 rollout；回放 offset 对应原始行位置，不能当作实时事件 seq。实时 seq 仅在单次输出流内单调，尚未承诺跨重启稳定。两个命名空间明确区分。

M1 仅新建会话与历史读取，不提供自动恢复/重放命令。工具外部副作用完成与结果落盘之间的崩溃仍需 M2 dispatch 级故障注入和 outcome_unknown 实现。禁止以现有 history 读取能力宣布恢复通过。

模型完成信号不代表外部测试通过；真实测试退出码与文件产物在 fixture/eval 验证器中独立检查。费用无价格表时为 null。
