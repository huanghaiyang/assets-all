use cpui::{App, Bitmap, Color, IconName, Style, Ui};
use std::path::PathBuf;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{NewWindowResponse, Rect, WebContext, WebView, WebViewBuilder};

/// Logical height of the CPUI-rendered toolbar above the embedded web workspace.
pub const TOOLBAR_HEIGHT: f32 = 52.0;

pub struct WebShellApp {
    url: String,
    base_url: String,
    home: PathBuf,
    webview_data_dir: PathBuf,
    webview: Option<WebView>,
    web_ctx: Option<WebContext>,
    webview_error: Option<String>,
    last_bounds: Option<(i32, i32)>,
    focused_once: bool,
}

impl WebShellApp {
    pub fn new(base_url: String, home: PathBuf, webview_data_dir: PathBuf) -> Self {
        let url = format!("{}/", base_url.trim_end_matches('/'));
        Self {
            url,
            base_url,
            home,
            webview_data_dir,
            webview: None,
            web_ctx: None,
            webview_error: None,
            last_bounds: None,
            focused_once: false,
        }
    }

    fn ensure_webview(&mut self, ui: &mut Ui<'_>) {
        if self.webview.is_some() || self.webview_error.is_some() {
            return;
        }
        #[cfg(windows)]
        ensure_clip_children(ui);
        ensure_clip_children_fallback();

        let url = self.url.clone();
        let base = self.base_url.clone();
        let nav_base = base.clone();
        let external_base = base.clone();
        let _ = std::fs::create_dir_all(&self.webview_data_dir);
        let mut ctx = WebContext::new(Some(self.webview_data_dir.clone()));
        let result = {
            let builder = WebViewBuilder::new_with_web_context(&mut ctx)
                .with_url(url)
                .with_background_color((15, 17, 21, 255))
                .with_devtools(cfg!(debug_assertions))
                .with_navigation_handler(move |target| {
                    if target.starts_with(&nav_base)
                        || target.starts_with("about:")
                        || target.starts_with("data:")
                        || target.starts_with("blob:")
                    {
                        true
                    } else {
                        // External links open in the user's default browser instead of
                        // hijacking the embedded workspace window.
                        let _ = crate::shell::open_external(&target);
                        false
                    }
                })
                .with_new_window_req_handler(move |target, _features| {
                    if target.starts_with(&external_base) {
                        NewWindowResponse::Allow
                    } else {
                        let _ = crate::shell::open_external(&target);
                        NewWindowResponse::Deny
                    }
                });
            let handle: &Ui<'_> = &*ui;
            builder.build_as_child(handle)
        };
        match result {
            Ok(view) => {
                let (w, h) = ui.window_size();
                let rect = Rect {
                    position: LogicalPosition::new(0.0, TOOLBAR_HEIGHT).into(),
                    size: LogicalSize::new(w.max(320.0), (h - TOOLBAR_HEIGHT).max(120.0)).into(),
                };
                let _ = view.set_bounds(rect);
                let _ = view.focus();
                self.focused_once = true;
                self.last_bounds = Some((
                    w.max(320.0).round() as i32,
                    (h - TOOLBAR_HEIGHT).max(120.0).round() as i32,
                ));
                self.web_ctx = Some(ctx);
                self.webview = Some(view);
            }
            Err(err) => {
                self.webview_error = Some(err.to_string());
            }
        }
    }

    fn update_bounds(&mut self, ui: &Ui<'_>) {
        let Some(view) = self.webview.as_ref() else {
            return;
        };
        let (w, h) = ui.window_size();
        let width = w.max(320.0);
        let height = (h - TOOLBAR_HEIGHT).max(120.0);
        let key = (width.round() as i32, height.round() as i32);
        if self.last_bounds != Some(key) {
            let rect = Rect {
                position: LogicalPosition::new(0.0, TOOLBAR_HEIGHT).into(),
                size: LogicalSize::new(width, height).into(),
            };
            if view.set_bounds(rect).is_ok() {
                self.last_bounds = Some(key);
            }
        }
    }

