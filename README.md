# <img src="assets/icon.png" width="52" alt="PolyForge 图标"> PolyForge · PBR 贴图与 3D 资产工坊

> 本地优先（local-first）的多来源 PBR 贴图与 3D 模型采集、下载、归档与预览工作台。
> **Rust + Axum + SQLite + Three.js**，单个主服务可执行文件内嵌完整中文界面，已接入 **Poly Haven、ambientCG、Poly Pizza、Sketchfab、CGBookcase、TextureCan、ShareTextures、Kenney、Smithsonian 3D** 九个来源；同时提供 **CPUI 原生桌面版** `polyforge-desktop`，用 CPUI 外壳内嵌 WebView2 直接加载同一套 Web 工作台。

PolyForge 把「多来源逛素材站 → 挑选分辨率/格式/通道 → 断点续传或鉴权下载 → ZIP 自动解压 → MD5 校验 → 归档入库 → 本地实时预览」收拢到一条工具链里，也支持把**本地自有 PBR 贴图集**一键「添加贴图」入库（自动识别通道、推断标题/分辨率并生成封面）。所有数据、索引与素材都保存在本机；前端资源（包括 Three.js、OBJ/MTL 加载器）全部本地提供，不依赖任何 CDN。同时提供只读的 **REST 与 MCP 检索入口**，供豆包、大模型、Agent 或其他程序直接检索九站目录与本地资产库；外部调用方必须通过 `X-PolyForge-Caller` 请求头明确声明身份，每次调用都会写入本机调用记录。

---

## 界面预览

| 发现资源 · 多来源切换与检索 | 资产详情 · 精确配置下载 |
| --- | --- |
| ![发现资源](docs/screenshots/discover.png) | ![资产详情](docs/screenshots/asset-drawer.png) |
| **PBR 贴图材质球实时预览（ambientCG）** | **OBJ/MTL 模型实时预览（ambientCG）** |
| ![贴图预览](docs/screenshots/local-texture.png) | ![模型预览](docs/screenshots/local-model.png) |
| **下载队列 · 实时进度** | **本地资产库** |
| ![下载队列](docs/screenshots/downloads.png) | ![本地资产库](docs/screenshots/library.png) |
| **来源站点 · 九个已接入 Provider** | **设置 · 数据迁移、存储维护与来源凭证** |
| ![来源站点](docs/screenshots/providers.png) | ![设置](docs/screenshots/settings.png) |
| **外部接入 · MCP 与 REST 只读检索入口** | **调用方身份强制校验与外部调用记录** |
| ![外部接入](docs/screenshots/external.png) | 同一页面内提供调用方身份说明、MCP 配置复制、REST 端点与 curl 示例、实时检索测试，以及可筛选/清空、正在查看时自动刷新的外部调用记录 |

---

## 已接入来源

| 来源 | 类型 | 访问凭证 | 许可 | 分发与归档方式 |
| --- | --- | --- | --- | --- |
| **Poly Haven** | PBR 贴图 + 3D 模型 | 公开，无需密钥 | CC0 1.0 | 逐文件清单下载；原生 glTF / FBX / Blender / USD 等模型包 |
| **ambientCG** | PBR 贴图 + 3D 模型 | 公开 API v3，无需密钥 | CC0 1.0 | 整包 ZIP 下载并自动解压；模型包含 OBJ/MTL、贴图与工程文件 |
| **Poly Pizza** | 低模 3D 模型 | 免费 API Key（`x-auth-token`） | 逐模型 CC0 / CC-BY 3.0 | 单文件 GLB 下载，可直接本地实时预览 |
| **Sketchfab** | 社区 3D 模型 | 目录公开；下载需 API Token | 逐模型 CC 许可 | glTF ZIP（自动解压并实时预览）或 USDZ 原始包 |
| **CGBookcase** | PBR 贴图 | 公开，无需密钥 | CC0 1.0 | 通过 `/api/textures` 同步全量目录（582 张）；CDN ZIP（1K–8K，PNG 全通道），下载自动带 `Referer` 防盗链头 |
| **TextureCan** | PBR 贴图 | 公开，无需密钥（需浏览器 UA） | CC0 1.0 | 分页抓取目录（650 张）；ZIP 整包（JPG / PNG 混合通道），自动解压归档 |
| **ShareTextures** | PBR 贴图 + 3D 模型 | 公开，无需密钥 | CC0 1.0 | API 同步贴图 1,791 + 模型 387；贴图 ZIP 整包（PNG / JPG，1K–4K），模型提供 Blender / FBX 源文件直链与 1K–4K 贴图包 |
| **Kenney** | 游戏 3D 资源包 | 公开，无需密钥 | CC0 1.0 | 3D 分类 4 页共 50 个资源包；详情页动态换取签名下载地址，ZIP 自动解压（GLB / OBJ / FBX + 贴图 + License） |
| **Smithsonian 3D** | 博物馆 3D 模型 | 公开 API，无需密钥 | CC0 / Open Access | 3D API 分页聚合 366 个模型；standard 提供 GLB / glTF / OBJ / USDZ，source 为完整精度 OBJ / PLY 等大文件 |

> 各站点目录数量会随时间变化。当前实测目录：Poly Haven 877 张贴图 / 522 个模型；ambientCG 2,265 张贴图 / 34 个模型；Sketchfab 120 个可下载模型；CGBookcase 582 张贴图；TextureCan 650 张贴图；ShareTextures 1,791 张贴图 / 387 个模型；Kenney 50 个 3D 资源包；Smithsonian 366 个模型。Poly Pizza 目录与下载需要配置自己的 API Key。
> 另有 **3DTextures.me**（下载跳转 Google Drive，本机网络无法稳定访问）与 **Quaternius**（下载跳转 itch.io，本机连接被拒）暂未接入，待网络条件允许后可按同一 Provider 架构扩展。

---

## 功能特性

### 发现资源（多来源）
- 发现页顶部以**来源标签页**切换九个来源（Poly Haven / ambientCG / Poly Pizza / Sketchfab / CGBookcase / TextureCan / ShareTextures / Kenney / Smithsonian 3D），展示每个来源的许可、支持类型（贴图 / 模型）与凭证状态；需要凭证但未配置的来源会标注「待配置」并给出说明。
- **Poly Haven**：公开目录同步，支持关键词搜索、类型筛选、90 个本地化中文分类、热门 / 最新 / 名称排序。
- **ambientCG**：通过公开 API v3 拉取材质、贴花、图集、地形贴图与 3D 模型目录（每页 250 条、最多 4 页并发、失败自动重试）；分类与标签已本地化为中文（如 材质 / 木材 / 石材 / 金属 / 瓷砖 / 沥青…）。
- **Poly Pizza**：按 12 个分类拉取低模精选目录；未配置 API Key 时给出清晰的中文错误态与「前往设置填写」入口，缩略图由后端代理携带凭证加载。
- **Sketchfab**：匿名调用公开搜索 API，按点赞数拉取可下载模型；目录浏览无需 Token，下载时才需要配置 Token。
- **CGBookcase**：直接调用站点前端使用的 `/api/textures` 全量接口（当前 582 张，首屏 HTML 只有 50 张）；slug 与缩略图地址按站点前端规则生成，接口失败时回退 HTML 卡片解析。
- **TextureCan**：分页抓取 `/category/New/{page}`（650 张），详情页解析 ZIP 直链；请求统一携带浏览器 UA 以通过站点安全策略。
- **ShareTextures**：通过公开 API 分页抓取贴图 1,791 / 模型 387；详情页 `__NEXT_DATA__` 解析下载链接并优先直链。
- **Kenney**：抓取 3D 分类 4 页 50 个资源包；下载时实时调用 `download-link/{hex}` 换取带时效签名 URL，不硬编码临时令牌。
- **Smithsonian 3D**：通过公开 3D API 聚合 366 个模型（4 页 × 1000 行），按 `standard` / `source` 分组整理 GLB、glTF、OBJ、USDZ 等格式。
- 目录缓存在内存与磁盘（`data/cache/catalog_<provider>_{textures,models}.json`），超过缓存时长自动刷新，也可在顶部「刷新目录」或设置页手动刷新当前 / 全部来源；来源暂不可用时回退到离线缓存并提示。
- 卡片展示缩略图、类型、最高分辨率、本地是否已有、下载量 / 点赞 / 浏览量与作者；不同来源按各自字段展示，不伪造缺失数据。

### 精确配置下载
- **PBR 贴图（Poly Haven / ambientCG / CGBookcase / TextureCan / ShareTextures）**：
  - 选择分辨率（1K / 2K / 4K / 8K / 16K 等，按资产实际可用项）与文件格式（各来源实际提供的格式，如 JPG / PNG）；
  - 选择贴图通道（漫反射 Diffuse、OpenGL/DirectX 法线、粗糙度 Roughness、AO、Displacement、Metalness、ARM 打包等）；
  - 打开资产详情时**默认选中 4K · PNG 并勾选全部可用通道**（若该资产缺少 4K 或 PNG 会按可用项自动回退）；ambientCG、CGBookcase、TextureCan、ShareTextures 以整包 ZIP 分发，因此勾选唯一可用项「完整贴图包 · 全部通道（ZIP）」。
  - 提供「推荐组合 / 全选」快捷操作，实时估算下载体积与文件数。
