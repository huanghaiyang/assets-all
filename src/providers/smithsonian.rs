use super::{
    filename_from_url, model_archive_plan, strip_html, AssetProvider, BROWSER_UA,
};
use crate::models::*;
use anyhow::{anyhow, bail, Context, Result};
use async_trait::async_trait;
use futures_util::stream::{self, StreamExt};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

const API: &str = "https://3d-api.si.edu/api/v1.0/content/file/search";
const UA: &str = BROWSER_UA;
const PAGE_ROWS: usize = 1000;
const MAX_CATALOG_PAGES: usize = 4;

#[derive(Debug, Clone)]
struct SiOption {
    resolution: String,
    resolution_label: String,
    group_id: String,
    group_label: String,
    format_id: String,
    format_label: String,
    recommended: bool,
    uri: String,
    size: u64,
    archive: bool,
}

pub struct SmithsonianProvider {
    client: reqwest::Client,
}

impl SmithsonianProvider {
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }

    async fn api_get(&self, url: &str) -> Result<Value> {
        let mut last_error = None;
        for attempt in 0..3 {
            let resp = self
                .client
                .get(url)
                .timeout(Duration::from_secs(45))
                .header(reqwest::header::USER_AGENT, UA)
                .header(reqwest::header::ACCEPT, "application/json")
                .send()
                .await;
            match resp {
                Ok(resp) if resp.status().is_success() => match resp.json::<Value>().await {
                    Ok(value) => return Ok(value),
                    Err(err) => last_error = Some(anyhow!("解析 Smithsonian JSON 失败：{err}")),
                },
                Ok(resp) => last_error = Some(anyhow!("Smithsonian API 返回 HTTP {}", resp.status().as_u16())),
                Err(err) => last_error = Some(anyhow!("请求失败：{err}")),
            }
            if attempt < 2 {
                tokio::time::sleep(Duration::from_millis(500 * (attempt as u64 + 1))).await;
            }
        }
        Err(last_error.unwrap_or_else(|| anyhow!("请求 Smithsonian 3D API 失败")))
    }

    async fn rows_for_model(&self, asset_id: &str) -> Result<Vec<Value>> {
        let id = clean_model_id(asset_id)?;
        let url = format!(
            "{API}?rows=100&model_url={}",
            urlencoding::encode(&format!("3d_package:{id}"))
        );
        let value = self.api_get(&url).await?;
        let rows = value
            .get("rows")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if rows.is_empty() {
            bail!("Smithsonian 未找到该 3D 模型");
        }
        Ok(rows)
    }
}

