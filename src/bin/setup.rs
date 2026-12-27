#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[path = "../font.rs"]
#[allow(dead_code)]
mod font;

use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use softbuffer::{Context, Surface};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Icon, Window, WindowAttributes, WindowId};

// Embedded distributable payload
static PET_EXE_BYTES: &[u8] = include_bytes!("../../target/release/minecraft-dog-pet.exe");
static MODELFILE_BYTES: &[u8] = include_bytes!("../../Modelfile");
static SKILL_BYTES: &[u8] = include_bytes!("../../SKILL.md");
static README_BYTES: &[u8] = include_bytes!("../../README.md");
static SPRITE_IDLE: &[u8] = include_bytes!("../../assets/sprites/idle.png");
static SPRITE_HAPPY: &[u8] = include_bytes!("../../assets/sprites/happy.png");
static APP_ICON_PNG: &[u8] = include_bytes!("../../assets/app_icon.png");

const WIN_W: u32 = 680;
const WIN_H: u32 = 548;
const APP_NAME: &str = "HuskyDesktopPet";
const DISPLAY_NAME: &str = "Husky Desktop Pet";
const APP_VERSION: &str = "2.0.0";

#[derive(Clone, Debug)]
struct InstallOpts {
    desktop_shortcut: bool,
    auto_start: bool,
    install_ai: bool,
    setup_mcp: bool,
    launch_after: bool,
}

impl Default for InstallOpts {
    fn default() -> Self {
        Self {
            desktop_shortcut: true,
            auto_start: false,
            install_ai: true,
            setup_mcp: true,
            launch_after: true,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Ready,
    Installing,
    Done,
    Uninstalled,
    Failed,
}

#[derive(Debug)]
enum WorkerMsg {
    Progress(f32, String),
    Log(String),
    Finished(Result<PathBuf, String>),
    UninstallFinished(Result<(), String>),
}

struct SpriteSheet {
    w: usize,
    h: usize,
    frames: usize,
    pixels: Vec<u32>,
}

impl SpriteSheet {
    fn load(bytes: &[u8]) -> Self {
        let img = image::load_from_memory(bytes)
            .expect("valid sprite PNG")
            .to_rgba8();
        let (w, h) = img.dimensions();
        let mut pixels = Vec::with_capacity((w * h) as usize);
        for p in img.pixels() {
            let a = p[3] as u32;
            let r = (p[0] as u32 * a) / 255;
            let g = (p[1] as u32 * a) / 255;
            let b = (p[2] as u32 * a) / 255;
            pixels.push((a << 24) | (r << 16) | (g << 8) | b);
        }
        let frames = (w / h.max(1)).max(1) as usize;
        Self {
            w: w as usize,
            h: h as usize,
            frames,
            pixels,
        }
    }
}

struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Rect {
    fn contains(&self, px: f64, py: f64) -> bool {
        px >= self.x as f64
            && px <= (self.x + self.w) as f64
            && py >= self.y as f64
            && py <= (self.y + self.h) as f64
    }
}

struct SetupApp {
    window: Option<Rc<Window>>,
    surface: Option<Surface<Rc<Window>, Rc<Window>>>,
    proxy: EventLoopProxy<WorkerMsg>,
    idle_sprite: SpriteSheet,
    happy_sprite: SpriteSheet,
    opts: InstallOpts,
    phase: Phase,
    progress: f32,
    status: String,
    logs: VecDeque<String>,
    installed_exe: Option<PathBuf>,
    already_installed: bool,
    launched: bool,
    cursor_pos: Option<(f64, f64)>,
    frame: u64,
    last_tick: Instant,
    auto_uninstall: bool,
}

impl SetupApp {
    fn new(proxy: EventLoopProxy<WorkerMsg>, auto_uninstall: bool) -> Self {
        let install_dir = default_install_dir();
        let existing = install_dir.join("minecraft-dog-pet.exe");
        let already = existing.exists();
        let mut logs = VecDeque::new();
        logs.push_back(format!("INSTALL PATH: {}", install_dir.display()));
        logs.push_back("INCLUDES APP + OLLAMA + QWEN3.5:9B + HUSKY-BRAIN + MCP".into());
        Self {
            window: None,
            surface: None,
            proxy,
            idle_sprite: SpriteSheet::load(SPRITE_IDLE),
            happy_sprite: SpriteSheet::load(SPRITE_HAPPY),
            opts: InstallOpts::default(),
            phase: if auto_uninstall {
                Phase::Installing
            } else {
                Phase::Ready
            },
            progress: 0.0,
            status: if auto_uninstall {
                "UNINSTALLING HUSKY DESKTOP PET...".into()
            } else {
                "READY TO INSTALL".into()
            },
            logs,
            installed_exe: if already { Some(existing) } else { None },
            already_installed: already,
            launched: false,
            cursor_pos: None,
            frame: 0,
            last_tick: Instant::now(),
            auto_uninstall,
        }
    }

    fn push_log(&mut self, msg: String) {
        self.logs.push_back(msg);
        while self.logs.len() > 6 {
            self.logs.pop_front();
        }
    }

    fn start_install(&mut self) {
        if self.phase == Phase::Installing {
            return;
        }
        self.phase = Phase::Installing;
        self.launched = false;
        self.progress = 0.03;
        self.status = "STARTING INSTALLATION...".into();
        self.logs.clear();
        let opts = self.opts.clone();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("tokio runtime");
            let res = rt.block_on(run_install(opts, proxy.clone()));
            let _ = proxy.send_event(WorkerMsg::Finished(res));
        });
    }

