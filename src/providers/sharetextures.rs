use super::{
    filename_from_url, model_archive_plan, parse_date_to_unix, probe_content_length,
    texture_archive_plan, AssetProvider, BROWSER_UA,
};
use crate::models::*;
use anyhow::{anyhow, bail, Context, Result};
use async_trait::async_trait;
use futures_util::future::join_all;
use futures_util::stream::{self, StreamExt};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const SITE: &str = "https://www.sharetextures.com";
const API_ITEMS: &str = "https://api2.sharetextures.com/api/v0/for-frontend/items";
const IMAGES: &str = "https://images.sharetextures.com";

#[derive(Debug, Clone)]
struct DownloadDef {
    resolution: String,
    resolution_label: String,
    group_id: String,
    group_label: String,
    format_id: String,
    format_label: String,
    recommended: bool,
    url: String,
}

pub struct ShareTexturesProvider {
    client: reqwest::Client,
    details: Mutex<HashMap<String, (Instant, Value)>>,
    paths: Mutex<HashMap<String, String>>,
}

impl ShareTexturesProvider {
    pub fn new(client: reqwest::Client) -> Self {
        Self {
            client,
            details: Mutex::new(HashMap::new()),
            paths: Mutex::new(HashMap::new()),
        }
    }

    fn cache_key(kind: AssetKind, slug: &str) -> String {
        format!("{}:{slug}", kind.as_str())
    }

    async fn get_json(&self, url: &str) -> Result<Value> {
        let mut last_error = None;
        for attempt in 0..3 {
            let resp = self
                .client
                .get(url)
                .timeout(Duration::from_secs(40))
                .header(reqwest::header::USER_AGENT, BROWSER_UA)
                .header(reqwest::header::ACCEPT, "application/json, text/plain, */*")
                .send()
                .await;
            match resp {
                Ok(resp) if resp.status().is_success() => match resp.json::<Value>().await {
                    Ok(value) => return Ok(value),
                    Err(err) => last_error = Some(anyhow!("解析 JSON 失败：{err}")),
                },
                Ok(resp) => last_error = Some(anyhow!("API 返回 HTTP {}", resp.status().as_u16())),
                Err(err) => last_error = Some(anyhow!("请求失败：{err}")),
            }
            if attempt < 2 {
                tokio::time::sleep(Duration::from_millis(700 * (attempt as u64 + 1))).await;
            }
        }
        Err(last_error.unwrap_or_else(|| anyhow!("请求 ShareTextures API 失败")))
    }

    async fn get_html(&self, url: &str) -> Result<String> {
        let mut last_error = None;
        for attempt in 0..3 {
            let resp = self
                .client
                .get(url)
                .timeout(Duration::from_secs(35))
                .header(reqwest::header::USER_AGENT, BROWSER_UA)
                .header(reqwest::header::ACCEPT, "text/html,application/xhtml+xml")
                .send()
                .await;
            match resp {
                Ok(resp) if resp.status().is_success() => match resp.text().await {
                    Ok(text) => return Ok(text),
                    Err(err) => last_error = Some(anyhow!("读取响应失败：{err}")),
                },
                Ok(resp) => last_error = Some(anyhow!("站点返回 HTTP {}", resp.status().as_u16())),
                Err(err) => last_error = Some(anyhow!("请求失败：{err}")),
            }
            if attempt < 2 {
                tokio::time::sleep(Duration::from_millis(500 * (attempt as u64 + 1))).await;
            }
        }
        Err(last_error.unwrap_or_else(|| anyhow!("请求 ShareTextures 失败")))
    }

    async fn fetch_page(
        &self,
        kind: AssetKind,
        page: usize,
    ) -> Result<(Vec<Value>, usize)> {
        let item_type = kind.plural();
        let url = format!("{API_ITEMS}?itemType={item_type}&page={page}&perPage=100");
        let value = self.get_json(&url).await?;
        if value.get("success").and_then(Value::as_bool) == Some(false) {
            bail!("ShareTextures API 返回失败：{value}");
        }
        let data = value.get("data").context("API 响应缺少 data")?;
        let items = data
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let total_page = data
            .pointer("/pagination/totalPage")
            .and_then(Value::as_u64)
            .unwrap_or(1) as usize;
        Ok((items, total_page.max(1)))
    }

