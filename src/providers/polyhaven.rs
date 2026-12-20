use super::{filename_from_url, sanitize_relative_path, AssetProvider};
use crate::models::*;
use anyhow::{anyhow, bail, Context, Result};
use async_trait::async_trait;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::RwLock;
use std::time::{Duration, Instant};

const API_BASE: &str = "https://api.polyhaven.com";
const THUMB_WIDTH: &str = "800";
const THUMB_HEIGHT: &str = "600";
const MANIFEST_TTL: Duration = Duration::from_secs(600);

const NON_TEXTURE_KEYS: &[&str] = &["blend", "gltf", "fbx", "usd", "usdz", "mtlx"];
const MODEL_FORMATS: &[(&str, &str)] = &[
    ("gltf", "glTF 2.0"),
    ("fbx", "FBX"),
    ("blend", "Blender"),
    ("usd", "USD"),
];

struct CachedManifest {
    at: Instant,
    value: Value,
}

pub struct PolyHavenProvider {
    client: reqwest::Client,
    manifests: RwLock<HashMap<String, CachedManifest>>,
}

impl PolyHavenProvider {
    pub fn new(client: reqwest::Client) -> Self {
        Self {
            client,
            manifests: RwLock::new(HashMap::new()),
        }
    }

    async fn fetch_manifest(&self, asset_id: &str) -> Result<Value> {
        if let Some(hit) = self.manifests.read().unwrap().get(asset_id) {
            if hit.at.elapsed() < MANIFEST_TTL {
                return Ok(hit.value.clone());
            }
        }

        let url = format!("{API_BASE}/files/{}", urlencoding::encode(asset_id));
        let resp = self
            .client
            .get(&url)
            .send()
            .await
            .with_context(|| format!("请求 Poly Haven 文件清单失败（{asset_id}）"))?;
        let status = resp.status();
        if !status.is_success() {
            bail!("Poly Haven 文件清单接口返回 HTTP {status}（{asset_id}）");
        }
        let value: Value = resp.json().await.context("解析文件清单 JSON 失败")?;
        if !value.is_object() {
            bail!("文件清单格式异常（{asset_id}）");
        }

        self.manifests.write().unwrap().insert(
            asset_id.to_string(),
            CachedManifest {
                at: Instant::now(),
                value: value.clone(),
            },
        );
        Ok(value)
    }
}

#[async_trait]
impl AssetProvider for PolyHavenProvider {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: "polyhaven".to_string(),
            name: "Poly Haven".to_string(),
            short_name: "PH".to_string(),
            description: "全球知名的 CC0 开放资产库，提供高质量 PBR 贴图、HDRI 环境与 3D 模型。PolyForge 通过其公开 API 获取目录与文件清单。"
                .to_string(),
            homepage: "https://polyhaven.com/".to_string(),
            license: "CC0 1.0".to_string(),
            license_url: "https://creativecommons.org/publicdomain/zero/1.0/".to_string(),
            kinds: vec![AssetKind::Texture, AssetKind::Model],
            status: "active".to_string(),
            features: vec![
                "目录缓存与分类检索".to_string(),
                "分辨率 / 格式 / 通道精确选择".to_string(),
                "断点续传 + MD5 完整性校验".to_string(),
                "glTF 与 PBR 贴图本地实时预览".to_string(),
            ],
            requires_auth: false,
            auth_configured: true,
            auth_note: String::new(),
        }
    }

    async fn fetch_catalog(&self, kind: AssetKind) -> Result<Vec<AssetSummary>> {
        let url = format!("{API_BASE}/assets");
        let resp = self
            .client
            .get(&url)
            .query(&[("t", kind.plural())])
            .send()
            .await
            .context("请求 Poly Haven 资产目录失败")?;
        let status = resp.status();
        if !status.is_success() {
            bail!("Poly Haven 目录接口返回 HTTP {status}");
        }
        let raw: HashMap<String, Value> = resp.json().await.context("解析 Poly Haven 目录 JSON 失败")?;
        let mut items: Vec<AssetSummary> = raw
            .into_iter()
            .map(|(id, value)| parse_catalog_asset(&id, kind, &value))
            .collect();
        items.sort_by(|a, b| b.downloads.cmp(&a.downloads).then_with(|| a.id.cmp(&b.id)));
        Ok(items)
    }

    async fn fetch_file_catalog(&self, asset_id: &str, kind: AssetKind) -> Result<FileCatalog> {
        let manifest = self.fetch_manifest(asset_id).await?;
        parse_file_catalog(asset_id, kind, &manifest)
    }

    async fn resolve_download(&self, req: &ResolveRequest) -> Result<ResolvedDownload> {
        let manifest = self.fetch_manifest(&req.asset_id).await?;
        resolve_from_manifest(req, &manifest)
    }
}