    fn start_uninstall(&mut self) {
        if self.phase == Phase::Installing && !self.auto_uninstall {
            return;
        }
        self.phase = Phase::Installing;
        self.progress = 0.25;
        self.status = "REMOVING HUSKY DESKTOP PET...".into();
        self.logs.clear();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let res = run_uninstall(&proxy);
            let _ = proxy.send_event(WorkerMsg::UninstallFinished(res));
        });
    }

    fn checkbox_rects(&self, s: f32) -> [Rect; 5] {
        let x = (28.0 * s) as i32;
        let w = ((WIN_W as f32 * s) as i32) - x * 2;
        let h = (26.0 * s) as i32;
        let y0 = (128.0 * s) as i32;
        let step = (30.0 * s) as i32;
        [
            Rect { x, y: y0, w, h },
            Rect {
                x,
                y: y0 + step,
                w,
                h,
            },
            Rect {
                x,
                y: y0 + step * 2,
                w,
                h,
            },
            Rect {
                x,
                y: y0 + step * 3,
                w,
                h,
            },
            Rect {
                x,
                y: y0 + step * 4,
                w,
                h,
            },
        ]
    }

    fn primary_btn_rect(&self, s: f32) -> Rect {
        Rect {
            x: ((WIN_W as f32 - 238.0) * s) as i32,
            y: ((WIN_H as f32 - 52.0) * s) as i32,
            w: (210.0 * s) as i32,
            h: (36.0 * s) as i32,
        }
    }

    fn secondary_btn_rect(&self, s: f32) -> Rect {
        Rect {
            x: (28.0 * s) as i32,
            y: ((WIN_H as f32 - 52.0) * s) as i32,
            w: (146.0 * s) as i32,
            h: (36.0 * s) as i32,
        }
    }

    fn render(&mut self) {
        let Some(window) = &self.window else { return };
        let size = window.inner_size();
        let w = size.width as usize;
        let h = size.height as usize;
        if w == 0 || h == 0 {
            return;
        }
        let s = window.scale_factor().max(1.0) as f32;
        let boxes = self.checkbox_rects(s);
        let pbtn = self.primary_btn_rect(s);
        let sbtn = self.secondary_btn_rect(s);
        let Some(surface) = &mut self.surface else {
            return;
        };
        let (Some(nzw), Some(nzh)) = (NonZeroU32::new(w as u32), NonZeroU32::new(h as u32)) else {
            return;
        };
        if surface.resize(nzw, nzh).is_err() {
            return;
        }
        let Ok(mut buf) = surface.buffer_mut() else {
            return;
        };

        // Background
        buf.fill(0xFF0F172A);
        // Header band
        fill_rect(
            &mut buf,
            w,
            h,
            0,
            0,
            w as i32,
            (116.0 * s) as i32,
            0xFF1E293B,
        );
        fill_rect(
            &mut buf,
            w,
            h,
            0,
            (114.0 * s) as i32,
            w as i32,
            (2.0 * s) as i32,
            0xFF38BDF8,
        );

        // Sprite mascot
        let sprite = if self.phase == Phase::Done {
            &self.happy_sprite
        } else {
            &self.idle_sprite
        };
        let frame_idx = ((self.frame / 7) as usize) % sprite.frames;
        let sprite_size = (92.0 * s) as i32;
        blit_sprite(
            &mut buf,
            w,
            h,
            sprite,
            frame_idx,
            (22.0 * s) as i32,
            (14.0 * s) as i32,
            sprite_size,
        );

        let text_x = (128.0 * s) as i32;
        let max_hdr_x = w as i32 - (16.0 * s) as i32;
        draw_text_bounded(
            &mut buf,
            w,
            h,
            text_x,
            (22.0 * s) as i32,
            (2.4 * s).max(2.0),
            0xFFF8FAFC,
            "HUSKY DESKTOP PET V2",
            max_hdr_x,
        );
        draw_text_bounded(
            &mut buf,
            w,
            h,
            text_x,
            (54.0 * s) as i32,
            (1.4 * s).max(1.0),
            0xFF38BDF8,
            "LOCAL AI PET + OLLAMA + MCP SETUP",
            max_hdr_x,
        );
        draw_text_bounded(
            &mut buf,
            w,
            h,
            text_x,
            (78.0 * s) as i32,
            (1.15 * s).max(1.0),
            0xFF94A3B8,
            "BUNDLES APP + OLLAMA + QWEN3.5:9B + HUSKY-BRAIN",
            max_hdr_x,
        );

        // Checkboxes
        let labels = [
            (self.opts.desktop_shortcut, "CREATE DESKTOP SHORTCUT"),
            (self.opts.auto_start, "START AUTOMATICALLY WITH WINDOWS"),
            (
                self.opts.install_ai,
                "INSTALL OLLAMA + QWEN3.5:9B + HUSKY-BRAIN",
            ),
            (self.opts.setup_mcp, "CONFIGURE MCP TOOLS (FILES + BROWSER)"),
            (self.opts.launch_after, "LAUNCH HUSKY PET WHEN FINISHED"),
        ];
        let locked = self.phase == Phase::Installing;
        let cb_scale = (1.45 * s).max(1.0);
        let cb_sc_int = cb_scale.round().max(1.0) as i32;
        for (idx, (checked, label)) in labels.iter().enumerate() {
            let r = &boxes[idx];
            let hovered = !locked
                && self
                    .cursor_pos
                    .map(|(cx, cy)| r.contains(cx, cy))
                    .unwrap_or(false);
            let row_bg = if hovered { 0xFF1E293B } else { 0xFF131C31 };
            fill_rect(&mut buf, w, h, r.x, r.y, r.w, r.h, row_bg);
            let cb_sz = (16.0 * s) as i32;
            let cb_x = r.x + (8.0 * s) as i32;
            let cb_y = r.y + (r.h - cb_sz) / 2;
            let cb_border = if *checked { 0xFF38BDF8 } else { 0xFF475569 };
            fill_rect(&mut buf, w, h, cb_x, cb_y, cb_sz, cb_sz, cb_border);
            fill_rect(
                &mut buf,
                w,
                h,
                cb_x + 2,
                cb_y + 2,
                cb_sz - 4,
                cb_sz - 4,
                if *checked { 0xFF0284C7 } else { 0xFF0F172A },
            );
            if *checked {
                fill_rect(
                    &mut buf,
                    w,
                    h,
                    cb_x + 5,
                    cb_y + 5,
                    cb_sz - 10,
                    cb_sz - 10,
                    0xFFE0F2FE,
                );
            }
            let text_col = if locked { 0xFF64748B } else { 0xFFE2E8F0 };
            let text_y = r.y + (r.h - (font::GLYPH_H as i32 * cb_sc_int)) / 2;
            draw_text_bounded(
                &mut buf,
                w,
                h,
                cb_x + cb_sz + (12.0 * s) as i32,
                text_y,
                cb_scale,
                text_col,
                label,
                r.x + r.w - (8.0 * s) as i32,
            );
        }

        // Progress & Status panel (dynamically sized to stay above action buttons with clean margins)
        let panel_x = (28.0 * s) as i32;
        let panel_y = (290.0 * s) as i32;
        let panel_w = w as i32 - panel_x * 2;
        let panel_bottom = pbtn.y - (16.0 * s) as i32;
        let panel_h = (panel_bottom - panel_y).max((120.0 * s) as i32);
        fill_rect(
            &mut buf, w, h, panel_x, panel_y, panel_w, panel_h, 0xFF0B1120,
        );
        stroke_rect(
            &mut buf, w, h, panel_x, panel_y, panel_w, panel_h, 0xFF334155,
        );

        let status_col = match self.phase {
            Phase::Done | Phase::Uninstalled => 0xFF4ADE80,
            Phase::Failed => 0xFFF87171,
            Phase::Installing => 0xFF38BDF8,
            Phase::Ready => 0xFFE2E8F0,
        };
        let bar_x = panel_x + (12.0 * s) as i32;
        let bar_w = panel_w - (24.0 * s) as i32;
        let panel_right = bar_x + bar_w;
        draw_text_bounded(
            &mut buf,
            w,
            h,
            bar_x,
            panel_y + (10.0 * s) as i32,
            (1.4 * s).max(1.0),
            status_col,
            &fit_text_for_width(&self.status, bar_w, (1.4 * s).max(1.0)),
            panel_right,
        );

        // Progress bar
        let bar_y = panel_y + (34.0 * s) as i32;
        let bar_h = (12.0 * s) as i32;
        fill_rect(&mut buf, w, h, bar_x, bar_y, bar_w, bar_h, 0xFF1E293B);
        let fill_w = ((bar_w as f32) * self.progress.clamp(0.0, 1.0)).round() as i32;
        if fill_w > 0 {
            let bar_col = match self.phase {
                Phase::Failed => 0xFFEF4444,
                Phase::Done => 0xFF22C55E,
                _ => 0xFF0EA5E9,
            };
            fill_rect(&mut buf, w, h, bar_x, bar_y, fill_w, bar_h, bar_col);
        }

        // Log lines fitted cleanly inside panel bounds (no right or bottom overflow)
        let log_scale = (1.15 * s).max(1.0);
        let log_sc_int = log_scale.round().max(1.0) as i32;
        let line_step = font::GLYPH_H as i32 * log_sc_int + (6.0 * s).round() as i32;
        let mut ly = bar_y + bar_h + (12.0 * s) as i32;
        let max_ly = panel_y + panel_h - (8.0 * s) as i32 - font::GLYPH_H as i32 * log_sc_int;
        let max_lines = if line_step > 0 && max_ly >= ly {
            ((max_ly - ly) / line_step + 1) as usize
        } else {
            0
        };
        let skip_n = self.logs.len().saturating_sub(max_lines);
        for line in self.logs.iter().skip(skip_n) {
            let fitted = fit_text_for_width(line, bar_w, log_scale);
            draw_text_bounded(
                &mut buf,
                w,
                h,
                bar_x,
                ly,
                log_scale,
                0xFF94A3B8,
                &fitted,
                panel_right,
            );
            ly += line_step;
        }

        // Action buttons
        let p_hover = self
            .cursor_pos
            .map(|(cx, cy)| pbtn.contains(cx, cy))
            .unwrap_or(false);
        let s_hover = self
            .cursor_pos
            .map(|(cx, cy)| sbtn.contains(cx, cy))
            .unwrap_or(false);

        let (p_label, p_bg) = match self.phase {
            Phase::Ready | Phase::Failed => (
                if self.already_installed {
                    "REINSTALL APP"
                } else {
                    "INSTALL NOW"
                },
                if p_hover { 0xFF0284C7 } else { 0xFF0EA5E9 },
            ),
            Phase::Installing => ("INSTALLING...", 0xFF334155),
            Phase::Done => (
                if self.launched {
                    "FINISH"
                } else {
                    "LAUNCH PET"
                },
                if p_hover { 0xFF16A34A } else { 0xFF22C55E },
            ),
            Phase::Uninstalled => ("CLOSE", if p_hover { 0xFF475569 } else { 0xFF334155 }),
        };
        fill_rect(&mut buf, w, h, pbtn.x, pbtn.y, pbtn.w, pbtn.h, p_bg);
        draw_text_centered(
            &mut buf,
            w,
            h,
            &pbtn,
            (1.5 * s).max(1.0),
            0xFFFFFFFF,
            p_label,
        );

        let show_sec = match self.phase {
            Phase::Ready | Phase::Failed => self.already_installed,
            Phase::Done => !self.launched,
            _ => false,
        };
        if show_sec {
            let s_label = if self.phase == Phase::Done {
                "CLOSE"
            } else {
                "UNINSTALL"
            };
            let s_bg = if s_hover { 0xFF475569 } else { 0xFF1E293B };
            fill_rect(&mut buf, w, h, sbtn.x, sbtn.y, sbtn.w, sbtn.h, s_bg);
            stroke_rect(&mut buf, w, h, sbtn.x, sbtn.y, sbtn.w, sbtn.h, 0xFF475569);
            draw_text_centered(
                &mut buf,
                w,
                h,
                &sbtn,
                (1.45 * s).max(1.0),
                0xFFE2E8F0,
                s_label,
            );
        }

        let _ = buf.present();
    }
}