- **3D 模型**：按来源展示模型格式与文件清单。Poly Haven 提供 glTF 2.0（推荐）/ FBX / Blender / USD；ambientCG 提供 `SQ / HQ / LQ × PNG / JPG` 组合的整包 ZIP；Poly Pizza 为单文件 GLB；Sketchfab 为 glTF（推荐）或 USDZ 原始下载包；ShareTextures 为 Blender / FBX 源文件与 1K–4K 贴图包；Kenney 为多格式资源 ZIP；Smithsonian 默认选中 `standard` 的 GLB（也可选 glTF / OBJ / USDZ，或完整精度 source 大文件）。
- 实时估算下载体积与文件数，并提示本地已有同版本会走原子替换；提交前即可看到最终落盘目录，提交后任务进入后台队列。
- 未配置凭证的来源（Poly Pizza / Sketchfab 下载）会在抽屉内显示黄色提示与「前往设置」按钮，不会静默失败。

### 下载引擎与 ZIP 解压
- 持久化下载队列（SQLite），支持并发上限动态调整（界面 1–4，`config.json` 允许 1–6）。
- 基于 HTTP **Range 断点续传**、失败自动重试、流式 **MD5** 校验、文件大小校验。
- 实时进度、速度、当前文件、已完成文件数；支持取消、失败重试、清理已结束记录；应用重启时会把未完成任务安全标记为中断。
- **安全 ZIP 解压**（ambientCG、Sketchfab glTF、CGBookcase、TextureCan、ShareTextures、Kenney、Smithsonian ZIP）：先下载到 `.part` 并校验 MD5，再在暂存目录内解压；拒绝 `..` / 绝对路径等 zip-slip 路径，过滤隐藏文件与 `__MACOSX`，按扩展名保留模型 / 贴图 / 工程文件，成功提交后删除临时压缩包。
- **归档通道自动识别**：按文件名推断贴图通道分组（`diffuse / nor_gl / nor_dx / ao / rough / metal / displacement / emissive / alpha / spec / bump / preview / gltf / obj / fbx / blend / usd / mtl / source`），本地库据此选择 PBR 预览贴图与文件标签。
- **来源凭证与请求头注入**：Poly Pizza 的目录请求、缩略图代理与下载任务统一注入 `x-auth-token`；Sketchfab 在请求下载链接时使用 `Authorization: Token <token>`（由 API 返回临时下载地址，不落入日志）；CGBookcase CDN 下载自动附带 `Referer: https://www.cgbookcase.com/` 防盗链头（SQLite `job_files.referer` 持久化，重启可恢复）。

### 原子归档与本地资产库
- 下载完成后在 `library/.staging/` 完成校验与解压，再原子提交到正式目录，避免半成品污染资产库。
- 统一目录规范与离线元数据：
  ```
  library/<provider>/<textures|models>/<asset_id>/<resolution>_<format>/
  ├─ <原始贴图 / 模型及依赖文件 / 解压后的完整包>
  ├─ cover.<webp|jpg|png>
  └─ polyforge.asset.json
  ```
  例如 `library/ambientcg/models/3DApple001/1k_sq_png/` 下包含 `*.obj`、`*.mtl`、`*.blend`、`*.usdc`、`*_Color.png`、`*_NormalGL.png`、`*_NormalDX.png`、`*_AmbientOcclusion.png` 与预览图。
- SQLite 登记资产索引（`data/polyforge.db`），支持搜索、来源 / 类型筛选、排序（最近下载 / 名称 / 占用空间）、导出 JSON 清单、打开所在文件夹、删除资产（带确认）。
- 完整性校验：逐个检查本地目录、文件是否存在、大小是否与索引一致，输出校验报告。
- 文件明细表展示相对路径、通道 / 格式、大小与 MD5；本地资产详情展示来源站点、许可、实际作者、点赞 / 浏览 / 下载量等元信息。

### 添加本地贴图（自有 PBR 贴图集）
- 本地资产库工具栏「**添加贴图**」打开导入弹窗：可一次多选同一套贴图的各个通道（单次最多 256 个文件；支持 PNG / JPG / WebP / TGA / BMP / TIF / EXR / HDR；单文件 ≤ 512 MB、总计 ≤ 4 GB），选中后实时列出文件清单与识别到的通道类型。
- **标题自动推断**：名称留空时去掉通道与分辨率后缀生成可读标题（如 `Brick_Wall_006_4K_Diffuse.png` → `Brick Wall 006`），也可手动填写（最多 120 字）。
- **通道自动识别**：按文件名关键词归入 PBR 通道——`BaseColor / Albedo / Diffuse`、`NormalGL`、`NormalDX`、`Roughness`、`AO / AmbientOcclusion`、`Metalness / Metallic`、`ARM / ORM`（打包）、`Displacement / Height / Bump`、`Emissive`、`Alpha / Opacity`、`Specular`、`Preview`；与下载归档共用同一套通道分组键，可直接用于材质球预览。
- **入库流程**：文件先进入 `library/.staging/upload-<uuid>/` 暂存并流式限制体积 → 计算 MD5 → 优先以漫反射图生成 512px 封面并推断分辨率（可解码为常见格式时输出如 `2k` / `4096x4096`，仅 EXR/HDR 等无法解码时记为 `original` 且不生成封面）→ 原子提交到 `library/manual/textures/<slug>-<suffix>/` 并写入 SQLite；原始文件不会被修改或删除。
- 导入资产标记为 `provider=manual`、`categories=["手动添加"]`、`license="本地素材 / 用户自有"`，可像下载的资产一样搜索、PBR 材质球预览、完整性校验、导出清单、外部检索与数据迁移。导入成功后自动刷新列表并打开详情抽屉。
- 同一能力也暴露为 `POST /api/library/import-texture`（`multipart/form-data`：可重复的 `files` 字段 + 可选 `title`），本机脚本或其他程序可直接调用。

### 本地实时预览（Three.js 0.170，本地内置）
- **PBR 贴图材质球**：支持 Diffuse（sRGB）、Normal（优先 OpenGL，自动回退 DirectX）、Roughness、Metalness、AO、ARM 打包与 Displacement，重复平铺 2×2；ambientCG 解压包可直接按文件名映射到对应通道。
- **3D 模型**：
  - glTF / GLB：使用 `GLTFLoader` 读取 `/raw/...` 下的 glTF 与相对引用的 `.bin` / 贴图（Poly Haven、Poly Pizza）；
  - OBJ / MTL：使用本地 `OBJLoader` + `MTLLoader`，自动查找同目录 `.mtl` 与贴图，并把 MTL 材质转换为 `MeshStandardMaterial`（Diffuse、NormalGL/DX、Roughness、Metalness、AO、Emissive、Alpha），ambientCG 模型可直接实时预览；
  - `RoomEnvironment` 环境光 + 三点补光 + `OrbitControls`，支持自动旋转、线框模式、重置视角；不能预览的格式（如 USDZ）回退为静态封面并说明原因。
- 本地贴图 / 模型抽屉展示概览、可预览贴图通道缩略图、文件清单与大小。

### 数据迁移（在线迁移目录 / 跨设备迁移包）
- **迁移资产库位置（无需重启）**：在「设置 → 数据迁移」填写目标目录，系统要求目标为空目录或尚未创建，且不能与当前资产库相同、互相嵌套或指向主目录 / 数据目录；会先完整复制文件并校验每个索引记录的文件存在与大小一致，再原子写入 `config.json` 的 `library_dir`、切换运行时资产库路径并清理旧目录（旧目录与主目录 / 数据目录存在包含关系时保留并给出警告）。旧目录清理失败会在结果中给出提示，新目录与索引已经生效。
- **导出迁移包（ZIP）**：校验本地资产完整性后生成迁移包，包含 `manifest.json`（格式 `polyforge-migration`、版本、导出时间、资产/文件/字节统计、是否含凭证）、`library-index.json`（SQLite 本地库记录）、`config.json`（来源与运行配置）以及 `library/<dest_rel>/...` 下的全部资产文件（封面、`polyforge.asset.json`、模型与贴图）。默认**不包含**来源凭证；勾选选项后才会把 Poly Pizza API Key / Sketchfab Token 写入包内配置。导出包保存在 `<data>/exports/` 并自动下载（仅保留最新一份导出包）。
- **导入迁移包（ZIP）**：流式上传并写入 `<data>/migration/`（单包上限 32 GiB），校验 `manifest.json` 格式与版本、索引字段及所有 ZIP 条目路径：仅允许 `manifest.json` / `library-index.json` / `config.json` 与索引已声明的 `library/<dest_rel>/...`，拒绝绝对路径、`..`、隐藏目录 / 文件（如 `.staging`）等 zip-slip 条目；解压到 `library/.staging/import-<uuid>/` 并限制解压总量，逐资产校验文件存在与大小一致后再提交。
- **冲突策略与回滚**：`skip`（默认）跳过索引已存在或目标目录已存在的资产；`overwrite` 会先把旧资产目录移动到暂存备份，替换成功并写入 SQLite 后删除备份，提交或写索引失败时自动删除新目录并恢复备份。单个资产失败会记录到 `failures`，不会中断其他资产导入。若包内包含凭证且用户勾选恢复，会把非空凭证写回本机配置。
- **并发互斥**：迁移（在线迁移 / 导出 / 导入）与新建、重试下载任务共用同一把异步互斥锁；存在进行中的下载任务时，迁移接口返回 `409 Conflict` 并提示先等待完成或取消。