pub fn parse_catalog_asset(id: &str, kind: AssetKind, raw: &Value) -> AssetSummary {
    let name = raw
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(id)
        .to_string();
    let description = raw
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let thumb_raw = raw
        .get("thumbnail_url")
        .and_then(Value::as_str)
        .map(rewrite_thumbnail)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            format!(
                "https://cdn.polyhaven.com/asset_img/thumbs/{id}.png?width={THUMB_WIDTH}&height={THUMB_HEIGHT}&format=webp"
            )
        });
    let authors = raw
        .get("authors")
        .and_then(Value::as_object)
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    let downloads = raw
        .get("download_count")
        .and_then(Value::as_u64)
        .or_else(|| raw.get("downloads").and_then(Value::as_u64))
        .unwrap_or(0);

    AssetSummary {
        id: id.to_string(),
        provider: "polyhaven".to_string(),
        kind,
        name,
        description,
        thumbnail_url: thumb_raw,
        categories: string_array(raw.get("categories")),
        tags: string_array(raw.get("tags")),
        authors,
        downloads,
        max_resolution: raw
            .get("max_resolution")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_u64().map(|n| n.min(u32::MAX as u64) as u32))
                    .collect()
            })
            .unwrap_or_default(),
        dimensions: raw
            .get("dimensions")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(Value::as_f64).collect())
            .unwrap_or_default(),
        polycount: raw.get("polycount").and_then(Value::as_u64),
        date_published: raw.get("date_published").and_then(Value::as_i64),
        license: Some("CC0 1.0".to_string()),
        likes: None,
        views: None,
        attributes: raw
            .get("attributes")
            .and_then(Value::as_object)
            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default(),
    }
}