    async fn path_for(&self, kind: AssetKind, slug: &str) -> Result<String> {
        let key = Self::cache_key(kind, slug);
        if let Ok(guard) = self.paths.lock() {
            if let Some(path) = guard.get(&key) {
                return Ok(path.clone());
            }
        }
        let url = format!(
            "{API_ITEMS}?itemType={}&page=1&perPage=20&slug={}",
            kind.plural(),
            urlencoding::encode(slug)
        );
        let value = self.get_json(&url).await?;
        let items = value
            .pointer("/data/items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let exact = items
            .iter()
            .find(|item| item.get("slug").and_then(Value::as_str) == Some(slug))
            .or_else(|| items.first())
            .context("未在 ShareTextures 中找到该资源")?;
        let category = exact
            .pointer("/category/slug")
            .and_then(Value::as_str)
            .unwrap_or("all");
        let path = format!("/{}/{}/{}", kind.plural(), category, slug);
        if let Ok(mut guard) = self.paths.lock() {
            guard.insert(key, path.clone());
        }
        Ok(path)
    }

    async fn detail(&self, kind: AssetKind, slug: &str) -> Result<Value> {
        let key = Self::cache_key(kind, slug);
        if let Ok(guard) = self.details.lock() {
            if let Some((at, value)) = guard.get(&key) {
                if at.elapsed() < Duration::from_secs(900) {
                    return Ok(value.clone());
                }
            }
        }
        let path = self.path_for(kind, slug).await?;
        let url = format!("{SITE}{path}");
        let html = self.get_html(&url).await?;
        let detail = parse_detail_html(&html)?;
        if let Ok(mut guard) = self.details.lock() {
            guard.insert(key, (Instant::now(), detail.clone()));
        }
        Ok(detail)
    }

    async fn resolve_defs(&self, kind: AssetKind, slug: &str) -> Result<Vec<DownloadDef>> {
        let detail = self.detail(kind, slug).await?;
        let defs = extract_download_defs(kind, &detail);
        if defs.is_empty() {
            bail!("该 ShareTextures 资源没有可用的直接下载链接");
        }
        Ok(defs)
    }
}

#[async_trait]
impl AssetProvider for ShareTexturesProvider {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: "sharetextures".to_string(),
            name: "ShareTextures".to_string(),
            short_name: "ST".to_string(),
            description:
                "免费 CC0 PBR 贴图与 3D 模型社区，贴图提供 1K / 2K / 4K 全通道贴图包（PNG / JPG），模型提供 Blender / FBX 源文件与 1K–4K 贴图包。"
                    .to_string(),
            homepage: "https://www.sharetextures.com/textures".to_string(),
            license: "CC0 1.0".to_string(),
            license_url: "https://creativecommons.org/publicdomain/zero/1.0/".to_string(),
            kinds: vec![AssetKind::Texture, AssetKind::Model],
            status: "ready".to_string(),
            features: vec![
                "CC0 免账号".to_string(),
                "1K / 2K / 4K 全通道贴图包".to_string(),
                "贴图 + 模型双类型".to_string(),
                "ZIP 整包自动解压".to_string(),
            ],
            requires_auth: false,
            auth_configured: true,
            auth_note: String::new(),
        }
    }

    async fn fetch_catalog(&self, kind: AssetKind) -> Result<Vec<AssetSummary>> {
        let (first_items, total_pages) = self.fetch_page(kind, 1).await?;
        let mut raw_items = first_items;
        let capped_pages = total_pages.min(64);
        if capped_pages > 1 {
            let pages: Vec<usize> = (2..=capped_pages).collect();
            let fetched: Vec<(usize, Result<(Vec<Value>, usize)>)> = stream::iter(pages)
                .map(|p| async move { (p, self.fetch_page(kind, p).await) })
                .buffer_unordered(4)
                .collect()
                .await;
            let mut rest = Vec::new();
            for (p, res) in fetched {
                match res {
                    Ok((items, _)) => rest.extend(items),
                    Err(err) => tracing::warn!(page = p, "ShareTextures 目录页抓取失败：{err}"),
                }
            }
            raw_items.extend(rest);
        }
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        for raw in raw_items {
            if let Some(summary) = summary_from_item(kind, &raw) {
                if seen.insert(summary.id.clone()) {
                    if let Some(cat) = raw.pointer("/category/slug").and_then(Value::as_str) {
                        let path = format!("/{}/{}/{}", kind.plural(), cat, summary.id);
                        if let Ok(mut guard) = self.paths.lock() {
                            guard.insert(Self::cache_key(kind, &summary.id), path);
                        }
                    }
                    items.push(summary);
                }
            }
        }
        if items.is_empty() {
            bail!("ShareTextures 目录解析为空，站点接口可能已变化");
        }
        Ok(items)
    }

    async fn fetch_file_catalog(&self, asset_id: &str, kind: AssetKind) -> Result<FileCatalog> {
        let defs = self.resolve_defs(kind, asset_id).await?;
        let header_pairs = [
            (reqwest::header::USER_AGENT.as_str(), BROWSER_UA),
            (reqwest::header::REFERER.as_str(), SITE),
        ];
        let sizes_futures = defs.iter().map(|d| {
            let url = d.url.clone();
            let client = self.client.clone();
            async move {
                let size = probe_content_length(&client, &url, &header_pairs).await;
                (url, size)
            }
        });
        let sizes: HashMap<String, u64> = join_all(sizes_futures).await.into_iter().collect();

        let mut resolution_ids: Vec<String> = Vec::new();
        for d in &defs {
            if !resolution_ids.contains(&d.resolution) {
                resolution_ids.push(d.resolution.clone());
            }
        }
        let mut resolutions = Vec::new();
        for res_id in resolution_ids {
            let entries: Vec<&DownloadDef> = defs.iter().filter(|d| d.resolution == res_id).collect();
            if entries.is_empty() {
                continue;
            }
            let label = entries[0].resolution_label.clone();
            let is_model_source = kind == AssetKind::Model && res_id == "source";
            let groups = if is_model_source {
                entries
                    .iter()
                    .map(|d| FileGroup {
                        id: d.group_id.clone(),
                        label: d.group_label.clone(),
                        recommended: d.recommended,
                        formats: vec![FileFormatOption {
                            id: d.format_id.clone(),
                            label: d.format_label.clone(),
                            size: *sizes.get(&d.url).unwrap_or(&0),
                            file_count: 1,
                        }],
                    })
                    .collect()
            } else {
                let first = entries[0];
                vec![FileGroup {
                    id: first.group_id.clone(),
                    label: first.group_label.clone(),
                    recommended: true,
                    formats: vec![FileFormatOption {
                        id: first.format_id.clone(),
                        label: first.format_label.clone(),
                        size: *sizes.get(&first.url).unwrap_or(&0),
                        file_count: 1,
                    }],
                }]
            };
            resolutions.push(ResolutionFiles {
                id: res_id,
                label,
                groups,
            });
        }
        Ok(FileCatalog {
            asset_id: asset_id.to_string(),
            provider: "sharetextures".to_string(),
            kind,
            resolutions,
        })
    }

    async fn resolve_download(&self, req: &ResolveRequest) -> Result<ResolvedDownload> {
        let defs = self.resolve_defs(req.kind, &req.asset_id).await?;
        let res = req.resolution.trim().to_ascii_lowercase();
        let chosen = if req.kind == AssetKind::Texture {
            let wanted = res.trim_end_matches('k').parse::<u32>().ok();
            defs.iter().find(|d| {
                d.resolution.eq_ignore_ascii_case(&format!("{res}"))
                    || wanted.map(|n| d.resolution == format!("{n}k")).unwrap_or(false)
            })
        } else if res == "source" {
            let fmt = req.format.trim().to_ascii_lowercase();
            defs.iter()
                .find(|d| d.resolution == "source" && d.format_id.eq_ignore_ascii_case(&fmt))
                .or_else(|| defs.iter().find(|d| d.resolution == "source"))
        } else {
            let wanted = res.trim_end_matches('k').parse::<u32>().ok();
            defs.iter().find(|d| {
                d.format_id == "zip"
                    && (d.resolution.eq_ignore_ascii_case(&res)
                        || wanted.map(|n| d.resolution == format!("{n}k")).unwrap_or(false))
            })
        };
        let Some(def) = chosen else {
            bail!("该 ShareTextures 资源不提供所选分辨率 / 格式");
        };
        let url = def.url.clone();
        let rel_path = filename_from_url(&url)?;
        let size = probe_content_length(
            &self.client,
            &url,
            &[
                (reqwest::header::USER_AGENT.as_str(), BROWSER_UA),
                (reqwest::header::REFERER.as_str(), SITE),
            ],
        )
        .await;
        if req.kind == AssetKind::Texture {
            let n = def.resolution.trim_end_matches('k').to_string();
            Ok(ResolvedDownload {
                kind: AssetKind::Texture,
                resolution: format!("{n}k"),
                format: "png".to_string(),
                groups: vec!["all".to_string()],
                files: vec![ResolvedFile {
                    rel_path,
                    url,
                    size,
                    md5: String::new(),
                    group: "all".to_string(),
                    archive: Some(texture_archive_plan()),
                    auth: None,
                    referer: Some(format!("{SITE}/")),
                }],
            })
        } else if def.resolution == "source" {
            Ok(ResolvedDownload {
                kind: AssetKind::Model,
                resolution: "source".to_string(),
                format: def.format_id.clone(),
                groups: vec![def.format_id.clone()],
                files: vec![ResolvedFile {
                    rel_path,
                    url,
                    size,
                    md5: String::new(),
                    group: def.format_id.clone(),
                    archive: None,
                    auth: None,
                    referer: Some(format!("{SITE}/")),
                }],
            })
        } else {
            Ok(ResolvedDownload {
                kind: AssetKind::Model,
                resolution: def.resolution.clone(),
                format: "zip".to_string(),
                groups: vec!["zip".to_string()],
                files: vec![ResolvedFile {
                    rel_path,
                    url,
                    size,
                    md5: String::new(),
                    group: "zip".to_string(),
                    archive: Some(model_archive_plan()),
                    auth: None,
                    referer: Some(format!("{SITE}/")),
                }],
            })
        }
    }
}

