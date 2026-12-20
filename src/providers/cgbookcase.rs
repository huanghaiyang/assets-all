use super::{
    decode_entities, normalize_resolution_label, probe_content_length, strip_html,
    texture_archive_plan, AssetProvider, BROWSER_UA,
};
use crate::models::*;
use anyhow::{anyhow, bail, Context, Result};
use async_trait::async_trait;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const BASE: &str = "https://www.cgbookcase.com";
const CDN: &str = "https://cgbookcase-volume.b-cdn.net/t";
const REFERER: &str = "https://www.cgbookcase.com/";

#[derive(Debug, Clone)]
struct CgDetail {
    base_name: String,
    resolutions: Vec<(u32, String)>,
}

pub struct CgBookcaseProvider {
    client: reqwest::Client,
    cache: Mutex<HashMap<String, (Instant, CgDetail)>>,
}

impl CgBookcaseProvider {
    pub fn new(client: reqwest::Client) -> Self {
        Self {
            client,
            cache: Mutex::new(HashMap::new()),
        }
    }

    async fn get_html(&self, url: &str) -> Result<String> {
        self.get_text(url, 30, 3, "text/html,application/xhtml+xml").await
    }

    async fn get_text(
        &self,
        url: &str,
        timeout_secs: u64,
        attempts: u32,
        accept: &str,
    ) -> Result<String> {
        let mut last_error = None;
        for attempt in 0..attempts {
            let result = self
                .client
                .get(url)
                .timeout(Duration::from_secs(timeout_secs))
                .header(reqwest::header::USER_AGENT, BROWSER_UA)
                .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.9")
                .header(reqwest::header::ACCEPT, accept)
                .send()
                .await;
            match result {
                Ok(resp) if resp.status().is_success() => match resp.text().await {
                    Ok(text) => return Ok(text),
                    Err(err) => last_error = Some(anyhow!("读取响应失败：{err}")),
                },
                Ok(resp) => last_error = Some(anyhow!("站点返回 HTTP {}", resp.status().as_u16())),
                Err(err) => last_error = Some(anyhow!("请求失败：{err}")),
            }
            if attempt + 1 < attempts {
                tokio::time::sleep(Duration::from_millis(500 * (attempt as u64 + 1))).await;
            }
        }
        Err(last_error.unwrap_or_else(|| anyhow!("请求 CGBookcase 失败")))
    }

    async fn detail(&self, asset_id: &str) -> Result<CgDetail> {
        if let Ok(guard) = self.cache.lock() {
            if let Some((at, detail)) = guard.get(asset_id) {
                if at.elapsed() < Duration::from_secs(900) {
                    return Ok(detail.clone());
                }
            }
        }
        let url = format!("{BASE}/textures/{asset_id}");
        let html = self.get_html(&url).await?;
        let detail = parse_detail(&html)?;
        if let Ok(mut guard) = self.cache.lock() {
            guard.insert(asset_id.to_string(), (Instant::now(), detail.clone()));
        }
        Ok(detail)
    }

    fn zip_url(detail: &CgDetail, n: u32) -> String {
        format!("{CDN}/{}_{}K.zip", detail.base_name, n)
    }
}

