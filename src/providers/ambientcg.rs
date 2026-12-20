use super::{filename_from_url, parse_date_to_unix, AssetProvider};
use crate::models::*;
use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use futures_util::future::join_all;
use futures_util::stream::{self, StreamExt};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::RwLock;
use std::time::{Duration, Instant};

const API_BASE: &str = "https://ambientcg.com/api/v3/assets";
/// The v3 API accepts up to 500 items, but 500-item responses with thumbnails
/// regularly stall on the CDN. 250 stays fast (~2 s) while keeping the
/// request count for the ~2000 materials reasonable.
const PAGE_SIZE: usize = 250;
const PAGE_CONCURRENCY: usize = 4;
const MAX_PAGES_PER_TYPE: usize = 32;
const ASSET_TTL: Duration = Duration::from_secs(600);

const CATALOG_INCLUDE: &str = "title,type,tags,prettyTags,downloads,thumbnails,dimensions,releaseDate,shortDescription,url,downloadStatistics";
const ASSET_INCLUDE: &str = "title,type,tags,prettyTags,downloads,thumbnails,dimensions,releaseDate,shortDescription,url,maps,downloadStatistics";

const TEXTURE_TYPES: &[&str] = &["material", "decal", "atlas", "terrain"];

const TEXTURE_ARCHIVE_EXTS: &[&str] = &[
    "jpg", "jpeg", "png", "webp", "exr", "tif", "tiff", "hdr", "blend", "usdc", "usda", "mtlx", "tres",
];
const MODEL_ARCHIVE_EXTS: &[&str] = &[
    "obj", "mtl", "gltf", "glb", "bin", "fbx", "stl", "png", "jpg", "jpeg", "webp", "blend", "usdc", "usda", "usdz",
];

/// Common ambientCG tags promoted into browsable categories.
const KNOWN_CATEGORY_TAGS: &[&str] = &[
    "wood", "metal", "rock", "stone", "brick", "concrete", "plaster", "tiles", "floor", "ground", "road",
    "asphalt", "wall", "ceiling", "roof", "fabric", "leather", "plastic", "paper", "organic", "nature",
    "outdoor", "indoor", "furniture", "food", "fruit", "glass", "ceramic", "marble", "granite", "sand",
    "snow", "grass", "dirt", "forest", "bark", "rust", "painted", "rusty", "building", "window", "door",
    "facade", "pavement", "gravel", "moss", "leaves", "tree", "plant", "plants", "stone", "tile", "carpet",
];

struct CachedAsset {
    at: Instant,
    value: Value,
}

pub struct AmbientCgProvider {
    client: reqwest::Client,
    assets: RwLock<HashMap<String, CachedAsset>>,
}

impl AmbientCgProvider {
    pub fn new(client: reqwest::Client) -> Self {
        Self {
            client,
            assets: RwLock::new(HashMap::new()),
        }
    }

    async fn fetch_asset(&self, asset_id: &str) -> Result<Value> {
        if let Some(hit) = self.assets.read().unwrap().get(asset_id) {
            if hit.at.elapsed() < ASSET_TTL {
                return Ok(hit.value.clone());
            }
        }
        let resp = self
            .client
            .get(API_BASE)
            .query(&[("id", asset_id), ("include", ASSET_INCLUDE)])
            .send()
            .await
            .with_context(|| format!("请求 ambientCG 资源详情失败（{asset_id}）"))?;
        let status = resp.status();
        if !status.is_success() {
            bail!("ambientCG 接口返回 HTTP {status}（{asset_id}）");
        }
        let root: Value = resp.json().await.context("解析 ambientCG 资源 JSON 失败")?;
        let value = root
            .get("assets")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("ambientCG 未返回资源 {asset_id}"))?;
        self.assets.write().unwrap().insert(
            asset_id.to_string(),
            CachedAsset {
                at: Instant::now(),
                value: value.clone(),
            },
        );
        Ok(value)
    }

    async fn fetch_type(&self, ty: &str, kind: AssetKind) -> Result<Vec<AssetSummary>> {
        let (total, first) = fetch_acg_page(&self.client, ty, 0).await?;
        let pages = ((total + PAGE_SIZE - 1) / PAGE_SIZE).clamp(1, MAX_PAGES_PER_TYPE);
        let mut all = first;
        if pages > 1 {
            let futures = (1..pages).map(|page| {
                let client = self.client.clone();
                let ty = ty.to_string();
                async move {
                    let (_, assets) = fetch_acg_page(&client, &ty, page * PAGE_SIZE).await?;
                    Ok::<Vec<Value>, anyhow::Error>(assets)
                }
            });
            let results: Vec<Result<Vec<Value>>> = stream::iter(futures)
                .buffer_unordered(PAGE_CONCURRENCY)
                .collect()
                .await;
            for res in results {
                all.extend(res?);
            }
        }
        let items = all
            .iter()
            .filter_map(|value| parse_summary(value, kind))
            .collect();
        Ok(items)
    }
}

