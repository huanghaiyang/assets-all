use super::{parse_date_to_unix, polypizza::slugify, AssetProvider};
use crate::config::{sketchfab_api_token, AppConfig};
use crate::models::*;
use anyhow::{anyhow, bail, Context, Result};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

const API_BASE: &str = "https://api.sketchfab.com/v3";
const CATALOG_PAGES: usize = 5;
const PAGE_SIZE: usize = 24;
const SKETCHFAB_ARCHIVE_EXTS: &[&str] = &[
    "gltf", "glb", "bin", "png", "jpg", "jpeg", "webp", "ktx2", "basis", "tga",
];

fn missing_token_message() -> String {
    "Sketchfab 下载需要配置 API Token：请登录 https://sketchfab.com/settings/password 复制 API Token，并在 PolyForge「设置 → 来源账号」中填写（或设置环境变量 SKETCHFAB_API_TOKEN）".to_string()
}

fn invalid_token_message() -> String {
    "Sketchfab API Token 无效、已过期或无权下载该模型：请在 https://sketchfab.com/settings/password 重新获取，并更新 PolyForge「设置 → 来源账号」中的 Token".to_string()
}

pub struct SketchfabProvider {
    client: reqwest::Client,
    config: Arc<RwLock<AppConfig>>,
    items: RwLock<HashMap<String, Value>>,
}

impl SketchfabProvider {
    pub fn new(client: reqwest::Client, config: Arc<RwLock<AppConfig>>) -> Self {
        Self {
            client,
            config,
            items: RwLock::new(HashMap::new()),
        }
    }

    fn api_token(&self) -> Option<String> {
        let cfg = self.config.read().unwrap();
        sketchfab_api_token(&cfg)
    }

    async fn fetch_model_item(&self, asset_id: &str) -> Result<Value> {
        if let Some(found) = self.items.read().unwrap().get(asset_id).cloned() {
            return Ok(found);
        }
        // The provider memory cache may be empty after a restart while the disk catalog is still
        // warm, so repopulate it from the public search feed before giving up.
        let _ = self.fetch_catalog(AssetKind::Model).await?;
        self.items
            .read()
            .unwrap()
            .get(asset_id)
            .cloned()
            .ok_or_else(|| anyhow!("未在 Sketchfab 可下载目录中找到模型 {asset_id}，请刷新目录后重试"))
    }
}

#[async_trait]
impl AssetProvider for SketchfabProvider {
    fn info(&self) -> ProviderInfo {
        let configured = self.api_token().is_some();
        ProviderInfo {
            id: "sketchfab".to_string(),
            name: "Sketchfab".to_string(),
            short_name: "SF".to_string(),
            description: "大型 3D 模型社区。目录浏览公开可读（按点赞排序的可下载模型精选），下载 glTF/USDZ 需要登录账号的 API Token；每个模型遵循各自的 CC 许可，请在使用时保留署名。".to_string(),
            homepage: "https://sketchfab.com/".to_string(),
            license: "各模型 CC 许可".to_string(),
            license_url: "https://sketchfab.com/licenses".to_string(),
            kinds: vec![AssetKind::Model],
            status: "active".to_string(),
            features: vec![
                "公开搜索 API，目录无需 Token".to_string(),
                "按点赞排序的可下载模型精选".to_string(),
                "glTF ZIP 自动解压并本地实时预览".to_string(),
                "API Token 本地保存，逐模型标注许可".to_string(),
            ],
            requires_auth: true,
            auth_configured: configured,
            auth_note: "浏览目录无需登录；下载模型需要 API Token：在 https://sketchfab.com/settings/password 获取后填入「设置 → 来源账号」，或设置环境变量 SKETCHFAB_API_TOKEN。".to_string(),
        }
    }

