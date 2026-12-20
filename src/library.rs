use crate::config::Paths;
use crate::models::*;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

pub fn encode_segment(value: &str) -> String {
    urlencoding::encode(value).into_owned()
}

pub fn file_url(local_id: &str, rel_path: &str) -> String {
    let encoded_path = rel_path
        .split('/')
        .map(encode_segment)
        .collect::<Vec<_>>()
        .join("/");
    format!(
        "/api/library/{}/raw/{}",
        encode_segment(local_id),
        encoded_path
    )
}

pub fn cover_url(local_id: &str, version: i64) -> String {
    format!("/api/library/{}/cover?v={version}", encode_segment(local_id))
}

pub fn asset_dir(paths: &Paths, record: &LocalAssetRecord) -> PathBuf {
    // Build segment by segment so Windows paths display with native separators.
    let mut dir = paths.library_root.clone();
    for segment in record
        .dest_rel
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
    {
        dir.push(segment);
    }
    dir
}

pub fn summary_from_record(record: &LocalAssetRecord, paths: &Paths) -> LocalAssetSummary {
    let dir = asset_dir(paths, record);
    let exists = dir.is_dir();
    let has_cover = record
        .cover_file
        .as_ref()
        .map(|name| !name.is_empty() && dir.join(name).is_file())
        .unwrap_or(false);
    LocalAssetSummary {
        id: record.id.clone(),
        provider: record.provider.clone(),
        asset_id: record.asset_id.clone(),
        title: record.title.clone(),
        kind: record.kind,
        resolution: record.resolution.clone(),
        format: record.format.clone(),
        groups: record.groups.clone(),
        size_bytes: record.size_bytes,
        file_count: record.file_count,
        has_cover,
        cover_url: if has_cover {
            Some(cover_url(&record.id, record.updated_at))
        } else {
            None
        },
        thumbnail_url: record.meta.thumbnail_url.clone(),
        authors: record.meta.authors.clone(),
        categories: record.meta.categories.clone(),
        tags: record.meta.tags.clone(),
        downloaded_at: record.downloaded_at,
        updated_at: record.updated_at,
        dir_path: dir.display().to_string(),
        exists,
    }
}

pub fn detail_from_record(record: &LocalAssetRecord, paths: &Paths) -> LocalAssetDetail {
    let summary = summary_from_record(record, paths);
    let files = record
        .files
        .iter()
        .map(|f| LocalFileView {
            rel_path: f.rel_path.clone(),
            size: f.size,
            md5: f.md5.clone(),
            group: f.group.clone(),
            url: file_url(&record.id, &f.rel_path),
        })
        .collect();
    LocalAssetDetail {
        summary,
        description: record.meta.description.clone(),
        dimensions: record.meta.dimensions.clone(),
        polycount: record.meta.polycount,
        max_resolution: record.meta.max_resolution.clone(),
        files,
        meta: record.meta.clone(),
    }
}

pub fn open_path_in_file_manager(path: &Path) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(path)
            .spawn()
            .with_context(|| format!("无法打开资源管理器：{}", path.display()))?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(path)
            .spawn()
            .with_context(|| format!("无法打开 Finder：{}", path.display()))?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .with_context(|| format!("无法打开文件管理器：{}", path.display()))?;
        Ok(())
    }
}

pub fn content_type_for(path: &Path) -> String {
    if let Some(ext) = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
    {
        return match ext.as_str() {
            "gltf" => "model/gltf+json".to_string(),
            "glb" => "model/gltf-binary".to_string(),
            "bin" => "application/octet-stream".to_string(),
            "webp" => "image/webp".to_string(),
            "exr" => "image/x-exr".to_string(),
            "hdr" => "image/vnd.radiance".to_string(),
            "usd" | "usda" | "usdc" => "model/vnd.usd".to_string(),
            _ => mime_guess::from_path(path)
                .first_or_octet_stream()
                .to_string(),
        };
    }
    "application/octet-stream".to_string()
}