#[async_trait]
impl AssetProvider for CgBookcaseProvider {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: "cgbookcase".to_string(),
            name: "CGBookcase".to_string(),
            short_name: "CG".to_string(),
            description:
                "CC0 无缝 PBR 贴图库，提供 1K–8K 的整包 PNG 贴图（BaseColor、Normal、Roughness、AO、Height 等全通道），无需账号即可下载。"
                    .to_string(),
            homepage: "https://www.cgbookcase.com/textures/".to_string(),
            license: "CC0 1.0".to_string(),
            license_url: "https://creativecommons.org/publicdomain/zero/1.0/".to_string(),
            kinds: vec![AssetKind::Texture],
            status: "ready".to_string(),
            features: vec![
                "CC0 免账号".to_string(),
                "1K / 2K / 4K / 6K / 8K 分辨率".to_string(),
                "PNG 全通道 ZIP".to_string(),
                "自动解压归档".to_string(),
            ],
            requires_auth: false,
            auth_configured: true,
            auth_note: String::new(),
        }
    }

    async fn fetch_catalog(&self, kind: AssetKind) -> Result<Vec<AssetSummary>> {
        if kind != AssetKind::Texture {
            bail!("CGBookcase 仅提供 PBR 贴图");
        }
        // 站点前端通过 /api/textures 一次取回全部贴图（当前 582 张），首屏 HTML 只渲染前 50 张。
        // 该接口响应较慢，使用更长的超时；失败时回退到 HTML 卡片解析。
        match self
            .get_text(&format!("{BASE}/api/textures"), 75, 2, "application/json")
            .await
            .and_then(|text| parse_api_catalog(&text))
        {
            Ok(items) if !items.is_empty() => return Ok(items),
            Ok(_) => tracing::warn!("CGBookcase API 目录为空，尝试回退 HTML 解析"),
            Err(err) => tracing::warn!("CGBookcase API 目录抓取失败，尝试回退 HTML 解析：{err:#}"),
        }
        let html = self.get_html(&format!("{BASE}/textures/")).await?;
        let items = parse_catalog(&html);
        if items.is_empty() {
            bail!("CGBookcase 目录解析为空，站点结构可能已变化");
        }
        Ok(items)
    }

    async fn fetch_file_catalog(&self, asset_id: &str, kind: AssetKind) -> Result<FileCatalog> {
        if kind != AssetKind::Texture {
            bail!("CGBookcase 仅提供 PBR 贴图");
        }
        let detail = self.detail(asset_id).await?;
        let mut resolutions = Vec::new();
        for (n, _) in &detail.resolutions {
            let url = Self::zip_url(&detail, *n);
            let size = probe_content_length(
                &self.client,
                &url,
                &[
                    (reqwest::header::USER_AGENT.as_str(), BROWSER_UA),
                    (reqwest::header::REFERER.as_str(), REFERER),
                ],
            )
            .await;
            resolutions.push(ResolutionFiles {
                id: format!("{n}k"),
                label: normalize_resolution_label(&n.to_string()),
                groups: vec![FileGroup {
                    id: "all".to_string(),
                    label: "全通道 PNG 贴图包（ZIP）".to_string(),
                    recommended: true,
                    formats: vec![FileFormatOption {
                        id: "png".to_string(),
                        label: "PNG · 整包 ZIP".to_string(),
                        size,
                        file_count: 1,
                    }],
                }],
            });
        }
        if resolutions.is_empty() {
            bail!("未找到可用的贴图分辨率");
        }
        Ok(FileCatalog {
            asset_id: asset_id.to_string(),
            provider: "cgbookcase".to_string(),
            kind,
            resolutions,
        })
    }

    async fn resolve_download(&self, req: &ResolveRequest) -> Result<ResolvedDownload> {
        if req.kind != AssetKind::Texture {
            bail!("CGBookcase 仅提供 PBR 贴图");
        }
        let detail = self.detail(&req.asset_id).await?;
        let wanted = req
            .resolution
            .trim()
            .trim_end_matches(['k', 'K'])
            .parse::<u32>()
            .with_context(|| format!("无效的分辨率：{}", req.resolution))?;
        let Some((n, _)) = detail.resolutions.iter().find(|(n, _)| *n == wanted) else {
            bail!("该资产不提供 {} 分辨率", req.resolution);
        };
        if !matches!(req.format.as_str(), "png" | "zip") {
            bail!("CGBookcase 仅提供 PNG 全通道 ZIP 整包");
        }
        let url = Self::zip_url(&detail, *n);
        let rel_path = format!("{}_{}K.zip", detail.base_name, n);
        let size = probe_content_length(
            &self.client,
            &url,
            &[
                (reqwest::header::USER_AGENT.as_str(), BROWSER_UA),
                (reqwest::header::REFERER.as_str(), REFERER),
            ],
        )
        .await;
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
                referer: Some(REFERER.to_string()),
            }],
        })
    }
}

