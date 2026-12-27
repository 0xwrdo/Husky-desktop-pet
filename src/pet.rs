use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::dog;
use crate::font::{self, GLYPH_H, GLYPH_W};
use crate::husky2d;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatEntry {
    pub is_user: bool,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DogStyle {
    Husky2D,
    Puppy3D,
}

impl DogStyle {
    pub fn from_str(s: &str) -> Option<Self> {
        let lower = s.trim().to_ascii_lowercase();
        if lower.contains("2d") || lower.contains("husky") || lower.contains("pixel") {
            Some(Self::Husky2D)
        } else if lower.contains("3d") || lower.contains("golden") || lower.contains("puppy") {
            Some(Self::Puppy3D)
        } else {
            None
        }
    }
}

/// Animation states for the 3D cartoon puppy desktop pet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PetState {
    Idle,
    Sitting,
    Walking,
    Listening,
    Barking,
    HeadTilt,
    Happy,
    Thinking,
    Confused,
    Sleeping,
    Jumping,
    Playing,
    Run,
    Spin,
    Stretch,
    Dig,
    Sniff,
    Shake,
    Wave,
    Roll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToyKind {
    None,
    Ball,
    Bone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessoryKind {
    None,
    Sunglasses,
    Crown,
    PartyHat,
}

impl AccessoryKind {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "none" | "off" | "remove" | "clear" => Some(Self::None),
            "sunglasses" | "shades" | "glasses" => Some(Self::Sunglasses),
            "crown" | "king" | "royal" => Some(Self::Crown),
            "party" | "partyhat" | "party_hat" | "hat" => Some(Self::PartyHat),
            _ => None,
        }
    }
}

impl PetState {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "idle" | "stand" | "standing" => Some(Self::Idle),
            "sit" | "sitting" | "stay" => Some(Self::Sitting),
            "walk" | "walking" | "patrol" => Some(Self::Walking),
            "listen" | "listening" => Some(Self::Listening),
            "bark" | "barking" | "woof" => Some(Self::Barking),
            "tilt" | "headtilt" | "head_tilt" | "curious" => Some(Self::HeadTilt),
            "happy" | "celebrate" => Some(Self::Happy),
            "think" | "thinking" => Some(Self::Thinking),
            "confused" | "puzzled" => Some(Self::Confused),
            "sleep" | "sleeping" | "sleepy" => Some(Self::Sleeping),
            "jump" | "jumping" | "hop" | "bounce" => Some(Self::Jumping),
            "play" | "playing" | "fetch" | "ball" | "bone" => Some(Self::Playing),
            "run" | "running" | "zoomies" | "sprint" => Some(Self::Run),
            "spin" | "spinning" | "chase" => Some(Self::Spin),
            "stretch" | "bow" => Some(Self::Stretch),
            "dig" | "digging" | "scratch" => Some(Self::Dig),
            "sniff" | "sniffing" => Some(Self::Sniff),
            "shake" | "shaking" => Some(Self::Shake),
            "wave" | "waving" | "hello" | "hi" | "beg" => Some(Self::Wave),
            "roll" | "rolling" | "rollover" | "belly" => Some(Self::Roll),
            _ => None,
        }
    }
}

/// Collar dye colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollarColor {
    Red,
    Blue,
    Green,
    Yellow,
    Purple,
    Orange,
    Cyan,
    Pink,
    White,
    Black,
}

impl CollarColor {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "red" => Some(Self::Red),
            "blue" => Some(Self::Blue),
            "green" | "lime" => Some(Self::Green),
            "yellow" => Some(Self::Yellow),
            "purple" | "magenta" => Some(Self::Purple),
            "orange" => Some(Self::Orange),
            "cyan" | "aqua" | "teal" => Some(Self::Cyan),
            "pink" => Some(Self::Pink),
            "white" => Some(Self::White),
            "black" => Some(Self::Black),
            _ => None,
        }
    }

    pub fn argb(self) -> (u32, u32) {
        match self {
            Self::Red => (0xFF_D93829, 0xFF_9B2217),
            Self::Blue => (0xFF_3B6CE6, 0xFF_2546A3),
            Self::Green => (0xFF_48B53E, 0xFF_2D7D26),
            Self::Yellow => (0xFF_F2C938, 0xFF_BA941A),
            Self::Purple => (0xFF_9C4DCC, 0xFF_6A2E91),
            Self::Orange => (0xFF_ED7A24, 0xFF_B05110),
            Self::Cyan => (0xFF_1F8F8A, 0xFF_14635F),
            Self::Pink => (0xFF_EB75A6, 0xFF_B34B77),
            Self::White => (0xFF_F2F4F7, 0xFF_B9C0C9),
            Self::Black => (0xFF_2B2E36, 0xFF_17191E),
        }
    }
}

/// Bounding box in physical window coordinates for hit-testing (click-through transparency).
#[derive(Debug, Clone, Copy)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn contains(&self, px: f64, py: f64) -> bool {
        px >= self.x as f64
            && px <= (self.x + self.w) as f64
            && py >= self.y as f64
            && py <= (self.y + self.h) as f64
    }
}

pub struct PetRenderer {
    pub state: PetState,
    pub collar: CollarColor,
    pub facing_right: bool,
    pub frame: u64,
    pub speech_text: Option<String>,
    pub chat_history: Vec<ChatEntry>,
    pub chat_scroll: usize,
    pub voice_enabled: bool,
    pub wake_enabled: bool,
    pub voice_listening: bool,
    pub continuous_mic: bool,
    pub auto_screen_read: bool,
    pub settings_open: bool,
    pub orb_mode: bool,
    pub attach_ctx: bool,
    pub attach_img_b64: Option<String>,
    pub mic_devices: Vec<(i32, String)>,
    pub mic_idx: usize,
    pub speaker_voices: Vec<&'static str>,
    pub speaker_voice_idx: usize,
    pub speech_speeds: Vec<f32>,
    pub speech_speed_idx: usize,
    pub use_free_api: bool,
    pub free_api_status: String,
    pub approval_prompts: bool,
    pub input_open: bool,
    pub input_text: String,
    pub thinking: bool,
    pub sit_frames: u32,
    pub pet_frames: u32,
    pub typing_frames: u32,
    pub pant_frames: u32,
    pub look_x: f32,
    pub look_y: f32,
    pub toy: ToyKind,
    pub accessory: AccessoryKind,
    pub style: DogStyle,
    pub anim_pose: dog::AnimPose,
}

