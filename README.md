# RV NetShare

用 **Tauri 2 + Vue 3 + Rust** 写的局域网文件分享 / 接收工具：在本机选好文件或文件夹，局域网内其他人用浏览器就能下载、上传；还带独立静态站点托管和 QUIC 高速直传。

所有数据只留在本机，不需要任何云服务。

## 功能

### 分享
- 选文件、选文件夹、粘贴路径（支持多行、带引号）、拖拽到窗口，四种方式创建分享
- 每张卡片创建时分配一个随机 **UUID v4 编号**，显示在卡片、局域网网页和访问记录里，不可枚举、不会重复
- 一键复制链接、生成二维码（本地/公网两套地址）、在资源管理器中定位文件
- HTTP Range / 206 支持断点续传，下载工具可分段并行
- 文件夹分享支持逐级浏览，单层统计，海量目录也能秒开

### 站点
- 选择包含 `index.html` 的文件夹，以静态网页形式在局域网托管
- 每个站点独占端口（从 48800 起），支持以 `/` 为根路径构建的前端产物
- 站点卡片提供 `127.0.0.1` 回环快捷入口，本机预览不受网卡/IP 变化影响
- 可选 ngrok 公网隧道

### 接收
- 接收卡片可限定允许的扩展名（或 `*` 全部类型）
- 三种加密方式：不加密、通用密码（设置页统一配置）、单独密码
- 浏览器打开卡片链接即可拖拽上传，重名文件自动加序号
- 接收目录可一键打开

### 高速传输（QUIC）
- 默认端口 `5443`，UDP 广播发现端口自动 `+1`
- 自动发现同局域网的对端，文件按 4 MiB 分块、最多 8 路并发
- 每块 SHA-256 校验，先写临时分块再落盘，避免半成品
- 目录传输保留相对路径，并写入 `manifest.json`

### 记录
- 访问记录**按卡片聚合**：同一分享/站点只占一张卡片，显示编号、访问次数、对端数量、累计传输、最近访问时间
- 展开卡片可查看每一次访问的访客 IP、文件名、大小、状态、时间，支持单条删除
- 支持按编号（完整 UUID 或片段）、资源名、对端、路径搜索，以及类型/状态/时间筛选
- 只保留最近 500 条记录

### 界面与行为
- 浅色（柔和浅灰，不刺眼）/ 深色 / 跟随系统三种主题，强调色为深森林绿
- 字体大小可调（11–18px），圆角统一 7px
- 单实例运行：重复启动只会把已有窗口唤到前台
- 单击右上角关闭按钮即完全退出，不驻留托盘

## 技术栈

| 层 | 选型 |
|---|---|
| 应用外壳 | Tauri 2（无边框窗口、单实例、WebView2 内存分级） |
| 前端 | Vue 3 `<script setup>` + TypeScript + Tailwind CSS 4 + lucide 图标 |
| 后端 | Rust，手写 HTTP/1.1 服务（仅 `std::net`）、`quinn` QUIC、`rustls`、`ngrok` |
| 存储 | 纯 JSON 文件，无数据库 |

## 目录结构

```
src/                       Vue 前端
├─ App.vue                 外壳：标题栏 + 导航 + 面板 + 状态栏
├─ composables/useAppState.ts   全局状态与所有 Tauri invoke 封装
├─ components/*.vue        分享 / 站点 / 接收 / 高速 / 记录 / 设置
├─ assets/main.css         设计令牌（主题色、圆角、组件类）
└─ utils/                  格式化与主题工具
src-tauri/src/             Rust 后端
├─ lib.rs      应用装配、Tauri 命令、配置与持久化、单实例守卫
├─ server.rs   内嵌 HTTP 服务：路由、Range、上传、吞吐优化
├─ html.rs     浏览器端页面（卡片 / 目录 / 接收页，服务端渲染）
├─ fast.rs     QUIC 高速传输与局域网发现
├─ tunnel.rs   ngrok 隧道管理
├─ state.rs    会话模型与共享状态
└─ storage.rs  JSON 读写、目录列举
assets/app-icon-source.png 应用图标源图
```

## 快速开始

前置：Node.js ≥ 18、Rust stable（含 MSVC 工具链）、Windows 需 WebView2 Runtime。

```bash
npm install

npm run tauri dev     # 开发运行（会同时启动 Vite:1420）
npm run build         # 仅构建前端到 dist/（含 vue-tsc 类型检查）
npm run tauri build   # 打包安装程序
```

只调样式时可以单独跑 `npm run dev`（Vite 独立服务，没有 Tauri IPC，业务功能不可用）。

## 端口

| 用途 | 默认端口 |
|---|---|
| 分享 / 接收网页 | 48721（被占用时自动向后回退，最多 100 次） |
| 站点（每个站点一个） | 48800 起 |
| QUIC 高速传输 | 5443 |
| UDP 局域网发现 | 5444 |

端口可在「设置 → 端口」修改。

## 数据存储

默认目录：`%LOCALAPPDATA%\rv-netshare\`

| 文件 | 内容 |
|---|---|
| `config.json` | 设置：保存目录、端口、ngrok token、接收通用密码 |
| `shares.json` / `sites.json` / `receivers.json` | 卡片列表（含编号、路径、端口） |
| `history.json` | 访问记录（最多 500 条） |
| `fast-sent.json` | 高速发送历史 |
| `receive/<卡片ID>/` | 网页接收到的文件 |
| `receive/fast/` | 高速接收到的文件 |

「设置 → 存储」可以把下载记录与接收目录改到别的磁盘；分享/站点配置仍固定在上述目录。

## 卡片编号

编号是随机 UUID v4（如 `3f9a21c4-8e6b-4f1d-9a2e-123456789abc`），创建时生成、永不复用，分享与站点共用同一套规则。旧版本保存的整数编号会在启动时自动迁移为 UUID 并写回文件。

## 图标

图标由源图 `assets/app-icon-source.png` 通过官方命令生成：

```bash
node node_modules/.bin/tauri icon assets/app-icon-source.png
```

图标文件变化后需要清掉构建脚本缓存再重编，否则 exe 内嵌图标不会更新：

```bash
cargo clean -p rv-netshare
cargo build --manifest-path src-tauri/Cargo.toml
```

## 许可

[Apache License 2.0](LICENSE)
