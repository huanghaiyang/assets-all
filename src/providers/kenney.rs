use super::{
    decode_entities, model_archive_plan, probe_content_length, strip_html, AssetProvider,
    BROWSER_UA,
};
use crate::models::*;
use anyhow::{anyhow, bail, Context, Result};
use async_trait::async_trait;
use futures_util::stream::{self, StreamExt};
use regex::Regex;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const SITE: &str = "https://kenney.nl";
const UA: &str = BROWSER_UA;

#[allow(dead_code)]
#[derive(Debug, Clone)]
struct KenneyDetail {
    name: String,
    description: String,
    thumbnail_url: String,
    download_id: String,
}

pub struct KenneyProvider {
    client: reqwest::Client,
    cache: Mutex<HashMap<String, (Instant, KenneyDetail)>>,
}

impl KenneyProvider {
    pub fn new(client: reqwest::Client) -> Self {
        Self {
            client,
            cache: Mutex::new(HashMap::new()),
        }
    }

    async fn get_text(&self, url: &str, referer: Option<&str>) -> Result<String> {
        let mut last_error = None;
        for attempt in 0..3 {
            let mut req = self
                .client
                .get(url)
                .timeout(Duration::from_secs(30))
                .header(reqwest::header::USER_AGENT, UA);
            if let Some(r) = referer {
                req = req.header(reqwest::header::REFERER, r);
            }
            match req.send().await {
                Ok(resp) if resp.status().is_success() => match resp.text().await {
                    Ok(text) => return Ok(text),
                    Err(err) => last_error = Some(anyhow!("读取响应失败：{err}")),
                },
                Ok(resp) => last_error = Some(anyhow!("站点返回 HTTP {}", resp.status().as_u16())),
                Err(err) => last_error = Some(anyhow!("请求失败：{err}")),
            }
            if attempt < 2 {
                tokio::time::sleep(Duration::from_millis(450 * (attempt as u64 + 1))).await;
            }
        }
        Err(last_error.unwrap_or_else(|| anyhow!("请求 Kenney 失败")))
    }

    async fn detail(&self, slug: &str) -> Result<KenneyDetail> {
        if slug.is_empty()
            || !slug
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            bail!("无效的 Kenney 资产标识");
        }
        if let Ok(guard) = self.cache.lock() {
            if let Some((at, detail)) = guard.get(slug) {
                if at.elapsed() < Duration::from_secs(900) {
                    return Ok(detail.clone());
                }
            }
        }
        let url = format!("{SITE}/assets/{slug}");
        let html = self.get_text(&url, Some(&format!("{SITE}/assets/category:3D"))).await?;
        let detail = parse_detail(&html)?;
        if let Ok(mut guard) = self.cache.lock() {
            guard.insert(slug.to_string(), (Instant::now(), detail.clone()));
        }
        Ok(detail)
    }

    async fn download_link(&self, slug: &str, detail: &KenneyDetail) -> Result<String> {
        let url = format!("{SITE}/download-link/{}", detail.download_id);
        let referer = format!("{SITE}/assets/{slug}");
        let body = self.get_text(&url, Some(&referer)).await?;
        let value: serde_json::Value =
            serde_json::from_str(body.trim()).context("解析 Kenney 下载链接响应失败")?;
        let link = value
            .get("url")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| s.starts_with("http"))
            .context("Kenney 未返回有效下载链接")?;
        Ok(link.to_string())
    }
}

