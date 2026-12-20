# PolyForge · PBR 贴图与 3D 资产工坊

> 本地优先（local-first）的 PBR 贴图与 3D 建模资源采集、下载、归档与预览工作台。
> **Rust + Axum + SQLite + Three.js**，单个可执行文件内嵌完整中文界面，首个来源站点：**Poly Haven（CC0）**。

PolyForge 把「逛素材站 → 挑选分辨率/格式/通道 → 断点续传下载 → MD5 校验 → 归档入库 → 本地实时预览」收拢到一条工具链里。所有数据、索引与素材都保存在本机，目录检索缓存与下载任务可离线查看；前端资源（包括 Three.js）全部本地提供，不依赖任何 CDN。

---

## 界面预览

| 发现资源 · 检索与分类 | 资产详情 · 精确配置下载 |
| --- | --- |
| ![发现资源](docs/screenshots/discover.png) | ![资产详情](docs/screenshots/asset-drawer.png) |
| **PBR 贴图材质球实时预览** | **glTF 模型实时预览** |
| ![贴图预览](docs/screenshots/local-texture.png) | ![模型预览](docs/screenshots/local-model.png) |
| **下载队列 · 实时进度** | **本地资产库** |
| ![下载队列](docs/screenshots/downloads.png) | ![本地资产库](docs/screenshots/library.png) |
| **来源站点 · 扩展契约** | **设置 · 存储与维护** |
| ![来源站点](docs/screenshots/providers.png) | ![设置](docs/screenshots/settings.png) |

---

## 功能特性

### 发现资源（当前来源：Poly Haven）
- 同步 Poly Haven 公开目录：**877 张贴图 / 522 个模型 / 1,399 项资产**（实时统计，实际数量以来源为准）。
- 关键词搜索、类型筛选（全部 / PBR 贴图 / 3D 模型）、分类筛选（90 个分类，已本地化为中文）、热门 / 最新 / 名称排序。
- 目录缓存在内存与磁盘（`data/cache/catalog_polyhaven_*.json`），超过缓存时长自动刷新，也可手动刷新；来源不可用时回退到离线缓存并给出提示。
- 卡片展示缩略图、类型、最高分辨率、本地是否已有、下载量与作者。

### 精确配置下载
- **PBR 贴图**：选择分辨率（1K / 2K / 4K / 8K / 16K，按资产可用项）、文件格式（JPG / PNG / EXR 等来源实际提供的格式）与贴图通道（漫反射 Diffuse、OpenGL/DirectX 法线、粗糙度 Roughness、AO、Displacement、ARM 打包等）；提供「推荐组合 / 全选 / 自定义」，打开资产详情时默认选中 **4K · PNG 并勾选全部可用通道**（若该资产缺少 4K 或 PNG 会按可用项自动回退）。
- **3D 模型**：选择分辨率与格式（**glTF 2.0** 推荐、FBX、Blender、USD），实时显示文件数量与体积。
- 实时估算下载体积与文件数，并提示本地已有同版本会走原子替换。
- 提交前即可看到最终落盘目录；提交后任务进入后台队列，可跳转查看进度。

### 下载引擎
- 持久化下载队列（SQLite），支持并发上限动态调整（界面 1–4，`config.json` 允许 1–6）。
- 基于 HTTP **Range 断点续传**、失败自动重试、流式 **MD5** 校验、文件大小校验。
- 实时进度、速度、当前文件、已完成文件数；支持取消、失败重试、清理已结束记录。
- 取消「校验与归档」阶段会返回冲突提示，避免破坏正在提交的资产。
- 应用重启时会把未完成任务安全标记为中断，可手动重试。

### 原子归档与本地资产库
- 下载完成后在 `library/.staging/` 完成校验，再原子提交到正式目录，避免半成品污染资产库。
- 统一目录规范与离线元数据：
  ```
  library/<provider>/<textures|models>/<asset_id>/<resolution>_<format>/
  ├─ <原始贴图 / 模型及依赖文件...>
  ├─ cover.<webp|jpg|png>
  └─ polyforge.asset.json
  ```
- SQLite 登记资产索引（`data/polyforge.db`），支持搜索、类型筛选、排序（最近下载 / 名称 / 占用空间）、导出 JSON 清单、打开所在文件夹、删除资产（带确认）。
- 完整性校验：逐个检查本地目录、文件是否存在、大小是否与索引一致，输出校验报告。
- 文件明细表展示相对路径、通道 / 格式、大小与 MD5。

