use super::{
    filename_from_url, probe_content_length, strip_html, texture_archive_plan, AssetProvider,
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

const BASE: &str = "https://www.texturecan.com";
const UA: &str = BROWSER_UA;

#[derive(Debug, Clone)]
struct TcDownload {
    resolution: u32,
    label: String,
    url: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
struct TcDetail {
    name: String,
    description: String,
    thumbnail_url: String,
    downloads: Vec<TcDownload>,
}

pub struct TextureCanProvider {
    client: reqwest::Client,
    cache: Mutex<HashMap<String, (Instant, TcDetail)>>,
}

impl TextureCanProvider {
    pub fn new(client: reqwest::Client) -> Self {
        Self {
            client,
            cache: Mutex::new(HashMap::new()),
        }
    }

    async fn get_html(&self, url: &str, referer: Option<&str>) -> Result<String> {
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
                    Ok(text) => {
                        if text.to_ascii_lowercase().contains("mod_security") {
                            last_error = Some(anyhow!("TextureCan 触发了站点安全拦截"));
                        } else {
                            return Ok(text);
                        }
                    }
                    Err(err) => last_error = Some(anyhow!("读取响应失败：{err}")),
                },
                Ok(resp) => last_error = Some(anyhow!("站点返回 HTTP {}", resp.status().as_u16())),
                Err(err) => last_error = Some(anyhow!("请求失败：{err}")),
            }
            if attempt < 2 {
                tokio::time::sleep(Duration::from_millis(500 * (attempt as u64 + 1))).await;
            }
        }
        Err(last_error.unwrap_or_else(|| anyhow!("请求 TextureCan 失败")))
    }

    async fn detail(&self, asset_id: &str) -> Result<TcDetail> {
        if asset_id.is_empty() || !asset_id.chars().all(|c| c.is_ascii_digit()) {
            bail!("无效的 TextureCan 资产编号");
        }
        if let Ok(guard) = self.cache.lock() {
            if let Some((at, detail)) = guard.get(asset_id) {
                if at.elapsed() < Duration::from_secs(900) {
                    return Ok(detail.clone());
                }
            }
        }
        let url = format!("{BASE}/details/{asset_id}/");
        let html = self.get_html(&url, Some(&format!("{BASE}/"))).await?;
        let detail = parse_detail(&html)?;
        if let Ok(mut guard) = self.cache.lock() {
            guard.insert(asset_id.to_string(), (Instant::now(), detail.clone()));
        }
        Ok(detail)
    }
}

