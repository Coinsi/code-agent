# 本机离线编码对照

[回到验收记录](../implementation-status.md) · [任务执行器](../../scripts/eval-reference.py) · [统计方法](../../scripts/report-reference.py) · [50 题本机评测](local-models.md)

对照时三款客户端接入同一个本地 Qwen3.5 4B Q5_K_M 模型。表中 codex 指 Codex Exec，claude 指 Claude Code，codeagent 指开发中的 Linux 构建。客户端 SHA-256 分别以 `576f3bfc301e6fcd`、`a2df1f41bb002509` 和 `e55cf1d013bf3af6` 开头。后续构建和线上模型的表现可能不同。

同一组 40 道题，每题各跑 3 次。对照已检查相同 Git 基线和用户提示。判定包含产物、隐藏测试、编辑范围、进程结果和能观测到的预算。缺失 token 用量或工具数时保留任务结果并单列。

|客户端|通过|比例|Wilson 95%|耗时 P50 / P95|预算记录缺失|
|---|---:|---:|---:|---:|---:|
|codex|69/120|57.5%|48.56–65.98%|8.125 / 15.104 s|18|
|claude|73/120|60.83%|51.89–69.1%|5.59 / 12.697 s|0|
|codeagent|81/120|67.5%|58.69–75.22%|5.133 / 14.718 s|0|

这些任务共用本地模型、温度、同组种子、容器和用户输入。系统提示、工具面、协议和各端计量能力不同。Codex 使用 Responses，Claude Code 使用 Messages，CodeAgent 使用 Chat Completions。运行环境为断网的一次性非特权容器，未调用厂商托管模型。不能从这个小样本推断整体产品等价。

同一任务内的重复结果有关联。以下区间以题目为单位进行 10,000 次配对重抽样。

- CodeAgent 对 codex 的通过率差为 10.0 个百分点，区间 -2.5 至 23.33。
- CodeAgent 对 claude 的通过率差为 6.67 个百分点，区间 -7.5 至 21.67。

360 次尝试均有效，原始记录保存在本机。

## 逐题通过次数

|题目|codex|claude|codeagent|
|---|---:|---:|---:|
|last-page|3|3|1|
|fresh-lists|2|3|3|
|half-open|0|1|3|
|move-zero|3|3|3|
|null-fallback|2|0|0|
|csv-escaping|0|0|0|
|median|3|0|3|
|query-string|0|2|0|
|round-price|3|3|3|
|group-orders|0|3|0|
|dedup-key|2|3|2|
|unicode-count|0|0|0|
|stream-chunks|0|0|0|
|iso-week|0|0|2|
|matrix-flat|3|3|3|
|version-flag|1|0|0|
|new-module|1|0|0|
|config-loader|2|3|3|
|dispatch|3|2|3|
|cache-upgrade|2|2|0|
|codec-upgrade|0|0|0|
|discount-boundary|3|1|3|
|parse-port|0|3|0|
|collaborator-comment|3|3|3|
|collaborator-method|3|3|3|
|start-command|3|3|3|
|ci-script|3|3|3|
|api-table|3|3|3|
|zh-readme|1|3|3|
|zh-catalog|3|3|3|
|ps-literal|3|3|3|
|ps-exit|1|3|3|
|batch-spaces|2|3|3|
|ps-utf8|3|3|3|
|wire-retries|3|0|1|
|review-inclusive|0|0|3|
|review-state|1|3|3|
|review-order|0|0|3|
|review-zh|1|0|3|
|plan-change|3|2|3|

## CodeAgent 未通过的任务

|题目|轮次|未通过检查|
|---|---:|---|
|cache-upgrade|1|offline_hidden_tests|
|codec-upgrade|1|offline_hidden_tests|
|csv-escaping|1|offline_hidden_tests|
|group-orders|1|offline_hidden_tests|
|new-module|1|completed, edits, offline_hidden_tests|
|null-fallback|1|offline_hidden_tests|
|parse-port|1|offline_hidden_tests|
|query-string|1|offline_hidden_tests|
|stream-chunks|1|offline_hidden_tests|
|unicode-count|1|offline_hidden_tests|
|version-flag|1|completed, offline_hidden_tests|
|wire-retries|1|rule_api.ts_0|
|cache-upgrade|2|offline_hidden_tests|
|codec-upgrade|2|offline_hidden_tests|
|csv-escaping|2|offline_hidden_tests|
|group-orders|2|offline_hidden_tests|
|iso-week|2|offline_hidden_tests|
|last-page|2|offline_hidden_tests|
|new-module|2|completed, edits, offline_hidden_tests|
|null-fallback|2|offline_hidden_tests|
|parse-port|2|offline_hidden_tests|
|query-string|2|offline_hidden_tests|
|stream-chunks|2|offline_hidden_tests|
|unicode-count|2|offline_hidden_tests|
|version-flag|2|completed, offline_hidden_tests|
|cache-upgrade|3|offline_hidden_tests|
|codec-upgrade|3|offline_hidden_tests|
|csv-escaping|3|offline_hidden_tests|
|dedup-key|3|offline_hidden_tests|
|group-orders|3|completed, offline_hidden_tests|
|last-page|3|offline_hidden_tests|
|new-module|3|completed, edits, offline_hidden_tests|
|null-fallback|3|offline_hidden_tests|
|parse-port|3|offline_hidden_tests|
|query-string|3|offline_hidden_tests|
|stream-chunks|3|offline_hidden_tests|
|unicode-count|3|offline_hidden_tests|
|version-flag|3|completed|
|wire-retries|3|rule_api.ts_0|