impl ApplicationHandler<WorkerMsg> for SetupApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let mut attrs = WindowAttributes::default()
            .with_title(format!("{DISPLAY_NAME} Installer"))
            .with_inner_size(LogicalSize::new(WIN_W, WIN_H))
            .with_resizable(false);
        if let Ok(img) = image::load_from_memory(APP_ICON_PNG) {
            let rgba = img.to_rgba8();
            let (iw, ih) = rgba.dimensions();
            if let Ok(icon) = Icon::from_rgba(rgba.into_raw(), iw, ih) {
                attrs = attrs.with_window_icon(Some(icon));
            }
        }
        let win = Rc::new(event_loop.create_window(attrs).expect("create window"));
        let ctx = Context::new(win.clone()).expect("softbuffer context");
        let surf = Surface::new(&ctx, win.clone()).expect("softbuffer surface");
        self.window = Some(win);
        self.surface = Some(surf);
        if self.auto_uninstall {
            self.start_uninstall();
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: WorkerMsg) {
        match event {
            WorkerMsg::Progress(p, msg) => {
                self.progress = p;
                self.status = msg;
            }
            WorkerMsg::Log(line) => {
                self.push_log(line);
            }
            WorkerMsg::Finished(Ok(exe_path)) => {
                self.progress = 1.0;
                self.phase = Phase::Done;
                self.already_installed = true;
                self.installed_exe = Some(exe_path.clone());
                self.status = "INSTALL COMPLETE!".into();
                self.push_log(format!("INSTALLED: {}", exe_path.display()));
                if self.opts.launch_after {
                    let _ = launch_detached(&exe_path);
                    self.launched = true;
                }
            }
            WorkerMsg::Finished(Err(err)) => {
                self.phase = Phase::Failed;
                self.status = "INSTALL ERROR (SEE LOG)".into();
                self.push_log(err);
            }
            WorkerMsg::UninstallFinished(Ok(())) => {
                self.progress = 1.0;
                self.phase = Phase::Uninstalled;
                self.already_installed = false;
                self.installed_exe = None;
                self.status = "UNINSTALLED SUCCESSFULLY".into();
                self.push_log("ALL FILES AND SHORTCUTS REMOVED.".into());
            }
            WorkerMsg::UninstallFinished(Err(err)) => {
                self.phase = Phase::Failed;
                self.status = "UNINSTALL ERROR".into();
                self.push_log(err);
            }
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_pos = Some((position.x, position.y));
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let Some((cx, cy)) = self.cursor_pos else {
                    return;
                };
                let s = self
                    .window
                    .as_ref()
                    .map(|w| w.scale_factor().max(1.0) as f32)
                    .unwrap_or(1.0);
                if self.phase != Phase::Installing {
                    let boxes = self.checkbox_rects(s);
                    if self.phase == Phase::Ready || self.phase == Phase::Failed {
                        if boxes[0].contains(cx, cy) {
                            self.opts.desktop_shortcut = !self.opts.desktop_shortcut;
                        } else if boxes[1].contains(cx, cy) {
                            self.opts.auto_start = !self.opts.auto_start;
                        } else if boxes[2].contains(cx, cy) {
                            self.opts.install_ai = !self.opts.install_ai;
                        } else if boxes[3].contains(cx, cy) {
                            self.opts.setup_mcp = !self.opts.setup_mcp;
                        } else if boxes[4].contains(cx, cy) {
                            self.opts.launch_after = !self.opts.launch_after;
                        }
                    }
                    if self.primary_btn_rect(s).contains(cx, cy) {
                        match self.phase {
                            Phase::Ready | Phase::Failed => self.start_install(),
                            Phase::Done => {
                                if !self.launched {
                                    if let Some(exe) = &self.installed_exe {
                                        let _ = launch_detached(exe);
                                        self.launched = true;
                                    }
                                }
                                event_loop.exit();
                            }
                            Phase::Uninstalled => event_loop.exit(),
                            Phase::Installing => {}
                        }
                    } else if self.secondary_btn_rect(s).contains(cx, cy) {
                        if (self.phase == Phase::Ready || self.phase == Phase::Failed)
                            && self.already_installed
                        {
                            self.start_uninstall();
                        } else if self.phase == Phase::Done {
                            event_loop.exit();
                        }
                    }
                }
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => self.render(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        if now.duration_since(self.last_tick) >= Duration::from_millis(24) {
            self.last_tick = now;
            self.frame = self.frame.wrapping_add(1);
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(
            self.last_tick + Duration::from_millis(24),
        ));
    }
}

fn default_install_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Users\\Public"));
    base.join("Programs").join(APP_NAME)
}