#[async_trait]
impl AssetProvider for KenneyProvider {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: "kenney".to_string(),
            name: "Kenney".to_string(),
            short_name: "KN".to_string(),
            description:
                "知名免费游戏资产站 Kenney 的 3D 模型包目录，全部 CC0 许可；每个资源包提供 GLB / OBJ / FBX 与贴图等多格式 ZIP 整包。"
                    .to_string(),
            homepage: "https://kenney.nl/assets".to_string(),
            license: "CC0 1.0".to_string(),
            license_url: "https://creativecommons.org/publicdomain/zero/1.0/".to_string(),
            kinds: vec![AssetKind::Model],
            status: "ready".to_string(),
            features: vec![
                "CC0 免账号".to_string(),
                "游戏就绪 3D 模型包".to_string(),
                "GLB / OBJ / FBX 多格式".to_string(),
                "ZIP 自动解压与预览".to_string(),
            ],
            requires_auth: false,
            auth_configured: true,
            auth_note: String::new(),
        }
    }

    async fn fetch_catalog(&self, kind: AssetKind) -> Result<Vec<AssetSummary>> {
        if kind != AssetKind::Model {
            bail!("Kenney 仅接入 3D 模型资源包");
        }
        let first_url = format!("{SITE}/assets/category:3D");
        let first_html = self.get_text(&first_url, None).await?;
        let page_re = Regex::new(r#"/assets/category:3D/page:(\d+)"#)?;
        let max_page = page_re
            .captures_iter(&first_html)
            .filter_map(|c| c[1].parse::<usize>().ok())
            .max()
            .unwrap_or(1)
            .clamp(1, 12);
        let mut pages: HashMap<usize, String> = HashMap::new();
        pages.insert(1, first_html);
        if max_page > 1 {
            let urls: Vec<(usize, String)> = (2..=max_page)
                .map(|p| (p, format!("{SITE}/assets/category:3D/page:{p}")))
                .collect();
            let fetched: Vec<(usize, Result<String>)> = stream::iter(urls)
                .map(|(p, url)| async move { (p, self.get_text(&url, None).await) })
                .buffer_unordered(3)
                .collect()
                .await;
            for (p, res) in fetched {
                match res {
                    Ok(html) => {
                        pages.insert(p, html);
                    }
                    Err(err) => tracing::warn!(page = p, "Kenney 目录页抓取失败：{err}"),
                }
            }
        }
        let mut items = Vec::new();
        let mut seen = HashSet::new();
        for p in 1..=max_page {
            if let Some(html) = pages.get(&p) {
                for item in parse_catalog(html) {
                    if seen.insert(item.id.clone()) {
                        items.push(item);
                    }
                }
            }
        }
        if items.is_empty() {
            bail!("Kenney 目录解析为空，站点结构可能已变化");
        }
        Ok(items)
    }

    async fn fetch_file_catalog(&self, asset_id: &str, kind: AssetKind) -> Result<FileCatalog> {
        if kind != AssetKind::Model {
            bail!("Kenney 仅接入 3D 模型资源包");
        }
        let detail = self.detail(asset_id).await?;
        let link = self.download_link(asset_id, &detail).await?;
        let referer = format!("{SITE}/assets/{asset_id}");
        let size = probe_content_length(
            &self.client,
            &link,
            &[
                (reqwest::header::USER_AGENT.as_str(), UA),
                (reqwest::header::REFERER.as_str(), &referer),
            ],
        )
        .await;
        Ok(FileCatalog {
            asset_id: asset_id.to_string(),
            provider: "kenney".to_string(),
            kind,
            resolutions: vec![ResolutionFiles {
                id: "source".to_string(),
                label: "原始资源包".to_string(),
                groups: vec![FileGroup {
                    id: "zip".to_string(),
                    label: "模型资源包 · 多格式（GLB / OBJ / FBX / 贴图）".to_string(),
                    recommended: true,
                    formats: vec![FileFormatOption {
                        id: "zip".to_string(),
                        label: "ZIP 整包".to_string(),
                        size,
                        file_count: 1,
                    }],
                }],
            }],
        })
    }

    async fn resolve_download(&self, req: &ResolveRequest) -> Result<ResolvedDownload> {
        if req.kind != AssetKind::Model {
            bail!("Kenney 仅接入 3D 模型资源包");
        }
        let detail = self.detail(&req.asset_id).await?;
        let link = self.download_link(&req.asset_id, &detail).await?;
        let referer = format!("{SITE}/assets/{}", req.asset_id);
        let size = probe_content_length(
            &self.client,
            &link,
            &[
                (reqwest::header::USER_AGENT.as_str(), UA),
                (reqwest::header::REFERER.as_str(), &referer),
            ],
        )
        .await;
        Ok(ResolvedDownload {
            kind: AssetKind::Model,
            resolution: "source".to_string(),
            format: "zip".to_string(),
            groups: vec![
                "zip".to_string(),
                "glb".to_string(),
                "gltf".to_string(),
                "obj".to_string(),
                "fbx".to_string(),
                "blend".to_string(),
            ],
            files: vec![ResolvedFile {
                rel_path: format!("{}.zip", req.asset_id),
                url: link,
                size,
                md5: String::new(),
                group: "zip".to_string(),
                archive: Some(model_archive_plan()),
                auth: None,
                referer: Some(referer),
            }],
        })
    }
}

