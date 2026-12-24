//! Local texture import: lets users add their own PBR texture sets to the
//! PolyForge library from the web workbench ("添加贴图" dialog) or any local
//! program via `POST /api/library/import-texture`.
//!
//! Imported sets are copied into `library/manual/textures/<asset_id>/`, a
//! small PNG cover is generated from the base-colour map, channel groups are
//! inferred from file names, and the record is indexed in SQLite so the rest
//! of the app (search, MCP, previews, migration) treats it like any other
//! local asset.

use crate::api::AppState;
use crate::config::unix_now;
use crate::error::{ApiResult, AppError};
use crate::library::detail_from_record;
use crate::models::{
    AssetKind, AssetSummary, LocalAssetDetail, LocalAssetRecord, StoredLocalFile,
};
use md5::Digest as _;
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Maximum number of maps accepted in one "add texture" import.
pub const MAX_IMPORT_FILES: usize = 256;
/// Maximum size of a single uploaded map.
pub const MAX_IMPORT_FILE_BYTES: u64 = 512 * 1024 * 1024;
/// Maximum size of a whole uploaded texture set.
pub const MAX_IMPORT_TOTAL_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Cover thumbnail edge length.
const COVER_SIZE: u32 = 512;

pub const ALLOWED_TEXTURE_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "tga", "bmp", "tif", "tiff", "exr", "hdr",
];

pub fn is_allowed_texture_ext(ext: &str) -> bool {
    ALLOWED_TEXTURE_EXTS.contains(&ext.to_ascii_lowercase().as_str())
}

/// Infer the PBR channel/group id from a texture file name. Handles common
/// conventions such as `Brick_4K_BaseColor.png`, `Brick_NormalGL.png`,
/// `Brick_ARM.png`, `Brick_ORM.png`, `Brick_Roughness.png`, etc.
pub fn detect_texture_group(file_name: &str) -> String {
    let lower = file_name
        .replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or(file_name)
        .to_ascii_lowercase();
    let stem = lower.rsplit_once('.').map(|(s, _)| s).unwrap_or(&lower);

    // Separator-bounded tokens make matching much less error-prone than raw
    // substring checks (`color` in `brick_color` vs. `color` in `multicolor`).
    let tokens: Vec<&str> = stem
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    let has_token = |wanted: &[&str]| tokens.iter().any(|t| wanted.contains(t));
    let compact: String = tokens.concat();

    if stem.contains("normalgl")
        || stem.contains("normal_gl")
        || stem.contains("normal-gl")
        || stem.contains("nor_gl")
        || stem.contains("nor-gl")
        || stem.contains("normal_opengl")
        || compact.contains("opengl")
        || has_token(&["normal", "nrm", "nor"])
    {
        if stem.contains("directx") || stem.contains("dx") || has_token(&["dx"]) {
            return "nor_dx".to_string();
        }
        return "nor_gl".to_string();
    }
    if stem.contains("normaldx")
        || stem.contains("normal_dx")
        || stem.contains("normal-dx")
        || stem.contains("nor_dx")
        || stem.contains("nor-dx")
        || has_token(&["dx"])
    {
        return "nor_dx".to_string();
    }
    if stem.contains("arm")
        || stem.contains("orm")
        || (has_token(&["ao", "occlusion"])
            && has_token(&["rough", "roughness"])
            && has_token(&["metal", "metalness", "metallic"]))
    {
        // Match `arm`/`orm` as whole tokens or embedded words like `Brick_ARM`.
        if has_token(&["arm", "orm"])
            || stem.ends_with("_arm")
            || stem.ends_with("-arm")
            || stem.ends_with("_orm")
            || stem.ends_with("-orm")
            || tokens.iter().any(|t| *t == "arm" || *t == "orm")
        {
            return "arm".to_string();
        }
    }
    if has_token(&["ao", "occlusion", "ambientocclusion"]) || stem.contains("ambientocclusion") {
        return "ao".to_string();
    }
    if stem.contains("roughness") || has_token(&["rough", "rough"]) || stem.ends_with("_rough") || stem.ends_with("-rough") {
        return "rough".to_string();
    }
    if stem.contains("metalness") || stem.contains("metallic") || has_token(&["metal"]) {
        return "metal".to_string();
    }
    if stem.contains("displacement") || stem.contains("height") || has_token(&["disp", "bump", "height"]) {
        return "displacement".to_string();
    }
    if stem.contains("basecolor")
        || stem.contains("base_color")
        || stem.contains("base-color")
        || stem.contains("albedo")
        || stem.contains("diffuse")
        || stem.contains("color")
        || has_token(&["col"])
    {
        return "diffuse".to_string();
    }
    if stem.contains("emissive") || stem.contains("emission") {
        return "emissive".to_string();
    }
    if has_token(&["opacity", "alpha"]) {
        return "alpha".to_string();
    }
    if stem.contains("specular") || has_token(&["spec"]) {
        return "spec".to_string();
    }
    "preview".to_string()
}