async fn fetch_acg_page(client: &reqwest::Client, ty: &str, offset: usize) -> Result<(usize, Vec<Value>)> {
    let mut last_error = String::new();
    for attempt in 0..3u64 {
        match fetch_acg_page_once(client, ty, offset).await {
            Ok(value) => return Ok(value),
            Err(err) => {
                last_error = format!("{err:#}");
                if attempt < 2 {
                    tokio::time::sleep(Duration::from_millis(350 * (attempt + 1))).await;
                }
            }
        }
    }
    bail!("请求 ambientCG 目录失败（{ty} @ {offset}）：{last_error}")
}

async fn fetch_acg_page_once(client: &reqwest::Client, ty: &str, offset: usize) -> Result<(usize, Vec<Value>)> {
    let resp = client
        .get(API_BASE)
        .query(&[
            ("type", ty.to_string()),
            ("limit", PAGE_SIZE.to_string()),
            ("offset", offset.to_string()),
            ("sort", "popular".to_string()),
            ("include", CATALOG_INCLUDE.to_string()),
        ])
        .timeout(Duration::from_secs(45))
        .send()
        .await
        .with_context(|| format!("请求 ambientCG 目录失败（{ty} @ {offset}）"))?;
    let status = resp.status();
    if !status.is_success() {
        bail!("ambientCG 目录接口返回 HTTP {status}（{ty} @ {offset}）");
    }
    let root: Value = resp.json().await.context("解析 ambientCG 目录 JSON 失败")?;
    let total = root
        .get("totalResults")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let assets = root
        .get("assets")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok((total, assets))
}

