use anyhow::{Context, Result};
use clap::Parser;
use polyforge::api;
use polyforge::config::load_or_init;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

#[derive(Parser, Debug)]
#[command(
    name = "polyforge",
    version,
    about = "PolyForge — PBR 贴图与 3D 资产采集、下载与本地管理工具"
)]
struct Args {
    /// PolyForge 主目录（数据、配置与默认资产库都保存在这里）
    #[arg(long)]
    home: Option<PathBuf>,

    /// 本地服务监听地址
    #[arg(long, default_value = "127.0.0.1")]
    host: String,

    /// 本地服务监听端口
    #[arg(long, default_value_t = 8787)]
    port: u16,

    /// 启动后不自动打开浏览器
    #[arg(long)]
    no_open: bool,
}

fn resolve_home(explicit: Option<PathBuf>) -> PathBuf {
    if let Some(path) = explicit {
        return path;
    }
    if let Ok(env_home) = std::env::var("POLYFORGE_HOME") {
        if !env_home.trim().is_empty() {
            return PathBuf::from(env_home);
        }
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if let Some(root) = find_project_root(&cwd) {
        return root;
    }
    // Launchers may start the binary with an unrelated working directory, so
    // also walk up from the executable location before falling back to its dir.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if let Some(root) = find_project_root(dir) {
                return root;
            }
            return dir.to_path_buf();
        }
    }
    cwd
}

fn find_project_root(start: &std::path::Path) -> Option<PathBuf> {
    let mut probe = start;
    for _ in 0..5 {
        if probe.join("Cargo.toml").is_file() && probe.join("web").is_dir() {
            return Some(probe.to_path_buf());
        }
        match probe.parent() {
            Some(parent) => probe = parent,
            None => break,
        }
    }
    None
}

fn launch_browser(url: &str) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn()
            .context("无法调用系统默认浏览器")?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(url)
            .spawn()
            .context("无法调用系统默认浏览器")?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(url)
            .spawn()
            .context("无法调用系统默认浏览器")?;
        Ok(())
    }
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("收到退出信号，正在关闭 PolyForge");
}

#[tokio::main]
async fn main() {
    if let Err(err) = run().await {
        eprintln!("PolyForge 启动失败：{err:#}");
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    let args = Args::parse();

    let filter = std::env::var("RUST_LOG").unwrap_or_else(|_| "polyforge=info".to_string());
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(filter)),
        )
        .with_target(false)
        .init();

    let home = resolve_home(args.home);
    let (paths, config) = load_or_init(home)?;
    let should_open = config.auto_open_browser && !args.no_open;
    let state = api::build_state(paths, config)?;
    let app = api::router(state.clone());

    let addr = format!("{}:{}", args.host, args.port);
    let listener = tokio::net::TcpListener::bind(&addr).await.with_context(|| {
        format!("无法监听 {addr}，端口可能已被占用，可通过 --port 指定其他端口")
    })?;
    let local_addr = listener.local_addr()?;
    let browser_host = match args.host.as_str() {
        "0.0.0.0" | "::" => "127.0.0.1".to_string(),
        other => other.to_string(),
    };
    let url = format!("http://{browser_host}:{}", local_addr.port());

    println!();
    println!("  PolyForge v{}  ·  PBR 贴图与 3D 资产工坊", env!("CARGO_PKG_VERSION"));
    println!("  ─────────────────────────────────────────────────────");
    println!("  工作台地址 : {url}");
    println!("  数据主目录 : {}", state.paths.home.display());
    println!("  本地资产库 : {}", state.paths.library_root().display());
    println!("  停止服务   : 按 Ctrl+C");
    println!();

    if should_open {
        let open_url = url.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(350)).await;
            if let Err(err) = launch_browser(&open_url) {
                tracing::warn!("自动打开浏览器失败：{err:#}");
            }
        });
    }

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("本地服务异常退出")?;
    Ok(())
}