/// Strip channel and resolution suffixes from a texture file name to derive a
/// human friendly title. Example: `Brick_Wall_006_4K_Diffuse.png` → `Brick Wall 006`.
pub fn infer_title_from_names(names: &[String]) -> String {
    let first = names
        .first()
        .map(|s| s.replace('\\', "/"))
        .unwrap_or_default();
    let file = first.rsplit('/').next().unwrap_or(&first);
    let stem = file.rsplit_once('.').map(|(s, _)| s).unwrap_or(file);
    let tokens: Vec<&str> = stem
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    let channel_words = [
        "diffuse", "diff", "basecolor", "base", "albedo", "color", "colour", "col", "normal",
        "normalgl", "normaldx", "norgl", "nordx", "nor", "nrm", "roughness", "rough", "metalness",
        "metalness", "metallic", "metal", "ao", "ambientocclusion", "occlusion", "arm", "orm",
        "displacement", "disp", "height", "bump", "emissive", "emission", "opacity", "alpha",
        "specular", "spec", "preview", "texture", "tex",
    ];
    let resolution_words = ["1k", "2k", "4k", "8k", "16k", "512", "1024", "2048", "4096", "8192", "16k"];
    let mut kept: Vec<&str> = Vec::new();
    for token in tokens {
        let lower = token.to_ascii_lowercase();
        if channel_words.contains(&lower.as_str()) || resolution_words.contains(&lower.as_str()) {
            continue;
        }
        kept.push(token);
    }
    // Drop trailing orphan separators / duplicate tokens like `006 006`.
    while kept.len() > 1 && kept.last().unwrap().eq_ignore_ascii_case(kept.get(kept.len() - 2).unwrap()) {
        kept.pop();
    }
    let title = kept.join(" ").trim().to_string();
    if title.is_empty() {
        "我的贴图".to_string()
    } else {
        title
    }
}

/// Map pixel dimensions to a compact resolution label.
pub fn resolution_label(width: u32, height: u32) -> String {
    let max_dim = width.max(height);
    match max_dim {
        16384 => "16k".to_string(),
        8192 => "8k".to_string(),
        4096 => "4k".to_string(),
        2048 => "2k".to_string(),
        1024 => "1k".to_string(),
        512 => "512".to_string(),
        256 => "256".to_string(),
        _ => {
            if width == height && width > 0 {
                format!("{width}x{height}")
            } else {
                "original".to_string()
            }
        }
    }
}

/// Compact format label from a set of file extensions.
pub fn format_label(exts: &[String]) -> String {
    let mut unique: Vec<String> = Vec::new();
    for ext in exts {
        let normalized = match ext.to_ascii_lowercase().as_str() {
            "jpeg" => "jpg".to_string(),
            other => other.to_string(),
        };
        if !unique.contains(&normalized) {
            unique.push(normalized);
        }
    }
    match unique.len() {
        0 => "original".to_string(),
        1 => unique.remove(0),
        _ => "mixed".to_string(),
    }
}

/// Make a user-supplied upload file name safe to use as a flat filename inside
/// an asset directory. Strips directories, control characters and Windows
/// reserved characters while keeping the extension.
pub fn sanitize_upload_name(name: &str) -> Option<String> {
    let base = name.replace('\\', "/");
    let base = base.rsplit('/').next()?.trim();
    if base.is_empty() || base == "." || base == ".." {
        return None;
    }
    let sanitized: String = base
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = sanitized.trim().trim_matches('.').to_string();
    if trimmed.is_empty() {
        return None;
    }
    let ext = trimmed.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    if !is_allowed_texture_ext(&ext) {
        return None;
    }
    // Keep filenames comfortably below Windows path limits.
    if trimmed.chars().count() <= 120 {
        Some(trimmed)
    } else {
        let (stem, ext) = trimmed.rsplit_once('.').unwrap_or((&trimmed, "png"));
        let short_stem: String = stem.chars().take(100).collect();
        Some(format!("{short_stem}.{ext}"))
    }
}