### 外部程序检索接入（MCP + REST 只读入口）
- **MCP 单端点（推荐给豆包 / 大模型 / Agent）**：`POST /mcp` 实现 Streamable HTTP（无状态 JSON-RPC 2.0），支持 `initialize`、`ping`、`notifications/initialized`（202）、`tools/list`、`tools/call`；协商协议版本 `2024-11-05`、`2025-03-26`、`2025-06-18`、`2025-11-25`。`GET /mcp` 返回 405（不开启独立 SSE 流），`DELETE /mcp` 返回 204。工具返回值同时提供 `content[0].text`（紧凑 JSON）与 `structuredContent`，兼容新旧 MCP 客户端。
- **调用方身份必填（所有外部 REST 与 MCP 请求）**：必须携带 `X-PolyForge-Caller` 请求头明确声明调用方是谁，值为 ASCII 名称（1–64 个字符，可含字母、数字、空格及 `_ - . / : @ + ( ) [ ]`，且至少包含一个字母或数字，例如 `doubao`、`claude-code`、`my-script`）。缺失、空白、纯符号、含非法字符或超长时：REST 返回 HTTP 400 与 `{ "error": "...", "code": "caller_identity_required", "header": "X-PolyForge-Caller" }`；`/mcp` 返回 HTTP 400 与 JSON-RPC 错误 `-32600`；`OPTIONS` CORS 预检豁免（并在 `Access-Control-Allow-Headers` 中放行 `X-PolyForge-Caller`）。内嵌工作台访问外部端点时统一声明为 `polyforge-workbench`。
- **外部调用记录（SQLite `external_calls`）**：每次外部 REST 与 MCP 调用——含身份缺失被拒的请求、MCP JSON-RPC 通知、`initialize` / `tools/list` / `tools/call`——都会在响应返回前写入记录：调用方、通道（`rest` / `mcp`）、方法、路径、操作（如「检索」「素材详情」`mcp.tools/call · search_assets`）、查询串、HTTP 状态码、成功/失败、耗时毫秒、结果数量（检索 `total`、文件/来源数等）、客户端 User-Agent 与错误摘要；身份缺失记为「（未声明调用方）」。JSON-RPC 错误与 MCP 工具 `isError: true` 即使 HTTP 200 也记为失败。记录写入失败只输出日志、不阻断业务响应；自动保留最近 5,000 条并清理更早记录。每次写入或清空记录都会推进内存中的 `revision` 并通过 SSE 推送给工作台；用户正在查看「外部调用记录」卡片时新调用会自动刷新列表，卡片不在视口、标签页隐藏或离开外部接入页时不建立 SSE 连接，回到可视区域后按最新 `revision` 自动补齐。
- **调用记录管理接口（仅工作台同源访问）**：`GET /api/external/calls?limit=100&transport=rest|mcp&caller=<name>` 返回 `{ calls, stats{total, ok, failed, rest_calls, mcp_calls, caller_count, callers[{caller,count,last_ts}]}, limit, retention, revision }`；`DELETE /api/external/calls` 返回 `{ ok: true, deleted }` 清空记录；`GET /api/external/calls/stream` 为同源 SSE 实时通道（连接时先发送当前 `{ revision }`，之后每次调用落库或清空推送一次），无 CORS、无需身份头。以上接口与下载/删除/设置/迁移接口一样只供内嵌工作台使用。
- **6 个只读 MCP 工具**：
  - `search_assets`：统一检索在线目录（9 个来源）与本地资产库，支持关键词、来源、类型、分类、范围、分页与 `refresh`；
  - `search_library`：只检索已下载的本地资产；
  - `get_asset`：在线素材元数据 + 本地已有副本列表；
  - `get_asset_files`：素材可用的分辨率 / 文件分组 / 格式 / 文件大小（不创建下载）；
  - `get_library_asset`：本地资产绝对路径、文件清单、MD5 与完整元数据；
  - `list_providers`：来源列表、许可、凭证状态、目录缓存与本地资产数量。
- **统一检索接口 `GET / POST /api/search`**：参数 `q`（POST 可用 `query`）、`scope=all|catalog|library`、`provider`（支持逗号分隔多个来源）、`kind=all|texture|model`、`category`、`limit`（1–100，默认 20）、`page`、`refresh`。跨来源聚合后按关键词 AND 匹配评分（名称精确/前缀/分词命中 > 标签/分类 > 描述，同分本地已有优先），返回 `total / returned / counts{catalog,library} / stale / warnings` 与精简结果列表。
- **检索性能与缓存策略**：默认只读取内存 / 磁盘目录缓存，不访问来源站点；`scope=all/catalog` 且未指定单个来源时，无缓存的来源会被列入 `warnings` 并提示刷新。仅当显式指定单个来源且该来源尚无缓存，或传入 `refresh=true` 时才会实时拉取目录（`refresh=true` 会并发请求所选来源）。
- **结果字段**：统一返回 `source`（`catalog` / `library`）、`id`、`provider`、`asset_id`、`kind`、`name`、`description`、`authors`、`categories`、`tags`、`in_library`；在线目录命中带 `library_ids`、`detail_url`（`/api/assets/{provider}/{asset_id}`）与 `files_url`；本地命中带 `library_id`、`resolution`、`format`、`size_bytes`、`file_count`、`dir_path`、`exists` 与 `/api/local-assets/{id}` 详情入口。
- **只读详情接口**：`GET /api/assets/{provider}/{asset_id}`（在线素材 + 本地副本）、`GET /api/assets/{provider}/{asset_id}/files?kind=texture|model`（文件清单）、`GET /api/local-assets/{id}`（本地资产详情）、`GET /api/providers`、`GET /api/external/manifest`（能力清单、base_url、`caller_identity` 身份要求、`call_log` 调用记录说明、带 `headers` 的 MCP 配置示例与全部工具名）。
- **CORS 与只读边界**：上述只读接口与 `/mcp` 统一带 `Access-Control-Allow-Origin: *`、允许头包含 `X-PolyForge-Caller` 与预检响应（204），浏览器端外部程序也可调用；下载、删除、设置、迁移与调用记录管理接口不带 CORS，仍只供内嵌工作台同源访问。只读外部路由不会创建下载任务或修改资产库。
- **工作台「外部接入」页**：展示调用方身份说明与可复制示例、MCP 地址与带 `headers` 的一键复制客户端配置 JSON、6 个工具说明、REST 端点与带 `X-PolyForge-Caller` 的 curl 示例、在线检索测试（以 `polyforge-workbench` 身份实时调用 `/api/search`，并自动刷新调用记录）、外部调用记录卡片（总调用 / 成功 / 失败 / 调用方 / REST 与 MCP 统计，通道与调用方筛选，刷新、清空确认、请求与错误明细；卡片进入视口时显示「实时刷新中」并在有新调用时自动刷新，滚出视口或切换页面自动暂停）以及只读边界与访问安全说明。
- **安全提示**：服务默认仅监听 `127.0.0.1`，本机豆包、桌面应用与脚本可直接访问；云端正向调用需要网络可达。`X-PolyForge-Caller` 是调用方自报身份而非鉴权令牌，用于明确“谁在调用”并留痕，不替代访问控制。若使用 `--host 0.0.0.0`，内嵌管理接口也会随监听地址暴露，请通过反向代理限制访问来源并增加鉴权，不要直接将管理端口暴露公网。

### 来源站点与可扩展架构
- 统一 `AssetProvider` trait 隔离不同来源，目录缓存、下载队列、SQLite 索引、本地预览与工作台页面全部与来源无关。
- 「来源站点」页动态展示九个已接入 Provider 的状态徽章、许可、类型数、访问凭证、素材许可、能力清单与官网链接；下方保留统一采集管线五步流程、「更多来源持续扩展中」扩展卡与 `AssetProvider` 契约代码片段。
- 侧边栏实时展示「9 个来源已接入 · N 个凭证就绪」。
- 新增来源只需实现一个 Provider 并注册到 `ProviderRegistry`，无需改动目录、下载、归档与预览层。

---

## 快速开始

