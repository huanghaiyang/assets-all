#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod shell;

use anyhow::{Context, Result};
use clap::Parser;
use cpui::{Appearance, Color, Locale, Options, Theme};
use polyforge::api;
use polyforge::config::load_or_init;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Parser, Debug)]
#[command(
    name = "polyforge-desktop",
    version,
    about = "PolyForge 桌面版 — CPUI 原生外壳 + 内嵌 Web 工作台"
)]
struct Args {
    /// PolyForge 主目录（数据、配置与默认资产库都保存在这里）
    #[arg(long)]
    home: Option<PathBuf>,

    /// 内嵌本地服务监听地址
    #[arg(long, default_value = "127.0.0.1")]
    host: String,

    /// 内嵌本地服务端口（被占用时自动回退到随机空闲端口，0 表示直接使用随机端口）
    #[arg(long, default_value_t = 8787)]
    port: u16,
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
    // Explorer / app launchers often start the .exe with an unrelated working
    // directory (e.g. System32), so also walk up from the executable itself.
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

fn build_theme() -> Theme {
    let mut t = Theme::dark();
    let accent = Color::hex(0xF2A93B);
    t.accent = accent;
    t.accent_hover = Color::hex(0xFFBC58);
    t.accent_active = Color::hex(0xD68E24);
    t.accent_foreground = Color::hex(0x18120A);
    t.ring = accent;
    t.radius = 9.0;
    t.radius_lg = 14.0;
    t.background = Color::hex(0x0F1115);
    t.surface = Color::hex(0x171A20);
    t.muted = Color::hex(0x1F232B);
    t.border = Color::hex(0x2A2F39);
    t.border_strong = Color::hex(0x3B4250);
    t.foreground = Color::hex(0xECEFF4);
    t.muted_foreground = Color::hex(0x9AA3B2);
    t
}

fn main() {
    if let Err(err) = run() {
        report_fatal(&format!("PolyForge 桌面版启动失败：{err:#}"));
        std::process::exit(1);
    }
}

/// Release builds use the Windows GUI subsystem (no console), so startup errors
/// are surfaced in a native message box instead of disappearing silently.
fn report_fatal(message: &str) {
    eprintln!("{message}");
    #[cfg(windows)]
    unsafe {
        #[link(name = "user32")]
        extern "system" {
            fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, utype: u32) -> i32;
        }
        let text: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
        let caption: Vec<u16> = "PolyForge 桌面版"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        MessageBoxW(0, text.as_ptr(), caption.as_ptr(), 0x0000_0010);
    }
}

fn run() -> Result<()> {
    let args = Args::parse();
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("polyforge=warn")),
        )
        .with_target(false)
        .try_init();

    let home = resolve_home(args.home);
    let (paths, config) = load_or_init(home.clone())?;
    let state = api::build_state(paths, config)?;

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("polyforge-core")
        .build()
        .context("无法创建后台异步运行时")?;

    let host = args.host.clone();
    let bind_addr = format!("{host}:{}", args.port);
    let listener = match rt.block_on(tokio::net::TcpListener::bind(&bind_addr)) {
        Ok(l) => l,
        Err(first_err) if args.port != 0 => {
            let fallback = format!("{host}:0");
            rt.block_on(tokio::net::TcpListener::bind(&fallback))
                .with_context(|| {
                    format!("无法监听 {bind_addr}（{first_err}），随机端口回退也失败")
                })?
        }
        Err(e) => return Err(anyhow::anyhow!("无法监听 {bind_addr}：{e}")),
    };
    let local_port = listener.local_addr()?.port();
    let connect_host = match host.as_str() {
        "0.0.0.0" | "::" => "127.0.0.1".to_string(),
        other => other.to_string(),
    };
    let base_url = format!("http://{connect_host}:{local_port}");

    let server = api::router(state.clone());
    rt.spawn(async move {
        if let Err(err) = axum::serve(listener, server).await {
            eprintln!("PolyForge 内嵌服务异常退出：{err}");
        }
    });

    // Wait until the embedded service accepts connections, then let the WebView load it.
    let started = Instant::now();
    loop {
        if std::net::TcpStream::connect((connect_host.as_str(), local_port)).is_ok() {
            break;
        }
        if started.elapsed() > Duration::from_secs(5) {
            return Err(anyhow::anyhow!("内嵌服务未能在 5 秒内启动"));
        }
        std::thread::sleep(Duration::from_millis(25));
    }

    #[cfg(debug_assertions)]
    {
        println!();
        println!(
            "  PolyForge Desktop v{}  ·  CPUI 原生外壳 + 内嵌 Web 工作台",
            env!("CARGO_PKG_VERSION")
        );
        println!("  ─────────────────────────────────────────────────────");
        println!("  内嵌服务   : {base_url}");
        println!("  工作台网页 : {base_url}/");
        println!("  数据主目录 : {}", state.paths.home.display());
        println!("  本地资产库 : {}", state.paths.library_root().display());
        println!("  MCP 入口   : {base_url}/mcp");
        println!();
    }

    let mut options = Options::new("PolyForge · PBR 贴图与 3D 资产工坊")
        .size(1480.0, 940.0)
        .min_size(1100.0, 720.0)
        .centered()
        .resizable(true)
        .locale(Locale::zh_cn())
        .theme(build_theme())
        .appearance(Appearance::Dark);
    if let Some(icon) = shell::app_icon() {
        options = options.icon(icon);
    }

    let webview_data_dir = state.paths.data_dir.join("webview");
    let app = shell::WebShellApp::new(base_url.clone(), home, webview_data_dir);
    let result = cpui::run(options, app).map_err(|e| anyhow::anyhow!("桌面界面退出：{e}"));
    drop(rt);
    result
}