/// Append `_2`, `_3`, … when two uploaded files share the same base name.
pub fn make_unique_name(used: &mut HashSet<String>, name: String) -> String {
    let lower = name.to_ascii_lowercase();
    if used.insert(lower) {
        return name;
    }
    let (stem, ext) = name.rsplit_once('.').unwrap_or((&name, "png"));
    for n in 2..=9999 {
        let candidate = format!("{stem}_{n}.{ext}");
        if used.insert(candidate.to_ascii_lowercase()) {
            return candidate;
        }
    }
    format!("{stem}_{}.{ext}", uuid::Uuid::new_v4().simple())
}

fn md5_file(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|e| format!("无法读取 {}：{e}", path.display()))?;
    let mut hasher = md5::Md5::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buf).map_err(|e| format!("读取失败：{e}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn slugify(title: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in title.to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
    }
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "texture".to_string()
    } else {
        slug.chars().take(40).collect::<String>().trim_matches('-').to_string()
    }
}

fn is_web_cover_candidate(ext: &str) -> bool {
    matches!(ext, "png" | "jpg" | "jpeg" | "webp")
}

/// Create `library/.staging/import-<uuid>/`, copy the selected local files
/// into it and return `(stored_name, original_name)` pairs for the commit step.
pub fn stage_local_texture_files(
    files: &[PathBuf],
    staging: &Path,
) -> ApiResult<Vec<(String, String)>> {
    if files.is_empty() {
        return Err(AppError::bad_request("请至少选择一个贴图文件"));
    }
    if files.len() > MAX_IMPORT_FILES {
        return Err(AppError::bad_request(format!(
            "一次最多添加 {MAX_IMPORT_FILES} 个贴图文件"
        )));
    }
    let _ = fs::remove_dir_all(staging);
    fs::create_dir_all(staging).map_err(|e| AppError::internal(format!("无法创建导入暂存目录：{e}")))?;

    let mut used: HashSet<String> = HashSet::new();
    let mut entries: Vec<(String, String)> = Vec::new();
    for path in files {
        let meta = fs::metadata(path)
            .map_err(|e| AppError::bad_request(format!("无法读取文件 {}：{e}", path.display())))?;
        if !meta.is_file() {
            return Err(AppError::bad_request(format!(
                "不是普通文件：{}",
                path.display()
            )));
        }
        if meta.len() > MAX_IMPORT_FILE_BYTES {
            return Err(AppError::bad_request(format!(
                "单个贴图文件不能超过 {} MB：{}",
                MAX_IMPORT_FILE_BYTES / 1024 / 1024,
                path.file_name().and_then(|s| s.to_str()).unwrap_or("?")
            )));
        }
        let original = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("texture.png")
            .to_string();
        let stored = sanitize_upload_name(&original).ok_or_else(|| {
            AppError::bad_request(format!(
                "不支持的贴图格式：{original}（支持 png / jpg / webp / tga / bmp / tif / exr / hdr）"
            ))
        })?;
        let stored = make_unique_name(&mut used, stored);
        fs::copy(path, staging.join(&stored)).map_err(|e| {
            AppError::internal(format!("复制贴图失败 {}：{e}", path.display()))
        })?;
        entries.push((stored, original));
    }
    Ok(entries)
}

