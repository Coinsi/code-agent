# 工作树操作记录与页面加载

[返回逐项验收](../verification.md#f084) · [发布包的浏览器用例](https://github.com/Coinsi/code-agent/blob/v0.1.0-dev.1/scripts/sync.cjs) · [主分支的浏览器用例](../../scripts/sync.cjs) · [修复与快速点击回归](https://github.com/Coinsi/code-agent/commit/dc4f78b39ad81af25a056b2ba31ebad4b4359991)

## 下载包的使用顺序

在网页工作台打开「Git 记录 → 工作树」，**等分支行出现后**再点「工作树操作记录」。看到 `workspace_busy` 时，先关闭对话框，等待读取完成后重新打开。如果上一次写操作状态未知，先核对主目录和工作树的实际提交、暂存区及文件，再记录核对结果。请勿直接重复提交或合并。

## 三次运行有什么区别

| 环境和程序 | 操作顺序 | 结果 |
| --- | --- | --- |
| Windows 下载包，首次及原样续跑 | 出现上次写入待确认的提示后立即点记录 | 两次都收到工作区忙的错误，等待记录超时 |
| 同一个 Windows 下载包，完整重跑 | 等工作树列表显示分支后再点记录 | 通过记录确认、冲突编辑、过期内容拒绝、保留草稿、手工合并及验证 |
| 修复后的 Windows 开发构建 | 在 Chromium 里暂挂列表请求并点记录，再模拟另一个客户端占用工作区 | 请求期间按钮禁用，完成后可点。工作区忙时可明确重新加载，提交与合并各自经过确认 |

列表读取与记录读取都占用同一个工作区锁。发布包在列表完成前就显示可点击的记录按钮，过早点击会让两个请求竞争同一把锁。修复调整了网页操作顺序，保留原有的写入保护。发布包回归按上述正常顺序执行，快速点击问题在 F084 中单列为部分通过。GitHub 的原生冒烟测试没有覆盖此项浏览器交互。

## 如何复核

在 Windows 的对应源码内，使用 Python 3.11 或更高版本、Git、Node.js、Playwright 和 Chrome。把二进制路径换成该提交对应的程序。每次使用新的证据目录。初始脚本见[首次运行时的版本](https://github.com/Coinsi/code-agent/blob/0d9e274f50714c9207d23ea63f591fa97a87157f/scripts/sync.cjs)，它依赖真实机器的响应速度。修复提交的用例会主动控制列表请求时机。

```powershell
$out = "evals/runs/recheck-" + [guid]::NewGuid().ToString("N")
python -B scripts/test-sync.py --binary "path/to/codeagent.exe" --evidence $out --browser "C:/Program Files/Google/Chrome/Application/chrome.exe"
```

原始日志含一次性工作目录，保留在本机。下表列出 SHA-256，供与原始记录交叉核对。

| 项目 | SHA-256 |
| --- | --- |
| 发布程序 | `2d02333466beeabdcc2cee652ebe1f9de036d332018dd918013b7f4b762a302e` |
| 第一次失败的日志 | `edd4ec3181d472ada533e9b5e1bef31b9df29038ff99954ef07bbee1a3d30bc1` |
| 续跑失败的日志 | `c68bb59ca9d129b735d5a3b1b0d154a673ee022f96e7eee769fba5a77ba7ae67` |
| 按顺序操作的结果 | `6ad243af813171ab52138e9b173d6c5baf64530a7a78034ba66cf95a1b2605ed` |
| 修复后的开发程序 | `c2c8996d96364cdcb9bb36f090d49fdf4f14e8d5acd89cc30907394d05fc32f1` |
| 修复后含重新加载的测试结果 | `a835e003d350563d8561de2e669ca3c8c10baaa1e4a63090cfcb007dad76ae90` |

发布包的产品提交为 [`0d9e274f`](https://github.com/Coinsi/code-agent/commit/0d9e274f50714c9207d23ea63f591fa97a87157f)，修复提交为 [`dc4f78b3`](https://github.com/Coinsi/code-agent/commit/dc4f78b39ad81af25a056b2ba31ebad4b4359991)。只有后者带按钮等待与失败重载逻辑。