### 本地实时预览（Three.js 0.170，本地内置）
- **PBR 贴图**：实时材质球，支持 Diffuse（sRGB）、Normal（优先 OpenGL，自动回退 DirectX）、Roughness、Metalness、AO、ARM 打包贴图与 Displacement，重复平铺 2×2。
- **3D 模型**：使用 `GLTFLoader` 直接读取 `/raw/...` 下的 glTF 与相对引用的 `.bin` / 贴图，`RoomEnvironment` 环境光 + 三点补光 + `OrbitControls`。
- 支持自动旋转开关、模型线框模式、重置视角；不可预览格式自动回退为静态封面并说明原因。

### 来源站点与可扩展架构
- 统一 `AssetProvider` trait 隔离不同来源，目录缓存、下载队列、SQLite 索引、本地预览与工作台页面全部与来源无关。
- 「来源站点」页展示已接入的 Poly Haven、统一采集管线五步流程、规划中的 ambientCG / Poly Pizza / Sketchfab，以及扩展契约代码片段。
- 新增来源只需实现一个 Provider 并注册到 `ProviderRegistry`。

---

## 快速开始

### 环境要求
- **Rust** stable（edition 2021），推荐通过 [rustup](https://rustup.rs) 安装。
- Windows 10/11（已验证）、Linux、macOS 均可编译运行。
- **无需 Node.js**：前端为原生 ES Modules，Three.js 已内置于 `web/vendor/three/`，并由 `rust-embed` 在编译期嵌入可执行文件。

### 一键启动（Windows）
```powershell
# PowerShell 7
.\start.ps1

# 或 CMD
start.bat
```
启动脚本会：
1. 把 `TEMP/TMP` 指向项目内 `.tmp/`（不向 C 盘写临时文件）；
2. 以项目目录作为 `POLYFORGE_HOME`；若缺少 `target\release\polyforge.exe` 会先执行 `cargo build --release`；
3. 启动本地服务并自动打开默认浏览器（默认 `http://127.0.0.1:8787`）。

额外参数原样传给 `polyforge`，例如：
```powershell
.\start.ps1 --no-open --port 8788
```

### 手动编译运行
```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
$env:TEMP = "D:\sgames\assets-all\.tmp"; $env:TMP = $env:TEMP
cargo build --release
.\target\release\polyforge.exe --home D:\sgames\assets-all
```
默认启动后访问 **http://127.0.0.1:8787**。首次打开会后台同步 Poly Haven 目录，并在「发现资源」页展示。

### 命令行参数与环境变量

| 参数 / 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `--home <DIR>` | 当前项目根目录 / 可执行文件目录 | PolyForge 主目录：`config.json`、`data/`、默认 `library/` 都在这里 |
| `--host <HOST>` | `127.0.0.1` | 监听地址 |
| `--port <PORT>` | `8787` | 监听端口 |
| `--no-open` | 关闭 | 启动后不自动打开浏览器 |
| `POLYFORGE_HOME` | — | 未传 `--home` 时的主目录环境变量 |
| `RUST_LOG` | `polyforge=info` | 日志过滤级别，如 `polyforge=debug` |

### 配置文件 `config.json`
首次启动自动生成，也可在「设置」页在线修改并立即生效：

```json
{
  "max_concurrent_downloads": 2,
  "catalog_cache_hours": 6,
  "library_dir": null,
  "auto_open_browser": true
}
```

| 字段 | 说明 |
| --- | --- |
| `max_concurrent_downloads` | 同时运行的下载任务数（1–6，界面提供 1–4 快捷调整） |
| `catalog_cache_hours` | 目录缓存有效时长（小时），过期后自动刷新 |
| `library_dir` | 可选；自定义资产库目录（相对路径按主目录解析），默认 `<home>/library` |
| `auto_open_browser` | 启动后是否自动打开默认浏览器 |

---

## 目录结构

```text
assets-all/
├─ Cargo.toml / Cargo.lock
├─ README.md
├─ start.ps1 / start.bat          # 一键启动脚本
├─ config.json                    # 运行时生成
├─ src/
│  ├─ main.rs                     # CLI 解析、日志、启动 Axum 与浏览器
│  ├─ lib.rs                      # 模块导出
│  ├─ api.rs                      # REST API、静态资源回退、应用装配
│  ├─ config.rs                   # 配置与目录解析
│  ├─ models.rs                   # 统一资产/文件清单/任务/库模型
│  ├─ providers/
│  │  ├─ mod.rs                   # AssetProvider trait 与 ProviderRegistry
│  │  └─ polyhaven.rs             # Poly Haven 适配器（目录/文件清单/下载解析）
│  ├─ catalog.rs                  # 目录缓存、搜索、筛选、排序、分面统计
│  ├─ downloads.rs                # 下载队列、并发闸门、Range 续传、重试、MD5、归档
│  ├─ library.rs                  # 本地库视图、文件列目录、封面与原始文件访问
│  ├─ db.rs                       # SQLite 持久化（任务与本地资产索引）
│  └─ error.rs                    # 统一 API 错误
├─ web/
│  ├─ index.html                  # 工作台骨架 + importmap
│  ├─ assets/
│  │  ├─ app.css                  # 深色石墨 + 琥珀/青色主题、响应式样式
│  │  ├─ app.js                   # 状态、hash 路由、轮询、抽屉/弹窗、全局搜索
│  │  ├─ api.js / ui.js           # API 封装与通用 UI 工具
│  │  ├─ discover.js              # 发现页、资产抽屉、下载配置
│  │  ├─ downloads.js             # 下载队列页
│  │  ├─ library.js               # 本地资产库、详情抽屉、校验
│  │  ├─ viewer.js                # Three.js PBR 材质球与 glTF 预览
│  │  ├─ providers.js             # 来源站点页
│  │  └─ settings.js              # 设置页
│  └─ vendor/three/               # three@0.170.0 本地文件（含 LICENSE）
├─ docs/screenshots/              # 界面截图
├─ data/                          # 运行时生成：SQLite 与目录缓存
│  ├─ polyforge.db
│  └─ cache/catalog_polyhaven_{textures,models}.json
├─ library/                       # 运行时生成：已归档资产
│  └─ <provider>/<textures|models>/<asset_id>/<resolution>_<format>/
└─ .tmp/                          # 本地日志、临时文件、测试产物（已 gitignore）
```

> 前端通过 `rust-embed` 在**编译期**嵌入 `web/`。修改 `web/` 下任何文件后，需要重新执行 `cargo build --release` 并重启服务才会生效。

---

## 架构总览

```text
┌──────────────────────────────────────────────────────────────┐
│  浏览器工作台（中文界面，原生 ES Modules + Three.js 本地资源） │
│  发现资源 │ 下载队列 │ 本地资产库 │ 来源站点 │ 设置            │
└───────────────────────────┬──────────────────────────────────┘
                            │ REST /api/*（同源，本地 127.0.0.1）
┌───────────────────────────▼──────────────────────────────────┐
│                     Axum 本地服务（Rust）                      │
│                                                              │
│  CatalogService ──► ProviderRegistry ──► AssetProvider trait  │
│       │                    │                    │             │
│       │                    │                    └─ PolyHavenProvider
│       ▼                    ▼                                  │
│  目录内存+磁盘缓存      DownloadManager                         │
│                       （并发闸门 / 队列 / Range 续传 /        │
│                        重试 / 流式 MD5 / 取消）                 │
│                            │                                 │
│                            ▼                                 │
│                      Library（.staging 原子提交）              │
│                            │                                 │
│                            ▼                                 │
│              SQLite（polyforge.db） + 本地文件系统             │
└──────────────────────────────────────────────────────────────┘
```

**下载归档流程**：`POST /api/downloads` 创建任务 → 入队等待并发槽位 → 在 `library/.staging/<job_id>/` 逐文件 Range 下载并流式 MD5 → 失败自动重试 → 校验文件大小与 MD5 → 生成 `cover.*` 与 `polyforge.asset.json` → 原子移动/替换到正式资产目录 → 写入 SQLite 本地库 → 前端轮询到 `completed` 后刷新概览与本地库。

---

## 扩展新的来源站点

新增站点只需三步：

1. 在 `src/providers/` 下新建模块（例如 `ambientcg.rs`），实现 `AssetProvider`：

```rust
use async_trait::async_trait;
use anyhow::Result;
use crate::models::*;
use crate::providers::AssetProvider;

pub struct AmbientCgProvider { /* HTTP client 等 */ }

#[async_trait]
impl AssetProvider for AmbientCgProvider {
    fn info(&self) -> ProviderInfo { /* id/name/description/license/homepage/kinds/features */ }

    async fn fetch_catalog(&self, kind: AssetKind) -> Result<Vec<AssetSummary>> { /* 抓取并映射为标准资产摘要 */ }

    async fn fetch_file_catalog(&self, asset_id: &str, kind: AssetKind) -> Result<FileCatalog> { /* 分辨率 → 文件组 → 格式选项 */ }

    async fn resolve_download(&self, req: &ResolveRequest) -> Result<ResolvedDownload> { /* 展开为带 URL/size/md5/group 的最终文件列表 */ }
}
```

2. 在 `src/providers/mod.rs` 中 `pub mod ambientcg;`。
3. 在 `src/api.rs` 的 `build_state` 中注册：`registry.register(Arc::new(AmbientCgProvider::new(...)));`。

目录缓存、搜索/分面、下载队列、断点续传与 MD5、原子归档、SQLite 索引、本地预览与工作台页面会自动复用。来源站点页中的规划项来自 `ProviderInfo` 与统一返回结构，也可按需扩展。

---

## REST API 摘要

| 方法 | 路径 | 说明 |
| --- | --- | --- |
| `GET` | `/api/health` | 健康检查（名称、版本、PID） |
| `GET` | `/api/overview` | 总览：目录数量、缓存状态、本地库统计、并发上限 |
| `GET` | `/api/providers` | 已接入来源与规划中来源 |
| `GET` | `/api/catalog?provider=polyhaven&kind=all&q=&category=&sort=popular&page=1&page_size=48` | 目录检索、分面统计与分页 |
| `POST` | `/api/cache/refresh` | 强制刷新来源目录缓存 |
| `GET` | `/api/providers/{provider}/assets/{id}/files?kind=texture\|model` | 资产的文件清单（分辨率/格式/通道/大小） |
| `POST` | `/api/downloads` | 创建下载任务（见下方示例） |
| `GET` | `/api/downloads` / `/api/downloads/{id}` | 任务列表 / 单任务详情 |
| `POST` | `/api/downloads/{id}/cancel` / `retry` | 取消 / 重试任务 |
| `DELETE` | `/api/downloads/{id}` | 删除任务记录 |
| `POST` | `/api/downloads/clear-finished` | 清除已完成/失败/取消的任务记录 |
| `GET` | `/api/library` | 本地资产库列表 |
| `GET` | `/api/library/{id}` | 本地资产详情（含文件与 MD5） |
| `GET` | `/api/library/{id}/cover` | 本地资产封面 |
| `GET` | `/api/library/{id}/raw/{*path}` | 读取资产原始文件（供预览与下载） |
| `POST` | `/api/library/{id}/open` | 在系统文件管理器中打开资产目录 |
| `DELETE` | `/api/library/{id}` | 删除本地资产目录与索引记录 |
| `POST` | `/api/library/verify` | 校验本地资产完整性 |
| `GET` | `/api/library/export` | 导出本地库清单 JSON |
| `GET` / `PATCH` | `/api/settings` | 读取 / 修改运行配置 |
| `POST` | `/api/system/open` | 打开 `library` / `data` / `home` 目录 |

创建下载任务示例：
```json
POST /api/downloads
{
  "provider": "polyhaven",
  "asset_id": "plywood",
  "resolution": "1k",
  "format": "jpg",
  "groups": ["diffuse", "nor_gl", "rough", "ao", "displacement"]
}
```

---

## 开发与测试

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
$env:TEMP = "D:\sgames\assets-all\.tmp"; $env:TMP = $env:TEMP

cargo test --lib        # 8 个单元测试：路径安全、文件名解析、目录筛选/排序/分页、MD5 等
cargo build --release
```

前端模块语法检查（可选，需 Node.js 18+）：
```powershell
Get-ChildItem web\assets\*.js | ForEach-Object {
  Get-Content $_.FullName -Raw -Encoding UTF8 | node --input-type=module --check
}
```

### 已验证的关键路径
- Poly Haven 目录真实同步：贴图 877、模型 522、合计 1,399 项，缓存 2 个 JSON 文件。
- 真实贴图下载：`rock_boulder_dry` 1K JPG 三通道（Diffuse / Normal GL / Roughness），流式 MD5 与大小校验通过并归档。
- 真实模型下载：`ArmChair_01` 1K glTF 文件包（`.gltf` + `.bin` + 3 张贴图），校验通过并归档；`/raw/` 正确解析相对资源引用。
- 真实浏览器（Chromium 1440×1000）交互与截图验证：发现页、搜索、分类、类型切换、资产抽屉配置联动、下载队列、本地资产库、PBR 材质球与 glTF 实时预览（含线框与重置视角）、完整性校验弹窗、来源站点页、设置页并发修改持久化。
- 内置浏览器（BUA）AX 快照验证通过；因 BUA 视口为 0×0 无法截图，视觉验收改用本机 Chromium 无头模式完成。

---

## 注意事项与许可

- **素材许可**：Poly Haven 素材采用 [CC0 1.0 公共领域许可](https://polyhaven.com/license)。请始终遵守各来源站点的使用条款与下载频率限制；接入第三方站点时请在 `ProviderInfo` 中如实标注许可信息。
- **网络访问**：仅目录同步/刷新、文件清单读取与下载任务会访问来源站点；已缓存目录与本地资产库可离线浏览与预览。
- **本地安全**：服务默认只监听 `127.0.0.1`，无鉴权，请勿直接暴露到公网；若修改 `--host` 请注意访问控制。
- **临时目录**：项目脚本会把 `TEMP/TMP` 指向 `./.tmp`，避免向 C 盘写入临时文件。
- **软件许可**：PolyForge 代码采用 MIT 许可；内置 Three.js 遵循其 MIT 许可（见 `web/vendor/three/LICENSE`）。