fn summary_from_item(kind: AssetKind, item: &Value) -> Option<AssetSummary> {
    let slug = item.get("slug").and_then(Value::as_str)?.trim().to_string();
    if slug.is_empty() {
        return None;
    }
    let title = item
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&slug)
        .to_string();
    let category_name = item
        .pointer("/category/name")
        .and_then(Value::as_str)
        .unwrap_or("Textures")
        .to_string();
    let category_slug = item
        .pointer("/category/slug")
        .and_then(Value::as_str)
        .unwrap_or("all");
    let thumb_key = item
        .pointer("/previewImage1/thumbObjectKey")
        .and_then(Value::as_str)
        .or_else(|| item.pointer("/previewImage1/originalObjectKey").and_then(Value::as_str))
        .unwrap_or("");
    let thumbnail_url = if thumb_key.starts_with("http") {
        thumb_key.to_string()
    } else if thumb_key.is_empty() {
        String::new()
    } else {
        format!("{IMAGES}/{}", thumb_key.trim_start_matches('/'))
    };
    let mut categories = vec![category_name];
    categories.push(if kind == AssetKind::Texture {
        "Textures".to_string()
    } else {
        "Models".to_string()
    });
    let mut tags: Vec<String> = item
        .get("tagNames")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if let Some(array) = item.get("tagDetails").and_then(Value::as_array) {
        for tag in array {
            if let Some(name) = tag.get("name").and_then(Value::as_str) {
                tags.push(name.trim().to_lowercase());
            }
        }
    }
    tags.sort();
    tags.dedup();
    let date_published = item
        .get("publishDate")
        .and_then(Value::as_str)
        .and_then(parse_date_to_unix);
    let source_url = format!("{SITE}/{}/{category_slug}/{slug}", kind.plural());
    let mut attributes = HashMap::new();
    attributes.insert("source_url".to_string(), json!(source_url));
    Some(AssetSummary {
        id: slug.clone(),
        provider: "sharetextures".to_string(),
        kind,
        name: title.clone(),
        description: if kind == AssetKind::Texture {
            format!("{title}：ShareTextures 免费 CC0 PBR 材质，提供 1K / 2K / 4K 全通道贴图包（PNG / JPG 通道）。")
        } else {
            format!("{title}：ShareTextures 免费 CC0 3D 模型，提供 Blender / FBX 源文件与 1K–4K 贴图包。")
        },
        thumbnail_url,
        categories,
        tags,
        authors: vec!["ShareTextures".to_string()],
        downloads: item.get("downloadCount").and_then(Value::as_u64).unwrap_or(0),
        max_resolution: if kind == AssetKind::Texture {
            vec![4096, 4096]
        } else {
            Vec::new()
        },
        dimensions: Vec::new(),
        polycount: None,
        date_published,
        license: Some("CC0 1.0".to_string()),
        likes: item.get("likeCount").and_then(Value::as_u64),
        views: None,
        attributes,
    })
}