    fn toolbar(&mut self, ui: &mut Ui<'_>) {
        let t = ui.theme();
        let mut refresh = false;
        let mut back = false;
        let mut open_browser = false;
        let mut open_home = false;
        let mut open_web_dir = false;

        ui.row()
            .w_fill()
            .h(TOOLBAR_HEIGHT)
            .px(14.0)
            .gap(10.0)
            .items_center()
            .bg(t.surface)
            .border(1, t.border)
            .children(|ui| {
                ui.container(
                    Style::row()
                        .size(30.0, 30.0)
                        .items_center()
                        .justify_center()
                        .bg(t.accent)
                        .rounded(8.0),
                )
                .children(|ui| {
                    ui.icon(IconName::Cube)
                        .size(17.0)
                        .text_color(t.accent_foreground);
                });
                ui.text("PolyForge")
                    .font_bold()
                    .text_color(t.foreground);
                ui.badge("CPUI 桌面版")
                    .icon(IconName::Cpu)
                    .primary();
                ui.text("内嵌 Web 工作台")
                    .text_sm()
                    .muted()
                    .truncate();
                ui.spacer();

                let has_webview = self.webview.is_some();
                if let Some(err) = &self.webview_error {
                    ui.badge("内嵌网页视图不可用")
                        .danger()
                        .icon(IconName::Alert);
                    let _ = err;
                } else if has_webview {
                    ui.badge("网页工作台已连接")
                        .success()
                        .icon(IconName::Globe);
                } else {
                    ui.spinner();
                    ui.text("正在载入网页工作台…").text_sm().muted();
                }

                if ui
                    .button("后退")
                    .small()
                    .ghost()
                    .icon(IconName::ArrowLeft)
                    .disabled(!has_webview)
                    .clicked()
                {
                    back = true;
                }
                if ui
                    .button("刷新")
                    .small()
                    .outline()
                    .icon(IconName::Refresh)
                    .disabled(!has_webview)
                    .clicked()
                {
                    refresh = true;
                }
                if ui
                    .button("在浏览器打开")
                    .small()
                    .outline()
                    .icon(IconName::ExternalLink)
                    .clicked()
                {
                    open_browser = true;
                }
                if ui
                    .button("数据目录")
                    .small()
                    .ghost()
                    .icon(IconName::FolderOpen)
                    .clicked()
                {
                    open_home = true;
                }
                if ui
                    .button("网页目录")
                    .small()
                    .ghost()
                    .icon(IconName::Folder)
                    .clicked()
                {
                    open_web_dir = true;
                }
            });

        if back {
            if let Some(view) = &self.webview {
                let _ = view.evaluate_script("history.back()");
            }
        }
        if refresh {
            if let Some(view) = &self.webview {
                match view.reload() {
                    Ok(()) => ui.toast("已刷新网页工作台").success(),
                    Err(e) => ui.toast(format!("刷新失败：{e}")).danger(),
                };
            } else if self.webview_error.is_some() {
                // Retry creating the embedded view (e.g. after installing WebView2 Runtime).
                self.webview_error = None;
                self.last_bounds = None;
            }
        }
        if open_browser {
            match open_browser_url(&self.url) {
                Ok(()) => ui.toast("已在默认浏览器打开工作台").primary(),
                Err(e) => ui.toast(format!("无法打开浏览器：{e}")).danger(),
            };
        }
        if open_home {
            match open_path(&self.home) {
                Ok(()) => ui.toast("已打开数据目录").primary(),
                Err(e) => ui.toast(format!("无法打开目录：{e}")).danger(),
            };
        }
        if open_web_dir {
            let web_dir = self.home.join("web");
            let target = if web_dir.is_dir() {
                web_dir
            } else {
                self.home.clone()
            };
            match open_path(&target) {
                Ok(()) => ui.toast("已打开网页资源目录").primary(),
                Err(e) => ui.toast(format!("无法打开目录：{e}")).danger(),
            };
        }
    }

    fn fallback(&mut self, ui: &mut Ui<'_>) {
        let t = ui.theme();
        let detail = self
            .webview_error
            .clone()
            .unwrap_or_else(|| "未知错误".to_string());
        let mut open_browser = false;
        let mut retry = false;
        let mut open_home = false;
        let url = self.url.clone();
        let home = self.home.clone();
        let base_url = self.base_url.clone();

        ui.column()
            .fill()
            .items_center()
            .justify_center()
            .px(40.0)
            .children(|ui| {
                ui.container(
                    Style::column()
                        .w(680.0)
                        .p(24.0)
                        .gap(12.0)
                        .bg(t.surface)
                        .border(1, t.border)
                        .rounded(16.0),
                )
                .children(|ui| {
                    ui.row()
                        .gap(8.0)
                        .items_center()
                        .children(|ui| {
                            ui.icon(IconName::Alert).size(22.0).text_color(t.warning);
                            ui.heading("无法创建内嵌网页视图");
                        });
                    ui.text("PolyForge 桌面版使用系统 WebView2 内嵌 Web 工作台，当前未能创建网页视图。")
                        .text_sm()
                        .muted()
                        .w_fill();
                    ui.alert(format!("错误详情：{detail}")).danger();
                    ui.text("常见解决方法：安装 Microsoft Edge WebView2 Runtime（Windows 10/11 一般已自带），然后点击「重试内嵌视图」；也可以先在浏览器中打开工作台继续使用。")
                        .text_sm()
                        .muted()
                        .w_fill();
                    ui.text(format!("内嵌服务地址：{base_url}"))
                        .text_sm()
                        .mono()
                        .muted()
                        .w_fill();
                    ui.row()
                        .w_fill()
                        .gap(8.0)
                        .children(|ui| {
                            if ui
                                .button("在浏览器打开工作台")
                                .primary()
                                .icon(IconName::ExternalLink)
                                .clicked()
                            {
                                open_browser = true;
                            }
                            if ui
                                .button("重试内嵌视图")
                                .outline()
                                .icon(IconName::Refresh)
                                .clicked()
                            {
                                retry = true;
                            }
                            if ui
                                .button("打开数据目录")
                                .ghost()
                                .icon(IconName::FolderOpen)
                                .clicked()
                            {
                                open_home = true;
                            }
                        });
                });
            });

        if open_browser {
            let _ = open_browser_url(&url);
        }
        if retry {
            self.webview_error = None;
            self.last_bounds = None;
        }
        if open_home {
            let _ = open_path(&home);
        }
    }
}

