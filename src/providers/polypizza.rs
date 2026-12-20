use super::{parse_date_to_unix, AssetProvider};
use crate::config::{poly_pizza_api_key, AppConfig};
use crate::models::*;
use anyhow::{anyhow, bail, Context, Result};
use async_trait::async_trait;
use futures_util::stream::{self, StreamExt};
use serde_json::Value;
use std::sync::{Arc, RwLock};

const API_BASE: &str = "https://api.poly.pizza/v1.1";
const SITE_QUERY: &str = "pizza";
const PAGE_LIMIT: usize = 32;
const PAGES_PER_CATEGORY: usize = 2;
const CATEGORY_COUNT: usize = 12;
const CATALOG_CONCURRENCY: usize = 4;

fn missing_key_message() -> String {
    "尚未配置 Poly Pizza API Key：请前往 https://poly.pizza/settings/api 创建免费 App，并在 PolyForge「设置 → 来源账号」中填写（或设置环境变量 POLY_PIZZA_API_KEY）".to_string()
}

fn invalid_key_message() -> String {
    "Poly Pizza API Key 无效或已失效：请到 https://poly.pizza/settings/api 查看，并在 PolyForge「设置 → 来源账号」中更新".to_string()
}

pub struct PolyPizzaProvider {
    client: reqwest::Client,
    config: Arc<RwLock<AppConfig>>,
}

impl PolyPizzaProvider {
    pub fn new(client: reqwest::Client, config: Arc<RwLock<AppConfig>>) -> Self {
        Self { client, config }
    }

    fn api_key(&self) -> Option<String> {
        let cfg = self.config.read().unwrap();
        poly_pizza_api_key(&cfg)
    }

    async fn fetch_model(&self, key: &str, asset_id: &str) -> Result<Value> {
        let url = format!("{API_BASE}/model/{}", urlencoding::encode(asset_id));
        let resp = self
            .client
            .get(&url)
            .header("x-auth-token", key)
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .with_context(|| format!("请求 Poly Pizza 模型详情失败（{asset_id}）"))?;
        let status = resp.status();
        if status.as_u16() == 401 || status.as_u16() == 403 {
            bail!("{}", invalid_key_message());
        }
        if status.as_u16() == 404 {
            bail!("Poly Pizza 未找到模型 {asset_id}");
        }
        if !status.is_success() {
            bail!("Poly Pizza 模型接口返回 HTTP {status}（{asset_id}）");
        }
        let value: Value = resp.json().await.context("解析 Poly Pizza 模型 JSON 失败")?;
        if !value.is_object() {
            bail!("Poly Pizza 模型响应格式异常（{asset_id}）");
        }
        Ok(value)
    }
}

async fn fetch_search_page(
    client: &reqwest::Client,
    key: &str,
    category: usize,
    page: usize,
) -> Result<Value> {
    let resp = client
        .get(format!("{API_BASE}/search"))
        .query(&[
            ("Limit", PAGE_LIMIT.to_string()),
            ("Page", page.to_string()),
            ("Category", category.to_string()),
            ("site", SITE_QUERY.to_string()),
        ])
        .header("x-auth-token", key)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .with_context(|| format!("请求 Poly Pizza 目录失败（分类 {category} 第 {page} 页）"))?;
    let status = resp.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        bail!("{}", invalid_key_message());
    }
    if !status.is_success() {
        bail!("Poly Pizza 目录接口返回 HTTP {status}（分类 {category} 第 {page} 页）");
    }
    let value: Value = resp.json().await.context("解析 Poly Pizza 目录 JSON 失败")?;
    Ok(value)
}

async fn probe_content_length(client: &reqwest::Client, url: &str, key: &str) -> u64 {
    if let Ok(resp) = client
        .head(url)
        .header("x-auth-token", key)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Some(len) = resp
                .headers()
                .get(reqwest::header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
            {
                if len > 0 {
                    return len;
                }
            }
        }
    }
    if let Ok(resp) = client
        .get(url)
        .header("x-auth-token", key)
        .header(reqwest::header::RANGE, "bytes=0-0")
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
    {
        if let Some(range) = resp
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
        {
            if let Some(total) = range.rsplit('/').next().and_then(|v| v.trim().parse::<u64>().ok()) {
                if total > 0 {
                    return total;
                }
            }
        }
    }
    0
}