fn parse_catalog(html: &str) -> Vec<AssetSummary> {
    let href_re = Regex::new(r#"href=['"](https://kenney\.nl/assets/([a-z0-9\-]+))['"]"#).unwrap();
    let bg_re = Regex::new(r#"background-image:\s*url\(["']([^"']+)["']\)"#).unwrap();
    let title_re = Regex::new(r#"(?s)<h2><a href=['"][^'"]+['"]>(.*?)</a></h2>"#).unwrap();
    let cat_re = Regex::new(r#"(?s)<a href=['"]https://kenney\.nl/assets/(?:category|series):[^'"]+['"]>([^<]+)</a>"#).unwrap();
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for chunk in html.split("<div class='asset'>").skip(1) {
        let block = &chunk[..chunk.len().min(2200)];
        let Some(cap) = href_re.captures(block) else { continue };
        let slug = cap[2].to_string();
        if !seen.insert(slug.clone()) {
            continue;
        }
        let title = title_re
            .captures(block)
            .map(|c| strip_html(&c[1]))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| slug.replace('-', " "));
        let mut thumbnail = bg_re
            .captures(block)
            .map(|c| decode_entities(&c[1]))
            .unwrap_or_default();
        if thumbnail.starts_with('/') {
            thumbnail = format!("{SITE}{thumbnail}");
        }
        let mut categories = Vec::new();
        for c in cat_re.captures_iter(block) {
            let label = strip_html(&c[1]);
            if !label.is_empty() && !categories.contains(&label) {
                categories.push(label);
            }
        }
        if !categories.iter().any(|c| c.eq_ignore_ascii_case("3D")) {
            categories.insert(0, "3D".to_string());
        }
        let mut tags: Vec<String> = title
            .to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| w.len() > 2)
            .map(ToOwned::to_owned)
            .collect();
        for c in &categories {
            tags.push(c.to_ascii_lowercase());
        }
        tags.sort();
        tags.dedup();
        let mut attributes = HashMap::new();
        attributes.insert(
            "source_url".to_string(),
            json!(format!("{SITE}/assets/{slug}")),
        );
        items.push(AssetSummary {
            id: slug.clone(),
            provider: "kenney".to_string(),
            kind: AssetKind::Model,
            name: title.clone(),
            description: format!(
                "{}：Kenney 免费 CC0 游戏 3D 资产包，ZIP 内含 GLB / OBJ / FBX 等多格式模型与贴图。",
                title
            ),
            thumbnail_url: thumbnail,
            categories,
            tags,
            authors: vec!["Kenney".to_string()],
            downloads: 0,
            max_resolution: Vec::new(),
            dimensions: Vec::new(),
            polycount: None,
            date_published: None,
            license: Some("CC0 1.0".to_string()),
            likes: None,
            views: None,
            attributes,
        });
    }
    items
}

fn parse_detail(html: &str) -> Result<KenneyDetail> {
    let dl_re = Regex::new(r#"data-download-id=['"]([0-9a-fA-F]+)['"]"#)?;
    let download_id = dl_re
        .captures(html)
        .map(|c| c[1].to_string())
        .context("Kenney 详情页缺少下载标识")?;
    let h1_re = Regex::new(r#"(?s)<h1[^>]*>(.*?)</h1>"#)?;
    let name = h1_re
        .captures(html)
        .map(|c| strip_html(&c[1]))
        .context("Kenney 详情页缺少标题")?;
    let meta_re = Regex::new(
        r#"(?s)<meta[^>]+(?:property|name)=['"]og:description['"][^>]+content=['"](.*?)['"][^>]*>"#,
    )?;
    let mut description = meta_re
        .captures(html)
        .map(|c| decode_entities(&c[1]))
        .unwrap_or_default();
    let count_re = Regex::new(r#"([0-9][0-9,]*)\s+assets"#)?;
    let asset_count = count_re
        .captures(html)
        .and_then(|c| c[1].replace(',', "").parse::<u64>().ok());
    let img_re = Regex::new(
        r#"(?s)<meta[^>]+(?:property|name)=['"]og:image['"][^>]+content=['"](.*?)['"][^>]*>"#,
    )?;
    let mut thumbnail_url = img_re
        .captures(html)
        .map(|c| decode_entities(&c[1]))
        .unwrap_or_default();
    if thumbnail_url.starts_with('/') {
        thumbnail_url = format!("{SITE}{thumbnail_url}");
    }
    if description.is_empty() {
        description = match asset_count {
            Some(n) => format!("{name}：Kenney 免费 CC0 资产包，共 {n} 个游戏就绪资产。"),
            None => format!("{name}：Kenney 免费 CC0 游戏资产包。"),
        };
    }
    Ok(KenneyDetail {
        name,
        description,
        thumbnail_url,
        download_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kenney_catalog() {
        let html = r#"
        <div class='col-md-3'>
          <div class='asset'>
            <a href='https://kenney.nl/assets/road-block-kit'>
              <div class='cover' style='background-image:url("https://kenney.nl/media/preview-400x.png")'></div>
            </a>
            <h2><a href='https://kenney.nl/assets/road-block-kit'>Road Block Kit</a></h2>
            <span class='bold text-muted'><span><a href='https://kenney.nl/assets/category:3D'>3D</a></span><span class='horizontal-separator'>&bull;</span><a href='https://kenney.nl/assets/series:Road'>Road</a></span>
          </div>
        </div>"#;
        let items = parse_catalog(html);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "road-block-kit");
        assert_eq!(items[0].name, "Road Block Kit");
        assert!(items[0].categories.contains(&"Road".to_string()));
        assert!(items[0].thumbnail_url.ends_with("preview-400x.png"));
    }

    #[test]
    fn parses_kenney_detail() {
        let html = r#"
        <meta property='og:description' content='310 free 3D road assets, CC0 licensed.'>
        <meta property='og:image' content='https://kenney.nl/media/preview.png'>
        <h1>Road Block Kit</h1>
        <span>310 assets</span>
        <a href='https://kenney.nl/download-link' data-download-id='6173736574732f726f61642d626c6f636b2d6b6974'>Download</a>"#;
        let detail = parse_detail(html).unwrap();
        assert_eq!(detail.name, "Road Block Kit");
        assert_eq!(detail.download_id, "6173736574732f726f61642d626c6f636b2d6b6974");
        assert!(detail.description.contains("310"));
    }
}