/// 解析站点前端实际使用的 `/api/textures` 全量目录接口。
/// 字段：id / title / resolution（最高 K 数）/ files / categories / tags / queries / releasedate。
fn parse_api_catalog(text: &str) -> Result<Vec<AssetSummary>> {
    let list: Vec<Value> = serde_json::from_str(text).context("CGBookcase 目录 JSON 解析失败")?;
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for raw in list {
        let Some(title) = raw.get("title").and_then(Value::as_str).map(str::trim) else {
            continue;
        };
        if title.is_empty() {
            continue;
        }
        // 与站点前端保持一致：title.replace(/ /g, "-").toLowerCase()
        let slug = title.replace(' ', "-").to_lowercase();
        if slug.is_empty()
            || !slug
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            || !seen.insert(slug.clone())
        {
            continue;
        }
        let numeric_id = raw.get("id").and_then(Value::as_u64).unwrap_or(0);
        let thumbnail = api_thumbnail(numeric_id, title);
        let max_k = raw.get("resolution").and_then(Value::as_u64).map(|n| n as u32);
        let max_resolution = max_k
            .map(|n| vec![n * 1024, n * 1024])
            .unwrap_or_default();

        let mut categories = vec!["Textures".to_string()];
        let api_categories: Vec<String> = raw
            .get("categories")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        if let Some(first) = api_categories.first() {
            categories.push(first.clone());
        } else if let Some(cat) = extract_category(title) {
            categories.push(cat);
        }

        let mut tags: Vec<String> = Vec::new();
        for key in ["tags", "queries"] {
            if let Some(arr) = raw.get(key).and_then(Value::as_array) {
                for tag in arr.iter().filter_map(Value::as_str) {
                    let tag = tag.trim().to_ascii_lowercase();
                    if !tag.is_empty() && !tags.contains(&tag) {
                        tags.push(tag);
                    }
                }
            }
        }
        for word in title
            .to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| w.len() > 1)
            .map(ToOwned::to_owned)
        {
            if !tags.contains(&word) {
                tags.push(word);
            }
        }
        tags.sort();

        let channels: Vec<String> = raw
            .get("files")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str())
                    .map(|s| s.replace('_', " "))
                    .collect()
            })
            .unwrap_or_default();
        let channel_text = if channels.is_empty() {
            "BaseColor、Normal、Roughness、AO、Height 等".to_string()
        } else {
            format!("{} 等", channels.join(" / "))
        };
        let mut attributes = HashMap::new();
        attributes.insert(
            "source_url".to_string(),
            json!(format!("{BASE}/textures/{slug}")),
        );
        if let Some(date) = raw.get("releasedate").and_then(Value::as_str) {
            attributes.insert("releasedate".to_string(), json!(date));
        }
        if let Some(kind) = raw.get("oneType").and_then(Value::as_str) {
            attributes.insert("texture_type".to_string(), json!(kind));
        }
        items.push(AssetSummary {
            id: slug,
            provider: "cgbookcase".to_string(),
            kind: AssetKind::Texture,
            name: title.to_string(),
            description: format!(
                "{}：CC0 无缝 PBR 贴图，ZIP 内含 {} PNG 通道。",
                title, channel_text
            ),
            thumbnail_url: thumbnail,
            categories,
            tags,
            authors: vec!["Dorian Zgraggen".to_string()],
            downloads: 0,
            max_resolution,
            dimensions: Vec::new(),
            polycount: None,
            date_published: None,
            license: Some("CC0 1.0".to_string()),
            likes: None,
            views: None,
            attributes,
        });
    }
    items.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    Ok(items)
}

/// 复刻站点前端（nodes/10.CsVrQVI_.js）的缩略图地址生成规则：
/// id > 538 使用 2024_b 渲染图；旧资源使用 bg_white 480w 渲染图并修正若干大小写。
fn api_thumbnail(id: u64, title: &str) -> String {
    if id > 538 {
        return format!(
            "https://cgbookcase.b-cdn.net/textures/renders/2024_b/{}_render_default.jpg?width=480",
            title.replace(' ', "")
        );
    }
    let lower = title.replace(' ', "_").to_lowercase();
    let mut s = match lower.chars().next() {
        Some(first) => first.to_uppercase().collect::<String>() + &lower[first.len_utf8()..],
        None => String::new(),
    };
    for (from, to) in [
        ("Small", "small"),
        ("Large", "large"),
        ("Medium", "medium"),
        ("3d", "3D"),
        ("lack_ti", "lack_Ti"),
        ("shed_metal_ti", "shed_Metal_Ti"),
        ("ark_ocean_ti", "ark_Ocean_Ti"),
        ("hite_ti", "hite_Ti"),
        ("Snow_white_Tiles", "Snow_white_tiles"),
        ("small_", "Small_"),
        ("large_", "Large_"),
        ("Natural_stone", "Natural_Stone"),
    ] {
        s = s.replace(from, to);
    }
    format!("https://cdn.cgbookcase.cloud/file/cgbookcase/textures/renders/bg_white/480w/{s}_default.jpg")
}