async fn run_install(
    opts: InstallOpts,
    proxy: EventLoopProxy<WorkerMsg>,
) -> Result<PathBuf, String> {
    let install_dir = default_install_dir();
    emit(&proxy, 0.05, "STOPPING EXISTING INSTANCE...");
    let _ = hidden_cmd("taskkill", &["/F", "/IM", "minecraft-dog-pet.exe"]).await;

    emit(&proxy, 0.10, "EXTRACTING APPLICATION FILES...");
    tokio::fs::create_dir_all(&install_dir)
        .await
        .map_err(|e| format!("Failed creating {}: {e}", install_dir.display()))?;

    let exe_path = install_dir.join("minecraft-dog-pet.exe");
    tokio::fs::write(&exe_path, PET_EXE_BYTES)
        .await
        .map_err(|e| format!("Failed writing app exe: {e}"))?;
    tokio::fs::write(install_dir.join("Modelfile"), MODELFILE_BYTES)
        .await
        .map_err(|e| format!("Failed writing Modelfile: {e}"))?;
    tokio::fs::write(install_dir.join("SKILL.md"), SKILL_BYTES)
        .await
        .map_err(|e| format!("Failed writing SKILL.md: {e}"))?;
    tokio::fs::write(install_dir.join("README.md"), README_BYTES)
        .await
        .map_err(|e| format!("Failed writing README.md: {e}"))?;

    if let Ok(self_exe) = std::env::current_exe() {
        let uninstall_exe = install_dir.join("Uninstall-HuskyPet.exe");
        if self_exe != uninstall_exe {
            let _ = tokio::fs::copy(&self_exe, &uninstall_exe).await;
        }
    }
    log(&proxy, format!("EXTRACTED TO {}", install_dir.display()));

    // MCP configuration
    emit(&proxy, 0.18, "CONFIGURING PORTABLE MCP TOOLS...");
    write_portable_mcp_config(&install_dir, opts.setup_mcp, &proxy).await;

    if opts.install_ai {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(600))
            .build()
            .map_err(|e| format!("HTTP client error: {e}"))?;

        let ollama_exe = ensure_ollama(&http, &proxy).await?;
        ensure_ollama_serving(&http, &ollama_exe, &proxy).await?;

        let existing_models = list_ollama_models(&http).await;

        if !has_model(&existing_models, "qwen3.5:9b") {
            pull_ollama_model(&http, "qwen3.5:9b", 0.35, 0.72, &proxy).await?;
        } else {
            emit(&proxy, 0.72, "QWEN3.5:9B ALREADY INSTALLED");
            log(&proxy, "SKIPPED PULL: QWEN3.5:9B PRESENT");
        }

        if !has_model(&existing_models, "qwen2.5:3b") {
            pull_ollama_model(&http, "qwen2.5:3b", 0.72, 0.90, &proxy).await?;
        } else {
            emit(&proxy, 0.90, "QWEN2.5:3B ALREADY INSTALLED");
            log(&proxy, "SKIPPED PULL: QWEN2.5:3B PRESENT");
        }

        emit(&proxy, 0.92, "BUILDING TUNED HUSKY-BRAIN MODEL...");
        let mut create_cmd = Command::new(&ollama_exe);
        create_cmd
            .args(["create", "husky-brain", "-f", "Modelfile"])
            .current_dir(&install_dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            create_cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let out = create_cmd
            .output()
            .await
            .map_err(|e| format!("Failed creating husky-brain: {e}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(format!("ollama create husky-brain failed: {err}"));
        }
        log(&proxy, "TUNED HUSKY-BRAIN MODEL READY");

        // Optional human-grade Kokoro ONNX neural voice setup (non-fatal if Python is absent)
        ensure_kokoro_voice(&http, &proxy).await;
    }

    emit(&proxy, 0.96, "CREATING SHORTCUTS & UNINSTALLER...");
    create_windows_integration(&install_dir, &exe_path, &opts).await?;
    log(&proxy, "SHORTCUTS + SETTINGS UNINSTALL ENTRY CREATED");

    Ok(exe_path)
}

async fn write_portable_mcp_config(
    install_dir: &Path,
    enabled: bool,
    proxy: &EventLoopProxy<WorkerMsg>,
) {
    let mut node_pair = find_node_and_npx();
    if enabled && node_pair.is_none() {
        log(proxy, "NODE.JS NOT FOUND - TRYING WINGET INSTALL...");
        let _ = hidden_cmd(
            "winget",
            &[
                "install",
                "--id",
                "OpenJS.NodeJS.LTS",
                "-e",
                "--silent",
                "--accept-source-agreements",
                "--accept-package-agreements",
            ],
        )
        .await;
        node_pair = find_node_and_npx();
    }

    let (node_cmd, npx_js, disabled) = if let Some((n, npx)) = node_pair {
        log(proxy, format!("MCP NODE READY: {n}"));
        (n, npx, !enabled)
    } else {
        log(proxy, "MCP TOOLS DISABLED (INSTALL NODE.JS LTS TO ENABLE)");
        ("node".into(), "npx".into(), true)
    };

    let fs_args = if npx_js != "npx" {
        json!([
            npx_js,
            "--yes",
            "@modelcontextprotocol/server-filesystem",
            "%USERPROFILE%/Documents",
            "%USERPROFILE%/Desktop",
            "%USERPROFILE%/Downloads"
        ])
    } else {
        json!([])
    };

    let pw_args = if npx_js != "npx" {
        json!([
            npx_js,
            "--yes",
            "@playwright/mcp@latest",
            "--browser=msedge"
        ])
    } else {
        json!([])
    };

    let cfg = json!({
        "mcpServers": {
            "filesystem": {
                "command": node_cmd,
                "args": fs_args,
                "disabled": disabled
            },
            "playwright": {
                "command": node_cmd,
                "args": pw_args,
                "disabled": disabled
            }
        }
    });
    let text = serde_json::to_string_pretty(&cfg).unwrap_or_default();
    let _ = tokio::fs::write(install_dir.join("mcp-servers.json"), text).await;
}

fn find_node_and_npx() -> Option<(String, String)> {
    let mut candidates = Vec::new();
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        candidates.push(PathBuf::from(pf).join("nodejs"));
    }
    if let Some(la) = std::env::var_os("LOCALAPPDATA") {
        candidates.push(PathBuf::from(la).join("Programs").join("nodejs"));
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            if dir.join("node.exe").exists() {
                candidates.push(dir);
            }
        }
    }
    for dir in candidates {
        let node = dir.join("node.exe");
        let npx = dir.join("node_modules\\npm\\bin\\npx-cli.js");
        if node.exists() && npx.exists() {
            return Some((
                node.to_string_lossy().replace('\\', "/"),
                npx.to_string_lossy().replace('\\', "/"),
            ));
        }
    }
    None
}