fn string_array(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(ToOwned::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn rewrite_thumbnail(raw: &str) -> String {
    raw.replace("width=256", &format!("width={THUMB_WIDTH}"))
        .replace("height=256", &format!("height={THUMB_HEIGHT}"))
}

fn resolution_sort_key(id: &str) -> u64 {
    let digits: String = id.chars().take_while(|c| c.is_ascii_digit()).collect();
    match digits.parse::<u64>() {
        Ok(n) if n > 0 => n.saturating_mul(1000),
        _ => u64::MAX / 2,
    }
}

fn sort_resolutions(set: HashSet<String>) -> Vec<String> {
    let mut list: Vec<String> = set.into_iter().collect();
    list.sort_by(|a, b| {
        resolution_sort_key(a)
            .cmp(&resolution_sort_key(b))
            .then_with(|| a.cmp(b))
    });
    list
}

fn map_rank(id: &str) -> u32 {
    match id {
        "Diffuse" => 10,
        "nor_gl" => 20,
        "Rough" => 30,
        "AO" => 40,
        "Displacement" => 50,
        "Metal" => 60,
        "arm" => 70,
        "nor_dx" => 80,
        _ => 100,
    }
}

fn map_label(id: &str) -> String {
    match id {
        "Diffuse" => "漫反射 · Diffuse".to_string(),
        "nor_gl" => "法线 (OpenGL)".to_string(),
        "nor_dx" => "法线 (DirectX)".to_string(),
        "Rough" => "粗糙度 · Roughness".to_string(),
        "AO" => "环境光遮蔽 · AO".to_string(),
        "Displacement" => "置换 · Displacement".to_string(),
        "Metal" => "金属度 · Metalness".to_string(),
        "arm" => "AO / Rough / Metal 打包".to_string(),
        "spec" => "高光 · Specular".to_string(),
        "bump" => "凹凸 · Bump".to_string(),
        "alpha" => "透明通道 · Alpha".to_string(),
        "mask" => "遮罩 · Mask".to_string(),
        other => other.to_string(),
    }
}

fn compute_recommended(ids: &[String]) -> HashSet<String> {
    let mut rec = HashSet::new();
    for id in ["Diffuse", "nor_gl", "Rough", "AO", "Displacement", "Metal"] {
        if ids.iter().any(|x| x == id) {
            rec.insert(id.to_string());
        }
    }
    if !rec.contains("Diffuse") {
        if let Some(first) = ids.first() {
            rec.insert(first.clone());
        }
    }
    let has_separate = rec.contains("Rough") || rec.contains("AO") || rec.contains("Metal");
    if !has_separate && ids.iter().any(|x| x == "arm") {
        rec.insert("arm".to_string());
    }
    if rec.is_empty() {
        rec.extend(ids.iter().cloned());
    }
    rec
}

fn texture_groups_for_res(manifest: &Value, res: &str) -> Vec<FileGroup> {
    let Some(obj) = manifest.as_object() else {
        return Vec::new();
    };

    let mut raw_groups: Vec<(String, Vec<FileFormatOption>)> = Vec::new();
    for (map_id, map_val) in obj {
        if NON_TEXTURE_KEYS.contains(&map_id.as_str()) {
            continue;
        }
        let Some(res_obj) = map_val.get(res) else {
            continue;
        };
        let Some(fmt_obj) = res_obj.as_object() else {
            continue;
        };

        let mut formats = Vec::new();
        for fmt in ["jpg", "png", "exr", "tif", "tiff", "hdr"] {
            if let Some(entry) = fmt_obj.get(fmt) {
                if entry.get("url").and_then(Value::as_str).is_some() {
                    formats.push(FileFormatOption {
                        id: fmt.to_string(),
                        label: fmt.to_ascii_uppercase(),
                        size: entry.get("size").and_then(Value::as_u64).unwrap_or(0),
                        file_count: 1,
                    });
                }
            }
        }
        if !formats.is_empty() {
            raw_groups.push((map_id.clone(), formats));
        }
    }

    raw_groups.sort_by(|a, b| {
        map_rank(&a.0)
            .cmp(&map_rank(&b.0))
            .then_with(|| a.0.cmp(&b.0))
    });
    let ids: Vec<String> = raw_groups.iter().map(|(id, _)| id.clone()).collect();
    let recommended = compute_recommended(&ids);

    raw_groups
        .into_iter()
        .map(|(id, formats)| FileGroup {
            recommended: recommended.contains(&id),
            label: map_label(&id),
            id,
            formats,
        })
        .collect()
}

fn model_entry<'a>(manifest: &'a Value, fmt: &str, res: &str) -> Option<&'a Value> {
    let res_obj = manifest.get(fmt)?.get(res)?;
    if let Some(inner) = res_obj.get(fmt) {
        if inner.get("url").and_then(Value::as_str).is_some() {
            return Some(inner);
        }
    }
    if res_obj.get("url").and_then(Value::as_str).is_some() {
        return Some(res_obj);
    }
    res_obj
        .as_object()?
        .values()
        .find(|v| v.get("url").and_then(Value::as_str).is_some())
}

fn entry_stats(entry: &Value) -> (u64, usize) {
    let mut size = entry.get("size").and_then(Value::as_u64).unwrap_or(0);
    let mut count = 1usize;
    if let Some(inc) = entry.get("include").and_then(Value::as_object) {
        for value in inc.values() {
            let (s, c) = entry_stats(value);
            size = size.saturating_add(s);
            count += c;
        }
    }
    (size, count)
}