    async fn fetch_catalog(&self, kind: AssetKind) -> Result<Vec<AssetSummary>> {
        if kind == AssetKind::Texture {
            return Ok(Vec::new());
        }
        let mut next = format!(
            "{API_BASE}/search?type=models&downloadable=true&sort_by=-likeCount&count={PAGE_SIZE}"
        );
        let mut items: Vec<AssetSummary> = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        for page in 0..CATALOG_PAGES {
            let resp = self
                .client
                .get(&next)
                .header(reqwest::header::ACCEPT, "application/json")
                .send()
                .await
                .with_context(|| format!("请求 Sketchfab 搜索目录失败（第 {} 页）", page + 1))?;
            let status = resp.status();
            if !status.is_success() {
                if items.is_empty() {
                    bail!("Sketchfab 搜索接口返回 HTTP {status}");
                }
                tracing::warn!("Sketchfab 目录第 {} 页加载失败：HTTP {status}", page + 1);
                break;
            }
            let root: Value = resp.json().await.context("解析 Sketchfab 目录 JSON 失败")?;
            if let Some(arr) = root.get("results").and_then(Value::as_array) {
                for raw in arr {
                    if let Some(uid) = raw.get("uid").and_then(Value::as_str) {
                        if !uid.is_empty() {
                            self.items
                                .write()
                                .unwrap()
                                .insert(uid.to_string(), raw.clone());
                        }
                    }
                    if let Some(summary) = parse_item(raw) {
                        if seen.insert(summary.id.clone()) {
                            items.push(summary);
                        }
                    }
                }
            }
            next = root
                .get("next")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if next.is_empty() {
                break;
            }
        }
        if items.is_empty() {
            bail!("Sketchfab 未返回任何可下载模型");
        }
        Ok(items)
    }