/// Commit files that are already inside `staging` into the local library.
/// Blocks while copying / hashing / writing metadata; call from
/// `spawn_blocking`.
pub fn commit_staged_import(
    state: &AppState,
    staging: &Path,
    entries: Vec<(String, String)>,
    title: Option<String>,
) -> ApiResult<LocalAssetDetail> {
    if entries.is_empty() {
        let _ = fs::remove_dir_all(staging);
        return Err(AppError::bad_request("请至少选择一个贴图文件"));
    }

    let original_names: Vec<String> = entries.iter().map(|(_, orig)| orig.clone()).collect();
    let raw_title = title.unwrap_or_default().trim().to_string();
    let title = if raw_title.is_empty() {
        infer_title_from_names(&original_names)
    } else {
        raw_title
    };
    let slug = slugify(&title);
    let suffix: String = uuid::Uuid::new_v4()
        .simple()
        .to_string()
        .chars()
        .take(6)
        .collect();
    let asset_id = format!("{slug}-{suffix}");

    let mut stored_files: Vec<StoredLocalFile> = Vec::new();
    let mut groups: Vec<String> = Vec::new();
    let mut exts: Vec<String> = Vec::new();
    let mut size_bytes: u64 = 0;

    for (stored, original) in &entries {
        let path = staging.join(stored);
        let meta = match fs::metadata(&path) {
            Ok(m) => m,
            Err(e) => {
                let _ = fs::remove_dir_all(staging);
                return Err(AppError::internal(format!("导入暂存文件丢失：{e}")));
            }
        };
        let md5 = match md5_file(&path) {
            Ok(m) => m,
            Err(e) => {
                let _ = fs::remove_dir_all(staging);
                return Err(AppError::internal(e));
            }
        };
        let group = detect_texture_group(original);
        if !groups.contains(&group) {
            groups.push(group.clone());
        }
        let ext = stored
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_else(|| "png".to_string());
        exts.push(ext);
        size_bytes += meta.len();
        stored_files.push(StoredLocalFile {
            rel_path: stored.clone(),
            size: meta.len(),
            md5,
            group,
        });
    }

    // Prefer the base-colour map for both the dimension probe and the cover.
    let mut cover_source: Option<String> = None;
    let rank = |group: &str| match group {
        "diffuse" => 0,
        "preview" => 1,
        _ => 2,
    };
    let mut candidates: Vec<(usize, String)> = stored_files
        .iter()
        .filter_map(|f| {
            let ext = f
                .rel_path
                .rsplit_once('.')
                .map(|(_, e)| e.to_ascii_lowercase())
                .unwrap_or_default();
            if is_web_cover_candidate(&ext) {
                Some((rank(&f.group), f.rel_path.clone()))
            } else {
                None
            }
        })
        .collect();
    candidates.sort();

    let mut loaded_dims: Option<(u32, u32)> = None;
    for (_, rel) in &candidates {
        let path = staging.join(rel);
        if let Ok(img) = image::open(&path) {
            loaded_dims = Some((img.width(), img.height()));
            cover_source = Some(rel.clone());
            break;
        }
    }
    // If no web-decodable image exists, still try to infer resolution from the
    // first decodable file by any supported format.
    if loaded_dims.is_none() {
        for f in &stored_files {
            let path = staging.join(&f.rel_path);
            if let Ok(img) = image::open(&path) {
                loaded_dims = Some((img.width(), img.height()));
                break;
            }
        }
    }
    let resolution = loaded_dims
        .map(|(w, h)| resolution_label(w, h))
        .unwrap_or_else(|| "original".to_string());
    let format = format_label(&exts);

    let mut cover_file: Option<String> = None;
    if let Some(rel) = cover_source {
        let source_path = staging.join(&rel);
        let cover_path = staging.join("cover.png");
        if let Ok(img) = image::open(&source_path) {
            let thumb = img.thumbnail(COVER_SIZE, COVER_SIZE);
            if thumb.save(&cover_path).is_ok() {
                cover_file = Some("cover.png".to_string());
            } else {
                let _ = fs::remove_file(&cover_path);
            }
        }
    }

    let dest_rel = format!("manual/textures/{asset_id}");
    let local_id = format!("manual:{asset_id}:{resolution}:{format}");
    let mut tags = groups.clone();
    if !tags.iter().any(|t| t == "manual") {
        tags.push("manual".to_string());
    }
    let description = format!(
        "手动添加的本地 PBR 贴图 · {} 个文件 · 通道：{}",
        stored_files.len(),
        groups.join(" / ")
    );
    let meta = AssetSummary {
        id: asset_id.clone(),
        provider: "manual".to_string(),
        kind: AssetKind::Texture,
        name: title.clone(),
        description,
        thumbnail_url: String::new(),
        categories: vec!["手动添加".to_string()],
        tags,
        authors: vec!["Local".to_string()],
        license: Some("本地素材 / 用户自有".to_string()),
        ..AssetSummary::default()
    };

    let bundle = serde_json::json!({
        "schema_version": 1,
        "generator": "PolyForge",
        "version": env!("CARGO_PKG_VERSION"),
        "written_at": unix_now(),
        "provider": "manual",
        "asset": meta,
        "resolution": resolution,
        "format": format,
        "groups": groups,
        "dest_rel": dest_rel,
        "local_id": local_id,
        "cover_file": cover_file,
        "files": stored_files,
    });
    let raw = serde_json::to_string_pretty(&bundle)?;
    if let Err(e) = fs::write(staging.join("polyforge.asset.json"), raw) {
        let _ = fs::remove_dir_all(staging);
        return Err(AppError::internal(format!("写入资产元数据失败：{e}")));
    }

    let final_dir = state.paths.library_root().join(&dest_rel);
    if let Some(parent) = final_dir.parent() {
        if let Err(e) = fs::create_dir_all(parent) {
            let _ = fs::remove_dir_all(staging);
            return Err(AppError::internal(format!("无法创建本地贴图目录：{e}")));
        }
    }
    if final_dir.exists() {
        let _ = fs::remove_dir_all(staging);
        return Err(AppError::conflict("目标资产目录已存在，请重试"));
    }
    if let Err(e) = fs::rename(staging, &final_dir) {
        let _ = fs::remove_dir_all(staging);
        return Err(AppError::internal(format!("提交本地贴图目录失败：{e}")));
    }

    let now = unix_now();
    let record = LocalAssetRecord {
        id: local_id,
        provider: "manual".to_string(),
        asset_id,
        title,
        kind: AssetKind::Texture,
        resolution,
        format,
        dest_rel,
        size_bytes,
        file_count: stored_files.len(),
        cover_file,
        meta,
        files: stored_files,
        groups,
        downloaded_at: now,
        updated_at: now,
    };
    if let Err(e) = state.db.upsert_library_asset(&record) {
        let _ = fs::remove_dir_all(&final_dir);
        return Err(AppError::internal(format!("写入本地资产库索引失败：{e:#}")));
    }
    Ok(detail_from_record(&record, &state.paths))
}