impl App for WebShellApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.ensure_webview(ui);
        self.update_bounds(ui);
        if self.webview.is_some() && !self.focused_once {
            if let Some(view) = &self.webview {
                let _ = view.focus();
                self.focused_once = true;
            }
        }
        let t = ui.theme();
        ui.column()
            .fill()
            .bg(t.background)
            .children(|ui| {
                self.toolbar(ui);
                if self.webview.is_none() {
                    self.fallback(ui);
                } else {
                    // The embedded WebView2 child window covers everything below the
                    // CPUI-rendered toolbar; this spacer keeps the CPUI layout stable.
                    ui.spacer();
                }
            });
    }
}

pub fn open_browser_url(url: &str) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(0x0800_0000)
            .spawn()
            .map(|_| ())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(url).spawn().map(|_| ())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map(|_| ())
    }
}

pub fn open_external(target: &str) -> std::io::Result<()> {
    if target.starts_with("http://") || target.starts_with("https://") || target.starts_with("mailto:") {
        open_browser_url(target)
    } else {
        Ok(())
    }
}

pub fn open_path(path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("explorer")
            .arg(path)
            .creation_flags(0x0800_0000)
            .spawn()
            .map(|_| ())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(path).spawn().map(|_| ())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map(|_| ())
    }
}

#[cfg(windows)]
fn ensure_clip_children(ui: &Ui<'_>) {
    use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    #[link(name = "user32")]
    extern "system" {
        fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
        fn SetWindowLongPtrW(hwnd: isize, index: i32, value: isize) -> isize;
    }
    const GWL_STYLE: i32 = -16;
    const WS_CLIPCHILDREN: isize = 0x0200_0000;
    const WS_CLIPSIBLINGS: isize = 0x0400_0000;
    if let Ok(handle) = ui.window_handle() {
        if let RawWindowHandle::Win32(win32) = handle.as_raw() {
            let hwnd = win32.hwnd.get() as isize;
            unsafe {
                let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
                let wanted = style | WS_CLIPCHILDREN | WS_CLIPSIBLINGS;
                if wanted != style {
                    SetWindowLongPtrW(hwnd, GWL_STYLE, wanted);
                }
            }
        }
    }
}

fn ensure_clip_children_fallback() {}

pub fn app_icon() -> Option<Bitmap> {
    let size = 64u32;
    let mut px = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 / (size - 1) as f32;
            let fy = y as f32 / (size - 1) as f32;
            let dx = (fx - 0.5).abs();
            let dy = (fy - 0.5).abs();
            let corner = (dx - 0.34).max(0.0).powi(2) + (dy - 0.34).max(0.0).powi(2);
            let inside = corner <= 0.06 * 0.06 && dx <= 0.48 && dy <= 0.48;
            let idx = ((y * size + x) * 4) as usize;
            if inside {
                let glow = 1.0 - ((fx - 0.35).powi(2) + (fy - 0.3).powi(2)).sqrt() * 0.7;
                px[idx] = (230.0 + 25.0 * glow).min(255.0) as u8;
                px[idx + 1] = (150.0 + 40.0 * glow).min(255.0) as u8;
                px[idx + 2] = (36.0 + 28.0 * glow).min(255.0) as u8;
                px[idx + 3] = 255;
                let cx = (fx - 0.5) * 2.0;
                let cy = (fy - 0.5) * 2.0;
                let diamond = cx.abs() * 0.9 + cy.abs() * 0.55 < 0.42;
                let stem = cx.abs() < 0.06 && cy > -0.3 && cy < 0.32;
                let arms = (cy + 0.02).abs() < 0.055 && cx.abs() < 0.3 && cy < 0.05;
                if diamond && !(stem || arms) && cy < 0.36 {
                    px[idx] = 24;
                    px[idx + 1] = 22;
                    px[idx + 2] = 20;
                }
            }
        }
    }
    Bitmap::from_rgba(size, size, px)
}

/// Unused placeholder to keep Color imported when debug helpers are trimmed.
#[allow(dead_code)]
fn _accent() -> Color {
    Color::hex(0xF2A93B)
}