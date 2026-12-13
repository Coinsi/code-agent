# ADR-002: Provider 边界

2026-10-23。第一接入为上游 Responses provider，保留原始 tool call ID、结果、流和 usage，不用聊天文本模拟工具。

实际源码 `model-provider-info::WireApi` 只有 Responses，`chat` 明确拒绝。Anthropic Messages 与 Chat Completions 仍需独立 provider adapter，并非改 base_url 即可支持。首轮仅接受产品 `protocol = "responses"`，未知协议在配置层失败。

API key 只以环境变量名引用；项目不能改可信全局 provider endpoint 或 key 引用。测试使用本机 Responses SSE fixture，通过实际 Rust 内核执行工具；不能作为真实模型质量或付费端点验收。真实凭据未配置时，不读取既有 Codex 登录数据来补缺。