    async fn fetch_file_catalog(&self, asset_id: &str, kind: AssetKind) -> Result<FileCatalog> {
        if kind == AssetKind::Texture {
            bail!("Sketchfab 仅提供 3D 模型");
        }
        let item = self.fetch_model_item(asset_id).await?;
        let archives = item
            .get("archives")
            .and_then(Value::as_object)
            .ok_or_else(|| anyhow!("Sketchfab 模型 {asset_id} 没有可用的下载包信息"))?;
        let mut groups = Vec::new();
        if archives.contains_key("gltf") {
            let size = archives
                .get("gltf")
                .and_then(|v| v.get("size"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            groups.push(FileGroup {
                id: "gltf".to_string(),
                label: "glTF 2.0 · ZIP 包（含贴图）".to_string(),
                recommended: true,
                formats: vec![FileFormatOption {
                    id: "gltf".to_string(),
                    label: "GLTF ZIP".to_string(),
                    size,
                    file_count: 1,
                }],
            });
        }
        if archives.contains_key("usdz") {
            let size = archives
                .get("usdz")
                .and_then(|v| v.get("size"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            groups.push(FileGroup {
                id: "usdz".to_string(),
                label: "USDZ · AR 快速查看".to_string(),
                recommended: false,
                formats: vec![FileFormatOption {
                    id: "usdz".to_string(),
                    label: "USDZ".to_string(),
                    size,
                    file_count: 1,
                }],
            });
        }
        if groups.is_empty() {
            bail!("该 Sketchfab 模型没有可下载的 glTF 或 USDZ 包");
        }
        Ok(FileCatalog {
            asset_id: asset_id.to_string(),
            provider: "sketchfab".to_string(),
            kind: AssetKind::Model,
            resolutions: vec![ResolutionFiles {
                id: "source".to_string(),
                label: "原始下载包".to_string(),
                groups,
            }],
        })
    }

    async fn resolve_download(&self, req: &ResolveRequest) -> Result<ResolvedDownload> {
        if req.kind == AssetKind::Texture {
            bail!("Sketchfab 仅提供 3D 模型");
        }
        let format = req.format.trim().to_ascii_lowercase();
        if format != "gltf" && format != "usdz" {
            bail!("Sketchfab 仅支持 glTF 或 USDZ 下载（收到 {format}）");
        }
        let token = self.api_token().ok_or_else(|| anyhow!(missing_token_message()))?;

        // Find the cached item title for a friendly filename; failure here is non-fatal.
        let title = self
            .items
            .read()
            .unwrap()
            .get(&req.asset_id)
            .and_then(|v| v.get("name"))
            .and_then(Value::as_str)
            .unwrap_or(&req.asset_id)
            .to_string();

        let url = format!(
            "{API_BASE}/models/{}/download",
            urlencoding::encode(&req.asset_id)
        );
        let resp = self
            .client
            .get(&url)
            .header(reqwest::header::AUTHORIZATION, format!("Token {}", token.trim()))
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .with_context(|| format!("请求 Sketchfab 下载链接失败（{}）", req.asset_id))?;
        let status = resp.status();
        if status.as_u16() == 401 || status.as_u16() == 403 {
            bail!("{}", invalid_token_message());
        }
        if status.as_u16() == 404 {
            bail!("Sketchfab 模型 {} 不存在或已下架", req.asset_id);
        }
        if !status.is_success() {
            bail!("Sketchfab 下载接口返回 HTTP {status}（{}）", req.asset_id);
        }
        let root: Value = resp.json().await.context("解析 Sketchfab 下载链接 JSON 失败")?;
        let entry = root
            .get(&format)
            .filter(|v| v.get("url").and_then(Value::as_str).is_some())
            .ok_or_else(|| anyhow!("Sketchfab 未返回该模型的 {format} 下载链接（可能仅提供其他格式）"))?;
        let download_url = entry.get("url").and_then(Value::as_str).unwrap_or("").to_string();
        let size = entry.get("size").and_then(Value::as_u64).unwrap_or(0);
        let slug = slugify(&title, &req.asset_id);

        let (rel_path, group, archive) = if format == "gltf" {
            (
                format!("{slug}_gltf.zip"),
                "gltf".to_string(),
                Some(ArchivePlan {
                    keep_extensions: SKETCHFAB_ARCHIVE_EXTS.iter().map(|s| s.to_string()).collect(),
                    keep_archive: false,
                    strip_components: 0,
                }),
            )
        } else {
            (format!("{slug}.usdz"), "usd".to_string(), None)
        };

        Ok(ResolvedDownload {
            kind: AssetKind::Model,
            resolution: "source".to_string(),
            format: format.clone(),
            groups: vec![group.clone()],
            files: vec![ResolvedFile {
                rel_path,
                url: download_url,
                size,
                md5: String::new(),
                group,
                archive,
                auth: None,
                referer: None,
            }],
        })
    }
}

fn truncate_chars(input: &str, max: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in input.chars().enumerate() {
        if idx >= max {
            break;
        }
        out.push(ch);
    }
    out
}

fn pick_thumbnail(value: &Value) -> String {
    let Some(images) = value
        .get("thumbnails")
        .and_then(|t| t.get("images"))
        .and_then(Value::as_array)
    else {
        return String::new();
    };
    let mut best: Option<(u64, &str)> = None;
    for img in images {
        let width = img.get("width").and_then(Value::as_u64).unwrap_or(0);
        let Some(url) = img.get("url").and_then(Value::as_str) else {
            continue;
        };
        if url.is_empty() {
            continue;
        }
        // Prefer the largest image that is still reasonable for catalog cards.
        if width <= 1024 {
            if best.map(|(w, _)| width > w).unwrap_or(true) {
                best = Some((width, url));
            }
        } else if best.is_none() {
            best = Some((width, url));
        }
    }
    best.map(|(_, u)| u.to_string()).unwrap_or_default()
}

pub fn parse_item(raw: &Value) -> Option<AssetSummary> {
    let uid = raw.get("uid").and_then(Value::as_str)?.trim().to_string();
    if uid.is_empty() {
        return None;
    }
    if raw.get("isDownloadable").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let name = raw
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&uid)
        .trim()
        .to_string();
    let description = raw
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .map(|s| truncate_chars(s, 600))
        .unwrap_or_default();
    let tags: Vec<String> = raw
        .get("tags")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|t| t.get("name").and_then(Value::as_str))
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let categories: Vec<String> = raw
        .get("categories")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|c| c.get("name").and_then(Value::as_str))
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let author = raw
        .get("user")
        .and_then(|u| {
            u.get("displayName")
                .and_then(Value::as_str)
                .or_else(|| u.get("username").and_then(Value::as_str))
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let authors = author.into_iter().collect::<Vec<_>>();
    let license = raw
        .get("license")
        .and_then(|l| l.get("label").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let archives = raw.get("archives");
    let archive_entry = |key: &str| -> Option<&Value> {
        archives.and_then(|a| a.get(key)).filter(|v| v.is_object())
    };
    let polycount = archive_entry("gltf")
        .and_then(|v| v.get("faceCount").and_then(Value::as_u64))
        .or_else(|| archive_entry("glb").and_then(|v| v.get("faceCount").and_then(Value::as_u64)))
        .or_else(|| raw.get("faceCount").and_then(Value::as_u64));
    let max_tex = archive_entry("gltf")
        .and_then(|v| v.get("textureMaxResolution").and_then(Value::as_u64))
        .or_else(|| {
            archive_entry("glb").and_then(|v| v.get("textureMaxResolution").and_then(Value::as_u64))
        });
    let max_resolution = max_tex
        .filter(|v| *v > 0)
        .map(|v| vec![v.min(u32::MAX as u64) as u32])
        .unwrap_or_default();

    let mut archive_sizes = serde_json::Map::new();
    if let Some(map) = archives.and_then(Value::as_object) {
        for (key, value) in map {
            if let Some(size) = value.get("size").and_then(Value::as_u64) {
                archive_sizes.insert(key.clone(), json!(size));
            }
        }
    }

    let like_count = raw.get("likeCount").and_then(Value::as_u64);
    let view_count = raw.get("viewCount").and_then(Value::as_u64);
    let mut attributes: HashMap<String, Value> = HashMap::new();
    if !archive_sizes.is_empty() {
        attributes.insert("archive_sizes".to_string(), Value::Object(archive_sizes));
    }
    if let Some(v) = view_count {
        attributes.insert("view_count".to_string(), json!(v));
    }
    if let Some(v) = like_count {
        attributes.insert("like_count".to_string(), json!(v));
    }
    if let Some(url) = raw.get("viewerUrl").and_then(Value::as_str) {
        attributes.insert("source_url".to_string(), json!(url));
    }
    if let Some(user) = raw.get("user").and_then(|u| u.get("username")).and_then(Value::as_str) {
        attributes.insert("creator".to_string(), json!(user));
    }

    Some(AssetSummary {
        id: uid,
        provider: "sketchfab".to_string(),
        kind: AssetKind::Model,
        name,
        description,
        thumbnail_url: pick_thumbnail(raw),
        categories,
        tags,
        authors,
        downloads: 0,
        max_resolution,
        dimensions: Vec::new(),
        polycount,
        date_published: raw
            .get("publishedAt")
            .and_then(Value::as_str)
            .and_then(parse_date_to_unix),
        license,
        likes: like_count,
        views: view_count,
        attributes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sketchfab_search_item() {
        let raw = json!({
            "uid": "96340701c2ed4d37851c7d9109eee9c0",
            "name": "Scifi Girl v.01",
            "isDownloadable": true,
            "description": "Sample model",
            "publishedAt": "2015-09-23T20:26:25",
            "likeCount": 8510,
            "viewCount": 627349,
            "faceCount": 195882,
            "viewerUrl": "https://sketchfab.com/3d-models/scifi-96340701c2ed4d37851c7d9109eee9c0",
            "tags": [{"name": "character"}, {"name": "pbr"}],
            "categories": [{"name": "characters-creatures"}],
            "license": {"label": "CC Attribution"},
            "user": {"username": "patrix", "displayName": "Patrix"},
            "thumbnails": {"images": [
                {"width": 256, "url": "https://media.example.com/small.jpeg"},
                {"width": 1024, "url": "https://media.example.com/large.jpeg"},
                {"width": 1920, "url": "https://media.example.com/hero.jpeg"}
            ]},
            "archives": {
                "gltf": {"size": 81271503, "faceCount": 326973, "textureMaxResolution": 4096},
                "usdz": {"size": 17147196}
            }
        });
        let item = parse_item(&raw).unwrap();
        assert_eq!(item.id, "96340701c2ed4d37851c7d9109eee9c0");
        assert_eq!(item.name, "Scifi Girl v.01");
        assert_eq!(item.authors, vec!["Patrix".to_string()]);
        assert_eq!(item.license.as_deref(), Some("CC Attribution"));
        assert_eq!(item.likes, Some(8510));
        assert_eq!(item.views, Some(627349));
        assert_eq!(item.polycount, Some(326973));
        assert_eq!(item.max_resolution, vec![4096]);
        assert_eq!(item.thumbnail_url, "https://media.example.com/large.jpeg");
        assert_eq!(item.date_published, Some(1_443_039_985));
        assert_eq!(
            item.attributes
                .get("archive_sizes")
                .and_then(|v| v.get("gltf"))
                .and_then(Value::as_u64),
            Some(81271503)
        );
    }
}