async fn ensure_ollama(
    http: &reqwest::Client,
    proxy: &EventLoopProxy<WorkerMsg>,
) -> Result<PathBuf, String> {
    if let Some(existing) = find_ollama_exe() {
        emit(proxy, 0.24, "OLLAMA FOUND ON SYSTEM");
        log(proxy, format!("OLLAMA: {}", existing.display()));
        return Ok(existing);
    }

    emit(proxy, 0.22, "DOWNLOADING OLLAMA INSTALLER...");
    log(
        proxy,
        "FETCHING HTTPS://OLLAMA.COM/DOWNLOAD/OLLAMASETUP.EXE",
    );
    let installer_path = std::env::temp_dir().join("OllamaSetup.exe");
    let mut resp = http
        .get("https://ollama.com/download/OllamaSetup.exe")
        .send()
        .await
        .map_err(|e| format!("Failed downloading OllamaSetup.exe: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Ollama download failed with status {}",
            resp.status()
        ));
    }
    let total = resp.content_length().unwrap_or(0);
    let mut downloaded: u64 = 0;
    let mut file = tokio::fs::File::create(&installer_path)
        .await
        .map_err(|e| format!("Couldn't create temp OllamaSetup.exe: {e}"))?;
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Error reading Ollama installer stream: {e}"))?
    {
        file.write_all(&chunk)
            .await
            .map_err(|e| format!("Error writing OllamaSetup.exe: {e}"))?;
        downloaded += chunk.len() as u64;
        if total > 0 {
            let frac = (downloaded as f32 / total as f32).clamp(0.0, 1.0);
            emit(
                proxy,
                0.22 + frac * 0.08,
                &format!(
                    "DOWNLOADING OLLAMA ({:.0} MB / {:.0} MB)...",
                    downloaded as f64 / 1_048_576.0,
                    total as f64 / 1_048_576.0
                ),
            );
        }
    }
    file.flush().await.ok();
    drop(file);

    emit(proxy, 0.31, "INSTALLING OLLAMA SILENTLY...");
    log(proxy, "RUNNING OLLAMASETUP.EXE /VERYSILENT");
    let mut cmd = Command::new(&installer_path);
    cmd.args(["/VERYSILENT", "/NORESTART"]);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let status = cmd
        .status()
        .await
        .map_err(|e| format!("Failed running OllamaSetup.exe: {e}"))?;
    let _ = tokio::fs::remove_file(&installer_path).await;
    if !status.success() {
        return Err(format!("OllamaSetup exited with {status}"));
    }

    find_ollama_exe().ok_or_else(|| {
        "Ollama installed, but ollama.exe wasn't found in %LOCALAPPDATA%\\Programs\\Ollama.".into()
    })
}