pub fn parse_file_catalog(asset_id: &str, kind: AssetKind, manifest: &Value) -> Result<FileCatalog> {
    let resolutions: Vec<ResolutionFiles> = match kind {
        AssetKind::Texture => {
            let mut res_set = HashSet::new();
            if let Some(obj) = manifest.as_object() {
                for (map_id, map_val) in obj {
                    if NON_TEXTURE_KEYS.contains(&map_id.as_str()) {
                        continue;
                    }
                    if let Some(res_obj) = map_val.as_object() {
                        for res in res_obj.keys() {
                            res_set.insert(res.clone());
                        }
                    }
                }
            }
            sort_resolutions(res_set)
                .into_iter()
                .filter_map(|res| {
                    let groups = texture_groups_for_res(manifest, &res);
                    if groups.is_empty() {
                        None
                    } else {
                        Some(ResolutionFiles {
                            label: res.to_ascii_uppercase(),
                            id: res,
                            groups,
                        })
                    }
                })
                .collect()
        }
        AssetKind::Model => {
            let mut res_set = HashSet::new();
            for (fmt, _) in MODEL_FORMATS {
                if let Some(obj) = manifest.get(fmt).and_then(Value::as_object) {
                    for (res, value) in obj {
                        if value.is_object() {
                            res_set.insert(res.clone());
                        }
                    }
                }
            }
            sort_resolutions(res_set)
                .into_iter()
                .filter_map(|res| {
                    let mut groups = Vec::new();
                    for (fmt, label) in MODEL_FORMATS {
                        if let Some(entry) = model_entry(manifest, fmt, &res) {
                            let (size, file_count) = entry_stats(entry);
                            groups.push(FileGroup {
                                id: fmt.to_string(),
                                label: label.to_string(),
                                recommended: *fmt == "gltf",
                                formats: vec![FileFormatOption {
                                    id: fmt.to_string(),
                                    label: fmt.to_ascii_uppercase(),
                                    size,
                                    file_count,
                                }],
                            });
                        }
                    }
                    if groups.is_empty() {
                        None
                    } else {
                        Some(ResolutionFiles {
                            label: res.to_ascii_uppercase(),
                            id: res,
                            groups,
                        })
                    }
                })
                .collect()
        }
    };

    if resolutions.is_empty() {
        bail!("资源 {asset_id} 没有可用的文件清单");
    }

    Ok(FileCatalog {
        asset_id: asset_id.to_string(),
        provider: "polyhaven".to_string(),
        kind,
        resolutions,
    })
}

fn collect_entry_files(
    entry: &Value,
    rel_path: &str,
    group: &str,
    files: &mut Vec<ResolvedFile>,
    seen: &mut HashMap<String, String>,
) -> Result<()> {
    let url = entry
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("清单条目缺少下载地址：{rel_path}"))?;

    if let Some(existing) = seen.get(rel_path) {
        if existing != url {
            bail!("文件路径冲突：{rel_path}");
        }
    } else {
        seen.insert(rel_path.to_string(), url.to_string());
        files.push(ResolvedFile {
            rel_path: rel_path.to_string(),
            url: url.to_string(),
            size: entry.get("size").and_then(Value::as_u64).unwrap_or(0),
            md5: entry
                .get("md5")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase(),
            group: group.to_string(),
            archive: None,
            auth: None,
            referer: None,
        });
    }

    if let Some(inc) = entry.get("include").and_then(Value::as_object) {
        let mut keys: Vec<&String> = inc.keys().collect();
        keys.sort();
        for key in keys {
            let child = &inc[key];
            let safe = sanitize_relative_path(key)
                .with_context(|| format!("资源包含不安全的引用路径：{key}"))?;
            collect_entry_files(child, &safe, group, files, seen)?;
        }
    }
    Ok(())
}