#[async_trait]
impl AssetProvider for SmithsonianProvider {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: "smithsonian".to_string(),
            name: "Smithsonian 3D".to_string(),
            short_name: "SI".to_string(),
            description:
                "史密森尼学会 Open Access 3D 开放馆藏，全部 CC0 公有领域许可；提供可直接预览的 GLB 以及 glTF / OBJ / USDZ 多格式下载包。"
                    .to_string(),
            homepage: "https://3d.si.edu/explore/".to_string(),
            license: "CC0 1.0".to_string(),
            license_url: "https://creativecommons.org/publicdomain/zero/1.0/".to_string(),
            kinds: vec![AssetKind::Model],
            status: "ready".to_string(),
            features: vec![
                "CC0 免账号".to_string(),
                "博物馆级高精度 3D 藏品".to_string(),
                "GLB / glTF / OBJ / USDZ".to_string(),
                "GLB 可直接实时预览".to_string(),
            ],
            requires_auth: false,
            auth_configured: true,
            auth_note: String::new(),
        }
    }

    async fn fetch_catalog(&self, kind: AssetKind) -> Result<Vec<AssetSummary>> {
        if kind != AssetKind::Model {
            bail!("Smithsonian 3D 仅提供 3D 模型");
        }
        let first_url = format!("{API}?rows={PAGE_ROWS}&start=0");
        let first = self.api_get(&first_url).await?;
        let row_count = first
            .get("rowCount")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let total_pages = if row_count > 0 {
            ((row_count + PAGE_ROWS - 1) / PAGE_ROWS).clamp(1, MAX_CATALOG_PAGES)
        } else {
            1
        };
        let mut all_rows = first
            .get("rows")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if total_pages > 1 {
            let starts: Vec<usize> = (1..total_pages).map(|p| p * PAGE_ROWS).collect();
            let fetched: Vec<Result<Value>> = stream::iter(starts)
                .map(|start| {
                    let url = format!("{API}?rows={PAGE_ROWS}&start={start}");
                    async move { self.api_get(&url).await }
                })
                .buffer_unordered(3)
                .collect()
                .await;
            for res in fetched {
                match res {
                    Ok(value) => {
                        if let Some(rows) = value.get("rows").and_then(Value::as_array) {
                            all_rows.extend(rows.iter().cloned());
                        }
                    }
                    Err(err) => tracing::warn!("Smithsonian 目录分页抓取失败：{err}"),
                }
            }
        }
        let items = summaries_from_rows(&all_rows);
        if items.is_empty() {
            bail!("Smithsonian 目录解析为空，API 结构可能已变化");
        }
        Ok(items)
    }

    async fn fetch_file_catalog(&self, asset_id: &str, kind: AssetKind) -> Result<FileCatalog> {
        if kind != AssetKind::Model {
            bail!("Smithsonian 3D 仅提供 3D 模型");
        }
        let rows = self.rows_for_model(asset_id).await?;
        let options = build_options(&rows);
        if options.is_empty() {
            bail!("该 Smithsonian 模型暂未找到可下载的 3D 文件");
        }
        let mut by_res: BTreeMap<String, Vec<&SiOption>> = BTreeMap::new();
        for opt in &options {
            by_res.entry(opt.resolution.clone()).or_default().push(opt);
        }
        let mut resolutions = Vec::new();
        for res_id in ["standard", "source"] {
            if let Some(opts) = by_res.get(res_id) {
                let groups = opts
                    .iter()
                    .map(|opt| FileGroup {
                        id: opt.group_id.clone(),
                        label: opt.group_label.clone(),
                        recommended: opt.recommended,
                        formats: vec![FileFormatOption {
                            id: opt.format_id.clone(),
                            label: opt.format_label.clone(),
                            size: opt.size,
                            file_count: 1,
                        }],
                    })
                    .collect();
                resolutions.push(ResolutionFiles {
                    id: res_id.to_string(),
                    label: opts[0].resolution_label.clone(),
                    groups,
                });
            }
        }
        Ok(FileCatalog {
            asset_id: asset_id.to_string(),
            provider: "smithsonian".to_string(),
            kind,
            resolutions,
        })
    }

    async fn resolve_download(&self, req: &ResolveRequest) -> Result<ResolvedDownload> {
        if req.kind != AssetKind::Model {
            bail!("Smithsonian 3D 仅提供 3D 模型");
        }
        let rows = self.rows_for_model(&req.asset_id).await?;
        let options = build_options(&rows);
        let res = req.resolution.trim().to_ascii_lowercase();
        let fmt = req.format.trim().to_ascii_lowercase();
        let wanted_res = if res == "source" || res == "full" {
            "source".to_string()
        } else {
            "standard".to_string()
        };
        let chosen = options
            .iter()
            .find(|o| o.resolution == wanted_res && o.group_id.eq_ignore_ascii_case(&fmt))
            .or_else(|| {
                options
                    .iter()
                    .find(|o| o.resolution == wanted_res && o.format_id.eq_ignore_ascii_case(&fmt))
            })
            .or_else(|| options.iter().find(|o| o.resolution == wanted_res && o.recommended))
            .or_else(|| options.iter().find(|o| o.resolution == wanted_res))
            .cloned()
            .context("该 Smithsonian 模型不提供所选分辨率 / 格式")?;
        let rel_path = filename_from_url(&chosen.uri)?;
        let archive = if chosen.archive {
            Some(model_archive_plan())
        } else {
            None
        };
        Ok(ResolvedDownload {
            kind: AssetKind::Model,
            resolution: chosen.resolution.clone(),
            format: chosen.group_id.clone(),
            groups: vec![chosen.group_id.clone()],
            files: vec![ResolvedFile {
                rel_path,
                url: chosen.uri.clone(),
                size: chosen.size,
                md5: String::new(),
                group: chosen.group_id.clone(),
                archive,
                auth: None,
                referer: None,
            }],
        })
    }
}