async fn ensure_kokoro_voice(http: &reqwest::Client, proxy: &EventLoopProxy<WorkerMsg>) {
    let has_py = hidden_cmd("python", &["--version"]).await.is_ok();
    if !has_py {
        return;
    }
    emit(proxy, 0.94, "SETTING UP NATURAL KOKORO VOICE...");
    let _ = hidden_cmd(
        "python",
        &[
            "-m",
            "pip",
            "install",
            "--user",
            "--quiet",
            "kokoro-onnx",
            "soundfile",
        ],
    )
    .await;
    let voice_dir = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Users\\Public"))
        .join("HuskyVoice");
    let _ = tokio::fs::create_dir_all(&voice_dir).await;
    for (fname, url) in [
        (
            "kokoro-v1.0.int8.onnx",
            "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/kokoro-v1.0.int8.onnx",
        ),
        (
            "voices-v1.0.bin",
            "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/voices-v1.0.bin",
        ),
    ] {
        let dest = voice_dir.join(fname);
        if dest.exists() {
            continue;
        }
        if let Ok(resp) = http.get(url).send().await {
            if resp.status().is_success() {
                if let Ok(bytes) = resp.bytes().await {
                    let _ = tokio::fs::write(&dest, &bytes).await;
                }
            }
        }
    }
    log(proxy, "NATURAL VOICE READY (KOKORO ONNX)");
}

fn find_ollama_exe() -> Option<PathBuf> {
    if let Some(la) = std::env::var_os("LOCALAPPDATA") {
        let p = PathBuf::from(la).join("Programs\\Ollama\\ollama.exe");
        if p.exists() {
            return Some(p);
        }
    }
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        let p = PathBuf::from(pf).join("Ollama\\ollama.exe");
        if p.exists() {
            return Some(p);
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let p = dir.join("ollama.exe");
            if p.exists() {
                return Some(p);
            }
        }
    }
    None
}

async fn ensure_ollama_serving(
    http: &reqwest::Client,
    ollama_exe: &Path,
    proxy: &EventLoopProxy<WorkerMsg>,
) -> Result<(), String> {
    if http
        .get("http://localhost:11434/api/tags")
        .send()
        .await
        .is_ok()
    {
        return Ok(());
    }
    emit(proxy, 0.33, "STARTING OLLAMA SERVICE...");
    log(proxy, "LAUNCHING OLLAMA SERVE");
    let mut cmd = Command::new(ollama_exe);
    cmd.arg("serve")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }
    let _ = cmd
        .spawn()
        .map_err(|e| format!("Failed starting ollama serve: {e}"))?;

    for _ in 0..30 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if http
            .get("http://localhost:11434/api/tags")
            .send()
            .await
            .is_ok()
        {
            return Ok(());
        }
    }
    Err("Ollama did not start listening on http://localhost:11434".into())
}

async fn list_ollama_models(http: &reqwest::Client) -> Vec<String> {
    let Ok(resp) = http.get("http://localhost:11434/api/tags").send().await else {
        return Vec::new();
    };
    let Ok(val) = resp.json::<Value>().await else {
        return Vec::new();
    };
    val.get("models")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m.get("name").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn has_model(models: &[String], target: &str) -> bool {
    models
        .iter()
        .any(|m| m == target || m.strip_suffix(":latest") == Some(target))
}

async fn pull_ollama_model(
    http: &reqwest::Client,
    model: &str,
    p_start: f32,
    p_end: f32,
    proxy: &EventLoopProxy<WorkerMsg>,
) -> Result<(), String> {
    emit(proxy, p_start, &format!("PULLING {model}..."));
    log(proxy, format!("DOWNLOADING MODEL {model} FROM OLLAMA"));
    let mut resp = http
        .post("http://localhost:11434/api/pull")
        .json(&json!({ "name": model, "stream": true }))
        .send()
        .await
        .map_err(|e| format!("Failed pulling {model}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Pull {model} failed: HTTP {}", resp.status()));
    }

    let mut line_buf = String::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Stream error pulling {model}: {e}"))?
    {
        line_buf.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(idx) = line_buf.find('\n') {
            let line = line_buf[..idx].trim().to_string();
            line_buf.drain(..=idx);
            if line.is_empty() {
                continue;
            }
            if let Ok(val) = serde_json::from_str::<Value>(&line) {
                if let Some(err) = val.get("error").and_then(Value::as_str) {
                    return Err(format!("Ollama pull error ({model}): {err}"));
                }
                let st = val
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("pulling");
                let comp = val.get("completed").and_then(Value::as_u64).unwrap_or(0);
                let tot = val.get("total").and_then(Value::as_u64).unwrap_or(0);
                if tot > 0 {
                    let frac = (comp as f32 / tot as f32).clamp(0.0, 1.0);
                    let p = p_start + frac * (p_end - p_start);
                    emit(
                        proxy,
                        p,
                        &format!(
                            "PULLING {} ({:.0}% - {:.2} / {:.2} GB)",
                            model.to_ascii_uppercase(),
                            frac * 100.0,
                            comp as f64 / 1_073_741_824.0,
                            tot as f64 / 1_073_741_824.0
                        ),
                    );
                } else {
                    emit(
                        proxy,
                        p_start,
                        &format!(
                            "{}: {}",
                            model.to_ascii_uppercase(),
                            st.to_ascii_uppercase()
                        ),
                    );
                }
            }
        }
    }
    log(proxy, format!("MODEL READY: {model}"));
    Ok(())
}

