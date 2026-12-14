# git-tree-view

极简的 tree + git diff 浏览器：无数据库、无常驻索引，Rust 单二进制，原生前端页面。

## 运行

```bash
cargo build --release
./target/release/git-tree-view            # 默认浏览当前目录
# 浏览器打开 http://127.0.0.1:8081
```

参数：`--port`（默认 `8081`）、`--root`（默认当前工作目录，可传绝对路径）。监听所有网卡，但只允许本机回环与 Tailscale 网段（`100.64.0.0/10`）访问，其他来源返回 403；可用 `http://127.0.0.1:8081` 或 `http://<tailscale-ip>:8081`。全程只读；所有 git 调用带 15 秒超时且使用 `--no-optional-locks`，不会写仓库索引。

## 接口（均只读）

| 接口 | 行为 |
|---|---|
| `GET /api/tree?path=<dir>` | 只返回一层子项：`name`、`path`、`is_dir`、`is_repo`；隐藏 `.git`；展开才加载；上限 5000 项 |
| `GET /api/search?path=<dir>&q=<text>&limit=<n>` | 选中目录下搜索。仓库内用 `git ls-files --cached --others --exclude-standard -z -- <相对目录>`，按 gitignore 过滤且含未跟踪文件；非仓库降级为受限递归（深度 8 / 扫描 2 万项）；上限 500 |
| `GET /api/diff?path=<dir\|file>` | 向上找最近 `.git`。目录返回 `status --porcelain=v1 -z` 列表（未暂存+已暂存+未跟踪）；文件返回 `git diff` 与 `git diff --cached` 文本，未跟踪文件标记为 `untracked` |
| `GET /api/file?path=<file>` | 文本内容，512KB 封顶；前 8KB 含 NUL 判为二进制 |
| `GET /` / `GET /view?path=<dir>&file=<file>` | 同一页面；`focus=1` 隐藏左栏，用于新标签页 |

所有路径 realpath 后必须仍在 root 内：越界请求返回 403，目录树中的越界/坏 symlink 静默跳过。

## 前端

原生 HTML/CSS/JS，零框架、零构建、固定浅色主题。当前目录与文件只放在 URL 查询参数中。tree 为下钻式：只显示当前目录一层，点目录进入、`..` 返回上一级；切换目录时 diff 列表同步刷新，搜索范围跟随当前目录。搜索 250ms 防抖；diff 超过 5000 行或 1MB 退化为纯文本，避免生成大量 DOM 节点。

Markdown 用 vendored `marked@15.0.7`，mermaid 用 `mermaid@10.9.1` UMD 单文件，均为普通 `<script>` 引入并由 `rust-embed` 嵌入二进制，运行时零网络。`marked` 保留原始 HTML，渲染前用 vendored `DOMPurify@3.2.6` 消毒，避免不可信 markdown 注入脚本。版本与校验和见 `static/vendor/README.md`。

## 文件布局

```
Cargo.toml
src/main.rs        # 参数、路由、静态资源、统一错误
src/fs_ops.rs      # 路径安全、tree、gitignore 搜索、文件读取
src/git_ops.rs     # 仓库发现、status/diff
static/index.html  # 三栏布局 + /view 独立页
static/app.js
static/style.css
static/vendor/     # marked + mermaid（固定版本）
```

## 验证

```bash
cargo test --release                     # 路径边界与 gitignore 搜索
cargo build --release
./target/release/git-tree-view --port 8081   # 浏览当前目录
```
