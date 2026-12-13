# 插件兼容性与权限

在网页选择「工具与扩展 → 本地插件 → 检查安装包」，或在项目根目录运行 `codeagent plugin inspect <相对目录>`。检查只读文件，不启动声明的程序。命令输出 `fields`、`hook_events` 和 `hook_bindings`，网页逐项显示对应的中文结果。安装本身不会执行包内脚本。

按 `plugin.json`、`.codex-plugin/plugin.json`、`.claude-plugin/plugin.json` 的顺序选择首个匹配的清单。每个目录只解析一份清单。清单摘要 `manifest_sha256` 用于对照下面的样例。要绑定程序须使用整包 `sha256`，目录来源、Git 固定提交和目录服务条目另有各自的来源校验。

## 清单字段

对照 [Codex 插件打包说明](https://developers.openai.com/codex/plugins/build) 和 [Claude Code 清单参考](https://code.claude.com/docs/en/plugins-reference)。下表是本地加载器的规则，外部产品新增的字段不会自动启用。

| 字段 | 检查结果 | 本机行为 |
| --- | --- | --- |
| `name` | 支持 | 必填，最多 64 个 ASCII 字母、数字、下划线或连字符。作为命名空间 |
| `description` | 支持 | 可选文字描述 |
| `version` | 支持 | 可选版本字符串。安装校验还使用整包摘要 |
| `skills` | 支持或仅标准目录 | 识别 `skills/<名称>/SKILL.md`。声明标准目录时显示支持 |
| `commands` | 支持或仅标准目录 | 从 `commands/*.md` 读取命名空间提示模板 |
| `agents` | 支持或仅标准目录 | 从 `agents/*.md` 读取角色，按本机子代理能力及权限执行 |
| `author`、`homepage`、`repository`、`license`、`keywords`、`$schema`、`interface` | 仅供查看 | 不执行界面、下载资源、改写许可或加载远程 schema |
| `hooks` | 需本机绑定 | 合并检查内联对象和 `hooks/hooks.json` 中的事件名。自定义路径不直接加载，匹配器和命令不继承 |
| `mcpServers`、`mcp`、`extensions` | 需本机绑定 | 只允许用户配置独立授权的集成，列出可见工具 |
| `apps`、`lspServers`、`outputStyles`、`channels`、`monitors`、`userConfig`、`dependencies`、`postinstall` 及其他未知字段 | 不支持 | 逐项报告。不会从包内自动注册应用、语言服务或执行安装指令 |

标准目录允许 `./` 前缀和尾部 `/`。路径数组、自定义目录或其他类型显示「仅标准目录」。只扫描标准位置。支持字段不保证具体文件内容有效，还需检查技能、角色、命令实际发现情况及 `plugin diagnose`。单独配置的语言服务、MCP Apps 和本机程序集成有各自的启用流程。

## 钩子事件

参照 [Codex 钩子](https://developers.openai.com/codex/hooks) 和 [Claude Code 钩子](https://code.claude.com/docs/en/hooks)。以下映射只表示触发时点。程序接收 CodeAgent 的事件数据，外部产品的脚本、输入格式、环境变量以及退出码约定需要自行适配。

| 声明事件 | 本地名称 | 执行条件 |
| --- | --- | --- |
| `SessionStart` | `session_start` | 会话启动，区分新建、恢复和分支 |
| `UserPromptSubmit` | `before_turn` | 提交前。默认仅提供提示摘要 |
| `PreToolUse` | `before_tool` | 调用前。变更参数后重新检查权限 |
| `PostToolUse` | `after_tool` | 调用后。失败不会自动重放工具 |
| `Stop` | `after_turn` | 当前轮结束 |
| `SessionEnd` | `session_end` | 本轮会话收尾，包括错误路径 |
| 其他事件 | 不支持 | 例如 `PreCompact`、`SubagentStart`、`Notification`。不将其映射到相近事件 |

前六行均显示「需本机绑定」。左、右两种名称都可用，保留大小写。`hook_events` 报告所有解析到的事件，`hook_bindings` 只列出有本机对应项的事件。键名可映射不代表程序已经获准启动。

## 绑定和诊断

1. 先核对来源和整包摘要。在用户私有目录的 `integrations.json` 登记经过检查的绝对程序路径与固定参数。避免启用来路不明的可执行程序。
2. 在同级 `plugin-bindings.json` 使用已安装的包名、整包摘要和已有集成名称。例如，以下结构还需要替换摘要，并事先定义 `safe-hook` 和 `safe-server`。

```json
{
  "notes": {
    "sha256": "<整包 SHA-256>",
    "hooks": {"PreToolUse": ["safe-hook"]},
    "mcp": {
      "echo": {"integration": "safe-server", "enabled_tools": ["echo"]}
    }
  }
}
```

3. 检查 `config explain` 中插件、钩子、MCP 和主机执行的权限。`plugin diagnose` 只读配置。`doctor --connections` 会启动已启用的本机集成或尝试连接授权端点。
4. 更新后摘要不匹配时，旧绑定自动失效。先重新检查差异。停用或卸载后不再加载，已保留的旧版本须另行预览和确认清理。

## 可复验的样例

`scripts/test-plugins.py` 通过重复的 `--example <本机目录>` 只读检查两个实际安装样例。结果在 `plugins.json` 的 `manifests` 中，不复制包内容。以下为本机检查的清单版本。

| 样例 | 清单 SHA-256 | 核验范围 |
| --- | --- | --- |
| Codex `visualize` 1.0.131 | `402feae3a6ae9dff14fa7527de91feae08e30c0b91ff24ddecfaf7f601176a8c` | 45 个文件。名称、说明、版本、技能受支持。`apps` 不支持。作者、主页、界面、关键词和许可证仅作元数据 |
| Claude Code `frontend-design`，清单未声明版本 | `33ce99bdcd6c4bec5ffa6a3fe59d2adf80832f3cd8325a8359ad41777f5152b9` | 3 个文件。名称和说明受支持。作者仅作元数据 |

两个样例都没有声明可检查的钩子。`scripts/test-plugins.py` 另用隔离样例核对五种字段状态、六类事件、别名、未知事件、授权前后差异及真实进程调用。`scripts/test-catalog.py` 检查浏览器清单、安装卸载、摘要与生命周期。`scripts/eval-mcp-reference.py` 通过独立绑定连接真实文件服务，核对本地模型工具结果。这些结果不能证明第三方插件中的任意脚本可以原样移植。