#[async_trait]
impl AssetProvider for PolyPizzaProvider {
    fn info(&self) -> ProviderInfo {
        let configured = self.api_key().is_some();
        ProviderInfo {
            id: "polypizza".to_string(),
            name: "Poly Pizza".to_string(),
            short_name: "PP".to_string(),
            description: "低多边形 3D 模型聚合站，收录大量 CC0 与 CC-BY 3.0 的免费低模（含 Google Poly 存档）。模型为单文件 GLB，可直接在浏览器与主流引擎中使用。".to_string(),
            homepage: "https://poly.pizza/".to_string(),
            license: "CC0 1.0 / CC-BY 3.0".to_string(),
            license_url: "https://poly.pizza/licenses".to_string(),
            kinds: vec![AssetKind::Model],
            status: "active".to_string(),
            features: vec![
                "12 个分类的低模精选目录".to_string(),
                "单文件 GLB 下载，本地即时预览".to_string(),
                "逐模型标注 CC0 / CC-BY 许可与署名".to_string(),
                "API Key 本地保存，支持环境变量".to_string(),
            ],
            requires_auth: true,
            auth_configured: configured,
            auth_note: "需要免费 API Key：在 https://poly.pizza/settings/api 创建 App 后复制到「设置 → 来源账号」，或设置环境变量 POLY_PIZZA_API_KEY。".to_string(),
        }
    }

    async fn fetch_catalog(&self, kind: AssetKind) -> Result<Vec<AssetSummary>> {
        if kind == AssetKind::Texture {
            return Ok(Vec::new());
        }
        let key = self.api_key().ok_or_else(|| anyhow!(missing_key_message()))?;
        if key.trim().is_empty() {
            bail!("{}", missing_key_message());
        }

        let tasks: Vec<(usize, usize)> = (0..CATEGORY_COUNT)
            .flat_map(|cat| (0..PAGES_PER_CATEGORY).map(move |page| (cat, page)))
            .collect();
        let client = self.client.clone();
        let key_ref = key.clone();
        let results: Vec<Result<Value>> = stream::iter(tasks)
            .map(|(cat, page)| {
                let client = client.clone();
                let key = key_ref.clone();
                async move { fetch_search_page(&client, &key, cat, page).await }
            })
            .buffer_unordered(CATALOG_CONCURRENCY)
            .collect()
            .await;

        let mut items: Vec<AssetSummary> = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut errors: Vec<String> = Vec::new();
        for res in results {
            match res {
                Ok(value) => {
                    if let Some(arr) = value.get("results").and_then(Value::as_array) {
                        for item in arr {
                            if let Some(summary) = parse_item(item) {
                                if seen.insert(summary.id.clone()) {
                                    items.push(summary);
                                }
                            }
                        }
                    }
                }
                Err(e) => errors.push(format!("{e:#}")),
            }
        }
        if items.is_empty() && !errors.is_empty() {
            bail!("{}", errors[0]);
        }
        if !errors.is_empty() {
            tracing::warn!("Poly Pizza 部分目录加载失败：{}", errors.join("；"));
        }
        if items.is_empty() {
            bail!("Poly Pizza 目录为空，请检查账号 API Key 是否可用");
        }
        items.sort_by(|a, b| {
            b.likes
                .unwrap_or(0)
                .cmp(&a.likes.unwrap_or(0))
                .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
        });
        Ok(items)
    }

    async fn fetch_file_catalog(&self, asset_id: &str, kind: AssetKind) -> Result<FileCatalog> {
        if kind == AssetKind::Texture {
            bail!("Poly Pizza 仅提供 3D 模型");
        }
        let key = self.api_key().ok_or_else(|| anyhow!(missing_key_message()))?;
        let value = self.fetch_model(&key, asset_id).await?;
        let download = value
            .get("Download")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if download.is_empty() {
            bail!("该 Poly Pizza 模型没有可用的 GLB 下载地址");
        }
        let size = probe_content_length(&self.client, &download, &key).await;
        Ok(FileCatalog {
            asset_id: asset_id.to_string(),
            provider: "polypizza".to_string(),
            kind: AssetKind::Model,
            resolutions: vec![ResolutionFiles {
                id: "source".to_string(),
                label: "原始 GLB".to_string(),
                groups: vec![FileGroup {
                    id: "glb".to_string(),
                    label: "GLB 2.0 · 单文件模型".to_string(),
                    recommended: true,
                    formats: vec![FileFormatOption {
                        id: "glb".to_string(),
                        label: "GLB".to_string(),
                        size,
                        file_count: 1,
                    }],
                }],
            }],
        })
    }

    async fn resolve_download(&self, req: &ResolveRequest) -> Result<ResolvedDownload> {
        if req.kind == AssetKind::Texture {
            bail!("Poly Pizza 仅提供 3D 模型");
        }
        let format = req.format.trim().to_ascii_lowercase();
        if format != "glb" {
            bail!("Poly Pizza 仅支持 GLB 格式（收到 {format}）");
        }
        let key = self.api_key().ok_or_else(|| anyhow!(missing_key_message()))?;
        let value = self.fetch_model(&key, &req.asset_id).await?;
        let download = value
            .get("Download")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if download.is_empty() {
            bail!("该 Poly Pizza 模型没有可用的 GLB 下载地址");
        }
        let title = value
            .get("Title")
            .and_then(Value::as_str)
            .unwrap_or(&req.asset_id);
        let rel_path = format!("{}.glb", slugify(title, &req.asset_id));
        let size = probe_content_length(&self.client, &download, &key).await;
        Ok(ResolvedDownload {
            kind: AssetKind::Model,
            resolution: "source".to_string(),
            format: "glb".to_string(),
            groups: vec!["glb".to_string()],
            files: vec![ResolvedFile {
                rel_path,
                url: download,
                size,
                md5: String::new(),
                group: "glb".to_string(),
                archive: None,
                auth: Some("polypizza".to_string()),
                referer: None,
            }],
        })
    }
}

