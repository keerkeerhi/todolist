---
name: release-tag
description: Bump patch version, push a v-prefixed tag to origin to trigger the packaging pipeline, and report the release page URL. Use when the user says 帮我打包 or 发版. Do not use for local dev builds or ad-hoc bundling.
---

# 发版打包（打 tag 触发流水线）

用户说「帮我打包」时执行，不要反问版本号，默认 patch +1、带 `v` 前缀、推送到 `origin`。

## 执行

```bash
bash .trae/skills/release-tag/scripts/release.sh
```

脚本按顺序做这些事：

1. 校验当前目录在 git 仓库内，读取 `origin`（本项目为 `git@github.com:keerkeerhi/todolist.git`）与当前分支。
2. 从本地 tag 和 `git ls-remote --tags origin` 里取最大的 `vX.Y.Z`，patch +1 得到新版本（当前最新是 `v0.2.2`，下一次为 `0.2.3`）；没有任何 tag 时用 `package.json` 的版本作为首个 tag。
3. 把新版本同步写入 [package.json](file:///Users/xbao/Documents/code/mytodolist/todolist/package.json)、[Cargo.toml](file:///Users/xbao/Documents/code/mytodolist/todolist/src-tauri/Cargo.toml)、[tauri.conf.json](file:///Users/xbao/Documents/code/mytodolist/todolist/src-tauri/tauri.conf.json)。三者必须一致，安装包版本和自动更新都要读它。
4. 只提交这三个版本文件（`chore(release): vX.Y.Z`），不碰其他改动。
5. 创建附注 tag `vX.Y.Z`，推送分支和 tag。
6. 打印仓库、发布页、Actions 地址。

推送 tag 后 [windows-todolist.yml](file:///Users/xbao/Documents/code/mytodolist/todolist/.github/workflows/windows-todolist.yml) 会自动跑：Windows NSIS 安装包、macOS arm64/x64 dmg，并创建 GitHub Release 上传 `.exe`、`.sig`、`latest.json`。

## 参数

- `--dry-run` 只计算版本并预览，不写文件、不提交、不推送。
- `--no-push` 本地打 tag，不推送。
- `--allow-dirty` 项目内有未提交的已跟踪改动时仍继续（默认中止）。

## 报告给用户

按脚本最后输出回复，至少包含：

- 新版本号，例如 `v0.2.3`
- 发布页 `https://github.com/keerkeerhi/todolist/releases`
- 流水线 `https://github.com/keerkeerhi/todolist/actions`

把发布页 URL 明确写出来，不要只说"已推送"。可以提醒用户在 Actions 页面确认三平台都构建成功后再分发。

## 边界

- 不要 force push，不要 amend 已有提交，不要删除或移动已有 tag。
- 不要直接跑 `tauri build` 本地出包来替代发版，除非用户明确要求本地打包。
- 脚本报告"版本文件尚未纳入 git"时如实说明：tag 指向的提交不含版本改动，打出来的包版本是旧的。
- 有未提交改动而中止时，把改动列表贴给用户，问清楚要不要带上，不要自行 `--allow-dirty`。
- 推送失败时贴原始错误，不要改成 `--force`。