pub fn resolve_from_manifest(req: &ResolveRequest, manifest: &Value) -> Result<ResolvedDownload> {
    let resolution = req.resolution.trim().to_ascii_lowercase();
    let format = req.format.trim().to_ascii_lowercase();
    if resolution.is_empty() || format.is_empty() {
        bail!("分辨率与格式不能为空");
    }

    match req.kind {
        AssetKind::Texture => {
            let available = texture_groups_for_res(manifest, &resolution);
            if available.is_empty() {
                bail!(
                    "该贴图不支持分辨率 {}",
                    resolution.to_ascii_uppercase()
                );
            }

            let requested: Vec<String> = if req.groups.is_empty() {
                available
                    .iter()
                    .filter(|g| g.recommended)
                    .map(|g| g.id.clone())
                    .collect()
            } else {
                let mut seen = HashSet::new();
                req.groups
                    .iter()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty() && seen.insert(s.clone()))
                    .collect()
            };
            if requested.is_empty() {
                bail!("请至少选择一个贴图通道");
            }

            let mut files = Vec::new();
            let mut used_paths: HashSet<String> = HashSet::new();
            let mut groups = Vec::new();
            for group in requested {
                let entry = manifest
                    .get(&group)
                    .and_then(|v| v.get(&resolution))
                    .and_then(|v| v.get(&format))
                    .filter(|v| v.get("url").and_then(Value::as_str).is_some())
                    .ok_or_else(|| {
                        anyhow!(
                            "通道 {group} 不支持 {} / {}",
                            resolution.to_ascii_uppercase(),
                            format.to_ascii_uppercase()
                        )
                    })?;
                let url = entry
                    .get("url")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("通道 {group} 缺少下载地址"))?;
                let mut filename = filename_from_url(url)?;
                if used_paths.contains(&filename) {
                    filename = format!("{}_{}", group.to_ascii_lowercase(), filename);
                }
                if !used_paths.insert(filename.clone()) {
                    bail!("贴图文件名冲突：{filename}");
                }
                files.push(ResolvedFile {
                    rel_path: filename,
                    url: url.to_string(),
                    size: entry.get("size").and_then(Value::as_u64).unwrap_or(0),
                    md5: entry
                        .get("md5")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_ascii_lowercase(),
                    group: group.clone(),
                    archive: None,
                    auth: None,
                    referer: None,
                });
                groups.push(group);
            }

            Ok(ResolvedDownload {
                kind: AssetKind::Texture,
                resolution,
                format,
                groups,
                files,
            })
        }
        AssetKind::Model => {
            let entry = model_entry(manifest, &format, &resolution).ok_or_else(|| {
                anyhow!(
                    "该模型不支持 {} / {}",
                    resolution.to_ascii_uppercase(),
                    format.to_ascii_uppercase()
                )
            })?;
            let main_url = entry
                .get("url")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("模型清单缺少下载地址"))?;
            let main_name = filename_from_url(main_url)?;

            let mut files = Vec::new();
            let mut seen = HashMap::new();
            collect_entry_files(entry, &main_name, &format, &mut files, &mut seen)?;
            if files.is_empty() {
                bail!("模型清单为空");
            }

            Ok(ResolvedDownload {
                kind: AssetKind::Model,
                resolution,
                format: format.clone(),
                groups: vec![format],
                files,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tex_entry(url: &str, size: u64, md5: &str) -> Value {
        json!({ "url": url, "size": size, "md5": md5 })
    }

    fn sample_texture_manifest() -> Value {
        json!({
            "Diffuse": {
                "1k": { "jpg": tex_entry("https://cdn.example/rock_diff_1k.jpg", 100, "aa"), "png": tex_entry("https://cdn.example/rock_diff_1k.png", 300, "ab") },
                "2k": { "jpg": tex_entry("https://cdn.example/rock_diff_2k.jpg", 400, "ac"), "png": tex_entry("https://cdn.example/rock_diff_2k.png", 1200, "ad") }
            },
            "nor_gl": {
                "1k": { "jpg": tex_entry("https://cdn.example/rock_nor_gl_1k.jpg", 120, "ba") },
                "2k": { "jpg": tex_entry("https://cdn.example/rock_nor_gl_2k.jpg", 480, "bb") }
            },
            "Rough": {
                "1k": { "jpg": tex_entry("https://cdn.example/rock_rough_1k.jpg", 80, "ca") },
                "2k": { "jpg": tex_entry("https://cdn.example/rock_rough_2k.jpg", 320, "cb") }
            },
            "nor_dx": {
                "1k": { "jpg": tex_entry("https://cdn.example/rock_nor_dx_1k.jpg", 121, "da") },
                "2k": { "jpg": tex_entry("https://cdn.example/rock_nor_dx_2k.jpg", 481, "db") }
            },
            "arm": {
                "1k": { "jpg": tex_entry("https://cdn.example/rock_arm_1k.jpg", 90, "ea") },
                "2k": { "jpg": tex_entry("https://cdn.example/rock_arm_2k.jpg", 360, "eb") }
            },
            "Displacement": {
                "1k": { "jpg": tex_entry("https://cdn.example/rock_disp_1k.jpg", 60, "fa") }
            },
            "blend": { "1k": { "blend": { "url": "https://cdn.example/rock.blend", "size": 999 } } },
            "gltf": { "1k": { "gltf": { "url": "https://cdn.example/rock.gltf", "size": 999 } } }
        })
    }

    fn sample_model_manifest() -> Value {
        json!({
            "Diffuse": { "2k": { "jpg": tex_entry("https://cdn.example/table_diff_2k.jpg", 1000, "01") } },
            "gltf": {
                "2k": {
                    "gltf": {
                        "url": "https://cdn.example/models/table_2k.gltf",
                        "size": 2000,
                        "md5": "aa11",
                        "include": {
                            "table.bin": { "url": "https://cdn.example/models/table.bin", "size": 5000, "md5": "bb22" },
                            "textures/table_diff_2k.jpg": { "url": "https://cdn.example/models/table_diff_2k.jpg", "size": 1000, "md5": "cc33" }
                        }
                    }
                }
            },
            "fbx": {
                "2k": {
                    "fbx": {
                        "url": "https://cdn.example/models/table_2k.fbx",
                        "size": 3000,
                        "md5": "dd44",
                        "include": {
                            "textures/table_diff_2k.jpg": { "url": "https://cdn.example/models/table_diff_2k.jpg", "size": 1000, "md5": "cc33" }
                        }
                    }
                }
            }
        })
    }

    #[test]
    fn builds_texture_catalog_with_recommended_maps() {
        let manifest = sample_texture_manifest();
        let catalog = parse_file_catalog("rock", AssetKind::Texture, &manifest).unwrap();
        let ids: Vec<&str> = catalog.resolutions.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec!["1k", "2k"]);

        let two_k = &catalog.resolutions[1];
        let maps: Vec<&str> = two_k.groups.iter().map(|g| g.id.as_str()).collect();
        assert_eq!(maps, vec!["Diffuse", "nor_gl", "Rough", "arm", "nor_dx"]);
        let recommended: Vec<&str> = two_k
            .groups
            .iter()
            .filter(|g| g.recommended)
            .map(|g| g.id.as_str())
            .collect();
        assert_eq!(recommended, vec!["Diffuse", "nor_gl", "Rough"]);

        let diff = two_k.groups.iter().find(|g| g.id == "Diffuse").unwrap();
        let png = diff.formats.iter().find(|f| f.id == "png").unwrap();
        assert_eq!(png.size, 1200);
        assert_eq!(png.file_count, 1);

        let one_k = &catalog.resolutions[0];
        let one_k_rec: Vec<&str> = one_k
            .groups
            .iter()
            .filter(|g| g.recommended)
            .map(|g| g.id.as_str())
            .collect();
        assert_eq!(one_k_rec, vec!["Diffuse", "nor_gl", "Rough", "Displacement"]);
    }

    #[test]
    fn resolves_recommended_texture_maps() {
        let manifest = sample_texture_manifest();
        let req = ResolveRequest {
            asset_id: "rock".into(),
            kind: AssetKind::Texture,
            resolution: "2k".into(),
            format: "jpg".into(),
            groups: vec![],
        };
        let resolved = resolve_from_manifest(&req, &manifest).unwrap();
        assert_eq!(resolved.groups, vec!["Diffuse", "nor_gl", "Rough"]);
        assert_eq!(resolved.files.len(), 3);
        assert_eq!(resolved.files[0].rel_path, "rock_diff_2k.jpg");
        assert_eq!(resolved.files[0].size, 400);
        assert_eq!(resolved.files[2].group, "Rough");

        // Explicit subset, ordered as requested and deduplicated.
        let req2 = ResolveRequest {
            groups: vec!["arm".into(), "nor_gl".into(), "arm".into()],
            format: "jpg".into(),
            ..req.clone()
        };
        let resolved2 = resolve_from_manifest(&req2, &manifest).unwrap();
        assert_eq!(resolved2.groups, vec!["arm", "nor_gl"]);
        assert_eq!(resolved2.files.len(), 2);
    }

    #[test]
    fn rejects_missing_texture_format() {
        let manifest = sample_texture_manifest();
        let req = ResolveRequest {
            asset_id: "rock".into(),
            kind: AssetKind::Texture,
            resolution: "2k".into(),
            format: "png".into(),
            groups: vec!["Rough".into()],
        };
        let err = resolve_from_manifest(&req, &manifest).unwrap_err().to_string();
        assert!(err.contains("Rough"), "{err}");
    }

    #[test]
    fn builds_model_catalog_with_includes() {
        let manifest = sample_model_manifest();
        let catalog = parse_file_catalog("table", AssetKind::Model, &manifest).unwrap();
        assert_eq!(catalog.resolutions.len(), 1);
        let res = &catalog.resolutions[0];
        assert_eq!(res.id, "2k");
        let groups: Vec<&str> = res.groups.iter().map(|g| g.id.as_str()).collect();
        assert_eq!(groups, vec!["gltf", "fbx"]);
        assert!(res.groups[0].recommended);
        assert!(!res.groups[1].recommended);
        let gltf_opt = &res.groups[0].formats[0];
        assert_eq!(gltf_opt.size, 8000);
        assert_eq!(gltf_opt.file_count, 3);
    }

    #[test]
    fn resolves_model_with_main_and_includes() {
        let manifest = sample_model_manifest();
        let req = ResolveRequest {
            asset_id: "table".into(),
            kind: AssetKind::Model,
            resolution: "2k".into(),
            format: "gltf".into(),
            groups: vec![],
        };
        let resolved = resolve_from_manifest(&req, &manifest).unwrap();
        assert_eq!(resolved.groups, vec!["gltf"]);
        assert_eq!(resolved.files.len(), 3);
        let paths: Vec<&str> = resolved.files.iter().map(|f| f.rel_path.as_str()).collect();
        assert_eq!(
            paths,
            vec!["table_2k.gltf", "table.bin", "textures/table_diff_2k.jpg"]
        );
        assert_eq!(resolved.files[1].group, "gltf");
        assert_eq!(resolved.files[2].size, 1000);
    }

    #[test]
    fn rejects_path_traversal_in_model_includes() {
        let manifest = json!({
            "gltf": {
                "1k": {
                    "gltf": {
                        "url": "https://cdn.example/models/a.gltf",
                        "size": 10,
                        "include": {
                            "../../evil.bin": { "url": "https://cdn.example/models/evil.bin", "size": 1 }
                        }
                    }
                }
            }
        });
        let req = ResolveRequest {
            asset_id: "a".into(),
            kind: AssetKind::Model,
            resolution: "1k".into(),
            format: "gltf".into(),
            groups: vec![],
        };
        assert!(resolve_from_manifest(&req, &manifest).is_err());
    }
}