fn parse_catalog(html: &str) -> Vec<AssetSummary> {
    let card_re = Regex::new(
        r#"(?s)<a href="/textures/([a-z0-9\-]+)" class="results-itemWrapper[^"]*"[^>]*>(.*?)</a>"#,
    )
    .unwrap();
    let bg_re = Regex::new(r#"background-image:\s*url\(['"]?([^'")]+)['"]?\)"#).unwrap();
    let title_re = Regex::new(r#"(?s)<span class="title[^"]*"[^>]*>(.*?)</span>\s*(?:</span>)?"#)
        .unwrap();
    let res_re = Regex::new(r#"(?s)<span class="resolution[^"]*">(.*?)</span>"#).unwrap();
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for cap in card_re.captures_iter(html) {
        let slug = &cap[1];
        if slug.is_empty() || !seen.insert(slug.to_string()) {
            continue;
        }
        let block = &cap[2];
        let title = title_re
            .captures(block)
            .map(|c| strip_html(&c[1]))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| {
                slug.split('-')
                    .map(|part| {
                        let mut chars = part.chars();
                        match chars.next() {
                            Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                            None => String::new(),
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            });
        let thumbnail = bg_re
            .captures(block)
            .map(|c| decode_entities(&c[1]))
            .unwrap_or_default();
        let max_px = res_re
            .captures(block)
            .and_then(|c| strip_html(&c[1]).trim_end_matches(['k', 'K']).parse::<u32>().ok())
            .map(|n| n * 1024);
        let category = extract_category(&title);
        let mut categories = vec!["Textures".to_string()];
        if let Some(cat) = category {
            categories.push(cat);
        }
        let mut tags: Vec<String> = title
            .to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| w.len() > 2)
            .map(ToOwned::to_owned)
            .collect();
        tags.sort();
        tags.dedup();
        let mut attributes = HashMap::new();
        attributes.insert(
            "source_url".to_string(),
            json!(format!("{BASE}/textures/{slug}")),
        );
        items.push(AssetSummary {
            id: slug.to_string(),
            provider: "cgbookcase".to_string(),
            kind: AssetKind::Texture,
            name: title.clone(),
            description: format!(
                "{}：CC0 无缝 PBR 贴图，ZIP 内含 BaseColor、Normal、Roughness、AO、Height 等全通道 PNG。",
                title
            ),
            thumbnail_url: thumbnail,
            categories,
            tags,
            authors: vec!["Dorian Zgraggen".to_string()],
            downloads: 0,
            max_resolution: max_px.map(|v| vec![v, v]).unwrap_or_default(),
            dimensions: Vec::new(),
            polycount: None,
            date_published: None,
            license: Some("CC0 1.0".to_string()),
            likes: None,
            views: None,
            attributes,
        });
    }
    items.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    items
}

fn extract_category(title: &str) -> Option<String> {
    let known = [
        "Wood", "Metal", "Brick", "Concrete", "Fabric", "Ground", "Rock", "Stone", "Tiles",
        "Plaster", "Paper", "Marble", "Leather", "Plastic", "Roof", "Wall", "Floor", "Paint",
        "Bark", "Sand", "Snow", "Terrain", "Food", "Organic",
    ];
    let lower = title.to_ascii_lowercase();
    known
        .iter()
        .find(|cat| lower.contains(&cat.to_ascii_lowercase()))
        .map(|c| c.to_string())
}

fn parse_detail(html: &str) -> Result<CgDetail> {
    let href_re = Regex::new(r#"/textures/thanks\?([^"']+)"#)?;
    let captures = href_re
        .captures(html)
        .context("未找到 CGBookcase 下载参数")?;
    let query = decode_entities(&captures[1]);
    let mut t: Option<String> = None;
    let mut u: Option<String> = None;
    let mut default_r = 4u32;
    for pair in query.split('&') {
        let Some((key, value)) = pair.split_once('=') else { continue };
        let value = urlencoding::decode(value)
            .map(|s| s.into_owned())
            .unwrap_or_else(|_| value.to_string());
        match key {
            "t" => t = Some(value),
            "u" => u = Some(value),
            "r" => {
                if let Ok(v) = value.parse::<u32>() {
                    default_r = v;
                }
            }
            _ => {}
        }
    }
    // 优先使用下载参数 t 的文件名（如 BirchBark01_4K.zip / 3dCubeTiles01_MR_4K.zip），
    // 保留新式贴图的 workflow 后缀（_MR），旧式资源则回退到 u 参数。
    let base_name = t
        .as_deref()
        .and_then(|name| {
            let stem = name.strip_suffix(".zip").unwrap_or(name);
            stem.rsplit_once('_')
                .filter(|(_, res)| res.trim_end_matches(['k', 'K']).chars().all(|c| c.is_ascii_digit()))
                .map(|(base, _)| base.to_string())
                .or_else(|| Some(stem.to_string()))
        })
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .or_else(|| {
            u.filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        })
        .context("无法解析 CGBookcase 贴图文件名")?;

    let mut resolutions = Vec::new();
    let select_re = Regex::new(r#"(?s)<select[^>]*id=["']resolution["'][^>]*>(.*?)</select>"#)?;
    let option_re = Regex::new(r#"(?s)<option[^>]*value=["'](\d+)["'][^>]*>(.*?)</option>"#)?;
    if let Some(select) = select_re.captures(html) {
        for cap in option_re.captures_iter(&select[1]) {
            if let Ok(n) = cap[1].parse::<u32>() {
                if !resolutions.iter().any(|(existing, _)| *existing == n) {
                    resolutions.push((n, normalize_resolution_label(&n.to_string())));
                }
            }
        }
    }
    if resolutions.is_empty() {
        resolutions.push((default_r, normalize_resolution_label(&default_r.to_string())));
    }
    resolutions.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(CgDetail {
        base_name,
        resolutions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_catalog_cards() {
        let html = r#"
        <div class="results-item"><a href="/textures/birch-bark-01" class="results-itemWrapper">
          <div class="image" style="background-image:url('https://cgbookcase.b-cdn.net/textures/renders/BirchBark01.jpg?width=480')"></div>
          <span class="title rounded"><span>Birch Bark 01</span></span>
          <span class="resolution">6K</span>
        </a></div>
        <div class="results-item"><a href="/textures/metal-plate-02" class="results-itemWrapper">
          <div class="image" style="background-image:url('https://cgbookcase.b-cdn.net/textures/renders/Metal02.jpg?width=480')"></div>
          <span class="title rounded"><span>Metal Plate 02</span></span>
          <span class="resolution">4K</span>
        </a></div>"#;
        let items = parse_catalog(html);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "birch-bark-01");
        assert_eq!(items[0].name, "Birch Bark 01");
        assert_eq!(items[0].max_resolution, vec![6144, 6144]);
        assert!(items[0].thumbnail_url.contains("BirchBark01.jpg"));
        assert_eq!(items[1].max_resolution, vec![4096, 4096]);
    }

    #[test]
    fn parses_full_api_catalog_with_thumbnails() {
        let json = r#"[
          {"title":"Bark 19","tags":["bark","wood"],"releasedate":"2026-01-02","resolution":8,
           "files":["AO","Base_Color","Height","Normal","Roughness"],"categories":["Bark"],
           "oneType":"pbr-scanned","id":584,"queries":["bark","19"]},
          {"title":"Brick Wall 29","tags":["brick","wall"],"releasedate":"2021-01-02","resolution":4,
           "files":["Base_Color","Normal"],"categories":["Bricks"],"oneType":"pbr-scanned",
           "id":200,"queries":["brick"]}
        ]"#;
        let items = parse_api_catalog(json).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "bark-19");
        assert_eq!(items[0].name, "Bark 19");
        assert_eq!(items[0].max_resolution, vec![8192, 8192]);
        assert!(items[0].thumbnail_url.contains("renders/2024_b/Bark19_render_default.jpg"));
        assert_eq!(items[0].categories, vec!["Textures", "Bark"]);
        assert_eq!(items[1].id, "brick-wall-29");
        assert_eq!(items[1].max_resolution, vec![4096, 4096]);
        assert!(items[1].thumbnail_url.contains("bg_white/480w/Brick_wall_29_default.jpg"));
        assert_eq!(items[1].categories, vec!["Textures", "Bricks"]);
    }

    #[test]
    fn parses_detail_download_params() {
        let html = r#"
        <a class="download-btn" href="/textures/thanks?t=BirchBark01_4K.zip&amp;r=4&amp;u=BirchBark01">Download</a>
        <select id="resolution" name="r">
          <option value="1" selected>1K</option>
          <option value="2">2K</option>
          <option value="4">4K</option>
          <option value="6">6K (max.)</option>
        </select>"#;
        let detail = parse_detail(html).unwrap();
        assert_eq!(detail.base_name, "BirchBark01");
        assert_eq!(
            detail.resolutions.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            vec![6, 4, 2, 1]
        );
        assert_eq!(
            CgBookcaseProvider::zip_url(&detail, 4),
            "https://cgbookcase-volume.b-cdn.net/t/BirchBark01_4K.zip"
        );
    }

    #[test]
    fn preserves_workflow_suffix_for_new_textures() {
        let html = r#"<a class="download-btn" href="/textures/thanks?t=3dCubeTiles01_MR_4K.zip&amp;r=4&amp;u=3dCubeTiles01">Download</a>
        <select id="resolution"><option value="1">1K</option><option value="4" selected>4K</option></select>"#;
        let detail = parse_detail(html).unwrap();
        assert_eq!(detail.base_name, "3dCubeTiles01_MR");
        assert_eq!(
            CgBookcaseProvider::zip_url(&detail, 4),
            "https://cgbookcase-volume.b-cdn.net/t/3dCubeTiles01_MR_4K.zip"
        );
    }
}