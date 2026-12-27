use crate::dog;
use crate::font::{self, GLYPH_H, GLYPH_W};
use crate::husky2d;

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
            speech_text: Some("Woof! Click me to chat.".into()),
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

    /// Returns interactive hit-test rectangles in physical window pixels so transparent areas remain click-through.
    pub fn interactive_rects(&self, win_w: i32, win_h: i32, dpi_scale: f32) -> Vec<Rect> {
        let s = dpi_scale.max(1.0);
        let mut rects = Vec::new();
        rects.push(self.wolf_rect(win_w, win_h, dpi_scale));

        let pad = (12.0 * s).round() as i32;
        if self.input_open {
            rects.push(Rect {
                x: pad,
                y: (100.0 * s).round() as i32,
                w: win_w - pad * 2,
                h: (36.0 * s).round() as i32,
            });
        }
        if self.speech_text.is_some() {
            let bh = if self.input_open { 84.0 } else { 92.0 };
            rects.push(Rect {
                x: pad,
                y: (8.0 * s).round() as i32,
                w: win_w - pad * 2,
                h: (bh * s).round() as i32,
            });
        }
        rects
    }

    pub fn wolf_rect(&self, win_w: i32, win_h: i32, dpi_scale: f32) -> Rect {
        let s = dpi_scale.max(1.0);
        let top_reserved = (136.0 * s).round() as i32;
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
        let top_reserved = (150.0 * s).round() as i32;
        let wolf_w = (win_w as f32 * 0.36).round() as i32;
        let wolf_h = (win_h - top_reserved - (10.0 * s).round() as i32).max(110);
        Rect {
            x: (win_w - wolf_w) / 2,
            y: win_h - wolf_h - (10.0 * s).round() as i32,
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

        // 1. Speech bubble (top zone, clear of dog)
        if let Some(ref text) = self.speech_text {
            let bubble_h = ((if self.input_open { 82.0 } else { 90.0 }) * s).round() as usize;
            let bubble_y = (8.0 * s).round() as usize;
            self.draw_speech_bubble(buf, width, height, pad, bubble_y, box_w, bubble_h, s, text);
        }

        // 2. Input bar (below speech bubble, still clear of dog)
        if self.input_open {
            let bar_y = (100.0 * s).round() as usize;
            let bar_h = (34.0 * s).round() as usize;
            self.draw_input_box(buf, width, height, pad, bar_y, box_w, bar_h, s);
        }

        // 3. Real 3D cartoon puppy
        let cx = width as f32 * 0.5;
        let ground = height as f32 - 34.0 * s;
        let dog_scale = (height as f32 * 0.025).clamp(7.0, 26.0);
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
        self.state == PetState::Sleeping || (self.state == PetState::Sitting && self.sit_frames > 1800)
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

        fill_rect(buf, win_w, win_h, x as i32, y as i32, w as i32, h as i32, 0xE8_1C1E26);
        draw_border(buf, win_w, win_h, x as i32, y as i32, w as i32, h as i32, border, 0xFF_5A6275);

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

        fill_rect(buf, win_w, win_h, x as i32, y as i32, w as i32, h as i32, 0xF0_12141A);
        draw_border(buf, win_w, win_h, x as i32, y as i32, w as i32, h as i32, border, 0xFF_4CC9F0);

        let display = if self.input_text.is_empty() {
            "ASK DOGGO... (ENTER)"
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
        draw_text(buf, win_w, win_h, x + pad_x, y + pad_y, font_scale, &clipped, color);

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

fn wrap_text(text: &str, max_chars: usize, max_lines: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();

    for word in text.split_whitespace() {
        if current.is_empty() {
            if word.len() > max_chars {
                current.push_str(&word[..max_chars]);
            } else {
                current.push_str(word);
            }
        } else if current.len() + 1 + word.len() <= max_chars {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(current);
            if lines.len() >= max_lines {
                return lines;
            }
            current = if word.len() > max_chars {
                word[..max_chars].to_string()
            } else {
                word.to_string()
            };
        }
    }
    if !current.is_empty() && lines.len() < max_lines {
        lines.push(current);
    }
    lines
}