impl PetRenderer {
    pub fn new() -> Self {
        let state = PetState::Idle;
        let initial_input = dog::PoseInput {
            state,
            frame: 0,
            right: false,
            thinking: false,
            asleep: false,
            petting: false,
            typing: false,
            panting: false,
            look_x: 0.0,
            look_y: 0.0,
        };
        Self {
            state,
            collar: CollarColor::Red,
            facing_right: false,
            frame: 0,
            speech_text: Some("Hi Raunak! How may I help you today?".into()),
            chat_history: load_chat_history(),
            chat_scroll: 0,
            voice_enabled: true,
            wake_enabled: true,
            voice_listening: false,
            continuous_mic: true,
            auto_screen_read: true,
            settings_open: false,
            orb_mode: false,
            attach_ctx: true,
            attach_img_b64: None,
            mic_devices: vec![(-1, "Default Mic".into())],
            mic_idx: 0,
            speaker_voices: vec![
                "af_heart",
                "af_bella",
                "af_nova",
                "af_sarah",
                "af_sky",
                "am_adam",
                "am_michael",
            ],
            speaker_voice_idx: 0,
            speech_speeds: vec![0.88, 1.05, 1.25],
            speech_speed_idx: 1,
            use_free_api: false,
            free_api_status: "NONE (CLIPBOARD)".into(),
            approval_prompts: true,
            input_open: false,
            input_text: String::new(),
            thinking: false,
            sit_frames: 0,
            pet_frames: 0,
            typing_frames: 0,
            pant_frames: 0,
            look_x: 0.0,
            look_y: 0.0,
            toy: ToyKind::None,
            accessory: AccessoryKind::None,
            style: DogStyle::Husky2D,
            anim_pose: dog::target_pose(&initial_input),
        }
    }

    pub fn step_animation(&mut self, dt_secs: f32) {
        let asleep = self.state == PetState::Sleeping
            || (self.state == PetState::Sitting && self.sit_frames > 1800);
        let input = dog::PoseInput {
            state: self.state,
            frame: self.frame,
            right: self.facing_right,
            thinking: self.thinking || self.state == PetState::Thinking,
            asleep,
            petting: self.pet_frames > 0,
            typing: self.typing_frames > 0,
            panting: self.pant_frames > 0,
            look_x: self.look_x,
            look_y: self.look_y,
        };
        let target = dog::target_pose(&input);
        self.anim_pose = dog::blend_pose(&self.anim_pose, &target, dt_secs, 10.0);
    }

    pub fn push_chat_message(&mut self, is_user: bool, text: impl Into<String>) {
        let t = text.into().trim().to_string();
        if t.is_empty() {
            return;
        }
        self.chat_history.push(ChatEntry { is_user, text: t });
        if self.chat_history.len() > 60 {
            let excess = self.chat_history.len() - 60;
            self.chat_history.drain(0..excess);
        }
        self.chat_scroll = 0;
        save_chat_history(&self.chat_history);
    }

    pub fn clear_chat_history(&mut self) {
        self.chat_history.clear();
        self.chat_scroll = 0;
        save_chat_history(&self.chat_history);
    }

    pub fn scroll_chat(&mut self, delta_up: i32) {
        if delta_up > 0 {
            self.chat_scroll = self.chat_scroll.saturating_add(delta_up as usize);
        } else {
            self.chat_scroll = self.chat_scroll.saturating_sub((-delta_up) as usize);
        }
    }

    pub fn chat_panel_rect(&self, win_w: i32, dpi_scale: f32) -> Rect {
        let s = dpi_scale.max(1.0);
        let pad = (12.0 * s).round() as i32;
        let h = if self.settings_open { 306.0 } else { 236.0 };
        Rect {
            x: pad,
            y: if self.settings_open {
                (4.0 * s).round() as i32
            } else {
                (8.0 * s).round() as i32
            },
            w: (win_w - pad * 2).max(120),
            h: (h * s).round() as i32,
        }
    }

    pub fn input_bar_rect(&self, win_w: i32, dpi_scale: f32) -> Rect {
        let s = dpi_scale.max(1.0);
        let pad = (12.0 * s).round() as i32;
        Rect {
            x: pad,
            y: (250.0 * s).round() as i32,
            w: (win_w - pad * 2).max(120),
            h: (34.0 * s).round() as i32,
        }
    }

    pub fn new_chat_rect(&self, win_w: i32, dpi_scale: f32) -> Rect {
        let s = dpi_scale.max(1.0);
        let panel = self.chat_panel_rect(win_w, dpi_scale);
        let bw = (44.0 * s).round() as i32;
        let bh = (20.0 * s).round() as i32;
        Rect {
            x: panel.x + panel.w - bw - (6.0 * s).round() as i32,
            y: panel.y + (3.0 * s).round() as i32,
            w: bw,
            h: bh,
        }
    }

    pub fn set_btn_rect(&self, win_w: i32, dpi_scale: f32) -> Rect {
        let s = dpi_scale.max(1.0);
        let nb = self.new_chat_rect(win_w, dpi_scale);
        let bw = (48.0 * s).round() as i32;
        Rect {
            x: nb.x - bw - (5.0 * s).round() as i32,
            y: nb.y,
            w: bw,
            h: nb.h,
        }
    }