#[async_trait]
impl AssetProvider for AmbientCgProvider {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: "ambientcg".to_string(),
            name: "ambientCG".to_string(),
            short_name: "ACG".to_string(),
            description: "高质量 CC0 PBR 材质与 3D 模型库，贴图以 ZIP 包分发（内含 Color、NormalGL/DX、Roughness、AO、Displacement、Metalness 等完整通道），模型包含 OBJ/MTL、贴图与工程文件。".to_string(),
            homepage: "https://ambientcg.com/".to_string(),
            license: "CC0 1.0".to_string(),
            license_url: "https://creativecommons.org/publicdomain/zero/1.0/".to_string(),
            kinds: vec![AssetKind::Texture, AssetKind::Model],
            status: "active".to_string(),
            features: vec![
                "公开 API v3，无需密钥".to_string(),
                "材质 / 贴花 / 图集 / 地形贴图目录".to_string(),
                "ZIP 自动解压并识别贴图通道".to_string(),
                "OBJ/MTL 与 PBR 贴图本地预览".to_string(),
            ],
            requires_auth: false,
            auth_configured: true,
            auth_note: String::new(),
        }
    }

    async fn fetch_catalog(&self, kind: AssetKind) -> Result<Vec<AssetSummary>> {
        match kind {
            AssetKind::Texture => {
                let mut items = Vec::new();
                let results = join_all(
                    TEXTURE_TYPES
                        .iter()
                        .map(|ty| self.fetch_type(ty, AssetKind::Texture)),
                )
                .await;
                let mut errors = Vec::new();
                for res in results {
                    match res {
                        Ok(mut list) => items.append(&mut list),
                        Err(e) => errors.push(format!("{e:#}")),
                    }
                }
                if items.is_empty() && !errors.is_empty() {
                    bail!("{}", errors.join("；"));
                }
                if !errors.is_empty() {
                    tracing::warn!("ambientCG 部分贴图类型加载失败：{}", errors.join("；"));
                }
                items.sort_by(|a, b| {
                    b.downloads
                        .cmp(&a.downloads)
                        .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
                });
                Ok(items)
            }
            AssetKind::Model => {
                let mut items = self.fetch_type("3d-model", AssetKind::Model).await?;
                items.sort_by(|a, b| {
                    b.downloads
                        .cmp(&a.downloads)
                        .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
                });
                Ok(items)
            }
        }
    }

    async fn fetch_file_catalog(&self, asset_id: &str, kind: AssetKind) -> Result<FileCatalog> {
        let value = self.fetch_asset(asset_id).await?;
        parse_file_catalog(asset_id, kind, &value)
    }

    async fn resolve_download(&self, req: &ResolveRequest) -> Result<ResolvedDownload> {
        let value = self.fetch_asset(&req.asset_id).await?;
        resolve_from_asset(req, &value)
    }
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::String(s)) => s
            .split_whitespace()
            .map(ToOwned::to_owned)
            .filter(|s| !s.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

fn number_value(value: Option<&Value>) -> u64 {
    match value {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

fn pick_thumbnail(value: &Value) -> String {
    let Some(map) = value.get("thumbnails").and_then(Value::as_object) else {
        return String::new();
    };
    for key in ["512-PNG", "1024-PNG", "256-PNG", "512-JPG-FFFFFF", "1024-JPG-242424"] {
        if let Some(url) = map.get(key).and_then(Value::as_str) {
            if !url.is_empty() {
                return url.to_string();
            }
        }
    }
    map.values()
        .filter_map(Value::as_str)
        .find(|s| !s.is_empty())
        .unwrap_or("")
        .to_string()
}

pub fn parse_summary(value: &Value, kind: AssetKind) -> Option<AssetSummary> {
    let id = value.get("id").and_then(Value::as_str)?.trim().to_string();
    if id.is_empty() {
        return None;
    }
    let asset_type = value
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or(match kind {
            AssetKind::Texture => "material",
            AssetKind::Model => "3d-model",
        })
        .to_ascii_lowercase();
    let name = value
        .get("title")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&id)
        .trim()
        .to_string();
    let description = value
        .get("shortDescription")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| match kind {
            AssetKind::Model => "ambientCG 提供的 CC0 3D 模型包（ZIP 内含 OBJ/MTL、PBR 贴图与工程文件）。".to_string(),
            AssetKind::Texture => "ambientCG 提供的 CC0 PBR 贴图包（ZIP 内含完整贴图通道与工程文件）。".to_string(),
        });

    let pretty = string_list(value.get("prettyTags"));
    let raw_tags = string_list(value.get("tags"));
    let mut tags: Vec<String> = Vec::new();
    for tag in pretty.into_iter().chain(raw_tags) {
        let lower = tag.to_ascii_lowercase();
        if lower.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if !tags.iter().any(|t| t.eq_ignore_ascii_case(&lower)) {
            tags.push(lower);
        }
    }
    tags.truncate(48);

    let mut categories = vec![asset_type.clone()];
    for tag in &tags {
        if categories.len() >= 4 {
            break;
        }
        if KNOWN_CATEGORY_TAGS.contains(&tag.as_str()) && !categories.iter().any(|c| c == tag) {
            categories.push(tag.clone());
        }
    }

    let downloads = parse_downloads(value);
    let mut resolutions: Vec<u32> = downloads
        .iter()
        .filter_map(|d| d.res.as_deref().and_then(res_to_u32))
        .collect();
    resolutions.sort_unstable();
    resolutions.dedup();
    resolutions.reverse();

    let dims = value.get("dimensions").and_then(Value::as_object).map(|dims| {
        let mut out = Vec::new();
        for key in ["width", "height", "depth"] {
            if let Some(v) = dims.get(key).and_then(Value::as_f64) {
                if v > 0.0 {
                    out.push(v);
                }
            }
        }
        out
    }).unwrap_or_default();

    let downloads_count = value
        .get("downloadStatistics")
        .and_then(|s| s.get("total"))
        .map(|v| number_value(Some(v)))
        .unwrap_or(0);

    let source_url = value
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let mut attributes: HashMap<String, Value> = HashMap::new();
    attributes.insert("type".to_string(), Value::String(asset_type));
    if !source_url.is_empty() {
        attributes.insert("source_url".to_string(), Value::String(source_url));
    }

    Some(AssetSummary {
        id,
        provider: "ambientcg".to_string(),
        kind,
        name,
        description,
        thumbnail_url: pick_thumbnail(value),
        categories,
        tags,
        authors: vec!["ambientCG".to_string()],
        downloads: downloads_count,
        max_resolution: resolutions,
        dimensions: dims,
        polycount: None,
        date_published: value
            .get("releaseDate")
            .and_then(Value::as_str)
            .and_then(parse_date_to_unix),
        license: Some("CC0 1.0".to_string()),
        likes: None,
        views: None,
        attributes,
    })
}

#[derive(Debug, Clone)]
pub struct AcgDownload {
    pub attribute: String,
    pub extension: String,
    pub url: String,
    pub size: u64,
    pub res: Option<String>,
    pub format: Option<String>,
    pub quality: Option<String>,
}

fn is_resolution_token(token: &str) -> bool {
    if !token.ends_with('k') || token.len() < 2 || token.len() > 4 {
        return false;
    }
    let digits = &token[..token.len() - 1];
    if !digits.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    matches!(digits.parse::<u32>(), Ok(n) if n >= 1 && n <= 64)
}

fn parse_attribute(attr: &str) -> (Option<String>, Option<String>, Option<String>) {
    let tokens: Vec<&str> = attr.split('-').filter(|s| !s.is_empty()).collect();
    let mut res = None;
    let mut quality = None;
    let mut fmt_parts = Vec::new();
    for (idx, token) in tokens.iter().enumerate() {
        let lower = token.to_ascii_lowercase();
        if is_resolution_token(&lower) {
            if res.is_none() {
                res = Some(lower);
            }
            continue;
        }
        if idx == 0
            && tokens.len() >= 3
            && lower.len() <= 3
            && lower.chars().all(|c| c.is_ascii_alphabetic())
            && quality.is_none()
        {
            quality = Some(lower);
            continue;
        }
        fmt_parts.push(lower);
    }
    let format = if fmt_parts.is_empty() {
        None
    } else {
        Some(fmt_parts.join("_"))
    };
    (res, format, quality)
}

fn res_to_u32(res: &str) -> Option<u32> {
    let lower = res.to_ascii_lowercase();
    let digits = lower.strip_suffix('k')?;
    let n: u32 = digits.parse().ok()?;
    if n == 0 || n > 64 {
        return None;
    }
    Some(n.saturating_mul(1024))
}

fn parse_downloads(value: &Value) -> Vec<AcgDownload> {
    let Some(arr) = value.get("downloads").and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|entry| {
            let attribute = entry
                .get("attributes")
                .or_else(|| entry.get("attribute"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let url = entry.get("url").and_then(Value::as_str)?.to_string();
            if attribute.is_empty() || url.is_empty() {
                return None;
            }
            let (res, format, quality) = parse_attribute(&attribute);
            Some(AcgDownload {
                attribute,
                extension: entry
                    .get("extension")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_ascii_lowercase(),
                url,
                size: number_value(entry.get("size")),
                res,
                format,
                quality,
            })
        })
        .collect()
}

fn format_rank(fmt: &str) -> u8 {
    match fmt {
        "png" => 0,
        "jpg" | "jpeg" => 1,
        "exr" => 2,
        "tif" | "tiff" => 3,
        "hdr" => 4,
        _ => 9,
    }
}

fn quality_rank(q: &str) -> u8 {
    match q {
        "sq" => 0,
        "std" => 1,
        "hq" => 2,
        "lq" => 3,
        _ => 9,
    }
}

fn quality_label(q: &str) -> String {
    match q {
        "lq" => "轻量 LQ".to_string(),
        "sq" => "标准 SQ".to_string(),
        "hq" => "高精 HQ".to_string(),
        other => other.to_ascii_uppercase(),
    }
}

fn estimate_texture_files(value: &Value) -> usize {
    let maps = string_list(value.get("maps"));
    if maps.is_empty() {
        return 1;
    }
    let mut count = maps.len();
    if maps.iter().any(|m| m.eq_ignore_ascii_case("normal")) {
        // Both NormalGL and NormalDX are included in ambientCG packages.
        count += 1;
    }
    // Preview image is also included.
    count + 1
}

fn download_filename(dl: &AcgDownload, asset_id: &str, res: &str, format: &str) -> String {
    if let Ok(parsed) = reqwest::Url::parse(&dl.url) {
        for (key, value) in parsed.query_pairs() {
            if key == "file" && !value.is_empty() {
                let candidate = value.rsplit('/').next().unwrap_or(&value).to_string();
                if let Ok(safe) = super::sanitize_relative_path(&candidate) {
                    return safe;
                }
            }
        }
    }
    filename_from_url(&dl.url).unwrap_or_else(|_| {
        format!(
            "{asset_id}_{}-{}.zip",
            res.to_ascii_uppercase(),
            format.to_ascii_uppercase()
        )
    })
}

pub fn parse_file_catalog(asset_id: &str, kind: AssetKind, value: &Value) -> Result<FileCatalog> {
    let downloads = parse_downloads(value);
    let resolutions: Vec<ResolutionFiles> = match kind {
        AssetKind::Texture => {
            let mut by_res: BTreeMap<String, Vec<&AcgDownload>> = BTreeMap::new();
            for d in &downloads {
                if d.extension != "zip" {
                    continue;
                }
                let (Some(res), Some(fmt)) = (d.res.clone(), d.format.clone()) else {
                    continue;
                };
                if fmt != "png" && fmt != "jpg" && fmt != "jpeg" && fmt != "exr" && fmt != "tif" && fmt != "tiff" {
                    continue;
                }
                by_res.entry(res).or_default().push(d);
            }
            let expected_files = estimate_texture_files(value);
            let mut keys: Vec<String> = by_res.keys().cloned().collect();
            keys.sort_by(|a, b| {
                res_to_u32(a)
                    .unwrap_or(u32::MAX)
                    .cmp(&res_to_u32(b).unwrap_or(u32::MAX))
                    .then_with(|| a.cmp(b))
            });
            keys.into_iter()
                .filter_map(|res| {
                    let mut list = by_res.remove(&res)?;
                    list.sort_by(|a, b| {
                        format_rank(a.format.as_deref().unwrap_or(""))
                            .cmp(&format_rank(b.format.as_deref().unwrap_or("")))
                            .then_with(|| b.size.cmp(&a.size))
                    });
                    let mut seen = HashSet::new();
                    let mut formats = Vec::new();
                    for d in list {
                        let Some(fmt) = d.format.clone() else { continue };
                        if !seen.insert(fmt.clone()) {
                            continue;
                        }
                        formats.push(FileFormatOption {
                            id: fmt.clone(),
                            label: fmt.to_ascii_uppercase(),
                            size: d.size,
                            file_count: expected_files.max(1),
                        });
                    }
                    if formats.is_empty() {
                        return None;
                    }
                    Some(ResolutionFiles {
                        label: res.to_ascii_uppercase(),
                        id: res,
                        groups: vec![FileGroup {
                            id: "package".to_string(),
                            label: "完整贴图包 · 全部通道（ZIP）".to_string(),
                            recommended: true,
                            formats,
                        }],
                    })
                })
                .collect()
        }
        AssetKind::Model => {
            let mut by_res: BTreeMap<String, Vec<&AcgDownload>> = BTreeMap::new();
            for d in &downloads {
                if d.extension != "zip" {
                    continue;
                }
                let (Some(res), Some(_fmt)) = (d.res.clone(), d.format.clone()) else {
                    continue;
                };
                by_res.entry(res).or_default().push(d);
            }
            let mut keys: Vec<String> = by_res.keys().cloned().collect();
            keys.sort_by(|a, b| {
                res_to_u32(a)
                    .unwrap_or(u32::MAX)
                    .cmp(&res_to_u32(b).unwrap_or(u32::MAX))
                    .then_with(|| a.cmp(b))
            });
            keys.into_iter()
                .filter_map(|res| {
                    let list = by_res.remove(&res)?;
                    let mut groups: Vec<FileGroup> = Vec::new();
                    let mut seen = HashSet::new();
                    for d in list {
                        let fmt = d.format.clone().unwrap_or_default();
                        let quality = d.quality.clone().unwrap_or_else(|| "std".to_string());
                        if fmt.is_empty() {
                            continue;
                        }
                        let gid = format!("{quality}_{fmt}");
                        if !seen.insert(gid.clone()) {
                            continue;
                        }
                        groups.push(FileGroup {
                            id: gid.clone(),
                            label: format!("{} · {} 贴图（ZIP）", quality_label(&quality), fmt.to_ascii_uppercase()),
                            recommended: quality == "sq" && fmt == "png",
                            formats: vec![FileFormatOption {
                                id: gid,
                                label: format!("{} / {}", quality.to_ascii_uppercase(), fmt.to_ascii_uppercase()),
                                size: d.size,
                                file_count: 1,
                            }],
                        });
                    }
                    if groups.is_empty() {
                        return None;
                    }
                    groups.sort_by(|a, b| {
                        let parse = |g: &FileGroup| {
                            let mut parts = g.id.splitn(2, '_');
                            let q = parts.next().unwrap_or("");
                            let f = parts.next().unwrap_or("");
                            (quality_rank(q), format_rank(f), g.id.clone())
                        };
                        parse(a).cmp(&parse(b))
                    });
                    if !groups.iter().any(|g| g.recommended) {
                        let idx = groups
                            .iter()
                            .position(|g| g.id.ends_with("_png"))
                            .unwrap_or(0);
                        groups[idx].recommended = true;
                    }
                    Some(ResolutionFiles {
                        label: res.to_ascii_uppercase(),
                        id: res,
                        groups,
                    })
                })
                .collect()
        }
    };

    if resolutions.is_empty() {
        bail!("资源 {asset_id} 没有可用的下载配置");
    }

    Ok(FileCatalog {
        asset_id: asset_id.to_string(),
        provider: "ambientcg".to_string(),
        kind,
        resolutions,
    })
}

fn split_model_format(format: &str) -> (String, String) {
    match format.rsplit_once('_') {
        Some((q, f)) => (q.to_string(), f.to_string()),
        None => (String::new(), format.to_string()),
    }
}

pub fn resolve_from_asset(req: &ResolveRequest, value: &Value) -> Result<ResolvedDownload> {
    let downloads = parse_downloads(value);
    let resolution = req.resolution.trim().to_ascii_lowercase();
    let format = req.format.trim().to_ascii_lowercase();
    if resolution.is_empty() || format.is_empty() {
        bail!("分辨率与格式不能为空");
    }
    let asset_id = req
        .asset_id
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect::<String>();

    match req.kind {
        AssetKind::Texture => {
            if !req.groups.is_empty() && !req.groups.iter().any(|g| g == "package") {
                bail!("ambientCG 贴图以完整 ZIP 包分发，不支持单独下载某个通道");
            }
            let dl = downloads
                .iter()
                .find(|d| {
                    d.extension == "zip"
                        && d.res.as_deref() == Some(resolution.as_str())
                        && d.format.as_deref() == Some(format.as_str())
                })
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "ambientCG 资源不支持 {} / {}",
                        resolution.to_ascii_uppercase(),
                        format.to_ascii_uppercase()
                    )
                })?;
            let rel_path = download_filename(dl, &asset_id, &resolution, &format);
            let archive = if dl.extension == "zip" {
                Some(ArchivePlan {
                    keep_extensions: TEXTURE_ARCHIVE_EXTS.iter().map(|s| s.to_string()).collect(),
                    keep_archive: false,
                    strip_components: 0,
                })
            } else {
                None
            };
            Ok(ResolvedDownload {
                kind: AssetKind::Texture,
                resolution,
                format,
                groups: vec!["package".to_string()],
                files: vec![ResolvedFile {
                    rel_path,
                    url: dl.url.clone(),
                    size: dl.size,
                    md5: String::new(),
                    group: "package".to_string(),
                    archive,
                    auth: None,
                    referer: None,
                }],
            })
        }
        AssetKind::Model => {
            let (quality, fmt) = split_model_format(&format);
            let mut candidates: Vec<&AcgDownload> = downloads
                .iter()
                .filter(|d| {
                    d.extension == "zip"
                        && d.res.as_deref() == Some(resolution.as_str())
                        && d.format.as_deref() == Some(fmt.as_str())
                })
                .collect();
            if !quality.is_empty() {
                if quality == "std" {
                    candidates.retain(|d| d.quality.is_none() || d.quality.as_deref() == Some("std"));
                } else {
                    candidates.retain(|d| d.quality.as_deref() == Some(quality.as_str()));
                }
            }
            if candidates.is_empty() {
                bail!(
                    "ambientCG 模型不支持 {} / {}",
                    resolution.to_ascii_uppercase(),
                    format.to_ascii_uppercase()
                );
            }
            // Prefer a deterministic quality order when the request carries no quality.
            candidates.sort_by_key(|d| quality_rank(d.quality.as_deref().unwrap_or("std")));
            let dl = candidates[0];
            let actual_quality = dl.quality.clone().unwrap_or_else(|| "std".to_string());
            let group_id = if quality.is_empty() {
                format!("{actual_quality}_{fmt}")
            } else {
                format.clone()
            };
            let rel_path = download_filename(dl, &asset_id, &resolution, &format);
            let archive = if dl.extension == "zip" {
                Some(ArchivePlan {
                    keep_extensions: MODEL_ARCHIVE_EXTS.iter().map(|s| s.to_string()).collect(),
                    keep_archive: false,
                    strip_components: 0,
                })
            } else {
                None
            };
            Ok(ResolvedDownload {
                kind: AssetKind::Model,
                resolution,
                format: group_id.clone(),
                groups: vec![group_id.clone()],
                files: vec![ResolvedFile {
                    rel_path,
                    url: dl.url.clone(),
                    size: dl.size,
                    md5: String::new(),
                    group: group_id,
                    archive,
                    auth: None,
                    referer: None,
                }],
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_resolution_format_quality_attributes() {
        assert_eq!(
            parse_attribute("4K-PNG"),
            (Some("4k".into()), Some("png".into()), None)
        );
        assert_eq!(
            parse_attribute("LQ-2K-JPG"),
            (Some("2k".into()), Some("jpg".into()), Some("lq".into()))
        );
        assert_eq!(res_to_u32("4k"), Some(4096));
        assert_eq!(res_to_u32("8K"), Some(8192));
        assert_eq!(res_to_u32("abc"), None);
    }

    #[test]
    fn parses_texture_catalog_and_resolves_zip() {
        let raw = json!({
            "id": "Sign027A",
            "title": "Sign 027 A",
            "type": "material",
            "tags": ["sign", "traffic"],
            "prettyTags": ["traffic"],
            "downloads": [
                {"attributes":"1K-PNG","extension":"zip","url":"https://ambientcg.com/get?file=Sign027A_1K-PNG.zip","size":1234},
                {"attributes":"4K-PNG","extension":"zip","url":"https://ambientcg.com/get?file=Sign027A_4K-PNG.zip","size":5678},
                {"attributes":"4K-JPG","extension":"zip","url":"https://ambientcg.com/get?file=Sign027A_4K-JPG.zip","size":900}
            ],
            "thumbnails": {"512-PNG": "https://example.com/thumb.png"},
            "maps": ["color", "displacement", "normal", "roughness", "metalness"],
            "releaseDate": "2026-12-19",
            "shortDescription": "",
            "url": "https://ambientcg.com/a/Sign027A",
            "downloadStatistics": {"total": 251}
        });
        let summary = parse_summary(&raw, AssetKind::Texture).unwrap();
        assert_eq!(summary.provider, "ambientcg");
        assert_eq!(summary.max_resolution, vec![4096, 1024]);
        assert_eq!(summary.downloads, 251);
        assert_eq!(summary.date_published, Some(1_797_638_400));
        assert!(summary.categories.contains(&"material".to_string()));

        let catalog = parse_file_catalog("Sign027A", AssetKind::Texture, &raw).unwrap();
        assert_eq!(catalog.resolutions.len(), 2);
        assert_eq!(catalog.resolutions[0].id, "1k");
        assert_eq!(catalog.resolutions[1].id, "4k");
        let group = &catalog.resolutions[1].groups[0];
        assert_eq!(group.id, "package");
        assert_eq!(group.formats[0].id, "png");
        assert_eq!(group.formats[0].size, 5678);
        assert_eq!(group.formats[0].file_count, 7);

        let resolved = resolve_from_asset(
            &ResolveRequest {
                asset_id: "Sign027A".into(),
                kind: AssetKind::Texture,
                resolution: "4k".into(),
                format: "png".into(),
                groups: vec!["package".into()],
            },
            &raw,
        )
        .unwrap();
        assert_eq!(resolved.files.len(), 1);
        assert_eq!(resolved.files[0].rel_path, "Sign027A_4K-PNG.zip");
        assert!(resolved.files[0].archive.is_some());
    }

    #[test]
    fn parses_model_package_groups_and_resolves() {
        let raw = json!({
            "id": "3DApple002",
            "title": "3D Apple 002",
            "type": "3d-model",
            "downloads": [
                {"attributes":"LQ-1K-JPG","extension":"zip","url":"https://ambientcg.com/get?file=3DApple002_LQ-1K-JPG.zip","size":100},
                {"attributes":"SQ-4K-PNG","extension":"zip","url":"https://ambientcg.com/get?file=3DApple002_SQ-4K-PNG.zip","size":25567838},
                {"attributes":"HQ-4K-PNG","extension":"zip","url":"https://ambientcg.com/get?file=3DApple002_HQ-4K-PNG.zip","size":300}
            ],
            "thumbnails": {"512-PNG": "https://example.com/thumb.png"}
        });
        let catalog = parse_file_catalog("3DApple002", AssetKind::Model, &raw).unwrap();
        assert_eq!(catalog.resolutions.len(), 2);
        let res4 = catalog.resolutions.iter().find(|r| r.id == "4k").unwrap();
        let recommended = res4.groups.iter().find(|g| g.recommended).unwrap();
        assert_eq!(recommended.id, "sq_png");
        let resolved = resolve_from_asset(
            &ResolveRequest {
                asset_id: "3DApple002".into(),
                kind: AssetKind::Model,
                resolution: "4k".into(),
                format: "sq_png".into(),
                groups: vec!["sq_png".into()],
            },
            &raw,
        )
        .unwrap();
        assert_eq!(resolved.files[0].rel_path, "3DApple002_SQ-4K-PNG.zip");
        assert_eq!(resolved.files[0].size, 25_567_838);
        assert!(resolved.files[0].archive.is_some());
    }
}