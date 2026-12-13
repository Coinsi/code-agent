# M0 Provider 接入边界与最小语义 fixtures

2026-12-14 更新。Responses、Chat Completions 和 Anthropic Messages 已有流式处理及完整响应适配。三条路径使用同一套工具执行和会话管理。测试包括本机模拟事件、官方 SDK 类型核对和本地模型。未使用在线官方服务，相关限制见[逐项验收](verification.md#f005)。下文保留早期调研与 M0 的协议条件。

核验日期：2026-10-23；上游固定 `a3d93e1e692f1144cf8685175a5d1f6bf7294f57`。此处是源码结论与待执行契约，不是 Anthropic 调用成功记录。

## 上游边界的实际限制

1. `model-provider/src/provider.rs::ModelProvider` 提供认证、API 路由、模型目录、能力和错误映射，但没有接收 prompt 并返回流的 `stream` 抽象。
2. `core/src/client.rs::ModelClient::new` 接收 `ModelProviderInfo`，内部调用 `create_model_provider`。该工厂只选择 AmazonBedrock 或 ConfiguredModelProvider，没有面向宿主的任意 provider factory 注册接口。
3. `ModelClientSession::stream` 对 WireApi 的 match 只有 Responses。HTTP 路径直接创建 `codex_api::ResponsesClient` 并调用 `stream_request`；provider trait 无法替换 Messages serializer 和 SSE parser。
4. `ext/extension-api::ModelRequestContributor` 处理 metadata 和已规范化的响应流 interceptor；它不能替换 HTTP 请求体/endpoint，因此不是原生 Anthropic transport 适配入口。

结论：实现 ModelProvider trait 或更换 base_url **不足以支持 Anthropic Messages**。应保留现有 Agent loop/tool policy/store，增加局部、可测试的 transport seam：接收规范化请求，返回带 provider 原始 usage/opaque 数据的规范化事件；首个实现封装既有 ResponsesClient，第二个实现 Messages。需要给工厂/运行时显式注入点并记录主题补丁，而不是另建一个 Agent loop 或要求运行外部 CLI。

上游 `codex-api/src/common.rs::ResponseEvent` 已有文本增量、工具参数增量、OutputItemDone、Completed 和 usage，可作为事件映射参考；但它包含 Responses 的终态/续接语义，不能直接丢弃 Messages content blocks 和 stop_reason 后强行等同。

## M1 的模型工具 metadata 投影

产品按用户指定 model 在固定 bundled catalog 精确查找，未知名称使用上游 fallback 并保留 `used_fallback_model_metadata=true`；会写入 startup warning，context limits 等 metadata 不能被描述为已探测能力。不能为 fixture 特判模型名称。

该 fallback 默认 `apply_patch_tool_type=None`，仅把 apply_patch 放进工具白名单仍无法注册它。因此用户显式启用 `features.patch=true` 时，产品给所选模型投影 `ApplyPatchToolType::Freeform` 并通过 `config.model_catalog` 传入同一个上游模型管理链。这代表用户选择 Responses custom/freeform 工具契约，**不是自动发现服务端支持**；原 metadata 无此能力时额外产生 warning。禁用 patch 时工具启动白名单仍会拒绝它，不能被 bundled catalog 重新开启。真实 endpoint 对该契约的支持仍需单独验收。

## 最小 Messages 验收序列

最小 fixture 应在 loopback 上完成两次 `/v1/messages` 请求：第一次产生文本和一个 `tool_use`，产品执行唯一 call_id 的工具并保存结果；第二次请求保持 assistant tool_use 与紧随其后的 user tool_result 对应关系，最后返回文本和 `end_turn`。原始 provider 状态和未知 usage 字段保留在 provider scoped metadata 中。

Anthropic 的工具参数通过 `content_block_delta/input_json_delta` 分片发送，应在 block 完成后解析完整 JSON；未完成/非法 JSON 不派发工具。[官方 streaming 文档](https://platform.claude.com/docs/en/build-with-claude/streaming)

`tool_result` 使用 `tool_use_id` 关联之前的调用，必须按要求保留消息顺序，错误结果显式表示。[官方工具调用文档](https://platform.claude.com/docs/en/agents-and-tools/tool-use/handle-tool-calls)

| fixture | 输入/故障 | 必须断言 |
| --- | --- | --- |
| MESSAGES-01 | text + tool_use 的完整流 | 只在完整块后产生一个调用；name/id/input 无损；第二请求包含对应 tool_result |
| MESSAGES-02 | JSON 在字符串中间截断，缺 content_block_stop/message_stop | 不执行工具，不将前导文本判为任务完成 |
| MESSAGES-03 | 多个 block index 交错、一个文本块和两个工具块 | 各块独立累积，tool IDs/顺序稳定，结果不串联 |
| MESSAGES-04 | 完成块/终态重复发送 | 同一 provider message + tool ID 的执行和 usage 不重复计数 |
| MESSAGES-05 | tool_use/end_turn/max_tokens/error | 分别表现为等待工具、完成、截断、失败；max_tokens 不算完成 |
| MESSAGES-06 | 工具返回失败 | tool_result 保留对应 ID 和错误状态，模型可继续处理 |
| MESSAGES-07 | 缺部分 usage、缓存字段、未知 provider 字段 | 缺失不补零，保留原始 usage；累计更新不双算 |
| MESSAGES-08 | 中途取消/超时/鉴权错误 | 停止流、无新 dispatch、错误可分类、凭据不进入日志和子进程 |
| MESSAGES-09 | 图片/opaque blocks/厂商专用状态切换模型 | 无法证明可转换时明确拒绝/开分支，不静默丢失 |

先使这些 fixtures 驱动真实产品同一 EngineAdapter，再进行一次具有授权凭据的真实 endpoint 文本→工具→结果验证。当前没有写独立 parser 充当已接入内核的假完成；M0 双 provider 循环仍未通过。
