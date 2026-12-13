# Linux 下载包与本机模型

[安装和配置](../../README.md#第一次使用) · [执行脚本](../../scripts/eval-reference.py) · [复核方法](../development.md#只使用下载的-linux-程序做本地模型验收) · [构建记录](https://github.com/Coinsi/code-agent/actions/runs/49158194328)

Linux x64 便携版从 ZIP 提取后，以只读方式挂入临时容器。核对程序 SHA-256 为 `78ae6c18b737cb4f1eef7e3797c6c088daacd3294b72cffd9f2c7b9da9f0d7e3`。由本机 llama.cpp 运行 Qwen3.5-4B Q5_K_M，通过受限的本地请求转发使用 Chat Completions。容器无外部网络，未调用 OpenAI 或 Anthropic 在线模型。

共 40 道题，每题一轮。**28/40 通过**，12 道未通过，0 道缺少完整预算记录。共保留 40 次尝试。单题耗时中位数 5.356 秒，P95 为 12.284 秒。

任务来自不需要前置步骤或跨会话历史的子集。温度 0.15，随机种子 37。单题时限 180 秒，至多 10 次请求、9 次可观测工具调用。逐题核对文件改动、隐藏测试、Git 基线、进程结果和预算。这批结果单独统计，与[较早的三客户端对照](reference.md)及[Windows 50 题测试](local-models.md)的任务数量和轮次不同。

| 任务 | 结果 | 改动文件数 | 耗时（秒） | 未通过的检查 |
| --- | --- | ---: | ---: | --- |
| `last-page` | 通过 | 1 | 5.29 | — |
| `fresh-lists` | 通过 | 1 | 4.40 | — |
| `half-open` | 通过 | 1 | 9.76 | — |
| `move-zero` | 通过 | 1 | 3.81 | — |
| `null-fallback` | 未通过 | 1 | 5.36 | `offline_hidden_tests` |
| `csv-escaping` | 未通过 | 1 | 10.42 | `offline_hidden_tests` |
| `median` | 通过 | 1 | 6.22 | — |
| `query-string` | 未通过 | 1 | 9.77 | `offline_hidden_tests` |
| `round-price` | 通过 | 1 | 5.36 | — |
| `group-orders` | 未通过 | 1 | 9.51 | `offline_hidden_tests` |
| `dedup-key` | 通过 | 1 | 5.50 | — |
| `unicode-count` | 未通过 | 1 | 7.58 | `offline_hidden_tests` |
| `stream-chunks` | 未通过 | 1 | 6.53 | `offline_hidden_tests` |
| `iso-week` | 通过 | 1 | 4.74 | — |
| `matrix-flat` | 通过 | 1 | 5.91 | — |
| `version-flag` | 未通过 | 2 | 14.71 | `completed`, `offline_hidden_tests` |
| `new-module` | 未通过 | 0 | 24.54 | `completed`, `edits`, `offline_hidden_tests` |
| `config-loader` | 通过 | 2 | 7.79 | — |
| `dispatch` | 通过 | 2 | 12.28 | — |
| `cache-upgrade` | 未通过 | 2 | 5.45 | `offline_hidden_tests` |
| `codec-upgrade` | 未通过 | 2 | 6.85 | `offline_hidden_tests` |
| `discount-boundary` | 通过 | 1 | 5.47 | — |
| `parse-port` | 未通过 | 1 | 6.09 | `offline_hidden_tests` |
| `collaborator-comment` | 通过 | 1 | 4.54 | — |
| `collaborator-method` | 通过 | 1 | 4.88 | — |
| `start-command` | 通过 | 1 | 4.36 | — |
| `ci-script` | 通过 | 1 | 4.32 | — |
| `api-table` | 通过 | 1 | 5.42 | — |
| `zh-readme` | 通过 | 1 | 5.04 | — |
| `zh-catalog` | 通过 | 1 | 4.41 | — |
| `ps-literal` | 通过 | 1 | 4.43 | — |
| `ps-exit` | 通过 | 1 | 4.75 | — |
| `batch-spaces` | 通过 | 1 | 4.45 | — |
| `ps-utf8` | 通过 | 1 | 3.43 | — |
| `wire-retries` | 通过 | 1 | 5.16 | — |
| `review-inclusive` | 通过 | 0 | 4.12 | — |
| `review-state` | 通过 | 0 | 4.74 | — |
| `review-order` | 通过 | 0 | 3.33 | — |
| `review-zh` | 通过 | 0 | 4.16 | — |
| `plan-change` | 未通过 | 0 | 5.99 | `rule_@_3` |

`offline_hidden_tests` 表示最终文件未通过离线隐藏测试，`edits` 表示改动范围或必改文件不满足条件，`completed` 表示未按预期完成。单个失败标记不能直接定位根因。

## 未通过的任务

有 11 道题未通过隐藏测试。其中特别值得检查的两题为 `new-module` 与 `version-flag`，两者均观测到 9 次工具调用，程序退出码为 4。前者没有生成要求的文件，后者修改了两个文件，仍未通过测试。各项失败标记可能在同一题出现。

另一道 `plan-change` 是只读规划题。模型按要求读取了三个文件，未做改动，但建议用 `pages(51) == 1` 做回归断言。每页 50 条时应当保留第二页，所以预期为 2，对应表中的 `rule_@_3`。这类计划在执行前仍需审查。详见[题目和检查条件](../../scripts/local_cases.py)。

## 复核指纹

- 模型 SHA-256 为 `8814232b85594dcd46c50e5b8b29324a7efe9e746edbe8a3d1df3d3fce7aad39`。
- 任务集 SHA-256 为 `14edf06e99a9eb51b9a5eaf5216ef199a7eb9256e7cc91fb1f9b32a8e020f281`。
- 推理服务程序 SHA-256 为 `8f3d4c007ce18d85ceb1258030510c4270a4a6d4cc6273a29ac348d4a580f9a9`。
- 原始逐题索引 SHA-256 为 `cf1a26376a64749694ef1c63c629806431b851fdf533eb16f904ae8806e53b94`。
