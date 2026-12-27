#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod audio;
mod desktop;
mod dog;
mod font;
mod husky2d;
mod llm;
mod mcp;
mod pet;
mod voice;

use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};

use softbuffer::{Context, Surface};
use tokio::sync::mpsc;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowAttributes, WindowId, WindowLevel};

use crate::actions::PetEffect;
use crate::audio::BarkPlayer;
use crate::llm::OllamaClient;
use crate::pet::{DogStyle, PetRenderer, PetState, ToyKind};
use crate::voice::{JarvisVoice, WakeEvent, WakeListener};

const WIN_W: u32 = 560;
const WIN_H: u32 = 520;

#[derive(Debug)]
enum LlmRequest {
    Chat {
        gen: u64,
        text: String,
        image_b64: Option<String>,
        desktop_ctx: Option<String>,
        auto_screen_read: bool,
    },
    ClearHistory,
    AutoDecide {
        rooms: String,
        recent: String,
        state: String,
        awake_secs: u64,
        work_mins: u64,
    },
}

#[derive(Debug)]
enum UserEvent {
    LlmSentence(u64, String),
    LlmReply(u64, Result<(String, Vec<PetEffect>, bool), String>),
    AutoDecision(Result<Vec<PetEffect>, String>),
    Wake(WakeEvent),
}

struct App {
    window: Option<Rc<Window>>,
    surface: Option<Surface<Rc<Window>, Rc<Window>>>,
    pet: PetRenderer,
    bark: BarkPlayer,
    voice: JarvisVoice,
    wake: WakeListener,
    wake_enabled: bool,
    voice_listening: bool,
    last_tts_speaking: bool,
    timers: Vec<(Instant, String)>,
    chat_gen: u64,
    prompt_tx: mpsc::UnboundedSender<LlmRequest>,
    cursor_pos: Option<PhysicalPosition<f64>>,
    press_pos: Option<PhysicalPosition<f64>>,
    left_down: bool,
    modifiers: ModifiersState,
    last_region_state: (bool, bool, bool),
    cursor_over_pet: bool,
    hover_frames: u32,
    follow_cursor: bool,
    win_pos_f: Option<(f64, f64)>,
    last_tick: Instant,
    speech_until: Option<Instant>,
    bark_until: Option<Instant>,
    play_until: Option<Instant>,
    roam_dx: f64,
    roam_dy: f64,
    roam_until: Option<Instant>,
    jump_vel_y: f64,
    jump_offset_y: f64,
    jump_start: Option<(f64, f64)>,
    jump_target: Option<(f64, f64)>,
    jump_progress: f64,
    jump_then_state: Option<PetState>,
    perched_window: Option<(isize, i32, i32)>,
    last_drag_at: Option<Instant>,
    auto_llm_inflight: bool,
    next_llm_at: Instant,
    session_start: Instant,
    awake_since: Instant,
    recent_actions: Vec<String>,
    rng: u64,
    next_quirk_at: Instant,
}

impl App {
    fn new(prompt_tx: mpsc::UnboundedSender<LlmRequest>, proxy: EventLoopProxy<UserEvent>) -> Self {
        let wake_proxy = proxy.clone();
        let wake = WakeListener::start(move |ev| {
            let _ = wake_proxy.send_event(UserEvent::Wake(ev));
        });
        let mut pet = PetRenderer::new();
        let brain = actions::load_brain_config();
        pet.use_free_api = brain.use_free_api;
        pet.free_api_status = format_api_status(&brain.api_key);
        Self {
            window: None,
            surface: None,
            pet,
            bark: BarkPlayer::new(),
            voice: JarvisVoice::new(),
            wake,
            wake_enabled: true,
            voice_listening: false,
            last_tts_speaking: false,
            timers: Vec::new(),
            chat_gen: 0,
            prompt_tx,
            cursor_pos: None,
            press_pos: None,
            left_down: false,
            modifiers: ModifiersState::empty(),
            last_region_state: (false, true, false),
            cursor_over_pet: false,
            hover_frames: 0,
            follow_cursor: false,
            win_pos_f: None,
            last_tick: Instant::now(),
            speech_until: Some(Instant::now() + Duration::from_secs(6)),
            bark_until: None,
            play_until: None,
            roam_dx: 0.0,
            roam_dy: 0.0,
            roam_until: None,
            jump_vel_y: 0.0,
            jump_offset_y: 0.0,
            jump_start: None,
            jump_target: None,
            jump_progress: 0.0,
            jump_then_state: None,
            perched_window: None,
            last_drag_at: None,
            auto_llm_inflight: false,
            next_llm_at: Instant::now() + Duration::from_secs(4),
            session_start: Instant::now(),
            awake_since: Instant::now(),
            recent_actions: Vec::new(),
            rng: 0x9E37_79B9_7F4A_7C15
                ^ std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(12345),
            next_quirk_at: Instant::now() + Duration::from_millis(1500),
        }
    }

