# 前端 vendor 目录

运行时零网络，普通 `<script>` 引入，由 `rust-embed` 随二进制一起嵌入。升级时在此记录版本、来源与校验和。

| 文件 | 版本 | 来源 | SHA-256 |
|---|---|---|---|
| `mermaid.min.js` | 10.9.1 (UMD) | unpkg | `61b335a46df05a7ce1c98378f60e5f3e77a7fb608a1056997e8a649304a936d6` |
| `marked.min.js` | 15.0.7 (UMD) | unpkg | `934e3e36e9e2da0afb1a6e75075bb0f09af05293a844e84a7477ef40911c349a` |
| `purify.min.js` | 3.2.6 (UMD) | unpkg | `89e1fa7647cb495370d3a997ace4387f5d15d9f4c5af12352c53daa400956287` |

marked 默认保留 Markdown 中的原始 HTML，所以渲染前必须经过 DOMPurify；mermaid 用 `securityLevel:'strict'`。