pub fn slugify(title: &str, fallback: &str) -> String {
    let mut out = String::new();
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    let chosen = if trimmed.is_empty() {
        fallback
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect::<String>()
    } else {
        trimmed.chars().take(64).collect::<String>()
    };
    if chosen.is_empty() {
        "model".to_string()
    } else {
        chosen
    }
}

fn scalar_u64(value: Option<&Value>) -> Option<u64> {
    match value {
        Some(Value::Number(n)) => n.as_u64(),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    }
}

fn scalar_bool(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

pub fn parse_item(value: &Value) -> Option<AssetSummary> {
    let id = value
        .get("ID")
        .or_else(|| value.get("Id"))
        .and_then(Value::as_str)?
        .trim()
        .to_string();
    if id.is_empty() {
        return None;
    }
    let title = value
        .get("Title")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&id)
        .trim()
        .to_string();
    let description = value
        .get("Description")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let creator = value
        .get("Creator")
        .and_then(|c| c.get("Username"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let authors = creator.into_iter().collect::<Vec<_>>();
    let category = value
        .get("Category")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let categories = category.iter().cloned().collect::<Vec<_>>();
    let mut tags: Vec<String> = value
        .get("Tags")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    tags.dedup();
    tags.truncate(32);
    let licence = value
        .get("Licence")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let attribution = value
        .get("Attribution")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let download = value
        .get("Download")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut attributes: std::collections::HashMap<String, Value> = std::collections::HashMap::new();
    if !attribution.is_empty() {
        attributes.insert("attribution".to_string(), Value::String(attribution));
    }
    if !download.is_empty() {
        attributes.insert("download_url".to_string(), Value::String(download));
    }
    attributes.insert(
        "animated".to_string(),
        Value::Bool(scalar_bool(value.get("Animated"))),
    );
    attributes.insert(
        "source_url".to_string(),
        Value::String(format!("https://poly.pizza/m/{id}")),
    );
    if let Some(cat) = &category {
        attributes.insert("category".to_string(), Value::String(cat.clone()));
    }

    Some(AssetSummary {
        id,
        provider: "polypizza".to_string(),
        kind: AssetKind::Model,
        name: title,
        description,
        thumbnail_url: value
            .get("Thumbnail")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        categories,
        tags,
        authors,
        downloads: 0,
        max_resolution: Vec::new(),
        dimensions: Vec::new(),
        polycount: scalar_u64(value.get("Tri Count").or_else(|| value.get("TriCount"))),
        date_published: value
            .get("Uploaded")
            .or_else(|| value.get("Upload"))
            .and_then(Value::as_str)
            .and_then(parse_date_to_unix),
        license: licence,
        likes: None,
        views: None,
        attributes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_poly_pizza_model() {
        let raw = json!({
            "ID": "BwwnUrWGmV",
            "Title": "Police Car",
            "Attribution": "Police Car by Quaternius, https://poly.pizza/m/BwwnUrWGmV.",
            "Thumbnail": "https://static.poly.pizza/thumb.webp",
            "Download": "https://static.poly.pizza/model.glb",
            "Tri Count": 2370,
            "Creator": {"Username": "Quaternius"},
            "Uploaded": "2017-10-22T04:19:30.123Z",
            "Category": "Transport",
            "Tags": ["Car", "Vehicle", "Police Car"],
            "Licence": "CC0 1.0",
            "Animated": false
        });
        let item = parse_item(&raw).unwrap();
        assert_eq!(item.id, "BwwnUrWGmV");
        assert_eq!(item.name, "Police Car");
        assert_eq!(item.polycount, Some(2370));
        assert_eq!(item.license.as_deref(), Some("CC0 1.0"));
        assert_eq!(item.authors, vec!["Quaternius".to_string()]);
        assert_eq!(item.categories, vec!["Transport".to_string()]);
        assert_eq!(item.tags[2], "police car");
        assert_eq!(item.thumbnail_url, "https://static.poly.pizza/thumb.webp");
        assert!(item.date_published.is_some());
        assert_eq!(
            item.attributes.get("download_url").and_then(Value::as_str),
            Some("https://static.poly.pizza/model.glb")
        );
    }

    #[test]
    fn slugifies_titles() {
        assert_eq!(slugify("Police Car 01", "id"), "police-car-01");
        assert_eq!(slugify("低模 苹果", "abc_123"), "abc_123");
        assert_eq!(slugify("", "id"), "id");
    }
}