fn find_download_container(value: &Value) -> Option<&Value> {
    fn direct_link_count(value: &Value) -> usize {
        value
            .get("downloadLinks")
            .and_then(Value::as_array)
            .map(|links| {
                links
                    .iter()
                    .filter(|link| {
                        link.get("value")
                            .and_then(Value::as_str)
                            .map(|u| u.starts_with("http") && !u.contains("drive.google.com"))
                            .unwrap_or(false)
                    })
                    .count()
            })
            .unwrap_or(0)
    }
    fn walk<'a>(value: &'a Value, min_direct: usize, require_non_empty: bool) -> Option<&'a Value> {
        match value {
            Value::Object(map) => {
                if let Some(links) = map.get("downloadLinks").and_then(Value::as_array) {
                    if (!require_non_empty || !links.is_empty()) && direct_link_count(value) >= min_direct {
                        return Some(value);
                    }
                }
                for child in map.values() {
                    if let Some(found) = walk(child, min_direct, require_non_empty) {
                        return Some(found);
                    }
                }
                None
            }
            Value::Array(items) => {
                for item in items {
                    if let Some(found) = walk(item, min_direct, require_non_empty) {
                        return Some(found);
                    }
                }
                None
            }
            _ => None,
        }
    }
    walk(value, 1, true)
        .or_else(|| walk(value, 0, true))
        .or_else(|| walk(value, 0, false))
}