async fn create_windows_integration(
    install_dir: &Path,
    exe_path: &Path,
    opts: &InstallOpts,
) -> Result<(), String> {
    let start_menu = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Users\\Public"))
        .join("Microsoft\\Windows\\Start Menu\\Programs\\Husky Desktop Pet.lnk");
    make_shortcut(&start_menu, exe_path, install_dir).await?;

    if opts.desktop_shortcut {
        let desktop = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("C:\\Users\\Public"))
            .join("Desktop\\Husky Desktop Pet.lnk");
        make_shortcut(&desktop, exe_path, install_dir).await?;
    }

    let uninst = install_dir.join("Uninstall-HuskyPet.exe");
    let uninst_cmd = format!("\"{}\" --uninstall", uninst.display());
    let uninst_key =
        "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\HuskyDesktopPet";
    let _ = hidden_cmd(
        "reg",
        &[
            "add",
            uninst_key,
            "/v",
            "DisplayName",
            "/d",
            DISPLAY_NAME,
            "/f",
        ],
    )
    .await;
    let _ = hidden_cmd(
        "reg",
        &[
            "add",
            uninst_key,
            "/v",
            "DisplayVersion",
            "/d",
            APP_VERSION,
            "/f",
        ],
    )
    .await;
    let _ = hidden_cmd(
        "reg",
        &[
            "add",
            uninst_key,
            "/v",
            "Publisher",
            "/d",
            "HuskyDesktopPet",
            "/f",
        ],
    )
    .await;
    let _ = hidden_cmd(
        "reg",
        &[
            "add",
            uninst_key,
            "/v",
            "UninstallString",
            "/d",
            &uninst_cmd,
            "/f",
        ],
    )
    .await;
    let _ = hidden_cmd(
        "reg",
        &[
            "add",
            uninst_key,
            "/v",
            "InstallLocation",
            "/d",
            &install_dir.to_string_lossy(),
            "/f",
        ],
    )
    .await;
    let _ = hidden_cmd(
        "reg",
        &[
            "add",
            uninst_key,
            "/v",
            "DisplayIcon",
            "/d",
            &exe_path.to_string_lossy(),
            "/f",
        ],
    )
    .await;
    let _ = hidden_cmd(
        "reg",
        &[
            "add",
            uninst_key,
            "/v",
            "NoModify",
            "/t",
            "REG_DWORD",
            "/d",
            "1",
            "/f",
        ],
    )
    .await;
    let _ = hidden_cmd(
        "reg",
        &[
            "add",
            uninst_key,
            "/v",
            "NoRepair",
            "/t",
            "REG_DWORD",
            "/d",
            "1",
            "/f",
        ],
    )
    .await;

    let run_key = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    if opts.auto_start {
        let val = format!("\"{}\"", exe_path.display());
        let _ = hidden_cmd("reg", &["add", run_key, "/v", APP_NAME, "/d", &val, "/f"]).await;
    } else {
        let _ = hidden_cmd("reg", &["delete", run_key, "/v", APP_NAME, "/f"]).await;
    }
    Ok(())
}

async fn make_shortcut(lnk: &Path, target: &Path, workdir: &Path) -> Result<(), String> {
    let ps = format!(
        "$ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut('{}'); $s.TargetPath = '{}'; $s.WorkingDirectory = '{}'; $s.Description = '{}'; $s.Save()",
        lnk.to_string_lossy().replace('\'', "''"),
        target.to_string_lossy().replace('\'', "''"),
        workdir.to_string_lossy().replace('\'', "''"),
        DISPLAY_NAME
    );
    hidden_cmd(
        "powershell",
        &["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps],
    )
    .await?;
    Ok(())
}

fn run_uninstall(proxy: &EventLoopProxy<WorkerMsg>) -> Result<(), String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(async {
        let _ = hidden_cmd("taskkill", &["/F", "/IM", "minecraft-dog-pet.exe"]).await;
        let run_key = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run";
        let _ = hidden_cmd("reg", &["delete", run_key, "/v", APP_NAME, "/f"]).await;
        let uninst_key =
            "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\HuskyDesktopPet";
        let _ = hidden_cmd("reg", &["delete", uninst_key, "/f"]).await;

        if let Some(ad) = std::env::var_os("APPDATA") {
            let sm = PathBuf::from(ad)
                .join("Microsoft\\Windows\\Start Menu\\Programs\\Husky Desktop Pet.lnk");
            let _ = tokio::fs::remove_file(sm).await;
        }
        if let Some(up) = std::env::var_os("USERPROFILE") {
            let dk = PathBuf::from(up).join("Desktop\\Husky Desktop Pet.lnk");
            let _ = tokio::fs::remove_file(dk).await;
        }

        let dir = default_install_dir();
        if dir.exists() {
            for f in [
                "minecraft-dog-pet.exe",
                "Modelfile",
                "SKILL.md",
                "README.md",
                "mcp-servers.json",
            ] {
                let _ = tokio::fs::remove_file(dir.join(f)).await;
            }
            let _ = tokio::fs::remove_dir(&dir).await;
        }
        let _ = proxy;
        Ok(())
    })
}