#[async_trait]
impl AssetProvider for TextureCanProvider {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: "texturecan".to_string(),
            name: "TextureCan".to_string(),
            short_name: "TC".to_string(),
            description:
                "免费 CC0 PBR 贴图与 3D 资源站，提供 1K / 2K / 4K 整包 ZIP（BaseColor、Normal、Roughness、Displacement、AO 等通道），公开访问无需账号。"
                    .to_string(),
            homepage: "https://www.texturecan.com/".to_string(),
            license: "CC0 1.0".to_string(),
            license_url: "https://creativecommons.org/publicdomain/zero/1.0/".to_string(),
            kinds: vec![AssetKind::Texture],
            status: "ready".to_string(),
            features: vec![
                "CC0 免账号".to_string(),
                "1K / 2K / 4K 分辨率".to_string(),
                "ZIP 整包自动解压".to_string(),
                "全通道贴图映射".to_string(),
            ],
            requires_auth: false,
            auth_configured: true,
            auth_note: String::new(),
        }
    }

    async fn fetch_catalog(&self, kind: AssetKind) -> Result<Vec<AssetSummary>> {
        if kind != AssetKind::Texture {
            bail!("TextureCan 当前接入的是 PBR 贴图目录");
        }
        let first_url = format!("{BASE}/category/New/");
        let first_html = self.get_html(&first_url, Some(&format!("{BASE}/"))).await?;
        let page_re = Regex::new(r#"/category/New/(\d+)/"#)?;
        let max_page = page_re
            .captures_iter(&first_html)
            .filter_map(|c| c[1].parse::<usize>().ok())
            .max()
            .unwrap_or(1)
            .clamp(1, 64);
        let mut pages: HashMap<usize, String> = HashMap::new();
        pages.insert(1, first_html);
        if max_page > 1 {
            let urls: Vec<(usize, String)> = (2..=max_page)
                .map(|p| (p, format!("{BASE}/category/New/{p}/")))
                .collect();
            let fetched: Vec<(usize, Result<String>)> = stream::iter(urls)
                .map(|(p, url)| async move {
                    let html = self.get_html(&url, Some(&format!("{BASE}/"))).await;
                    (p, html)
                })
                .buffer_unordered(4)
                .collect()
                .await;
            for (p, res) in fetched {
                match res {
                    Ok(html) => {
                        pages.insert(p, html);
                    }
                    Err(err) => tracing::warn!(page = p, "TextureCan 目录页抓取失败：{err}"),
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
            bail!("TextureCan 目录解析为空，站点结构可能已变化");
        }
        Ok(items)
    }

    async fn fetch_file_catalog(&self, asset_id: &str, kind: AssetKind) -> Result<FileCatalog> {
        if kind != AssetKind::Texture {
            bail!("TextureCan 当前接入的是 PBR 贴图目录");
        }
        let detail = self.detail(asset_id).await?;
        if detail.downloads.is_empty() {
            bail!("该 TextureCan 贴图暂未找到可下载的 ZIP 整包");
        }
        let mut downloads = detail.downloads.clone();
        downloads.sort_by(|a, b| b.resolution.cmp(&a.resolution));
        let mut resolutions = Vec::new();
        for dl in downloads {
            let size = probe_content_length(
                &self.client,
                &dl.url,
                &[
                    (reqwest::header::USER_AGENT.as_str(), UA),
                    (
                        reqwest::header::REFERER.as_str(),
                        &format!("{BASE}/details/{asset_id}/"),
                    ),
                ],
            )
            .await;
            resolutions.push(ResolutionFiles {
                id: format!("{}k", dl.resolution),
                label: dl.label,
                groups: vec![FileGroup {
                    id: "all".to_string(),
                    label: "完整贴图包 · 全部通道（ZIP）".to_string(),
                    recommended: true,
                    formats: vec![FileFormatOption {
                        id: "zip".to_string(),
                        label: "ZIP 整包（JPG / PNG 通道）".to_string(),
                        size,
                        file_count: 1,
                    }],
                }],
            });
        }
        Ok(FileCatalog {
            asset_id: asset_id.to_string(),
            provider: "texturecan".to_string(),
            kind,
            resolutions,
        })
    }

    async fn resolve_download(&self, req: &ResolveRequest) -> Result<ResolvedDownload> {
        if req.kind != AssetKind::Texture {
            bail!("TextureCan 当前接入的是 PBR 贴图目录");
        }
        let detail = self.detail(&req.asset_id).await?;
        let wanted = req
            .resolution
            .trim()
            .trim_end_matches(['k', 'K'])
            .parse::<u32>()
            .with_context(|| format!("无效的分辨率：{}", req.resolution))?;
        let Some(dl) = detail.downloads.iter().find(|d| d.resolution == wanted) else {
            bail!("该贴图不提供 {} 分辨率", req.resolution);
        };
        if !matches!(req.format.as_str(), "zip" | "jpg" | "png") {
            bail!("TextureCan 仅提供 ZIP 整包");
        }
        let rel_path = filename_from_url(&dl.url)?;
        let size = probe_content_length(
            &self.client,
            &dl.url,
            &[
                (reqwest::header::USER_AGENT.as_str(), UA),
                (
                    reqwest::header::REFERER.as_str(),
                    &format!("{BASE}/details/{}/", req.asset_id),
                ),
            ],
        )
        .await;
        Ok(ResolvedDownload {
            kind: AssetKind::Texture,
            resolution: format!("{}k", wanted),
            format: "zip".to_string(),
            groups: vec!["all".to_string()],
            files: vec![ResolvedFile {
                rel_path,
                url: dl.url.clone(),
                size,
                md5: String::new(),
                group: "all".to_string(),
                archive: Some(texture_archive_plan()),
                auth: None,
                referer: Some(format!("{BASE}/details/{}/", req.asset_id)),
            }],
        })
    }
}

fn parse_catalog(html: &str) -> Vec<AssetSummary> {
    let title_re = Regex::new(r#"(?s)<div class="texture-header"><a href="/details/(\d+)/">(.*?)</a></div>"#).unwrap();
    let img_re = Regex::new(r#"(?s)<div class="texture-img">.*?<img[^>]+src="([^"]+)""#).unwrap();
    let desc_re = Regex::new(r#"(?s)<div class="texture-desc">(.*?)</div>"#).unwrap();
    let code_re = Regex::new(r#"(?s)\s*\(([A-Za-z0-9][A-Za-z0-9 _-]*?)\s+\d+\)\s*$"#).unwrap();
    let slug_re = Regex::new(r#"/img/textures/([a-z0-9_\-]+)/"#).unwrap();
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for chunk in html.split("<div class=\"article-box\"").skip(1) {
        let block = &chunk[..chunk.len().min(4500)];
        let Some(cap) = title_re.captures(block) else { continue };
        let id = cap[1].to_string();
        if !seen.insert(id.clone()) {
            continue;
        }
        let raw_title = strip_html(&cap[2]);
        let (mut name, mut category) = (raw_title.clone(), None);
        if let Some(code) = code_re.captures(&raw_title) {
            let cat = code[1].trim().to_string();
            let stripped = code_re.replace(&raw_title, "").trim().to_string();
            if !stripped.is_empty() {
                name = stripped;
            }
            category = Some(cat);
        }
        let img_src = img_re.captures(block).map(|c| c[1].trim().to_string());
        let thumbnail = img_src
            .as_deref()
            .map(|src| {
                if src.starts_with("http") {
                    src.to_string()
                } else {
                    format!("{BASE}{src}")
                }
            })
            .unwrap_or_default();
        let description = desc_re
            .captures(block)
            .map(|c| strip_html(&c[1]))
            .unwrap_or_default();
        let mut categories = vec!["Textures".to_string()];
        if let Some(cat) = category {
            categories.push(cat);
        }
        let mut tags: Vec<String> = name
            .to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| w.len() > 2)
            .map(ToOwned::to_owned)
            .collect();
        if let Some(slug) = img_src
            .as_deref()
            .and_then(|src| slug_re.captures(src))
            .map(|c| c[1].to_string())
        {
            tags.push(slug.replace('_', " "));
        }
        tags.sort();
        tags.dedup();
        let mut attributes = HashMap::new();
        attributes.insert(
            "source_url".to_string(),
            json!(format!("{BASE}/details/{id}/")),
        );
        items.push(AssetSummary {
            id,
            provider: "texturecan".to_string(),
            kind: AssetKind::Texture,
            name: name.clone(),
            description: if description.is_empty() {
                format!("{name}：TextureCan 提供的 CC0 无缝 PBR 贴图，ZIP 整包含全部通道。")
            } else {
                description
            },
            thumbnail_url: thumbnail,
            categories,
            tags,
            authors: vec!["TextureCan".to_string()],
            downloads: 0,
            max_resolution: vec![4096, 4096],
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

fn parse_detail(html: &str) -> Result<TcDetail> {
    let h3_re = Regex::new(r#"(?s)<h3[^>]*>(.*?)</h3>"#)?;
    let name = h3_re
        .captures(html)
        .map(|c| strip_html(&c[1]))
        .and_then(|s| {
            s.rsplit('›')
                .next()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(ToOwned::to_owned)
        })
        .context("未解析到 TextureCan 贴图标题")?;
    let desc_re = Regex::new(r#"(?s)</h3>(.*?)<br\s*/?><br\s*/?>"#)?;
    let description = desc_re
        .captures(html)
        .map(|c| strip_html(&c[1]))
        .unwrap_or_default();
    let img_re = Regex::new(r#"(?s)<img[^>]+src="(/img/textures/[^"]+)"#)?;
    let thumbnail_url = img_re
        .captures(html)
        .map(|c| {
            let mut urls: Vec<&str> = img_re
                .captures_iter(html)
                .map(|cap| cap.get(1).unwrap().as_str())
                .collect();
            let pick = urls
                .iter()
                .position(|u| u.contains("_sphere_600") || u.contains("_preview"))
                .map(|idx| urls.remove(idx))
                .or_else(|| urls.last().copied())
                .unwrap_or(c[1].trim());
            pick.to_string()
        })
        .map(|src| format!("{BASE}{src}"))
        .unwrap_or_default();
    let dl_re = Regex::new(
        r#"(?s)<a[^>]+href="(/downloads/[^"]+\.zip)"[^>]*class=["']?download["']?[^>]*>(.*?)</a>"#,
    )?;
    let res_re = Regex::new(r#"(\d+)K"#)?;
    let mut downloads = Vec::new();
    for cap in dl_re.captures_iter(html) {
        let label = strip_html(&cap[2]);
        let url = format!("{BASE}{}", &cap[1]);
        let resolution = res_re
            .captures(&label)
            .and_then(|c| c[1].parse::<u32>().ok())
            .or_else(|| cap[1].rsplit('/').next().and_then(|f| res_re.captures(f)?.get(1)?.as_str().parse().ok()));
        if let Some(resolution) = resolution {
            if !downloads.iter().any(|d: &TcDownload| d.resolution == resolution) {
                downloads.push(TcDownload {
                    resolution,
                    label: format!("{resolution}K"),
                    url,
                });
            }
        }
    }
    if downloads.is_empty() {
        // Fallback in case the download anchor uses single quotes or extra spacing.
        let alt_re = Regex::new(r#"(?s)href="(/downloads/[^"]+\.zip)"#)?;
        for cap in alt_re.captures_iter(html) {
            let filename = cap[1].rsplit('/').next().unwrap_or(&cap[1]);
            if let Some(m) = res_re.captures(filename) {
                if let Ok(resolution) = m[1].parse::<u32>() {
                    if !downloads.iter().any(|d: &TcDownload| d.resolution == resolution) {
                        downloads.push(TcDownload {
                            resolution,
                            label: format!("{resolution}K"),
                            url: format!("{BASE}{}", &cap[1]),
                        });
                    }
                }
            }
        }
    }
    Ok(TcDetail {
        name,
        description,
        thumbnail_url,
        downloads,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_catalog_cards() {
        let html = r#"
        <div class="article-box">
          <div class="texture-header"><a href="/details/658/">Christmasy Diamond Shaped Pattern<br />(Paper 0037)</a></div>
          <div class="texture-img"><a href="/details/658/"><img src="/img/textures/paper_0037/paper_0037_sphere_300.png" alt="x" /></a></div>
          <div class="texture-desc">A wrapping paper has a pattern of diamonds.</div>
        </div>
        <div class="article-box">
          <div class="texture-header"><a href="/"><img src="/img/logo.png"></a></div>
        </div>"#;
        let items = parse_catalog(html);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "658");
        assert_eq!(items[0].name, "Christmasy Diamond Shaped Pattern");
        assert!(items[0].categories.contains(&"Paper".to_string()));
        assert!(items[0].thumbnail_url.ends_with("paper_0037_sphere_300.png"));
    }

    #[test]
    fn parses_detail_downloads() {
        let html = r#"
        <h3>PBR CG Textures › <a href="/category/Paper/">Paper</a> › Christmasy Diamond Shaped Pattern (Paper 0037)</h3>
        A wrapping paper has a pattern of diamonds.<br /><br />
        <img src="/img/textures/paper_0037/paper_0037_sphere_600.png" />
        <a href="/downloads/paper_0037/paper_0037_4k_abc.zip" class="download" target="_blank">4K Maps</a>
        <a href="/downloads/paper_0037/paper_0037_2k_def.zip" class="download" target="_blank">2K Maps</a>
        <a href="/downloads/paper_0037/paper_0037_1k_ghi.zip" class="download" target="_blank">1K Maps</a>"#;
        let detail = parse_detail(html).unwrap();
        assert_eq!(detail.name, "Christmasy Diamond Shaped Pattern (Paper 0037)");
        assert!(detail.thumbnail_url.ends_with("_sphere_600.png"));
        assert_eq!(detail.downloads.len(), 3);
        assert!(detail.downloads.iter().any(|d| d.resolution == 4 && d.url.ends_with("4k_abc.zip")));
    }
}