    pub fn orb_btn_rect(&self, win_w: i32, dpi_scale: f32) -> Rect {
        let s = dpi_scale.max(1.0);
        let sb = self.set_btn_rect(win_w, dpi_scale);
        let bw = (48.0 * s).round() as i32;
        Rect {
            x: sb.x - bw - (5.0 * s).round() as i32,
            y: sb.y,
            w: bw,
            h: sb.h,
        }
    }

    pub fn settings_row_rects(&self, win_w: i32, dpi_scale: f32) -> Vec<Rect> {
        let s = dpi_scale.max(1.0);
        let panel = self.chat_panel_rect(win_w, dpi_scale);
        let hdr_h = (24.0 * s).round() as i32;
        let sec_h = (12.0 * s).round() as i32;
        let row_h = (16.0 * s).round() as i32;
        let gap = (2.0 * s).round() as i32;
        let rx = panel.x + (10.0 * s).round() as i32;
        let rw = panel.w - (20.0 * s).round() as i32;
        let mut y = panel.y + hdr_h + (4.0 * s).round() as i32;
        let mut out = Vec::with_capacity(12);
        for group_count in [3usize, 3usize, 3usize, 3usize] {
            y += sec_h;
            for _ in 0..group_count {
                out.push(Rect {
                    x: rx,
                    y,
                    w: rw,
                    h: row_h,
                });
                y += row_h + gap;
            }
            y += (2.0 * s).round() as i32;
        }
        out
    }

    pub fn orb_center_rect(&self, win_w: i32, dpi_scale: f32) -> Rect {
        let s = dpi_scale.max(1.0);
        let panel = self.chat_panel_rect(win_w, dpi_scale);
        let sz = (96.0 * s).round() as i32;
        Rect {
            x: panel.x + (panel.w - sz) / 2,
            y: panel.y + (54.0 * s).round() as i32,
            w: sz,
            h: sz,
        }
    }

    /// Returns interactive hit-test rectangles in physical window pixels so transparent areas remain click-through.
    pub fn interactive_rects(&self, win_w: i32, win_h: i32, dpi_scale: f32) -> Vec<Rect> {
        let s = dpi_scale.max(1.0);
        let mut rects = Vec::new();
        rects.push(self.wolf_rect(win_w, win_h, dpi_scale));

        let pad = (12.0 * s).round() as i32;
        if self.input_open {
            rects.push(self.chat_panel_rect(win_w, dpi_scale));
            if !self.settings_open {
                rects.push(self.input_bar_rect(win_w, dpi_scale));
            }
        } else if self.speech_text.is_some() {
            rects.push(Rect {
                x: pad,
                y: (8.0 * s).round() as i32,
                w: win_w - pad * 2,
                h: (92.0 * s).round() as i32,
            });
        }
        rects
    }

    pub fn wolf_rect(&self, win_w: i32, win_h: i32, dpi_scale: f32) -> Rect {
        let s = dpi_scale.max(1.0);
        let top_reserved = (win_h - (232.0 * s).round() as i32).max((136.0 * s).round() as i32);
        let pad_x = (12.0 * s).round() as i32;
        let wolf_w = (win_w - pad_x * 2).max(160);
        let wolf_h = (win_h - top_reserved).max(140);
        Rect {
            x: pad_x,
            y: top_reserved,
            w: wolf_w,
            h: wolf_h,
        }
    }

    pub fn petting_rect(&self, win_w: i32, win_h: i32, dpi_scale: f32) -> Rect {
        let s = dpi_scale.max(1.0);
        let wolf_w = (win_w as f32 * 0.36).round() as i32;
        let wolf_h = (195.0 * s).round() as i32;
        Rect {
            x: (win_w - wolf_w) / 2,
            y: (win_h - wolf_h - (10.0 * s).round() as i32).max(0),
            w: wolf_w,
            h: wolf_h,
        }
    }

    /// Render the entire transparent overlay into an ARGB `u32` buffer.
    pub fn render(&self, buf: &mut [u32], width: usize, height: usize, dpi_scale: f32) {
        buf.fill(0x00_000000);
        let s = dpi_scale.max(1.0);
        let pad = (14.0 * s).round() as usize;
        let box_w = width.saturating_sub(pad * 2);

        if self.input_open {
            let panel_r = self.chat_panel_rect(width as i32, s);
            if self.settings_open {
                self.draw_settings_panel(
                    buf,
                    width,
                    height,
                    panel_r.x as usize,
                    panel_r.y as usize,
                    panel_r.w as usize,
                    panel_r.h as usize,
                    s,
                );
            } else if self.orb_mode {
                self.draw_voice_orb_panel(
                    buf,
                    width,
                    height,
                    panel_r.x as usize,
                    panel_r.y as usize,
                    panel_r.w as usize,
                    panel_r.h as usize,
                    s,
                );
            } else {
                self.draw_chat_history_panel(
                    buf,
                    width,
                    height,
                    panel_r.x as usize,
                    panel_r.y as usize,
                    panel_r.w as usize,
                    panel_r.h as usize,
                    s,
                );
            }

            if !self.settings_open {
                let bar_y = (250.0 * s).round() as usize;
                let bar_h = (34.0 * s).round() as usize;
                self.draw_input_box(buf, width, height, pad, bar_y, box_w, bar_h, s);
            }
        } else if let Some(ref text) = self.speech_text {
            // Compact floating speech bubble when chat panel is closed
            let bubble_h = (90.0 * s).round() as usize;
            let bubble_y = (8.0 * s).round() as usize;
            self.draw_speech_bubble(buf, width, height, pad, bubble_y, box_w, bubble_h, s, text);
        }

        // Pet sprite (fixed 10.0 * s scale so husky size stays identical regardless of chat headroom)
        let cx = width as f32 * 0.5;
        let ground = height as f32 - 34.0 * s;
        let dog_scale = (400.0 * s * 0.025).clamp(7.0, 26.0);
        let collar = self.collar.argb().0 & 0x00FF_FFFF;
        match self.style {
            DogStyle::Husky2D => husky2d::draw(
                buf,
                width,
                height,
                cx,
                ground,
                dog_scale,
                &husky2d::HuskyInput {
                    state: self.state,
                    collar,
                    frame: self.frame,
                    right: self.facing_right,
                    thinking: self.thinking || self.state == PetState::Thinking,
                    asleep: self.is_asleep(),
                    petting: self.pet_frames > 0,
                    typing: self.typing_frames > 0,
                    panting: self.pant_frames > 0,
                    toy: self.toy,
                    accessory: self.accessory,
                },
            ),
            DogStyle::Puppy3D => dog::draw(
                buf,
                width,
                height,
                cx,
                ground,
                dog_scale,
                &self.anim_pose,
                collar,
                self.toy,
                self.accessory,
                self.is_asleep(),
                self.frame,
            ),
        }
    }