async fn hidden_cmd(prog: &str, args: &[&str]) -> Result<(), String> {
    let mut cmd = Command::new(prog);
    cmd.args(args).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.status().await.map(|_| ()).map_err(|e| e.to_string())
}

fn launch_detached(exe: &Path) -> std::io::Result<()> {
    let mut kill = std::process::Command::new("taskkill");
    kill.args(["/F", "/IM", "minecraft-dog-pet.exe"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        kill.creation_flags(0x0800_0000);
    }
    let _ = kill.status();

    let mut cmd = std::process::Command::new(exe);
    if let Some(parent) = exe.parent() {
        cmd.current_dir(parent);
    }
    cmd.spawn().map(|_| ())
}

fn emit(proxy: &EventLoopProxy<WorkerMsg>, p: f32, msg: &str) {
    let _ = proxy.send_event(WorkerMsg::Progress(p, msg.to_string()));
}

fn log(proxy: &EventLoopProxy<WorkerMsg>, msg: impl Into<String>) {
    let _ = proxy.send_event(WorkerMsg::Log(msg.into()));
}

fn fill_rect(buf: &mut [u32], bw: usize, bh: usize, x: i32, y: i32, w: i32, h: i32, col: u32) {
    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x + w).min(bw as i32);
    let y1 = (y + h).min(bh as i32);
    for py in y0..y1 {
        let row = py as usize * bw;
        for px in x0..x1 {
            buf[row + px as usize] = col;
        }
    }
}

fn stroke_rect(buf: &mut [u32], bw: usize, bh: usize, x: i32, y: i32, w: i32, h: i32, col: u32) {
    fill_rect(buf, bw, bh, x, y, w, 1, col);
    fill_rect(buf, bw, bh, x, y + h - 1, w, 1, col);
    fill_rect(buf, bw, bh, x, y, 1, h, col);
    fill_rect(buf, bw, bh, x + w - 1, y, 1, h, col);
}

fn blit_sprite(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    sprite: &SpriteSheet,
    frame_idx: usize,
    x0: i32,
    y0: i32,
    dst_size: i32,
) {
    let src_x0 = frame_idx * sprite.h;
    for dy in 0..dst_size {
        let py = y0 + dy;
        if py < 0 || py >= bh as i32 {
            continue;
        }
        let sy = (dy as usize * sprite.h) / dst_size.max(1) as usize;
        for dx in 0..dst_size {
            let px = x0 + dx;
            if px < 0 || px >= bw as i32 {
                continue;
            }
            let sx = src_x0 + (dx as usize * sprite.h) / dst_size.max(1) as usize;
            let src = sprite.pixels[sy * sprite.w + sx];
            let a = (src >> 24) & 0xFF;
            if a == 0 {
                continue;
            }
            let dst = buf[py as usize * bw + px as usize];
            if a == 255 {
                buf[py as usize * bw + px as usize] = src;
            } else {
                let ia = 255 - a;
                let r = ((src >> 16) & 0xFF) + (((dst >> 16) & 0xFF) * ia) / 255;
                let g = ((src >> 8) & 0xFF) + (((dst >> 8) & 0xFF) * ia) / 255;
                let b = (src & 0xFF) + ((dst & 0xFF) * ia) / 255;
                buf[py as usize * bw + px as usize] =
                    0xFF00_0000 | (r.min(255) << 16) | (g.min(255) << 8) | b.min(255);
            }
        }
    }
}

fn fit_text_for_width(text: &str, max_px: i32, scale: f32) -> String {
    let sc = scale.round().max(1.0) as i32;
    let adv = (font::GLYPH_W as i32 + 1) * sc;
    let max_chars = ((max_px.max(adv)) / adv.max(1)) as usize;
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars || max_chars < 6 {
        return text.to_string();
    }
    let keep_head = (max_chars - 3) / 2;
    let keep_tail = max_chars - 3 - keep_head;
    let head: String = chars[..keep_head].iter().collect();
    let tail: String = chars[chars.len() - keep_tail..].iter().collect();
    format!("{head}...{tail}")
}

fn draw_text_centered(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    rect: &Rect,
    scale: f32,
    col: u32,
    text: &str,
) {
    let sc = scale.round().max(1.0) as i32;
    let adv = (font::GLYPH_W as i32 + 1) * sc;
    let count = text.chars().count() as i32;
    let tw = (count * adv - sc).max(0);
    let th = font::GLYPH_H as i32 * sc;
    let tx = rect.x + (rect.w - tw) / 2;
    let ty = rect.y + (rect.h - th) / 2;
    draw_text_bounded(buf, bw, bh, tx, ty, scale, col, text, rect.x + rect.w - 4);
}

fn draw_text_bounded(
    buf: &mut [u32],
    bw: usize,
    bh: usize,
    x: i32,
    y: i32,
    scale: f32,
    col: u32,
    text: &str,
    max_right_x: i32,
) {
    let sc = scale.round().max(1.0) as i32;
    let adv = (font::GLYPH_W as i32 + 1) * sc;
    let glyph_w = font::GLYPH_W as i32 * sc;
    let limit = max_right_x.min(bw as i32 - 4);
    let mut cx = x;
    for ch in text.chars() {
        if cx + glyph_w > limit {
            break;
        }
        let rows = font::glyph(ch);
        for (ry, bits) in rows.iter().enumerate() {
            for rx in 0..font::GLYPH_W {
                if (bits >> (4 - rx)) & 1 == 1 {
                    fill_rect(
                        buf,
                        bw,
                        bh,
                        cx + rx as i32 * sc,
                        y + ry as i32 * sc,
                        sc,
                        sc,
                        col,
                    );
                }
            }
        }
        cx += adv;
    }
}

fn main() {
    let auto_uninstall = std::env::args().any(|a| a.eq_ignore_ascii_case("--uninstall"));
    let event_loop = EventLoop::<WorkerMsg>::with_user_event()
        .build()
        .expect("event loop");
    let proxy = event_loop.create_proxy();
    let mut app = SetupApp::new(proxy, auto_uninstall);
    event_loop.run_app(&mut app).expect("run setup");
}
