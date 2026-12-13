# M0 MCP 协议基线

> 本文记录当时的功能与限制。预览版请看[下载与启动](../README.md#下载与启动)和[逐项验收](verification.md)。文内 `evals/runs/` 为本机记录，仓库仅保留核对摘要。

核验日期：2026-10-23。源码固定为 `a3d93e1e692f1144cf8685175a5d1f6bf7294f57`，rmcp 固定 `3.5.1` / `98a54789b80110ad210495c4ad845c89e1980471`。固定上游的 7 项新旧协议测试已实际通过；产品 MCP 功能仍关闭，本记录不是产品集成或插件加载全链路验收。

## 执行入口与证据

复跑入口（建议等待其他 Cargo 构建释放共享 target）：

```powershell
pwsh -NoProfile -File scripts/test-mcp-baseline.ps1
```

仅列出确切测试名/参数，不运行 Cargo、不占用 target：

```powershell
pwsh -NoProfile -File scripts/test-mcp-baseline.ps1 -ListOnly
```

默认输出独立的 `evals/runs/m0-mcp-<UTC时间>/result.json` 和 7 份日志，保存上游身份、版本、完整参数、退出码、耗时及逐例结果。已有证据目录不覆盖。脚本要求每次精确匹配 **1 个测试，1 passed，0 failed，0 ignored**；零测试的 exit 0 不算通过。脚本只调用固定上游 package，不修改 vendor 或启用产品 MCP。

本次运行 m0-mcp-20261023-01/result.json（`evals/runs/m0-mcp-20261023-01/result.json`） 的 7/7 case 均为 passed，逐份日志均确认实际执行 **1 个测试、1 passed、0 failed、0 ignored**。运行平台为 Windows `10.0.26200`，Rust `1.99.1`。测试运行真实 Rust RmcpClient 和本机 loopback/stdio fixture 服务，不需要模型凭据或远程账号；它是确定性协议测试，不能记为真实外部 MCP 服务业务验收。

结果中的 `elapsed_ms` 包含 Cargo 依赖编译和共享 target 锁等待；例如首个 stdio/HTTP 目标发生编译，部分后续命令等待构建目录锁。该值不是协议握手耗时，不能用于协议性能比较。日志保留了这些等待与构建信息，原始证据未覆盖或删减。

## 测试覆盖与握手断言

前三例位于 `vendor/codex/codex-rs/rmcp-client/tests/mcp_2026_stdio.rs`，实际服务端是同 crate 的 `src/bin/test_mcp_2026_stdio_server.rs`；最后四例位于 `tests/mcp_2026_discovery.rs`，使用本地 wiremock HTTP 服务。它们均未被 Windows cfg 跳过。

| ID | 精确测试名 | 真实调用/断言 | 结果与日志 |
| --- | --- | --- | --- |
| stdio-modern | `modern_local_stdio_discovers_metadata_only_identity_and_drives_mrtr` | 子进程 `server/discover`，metadata 携带 2026-07-28/clientInfo/clientCapabilities；tools/list→tools/call→elicitation/MRTR→`modern approved`；协商版本精确等于 2026-07-28 | 通过（`evals/runs/m0-mcp-20261023-01/stdio-modern.log`） |
| stdio-legacy | `legacy_stdio_supports_sep1034_defaults_without_the_rollout_flag` | `initialize` + `notifications/initialized`；版本 2025-06-18；工具调用及一次 elicitation 返回 schema defaults，最终 `legacy approved` | 通过（`evals/runs/m0-mcp-20261023-01/stdio-legacy.log`） |
| stdio-fallback | `modern_stdio_safely_falls_back_to_legacy_elicitation` | 现代 discover 得到匹配的 -32601 后转旧握手；完成 2025-06-18 工具调用而非只完成初始化 | 通过（`evals/runs/m0-mcp-20261023-01/stdio-fallback.log`） |
| http-modern | `modern_mode_uses_sdk_discovery_and_self_contained_request_metadata` | 只出现 `server/discover`、`tools/list` 两次请求，逐请求检查现代 metadata；不会伪造 legacy 初始化 | 通过（`evals/runs/m0-mcp-20261023-01/http-modern.log`） |
| http-legacy | `legacy_mode_never_probes_server_discovery` | 只出现 `initialize`、`notifications/initialized`，请求 protocolVersion=2025-06-18；不发现代 discover | 通过（`evals/runs/m0-mcp-20261023-01/http-legacy.log`） |
| http-negotiation | `modern_mode_negotiates_a_server_selected_legacy_protocol_version` | 现代 discover 明确拒绝后，legacy initialize 接受服务端选择；包括 2025-11-25，后续 header 使用协商版本；也覆盖 2025-03-26、2024-11-05 | 通过（`evals/runs/m0-mcp-20261023-01/http-negotiation.log`） |
| http-no-unproven-downgrade | `modern_discovery_never_downgrades_without_valid_legacy_only_version_evidence` | 无有效旧版证据不得降级，防止把未知或混合版本随意当成旧协议 | 通过（`evals/runs/m0-mcp-20261023-01/http-no-unproven-downgrade.log`） |

单例命令示例（工作目录 `vendor/codex/codex-rs`）：

```powershell
cargo test --locked -p codex-rmcp-client --test mcp_2026_stdio modern_local_stdio_discovers_metadata_only_identity_and_drives_mrtr -- --exact --nocapture --test-threads=1
```

测试日志证明上游协议断言实际执行；日志没有输出完整 wire transcript，不能声称提供了逐包抓包文件。固定源码中的服务端请求断言与测试结果共同构成当前握手证据。

## Transport 与产品缺口

已列基线使用 stdio 和 Streamable HTTP。Streamable HTTP 可以返回 SSE，不等同旧的独立 HTTP+SSE transport。此次未选独立旧 HTTP+SSE 服务端，不能宣称支持该 transport。

M4 仍需在 CodeAgent 二进制中验证：服务器配置来源、凭据按服务器隔离、权限/审批、schema 变化、取消/超时/重连、resources/templates/prompts、输出界限，以及真实插件从加载到业务结果的全链路。F065/F066 保持“受限”，产品开关未开放。F071 只新增上游 elicitation/MRTR 子项的实际证据，sampling/tasks 及产品高级能力仍按 M7 计划验收。此次协议子项通过不代表 M0 或 M1 整体完成。