    fn is_asleep(&self) -> bool {
        self.state == PetState::Sleeping
            || (self.state == PetState::Sitting && self.sit_frames > 1800)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_chat_history_panel(
        &self,
        buf: &mut [u32],
        win_w: usize,
        win_h: usize,
        x: usize,
        y: usize,
        w: usize,
        h: usize,
        s: f32,
    ) {
        let border = (2.0 * s).round().max(2.0) as i32;
        fill_rect(
            buf,
            win_w,
            win_h,
            x as i32,
            y as i32,
            w as i32,
            h as i32,
            0xEC_111622,
        );
        draw_border(
            buf,
            win_w,
            win_h,
            x as i32,
            y as i32,
            w as i32,
            h as i32,
            border,
            0xFF_334155,
        );

        // Header bar
        let hdr_h = (26.0 * s).round() as usize;
        fill_rect(
            buf,
            win_w,
            win_h,
            x as i32,
            y as i32,
            w as i32,
            hdr_h as i32,
            0xF5_182132,
        );
        fill_rect(
            buf,
            win_w,
            win_h,
            x as i32,
            (y + hdr_h) as i32,
            w as i32,
            1,
            0xFF_334155,
        );
        let h_scale = (1.3 * s).round().max(1.0) as usize;
        let hdr_title = if self.chat_history.is_empty() {
            "BRUNO".to_string()
        } else {
            format!("BRUNO ({})", self.chat_history.len())
        };
        draw_text(
            buf,
            win_w,
            win_h,
            x + (10.0 * s) as usize,
            y + (hdr_h.saturating_sub(GLYPH_H * h_scale)) / 2,
            h_scale,
            &hdr_title,
            0xFF_93C5FD,
        );

        // Live 24/7 mic indicator dot + minimal header buttons: [ORB] [SET] [NEW]
        let dot_col = if self.voice_listening {
            0xFF_F43F5E
        } else if self.continuous_mic {
            0xFF_10B981
        } else {
            0xFF_64748B
        };
        let dot_sz = (7.0 * s).round().max(5.0) as i32;
        let dot_x =
            (x + (12.0 * s) as usize + hdr_title.chars().count() * (GLYPH_W + 1) * h_scale + 4)
                as i32;
        let dot_y = (y + hdr_h / 2) as i32 - dot_sz / 2;
        fill_rect(buf, win_w, win_h, dot_x, dot_y, dot_sz, dot_sz, dot_col);

        let btn_scale = (1.1 * s).round().max(1.0) as usize;
        let ob = self.orb_btn_rect(win_w as i32, s);
        draw_header_btn(
            buf,
            win_w,
            win_h,
            &ob,
            s,
            btn_scale,
            0xFF_312E81,
            0xFF_6366F1,
            if self.orb_mode { "CHAT" } else { "ORB" },
        );

        let sb = self.set_btn_rect(win_w as i32, s);
        draw_header_btn(
            buf,
            win_w,
            win_h,
            &sb,
            s,
            btn_scale,
            if self.settings_open {
                0xFF_065F46
            } else {
                0xFF_1E293B
            },
            0xFF_475569,
            if self.settings_open { "BACK" } else { "SET" },
        );

        let nb = self.new_chat_rect(win_w as i32, s);
        draw_header_btn(
            buf,
            win_w,
            win_h,
            &nb,
            s,
            btn_scale,
            0xFF_1E293B,
            0xFF_475569,
            "NEW",
        );

        // Build wrapped lines across conversation history
        let font_scale = (1.6 * s).round().max(1.0) as usize;
        let char_adv = (GLYPH_W + 1) * font_scale;
        let line_h = (GLYPH_H + 3) * font_scale;
        let pad_x = (10.0 * s).round() as usize;
        let body_y0 = y + hdr_h + (8.0 * s).round() as usize;
        let body_h = h.saturating_sub(hdr_h + (14.0 * s).round() as usize);
        let inner_w = w.saturating_sub(pad_x * 2 + (16.0 * s).round() as usize);
        let max_chars = (inner_w / char_adv.max(1)).max(8);

        struct ChatRow {
            is_user: bool,
            has_prefix: bool,
            text: String,
        }
        let mut rows: Vec<ChatRow> = Vec::new();
        if self.chat_history.is_empty() && !self.thinking {
            for (li, line) in wrap_text(
                "BRUNO: HI RAUNAK! HOW MAY I HELP YOU TODAY?",
                max_chars,
                usize::MAX,
            )
            .into_iter()
            .enumerate()
            {
                rows.push(ChatRow {
                    is_user: false,
                    has_prefix: li == 0,
                    text: line,
                });
            }
        } else {
            for entry in &self.chat_history {
                let prefix = if entry.is_user { "YOU: " } else { "BRUNO: " };
                let full = format!("{prefix}{}", entry.text);
                for (li, line) in wrap_text(&full, max_chars, usize::MAX)
                    .into_iter()
                    .enumerate()
                {
                    rows.push(ChatRow {
                        is_user: entry.is_user,
                        has_prefix: li == 0,
                        text: line,
                    });
                }
                rows.push(ChatRow {
                    is_user: entry.is_user,
                    has_prefix: false,
                    text: String::new(),
                });
            }
            if self.thinking {
                rows.push(ChatRow {
                    is_user: false,
                    has_prefix: true,
                    text: "BRUNO: THINKING...".into(),
                });
            }
        }

        let vis_lines = (body_h / line_h.max(1)).max(1);
        let total = rows.len();
        let max_scroll = total.saturating_sub(vis_lines);
        let scroll_from_bottom = self.chat_scroll.min(max_scroll);
        let start = total.saturating_sub(vis_lines + scroll_from_bottom);
        let end = (start + vis_lines).min(total);

        let bar_w = (3.0 * s).round().max(2.0) as i32;
        let card_x = (x + (6.0 * s).round() as usize) as i32;
        let card_w = w.saturating_sub((16.0 * s).round() as usize) as i32;

        for (i, row) in rows[start..end].iter().enumerate() {
            if row.text.is_empty() {
                continue;
            }
            let py = body_y0 + i * line_h;
            let (card_bg, accent, body_col) = if row.is_user {
                (0xE8_142235, 0xFF_38BDF8, 0xFF_E0F2FE)
            } else {
                (0xE8_1A192B, 0xFF_F472B6, 0xFF_F1F5F9)
            };
            fill_rect(
                buf,
                win_w,
                win_h,
                card_x,
                py as i32 - 2,
                card_w,
                line_h as i32,
                card_bg,
            );
            fill_rect(
                buf,
                win_w,
                win_h,
                card_x,
                py as i32 - 2,
                bar_w,
                line_h as i32,
                accent,
            );

            let tx = x + pad_x + (4.0 * s).round() as usize;
            if row.has_prefix {
                let prefix = if row.is_user { "YOU: " } else { "BRUNO: " };
                if let Some(rest) = row.text.strip_prefix(prefix) {
                    draw_text(buf, win_w, win_h, tx, py, font_scale, prefix, accent);
                    let rest_x = tx + prefix.chars().count() * char_adv;
                    draw_text(buf, win_w, win_h, rest_x, py, font_scale, rest, body_col);
                    continue;
                }
            }
            draw_text(buf, win_w, win_h, tx, py, font_scale, &row.text, body_col);
        }

        // Scrollbar indicator when history exceeds view height
        if total > vis_lines {
            let sb_x = (x + w - (7.0 * s).round() as usize) as i32;
            let sb_y = body_y0 as i32;
            let sb_h = body_h as i32;
            fill_rect(
                buf,
                win_w,
                win_h,
                sb_x,
                sb_y,
                (4.0 * s).round().max(2.0) as i32,
                sb_h,
                0xFF_1E293B,
            );
            let thumb_h = ((vis_lines as f32 / total as f32) * sb_h as f32)
                .round()
                .max(14.0) as i32;
            let frac = if max_scroll == 0 {
                1.0
            } else {
                1.0 - (scroll_from_bottom as f32 / max_scroll as f32)
            };
            let thumb_y = sb_y + ((sb_h - thumb_h) as f32 * frac).round() as i32;
            fill_rect(
                buf,
                win_w,
                win_h,
                sb_x,
                thumb_y,
                (4.0 * s).round().max(2.0) as i32,
                thumb_h,
                0xFF_4CC9F0,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_voice_orb_panel(
        &self,
        buf: &mut [u32],
        win_w: usize,
        win_h: usize,
        x: usize,
        y: usize,
        w: usize,
        h: usize,
        s: f32,
    ) {
        let border = (2.0 * s).round().max(2.0) as i32;
        fill_rect(
            buf,
            win_w,
            win_h,
            x as i32,
            y as i32,
            w as i32,
            h as i32,
            0xEC_0D1320,
        );
        draw_border(
            buf,
            win_w,
            win_h,
            x as i32,
            y as i32,
            w as i32,
            h as i32,
            border,
            0xFF_334155,
        );

        let hdr_h = (26.0 * s).round() as usize;
        fill_rect(
            buf,
            win_w,
            win_h,
            x as i32,
            y as i32,
            w as i32,
            hdr_h as i32,
            0xF5_182132,
        );
        fill_rect(
            buf,
            win_w,
            win_h,
            x as i32,
            (y + hdr_h) as i32,
            w as i32,
            1,
            0xFF_334155,
        );
        let h_scale = (1.3 * s).round().max(1.0) as usize;
        draw_text(
            buf,
            win_w,
            win_h,
            x + (10.0 * s) as usize,
            y + (hdr_h.saturating_sub(GLYPH_H * h_scale)) / 2,
            h_scale,
            "BRUNO ORB",
            0xFF_93C5FD,
        );

        let dot_col = if self.voice_listening {
            0xFF_F43F5E
        } else if self.continuous_mic {
            0xFF_10B981
        } else {
            0xFF_64748B
        };
        let dot_sz = (7.0 * s).round().max(5.0) as i32;
        let dot_x =
            (x + (12.0 * s) as usize + "BRUNO ORB".chars().count() * (GLYPH_W + 1) * h_scale + 4)
                as i32;
        let dot_y = (y + hdr_h / 2) as i32 - dot_sz / 2;
        fill_rect(buf, win_w, win_h, dot_x, dot_y, dot_sz, dot_sz, dot_col);

        let btn_scale = (1.1 * s).round().max(1.0) as usize;
        let ob = self.orb_btn_rect(win_w as i32, s);
        draw_header_btn(
            buf,
            win_w,
            win_h,
            &ob,
            s,
            btn_scale,
            0xFF_312E81,
            0xFF_6366F1,
            "CHAT",
        );
        let sb = self.set_btn_rect(win_w as i32, s);
        draw_header_btn(
            buf,
            win_w,
            win_h,
            &sb,
            s,
            btn_scale,
            0xFF_1E293B,
            0xFF_475569,
            "SET",
        );
        let nb = self.new_chat_rect(win_w as i32, s);
        draw_header_btn(
            buf,
            win_w,
            win_h,
            &nb,
            s,
            btn_scale,
            0xFF_1E293B,
            0xFF_475569,
            "NEW",
        );

        // Animated glowing Voice Orb
        let orb = self.orb_center_rect(win_w as i32, s);
        let ocx = orb.x + orb.w / 2;
        let ocy = orb.y + orb.h / 2;
        let pulse = ((self.frame as f32 * 0.14).sin() * 4.0 * s) as i32;
        let base_r = (orb.w / 2)
            + if self.voice_listening || self.thinking {
                pulse
            } else {
                pulse / 2
            };
        let (r0, g0, b0) = if self.voice_listening {
            (244u32, 63u32, 94u32)
        } else if self.thinking {
            (168u32, 85u32, 247u32)
        } else {
            (56u32, 189u32, 248u32)
        };
        let rad = base_r.max(12);
        for dy in -rad..=rad {
            let py = ocy + dy;
            if py < 0 || py >= win_h as i32 {
                continue;
            }
            for dx in -rad..=rad {
                let px = ocx + dx;
                if px < 0 || px >= win_w as i32 {
                    continue;
                }
                let d2 = (dx * dx + dy * dy) as f32 / (rad * rad) as f32;
                if d2 <= 1.0 {
                    let glow = (1.0 - d2).powf(1.35);
                    let rr = (18 + (r0 as f32 * glow) as u32).min(255);
                    let gg = (24 + (g0 as f32 * glow) as u32).min(255);
                    let bb = (38 + (b0 as f32 * glow) as u32).min(255);
                    buf[py as usize * win_w + px as usize] =
                        0xFF00_0000 | (rr << 16) | (gg << 8) | bb;
                }
            }
        }

        let st_lbl = if self.voice_listening {
            "LISTENING... (CLICK ORB FOR FULL CHAT)"
        } else if self.thinking {
            "THINKING... (TAP OR TYPE TO INTERRUPT)"
        } else if let Some(last) = self.chat_history.last() {
            last.text.as_str()
        } else {
            "SAY 'BRUNO' OR CLICK MIC - TAP ORB FOR FULL VIEW"
        };
        let f_sc = (1.4 * s).round().max(1.0) as usize;
        let max_c = (w.saturating_sub(24) / ((GLYPH_W + 1) * f_sc).max(1)).max(10);
        let lines = wrap_text(st_lbl, max_c, 2);
        let line_h = (GLYPH_H + 3) * f_sc;
        let sy = (orb.y + orb.h + (14.0 * s).round() as i32).max(0) as usize;
        for (i, ln) in lines.iter().enumerate() {
            let lw = ln.chars().count() * (GLYPH_W + 1) * f_sc;
            let lx = x + w.saturating_sub(lw) / 2;
            draw_text(
                buf,
                win_w,
                win_h,
                lx,
                sy + i * line_h,
                f_sc,
                ln,
                0xFF_E2E8F0,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_settings_panel(
        &self,
        buf: &mut [u32],
        win_w: usize,
        win_h: usize,
        x: usize,
        y: usize,
        w: usize,
        h: usize,
        s: f32,
    ) {
        let border = (2.0 * s).round().max(2.0) as i32;
        fill_rect(
            buf,
            win_w,
            win_h,
            x as i32,
            y as i32,
            w as i32,
            h as i32,
            0xF0_0E1420,
        );
        draw_border(
            buf,
            win_w,
            win_h,
            x as i32,
            y as i32,
            w as i32,
            h as i32,
            border,
            0xFF_334155,
        );

        let hdr_h = (26.0 * s).round() as usize;
        fill_rect(
            buf,
            win_w,
            win_h,
            x as i32,
            y as i32,
            w as i32,
            hdr_h as i32,
            0xF5_182132,
        );
        fill_rect(
            buf,
            win_w,
            win_h,
            x as i32,
            (y + hdr_h) as i32,
            w as i32,
            1,
            0xFF_334155,
        );
        let h_scale = (1.3 * s).round().max(1.0) as usize;
        draw_text(
            buf,
            win_w,
            win_h,
            x + (10.0 * s) as usize,
            y + (hdr_h.saturating_sub(GLYPH_H * h_scale)) / 2,
            h_scale,
            "BRUNO SETTINGS",
            0xFF_93C5FD,
        );

        let btn_scale = (1.1 * s).round().max(1.0) as usize;
        let ob = self.orb_btn_rect(win_w as i32, s);
        draw_header_btn(
            buf,
            win_w,
            win_h,
            &ob,
            s,
            btn_scale,
            0xFF_312E81,
            0xFF_6366F1,
            if self.orb_mode { "CHAT" } else { "ORB" },
        );
        let sb = self.set_btn_rect(win_w as i32, s);
        draw_header_btn(
            buf,
            win_w,
            win_h,
            &sb,
            s,
            btn_scale,
            0xFF_065F46,
            0xFF_10B981,
            "BACK",
        );
        let nb = self.new_chat_rect(win_w as i32, s);
        draw_header_btn(
            buf,
            win_w,
            win_h,
            &nb,
            s,
            btn_scale,
            0xFF_1E293B,
            0xFF_475569,
            "NEW",
        );

        let rows = self.settings_row_rects(win_w as i32, s);
        let mic_name = self
            .mic_devices
            .get(self.mic_idx)
            .map(|(_, n)| n.to_ascii_uppercase())
            .unwrap_or_else(|| "DEFAULT MIC".into());
        let voice_name = self
            .speaker_voices
            .get(self.speaker_voice_idx)
            .copied()
            .unwrap_or("af_heart")
            .to_ascii_uppercase();
        let speed_val = self
            .speech_speeds
            .get(self.speech_speed_idx)
            .copied()
            .unwrap_or(1.05);
        let snap_lbl = if self.attach_img_b64.is_some() {
            "ATTACHED (CLICK CLEAR)"
        } else {
            "CAPTURE & ATTACH"
        };

        let items: [(&str, String, bool); 12] = [
            (
                "24/7 MIC & CUT-OFF",
                if self.continuous_mic {
                    "ON".into()
                } else {
                    "OFF".into()
                },
                self.continuous_mic,
            ),
            (
                "WAKE WORD (BRUNO)",
                if self.wake_enabled {
                    "REQUIRED".into()
                } else {
                    "OPEN MIC".into()
                },
                self.wake_enabled,
            ),
            ("MIC INPUT DEVICE", mic_name, true),
            (
                "SPEAKER OUTPUT",
                if self.voice_enabled {
                    "ON".into()
                } else {
                    "OFF".into()
                },
                self.voice_enabled,
            ),
            ("SPEAKER VOICE", voice_name, self.voice_enabled),
            (
                "VOICE SPEED",
                format!("{speed_val:.2}X"),
                self.voice_enabled,
            ),
            (
                "WINDOW CONTEXT",
                if self.attach_ctx {
                    "ON".into()
                } else {
                    "OFF".into()
                },
                self.attach_ctx,
            ),
            (
                "AUTO READ DISPLAY",
                if self.auto_screen_read {
                    "ON".into()
                } else {
                    "OFF".into()
                },
                self.auto_screen_read,
            ),
            ("SCREENSHOT", snap_lbl.into(), self.attach_img_b64.is_some()),
            (
                "AI BRAIN MODE",
                if self.use_free_api {
                    "FREE API (HYBRID)".into()
                } else {
                    "LOCAL (FREE)".into()
                },
                self.use_free_api,
            ),
            (
                "PASTE FREE API KEY",
                self.free_api_status.clone(),
                !self.free_api_status.starts_with("NONE"),
            ),
            (
                "APPROVAL PROMPTS",
                if self.approval_prompts {
                    "ON".into()
                } else {
                    "OFF".into()
                },
                self.approval_prompts,
            ),
        ];

        let sec_scale = (1.0 * s).round().max(1.0) as usize;
        let row_scale = (1.1 * s).round().max(1.0) as usize;
        let sections = [
            (0usize, "VOICE OPTIONS"),
            (3usize, "SPEAKER OPTIONS"),
            (6usize, "DISPLAY & SCREENSHOT"),
            (9usize, "BRAIN & FREE API (GEMINI / GROQ)"),
        ];
        let sec_h = (12.0 * s).round() as i32;

        for (start_idx, title) in sections {
            if let Some(first_r) = rows.get(start_idx) {
                draw_text(
                    buf,
                    win_w,
                    win_h,
                    first_r.x as usize,
                    (first_r.y - sec_h + 2).max(0) as usize,
                    sec_scale,
                    title,
                    0xFF_38BDF8,
                );
            }
        }

        for (i, r) in rows.iter().enumerate() {
            if let Some((label, val, active)) = items.get(i) {
                fill_rect(buf, win_w, win_h, r.x, r.y, r.w, r.h, 0xFF_161E2E);
                draw_border(buf, win_w, win_h, r.x, r.y, r.w, r.h, 1, 0xFF_263248);
                let ty = (r.y as usize) + (r.h as usize).saturating_sub(GLYPH_H * row_scale) / 2;
                draw_text(
                    buf,
                    win_w,
                    win_h,
                    (r.x + 8) as usize,
                    ty,
                    row_scale,
                    label,
                    0xFF_E2E8F0,
                );

                let badge_col = if *active { 0xFF_10B981 } else { 0xFF_94A3B8 };
                let vw = val.chars().count() * (GLYPH_W + 1) * row_scale;
                let vx = (r.x + r.w - 8).saturating_sub(vw as i32).max(r.x + 120) as usize;
                draw_text(buf, win_w, win_h, vx, ty, row_scale, val, badge_col);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_speech_bubble(
        &self,
        buf: &mut [u32],
        win_w: usize,
        win_h: usize,
        x: usize,
        y: usize,
        w: usize,
        h: usize,
        s: f32,
        text: &str,
    ) {
        let border = (2.0 * s).round().max(2.0) as i32;
        let font_scale = (2.0 * s).round().max(2.0) as usize;
        let char_adv = (GLYPH_W + 1) * font_scale;
        let line_h = (GLYPH_H + 2) * font_scale;
        let pad_x = (10.0 * s).round() as usize;
        let pad_y = (9.0 * s).round() as usize;

        fill_rect(
            buf,
            win_w,
            win_h,
            x as i32,
            y as i32,
            w as i32,
            h as i32,
            0xE8_1C1E26,
        );
        draw_border(
            buf,
            win_w,
            win_h,
            x as i32,
            y as i32,
            w as i32,
            h as i32,
            border,
            0xFF_5A6275,
        );

        let inner_w = w.saturating_sub(pad_x * 2);
        let max_chars = (inner_w / char_adv.max(1)).max(1);
        let max_lines = (h.saturating_sub(pad_y * 2) / line_h.max(1)).clamp(1, 4);
        let lines = wrap_text(text, max_chars, max_lines);

        for (i, line) in lines.iter().enumerate() {
            draw_text(
                buf,
                win_w,
                win_h,
                x + pad_x,
                y + pad_y + i * line_h,
                font_scale,
                line,
                0xFF_F5F7FA,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_input_box(
        &self,
        buf: &mut [u32],
        win_w: usize,
        win_h: usize,
        x: usize,
        y: usize,
        w: usize,
        h: usize,
        s: f32,
    ) {
        let border = (2.0 * s).round().max(2.0) as i32;
        let font_scale = (2.0 * s).round().max(2.0) as usize;
        let char_adv = (GLYPH_W + 1) * font_scale;
        let pad_x = (10.0 * s).round() as usize;
        let pad_y = (h.saturating_sub(GLYPH_H * font_scale)) / 2;

        fill_rect(
            buf,
            win_w,
            win_h,
            x as i32,
            y as i32,
            w as i32,
            h as i32,
            0xF0_12141A,
        );
        draw_border(
            buf,
            win_w,
            win_h,
            x as i32,
            y as i32,
            w as i32,
            h as i32,
            border,
            0xFF_4CC9F0,
        );

        let display = if self.input_text.is_empty() {
            if self.attach_img_b64.is_some() && self.attach_ctx {
                "[IMG+CTX] ASK BRUNO... (ENTER)"
            } else if self.attach_img_b64.is_some() {
                "[IMG] ASK BRUNO... (ENTER)"
            } else if self.attach_ctx {
                "[SCREEN CTX] ASK BRUNO... (ENTER)"
            } else {
                "ASK BRUNO... (ENTER)"
            }
        } else {
            self.input_text.as_str()
        };
        let color = if self.input_text.is_empty() {
            0xFF_7D8597
        } else {
            0xFF_FFFFFF
        };

        let max_chars = (w.saturating_sub(pad_x * 2) / char_adv.max(1)).max(1);
        let clipped: String = if display.chars().count() > max_chars {
            display
                .chars()
                .rev()
                .take(max_chars)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect()
        } else {
            display.to_string()
        };
        draw_text(
            buf,
            win_w,
            win_h,
            x + pad_x,
            y + pad_y,
            font_scale,
            &clipped,
            color,
        );

        if (self.frame / 15) % 2 == 0 {
            let cursor_x = x + pad_x + clipped.chars().count().min(max_chars) * char_adv;
            if !self.input_text.is_empty() && cursor_x + border as usize + 2 < x + w - 4 {
                fill_rect(
                    buf,
                    win_w,
                    win_h,
                    cursor_x as i32,
                    (y + pad_y) as i32,
                    border,
                    (GLYPH_H * font_scale) as i32,
                    0xFF_4CC9F0,
                );
            }
        }
    }
}

fn draw_header_btn(
    buf: &mut [u32],
    win_w: usize,
    win_h: usize,
    r: &Rect,
    _s: f32,
    font_scale: usize,
    bg: u32,
    border: u32,
    label: &str,
) {
    fill_rect(buf, win_w, win_h, r.x, r.y, r.w, r.h, bg);
    draw_border(buf, win_w, win_h, r.x, r.y, r.w, r.h, 1, border);
    let text_w = label.chars().count() * (GLYPH_W + 1) * font_scale;
    let tx = (r.x as usize) + (r.w as usize).saturating_sub(text_w) / 2;
    let ty = (r.y as usize) + (r.h as usize).saturating_sub(GLYPH_H * font_scale) / 2;
    draw_text(buf, win_w, win_h, tx, ty, font_scale, label, 0xFF_F8FAFC);
}

fn fill_rect(
    buf: &mut [u32],
    win_w: usize,
    win_h: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color: u32,
) {
    let x0 = x.max(0) as usize;
    let y0 = y.max(0) as usize;
    let x1 = (x + w).min(win_w as i32).max(0) as usize;
    let y1 = (y + h).min(win_h as i32).max(0) as usize;
    for py in y0..y1 {
        let row = py * win_w;
        for px in x0..x1 {
            buf[row + px] = color;
        }
    }
}

fn draw_border(
    buf: &mut [u32],
    win_w: usize,
    win_h: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    t: i32,
    color: u32,
) {
    fill_rect(buf, win_w, win_h, x, y, w, t, color);
    fill_rect(buf, win_w, win_h, x, y + h - t, w, t, color);
    fill_rect(buf, win_w, win_h, x, y, t, h, color);
    fill_rect(buf, win_w, win_h, x + w - t, y, t, h, color);
}

fn draw_text(
    buf: &mut [u32],
    win_w: usize,
    win_h: usize,
    x: usize,
    y: usize,
    scale: usize,
    text: &str,
    color: u32,
) {
    let mut cx = x;
    for ch in text.chars() {
        let bits = font::glyph(ch);
        for (row_idx, row_bits) in bits.iter().enumerate().take(GLYPH_H) {
            for col_idx in 0..GLYPH_W {
                if (row_bits >> (GLYPH_W - 1 - col_idx)) & 1 == 1 {
                    fill_rect(
                        buf,
                        win_w,
                        win_h,
                        (cx + col_idx * scale) as i32,
                        (y + row_idx * scale) as i32,
                        scale as i32,
                        scale as i32,
                        color,
                    );
                }
            }
        }
        cx += (GLYPH_W + 1) * scale;
    }
}

fn chat_history_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)?;
    Some(base.join("HuskyVoice").join("chat_history.json"))
}

fn load_chat_history() -> Vec<ChatEntry> {
    let Some(path) = chat_history_path() else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut entries: Vec<ChatEntry> = serde_json::from_str(&text).unwrap_or_default();
    if entries.len() > 60 {
        let excess = entries.len() - 60;
        entries.drain(0..excess);
    }
    entries
}

fn save_chat_history(entries: &[ChatEntry]) {
    let Some(path) = chat_history_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string(entries) {
        let _ = std::fs::write(path, json);
    }
}

fn wrap_text(text: &str, max_chars: usize, max_lines: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for raw_line in text.split('\n') {
        let mut current = String::new();
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            if !lines.is_empty() {
                lines.push(String::new());
                if lines.len() >= max_lines {
                    return lines;
                }
            }
            continue;
        }
        for word in trimmed.split_whitespace() {
            let w_chars = word.chars().count();
            let c_chars = current.chars().count();
            if current.is_empty() {
                if w_chars > max_chars {
                    current.push_str(&word.chars().take(max_chars).collect::<String>());
                } else {
                    current.push_str(word);
                }
            } else if c_chars + 1 + w_chars <= max_chars {
                current.push(' ');
                current.push_str(word);
            } else {
                lines.push(current);
                if lines.len() >= max_lines {
                    return lines;
                }
                current = if w_chars > max_chars {
                    word.chars().take(max_chars).collect()
                } else {
                    word.to_string()
                };
            }
        }
        if !current.is_empty() {
            lines.push(current);
            if lines.len() >= max_lines {
                return lines;
            }
        }
    }
    lines
}
