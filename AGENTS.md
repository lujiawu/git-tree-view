# git-tree-view

Rust/Axum 单二进制、只读的 tree + git diff 浏览器；无数据库、无常驻索引。本目录是独立 git 仓库，父工作区忽略它。

## 命令

- `cargo test --release`（2 个单测：路径越界、gitignore 搜索）、`cargo build --release`。没有 CI、lint 或 typecheck 配置。
- `static/` 由 `rust-embed` **编译期嵌入**：改 HTML/CSS/JS 后必须重新 build 并重启运行中的进程，否则仍服务旧资源。

## 后端约束

- 所有路径 realpath 后必须仍在 `--root` 内：越界 403，tree 中的越界/坏 symlink 静默跳过。默认 `--root` 为启动时的当前目录。
- 4 个只读接口：`/api/tree`（只一层，隐藏 `.git`）、`/api/search`（仓库内 `git ls-files --cached --others --exclude-standard -z`，非仓库 BFS 降级，目录也作为结果）、`/api/diff`（目录给 status 列表，文件给 patch）、`/api/file`（512KB 封顶、NUL 判二进制）。
- 所有集合有界：tree 5000、search 500、非仓库扫描 2 万/深度 8、diff 条目 5000、patch 1MB。
- git 子进程走 GNU `timeout` 15 秒 + `--no-optional-locks`（非 GNU 平台需要替换）；无此命令时启动会失败。

## 前端约束

- 原生 JS、浅色、无框架/构建；tree 是下钻式（点目录替换列表，`..` 回上一级），文件选中态靠左侧蓝边。
- "仅 git"过滤在仓库内自动失效：从 `/api/diff` 的 `repo` 字段缓存仓库根，当前路径落在任一仓库内就展示全部。
- `marked` 输出必须先过 `DOMPurify` 再写入 DOM；mermaid 用 `securityLevel:'strict'`。三者都是 vendored UMD，零 CDN。
- URL 查询参数中的路径保持裸 `/`（按 `/` 分段 `encodeURIComponent`），不要交给 `URLSearchParams.toString()`，否则变成 `%2F`。

## 本地网络策略

监听 `0.0.0.0:8081`，中间件只放行回环与 Tailscale 网段 `100.64.0.0/10`，其他来源 403；这是白名单，不是登录鉴权。
