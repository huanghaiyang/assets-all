use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn default_concurrency() -> usize {
    2
}

fn default_cache_hours() -> u64 {
    6
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_concurrency")]
    pub max_concurrent_downloads: usize,
    #[serde(default = "default_cache_hours")]
    pub catalog_cache_hours: u64,
    /// Optional override for where downloaded assets are stored.
    /// Relative paths are resolved against the PolyForge home directory.
    #[serde(default)]
    pub library_dir: Option<String>,
    #[serde(default = "default_true")]
    pub auto_open_browser: bool,
    /// Optional Poly Pizza API key. Environment variable POLY_PIZZA_API_KEY is used when empty.
    #[serde(default)]
    pub poly_pizza_api_key: Option<String>,
    /// Optional Sketchfab API token. Environment variable SKETCHFAB_API_TOKEN is used when empty.
    #[serde(default)]
    pub sketchfab_api_token: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            max_concurrent_downloads: default_concurrency(),
            catalog_cache_hours: default_cache_hours(),
            library_dir: None,
            auto_open_browser: true,
            poly_pizza_api_key: None,
            sketchfab_api_token: None,
        }
    }
}

fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn non_empty_value(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToOwned::to_owned)
}

pub fn poly_pizza_api_key(cfg: &AppConfig) -> Option<String> {
    non_empty_value(&cfg.poly_pizza_api_key).or_else(|| non_empty_env("POLY_PIZZA_API_KEY"))
}

pub fn sketchfab_api_token(cfg: &AppConfig) -> Option<String> {
    non_empty_value(&cfg.sketchfab_api_token)
        .or_else(|| non_empty_env("SKETCHFAB_API_TOKEN"))
        .or_else(|| non_empty_env("SKETCHFAB_TOKEN"))
}

impl AppConfig {
    pub fn normalized(mut self) -> Self {
        self.max_concurrent_downloads = self.max_concurrent_downloads.clamp(1, 6);
        self.catalog_cache_hours = self.catalog_cache_hours.clamp(1, 168);
        self
    }
}

#[derive(Debug, Clone)]
pub struct Paths {
    pub home: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub db_path: PathBuf,
    pub config_path: PathBuf,
    /// Shared so the library location can be switched live after a migration.
    library_root: Arc<RwLock<PathBuf>>,
}

impl Paths {
    pub fn new(home: PathBuf, library_dir: Option<&str>) -> Result<Self> {
        let home = if home.is_absolute() {
            home
        } else {
            std::env::current_dir()?.join(home)
        };
        let data_dir = home.join("data");
        let cache_dir = data_dir.join("cache");
        let db_path = data_dir.join("polyforge.db");
        let config_path = home.join("config.json");
        let library_root = resolve_library_root(&home, library_dir);

        for dir in [&home, &data_dir, &cache_dir, &library_root] {
            fs::create_dir_all(dir)
                .with_context(|| format!("无法创建目录 {}", dir.display()))?;
        }

        Ok(Self {
            home,
            data_dir,
            cache_dir,
            db_path,
            config_path,
            library_root: Arc::new(RwLock::new(library_root)),
        })
    }

    /// Current local asset library root (may change after a data migration).
    pub fn library_root(&self) -> PathBuf {
        self.library_root
            .read()
            .unwrap_or_else(|err| err.into_inner())
            .clone()
    }

    pub fn set_library_root(&self, root: PathBuf) {
        *self
            .library_root
            .write()
            .unwrap_or_else(|err| err.into_inner()) = root;
    }

    pub fn staging_dir(&self) -> PathBuf {
        self.library_root().join(".staging")
    }

    pub fn exports_dir(&self) -> PathBuf {
        self.data_dir.join("exports")
    }

    pub fn migration_tmp_dir(&self) -> PathBuf {
        self.data_dir.join("migration")
    }

    pub fn ensure_runtime_dirs(&self) -> Result<()> {
        let library_root = self.library_root();
        let staging = library_root.join(".staging");
        for dir in [
            self.data_dir.as_path(),
            self.cache_dir.as_path(),
            self.exports_dir().as_path(),
            self.migration_tmp_dir().as_path(),
            library_root.as_path(),
            staging.as_path(),
        ] {
            fs::create_dir_all(dir)
                .with_context(|| format!("无法创建目录 {}", dir.display()))?;
        }
        Ok(())
    }
}

/// Resolve `library_dir` (relative paths are anchored at `home`) or default to `<home>/library`.
pub fn resolve_library_root(home: &Path, library_dir: Option<&str>) -> PathBuf {
    match library_dir.map(str::trim).filter(|s| !s.is_empty()) {
        Some(dir) => {
            let p = PathBuf::from(dir);
            if p.is_absolute() {
                p
            } else {
                home.join(p)
            }
        }
        None => home.join("library"),
    }
}

/// Load (or create) `config.json` from the home directory and build runtime paths.
pub fn load_or_init(home: PathBuf) -> Result<(Paths, AppConfig)> {
    let config_path = home.join("config.json");
    let mut cfg = AppConfig::default();
    if config_path.exists() {
        let raw = fs::read_to_string(&config_path)
            .with_context(|| format!("读取配置失败 {}", config_path.display()))?;
        let parsed: AppConfig = serde_json::from_str(&raw)
            .with_context(|| format!("解析配置失败 {}", config_path.display()))?;
        cfg = parsed.normalized();
    }

    let paths = Paths::new(home, cfg.library_dir.as_deref())?;
    paths.ensure_runtime_dirs()?;

    if !paths.config_path.exists() {
        save_config(&paths.config_path, &cfg)?;
    }
    Ok((paths, cfg))
}

pub fn save_config(path: &Path, cfg: &AppConfig) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let raw = serde_json::to_string_pretty(cfg)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, format!("{raw}\n"))
        .with_context(|| format!("写入临时配置失败 {}", tmp.display()))?;
    fs::rename(&tmp, path).with_context(|| format!("替换配置失败 {}", path.display()))?;
    Ok(())
}