### 环境要求
- **Rust** stable（edition 2021），推荐通过 [rustup](https://rustup.rs) 安装。
- Windows 10/11（已验证）、Linux、macOS 均可编译运行；Windows 构建嵌入 exe 图标需要 Windows SDK 的 `rc.exe`（Visual Studio Build Tools / Windows SDK 自带，`winresource` 会自动定位），非 Windows 平台 `build.rs` 自动跳过图标资源步骤。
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
默认启动后访问 **http://127.0.0.1:8787**。首次打开会后台同步各来源目录（需凭证的来源在配置凭证后同步），并在「发现资源」页展示。

### 桌面版（CPUI 外壳 + 内嵌 Web 工作台）
- 桌面版 `polyforge-desktop` 由可选的 `desktop` feature 构建（默认关闭，不影响纯浏览器 / 主服务构建），启动脚本：
```powershell
# PowerShell 7
.\start-desktop.ps1

# 或 CMD（无控制台窗口）
start-desktop.bat
```
手动编译与运行：
```powershell
cargo build --release --features desktop --bin polyforge-desktop
.\target\release\polyforge-desktop.exe --home D:\sgames\assets-all
```
- **结构**：桌面进程内启动同一套 Axum 本地服务（默认 `127.0.0.1:8787`，端口被占用时自动回退到随机空闲端口），等待端口可连接后，用 **CPUI 0.4.3** 绘制 52px 原生顶栏、用 **wry 0.58 / WebView2** 创建子窗口加载 `http://127.0.0.1:<port>/`。窗口默认 1480×940、最小 1100×720，深色主题 + 琥珀强调色（`#F2A93B`）、中文 locale。
- **CPUI 顶栏**：Logo 与「PolyForge」标题、`CPUI 桌面版` / `内嵌 Web 工作台` 徽章、连接状态徽章（「网页工作台已连接」/「内嵌网页视图不可用」），以及「后退」「刷新」「在浏览器打开」「数据目录」「网页目录」按钮；WebView 尺寸与位置随窗口大小自动同步。
- **全部业务页面直接复用 Web 工作台**：发现资源、下载任务、本地资产库、添加贴图弹窗、来源站点、外部接入、设置与数据迁移都是同一套页面与接口；桌面版运行期间，同一端口也照常提供外部 MCP/REST 检索入口。
- **容错与边界**：WebView2 创建失败时显示中文引导页（错误详情、WebView2 Runtime 安装提示、「在浏览器打开工作台」「重试内嵌视图」「打开数据目录」按钮）；站外链接用系统默认浏览器打开；WebView2 用户数据独立保存在 `<home>/data/webview`，不污染 exe 目录、避免多实例争用默认 profile；Release 构建使用 Windows GUI 子系统（不弹出黑色控制台窗口），启动失败弹出原生中文错误消息框；Windows 10/11 需已安装 WebView2 Runtime（Win11 通常已内置）。
- **主目录自动解析**：`--home` > 环境变量 `POLYFORGE_HOME` > 当前目录向上查找含 `Cargo.toml` 与 `web/` 的项目根 > 可执行文件目录向上查找项目根 > 可执行文件所在目录。因此从 `target\release` 双击或经快捷方式启动时，也会自动使用项目根目录的 `config.json` / `data/` / `library/`。
- **品牌图标**：`assets/icon.svg` 为矢量源稿（深石墨圆角底 + 琥珀色等距 PBR 立方体与锻造星芒），`assets/icon-512.png` / `assets/icon.png` 为窗口与文档图标，`assets/icon.ico` 包含 16 / 20 / 24 / 32 / 40 / 48 / 64 / 128 / 256 九档尺寸；`build.rs` 通过 `winresource` 在编译期把 `icon.ico` 与产品名、文件描述等版本信息写入 Windows 可执行文件资源（`polyforge.exe` 与 `polyforge-desktop.exe` 均生效）；CPUI 窗口读取 `icon.png` 作为标题栏 / 任务栏图标，Web 工作台 `favicon.svg` 使用同一套设计，因此任务栏、Explorer、快捷方式与浏览器标签页展示统一品牌标识。
- 桌面版可选参数：`--home <DIR>`、`--host <HOST>`（默认 `127.0.0.1`）、`--port <PORT>`（默认 `8787`，`0` 表示随机端口）。

### 来源账号与 API 凭证
- **Poly Pizza**：在 [poly.pizza/settings/api](https://poly.pizza/settings/api) 创建免费 App 获取 API Key，粘贴到「设置 → 来源账号与 API 凭证」，或设置环境变量 `POLY_PIZZA_API_KEY`。
- **Sketchfab**：在 [sketchfab.com/settings/password](https://sketchfab.com/settings/password) 复制 API Token，粘贴到「设置 → 来源账号与 API 凭证」，或设置环境变量 `SKETCHFAB_API_TOKEN`（兼容 `SKETCHFAB_TOKEN`）。
- 凭证只保存在本机 `config.json`，设置接口 **不会回显明文**（仅返回是否已配置）；清除后回退到环境变量（若设置了）。凭证保存 / 清除后立即生效，无需重启。

### 命令行参数与环境变量

| 参数 / 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `--home <DIR>` | 当前项目根目录 / 可执行文件目录 | PolyForge 主目录：`config.json`、`data/`、默认 `library/` 都在这里 |
| `--host <HOST>` | `127.0.0.1` | 监听地址 |
| `--port <PORT>` | `8787` | 监听端口 |
| `--no-open` | 关闭 | 启动后不自动打开浏览器 |
| `POLYFORGE_HOME` | — | 未传 `--home` 时的主目录环境变量 |
| `RUST_LOG` | `polyforge=info` | 日志过滤级别，如 `polyforge=debug` |
| `POLY_PIZZA_API_KEY` | — | Poly Pizza API Key；`config.json` 中未配置时使用 |
| `SKETCHFAB_API_TOKEN` / `SKETCHFAB_TOKEN` | — | Sketchfab API Token；`config.json` 中未配置时使用 |

### 配置文件 `config.json`
首次启动自动生成，也可在「设置」页在线修改并立即生效：

```json
{
  "max_concurrent_downloads": 2,
  "catalog_cache_hours": 6,
  "library_dir": null,
  "auto_open_browser": true,
  "poly_pizza_api_key": null,
  "sketchfab_api_token": null
}
```

| 字段 | 说明 |
| --- | --- |
| `max_concurrent_downloads` | 同时运行的下载任务数（1–6，界面提供 1–4 快捷调整） |
| `catalog_cache_hours` | 目录缓存有效时长（小时），过期后自动刷新 |
| `library_dir` | 可选；自定义资产库目录（相对路径按主目录解析），默认 `<home>/library`；可在「设置 → 数据迁移 → 迁移资产库位置」在线迁移并立即生效，无需重启 |
| `auto_open_browser` | 启动后是否自动打开默认浏览器 |
| `poly_pizza_api_key` | 可选；Poly Pizza API Key（明文保存在本机配置中） |
| `sketchfab_api_token` | 可选；Sketchfab API Token（明文保存在本机配置中） |

---

## 目录结构

```text
assets-all/
├─ Cargo.toml / Cargo.lock
├─ README.md
├─ start.ps1 / start.bat          # 一键启动浏览器工作台（主服务）
├─ start-desktop.ps1 / .bat       # 一键启动桌面版（CPUI 外壳 + 内嵌 WebView2）
├─ build.rs                       # 编译期写入 Windows 图标资源与产品版本信息（winresource）
├─ assets/                        # 品牌图标：icon.svg 源稿、icon.png / icon-*.png、icon.ico（16–256px 九档）
├─ config.json                    # 运行时生成（含本地凭证，不入库）
├─ src/
│  ├─ main.rs                     # CLI 解析、日志、启动 Axum 与浏览器
│  ├─ lib.rs                      # 模块导出
│  ├─ bin/polyforge_desktop/
│  │  ├─ main.rs                  # 桌面入口：解析主目录/端口、启动内嵌服务、CPUI 窗口与主题、错误弹窗
│  │  └─ shell.rs                 # CPUI 顶栏 + wry WebView2 子窗口、失败引导页、外链/目录打开、应用图标
│  ├─ api.rs                      # REST API、外部只读路由、外部守卫（身份校验 + 调用记录）、CORS、能力清单、图片代理、应用装配
│  ├─ external_calls.rs           # 外部调用方身份解析/校验、调用记录模型与统计、日志文本清洗
│  ├─ import.rs                   # 添加本地贴图：暂存、通道/标题/分辨率推断、封面生成、原子入库
│  ├─ search.rs                   # 外部统一检索：跨来源聚合、评分排序、本地库注释、详情/文件清单辅助
│  ├─ mcp.rs                      # MCP Streamable HTTP 服务：initialize / tools/list / tools/call 与 6 个只读工具
│  ├─ config.rs                   # 配置、环境变量凭证与目录解析
│  ├─ models.rs                   # 统一资产/文件清单/任务/库模型（含 ZIP 归档与鉴权字段）
│  ├─ providers/
│  │  ├─ mod.rs                   # AssetProvider trait、ProviderRegistry、固定展示顺序
│  │  ├─ polyhaven.rs             # Poly Haven 适配器
│  │  ├─ ambientcg.rs             # ambientCG v3 适配器（分页并发、重试、ZIP 下载）
│  │  ├─ polypizza.rs             # Poly Pizza v1.1 适配器（API Key、GLB 下载）
│  │  ├─ sketchfab.rs             # Sketchfab v3 适配器（公开目录、Token 换下载链接）
│  │  ├─ cgbookcase.rs            # CGBookcase 全量 API 目录、CDN ZIP（Referer 防盗链）
│  │  ├─ texturecan.rs            # TextureCan 分页目录与 ZIP 整包
│  │  ├─ sharetextures.rs         # ShareTextures 贴图 + 模型 API 与详情解析
│  │  ├─ kenney.rs                # Kenney 3D 资源包与动态签名下载
│  │  └─ smithsonian.rs           # Smithsonian 3D API 目录与标准/完整精度文件
│  ├─ catalog.rs                  # 目录缓存、搜索、筛选、排序、分面统计、按来源刷新
│  ├─ downloads.rs                # 下载队列、并发闸门、Range 续传、重试、MD5、ZIP 安全解压、归档
│  ├─ library.rs                  # 本地库视图、文件列目录、封面与原始文件访问
│  ├─ migration.rs                # 数据迁移：在线迁移资产库、导出/导入 ZIP 迁移包、校验与回滚
│  ├─ db.rs                       # SQLite 持久化（任务、任务文件归档/鉴权列、本地资产索引、外部调用记录 external_calls）
│  └─ error.rs                    # 统一 API 错误
├─ web/
│  ├─ index.html                  # 工作台骨架 + importmap + favicon 引用
│  ├─ assets/
│  │  ├─ favicon.svg              # 与桌面端一致的品牌图标（矢量）
│  │  ├─ app.css                  # 深色石墨 + 琥珀/青色主题、来源标签、凭证卡片、响应式样式
│  │  ├─ app.js                   # 状态、hash 路由、轮询、抽屉/弹窗、全局搜索、来源状态
│  │  ├─ api.js / ui.js           # API 封装与通用 UI 工具
│  │  ├─ discover.js              # 多来源发现页、来源标签、资产抽屉、按来源下载配置
│  │  ├─ downloads.js             # 下载队列页
│  │  ├─ library.js               # 本地资产库、详情抽屉、通道识别、校验
│  │  ├─ viewer.js                # Three.js PBR 材质球、glTF/GLB 与 OBJ/MTL 预览
│  │  ├─ providers.js             # 来源站点页（动态 Provider 卡片、管线、扩展契约）
│  │  ├─ external.js              # 外部接入页（调用方身份、MCP 配置、REST 端点、在线检索测试、外部调用记录、查看时实时自动刷新、安全边界）
│  │  └─ settings.js              # 设置页（存储/缓存/数据迁移/维护/来源凭证）
│  └─ vendor/three/               # three@0.170.0 本地文件（含 GLTFLoader、OBJLoader、MTLLoader 等）
├─ docs/screenshots/              # 界面截图
├─ data/                          # 运行时生成：SQLite、目录缓存、导出包与上传暂存
│  ├─ polyforge.db
│  ├─ cache/catalog_<provider>_{textures,models}.json
│  ├─ exports/polyforge-migration-<unix>.zip
│  ├─ migration/                  # 迁移包导入上传暂存（导入结束自动清理）
│  └─ webview/                    # 桌面版 WebView2 用户数据目录
├─ library/                       # 运行时生成：已归档资产
│  └─ <provider>/<textures|models>/<asset_id>/<resolution>_<format>/
└─ .tmp/                          # 本地日志、临时文件、测试产物（已 gitignore）
```

> 前端通过 `rust-embed` 在**编译期**嵌入 `web/`。修改 `web/` 下任何文件后，需要重新执行 `cargo build --release` 并重启服务才会生效。

---

## 架构总览

```text
外部程序（豆包 / 大模型 / Agent / 脚本）
   │  MCP：POST /mcp  ·  REST：GET/POST /api/search、详情、文件清单（只读，CORS）
   │  必带请求头 X-PolyForge-Caller 声明调用方身份（OPTIONS 预检除外）
   ▼
external_guard（校验调用方身份 → 记录调用方/操作/状态/耗时/结果数 → 写入 external_calls）
   │
┌──────────────────────────────────────────────────────────────────┐
│ 桌面版 polyforge-desktop（CPUI 原生顶栏 + wry WebView2 子窗口）    │
│ 或默认浏览器 ──► Web 工作台（中文界面，原生 ES Modules + Three.js） │
│ 发现资源 │ 下载任务 │ 本地资产库（含 添加贴图）│ 来源站点 │ 外部接入（含调用记录）│ 设置 │
└───────────────────────────┬──────────────────────────────────────┘
                            │ REST /api/*（同源，本地 127.0.0.1）
┌───────────────────────────▼──────────────────────────────────────┐
│                     Axum 本地服务（Rust）                          │
│                                                                  │
│  SearchService / MCP（search.rs、mcp.rs）── 只读，读取缓存与本地库 │
│  Import（import.rs）── 本地贴图集暂存 / 通道识别 / 封面 / 原子入库 │
│  CatalogService ──► ProviderRegistry ──► AssetProvider trait      │
│       │                    │                  │                   │
│       │                    │                  ├─ PolyHavenProvider │
│       │                    │                  ├─ AmbientCgProvider │
│       │                    │                  ├─ PolyPizzaProvider │
│       │                    │                  ├─ SketchfabProvider  │
│       │                    │                  ├─ CgBookcaseProvider │
│       │                    │                  ├─ TextureCanProvider│
│       │                    │                  ├─ ShareTexturesProvider
│       │                    │                  ├─ KenneyProvider     │
│       │                    │                  └─ SmithsonianProvider
│       ▼                    ▼                                      │
│  目录内存+磁盘缓存      DownloadManager                             │
│                       （并发闸门 / 队列 / Range 续传 /             │
│                        重试 / 流式 MD5 / 鉴权头 / ZIP 解压 / 取消） │
│                            │                                     │
│                            ▼                                     │
│                      Library（.staging 原子提交）                  │
│                            │                                     │
│                            ▼                                     │
│              SQLite（polyforge.db） + 本地文件系统                 │
└──────────────────────────────────────────────────────────────────┘
```

**下载归档流程**：`POST /api/downloads` 创建任务 → 入队等待并发槽位 → 在 `library/.staging/<job_id>/` 下载（逐文件 Range 续传或单包 ZIP，必要时注入来源鉴权头）并流式 MD5 → 失败自动重试 → 校验大小与 MD5 → 如声明了归档计划则安全解压并识别通道 → 生成 `cover.*` 与 `polyforge.asset.json` → 原子移动/替换到正式资产目录 → 写入 SQLite 本地库 → 前端轮询到 `completed` 后刷新概览与本地库。

**添加本地贴图流程**：工作台弹窗多选文件 → `POST /api/library/import-texture`（`multipart/form-data`）把文件流式写入 `library/.staging/upload-<uuid>/` 并限制数量与体积 → 按文件名识别通道、推断标题 → 计算 MD5 → 优先以漫反射图解码尺寸并生成 512px `cover.png` → 原子移动到 `library/manual/textures/<slug>-<suffix>/` → 写入 SQLite 本地资产索引与 `polyforge.asset.json` → 返回 `LocalAssetDetail`，前端刷新并打开详情抽屉。

**外部检索流程**：外部程序携带 `X-PolyForge-Caller` 调用 `POST /mcp`（`tools/call`）或 `GET/POST /api/search` → `external_guard` 校验调用方身份（缺失/非法返回 400 并记录为未声明调用方），把调用开始时间、调用方、UA 与操作标签带入请求 → `search.rs` 将关键词做 AND 分词评分，合并 9 个来源的目录缓存（在线）与 SQLite 本地库（本地） → 本地已有资产优先并标注 `in_library` / `library_ids` → 按需调用 `GET /api/assets/{provider}/{asset_id}`、`GET /api/assets/{provider}/{asset_id}/files` 或 `GET /api/local-assets/{id}` 获取文件清单与本地路径 → handler 通过响应扩展附上操作名、结果数量或软错误 → 守卫从响应扩展读取元数据，连同 HTTP 状态码与耗时写入 SQLite `external_calls` 表（成功后推进调用记录 `revision`，经 `/api/external/calls/stream` SSE 通知正在查看调用记录的工作台自动刷新），再返回响应（写入失败不影响响应）。整条链路只读，不创建下载任务、不修改本地库。

---

## 扩展新的来源站点

新增站点只需三步：

1. 在 `src/providers/` 下新建模块（例如 `opengameart.rs`），实现 `AssetProvider`：

```rust
use async_trait::async_trait;
use anyhow::Result;
use crate::models::*;
use crate::providers::AssetProvider;

pub struct OpenGameArtProvider { /* HTTP client、凭证等 */ }

#[async_trait]
impl AssetProvider for OpenGameArtProvider {
    fn info(&self) -> ProviderInfo { /* id/name/description/license/homepage/kinds/features/auth */ }

    async fn fetch_catalog(&self, kind: AssetKind) -> Result<Vec<AssetSummary>> { /* 抓取并映射为标准资产摘要 */ }

    async fn fetch_file_catalog(&self, asset_id: &str, kind: AssetKind) -> Result<FileCatalog> { /* 分辨率 → 文件组 → 格式选项 */ }

    async fn resolve_download(&self, req: &ResolveRequest) -> Result<ResolvedDownload> { /* 展开为带 URL/size/md5/group/archive/auth 的最终文件列表 */ }
}
```

2. 在 `src/providers/mod.rs` 中 `pub mod opengameart;`，并把来源 id 加入 `ORDER` 展示顺序。
3. 在 `src/api.rs` 的 `build_state` 中注册：`registry.register(Arc::new(OpenGameArtProvider::new(...)));`；如需新凭证，在 `config.rs` / `api.rs` 增加配置字段并在前端 `settings.js` 添加入口。

目录缓存、搜索/分面、下载队列、断点续传与 MD5、ZIP 解压、原子归档、SQLite 索引、本地预览与工作台页面会自动复用。需要 ZIP 整包下载时，在 `ResolvedFile.archive` 中提供 `keep_extensions` 等 `ArchivePlan` 即可由下载引擎自动解压。

---

## REST API 摘要

> 标有「外部只读」的接口与 `/mcp` 必须携带请求头 `X-PolyForge-Caller: <调用方名称>`（`OPTIONS` 预检除外）；`/api/external/calls` 为工作台内部管理接口，不需要该请求头。其余 `/api/*` 管理接口按同源方式工作，内嵌工作台会自动在请求中声明 `X-PolyForge-Caller: polyforge-workbench`。

| 方法 | 路径 | 说明 |
| --- | --- | --- |
| `GET` | `/api/health` | 健康检查（名称、版本、PID） |
| `GET` | `/api/overview?provider=<id>` | 总览：全局或指定来源的目录数量、缓存状态、本地库统计、并发上限、凭证状态 |
| `GET` | `/api/providers` | 已接入来源（固定顺序）与扩展规划（外部只读接口，带 CORS，必须携带 `X-PolyForge-Caller`） |
| `GET` / `POST` | `/api/search?q=brick&scope=all&kind=texture&provider=polyhaven,ambientcg&limit=20&page=1&refresh=false` | **外部统一只读检索**（必须携带 `X-PolyForge-Caller`）：在线目录 + 本地库；POST 接受 JSON，`q` 可用 `query` 别名，返回 `total/returned/counts/stale/warnings/results` |
| `GET` | `/api/assets/{provider}/{asset_id}` | **外部只读详情**（必须携带 `X-PolyForge-Caller`）：在线素材元数据、`detail_url`、`files_url` 与本地副本（`local_assets`） |
| `GET` | `/api/assets/{provider}/{asset_id}/files?kind=texture\|model` | **外部只读文件清单**（必须携带 `X-PolyForge-Caller`，与内部 `/api/providers/{provider}/assets/{id}/files` 等价） |
| `GET` | `/api/local-assets/{id}` | **外部只读本地资产详情**（必须携带 `X-PolyForge-Caller`）：目录绝对路径、文件清单、MD5 与元数据（`id` 需 URL 编码） |
| `GET` | `/api/external/manifest` | **外部接入能力清单**（必须携带 `X-PolyForge-Caller`）：base_url、`caller_identity`、`call_log`、带 `headers` 的 MCP 配置示例、6 个工具名、9 个来源与只读边界 |
| `GET` | `/api/external/calls?limit=100&transport=rest\|mcp&caller=<name>` | **外部调用记录（工作台内部接口，不开放 CORS）**：返回 `calls`（时间、调用方、通道、方法、路径、操作、查询、状态码、成功/失败、耗时、结果数、UA、错误）、`stats`（总调用/成功/失败/调用方数/REST 与 MCP 次数/调用方排行）、`limit`、`retention` 与当前 `revision` |
| `GET` | `/api/external/calls/stream` | **外部调用记录实时通道（工作台内部 SSE，不开放 CORS）**：`text/event-stream`，连接时先推送当前 `{ revision }`，之后每次有新调用落库或清空记录推送新 `revision`；工作台仅在调用记录卡片可见时连接 |
| `DELETE` | `/api/external/calls` | **清空外部调用记录（工作台内部接口，不开放 CORS）**：删除全部 `external_calls` 行并返回 `{ ok, deleted }`，有删除时推进 `revision` 并通知已连接的实时通道 |
| `GET` | `/api/catalog?provider=ambientcg&kind=all&q=&category=&sort=popular&page=1&page_size=48` | 目录检索、分面统计与分页（工作台内部接口） |
| `POST` | `/api/cache/refresh?provider=<id>` | 强制刷新指定来源目录；省略 `provider` 时刷新全部来源 |
| `GET` | `/api/providers/{provider}/assets/{id}/files?kind=texture\|model` | 资产的文件清单（分辨率/格式/通道/大小） |
| `GET` | `/api/providers/{provider}/image?url=...` | 来源图片代理（当前仅对 Poly Pizza 的 `poly.pizza` 及子域开放，携带 API Key） |
| `POST` | `/api/downloads` | 创建下载任务（见下方示例） |
| `GET` | `/api/downloads` / `/api/downloads/{id}` | 任务列表 / 单任务详情 |
| `POST` | `/api/downloads/{id}/cancel` / `retry` | 取消 / 重试任务 |
| `DELETE` | `/api/downloads/{id}` | 删除任务记录 |
| `POST` | `/api/downloads/clear-finished` | 清除已完成/失败/取消的任务记录 |
| `GET` | `/api/library` | 本地资产库列表 |
| `POST` | `/api/library/import-texture` | **添加本地贴图集**（`multipart/form-data`：可重复的 `files` 文件字段 + 可选 `title`）：最多 256 个文件、单文件 ≤ 512 MB、总计 ≤ 4 GB；支持 png/jpg/jpeg/webp/tga/bmp/tif/tiff/exr/hdr；自动识别通道、推断标题/分辨率、生成封面并入库，返回 `LocalAssetDetail` |
| `GET` | `/api/library/{id}` | 本地资产详情（含文件与 MD5） |
| `GET` | `/api/library/{id}/cover` | 本地资产封面 |
| `GET` | `/api/library/{id}/raw/{*path}` | 读取资产原始文件（供预览与下载） |
| `POST` | `/api/library/{id}/open` | 在系统文件管理器中打开资产目录 |
| `DELETE` | `/api/library/{id}` | 删除本地资产目录与索引记录 |
| `POST` | `/api/library/verify` | 校验本地资产完整性 |
| `GET` | `/api/library/export` | 导出本地库清单 JSON |
| `GET` / `PATCH` | `/api/settings` | 读取 / 修改运行配置与来源凭证（GET 不回显明文凭证） |
| `POST` / `DELETE` | `/mcp` | **MCP Streamable HTTP 只读端点**（必须携带 `X-PolyForge-Caller`）：`POST` 处理 JSON-RPC（支持 `initialize`、`ping`、`tools/list`、`tools/call`，无状态直接返回 JSON）；`DELETE` 返回 204；`GET` 返回 405 |
| `POST` | `/api/migration/relocate` | 在线迁移资产库位置：`{ "target_dir": "<绝对路径或相对主目录的路径>" }`，校验、复制并切换路径后返回 `result` 与最新 `settings` |
| `GET` | `/api/migration/export?include_credentials=0\|1` | 校验并生成 ZIP 迁移包，响应为 `application/zip` 附件，并通过 `X-PolyForge-*` 响应头返回文件名、资产数、文件数与体积 |
| `POST` | `/api/migration/import` | `multipart/form-data` 导入迁移包：字段 `file`（ZIP）、`conflict`（`skip` / `overwrite`）、`apply_credentials`（`1` / `0`），返回 `result`（导入/跳过/失败/字节数与失败明细）与最新 `settings` |
| `POST` | `/api/system/open` | 打开 `library` / `data` / `home` 目录 |

创建下载任务示例（ambientCG 整包 ZIP，默认 4K PNG）：

```json
POST /api/downloads
{
  "provider": "ambientcg",
  "asset_id": "Concrete034",
  "resolution": "4k",
  "format": "png",
  "groups": ["package"]
}
```

修改凭证示例（发送 `null` 或空字符串即清除）：

```json
PATCH /api/settings
{
  "poly_pizza_api_key": "your-poly-pizza-api-key",
  "sketchfab_api_token": "your-sketchfab-api-token"
}
```

### 外部程序检索示例（MCP / REST）

MCP 客户端配置（Streamable HTTP；`headers` 中的 `X-PolyForge-Caller` 必填，请改成调用方自己的名称）：

```json
{
  "mcpServers": {
    "polyforge": {
      "type": "http",
      "url": "http://127.0.0.1:8787/mcp",
      "headers": {
        "X-PolyForge-Caller": "doubao"
      }
    }
  }
}
```

MCP JSON-RPC 示例（HTTP 头需带 `Content-Type: application/json`、`Accept: application/json, text/event-stream` 与必填的 `X-PolyForge-Caller: doubao`）：

```json
POST /mcp
{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"search_assets","arguments":{"query":"brick wall","kind":"texture","limit":5}}}
```

| MCP 工具 | 作用 | 常用参数 |
| --- | --- | --- |
| `search_assets` | 检索在线目录 + 本地库 | `query`、`scope`、`provider`、`kind`、`category`、`limit`、`page`、`refresh` |
| `search_library` | 仅检索本地资产库 | `query`、`provider`、`kind`、`category`、`limit`、`page` |
| `get_asset` | 在线素材元数据与本地副本 | `provider`、`asset_id` |
| `get_asset_files` | 在线素材文件清单 | `provider`、`asset_id`、`kind` |
| `get_library_asset` | 本地资产路径、文件与 MD5 | `library_id` |
| `list_providers` | 来源、许可、凭证与缓存状态 | 无 |

```bash
# 所有外部 REST 请求都必须携带调用方身份头；缺失或非法返回 HTTP 400
# 统一检索：在线目录 + 本地库（默认不联网，读取本地缓存）
curl -H "X-PolyForge-Caller: my-script" "http://127.0.0.1:8787/api/search?q=brick%20wall&kind=texture&limit=5"
curl -X POST "http://127.0.0.1:8787/api/search" \
  -H "Content-Type: application/json" \
  -H "X-PolyForge-Caller: my-script" \
  -d '{"query":"chair","kind":"model","provider":"polyhaven,ambientcg","scope":"all","limit":3}'
# 只查本地库 / 刷新在线缓存
curl -H "X-PolyForge-Caller: my-script" "http://127.0.0.1:8787/api/search?scope=library&limit=10"
curl -H "X-PolyForge-Caller: my-script" "http://127.0.0.1:8787/api/search?q=brick&provider=polyhaven&refresh=true&limit=5"
# 能力清单、详情与文件清单（同样必须带身份头）
curl -H "X-PolyForge-Caller: my-script" "http://127.0.0.1:8787/api/external/manifest"
curl -H "X-PolyForge-Caller: my-script" "http://127.0.0.1:8787/api/assets/polyhaven/ArmChair_01"
curl -H "X-PolyForge-Caller: my-script" "http://127.0.0.1:8787/api/assets/polyhaven/ArmChair_01/files?kind=model"
# 调用记录查询 / 清空（工作台内部接口，无需身份头）
curl "http://127.0.0.1:8787/api/external/calls?limit=20"
curl -X DELETE "http://127.0.0.1:8787/api/external/calls"
```

检索行为要点：

- 关键词按空白分词并做 AND 匹配（`brick wall` 同时要求命中 `brick` 与 `wall`），英文检索效果最好；中文需求可先由大模型转成英文关键词（MCP 指令中已提示）。
- 排序优先级：名称精确/前缀/完整分词命中 > 标签与分类命中 > 描述命中；同分时本地资产优先。在线结果若已在本地库中会标 `in_library: true` 并给出 `library_ids`。
- `scope=all` 默认只读缓存；若某个来源从未缓存（如未配置凭证的 Poly Pizza），不会阻塞整体检索，而会在 `warnings` 中列出。指定单一 `provider` 且其无缓存时会现场拉取一次；`refresh=true` 会并发刷新所选来源后返回。
- **调用方身份与调用记录**：外部 REST 与 MCP 请求必须带 `X-PolyForge-Caller`（ASCII 名称，1–64 字符）；`OPTIONS` 预检豁免并在允许头中放行该字段。每次成功的调用、被拒绝的未声明请求、MCP JSON-RPC 通知与工具调用都会写入 SQLite `external_calls`：包括调用方、通道、方法/路径或 MCP 操作、查询串、HTTP 状态、成功/失败、耗时、结果数量、UA 与错误摘要；MCP 的 JSON-RPC 错误与 `isError: true` 记为失败。记录自动保留最近 5,000 条，可在「外部接入」页筛选、刷新、清空；当正在查看调用记录卡片时会通过 SSE 自动刷新。
- 外部只读路由带 `Access-Control-Allow-Origin: *`，浏览器脚本也可直接调用（实际请求需带 `X-PolyForge-Caller`）；`/api/downloads`、`/api/library`、`/api/settings`、`/api/migration/*`、`/api/external/calls` 等写/管理接口不开放 CORS。

---

## 开发与测试

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
$env:TEMP = "D:\sgames\assets-all\.tmp"; $env:TMP = $env:TEMP

cargo test --lib        # 51 个单元测试：路径安全、日期解析、URL 文件名解析、Poly Haven 目录/下载解析、
                        # ambientCG 分辨率-格式-质量解析与 ZIP 下载解析、Poly Pizza 模型解析/slug、Sketchfab 搜索项解析、
                        # CGBookcase 全量 API/HTML 目录、缩略图规则、workflow 文件名；TextureCan 目录/详情/下载；ShareTextures 相对与直链优先级；
                        # Kenney 目录/详情；Smithsonian API 目录/文件清单；数据迁移导出导入、跳过/覆盖、凭证恢复与在线迁移；
                        # 外部统一检索（分词评分、范围/类型/来源校验、query 别名、本地优先与去重）；MCP 工具清单/协议版本协商/参数校验/结果计数；
                        # 外部调用方身份（合法/缺失/非法/超长/控制字符）、外部路由操作标签、日志清洗与截断；
                        # 本地贴图导入（PBR 通道识别、标题推断、分辨率/格式标签、上传文件名净化、端到端入库）
cargo build --release   # 主服务（浏览器工作台）
cargo build --release --features desktop --bin polyforge-desktop   # 桌面版（CPUI 外壳 + 内嵌 WebView2）
```

前端模块语法检查（可选，需 Node.js 18+）：
```powershell
Get-ChildItem web\assets\*.js | ForEach-Object {
  Get-Content $_.FullName -Raw -Encoding UTF8 | node --input-type=module --check
}
```

### 已验证的关键路径
- **Poly Haven**：目录真实同步（贴图 877、模型 522、合计 1,399）；`rock_boulder_dry` 1K JPG 三通道与 `ArmChair_01` 1K glTF（`.gltf` + `.bin` + 贴图）真实下载、校验并归档；PBR 材质球与 glTF 实时预览通过。
- **ambientCG**：公开 API v3 真实全量目录刷新（约 17 秒，贴图 2,265 / 模型 34 / 合计 2,299）；`Concrete034` 文件清单返回 1K/2K/4K/8K/12K/16K 的 PNG/JPG 整包；`Wood066` 1K PNG ZIP 真实下载并解压 10 个文件，PBR 材质球按通道渲染正常；`3DApple001` 1K `SQ_PNG` ZIP 真实下载并解压 9 个文件（obj/mtl/blend/usdc/Color/NormalGL/NormalDX/AO/预览），OBJ/MTL 实时预览正常。
- **Sketchfab**：公开搜索目录真实返回 120 条（首条 `Scifi Girl v.01`，likes 8,510、views 627,363，逐模型 CC 许可），文件清单正确列出 glTF 与 USDZ 体积；未配置 Token 时创建下载会返回清晰的中文错误，UI 显示凭证提示与设置入口。
- **Poly Pizza**：无 API Key 时目录接口返回清晰中文错误，发现页展示「需要配置 Poly Pizza 凭证」错误态与操作按钮；凭证在设置页经 UI 保存 / 清除的读写与状态联动已验证。
- **新增 5 个优先来源（目录 + 文件清单 + 真实下载 + 解压归档）**：
  - **CGBookcase**：全量目录刷新成功（582 张，97 秒；API 响应较慢）；`birch-bark-01` 4K PNG ZIP（36.8 MB）下载、解压出 BaseColor / Normal / Roughness / AO / Height 5 张 PNG 与封面；`bark-19` 文件清单返回 4K/3K/2K/1K 体积；新式 workflow 文件名（如 `3dCubeTiles01_MR_4K.zip`）已按 `t` 参数保留并在单测覆盖。
  - **TextureCan**：目录 650 张；`586` 1K ZIP（427 KB）真实下载解压出 color / normal(GL+DX) / roughness / ao / height / 预览 / 说明文件；`73` 文件清单返回 4K/2K/1K。
  - **ShareTextures**：目录贴图 1,791 / 模型 387；`silver` 1K 贴图 ZIP（380 KB）真实下载并解压出 5 个通道文件；`barrel_1` 源模型 FBX（276 KB）直链下载归档；`velvet_2`、`wood-log-5` 文件清单返回完整分辨率（含相对 `dl/...` 与 http 直链优先级单测）。
  - **Kenney**：3D 分类 50 个资源包；`road-block-kit` ZIP（7.7 MB）真实下载并解压 1,597 个文件（GLB / FBX / OBJ / 贴图 / License）；下载链接经动态签名接口换取。
  - **Smithsonian 3D**：API 聚合 366 个模型；`Blue Crab` standard GLB（7.2 MB）真实下载归档；文件清单返回 standard（GLB / glTF / OBJ / USDZ）与 source OBJ（179 MB）。UI 对有多格式的模型默认选中 standard GLB，而非完整精度大文件；仅有完整精度的模型（如部分头骨 PLY）会回退到 source。
  - 以上 6 项新增/取消测试均使用隔离主目录 `.tmp/e2e-home`，未污染正式本地资产库；真实文件落盘在 `library/<provider>/...` 并按来源分目录、含 `cover.*` 与 `polyforge.asset.json`。
- **数据迁移**：以本机真实资产库（4 项资产 / 27 个索引文件 / 27.6 MB）导出迁移包（ZIP 25.6 MB，含 `manifest.json`、`library-index.json`、`config.json` 与全部资产文件）；在隔离测试主目录导入 4 项成功、二次 `skip` 导入全部跳过、`overwrite` 导入替换并清理旧目录标记文件；带假凭证导出后清空凭证再 `apply_credentials=1` 导入恢复成功（测后已清除）；在线迁移资产库到新目录（35 个文件 / 28.3 MB），旧目录清理、`config.json` 的 `library_dir` 更新、迁移后原始文件读取正常；嵌套目录目标被拒绝、进行中任务返回冲突。浏览器验证：设置页迁移卡片渲染、确认弹窗、在线迁移结果、导入包选择 / 跳过与覆盖确认 / 结果明细、导出下载与状态提示全部通过。
- **外部检索（MCP + REST，正式库 9 来源缓存 + 4 项本地资产实测）**：
  - REST：`GET /api/search?q=brick&limit=5` 返回 `total=382 / returned=5 / counts=382,0 / stale=false / warnings=[]`，首条 `polyhaven / Brick Wall 006`；`GET /api/search?scope=library&limit=10` 返回 `total=4`，首条本地 `ambientcg:3DApple001:1k:sq_png`（`exists=true`、9 个文件、目录 `library/ambientcg/models/3DApple001/1k_sq_png`）；`POST /api/search` `{"query":"chair","scope":"all","kind":"model","limit":3}` 返回 `total=76 / counts=75,1`（首三条 ShareTextures `Chair 19/21/3`）；`/api/assets/polyhaven/ArmChair_01` 返回 `in_library=true / local_assets=1`，`/files?kind=model` 返回 3 个分辨率分组；`/api/local-assets/ambientcg%3A3DApple001%3A1k%3Asq_png` 详情正常；非法 `kind=mesh` 与 `provider=nope` 返回中文 400；`OPTIONS /api/search` 返回 204 与完整 CORS 头；`GET /mcp` 返回 405（`Allow: POST, OPTIONS`）；`GET /api/external/manifest` 返回 `base_url=http://127.0.0.1:8787`、6 个工具与 9 个来源。
  - MCP：`initialize`（请求 `2025-06-18`）返回 `protocolVersion=2025-06-18`、`serverInfo.name=polyforge`、`capabilities.tools.listChanged=false`；无 id 的 `notifications/initialized` 返回 HTTP 202 空体；`tools/list` 返回 6 个工具；`tools/call search_assets`（`query="brick wall", kind="texture", limit=3`）返回 `isError=false / total=244 / first=Brick Wall 006`；`search_library` 返回 `total=4` 首条 3D Apple 001；`list_providers` 返回 9 来源（`polyhaven cached=true / textures=877`）；`get_asset`（`polyhaven/ArmChair_01`）返回 `in_library=true / local=1`；`get_library_asset` 返回 `files=9 / exists=true`；缺少必填参数返回 `isError=true` 与中文错误；未知工具返回 JSON-RPC `-32602`；非法 JSON 返回 HTTP 400 与 `-32700`。
  - 浏览器（Chrome 无头 1440×1000 + CDP）：「外部接入」页渲染 6 个工具、6 个端点，首次进入自动检索 8 条，摘要「共 7,648 条（在线目录 7,644 · 本地库 4）」；输入 `brick wall` + 贴图筛选后摘要 244 条、首条 `Brick Wall 006`；快捷词 `chair` 与复制按钮正常，无水平溢出；截图见 `docs/screenshots/external.png`。
- **浏览器交互（本机 Chrome 无头 1440×1000 + CDP）**：九个来源标签切换；CGBookcase 默认 4K PNG 全通道勾选；TextureCan 默认 4K ZIP 全通道；ShareTextures 贴图默认 4K PNG 全通道、模型默认 source FBX；Kenney 默认原始资源包 ZIP；Smithsonian 多格式模型默认 standard GLB（7.23 MB）并列出 glTF / OBJ / USDZ；ambientCG / Sketchfab / Poly Pizza 既有交互、设置页数据迁移与来源页九卡片、本地资产库均正常。
- **添加本地贴图（真实 multipart HTTP + 单测）**：上传 5 张 128×128 PNG（`Brick_Wall_006_4K_Diffuse / NormalGL / Roughness / AO / Metal`）到 `POST /api/library/import-texture`，HTTP 200；自动识别 `groups=diffuse,nor_gl,rough,ao,metal`、`resolution=128x128`、`format=png`、`has_cover=true`；标题留空时自动推断为 `Brick Wall 006`（资产目录 `library/manual/textures/brick-wall-006-<suffix>/`），手动指定标题时保留中文标题；`cover` 与 `raw/<文件>` 均返回 HTTP 200；`GET /api/search?scope=library` 与 MCP `get_library_asset` 能检索到导入资产；`DELETE /api/library/{id}` 后目录与索引一并清理、`.staging` 无残留。前端 `web/assets/*.js` 语法检查 0 失败；桌面版 Web 工作台内实际点击侧边栏「本地资产库」与「添加贴图」弹窗验证交互。
- **CPUI 桌面版（Release 实测）**：`cargo build --release --features desktop --bin polyforge-desktop` 构建成功；PE 子系统为 Windows GUI（无黑色控制台窗口）；在用户桌面会话启动 `target\release\polyforge-desktop.exe` 后，CPUI 顶栏（Logo、`CPUI 桌面版` 徽章、「网页工作台已连接」绿色徽章、后退/刷新/在浏览器打开/数据目录/网页目录按钮）与下方 WebView2 加载的完整 Web 工作台均正常渲染；WebView2 用户数据隔离到 `<home>/data/webview`，避免多实例争用默认 profile；从无关工作目录（`C:\Windows`）启动并传 `--port 8899` 时，主目录自动解析到项目根目录，内嵌服务 `/api/overview` 返回项目本地库（56 项资产），再经该端口完成一次真实贴图导入 → 封面/原始文件检查 → MCP 本地检索 → 删除清理全链路；`target\release\polyforge.exe` 主服务已重建并通过隔离主目录的导入接口验证。
- **品牌图标（Release 实测）**：`assets/icon.svg`、`assets/icon.png`、`assets/icon-512.png` 与 `assets/icon.ico`（16 / 20 / 24 / 32 / 40 / 48 / 64 / 128 / 256 九档）已生成并校验可回读；桌面版与主服务 Release exe 均通过 `build.rs` + `winresource` 嵌入图标与版本信息（`ProductName=PolyForge`、`FileDescription=PolyForge — PBR 贴图与 3D 资产工坊`），`ExtractAssociatedIcon` 从两个 exe 均提取到 32×32 琥珀立方体图标；桌面窗口 `WM_GETICON` 返回有效图标句柄；`web/assets/favicon.svg` 与桌面端使用同一设计；51 个单元测试与 10 个前端模块语法检查全部通过。
- **外部调用记录与调用方身份（Release 实测）**：`cargo test --lib` 51 项全部通过；隔离主目录 `.tmp/calllog-e2e`（复制现有目录缓存、未污染正式资产库）启动 Release 主服务，54 项 HTTP 断言全部通过：`OPTIONS /api/search` 返回 204 且 `Access-Control-Allow-Headers` 放行 `X-PolyForge-Caller`；未带 / 空 / 纯符号 / 非法字符 / 超长身份头调用 REST 均返回 400（`code=caller_identity_required`、`header=X-PolyForge-Caller`），`/mcp` 返回 HTTP 400 + JSON-RPC `-32600`，且错误响应仍带 CORS 头；带 `X-PolyForge-Caller` 的检索 GET（`doubao`：`brick` 总数 382）、POST（`claude-code`：`chair` 总数 75）、`Trae CN` 来源列表 9 项、`my-script/1.2` 素材详情 / 文件清单与能力清单均成功，manifest 返回 `caller_identity.required=true`、`call_log.retention=5000` 与带 `headers` 的 MCP 配置；MCP `initialize`（2025-06-18）、202 通知、`tools/list`（6 个工具）、`tools/call search_assets`（总数 379）、缺参软错误（`isError=true`）、未知方法 `-32601`、非法 JSON `-32700`、GET 405、DELETE 204 全部正确并写入记录。`GET /api/external/calls`（无 CORS、无需身份头）验证 25 条记录：成功 11 / 失败 14 / REST 13 / MCP 12 / 5 个调用方（含「（未声明调用方）」9 条），身份缺失请求、MCP 通知、工具软错误、解析错误、操作名（检索 / 来源列表 / 文件清单 / `mcp.tools/call · search_assets`）、查询串、结果数（382 / 75 / 9 / 379 / 6）、UA 与耗时均命中预期；`transport=mcp`、`caller=doubao` 与未声明调用方筛选正确；`DELETE` 清空 25 条后统计归零。独立用 Python `sqlite3` 校验 `external_calls` 表 14 列与落盘记录（`sqlite-check/3.1` 检索结果数 265），且 `OPTIONS` 预检未产生记录。浏览器（Chrome 无头 1440×1000 + CDP）实测：「外部接入」页渲染身份说明与复制示例、带 `X-PolyForge-Caller: doubao` 的 MCP 配置、能力清单弹窗、在线检索（`brick wall` + 贴图：244 条 / 首条 `Brick Wall 006`，自动产生 `polyforge-workbench` 调用记录）、刷新、通道筛选（仅 MCP 1 条）、清空确认弹窗与空态，且无水平溢出；`docs/screenshots/external.png` 已更新（1440×3820，含「查看时自动刷新」状态徽标与更新后的调用记录卡片）。发布版 `polyforge.exe` 与 `polyforge-desktop.exe` 均已重建。
- **外部调用记录查看时自动刷新（Release 实测）**：在隔离主目录 `.tmp/live-release` 上用 Release `polyforge.exe` 复跑既有 54 项 HTTP 断言全部通过（`GET /api/external/calls` 新增 `revision` 字段不破坏旧接口）；SSE 专项 18 项断言全部通过（`/api/external/calls/stream` 返回 `text/event-stream`、`cache-control: no-cache`、无 CORS 头，连接即推送当前 `revision`，新调用 / 被拒请求 / 清空各推送一次新 `revision`，SSE 请求自身不写入调用记录）；Chrome 无头 1440×1000 + CDP 实测 29 项断言全部通过：页面顶部（卡片不可见）不建立 SSE、新调用不触发列表请求也不刷新 DOM，滚动到「外部调用记录」后约 231ms 内连接并显示「实时刷新中」且自动补齐离开期间的新调用，查看期间外部调用约 248ms、被拒调用约 247ms 自动刷新到表格，滚出视口后重新暂停，滚回后约 243ms 补齐，切页清理旧连接后返回正常，外部清空产生 SSE 事件约 205ms 自动变为空态，清空后的新调用再次自动刷新，无水平溢出、无脚本异常。`docs/screenshots/external.png` 已更新为 1440×3820。
- 前端 ES Module（10 个文件，含 discover.js、external.js、library.js）语法检查全部通过。

### 验证范围说明
- Poly Pizza 与 Sketchfab 的**真实带凭证目录 / 下载**需要各自的 API Key / Token；当前开发环境未持有真实凭证，因此这两站已验证到「公开可访问部分 + 文件清单 + 缺凭证错误与 UI 引导 + 解析与下载逻辑单元测试」，带凭证的完整下载请配置后使用，如遇字段差异请以实际返回为准。

---

## 注意事项与许可
- **素材许可**：
  - Poly Haven、ambientCG、CGBookcase、TextureCan、ShareTextures、Kenney 素材采用 CC0 1.0；Smithsonian 3D 为 Open Access（通常为 CC0，具体以条目页为准）；
  - Poly Pizza 逐模型标注 CC0 或 CC-BY 3.0，CC-BY 模型使用时请保留作者署名；
  - Sketchfab 每个模型遵循各自的 CC 许可（如 CC Attribution、CC Attribution-NonCommercial-ShareAlike 等），请以模型页与本地元数据为准并保留署名。
  - 请始终遵守各来源站点的使用条款、署名要求与下载频率限制；PolyForge 不绕过任何登录、付费或权限校验。
- **凭证安全**：Poly Pizza API Key 与 Sketchfab API Token 明文保存在本机 `config.json`，不会通过设置接口回显；请勿把 `config.json` 提交到公开仓库或分享给他人（已在 `.gitignore` 中忽略）。
- **网络访问**：仅目录同步/刷新、文件清单读取、缩略图代理与下载任务会访问来源站点；已缓存目录与本地资产库可离线浏览与预览。外部检索接口默认只读缓存，仅在显式传 `refresh=true` 或指定单一来源且该来源无缓存时才访问来源站点。
- **本地安全**：服务默认只监听 `127.0.0.1`，无鉴权，请勿直接暴露到公网；若修改 `--host` 请注意访问控制。外部只读接口（`/api/search`、`/api/assets/*`、`/api/local-assets/*`、`/api/providers`、`/api/external/manifest`、`/mcp`）开启了 `Access-Control-Allow-Origin: *` 以便浏览器端程序调用；所有非预检外部请求都必须携带 `X-PolyForge-Caller` 声明调用方身份，且每次调用（含被拒请求）都会写入本机 SQLite `external_calls` 供审计。其中 `GET /api/local-assets/{id}` 会返回本机资产绝对路径，如通过反向代理对外提供请限制访问来源并增加鉴权；`X-PolyForge-Caller` 是自报身份，不是访问令牌，不能替代鉴权。
- **临时目录**：项目脚本会把 `TEMP/TMP` 指向 `./.tmp`，避免向 C 盘写入临时文件；桌面版 WebView2 用户数据写入 `<home>/data/webview`，不污染 C 盘默认应用数据目录。
- **桌面版运行环境**：Windows 10/11 需要已安装 **WebView2 Runtime**（Windows 11 与较新的 Windows 10 通常已内置；缺失时桌面版会显示中文引导页并给出安装提示，仍可点击「在浏览器打开工作台」继续使用）。桌面版内嵌服务默认只监听 `127.0.0.1`，与其他本地实例一样无鉴权，请勿改成公网可访问的监听地址。
- **软件许可**：PolyForge 代码采用 MIT 许可；内置 Three.js 遵循其 MIT 许可（见 `web/vendor/three/LICENSE`）。