/// Finish an import whose files already live in `staging`. Acquires the
/// migration lock so the new asset cannot race with export / relocation.
pub async fn finalize_staged_import(
    state: &AppState,
    staging: PathBuf,
    entries: Vec<(String, String)>,
    title: Option<String>,
) -> ApiResult<LocalAssetDetail> {
    let _guard = state.migration_lock.lock().await;
    let state = state.clone();
    let staging_for_task = staging.clone();
    let result = tokio::task::spawn_blocking(move || {
        commit_staged_import(&state, &staging_for_task, entries, title)
    })
    .await
    .map_err(|e| AppError::internal(format!("贴图导入任务失败：{e}")))?;
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

/// Import local texture files (desktop path). Copies files into a staging
/// directory and commits them into the library.
pub async fn import_texture_files(
    state: &AppState,
    files: Vec<PathBuf>,
    title: Option<String>,
) -> ApiResult<LocalAssetDetail> {
    if files.is_empty() {
        return Err(AppError::bad_request("请至少选择一个贴图文件"));
    }
    let paths = state.paths.clone();
    let staging = paths
        .staging_dir()
        .join(format!("import-{}", uuid::Uuid::new_v4().simple()));
    let staging_for_stage = staging.clone();
    let entries = tokio::task::spawn_blocking(move || {
        stage_local_texture_files(&files, &staging_for_stage)
    })
    .await
    .map_err(|e| AppError::internal(format!("贴图暂存任务失败：{e}")))?;
    match entries {
        Ok(entries) => finalize_staged_import(state, staging, entries, title).await,
        Err(e) => {
            let _ = fs::remove_dir_all(&staging);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Paths;

    #[test]
    fn detects_common_pbr_channel_names() {
        assert_eq!(detect_texture_group("Brick_4K_BaseColor.png"), "diffuse");
        assert_eq!(detect_texture_group("brick_albedo_2k.jpg"), "diffuse");
        assert_eq!(detect_texture_group("Brick_4K_NormalGL.png"), "nor_gl");
        assert_eq!(detect_texture_group("Brick_4K_Normal_DX.png"), "nor_dx");
        assert_eq!(detect_texture_group("Brick_Normal.png"), "nor_gl");
        assert_eq!(detect_texture_group("Brick_ARM_4K.png"), "arm");
        assert_eq!(detect_texture_group("Brick_ORM.png"), "arm");
        assert_eq!(detect_texture_group("Brick_Roughness.png"), "rough");
        assert_eq!(detect_texture_group("Brick_Metalness.png"), "metal");
        assert_eq!(detect_texture_group("Brick_AO.png"), "ao");
        assert_eq!(detect_texture_group("Brick_Height.png"), "displacement");
        assert_eq!(detect_texture_group("Brick_Emissive.png"), "emissive");
        assert_eq!(detect_texture_group("preview.png"), "preview");
        assert_eq!(detect_texture_group("C:\\tex\\WoodFloor_Diffuse_4k.png"), "diffuse");
    }

    #[test]
    fn infers_title_from_first_file() {
        assert_eq!(
            infer_title_from_names(&["Brick_Wall_006_4K_Diffuse.png".to_string()]),
            "Brick Wall 006"
        );
        assert_eq!(
            infer_title_from_names(&["WoodFloor_NormalGL.png".to_string()]),
            "WoodFloor"
        );
        assert_eq!(
            infer_title_from_names(&["diffuse.png".to_string()]),
            "我的贴图"
        );
    }

    #[test]
    fn resolution_and_format_labels() {
        assert_eq!(resolution_label(4096, 4096), "4k");
        assert_eq!(resolution_label(2048, 2048), "2k");
        assert_eq!(resolution_label(8192, 2048), "8k");
        assert_eq!(resolution_label(1024, 1024), "1k");
        assert_eq!(resolution_label(300, 300), "300x300");
        assert_eq!(
            format_label(&["png".into(), "png".into()]),
            "png"
        );
        assert_eq!(format_label(&["png".into(), "JPG".into()]), "mixed");
        assert_eq!(format_label(&["jpeg".into()]), "jpg");
    }

    #[test]
    fn sanitizes_upload_names_and_rejects_non_images() {
        assert_eq!(
            sanitize_upload_name("..\\..\\evil\\Brick:Diffuse.png").as_deref(),
            Some("Brick_Diffuse.png")
        );
        assert_eq!(sanitize_upload_name("notes.txt"), None);
        assert_eq!(sanitize_upload_name(".."), None);
        let mut used = HashSet::new();
        assert_eq!(make_unique_name(&mut used, "a.png".into()), "a.png");
        assert_eq!(make_unique_name(&mut used, "a.png".into()), "a_2.png");
        assert_eq!(make_unique_name(&mut used, "A.PNG".into()), "A_3.PNG");
    }

    #[tokio::test]
    async fn imports_texture_set_end_to_end() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".tmp")
            .join(format!("import-test-{}", uuid::Uuid::new_v4().simple()));
        let paths = Paths::new(root.clone(), None).unwrap();
        let state = crate::api::build_state(paths, crate::config::AppConfig::default()).unwrap();

        let src_dir = root.join("src");
        fs::create_dir_all(&src_dir).unwrap();
        let color_path = src_dir.join("Brick_Wall_006_4K_Diffuse.png");
        let normal_path = src_dir.join("Brick_Wall_006_4K_NormalGL.png");
        image::RgbaImage::from_pixel(8, 8, image::Rgba([180, 90, 60, 255]))
            .save(&color_path)
            .unwrap();
        image::RgbaImage::from_pixel(8, 8, image::Rgba([128, 128, 255, 255]))
            .save(&normal_path)
            .unwrap();

        let detail = import_texture_files(
            &state,
            vec![color_path, normal_path],
            Some("手工砖墙".to_string()),
        )
        .await
        .unwrap();

        assert_eq!(detail.summary.title, "手工砖墙");
        assert_eq!(detail.summary.provider, "manual");
        assert_eq!(detail.summary.kind, AssetKind::Texture);
        assert_eq!(detail.summary.resolution, "8x8");
        assert_eq!(detail.summary.format, "png");
        assert_eq!(detail.summary.file_count, 2);
        assert!(detail.summary.has_cover);
        assert_eq!(detail.summary.groups, vec!["diffuse", "nor_gl"]);
        let dir = PathBuf::from(&detail.summary.dir_path);
        assert!(dir.join("cover.png").is_file());
        assert!(dir.join("polyforge.asset.json").is_file());
        assert_eq!(state.db.list_library_records().unwrap().len(), 1);

        let _ = fs::remove_dir_all(&root);
    }
}