fn parse_detail_html(html: &str) -> Result<Value> {
    let next_re = Regex::new(r#"(?s)<script id="__NEXT_DATA__" type="application/json">(.*?)</script>"#)?;
    let raw = next_re
        .captures(html)
        .map(|c| c[1].trim().to_string())
        .context("ShareTextures 页面缺少 __NEXT_DATA__")?;
    let root: Value = serde_json::from_str(&raw)?;
    find_download_container(&root)
        .cloned()
        .context("未找到下载链接数据")
}

fn extract_download_defs(kind: AssetKind, detail: &Value) -> Vec<DownloadDef> {
    let links = detail
        .get("downloadLinks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let k_re = Regex::new(r#"(?i)(\d+)\s*K"#).unwrap();
    let mut defs: Vec<DownloadDef> = Vec::new();
    for link in links {
        let title = link
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let raw_url = link
            .get("value")
            .or_else(|| link.get("url"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if raw_url.is_empty() || raw_url.contains("drive.google.com") {
            continue;
        }
        let url = if raw_url.starts_with("http") {
            raw_url.to_string()
        } else if raw_url.starts_with('/') {
            format!("{SITE}{raw_url}")
        } else {
            continue;
        };
        let lower = title.to_ascii_lowercase();
        if kind == AssetKind::Texture {
            if let Some(cap) = k_re.captures(title) {
                if let Ok(n) = cap[1].parse::<u32>() {
                    let res = format!("{n}k");
                    if defs.iter().any(|d| d.resolution == res) {
                        continue;
                    }
                    defs.push(DownloadDef {
                        resolution: res,
                        resolution_label: format!("{n}K"),
                        group_id: "all".to_string(),
                        group_label: "全通道贴图包 · PNG / JPG（ZIP）".to_string(),
                        format_id: "png".to_string(),
                        format_label: "PNG · 整包 ZIP".to_string(),
                        recommended: true,
                        url,
                    });
                }
            }
            continue;
        }
        if lower.contains("texture") || k_re.is_match(title) {
            if let Some(cap) = k_re.captures(title) {
                if let Ok(n) = cap[1].parse::<u32>() {
                    let res = format!("{n}k");
                    if defs.iter().any(|d| d.resolution == res) {
                        continue;
                    }
                    defs.push(DownloadDef {
                        resolution: res,
                        resolution_label: format!("{n}K 贴图包"),
                        group_id: "zip".to_string(),
                        group_label: format!("{n}K 贴图包（ZIP）"),
                        format_id: "zip".to_string(),
                        format_label: "ZIP 整包".to_string(),
                        recommended: true,
                        url,
                    });
                }
            }
            continue;
        }
        let fmt = if lower.contains("blender") {
            Some(("blend", "Blender", "Blender 工程 · .blend"))
        } else if lower.contains("fbx") {
            Some(("fbx", "FBX", "FBX · 单文件模型"))
        } else if lower.contains("glb") {
            Some(("glb", "GLB", "GLB · 单文件模型"))
        } else if lower.contains("gltf") {
            Some(("gltf", "glTF", "glTF · 模型文件"))
        } else if lower.contains("obj") {
            Some(("obj", "OBJ", "OBJ · 模型文件"))
        } else if lower.contains("usdz") {
            Some(("usdz", "USDZ", "USDZ · AR 模型"))
        } else {
            None
        };
        if let Some((id, label, fmt_label)) = fmt {
            if !defs
                .iter()
                .any(|d| d.resolution == "source" && d.format_id == id)
            {
                defs.push(DownloadDef {
                    resolution: "source".to_string(),
                    resolution_label: "源模型文件".to_string(),
                    group_id: id.to_string(),
                    group_label: label.to_string(),
                    format_id: id.to_string(),
                    format_label: fmt_label.to_string(),
                    recommended: false,
                    url,
                });
            }
        }
    }
    if kind == AssetKind::Model {
        let preferred = ["glb", "gltf", "obj", "fbx", "blend", "usdz"];
        let mut first = true;
        let mut ordered: Vec<DownloadDef> = Vec::new();
        for fmt in preferred {
            for d in defs.iter().filter(|d| d.resolution == "source" && d.format_id == fmt) {
                let mut copy = d.clone();
                copy.recommended = first;
                first = false;
                ordered.push(copy);
            }
        }
        let mut texture_defs: Vec<DownloadDef> = defs
            .into_iter()
            .filter(|d| d.resolution != "source")
            .collect();
        texture_defs.sort_by(|a, b| res_num(&b.resolution).cmp(&res_num(&a.resolution)));
        ordered.extend(texture_defs);
        defs = ordered;
        if !defs.is_empty() && defs.iter().any(|d| d.resolution == "source") {
            let formats: Vec<String> = defs
                .iter()
                .filter(|d| d.resolution == "source")
                .map(|d| d.group_label.to_ascii_uppercase())
                .collect();
            let label = format!("源模型（{}）", formats.join(" / "));
            for d in defs.iter_mut().filter(|d| d.resolution == "source") {
                d.resolution_label = label.clone();
            }
        }
    } else {
        defs.sort_by(|a, b| res_num(&b.resolution).cmp(&res_num(&a.resolution)));
    }
    defs
}

fn res_num(id: &str) -> u32 {
    id.trim_end_matches(['k', 'K']).parse::<u32>().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_catalog_api_item() {
        let item = json!({
            "title": "Zebrano 2",
            "slug": "zebrano-2",
            "publishDate": "2026-12-15T10:00:00.000Z",
            "downloadCount": 1234,
            "likeCount": 56,
            "category": {"name": "Wood", "slug": "wood"},
            "tagNames": ["wood", "zebra"],
            "previewImage1": {"thumbObjectKey": "uploads/zebrano-2-thumb.jpg"},
            "itemType": {"slug": "textures"}
        });
        let summary = summary_from_item(AssetKind::Texture, &item).unwrap();
        assert_eq!(summary.id, "zebrano-2");
        assert_eq!(summary.name, "Zebrano 2");
        assert_eq!(summary.thumbnail_url, "https://images.sharetextures.com/uploads/zebrano-2-thumb.jpg");
        assert_eq!(summary.downloads, 1234);
        assert!(summary.categories.contains(&"Wood".to_string()));
    }

    #[test]
    fn extracts_texture_and_model_download_defs() {
        let texture_detail = json!({
            "downloadLinks": [
                {"title": "1K Textures", "value": "https://files.sharetextures.com/file/Share-Textures/zebrano_2-1K.zip"},
                {"title": "4K Textures", "value": "https://files.sharetextures.com/file/Share-Textures/zebrano_2-4K.zip"},
                {"title": "2K Textures", "value": "https://files.sharetextures.com/file/Share-Textures/zebrano_2-2K.zip"},
                {"title": "Google Drive", "value": "https://drive.google.com/drive/folders/abc"}
            ]
        });
        let defs = extract_download_defs(AssetKind::Texture, &texture_detail);
        assert_eq!(
            defs.iter().map(|d| d.resolution.as_str()).collect::<Vec<_>>(),
            vec!["4k", "2k", "1k"]
        );
        assert_eq!(defs[0].format_id, "png");
        assert!(defs[0].url.ends_with("zebrano_2-4K.zip"));

        let model_detail = json!({
            "downloadLinks": [
                {"title": "Blender", "value": "https://files.sharetextures.com/file/Share-Textures/3D_woodlog_5.blend"},
                {"title": "FBX", "value": "https://files.sharetextures.com/file/Share-Textures/3D_woodlog_5.fbx"},
                {"title": "1K Textures", "value": "https://files.sharetextures.com/file/Share-Textures/3D_woodlog_5-1K.zip"},
                {"title": "4K Textures", "value": "https://files.sharetextures.com/file/Share-Textures/3D_woodlog_5-4K.zip"}
            ]
        });
        let defs = extract_download_defs(AssetKind::Model, &model_detail);
        assert_eq!(defs[0].resolution, "source");
        assert!(defs[0].recommended);
        assert_eq!(defs[0].format_id, "fbx");
        assert!(defs.iter().any(|d| d.resolution == "4k" && d.format_id == "zip"));
    }

    #[test]
    fn finds_download_container_in_next_data() {
        let data = json!({
            "props": {
                "pageProps": {
                    "dehydratedState": {
                        "queries": [{
                            "state": {"data": {"data": {
                                "downloadLinks": [{"title": "1K", "value": "dl/token-only-relative"}]
                            }}}
                        }, {
                            "state": {"data": {"data": {
                                "slug": "zebrano-2",
                                "downloadLinks": [{"title": "4K", "value": "https://example.com/a.zip"}]
                            }}}
                        }]
                    }
                }
            }
        });
        let html = format!(
            r#"<html><head><script id="__NEXT_DATA__" type="application/json">{data}</script></head></html>"#
        );
        let detail = parse_detail_html(&html).unwrap();
        assert_eq!(detail["slug"], "zebrano-2");
        assert_eq!(detail["downloadLinks"].as_array().unwrap().len(), 1);
    }
}