fn clean_model_id(input: &str) -> Result<String> {
    let trimmed = input.trim().trim_start_matches("3d_package:");
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!("无效的 Smithsonian 模型标识");
    }
    Ok(trimmed.to_string())
}

fn content(row: &Value) -> Option<&Value> {
    row.get("content")
}

fn row_str<'a>(row: &'a Value, key: &str) -> Option<&'a str> {
    content(row)?.get(key).and_then(Value::as_str)
}

fn summaries_from_rows(rows: &[Value]) -> Vec<AssetSummary> {
    struct Group {
        title: String,
        thumb_rank: u8,
        thumb: String,
        fallback_thumb: String,
    }
    let mut groups: HashMap<String, Group> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for row in rows {
        let Some(model_url) = row_str(row, "model_url") else { continue };
        let Some(raw_id) = model_url.strip_prefix("3d_package:") else { continue };
        let Ok(id) = clean_model_id(raw_id) else { continue };
        let title = row
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&id)
            .to_string();
        let usage = row_str(row, "usage").unwrap_or("");
        let quality = row_str(row, "quality").unwrap_or("");
        let uri = row_str(row, "uri").unwrap_or("").to_string();
        let entry = groups.entry(id.clone()).or_insert_with(|| {
            order.push(id.clone());
            Group {
                title: title.clone(),
                thumb_rank: 0,
                thumb: String::new(),
                fallback_thumb: String::new(),
            }
        });
        if usage == "Image2D" && !uri.is_empty() {
            let rank = match quality {
                "Thumb" => 3u8,
                "Medium" => 2,
                "High" => 1,
                _ => 0,
            };
            if rank > entry.thumb_rank {
                entry.thumb_rank = rank;
                entry.thumb = uri.clone();
            }
            if entry.fallback_thumb.is_empty() {
                entry.fallback_thumb = uri;
            }
        }
    }
    let mut items = Vec::new();
    for id in order {
        let Some(group) = groups.remove(&id) else { continue };
        let title = strip_html(&group.title);
        let thumbnail_url = if !group.thumb.is_empty() {
            group.thumb
        } else {
            group.fallback_thumb
        };
        let mut categories = vec!["3D".to_string(), "Smithsonian".to_string()];
        let lower = title.to_ascii_lowercase();
        if lower.contains("chair") || lower.contains("table") || lower.contains("furniture") {
            categories.push("Furniture".to_string());
        } else if lower.contains("animal") || lower.contains("bird") || lower.contains("fish") {
            categories.push("Natural History".to_string());
        }
        let mut tags: Vec<String> = title
            .to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| w.len() > 2)
            .map(ToOwned::to_owned)
            .collect();
        tags.push("museum".to_string());
        tags.push("open access".to_string());
        tags.sort();
        tags.dedup();
        let mut attributes = HashMap::new();
        attributes.insert(
            "source_url".to_string(),
            json!(format!("https://3d.si.edu/object/3d/{id}")),
        );
        attributes.insert(
            "model_url".to_string(),
            json!(format!("3d_package:{id}")),
        );
        items.push(AssetSummary {
            id,
            provider: "smithsonian".to_string(),
            kind: AssetKind::Model,
            name: title.clone(),
            description: format!(
                "{title}：Smithsonian Open Access 3D 数字藏品（CC0），支持 GLB 实时预览，并可下载 glTF / OBJ / USDZ 多格式。"
            ),
            thumbnail_url,
            categories,
            tags,
            authors: vec!["Smithsonian Institution".to_string()],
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
    items.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    items
}

fn file_size(row: &Value) -> u64 {
    content(row)
        .and_then(|c| c.get("file_size").or_else(|| c.get("size")))
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
}

fn build_options(rows: &[Value]) -> Vec<SiOption> {
    let mut low_glb: Vec<(&Value, &str)> = Vec::new();
    let mut low_gltf_zip: Vec<(&Value, &str)> = Vec::new();
    let mut low_obj_zip: Vec<(&Value, &str)> = Vec::new();
    let mut low_usdz: Vec<(&Value, &str)> = Vec::new();
    let mut full_obj_zip: Vec<(&Value, &str)> = Vec::new();
    let mut full_other: Vec<(&Value, &str)> = Vec::new();

    for row in rows {
        if row_str(row, "usage") != Some("Download3D") {
            continue;
        }
        let Some(uri) = row_str(row, "uri").filter(|u| u.starts_with("http")) else {
            continue;
        };
        let quality = row_str(row, "quality").unwrap_or("");
        let file_type = row_str(row, "file_type").unwrap_or("").to_ascii_lowercase();
        let model_type = row_str(row, "model_type").unwrap_or("").to_ascii_lowercase();
        match quality {
            "Low_resolution" => {
                if file_type == "glb" && model_type == "glb" {
                    low_glb.push((row, uri));
                } else if file_type == "zip" && model_type == "gltf" {
                    low_gltf_zip.push((row, uri));
                } else if file_type == "zip" && model_type == "obj" {
                    low_obj_zip.push((row, uri));
                } else if file_type == "usdz" || model_type == "usdz" {
                    low_usdz.push((row, uri));
                }
            }
            "Full_resolution" => {
                if file_type == "zip" && model_type == "obj" {
                    full_obj_zip.push((row, uri));
                } else {
                    full_other.push((row, uri));
                }
            }
            "iOS_AR_model" => {
                if file_type == "usdz" || model_type == "usdz" {
                    low_usdz.push((row, uri));
                }
            }
            _ => {}
        }
    }

    let pick_best = |list: &[(&Value, &str)]| -> Option<(String, u64)> {
        list.iter()
            .max_by_key(|(row, _)| file_size(row))
            .map(|(row, uri)| (uri.to_string(), file_size(row)))
    };
    let mut options = Vec::new();
    if let Some((uri, size)) = pick_best(&low_glb) {
        options.push(SiOption {
            resolution: "standard".to_string(),
            resolution_label: "标准精度（约 150k 面）".to_string(),
            group_id: "glb".to_string(),
            group_label: "GLB 2.0 · 单文件模型".to_string(),
            format_id: "glb".to_string(),
            format_label: "GLB · 单文件".to_string(),
            recommended: true,
            uri,
            size,
            archive: false,
        });
    }
    if let Some((uri, size)) = pick_best(&low_gltf_zip) {
        options.push(SiOption {
            resolution: "standard".to_string(),
            resolution_label: "标准精度（约 150k 面）".to_string(),
            group_id: "gltf".to_string(),
            group_label: "glTF 2.0 · ZIP 包（含贴图）".to_string(),
            format_id: "gltf".to_string(),
            format_label: "glTF · ZIP 整包".to_string(),
            recommended: options.is_empty(),
            uri,
            size,
            archive: true,
        });
    }
    if let Some((uri, size)) = pick_best(&low_obj_zip) {
        options.push(SiOption {
            resolution: "standard".to_string(),
            resolution_label: "标准精度（约 150k 面）".to_string(),
            group_id: "obj".to_string(),
            group_label: "OBJ · ZIP 包（含材质贴图）".to_string(),
            format_id: "obj".to_string(),
            format_label: "OBJ · ZIP 整包".to_string(),
            recommended: options.is_empty(),
            uri,
            size,
            archive: true,
        });
    }
    if let Some((uri, size)) = pick_best(&low_usdz) {
        options.push(SiOption {
            resolution: "standard".to_string(),
            resolution_label: "标准精度（约 150k 面）".to_string(),
            group_id: "usdz".to_string(),
            group_label: "USDZ · AR 快速查看".to_string(),
            format_id: "usdz".to_string(),
            format_label: "USDZ · 单文件".to_string(),
            recommended: false,
            uri,
            size,
            archive: false,
        });
    }
    if let Some((uri, size)) = pick_best(&full_obj_zip) {
        options.push(SiOption {
            resolution: "source".to_string(),
            resolution_label: "完整精度（原始大文件）".to_string(),
            group_id: "obj".to_string(),
            group_label: "OBJ 完整精度 · ZIP（体积较大）".to_string(),
            format_id: "obj".to_string(),
            format_label: "OBJ · ZIP 整包".to_string(),
            recommended: true,
            uri,
            size,
            archive: true,
        });
    } else if let Some((uri, size)) = pick_best(&full_other) {
        let row = full_other
            .iter()
            .max_by_key(|(row, _)| file_size(row))
            .map(|(row, _)| *row)
            .unwrap();
        let file_type = row_str(row, "file_type").unwrap_or("");
        let model_type = row_str(row, "model_type").unwrap_or("");
        let group_id = if !model_type.is_empty() {
            model_type.to_string()
        } else {
            file_type.to_string()
        };
        let archive = file_type.eq_ignore_ascii_case("zip");
        options.push(SiOption {
            resolution: "source".to_string(),
            resolution_label: "完整精度（原始大文件）".to_string(),
            group_id: group_id.clone(),
            group_label: format!("{} 完整精度", group_id.to_ascii_uppercase()),
            format_id: group_id.clone(),
            format_label: format!("{} · 原始文件", group_id.to_ascii_uppercase()),
            recommended: true,
            uri,
            size,
            archive,
        });
    }
    options
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_rows() -> Vec<Value> {
        vec![
            json!({"title": "Side Chair", "content": {"usage": "Download3D", "quality": "Low_resolution", "file_type": "glb", "model_type": "glb", "file_size": 1000, "uri": "https://example.com/chair-low.glb", "model_url": "3d_package:abc-123"}}),
            json!({"title": "Side Chair", "content": {"usage": "Download3D", "quality": "Low_resolution", "file_type": "glb", "model_type": "glb", "file_size": 500, "uri": "https://example.com/chair-low-draco.glb", "model_url": "3d_package:abc-123"}}),
            json!({"title": "Side Chair", "content": {"usage": "Download3D", "quality": "Low_resolution", "file_type": "zip", "model_type": "gltf", "file_size": 2000, "uri": "https://example.com/chair-gltf.zip", "model_url": "3d_package:abc-123"}}),
            json!({"title": "Side Chair", "content": {"usage": "Download3D", "quality": "Full_resolution", "file_type": "zip", "model_type": "obj", "file_size": 9000, "uri": "https://example.com/chair-full.zip", "model_url": "3d_package:abc-123"}}),
            json!({"title": "Side Chair", "content": {"usage": "Image2D", "quality": "Thumb", "file_type": "jpg", "uri": "https://example.com/thumb.jpg", "model_url": "3d_package:abc-123"}}),
            json!({"title": "Side Chair", "content": {"usage": "Image2D", "quality": "High", "file_type": "jpg", "uri": "https://example.com/high.jpg", "model_url": "3d_package:abc-123"}}),
        ]
    }

    #[test]
    fn groups_rows_into_summaries_and_options() {
        let rows = sample_rows();
        let summaries = summaries_from_rows(&rows);
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].id, "abc-123");
        assert_eq!(summaries[0].thumbnail_url, "https://example.com/thumb.jpg");

        let options = build_options(&rows);
        let glb = options.iter().find(|o| o.group_id == "glb").unwrap();
        assert_eq!(glb.uri, "https://example.com/chair-low.glb");
        assert_eq!(glb.size, 1000);
        assert!(glb.recommended);
        assert!(!glb.archive);
        assert!(options.iter().any(|o| o.resolution == "standard" && o.group_id == "gltf"));
        assert!(options.iter().any(|o| o.resolution == "source" && o.group_id == "obj" && o.size == 9000));
    }

    #[test]
    fn validates_model_ids() {
        assert_eq!(clean_model_id("3d_package:abc-123").unwrap(), "abc-123");
        assert!(clean_model_id("../evil").is_err());
    }
}