    fn rand_u64(&mut self) -> u64 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        x
    }

    fn rand_f64(&mut self) -> f64 {
        (self.rand_u64() >> 11) as f64 / ((1u64 << 53) as f64)
    }

    fn start_jump(&mut self) {
        if self.jump_target.is_some() || self.jump_offset_y.abs() >= 1.0 || self.jump_vel_y != 0.0 {
            return;
        }
        if let Some(w) = self.window.clone() {
            if let Ok(win_pos) = w.outer_position() {
                let mon = w.current_monitor();
                let scale = mon
                    .as_ref()
                    .map(|m| m.scale_factor())
                    .unwrap_or_else(|| w.scale_factor());
                let (cur_x, cur_y) = (win_pos.x as f64, win_pos.y as f64);
                let mut dir = if self.pet.facing_right { 1.0 } else { -1.0 };
                let dist = (220.0 + self.rand_f64() * 140.0) * scale;
                let mut tx = cur_x + dir * dist;
                let mut ty = cur_y;
                let check_cy = cur_y + (WIN_H as f64 * 0.5) * scale;
                let target_mon = self
                    .monitor_for_point(tx + (WIN_W as f64 * 0.5) * scale, check_cy)
                    .filter(|m| {
                        let mp = m.position();
                        let ms = m.size();
                        let mscale = m.scale_factor();
                        let min_x = mp.x as f64;
                        let max_x = (mp.x + ms.width as i32) as f64 - (WIN_W as f64 * mscale);
                        tx >= min_x && tx <= max_x.max(min_x)
                    });
                if let Some(m) = target_mon {
                    let mscale = m.scale_factor();
                    let mpos = m.position();
                    let msize = m.size();
                    let min_x = mpos.x as f64;
                    let max_x = (mpos.x + msize.width as i32) as f64 - (WIN_W as f64 * mscale);
                    tx = tx.clamp(min_x, max_x.max(min_x));
                    let max_y = (mpos.y + msize.height as i32) as f64
                        - (WIN_H as f64 - 26.5) * mscale
                        - 4.0 * mscale;
                    if (max_y - cur_y).abs() < 80.0 * mscale
                        || mon.as_ref().map(|c| c.position()) != Some(mpos)
                    {
                        ty = max_y;
                    }
                } else if let Some(m) = mon {
                    let mpos = m.position();
                    let msize = m.size();
                    let min_x = mpos.x as f64;
                    let max_x = (mpos.x + msize.width as i32) as f64 - (WIN_W as f64 * scale);
                    dir = -dir;
                    tx = (cur_x + dir * dist).clamp(min_x, max_x.max(min_x));
                    let max_y = (mpos.y + msize.height as i32) as f64
                        - (WIN_H as f64 - 26.5) * scale
                        - 4.0 * scale;
                    if (max_y - cur_y).abs() < 80.0 * scale {
                        ty = max_y;
                    }
                }
                self.perched_window = None;
                self.roam_dx = 0.0;
                self.roam_dy = 0.0;
                self.roam_until = None;
                self.jump_vel_y = 0.0;
                self.jump_offset_y = 0.0;
                self.jump_start = Some((cur_x, cur_y));
                self.jump_target = Some((tx, ty));
                self.jump_progress = 0.0;
                self.jump_then_state = Some(PetState::Idle);
                self.pet.facing_right = dir >= 0.0;
                self.pet.frame = 0;
                self.pet.state = PetState::Jumping;
                self.pet.toy = ToyKind::None;
                self.play_until = None;
                self.bark.play_yip();
                return;
            }
        }
        let scale = self
            .window
            .as_ref()
            .map(|w| w.scale_factor())
            .unwrap_or(1.0);
        self.jump_vel_y = -680.0 * scale;
        self.jump_offset_y = -0.1;
        self.pet.frame = 0;
        self.pet.state = PetState::Jumping;
        self.pet.toy = ToyKind::None;
        self.play_until = None;
        self.bark.play_yip();
        if let Some(w) = self.window.clone() {
            if let Ok(win_pos) = w.outer_position() {
                let mon = w.current_monitor();
                let scale = mon
                    .as_ref()
                    .map(|m| m.scale_factor())
                    .unwrap_or_else(|| w.scale_factor());
                let (cur_x, cur_y) = (win_pos.x as f64, win_pos.y as f64);
                let mut dir = if self.pet.facing_right { 1.0 } else { -1.0 };
                let dist = (220.0 + self.rand_f64() * 140.0) * scale;
                let mut tx = cur_x + dir * dist;
                let mut ty = cur_y;
                let check_cy = cur_y + (WIN_H as f64 * 0.5) * scale;
                let target_mon = self
                    .monitor_for_point(tx + (WIN_W as f64 * 0.5) * scale, check_cy)
                    .filter(|m| {
                        let mp = m.position();
                        let ms = m.size();
                        let mscale = m.scale_factor();
                        let min_x = mp.x as f64;
                        let max_x = (mp.x + ms.width as i32) as f64 - (WIN_W as f64 * mscale);
                        tx >= min_x && tx <= max_x.max(min_x)
                    });
                if let Some(m) = target_mon {
                    let mscale = m.scale_factor();
                    let mpos = m.position();
                    let msize = m.size();
                    let min_x = mpos.x as f64;
                    let max_x = (mpos.x + msize.width as i32) as f64 - (WIN_W as f64 * mscale);
                    tx = tx.clamp(min_x, max_x.max(min_x));
                    let max_y = (mpos.y + msize.height as i32) as f64
                        - (WIN_H as f64 - 26.5) * mscale
                        - 4.0 * mscale;
                    if (max_y - cur_y).abs() < 80.0 * mscale
                        || mon.as_ref().map(|c| c.position()) != Some(mpos)
                    {
                        ty = max_y;
                    }
                } else if let Some(m) = mon {
                    let mpos = m.position();
                    let msize = m.size();
                    let min_x = mpos.x as f64;
                    let max_x = (mpos.x + msize.width as i32) as f64 - (WIN_W as f64 * scale);
                    dir = -dir;
                    tx = (cur_x + dir * dist).clamp(min_x, max_x.max(min_x));
                    let max_y = (mpos.y + msize.height as i32) as f64
                        - (WIN_H as f64 - 26.5) * scale
                        - 4.0 * scale;
                    if (max_y - cur_y).abs() < 80.0 * scale {
                        ty = max_y;
                    }
                }
                self.perched_window = None;
                self.roam_dx = 0.0;
                self.roam_dy = 0.0;
                self.roam_until = None;
                self.jump_vel_y = 0.0;
                self.jump_offset_y = 0.0;
                self.jump_start = Some((cur_x, cur_y));
                self.jump_target = Some((tx, ty));
                self.jump_progress = 0.0;
                self.jump_then_state = Some(PetState::Idle);
                self.pet.facing_right = dir >= 0.0;
                self.pet.frame = 0;
                self.pet.state = PetState::Jumping;
                self.pet.toy = ToyKind::None;
                self.play_until = None;
                self.bark.play_yip();
                return;
            }
        }
        let scale = self
            .window
            .as_ref()
            .map(|w| w.scale_factor())
            .unwrap_or(1.0);
        self.jump_vel_y = -680.0 * scale;
        self.jump_offset_y = -0.1;
        self.pet.frame = 0;
        self.pet.state = PetState::Jumping;
        self.pet.toy = ToyKind::None;
        self.play_until = None;
        self.bark.play_yip();
    }

    fn self_hwnd(&self) -> isize {
        if let Some(w) = &self.window {
            if let Ok(h) = w.window_handle() {
                if let RawWindowHandle::Win32(win32) = h.as_raw() {
                    return win32.hwnd.get();
                }
            }
        }
        0
    }

    fn monitor_for_point(&self, px: f64, py: f64) -> Option<winit::monitor::MonitorHandle> {
        let w = self.window.as_ref()?;
        for mon in w.available_monitors() {
            let p = mon.position();
            let s = mon.size();
            let x0 = p.x as f64;
            let y0 = p.y as f64;
            let x1 = x0 + s.width as f64;
            let y1 = y0 + s.height as f64;
            if px >= x0 && px < x1 && py >= y0 && py < y1 {
                return Some(mon);
            }
        }
        w.current_monitor()
    }

    fn window_has_headroom(&self, win: &desktop::AppWindow) -> bool {
        let cx = (win.left + win.right) as f64 * 0.5;
        let cy = (win.top + 60).max(win.bottom_approx().min(win.top + 120)) as f64;
        if let Some(mon) = self.monitor_for_point(cx, cy) {
            let min_y = mon.position().y + (105.0 * mon.scale_factor()) as i32;
            win.top >= min_y
        } else {
            win.top >= 105
        }
    }

    fn can_auto_sleep(&self) -> bool {
        self.awake_since.elapsed().as_secs() >= 90
            && !self.recent_actions.iter().any(|r| r == "Sleeping")
    }

    fn jump_to_app(&mut self, query: &str, then_state: Option<PetState>, from_user: bool) -> bool {
        let Some(w) = self.window.clone() else {
            return false;
        };
        let Ok(win_pos) = w.outer_position() else {
            return false;
        };
        let scale = w.scale_factor();
        let (cur_x, cur_y) = (win_pos.x as f64, win_pos.y as f64);
        let cur_cx = cur_x + (WIN_W as f64 * 0.5) * scale;
        let cur_paw_y = cur_y + (WIN_H as f64 - 26.5) * scale;

        let windows = desktop::list_open_windows(self.self_hwnd());
        let current_perch_hwnd = self.perched_window.map(|(h, _, _)| h);

        // Only consider real non-maximized windows with visible top-edge headroom
        let jumpable: Vec<_> = windows
            .iter()
            .filter(|win| self.window_has_headroom(win))
            .filter(|win| {
                if current_perch_hwnd == Some(win.hwnd) {
                    return false;
                }
                let wcx = (win.left + win.right) as f64 * 0.5;
                (wcx - cur_cx).abs() > 180.0 * scale
                    || (win.top as f64 - cur_paw_y).abs() > 75.0 * scale
            })
            .cloned()
            .collect();

        let cur_mon_pos = w.current_monitor().map(|m| m.position());
        let recently_dragged = self
            .last_drag_at
            .map(|t| t.elapsed().as_secs() < 45)
            .unwrap_or(false);

        let q = query.trim().to_ascii_lowercase();
        let picked = if q.is_empty() || q == "other" || q == "another" || q == "random" {
            let same_mon: Vec<_> = jumpable
                .iter()
                .filter(|win| {
                    let cx = (win.left + win.right) as f64 * 0.5;
                    let cy = (win.top + 60) as f64;
                    self.monitor_for_point(cx, cy).map(|m| m.position()) == cur_mon_pos
                })
                .cloned()
                .collect();
            let other_mon: Vec<_> = jumpable
                .iter()
                .filter(|win| {
                    let cx = (win.left + win.right) as f64 * 0.5;
                    let cy = (win.top + 60) as f64;
                    self.monitor_for_point(cx, cy).map(|m| m.position()) != cur_mon_pos
                })
                .cloned()
                .collect();

            // Stay on the current display for 60s after being dragged there; otherwise jump both within & across displays
            let active_pool = if !from_user && recently_dragged {
                if same_mon.is_empty() {
                    return false;
                }
                same_mon
            } else if !same_mon.is_empty() && !other_mon.is_empty() {
                if (self.rand_u64() % 10) < 4 {
                    other_mon
                } else {
                    same_mon
                }
            } else if !same_mon.is_empty() {
                same_mon
            } else {
                other_mon
            };

            if active_pool.is_empty() {
                return false;
            }
            let far: Vec<_> = active_pool
                .iter()
                .filter(|win| {
                    let wcx = (win.left + win.right) as f64 * 0.5;
                    (wcx - cur_cx).abs() > 260.0 * scale
                        || (win.top as f64 - cur_paw_y).abs() > 110.0 * scale
                })
                .collect();
            if !far.is_empty() {
                (*far[(self.rand_u64() as usize) % far.len()]).clone()
            } else {
                active_pool[(self.rand_u64() as usize) % active_pool.len()].clone()
            }
        } else if let Some(win) = jumpable
            .iter()
            .find(|win| win.title.to_ascii_lowercase().contains(&q))
        {
            win.clone()
        } else if from_user {
            if let Some(win) = windows
                .iter()
                .find(|win| win.title.to_ascii_lowercase().contains(&q))
            {
                win.clone()
            } else if !jumpable.is_empty() {
                jumpable[(self.rand_u64() as usize) % jumpable.len()].clone()
            } else {
                return false;
            }
        } else {
            return false;
        };

        // Pick the visible horizontal spot on `picked` that creates a strong, visible leap away from cur_cx
        let mut best_cx = None;
        let mut best_dist = -1.0f64;
        for &(rx0, rx1) in &picked.visible_x_ranges {
            let span = (rx1 - rx0) as f64;
            let left_pt = rx0 as f64 + span * (0.18 + self.rand_f64() * 0.15);
            let right_pt = rx0 as f64 + span * (0.67 + self.rand_f64() * 0.15);
            for pt in [left_pt, right_pt] {
                let d = (pt - cur_cx).abs();
                if d > best_dist {
                    best_dist = d;
                    best_cx = Some(pt);
                }
            }
        }
        let land_cx = best_cx.unwrap_or_else(|| {
            let (rx0, rx1) = picked.visible_x_ranges[0];
            rx0 as f64 + (rx1 - rx0) as f64 * 0.5
        });
        if !from_user
            && (land_cx - cur_cx).abs() < 180.0 * scale
            && (picked.top as f64 - cur_paw_y).abs() < 110.0 * scale
        {
            return false;
        }
        let dest_mon = self
            .monitor_for_point(land_cx, (picked.top + 60) as f64)
            .or_else(|| w.current_monitor());
        let dscale = dest_mon.as_ref().map(|m| m.scale_factor()).unwrap_or(scale);
        let mut tx = land_cx - (WIN_W as f64 * 0.5) * dscale;
        let perched = self.window_has_headroom(&picked);
        let mut ty = if !perched {
            f64::MAX
        } else {
            picked.top as f64 + 7.0 * dscale - (WIN_H as f64 - 26.5) * dscale
        };
        let perched_info = if perched {
            Some((picked.hwnd, picked.left, picked.top))
        } else {
            None
        };

        if let Some(mon) = dest_mon {
            let dscale = mon.scale_factor();
            let mpos = mon.position();
            let msize = mon.size();
            let min_x = mpos.x as f64;
            let max_x = (mpos.x + msize.width as i32) as f64 - (WIN_W as f64 * dscale);
            let min_y = mpos.y as f64 - 230.0 * dscale;
            let max_y = (mpos.y + msize.height as i32) as f64
                - (WIN_H as f64 - 26.5) * dscale
                - 4.0 * dscale;
            tx = tx.clamp(min_x, max_x.max(min_x));
            ty = ty.clamp(min_y, max_y.max(min_y));
        }

        self.perched_window = perched_info;

        self.roam_dx = 0.0;
        self.roam_dy = 0.0;
        self.roam_until = None;
        self.jump_vel_y = 0.0;
        self.jump_offset_y = 0.0;
        self.jump_start = Some((cur_x, cur_y));
        self.jump_target = Some((tx, ty));
        self.jump_progress = 0.0;
        self.pet.frame = 0;
        self.jump_then_state = then_state
            .map(|st| {
                if matches!(st, PetState::Sniff | PetState::Walking | PetState::Run) {
                    PetState::Stretch
                } else if st == PetState::Sleeping && !from_user && !self.can_auto_sleep() {
                    PetState::Stretch
                } else {
                    st
                }
            })
            .or_else(|| {
                let st = if self.can_auto_sleep() && (self.rand_u64() % 100) < 20 {
                    PetState::Sleeping
                } else {
                    let active = [
                        PetState::Playing,
                        PetState::Dig,
                        PetState::Stretch,
                        PetState::Roll,
                        PetState::Shake,
                        PetState::Spin,
                        PetState::Wave,
                    ];
                    active[(self.rand_u64() as usize) % active.len()]
                };
                Some(st)
            });
        self.pet.facing_right = tx >= cur_x;
        self.pet.state = PetState::Jumping;
        self.pet.toy = ToyKind::None;
        self.play_until = None;
        self.bark.play_yip();
        true
    }

    fn is_above_floor(&self) -> bool {
        if self.perched_window.is_some() {
            return true;
        }
        let Some(w) = &self.window else { return false };
        let (Ok(pos), Some(mon)) = (w.outer_position(), w.current_monitor()) else {
            return false;
        };
        let dscale = mon.scale_factor();
        let max_y = (mon.position().y + mon.size().height as i32) as f64
            - (WIN_H as f64 - 26.5) * dscale
            - 4.0 * dscale;
        (max_y - pos.y as f64) > 120.0 * dscale
    }

    fn fall_to_taskbar(&mut self) {
        let Some(w) = self.window.clone() else { return };
        let Ok(win_pos) = w.outer_position() else {
            return;
        };
        let mon = w.current_monitor();
        let scale = mon
            .as_ref()
            .map(|m| m.scale_factor())
            .unwrap_or_else(|| w.scale_factor());
        let (cur_x, cur_y) = (win_pos.x as f64, win_pos.y as f64);
        let (min_x, max_x, max_y) = mon
            .map(|m| {
                let mpos = m.position();
                let msize = m.size();
                let mx0 = mpos.x as f64;
                let mx1 = (mpos.x + msize.width as i32) as f64 - (WIN_W as f64 * scale);
                let my = (mpos.y + msize.height as i32) as f64
                    - (WIN_H as f64 - 26.5) * scale
                    - 4.0 * scale;
                (mx0, mx1.max(mx0), my)
            })
            .unwrap_or((cur_x, cur_x, cur_y));

        if (max_y - cur_y).abs() < 8.0 * scale {
            self.pet.state = PetState::Idle;
            return;
        }
        let dir = if self.pet.facing_right { 1.0 } else { -1.0 };
        let tx = (cur_x + dir * 130.0 * scale).clamp(min_x, max_x);
        self.roam_dx = 0.0;
        self.roam_dy = 0.0;
        self.roam_until = None;
        self.jump_vel_y = 0.0;
        self.jump_offset_y = 0.0;
        self.jump_start = Some((cur_x, cur_y));
        self.jump_target = Some((tx, max_y));
        self.jump_progress = 0.0;
        self.jump_then_state = Some(PetState::Idle);
        self.pet.frame = 0;
        self.pet.state = PetState::Jumping;
        self.play_until = None;
    }

    fn apply_pet_effects(&mut self, effects: Vec<PetEffect>, from_user: bool) -> bool {
        let mut set_explicit_state = false;
        for eff in effects {
            match eff {
                PetEffect::SetState(mut st) => {
                    if !from_user && st == PetState::Sleeping && !self.can_auto_sleep() {
                        let active = [
                            PetState::Playing,
                            PetState::Stretch,
                            PetState::Dig,
                            PetState::Shake,
                            PetState::Roll,
                        ];
                        st = active[(self.rand_u64() as usize) % active.len()];
                    }
                    if self.recent_actions.last().map(|s| s.as_str())
                        == Some(&format!("{st:?}")[..])
                    {
                        continue;
                    }
                    self.pet.state = st;
                    self.pet.toy = ToyKind::None;
                    set_explicit_state = true;
                    if matches!(st, PetState::Sitting | PetState::Sleeping | PetState::Idle) {
                        self.follow_cursor = false;
                    }
                    if st == PetState::Sitting {
                        self.play_until = Some(Instant::now() + Duration::from_secs(12));
                    } else if st == PetState::Barking {
                        self.bark.play_bark();
                        self.bark_until = Some(Instant::now() + Duration::from_millis(750));
                    } else if st == PetState::Sleeping {
                        self.bark.play_sigh();
                        let secs = if from_user {
                            120 + (self.rand_u64() % 480)
                        } else {
                            45 + (self.rand_u64() % 105)
                        };
                        self.play_until = Some(Instant::now() + Duration::from_secs(secs));
                    } else if st == PetState::Jumping {
                        let jumped_recently = self
                            .recent_actions
                            .iter()
                            .rev()
                            .take(2)
                            .any(|r| r == "JumpToApp" || r == "Jumping");
                        if (!from_user && jumped_recently)
                            || !self.jump_to_app("other", None, from_user)
                        {
                            if from_user {
                                self.start_jump();
                            } else {
                                self.pet.state = PetState::Stretch;
                                self.play_until = Some(Instant::now() + Duration::from_secs(4));
                            }
                        }
                    } else if st == PetState::Playing {
                        self.pet.toy = ToyKind::Ball;
                        self.bark.play_yip();
                        self.play_until = Some(Instant::now() + Duration::from_secs(6));
                    } else if matches!(
                        st,
                        PetState::Spin
                            | PetState::Stretch
                            | PetState::Dig
                            | PetState::Shake
                            | PetState::Wave
                            | PetState::Roll
                    ) {
                        self.play_until = Some(Instant::now() + Duration::from_secs(4));
                    } else if matches!(st, PetState::Walking | PetState::Run | PetState::Sniff) {
                        if self.perched_window.is_some() {
                            let perch_idle = [
                                PetState::Stretch,
                                PetState::Dig,
                                PetState::Roll,
                                PetState::Shake,
                                PetState::Playing,
                            ];
                            let alt = perch_idle[(self.rand_u64() as usize) % perch_idle.len()];
                            self.pet.state = alt;
                            if alt == PetState::Playing {
                                self.pet.toy = ToyKind::Ball;
                            }
                            self.play_until = Some(Instant::now() + Duration::from_secs(4));
                        } else if self.is_above_floor() {
                            self.fall_to_taskbar();
                        } else {
                            let go_right = (self.rand_u64() & 1) == 0;
                            self.roam_dx = if go_right { 1.0 } else { -1.0 };
                            self.roam_dy = 0.0;
                            self.pet.facing_right = go_right;
                            self.follow_cursor = false;
                            self.roam_until = Some(Instant::now() + Duration::from_secs(3));
                        }
                    }
                    self.recent_actions.push(format!("{st:?}"));
                    if self.recent_actions.len() > 4 {
                        self.recent_actions.remove(0);
                    }
                }
                PetEffect::SetToy(toy) => {
                    self.pet.state = PetState::Playing;
                    self.pet.toy = toy;
                    set_explicit_state = true;
                    self.bark.play_yip();
                    self.play_until = Some(Instant::now() + Duration::from_secs(7));
                }
                PetEffect::SetAccessory(acc) => {
                    self.pet.accessory = acc;
                    self.bark.play_yip();
                }
                PetEffect::SetStyle(st) => {
                    self.pet.style = st;
                    self.bark.play_yip();
                }
                PetEffect::SetCollar(c) => {
                    self.pet.collar = c;
                    self.bark.play_yip();
                }
                PetEffect::JumpToApp {
                    app_query,
                    then_state,
                } => {
                    let jumped_recently = !from_user
                        && self
                            .recent_actions
                            .iter()
                            .rev()
                            .take(2)
                            .any(|r| r == "JumpToApp" || r == "Jumping");
                    if !jumped_recently && self.jump_to_app(&app_query, then_state, from_user) {
                        set_explicit_state = true;
                        self.recent_actions.push("JumpToApp".into());
                        if self.recent_actions.len() > 5 {
                            self.recent_actions.remove(0);
                        }
                    } else if !from_user {
                        let fallback = then_state.unwrap_or(PetState::Stretch);
                        self.pet.state = fallback;
                        self.play_until = Some(Instant::now() + Duration::from_secs(4));
                        set_explicit_state = true;
                    }
                }
                PetEffect::SetTimer { seconds, label } => {
                    self.timers
                        .push((Instant::now() + Duration::from_secs(seconds), label));
                    self.bark.play_yip();
                }
                PetEffect::SetVoice(enabled) => {
                    self.voice.enabled = enabled;
                    self.pet.voice_enabled = enabled;
                    if !enabled {
                        self.voice.stop();
                    }
                }
                PetEffect::SetPacing { speed, .. } => {
                    if let Some(sp) = speed {
                        self.voice.set_speed(sp);
                    }
                    self.bark.play_yip();
                }
                PetEffect::Bark => {
                    self.bark.play_double_bark();
                    if !set_explicit_state {
                        self.pet.state = PetState::Barking;
                        self.bark_until = Some(Instant::now() + Duration::from_millis(650));
                    }
                }
                PetEffect::None => {}
            }
        }
        set_explicit_state
    }

    fn update_region(&mut self, force: bool) {
        let state = (
            self.pet.input_open,
            self.pet.speech_text.is_some(),
            self.pet.settings_open,
        );
        if !force && state == self.last_region_state {
            return;
        }
        self.last_region_state = state;

        #[cfg(windows)]
        if let Some(window) = &self.window {
            if let Ok(handle) = window.window_handle() {
                if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                    let size = window.inner_size();
                    let dpi_scale = window.scale_factor() as f32;
                    let rects = self.pet.interactive_rects(
                        size.width as i32,
                        size.height as i32,
                        dpi_scale,
                    );
                    unsafe {
                        use windows_sys::Win32::Foundation::{POINT, RECT};
                        use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
                        use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
                        let mut origin = POINT { x: 0, y: 0 };
                        let mut outer = RECT {
                            left: 0,
                            top: 0,
                            right: 0,
                            bottom: 0,
                        };
                        ClientToScreen(win32.hwnd.get() as _, &mut origin);
                        GetWindowRect(win32.hwnd.get() as _, &mut outer);
                        let (ox, oy) = (origin.x - outer.left, origin.y - outer.top);
                        use windows_sys::Win32::Graphics::Gdi::{
                            CombineRgn, CreateRectRgn, DeleteObject, SetWindowRgn, RGN_OR,
                        };
                        let total = CreateRectRgn(0, 0, 0, 0);
                        for r in rects {
                            let part =
                                CreateRectRgn(r.x + ox, r.y + oy, r.x + r.w + ox, r.y + r.h + oy);
                            CombineRgn(total, total, part, RGN_OR);
                            DeleteObject(part);
                        }
                        // SetWindowRgn takes ownership of `total` on success
                        if SetWindowRgn(win32.hwnd.get() as _, total, 1) == 0 {
                            DeleteObject(total);
                        }
                    }
                }
            }
        }
    }

    fn submit_prompt(&mut self) {
        let text = self.pet.input_text.trim().to_string();
        if text.is_empty() {
            return;
        }
        self.voice.stop();
        actions::clear_speech_timing();
        self.wake.set_task_running(true);
        self.chat_gen = self.chat_gen.wrapping_add(1);
        let gen = self.chat_gen;
        let image_b64 = self.pet.attach_img_b64.take();
        let desktop_ctx = if self.pet.attach_ctx {
            Some(actions::get_screen_context_summary())
        } else {
            None
        };
        self.pet.input_text.clear();
        self.pet.push_chat_message(true, &text);
        self.pet.thinking = true;
        self.pet.state = PetState::Listening;
        self.pet.speech_text = Some("Thinking...".into());
        self.speech_until = None;
        let _ = self.prompt_tx.send(LlmRequest::Chat {
            gen,
            text,
            image_b64,
            desktop_ctx,
            auto_screen_read: self.pet.auto_screen_read,
        });
    }

    fn paste_clipboard_into_input(&mut self) {
        let mut pasted_txt: Option<String> = arboard::Clipboard::new()
            .ok()
            .and_then(|mut cb| cb.get_text().ok());
        #[cfg(windows)]
        if pasted_txt.as_ref().is_none_or(|t| t.trim().is_empty()) {
            pasted_txt = read_clipboard_text_win32();
        }
        if let Some(txt) = pasted_txt {
            let clean: String = txt
                .chars()
                .map(|c| {
                    if c == '\r' || c == '\n' || c == '\t' {
                        ' '
                    } else {
                        c
                    }
                })
                .filter(|c| !c.is_control())
                .take(1000usize.saturating_sub(self.pet.input_text.chars().count()))
                .collect();
            if !clean.is_empty() {
                self.pet.input_text.push_str(&clean);
                self.pet.typing_frames = 25;
                return;
            }
        }
        if let Some(b64) = actions::clipboard_image_png_b64() {
            self.pet.attach_img_b64 = Some(b64);
            self.bark.play_yip();
        }
    }

    fn render_frame(&mut self) {
        let Some(window) = &self.window else { return };
        let Some(surface) = &mut self.surface else {
            return;
        };

        let size = window.inner_size();
        let w = size.width;
        let h = size.height;
        if w == 0 || h == 0 {
            return;
        }

        if let (Some(nzw), Some(nzh)) = (NonZeroU32::new(w), NonZeroU32::new(h)) {
            if surface.resize(nzw, nzh).is_err() {
                return;
            }
            if let Ok(mut buffer) = surface.buffer_mut() {
                let dpi_scale = window.scale_factor() as f32;
                self.pet
                    .render(&mut buffer, w as usize, h as usize, dpi_scale);
                let _ = buffer.present();
            }
        }
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        let mut attrs = WindowAttributes::default()
            .with_title("Bruno Desktop Pet")
            .with_inner_size(LogicalSize::new(WIN_W, WIN_H))
            .with_transparent(true)
            .with_decorations(false)
            .with_resizable(false)
            .with_window_level(WindowLevel::AlwaysOnTop);

        // Position near bottom-right above the taskbar if monitor size is known
        if let Some(monitor) = event_loop.primary_monitor() {
            let scale = monitor.scale_factor();
            let msize = monitor.size();
            let lw = msize.width as f64 / scale;
            let lh = msize.height as f64 / scale;
            let x = (lw - WIN_W as f64 - 24.0).max(0.0);
            let y = (lh - WIN_H as f64 + 22.0).max(0.0);
            attrs = attrs.with_position(LogicalPosition::new(x, y));
        }

        let window = Rc::new(
            event_loop
                .create_window(attrs)
                .expect("failed to create overlay window"),
        );
        let context = Context::new(window.clone()).expect("failed to create softbuffer context");
        let surface = Surface::new(&context, window.clone()).expect("failed to create surface");

        self.window = Some(window);
        self.surface = Some(surface);
        self.update_region(true);
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::LlmSentence(gen, sentence) => {
                if gen != self.chat_gen {
                    return;
                }
                actions::log_first_reply_if_pending();
                self.voice.speak_queued(&sentence);
                self.pet.speech_text = Some(sentence);
                self.speech_until = Some(Instant::now() + Duration::from_secs(10));
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            UserEvent::LlmReply(gen, result) => {
                if gen != self.chat_gen {
                    actions::log_to_file(&format!(
                        "[chat] DROPPED stale LlmReply gen={gen} current_gen={}",
                        self.chat_gen
                    ));
                    return;
                }
                self.pet.thinking = false;
                self.wake.set_task_running(false);
                match result {
                    Ok((reply, effects, already_spoken)) => {
                        actions::log_first_reply_if_pending();
                        let preview: String =
                            reply.replace('\n', " | ").chars().take(500).collect();
                        actions::log_to_file(&format!(
                            "[chat] DELIVERED LlmReply gen={gen} ok len={} already_spoken={already_spoken} reply={preview:?}",
                            reply.len()
                        ));
                        if !already_spoken {
                            self.voice.speak(&reply);
                        }
                        self.pet.push_chat_message(false, &reply);
                        self.pet.speech_text = Some(reply);
                        self.speech_until = Some(Instant::now() + Duration::from_secs(10));

                        let set_explicit_state = self.apply_pet_effects(effects, true);

                        if !set_explicit_state && self.pet.state == PetState::Listening {
                            self.pet.state = PetState::Idle;
                        }
                    }
                    Err(err) => {
                        actions::log_to_file(&format!(
                            "[chat] DELIVERED LlmReply gen={gen} ERR={err}"
                        ));
                        self.pet.state = PetState::HeadTilt;
                        self.pet.push_chat_message(false, &err);
                        self.pet.speech_text = Some(err);
                        self.speech_until = Some(Instant::now() + Duration::from_secs(10));
                    }
                }
                self.update_region(false);
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            UserEvent::Wake(ev) => {
                match ev {
                    WakeEvent::BargeIn => {
                        self.voice.stop();
                        self.wake.set_speaking(false);
                        self.last_tts_speaking = false;
                        // Only cancel stale sentences if not waiting on an active command/approval execution
                        if !self.pet.thinking {
                            self.chat_gen = self.chat_gen.wrapping_add(1);
                        } else {
                            actions::log_to_file(&format!(
                                "[voice] BargeIn ignored for chat_gen={} while thinking=true",
                                self.chat_gen
                            ));
                        }
                        self.voice_listening = true;
                        self.pet.voice_listening = true;
                        self.pet.toy = ToyKind::None;
                        self.play_until = None;
                        self.roam_until = None;
                        self.pet.state = PetState::Listening;
                        self.pet.speech_text = Some("Listening...".into());
                        self.speech_until = Some(Instant::now() + Duration::from_secs(6));
                    }
                    WakeEvent::WakeCalled => {
                        self.voice.stop();
                        self.voice_listening = true;
                        self.pet.voice_listening = true;
                        if self.pet.state == PetState::Sleeping {
                            self.awake_since = Instant::now();
                        }
                        self.pet.toy = ToyKind::None;
                        self.play_until = None;
                        self.roam_until = None;
                        self.pet.state = PetState::Listening;
                        self.pet.speech_text = Some("Hi Raunak! How may I help?".into());
                        self.speech_until = Some(Instant::now() + Duration::from_secs(8));
                        self.bark.play_yip();
                        self.voice.speak("Hi Raunak! How may I help?");
                    }
                    WakeEvent::Command(transcript) => {
                        self.voice.stop();
                        self.wake.set_task_running(true);
                        self.chat_gen = self.chat_gen.wrapping_add(1);
                        let gen = self.chat_gen;
                        let image_b64 = self.pet.attach_img_b64.take();
                        let desktop_ctx = if self.pet.attach_ctx {
                            Some(actions::get_screen_context_summary())
                        } else {
                            None
                        };
                        self.voice_listening = false;
                        self.pet.voice_listening = false;
                        self.pet.push_chat_message(true, &transcript);
                        self.pet.thinking = true;
                        self.pet.state = PetState::Listening;
                        self.pet.speech_text = Some(format!("Heard: {transcript}"));
                        self.speech_until = None;
                        self.bark.play_yip();
                        let _ = self.prompt_tx.send(LlmRequest::Chat {
                            gen,
                            text: transcript,
                            image_b64,
                            desktop_ctx,
                            auto_screen_read: self.pet.auto_screen_read,
                        });
                    }
                    WakeEvent::Cancelled => {
                        self.voice_listening = false;
                        self.pet.voice_listening = false;
                        if self.pet.state == PetState::Listening && !self.pet.thinking {
                            self.pet.state = PetState::Idle;
                        }
                        if !self.pet.thinking {
                            self.pet.speech_text =
                                Some("I'm right here, Raunak. Call \"Bruno\" anytime.".into());
                            self.speech_until = Some(Instant::now() + Duration::from_secs(3));
                        }
                    }
                    WakeEvent::Error(msg) => {
                        self.voice_listening = false;
                        self.pet.voice_listening = false;
                        self.pet.state = PetState::HeadTilt;
                        self.pet.speech_text = Some(msg);
                        self.speech_until = Some(Instant::now() + Duration::from_secs(4));
                    }
                }
                self.update_region(false);
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            UserEvent::AutoDecision(result) => {
                self.auto_llm_inflight = false;
                if self.pet.state == PetState::Idle
                    && !self.pet.input_open
                    && !self.pet.thinking
                    && !self.follow_cursor
                    && !self.cursor_over_pet
                {
                    if let Ok(effects) = result {
                        if !effects.is_empty() {
                            self.apply_pet_effects(effects, false);
                            self.next_quirk_at = Instant::now() + Duration::from_secs(8);
                            if let Some(w) = &self.window {
                                w.request_redraw();
                            }
                        }
                    }
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::ScaleFactorChanged { .. } => {
                self.update_region(true);
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            WindowEvent::Resized(_) => {
                self.update_region(true);
            }
            WindowEvent::CloseRequested => {
                actions::log_to_file("[app] CloseRequested");
                event_loop.exit();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_pos = Some(position);
                if let Some(window) = &self.window {
                    let size = window.inner_size();
                    let dpi_scale = window.scale_factor() as f32;
                    let hit =
                        self.pet
                            .petting_rect(size.width as i32, size.height as i32, dpi_scale);
                    if self.pet.state != PetState::Walking && hit.contains(position.x, position.y) {
                        self.hover_frames = self.hover_frames.saturating_add(1);
                    }
                }

                // Initiate native window drag if user moves mouse while holding left button on wolf
                if self.left_down {
                    if let Some(start) = self.press_pos {
                        let dx = position.x - start.x;
                        let dy = position.y - start.y;
                        if dx * dx + dy * dy > 25.0 {
                            self.left_down = false;
                            self.press_pos = None;
                            self.win_pos_f = None;
                            self.perched_window = None;
                            self.roam_until = None;
                            self.roam_dx = 0.0;
                            self.roam_dy = 0.0;
                            self.jump_start = None;
                            self.jump_target = None;
                            self.jump_then_state = None;
                            self.jump_vel_y = 0.0;
                            self.jump_offset_y = 0.0;
                            self.last_drag_at = Some(Instant::now());
                            self.awake_since = Instant::now();
                            let now = Instant::now();
                            self.next_quirk_at = now + Duration::from_secs(12);
                            self.next_llm_at = now + Duration::from_secs(16);
                            if self.pet.state == PetState::Sleeping
                                || self.pet.state == PetState::Jumping
                            {
                                self.pet.state = PetState::Idle;
                                self.play_until = None;
                            }
                            if let Some(w) = &self.window {
                                let _ = w.drag_window();
                            }
                            let done_drag = Instant::now();
                            self.last_drag_at = Some(done_drag);
                            self.awake_since = done_drag;
                            self.next_quirk_at = done_drag + Duration::from_secs(12);
                            self.next_llm_at = done_drag + Duration::from_secs(16);
                            self.win_pos_f = None;
                        }
                    }
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => match state {
                ElementState::Pressed => {
                    self.left_down = true;
                    self.press_pos = self.cursor_pos;
                }
                ElementState::Released => {
                    if self.left_down {
                        let mut handled_ui = false;
                        if self.pet.input_open {
                            if let (Some(pos), Some(w)) = (self.cursor_pos, &self.window) {
                                let size = w.inner_size();
                                let dpi_scale = w.scale_factor() as f32;
                                let new_btn = self.pet.new_chat_rect(size.width as i32, dpi_scale);
                                let set_btn = self.pet.set_btn_rect(size.width as i32, dpi_scale);
                                let orb_btn = self.pet.orb_btn_rect(size.width as i32, dpi_scale);
                                let orb_center =
                                    self.pet.orb_center_rect(size.width as i32, dpi_scale);
                                let panel = self.pet.chat_panel_rect(size.width as i32, dpi_scale);
                                let bar = self.pet.input_bar_rect(size.width as i32, dpi_scale);
                                if new_btn.contains(pos.x, pos.y) {
                                    self.voice.stop();
                                    self.chat_gen = self.chat_gen.wrapping_add(1);
                                    self.pet.thinking = false;
                                    self.pet.settings_open = false;
                                    self.pet.clear_chat_history();
                                    let _ = self.prompt_tx.send(LlmRequest::ClearHistory);
                                    self.bark.play_yip();
                                    self.update_region(false);
                                    handled_ui = true;
                                } else if set_btn.contains(pos.x, pos.y) {
                                    self.pet.settings_open = !self.pet.settings_open;
                                    if self.pet.settings_open && self.pet.mic_devices.len() <= 1 {
                                        self.pet.mic_devices = voice::list_mic_devices();
                                    }
                                    self.bark.play_yip();
                                    self.update_region(false);
                                    handled_ui = true;
                                } else if orb_btn.contains(pos.x, pos.y)
                                    || (!self.pet.settings_open
                                        && self.pet.orb_mode
                                        && orb_center.contains(pos.x, pos.y))
                                {
                                    self.pet.settings_open = false;
                                    self.pet.orb_mode = !self.pet.orb_mode;
                                    self.bark.play_yip();
                                    self.update_region(false);
                                    handled_ui = true;
                                } else if self.pet.settings_open {
                                    let rows =
                                        self.pet.settings_row_rects(size.width as i32, dpi_scale);
                                    if let Some(row_idx) =
                                        rows.iter().position(|r| r.contains(pos.x, pos.y))
                                    {
                                        match row_idx {
                                            0 => {
                                                self.pet.continuous_mic = !self.pet.continuous_mic;
                                                self.wake.set_continuous(self.pet.continuous_mic);
                                            }
                                            1 => {
                                                self.wake_enabled = !self.wake_enabled;
                                                self.pet.wake_enabled = self.wake_enabled;
                                                self.wake.set_wake_required(self.wake_enabled);
                                            }
                                            2 => {
                                                if !self.pet.mic_devices.is_empty() {
                                                    self.pet.mic_idx = (self.pet.mic_idx + 1)
                                                        % self.pet.mic_devices.len();
                                                    let dev_id =
                                                        self.pet.mic_devices[self.pet.mic_idx].0;
                                                    self.wake.set_mic_device(dev_id);
                                                }
                                            }
                                            3 => {
                                                self.voice.enabled = !self.voice.enabled;
                                                self.pet.voice_enabled = self.voice.enabled;
                                                if !self.voice.enabled {
                                                    self.voice.stop();
                                                }
                                            }
                                            4 => {
                                                if !self.pet.speaker_voices.is_empty() {
                                                    self.pet.speaker_voice_idx =
                                                        (self.pet.speaker_voice_idx + 1)
                                                            % self.pet.speaker_voices.len();
                                                    let v = self.pet.speaker_voices
                                                        [self.pet.speaker_voice_idx];
                                                    self.voice.set_voice(v);
                                                    self.voice
                                                        .speak("Hi Raunak, testing this voice!");
                                                }
                                            }
                                            5 => {
                                                if !self.pet.speech_speeds.is_empty() {
                                                    self.pet.speech_speed_idx =
                                                        (self.pet.speech_speed_idx + 1)
                                                            % self.pet.speech_speeds.len();
                                                    let sp = self.pet.speech_speeds
                                                        [self.pet.speech_speed_idx];
                                                    self.voice.set_speed(sp);
                                                    self.voice.speak("Speed updated!");
                                                }
                                            }
                                            6 => {
                                                self.pet.attach_ctx = !self.pet.attach_ctx;
                                            }
                                            7 => {
                                                self.pet.auto_screen_read =
                                                    !self.pet.auto_screen_read;
                                            }
                                            8 => {
                                                if self.pet.attach_img_b64.is_some() {
                                                    self.pet.attach_img_b64 = None;
                                                } else if let Ok((_, Some(b64))) =
                                                    actions::capture_screen_ocr_and_png(
                                                        "", None, None, true,
                                                    )
                                                {
                                                    self.pet.attach_img_b64 = Some(b64);
                                                } else if let Some(b64) =
                                                    actions::clipboard_image_png_b64()
                                                {
                                                    self.pet.attach_img_b64 = Some(b64);
                                                }
                                            }
                                            9 => {
                                                let mut cfg = actions::load_brain_config();
                                                cfg.use_free_api = !cfg.use_free_api;
                                                if cfg.use_free_api && cfg.api_key.trim().is_empty()
                                                {
                                                    if let Some(k) = try_read_api_key_clipboard() {
                                                        cfg.api_key = k;
                                                    }
                                                }
                                                actions::save_brain_config(&cfg);
                                                self.pet.use_free_api = cfg.use_free_api;
                                                self.pet.free_api_status =
                                                    format_api_status(&cfg.api_key);
                                            }
                                            10 => {
                                                if let Some(k) = try_read_api_key_clipboard() {
                                                    let mut cfg = actions::load_brain_config();
                                                    cfg.api_key = k;
                                                    cfg.use_free_api = true;
                                                    actions::save_brain_config(&cfg);
                                                    self.pet.use_free_api = true;
                                                    self.pet.free_api_status =
                                                        format_api_status(&cfg.api_key);
                                                    self.voice.speak("Free cloud brain connected!");
                                                } else {
                                                    self.pet.free_api_status =
                                                        "COPY AIza/gsk_ KEY FIRST".into();
                                                    self.voice.speak("Copy your Gemini or Groq API key first, then click again.");
                                                }
                                            }
                                            11 => {
                                                self.pet.approval_prompts =
                                                    !self.pet.approval_prompts;
                                                actions::set_approval_prompts_enabled(
                                                    self.pet.approval_prompts,
                                                );
                                            }
                                            _ => {}
                                        }
                                        self.bark.play_yip();
                                    }
                                    handled_ui = true;
                                } else if panel.contains(pos.x, pos.y) || bar.contains(pos.x, pos.y)
                                {
                                    handled_ui = true;
                                }
                            }
                        }
                        if !handled_ui {
                            // Click on pet without drag: toggle ChatGPT-style chat window!
                            self.pet.input_open = !self.pet.input_open;
                            if self.pet.input_open {
                                self.pet.state = PetState::Listening;
                                self.bark.play_bark();
                            } else if self.pet.state == PetState::Listening {
                                self.pet.state = PetState::Idle;
                            }
                            self.update_region(false);
                        }
                        if let Some(w) = &self.window {
                            w.request_redraw();
                        }
                    }
                    self.left_down = false;
                    self.press_pos = None;
                }
            },
            WindowEvent::ModifiersChanged(new_mods) => {
                self.modifiers = new_mods.state();
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } => {
                if self.pet.input_open && !self.pet.settings_open {
                    let in_bar = if let (Some(pos), Some(w)) = (self.cursor_pos, &self.window) {
                        let size = w.inner_size();
                        let dpi_scale = w.scale_factor() as f32;
                        self.pet
                            .input_bar_rect(size.width as i32, dpi_scale)
                            .contains(pos.x, pos.y)
                    } else {
                        false
                    };
                    if in_bar {
                        self.paste_clipboard_into_input();
                        if let Some(w) = &self.window {
                            w.request_redraw();
                        }
                        return;
                    }
                }
                // Right-click toggles Sit / Stand (and wakes from sleep)
                self.pet.toy = ToyKind::None;
                self.play_until = None;
                self.roam_dx = 0.0;
                self.roam_dy = 0.0;
                self.roam_until = None;
                self.pet.pet_frames = 0;
                self.hover_frames = 0;
                if self.pet.state == PetState::Sleeping {
                    self.awake_since = Instant::now();
                }
                self.pet.state = if matches!(
                    self.pet.state,
                    PetState::Sitting | PetState::Sleeping | PetState::Thinking
                ) {
                    PetState::Idle
                } else {
                    PetState::Sitting
                };
                self.pet.sit_frames = 0;
                self.bark.play_bark();
                self.update_region(false);
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Middle,
                ..
            } => {
                // Middle-click makes the puppy jump or play with a ball/bone!
                self.pet.sit_frames = 0;
                if self.pet.state == PetState::Playing {
                    self.pet.toy = ToyKind::None;
                    self.start_jump();
                } else {
                    self.pet.state = PetState::Playing;
                    self.pet.toy = if self.rand_u64() % 2 == 0 {
                        ToyKind::Ball
                    } else {
                        ToyKind::Bone
                    };
                    self.play_until = Some(Instant::now() + Duration::from_secs(6));
                    self.bark.play_yip();
                }
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if self.pet.input_open {
                    let lines = match delta {
                        MouseScrollDelta::LineDelta(_, y) => (y * 2.0).round() as i32,
                        MouseScrollDelta::PixelDelta(p) => (p.y / 18.0).round() as i32,
                    };
                    if lines != 0 {
                        self.pet.scroll_chat(lines);
                        if let Some(w) = &self.window {
                            w.request_redraw();
                        }
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if !self.pet.input_open {
                    if event.logical_key == Key::Named(NamedKey::Space) {
                        self.roam_dx = 0.0;
                        self.roam_dy = 0.0;
                        self.roam_until = None;
                        self.start_jump();
                    } else if event.logical_key == Key::Named(NamedKey::ArrowLeft) {
                        self.roam_dx = -1.0;
                        self.roam_dy = 0.0;
                        self.roam_until = Some(Instant::now() + Duration::from_secs(2));
                        self.pet.state = PetState::Walking;
                        self.pet.facing_right = false;
                    } else if event.logical_key == Key::Named(NamedKey::ArrowRight) {
                        self.roam_dx = 1.0;
                        self.roam_dy = 0.0;
                        self.roam_until = Some(Instant::now() + Duration::from_secs(2));
                        self.pet.state = PetState::Walking;
                        self.pet.facing_right = true;
                    } else if matches!(&event.text, Some(t) if t.eq_ignore_ascii_case("f")) {
                        self.follow_cursor = !self.follow_cursor;
                        if !self.follow_cursor && self.pet.state == PetState::Walking {
                            self.pet.state = PetState::Idle;
                        }
                        self.bark.play_yip();
                    } else if matches!(&event.text, Some(t) if t.eq_ignore_ascii_case("b")) {
                        self.pet.style = match self.pet.style {
                            DogStyle::Husky2D => DogStyle::Puppy3D,
                            DogStyle::Puppy3D => DogStyle::Husky2D,
                        };
                        self.bark.play_yip();
                    } else if matches!(&event.text, Some(t) if t.eq_ignore_ascii_case("v")) {
                        if !self.voice_listening {
                            self.voice.stop();
                            self.chat_gen = self.chat_gen.wrapping_add(1);
                            self.pet.thinking = false;
                            self.voice_listening = true;
                            self.pet.voice_listening = true;
                            self.pet.state = PetState::Listening;
                            self.pet.speech_text = Some("Bruno is listening...".into());
                            self.speech_until = None;
                            self.bark.play_yip();
                            self.update_region(false);
                            self.wake.trigger_ptt();
                        }
                    }
                    return;
                }
                let mut ctrl = self.modifiers.control_key();
                #[cfg(windows)]
                if !ctrl {
                    extern "system" {
                        fn GetKeyState(n_virt_key: i32) -> i16;
                    }
                    ctrl = unsafe { (GetKeyState(0x11) as u16 & 0x8000) != 0 };
                }
                let shift = self.modifiers.shift_key();
                if ctrl {
                    if event.physical_key == PhysicalKey::Code(KeyCode::KeyV)
                        || matches!(&event.logical_key, Key::Character(s) if s.eq_ignore_ascii_case("v") || s == "\u{16}")
                        || matches!(&event.text, Some(t) if t == "\u{16}")
                    {
                        self.paste_clipboard_into_input();
                        self.update_region(false);
                        if let Some(w) = &self.window {
                            w.request_redraw();
                        }
                        return;
                    }
                    if event.physical_key == PhysicalKey::Code(KeyCode::KeyU)
                        || event.physical_key == PhysicalKey::Code(KeyCode::KeyL)
                        || matches!(&event.logical_key, Key::Character(s) if s.eq_ignore_ascii_case("u") || s.eq_ignore_ascii_case("l") || s == "\u{15}" || s == "\u{0c}")
                    {
                        self.pet.input_text.clear();
                        if let Some(w) = &self.window {
                            w.request_redraw();
                        }
                        return;
                    }
                    if event.physical_key == PhysicalKey::Code(KeyCode::KeyC)
                        || matches!(&event.logical_key, Key::Character(s) if s.eq_ignore_ascii_case("c") || s == "\u{03}")
                    {
                        if let Ok(mut cb) = arboard::Clipboard::new() {
                            if !self.pet.input_text.is_empty() {
                                let _ = cb.set_text(self.pet.input_text.clone());
                            } else if let Some(last) = self.pet.chat_history.last() {
                                let _ = cb.set_text(last.text.clone());
                            }
                        }
                        return;
                    }
                }
                if shift && event.logical_key == Key::Named(NamedKey::Insert) {
                    self.paste_clipboard_into_input();
                    self.update_region(false);
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                    return;
                }
                match event.logical_key {
                    Key::Named(NamedKey::Enter) => {
                        self.submit_prompt();
                    }
                    Key::Named(NamedKey::Tab) => {
                        self.pet.orb_mode = !self.pet.orb_mode;
                        self.bark.play_yip();
                    }
                    Key::Named(NamedKey::Escape) => {
                        self.pet.input_open = false;
                        self.pet.input_text.clear();
                        if self.pet.state == PetState::Listening {
                            self.pet.state = PetState::Idle;
                        }
                        self.update_region(false);
                    }
                    Key::Named(NamedKey::PageUp) => {
                        self.pet.scroll_chat(5);
                    }
                    Key::Named(NamedKey::PageDown) => {
                        self.pet.scroll_chat(-5);
                    }
                    Key::Named(NamedKey::Backspace) => {
                        if ctrl {
                            let trimmed = self.pet.input_text.trim_end();
                            let cut = trimmed
                                .rfind(|c: char| c.is_whitespace())
                                .map(|i| i + 1)
                                .unwrap_or(0);
                            self.pet.input_text.truncate(cut);
                        } else {
                            self.pet.input_text.pop();
                        }
                    }
                    Key::Named(NamedKey::Space) => {
                        self.pet.input_text.push(' ');
                    }
                    _ => {
                        if !ctrl {
                            if let Some(txt) = &event.text {
                                for ch in txt.chars() {
                                    if !ch.is_control()
                                        && self.pet.input_text.chars().count() < 1000
                                    {
                                        self.pet.input_text.push(ch);
                                        self.pet.typing_frames = 25;
                                    }
                                }
                            }
                        }
                    }
                }
                self.update_region(false);
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                self.render_frame();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let tick_ms = if self.pet.state == PetState::Sleeping
            || (self.pet.state == PetState::Sitting && self.pet.sit_frames > 1800)
        {
            240
        } else {
            16
        };
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick);
        if dt >= Duration::from_millis(tick_ms) {
            self.last_tick = now;
            let step_frames = (dt.as_millis() / 16).max(1) as u64;
            self.pet.frame = self.pet.frame.wrapping_add(step_frames);
            let prev_sit = self.pet.sit_frames;
            self.pet.sit_frames = if self.pet.state == PetState::Sitting {
                self.pet.sit_frames.saturating_add(step_frames as u32)
            } else {
                0
            };
            if prev_sit == 1800 && self.pet.sit_frames == 1801 {
                self.bark.play_sigh();
            }
            self.pet.typing_frames = self.pet.typing_frames.saturating_sub(1);
            self.pet.pant_frames = self.pet.pant_frames.saturating_sub(1);
            let was_petting = self.pet.pet_frames > 0;
            self.pet.pet_frames = self.pet.pet_frames.saturating_sub(1);
            if was_petting && self.pet.pet_frames == 0 && self.pet.state == PetState::Happy {
                self.pet.state = PetState::Idle;
            }

            #[cfg(windows)]
            {
                self.cursor_over_pet = if self.pet.state != PetState::Walking {
                    if let Some(w) = &self.window {
                        if let (Some((gx, gy)), Ok(pos)) = (global_cursor_pos(), w.outer_position())
                        {
                            let size = w.inner_size();
                            let dpi_scale = w.scale_factor() as f32;
                            let hit = self.pet.petting_rect(
                                size.width as i32,
                                size.height as i32,
                                dpi_scale,
                            );
                            hit.contains((gx - pos.x) as f64, (gy - pos.y) as f64)
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    false
                };
                if self.cursor_over_pet {
                    self.hover_frames = self.hover_frames.saturating_add(1);
                    if self.hover_frames >= 12 {
                        if (self.pet.state == PetState::Sitting && self.pet.sit_frames > 1800)
                            || self.pet.state == PetState::Sleeping
                        {
                            self.pet.state = PetState::Idle;
                            self.pet.sit_frames = 0;
                        }
                        if self.pet.state != PetState::Sitting {
                            self.pet.pet_frames = 60;
                        }
                    }
                } else {
                    self.hover_frames = 0;
                }
            }

            if !self.timers.is_empty() {
                let mut i = 0;
                while i < self.timers.len() {
                    if now >= self.timers[i].0 {
                        let (_, label) = self.timers.swap_remove(i);
                        self.bark.play_double_bark();
                        self.pet.state = PetState::Barking;
                        self.bark_until = Some(now + Duration::from_millis(850));
                        self.pet.speech_text = Some(format!("TIMER: {label}"));
                        self.speech_until = Some(now + Duration::from_secs(12));
                        self.voice.speak(&format!("Time is up! {label}"));
                        self.update_region(false);
                    } else {
                        i += 1;
                    }
                }
            }

            if let Some(until) = self.bark_until {
                if now >= until {
                    self.bark_until = None;
                    if self.pet.state == PetState::Barking {
                        self.pet.state = PetState::Idle;
                    }
                }
            }

            if let Some(until) = self.play_until {
                if now >= until && self.jump_target.is_none() && self.jump_offset_y == 0.0 {
                    self.play_until = None;
                    self.pet.toy = ToyKind::None;
                    if self.pet.state == PetState::Sleeping {
                        self.awake_since = now;
                    }
                    if matches!(
                        self.pet.state,
                        PetState::Jumping
                            | PetState::Playing
                            | PetState::HeadTilt
                            | PetState::Spin
                            | PetState::Stretch
                            | PetState::Dig
                            | PetState::Shake
                            | PetState::Wave
                            | PetState::Roll
                            | PetState::Sitting
                            | PetState::Sleeping
                            | PetState::Sniff
                            | PetState::Walking
                            | PetState::Run
                    ) {
                        self.pet.state = PetState::Idle;
                    }
                }
            }

            if let Some(until) = self.roam_until {
                if now >= until {
                    self.roam_until = None;
                    self.roam_dx = 0.0;
                    self.roam_dy = 0.0;
                    if self.jump_offset_y == 0.0 {
                        self.win_pos_f = None;
                    }
                    if matches!(
                        self.pet.state,
                        PetState::Walking | PetState::Run | PetState::Sniff
                    ) && !self.follow_cursor
                    {
                        self.pet.state = PetState::Idle;
                    }
                }
            }

            // If perched on an app window, ride along when the user moves that window!
            #[cfg(windows)]
            if let Some((hwnd, last_l, last_t)) = self.perched_window {
                if !self.left_down
                    && self.jump_target.is_none()
                    && !self.follow_cursor
                    && self.roam_until.is_none()
                {
                    match desktop::get_window_top_left(hwnd) {
                        Some((nl, nt)) => {
                            if nl != last_l || nt != last_t {
                                let dx = (nl - last_l) as f64;
                                let dy = (nt - last_t) as f64;
                                self.perched_window = Some((hwnd, nl, nt));
                                if let Some(w) = &self.window {
                                    if let Ok(pos) = w.outer_position() {
                                        let (cx, cy) =
                                            self.win_pos_f.unwrap_or((pos.x as f64, pos.y as f64));
                                        let nx = cx + dx;
                                        let ny = cy + dy;
                                        self.win_pos_f = Some((nx, ny));
                                        w.set_outer_position(PhysicalPosition::new(
                                            nx.round() as i32,
                                            ny.round() as i32,
                                        ));
                                    }
                                }
                            }
                        }
                        None => {
                            self.perched_window = None;
                            self.fall_to_taskbar();
                        }
                    }
                }
            }

            let tts_now = self.voice.is_speaking();
            if tts_now != self.last_tts_speaking {
                self.last_tts_speaking = tts_now;
                self.wake.set_speaking(tts_now);
            }

            // Ask Ollama LLM autonomously every ~10s when idle to drive realistic dog instincts
            if self.pet.state == PetState::Idle
                && !self.auto_llm_inflight
                && !self.follow_cursor
                && !self.pet.input_open
                && !self.pet.thinking
                && !self.voice_listening
                && !self.cursor_over_pet
                && self.jump_target.is_none()
                && self.jump_offset_y == 0.0
                && now >= self.next_llm_at
            {
                self.next_llm_at = now + Duration::from_secs(20);
                let wins: Vec<_> = desktop::list_open_windows(self.self_hwnd())
                    .into_iter()
                    .filter(|win| self.window_has_headroom(win))
                    .collect();
                let rooms = if wins.is_empty() {
                    "desktop-floor".to_string()
                } else {
                    wins.iter()
                        .take(6)
                        .map(|win| {
                            let cx = (win.left + win.right) as f64 * 0.5;
                            let cy = (win.top + 60) as f64;
                            let tag = if let Some(mon) = self.monitor_for_point(cx, cy) {
                                let third_y = mon.position().y + (mon.size().height as i32 / 3);
                                if win.top < third_y {
                                    "high"
                                } else {
                                    "low"
                                }
                            } else if win.top < 250 {
                                "high"
                            } else {
                                "low"
                            };
                            let name: String = win.title.chars().take(24).collect();
                            format!("{name} ({tag})")
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                self.auto_llm_inflight = true;
                let _ = self.prompt_tx.send(LlmRequest::AutoDecide {
                    rooms,
                    recent: self.recent_actions.join(", "),
                    state: format!("{:?}", self.pet.state),
                    awake_secs: now.duration_since(self.awake_since).as_secs(),
                    work_mins: now.duration_since(self.session_start).as_secs() / 60,
                });
            }

            // Autonomous random 2D wandering, app-to-app jumps, & playful quirks
            if self.pet.state == PetState::Idle
                && !self.follow_cursor
                && !self.pet.input_open
                && !self.pet.thinking
                && !self.cursor_over_pet
                && self.jump_target.is_none()
                && self.jump_offset_y == 0.0
                && now >= self.next_quirk_at
            {
                let delay_secs = 12.0 + self.rand_f64() * 8.0;
                self.next_quirk_at = now + Duration::from_secs_f64(delay_secs);
                self.next_llm_at = self.next_llm_at.max(now + Duration::from_secs(14));
                let mut roll = (self.rand_u64() % 12) as usize;
                let candidates = [
                    PetState::Walking,
                    PetState::Run,
                    PetState::Sniff,
                    PetState::Playing,
                    PetState::Spin,
                    PetState::Stretch,
                    PetState::Dig,
                    PetState::Shake,
                    PetState::Wave,
                    PetState::Roll,
                    PetState::Jumping,
                    PetState::Jumping,
                ];
                for _ in 0..4 {
                    let tag = format!("{:?}", candidates[roll]);
                    if !self.recent_actions.iter().rev().take(2).any(|r| r == &tag) {
                        break;
                    }
                    roll = (roll + 1) % candidates.len();
                }
                let chosen = candidates[roll];
                // Alternate cleanly between floor/perch actions and window-to-window jumps (~30% jump chance when windows exist)
                let jumped_recently = self
                    .recent_actions
                    .iter()
                    .rev()
                    .take(2)
                    .any(|r| r == "JumpToApp" || r == "Jumping");
                let has_window_rooms = desktop::list_open_windows(self.self_hwnd())
                    .iter()
                    .any(|w| self.window_has_headroom(w));

                if self.can_auto_sleep() && (self.rand_u64() % 100) < 20 {
                    self.pet.state = PetState::Sleeping;
                    self.bark.play_sigh();
                    let secs = 45 + (self.rand_u64() % 105);
                    self.play_until = Some(now + Duration::from_secs(secs));
                    self.recent_actions.push("Sleeping".into());
                    if self.recent_actions.len() > 5 {
                        self.recent_actions.remove(0);
                    }
                } else if has_window_rooms
                    && !jumped_recently
                    && (self.rand_u64() % 10) < 3
                    && self.jump_to_app("other", None, false)
                {
                    self.recent_actions.push("JumpToApp".into());
                    if self.recent_actions.len() > 5 {
                        self.recent_actions.remove(0);
                    }
                } else {
                    let mut pushed_tag = format!("{chosen:?}");
                    match chosen {
                        PetState::Jumping => {
                            if !jumped_recently && self.jump_to_app("other", None, false) {
                                pushed_tag = "JumpToApp".into();
                            } else {
                                self.pet.state = PetState::Stretch;
                                self.play_until = Some(now + Duration::from_millis(3400));
                                pushed_tag = "Stretch".into();
                            }
                        }
                        PetState::Walking | PetState::Run | PetState::Sniff => {
                            if self.perched_window.is_some() {
                                let perch_idle = [
                                    PetState::Stretch,
                                    PetState::Dig,
                                    PetState::Roll,
                                    PetState::Shake,
                                    PetState::Playing,
                                ];
                                let alt = perch_idle[(self.rand_u64() as usize) % perch_idle.len()];
                                self.pet.state = alt;
                                if alt == PetState::Playing {
                                    self.pet.toy = ToyKind::Ball;
                                }
                                self.play_until = Some(now + Duration::from_millis(3600));
                                pushed_tag = format!("{alt:?}");
                            } else if self.is_above_floor() {
                                self.fall_to_taskbar();
                            } else {
                                let go_right = (self.rand_u64() & 1) == 0;
                                self.roam_dx = if go_right { 1.0 } else { -1.0 };
                                self.roam_dy = 0.0;
                                let walk_ms = 2400 + (self.rand_u64() % 2400);
                                self.roam_until = Some(now + Duration::from_millis(walk_ms));
                                self.pet.state = chosen;
                                self.perched_window = None;
                                self.pet.facing_right = self.roam_dx >= 0.0;
                            }
                        }
                        PetState::Playing => {
                            self.pet.state = PetState::Playing;
                            self.pet.toy = if (self.rand_u64() & 1) == 0 {
                                ToyKind::Ball
                            } else {
                                ToyKind::Bone
                            };
                            self.play_until = Some(now + Duration::from_secs(5));
                        }
                        PetState::Sitting => {
                            self.pet.state = PetState::Sitting;
                            self.play_until = Some(now + Duration::from_secs(10));
                        }
                        _ => {
                            self.pet.state = chosen;
                            if chosen == PetState::Wave {
                                self.bark.play_yip();
                            }
                            self.play_until = Some(now + Duration::from_millis(3400));
                        }
                    }
                    self.recent_actions.push(pushed_tag);
                    if self.recent_actions.len() > 5 {
                        self.recent_actions.remove(0);
                    }
                }
            }

            // Real desktop-space jumping physics + 2D random wandering
            #[cfg(windows)]
            {
                let is_roaming = self.roam_until.is_some()
                    && !self.follow_cursor
                    && !self.left_down
                    && !self.pet.input_open
                    && !self.pet.thinking
                    && !self.cursor_over_pet
                    && matches!(
                        self.pet.state,
                        PetState::Walking | PetState::Run | PetState::Sniff
                    );
                let is_jumping =
                    self.jump_target.is_some() || self.jump_offset_y < 0.0 || self.jump_vel_y < 0.0;

                if is_roaming || is_jumping {
                    if let Some(w) = &self.window {
                        if let Ok(win_pos) = w.outer_position() {
                            let scale = w.scale_factor();
                            let dt_s = dt.as_secs_f64().min(0.05);

                            if let (Some((sx, sy)), Some((tx, ty))) =
                                (self.jump_start, self.jump_target)
                            {
                                // Distance-scaled parabolic leap across desktop & across monitors
                                let dist = ((tx - sx).powi(2) + (ty - sy).powi(2)).sqrt();
                                let is_drop =
                                    ty > sy + 40.0 * scale && (tx - sx).abs() < 160.0 * scale;
                                let dur_s = if is_drop {
                                    0.55
                                } else {
                                    (0.55 + dist / (1150.0 * scale.max(1.0))).clamp(0.65, 1.35)
                                };
                                let arc_h = if is_drop {
                                    65.0
                                } else {
                                    (150.0 + (dist / scale.max(1.0)) * 0.08).clamp(150.0, 280.0)
                                };
                                self.jump_progress = (self.jump_progress + dt_s / dur_s).min(1.0);
                                let t = self.jump_progress;
                                let nx = sx + (tx - sx) * t;
                                let ny = sy + (ty - sy) * t;
                                let arc = -(4.0 * t * (1.0 - t)) * arc_h * scale;
                                self.win_pos_f = Some((nx, ny));
                                w.set_outer_position(PhysicalPosition::new(
                                    nx.round() as i32,
                                    (ny + arc).round() as i32,
                                ));
                                if self.jump_progress >= 1.0 {
                                    self.jump_start = None;
                                    self.jump_target = None;
                                    self.jump_progress = 0.0;
                                    if let Some(then_st) = self.jump_then_state.take() {
                                        self.pet.state = then_st;
                                        let dur = if then_st == PetState::Sleeping {
                                            self.bark.play_sigh();
                                            self.recent_actions.push("Sleeping".into());
                                            if self.recent_actions.len() > 5 {
                                                self.recent_actions.remove(0);
                                            }
                                            let secs = 45 + (self.rand_u64() % 105);
                                            Duration::from_secs(secs)
                                        } else {
                                            Duration::from_millis(3600)
                                        };
                                        self.play_until = Some(now + dur);
                                    } else {
                                        self.pet.state = PetState::Idle;
                                    }
                                }
                            } else {
                                let (mut base_x, mut base_y) = self.win_pos_f.unwrap_or((
                                    win_pos.x as f64,
                                    win_pos.y as f64 - self.jump_offset_y,
                                ));

                                if is_roaming {
                                    let base_speed = match self.pet.state {
                                        PetState::Run => 255.0,
                                        PetState::Sniff => 65.0,
                                        _ => 130.0,
                                    };
                                    let speed = base_speed * scale;
                                    let cand_x = base_x + self.roam_dx * speed * dt_s;
                                    let cand_y = base_y + self.roam_dy * speed * dt_s;
                                    let cand_cx = cand_x + (WIN_W as f64 * 0.5) * scale;
                                    let cand_cy = cand_y + (WIN_H as f64 * 0.5) * scale;

                                    let dest_mon = w.available_monitors().find(|m| {
                                        let mp = m.position();
                                        let ms = m.size();
                                        cand_cx >= mp.x as f64
                                            && cand_cx < (mp.x + ms.width as i32) as f64
                                            && cand_cy >= mp.y as f64
                                            && cand_cy < (mp.y + ms.height as i32) as f64
                                    });

                                    if let Some(mon) = dest_mon {
                                        let mscale = mon.scale_factor();
                                        let mpos = mon.position();
                                        let msize = mon.size();
                                        let min_y = mpos.y as f64 + 40.0 * mscale;
                                        let max_y = (mpos.y + msize.height as i32) as f64
                                            - (WIN_H as f64 - 26.5) * mscale
                                            - 4.0 * mscale;
                                        base_x = cand_x;
                                        base_y = cand_y;
                                        if self.roam_dy.abs() < 0.01
                                            && self.perched_window.is_none()
                                        {
                                            // Smoothly match destination display bottom edge across different-height monitors
                                            base_y +=
                                                (max_y - base_y).clamp(-4.0 * mscale, 4.0 * mscale);
                                        }
                                        if base_y <= min_y {
                                            base_y = min_y;
                                            self.roam_dy = self.roam_dy.abs();
                                        } else if base_y >= max_y {
                                            base_y = max_y;
                                            self.roam_dy = -self.roam_dy.abs();
                                        }
                                    } else {
                                        // Hit an actual display edge or gap: bounce horizontally back into current display
                                        let _ = cand_cx;
                                        self.roam_dx = -self.roam_dx;
                                        if let Some(mon) = self
                                            .monitor_for_point(
                                                base_x + (WIN_W as f64 * 0.5) * scale,
                                                base_y + (WIN_H as f64 * 0.5) * scale,
                                            )
                                            .or_else(|| w.current_monitor())
                                        {
                                            let mscale = mon.scale_factor();
                                            let mpos = mon.position();
                                            let msize = mon.size();
                                            let min_x = mpos.x as f64;
                                            let max_x = (mpos.x + msize.width as i32) as f64
                                                - (WIN_W as f64 * mscale);
                                            base_x = base_x.clamp(min_x, max_x.max(min_x));
                                        }
                                    }
                                    self.pet.facing_right = self.roam_dx >= 0.0;
                                }

                                if is_jumping {
                                    self.jump_vel_y += 1650.0 * scale * dt_s;
                                    self.jump_offset_y += self.jump_vel_y * dt_s;
                                    if self.jump_offset_y >= 0.0 {
                                        self.jump_offset_y = 0.0;
                                        self.jump_vel_y = 0.0;
                                        if self.pet.state == PetState::Jumping {
                                            self.pet.state = PetState::Idle;
                                            self.play_until = None;
                                        }
                                    }
                                }

                                self.win_pos_f = Some((base_x, base_y));
                                w.set_outer_position(PhysicalPosition::new(
                                    base_x.round() as i32,
                                    (base_y + self.jump_offset_y).round() as i32,
                                ));
                            }
                        }
                    }
                }
            }

            if !self.pet.input_open && !self.pet.thinking {
                if let Some(until) = self.speech_until {
                    if now >= until {
                        self.speech_until = None;
                        self.pet.speech_text = None;
                        self.update_region(false);
                    }
                }
            }

            #[cfg(windows)]
            if self.follow_cursor
                && !self.left_down
                && !self.pet.input_open
                && !self.pet.thinking
                && !self.cursor_over_pet
                && !matches!(
                    self.pet.state,
                    PetState::Sitting
                        | PetState::Sleeping
                        | PetState::Thinking
                        | PetState::Confused
                        | PetState::Happy
                        | PetState::Barking
                        | PetState::Listening
                        | PetState::Jumping
                        | PetState::Playing
                )
            {
                if let Some(w) = &self.window {
                    if let (Some((gx, gy)), Ok(win_pos)) = (global_cursor_pos(), w.outer_position())
                    {
                        let scale = w.scale_factor();
                        let (cur_x, cur_y) = self
                            .win_pos_f
                            .unwrap_or((win_pos.x as f64, win_pos.y as f64));
                        let wolf_cx = cur_x + (WIN_W as f64 * 0.5) * scale;
                        let wolf_cy = cur_y + (WIN_H as f64 - 115.0) * scale;
                        let dx = gx as f64 - wolf_cx;
                        let dy = gy as f64 - wolf_cy;
                        let dist = (dx * dx + dy * dy).sqrt();

                        let start_dist = 145.0 * scale;
                        let stop_dist = 105.0 * scale;
                        let is_walking = self.pet.state == PetState::Walking;

                        if (is_walking && dist > stop_dist) || (!is_walking && dist > start_dist) {
                            self.pet.state = PetState::Walking;
                            self.pet.pet_frames = 0;
                            self.hover_frames = 0;
                            if dx.abs() > 8.0 * scale {
                                self.pet.facing_right = dx >= 0.0;
                            }
                            let step =
                                (195.0 * scale * dt.as_secs_f64().min(0.05)).min(dist - stop_dist);
                            if step > 0.25 {
                                let nx = cur_x + (dx / dist) * step;
                                let ny = cur_y + (dy / dist) * step;
                                self.win_pos_f = Some((nx, ny));
                                w.set_outer_position(PhysicalPosition::new(
                                    nx.round() as i32,
                                    ny.round() as i32,
                                ));
                            }
                        } else {
                            self.win_pos_f = None;
                            if is_walking {
                                self.pet.state = PetState::Idle;
                                self.pet.pant_frames = 120;
                            }
                        }
                        self.pet.look_x = (dx / (320.0 * scale)).clamp(-1.0, 1.0) as f32;
                        self.pet.look_y = (dy / (260.0 * scale)).clamp(-1.0, 1.0) as f32;
                    }
                }
            } else {
                self.win_pos_f = None;
            }

            self.pet.step_animation(dt.as_secs_f32().clamp(0.005, 0.1));

            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(
            self.last_tick + Duration::from_millis(tick_ms),
        ));
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        actions::log_to_file(&format!(
            "[app] event loop exiting pid={}",
            std::process::id()
        ));
    }
}

#[cfg(windows)]
fn global_cursor_pos() -> Option<(i32, i32)> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut pt = POINT { x: 0, y: 0 };
    unsafe {
        if GetCursorPos(&mut pt) != 0 {
            Some((pt.x, pt.y))
        } else {
            None
        }
    }
}

fn spawn_llm_worker(proxy: EventLoopProxy<UserEvent>) -> mpsc::UnboundedSender<LlmRequest> {
    let (tx, mut rx) = mpsc::unbounded_channel::<LlmRequest>();

    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("failed to build tokio runtime");

        rt.block_on(async move {
            let mut client = OllamaClient::from_env();
            eprintln!(
                "Minecraft Wolf Pet connected to Ollama at {} using model '{}'",
                client.base_url(),
                client.model_name()
            );
            client.warmup_mcp().await;

            let mut pending_req: Option<LlmRequest> = None;
            loop {
                let req = match pending_req.take() {
                    Some(r) => r,
                    None => match rx.recv().await {
                        Some(r) => r,
                        None => break,
                    },
                };
                match req {
                    LlmRequest::Chat {
                        mut gen,
                        mut text,
                        mut image_b64,
                        mut desktop_ctx,
                        mut auto_screen_read,
                    } => {
                        // Drain any newer Chat/ClearHistory queued while busy
                        let mut cleared = false;
                        while let Ok(queued) = rx.try_recv() {
                            match queued {
                                LlmRequest::Chat {
                                    gen: ng,
                                    text: nt,
                                    image_b64: ni,
                                    desktop_ctx: nd,
                                    auto_screen_read: na,
                                } => {
                                    gen = ng;
                                    text = nt;
                                    image_b64 = ni;
                                    desktop_ctx = nd;
                                    auto_screen_read = na;
                                    cleared = false;
                                }
                                LlmRequest::ClearHistory => {
                                    client.clear_chat_history();
                                    cleared = true;
                                }
                                LlmRequest::AutoDecide { .. } => {
                                    let _ = proxy.send_event(UserEvent::AutoDecision(Ok(Vec::new())));
                                }
                            }
                        }
                        if cleared {
                            continue;
                        }

                        let interrupted = {
                            actions::log_to_file(&format!(
                                "[worker] START Chat gen={gen} text={text:?}"
                            ));
                            let stream_proxy = proxy.clone();
                            let chat_fut = client.chat(
                                &text,
                                image_b64,
                                desktop_ctx,
                                auto_screen_read,
                                move |sent| {
                                    let _ = stream_proxy
                                        .send_event(UserEvent::LlmSentence(gen, sent));
                                },
                            );
                            tokio::pin!(chat_fut);
                            let mut next_interrupt: Option<LlmRequest> = None;
                            loop {
                                tokio::select! {
                                    res = &mut chat_fut => {
                                        match &res {
                                            Ok((r, _, _)) => actions::log_to_file(&format!(
                                                "[worker] FINISH Chat gen={gen} reply_len={}",
                                                r.len()
                                            )),
                                            Err(e) => actions::log_to_file(&format!(
                                                "[worker] ERROR Chat gen={gen} err={e}"
                                            )),
                                        }
                                        let _ = proxy.send_event(UserEvent::LlmReply(gen, res));
                                        break;
                                    }
                                    maybe_req = rx.recv() => {
                                        match maybe_req {
                                            Some(r @ LlmRequest::Chat { gen: next_gen, .. }) => {
                                                actions::log_to_file(&format!(
                                                    "[worker] INTERRUPT Chat gen={gen} by newer Chat gen={next_gen}"
                                                ));
                                                next_interrupt = Some(r);
                                                break;
                                            }
                                            Some(LlmRequest::ClearHistory) => {
                                                actions::log_to_file(&format!(
                                                    "[worker] INTERRUPT Chat gen={gen} by ClearHistory"
                                                ));
                                                next_interrupt = Some(LlmRequest::ClearHistory);
                                                break;
                                            }
                                            Some(LlmRequest::AutoDecide { .. }) => {
                                                let _ = proxy.send_event(UserEvent::AutoDecision(Ok(Vec::new())));
                                            }
                                            None => break,
                                        }
                                    }
                                }
                            }
                            next_interrupt
                        };
                        if let Some(newer) = interrupted {
                            client.rollback_incomplete_turn();
                            pending_req = Some(newer);
                        }
                    }
                    LlmRequest::ClearHistory => {
                        client.clear_chat_history();
                    }
                    LlmRequest::AutoDecide {
                        rooms,
                        recent,
                        state,
                        awake_secs,
                        work_mins,
                    } => {
                        let res = client
                            .decide_autonomous_action(&rooms, &recent, &state, awake_secs, work_mins)
                            .await;
                        let _ = proxy.send_event(UserEvent::AutoDecision(res));
                    }
                }
            }
        });
    });

    tx
}

#[cfg(windows)]
fn read_clipboard_text_win32() -> Option<String> {
    extern "system" {
        fn OpenClipboard(hwnd_new_owner: isize) -> i32;
        fn CloseClipboard() -> i32;
        fn GetClipboardData(u_format: u32) -> isize;
        fn GlobalLock(h_mem: isize) -> *const u16;
        fn GlobalUnlock(h_mem: isize) -> i32;
    }
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(0) == 0 {
            return None;
        }
        let mut res = None;
        let handle = GetClipboardData(CF_UNICODETEXT);
        if handle != 0 {
            let ptr = GlobalLock(handle);
            if !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 && len < 8192 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                res = Some(String::from_utf16_lossy(slice));
                GlobalUnlock(handle);
            }
        }
        CloseClipboard();
        res
    }
}

fn format_api_status(key: &str) -> String {
    let k = key.trim();
    if k.is_empty() {
        "NONE (CLIPBOARD)".into()
    } else if k.starts_with("AIza") {
        "GEMINI FREE READY".into()
    } else if k.starts_with("gsk_") {
        "GROQ FREE READY".into()
    } else {
        "API KEY READY".into()
    }
}

fn try_read_api_key_clipboard() -> Option<String> {
    let mut cb = arboard::Clipboard::new().ok()?;
    let txt = cb.get_text().ok()?.trim().to_string();
    if txt.len() >= 18
        && (txt.starts_with("AIza") || txt.starts_with("gsk_") || txt.starts_with("sk-"))
    {
        Some(txt)
    } else {
        None
    }
}

fn main() {
    std::panic::set_hook(Box::new(|info| {
        actions::log_to_file(&format!("PANIC: {info}"));
    }));
    actions::log_to_file(&format!("[app] Bruno starting pid={}", std::process::id()));

    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .build()
        .expect("failed to create event loop");

    let proxy = event_loop.create_proxy();
    let prompt_tx = spawn_llm_worker(proxy.clone());
    let mut app = App::new(prompt_tx, proxy);

    event_loop.run_app(&mut app).expect("event loop error");
}
