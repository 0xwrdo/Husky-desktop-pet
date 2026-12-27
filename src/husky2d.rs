//! 2D Pixel-Art Husky sprite-sheet animation player (12 FPS from Gemini-generated sheets).

use std::sync::OnceLock;

use crate::pet::{AccessoryKind, PetState, ToyKind};

const CELL: usize = 128;

struct SpriteStrip {
    frames: usize,
    width: usize,
    height: usize,
    pixels: Vec<u32>, // premultiplied ARGB
}

struct SpriteBank {
    idle: SpriteStrip,
    walk: SpriteStrip,
    sit: SpriteStrip,
    sleep: SpriteStrip,
    jump: SpriteStrip,
    play: SpriteStrip,
    happy: SpriteStrip,
    tilt: SpriteStrip,
    run: SpriteStrip,
    spin: SpriteStrip,
    stretch: SpriteStrip,
    dig: SpriteStrip,
    sniff: SpriteStrip,
    shake: SpriteStrip,
    wave: SpriteStrip,
    roll: SpriteStrip,
}

fn load_strip(bytes: &[u8], frames: usize) -> SpriteStrip {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .expect("embedded sprite PNG")
        .to_rgba8();
    let (w, h) = img.dimensions();
    let mut pixels = Vec::with_capacity((w * h) as usize);
    for p in img.pixels() {
        let [r, g, b, a] = p.0;
        let af = a as f32 / 255.0;
        let pr = (r as f32 * af).round() as u32;
        let pg = (g as f32 * af).round() as u32;
        let pb = (b as f32 * af).round() as u32;
        pixels.push(((a as u32) << 24) | (pr << 16) | (pg << 8) | pb);
    }
    SpriteStrip {
        frames,
        width: w as usize,
        height: h as usize,
        pixels,
    }
}

fn bank() -> &'static SpriteBank {
    static BANK: OnceLock<SpriteBank> = OnceLock::new();
    BANK.get_or_init(|| SpriteBank {
        idle: load_strip(include_bytes!("../assets/sprites/idle.png"), 4),
        walk: load_strip(include_bytes!("../assets/sprites/walk.png"), 10),
        sit: load_strip(include_bytes!("../assets/sprites/sit.png"), 10),
        sleep: load_strip(include_bytes!("../assets/sprites/sleep.png"), 10),
        jump: load_strip(include_bytes!("../assets/sprites/jump.png"), 10),
        play: load_strip(include_bytes!("../assets/sprites/play.png"), 12),
        happy: load_strip(include_bytes!("../assets/sprites/happy.png"), 10),
        tilt: load_strip(include_bytes!("../assets/sprites/tilt.png"), 10),
        run: load_strip(include_bytes!("../assets/sprites/run.png"), 12),
        spin: load_strip(include_bytes!("../assets/sprites/spin.png"), 10),
        stretch: load_strip(include_bytes!("../assets/sprites/stretch.png"), 10),
        dig: load_strip(include_bytes!("../assets/sprites/dig.png"), 10),
        sniff: load_strip(include_bytes!("../assets/sprites/sniff.png"), 10),
        shake: load_strip(include_bytes!("../assets/sprites/shake.png"), 10),
        wave: load_strip(include_bytes!("../assets/sprites/wave.png"), 10),
        roll: load_strip(include_bytes!("../assets/sprites/roll.png"), 10),
    })
}

pub struct HuskyInput {
    pub state: PetState,
    pub collar: u32,
    pub frame: u64,
    pub right: bool,
    pub thinking: bool,
    pub asleep: bool,
    pub petting: bool,
    pub typing: bool,
    pub panting: bool,
    pub toy: ToyKind,
    pub accessory: AccessoryKind,
}

pub fn draw(
    buf: &mut [u32],
    w: usize,
    h: usize,
    cx: f32,
    ground: f32,
    dog_scale: f32,
    input: &HuskyInput,
) {
    let _ = (input.collar, input.typing, input.panting, input.toy, input.accessory);
    let b = bank();

    let (strip, speed_div) = if input.asleep || input.state == PetState::Sleeping {
        (&b.sleep, 10u64)
    } else if input.petting || input.state == PetState::Happy {
        (&b.happy, 5)
    } else if input.thinking || input.state == PetState::Thinking {
        (&b.sit, 8)
    } else {
        match input.state {
            PetState::Walking => (&b.walk, 5), // 12 FPS at 60Hz tick
            PetState::Sitting => (&b.sit, 8),
            PetState::Jumping => (&b.jump, 5),
            PetState::Playing => (&b.play, 5),
            PetState::Run => (&b.run, 4),
            PetState::Spin => (&b.spin, 5),
            PetState::Stretch => (&b.stretch, 6),
            PetState::Dig => (&b.dig, 4),
            PetState::Sniff => (&b.sniff, 6),
            PetState::Shake => (&b.shake, 4),
            PetState::Wave => (&b.wave, 6),
            PetState::Roll => (&b.roll, 6),
            PetState::HeadTilt | PetState::Confused | PetState::Listening | PetState::Barking => {
                (&b.tilt, 6)
            }
            _ => (&b.idle, 18),
        }
    };

    let frame_idx = ((input.frame / speed_div) as usize) % strip.frames;

    // Soft ground shadow
    let sh_rx = (9.5 * dog_scale).round() as i32;
    let sh_ry = (2.4 * dog_scale).round().max(5.0) as i32;
    let scx = cx.round() as i32;
    let scy = ground.round() as i32;
    for dy in -sh_ry..=sh_ry {
        let py = scy + dy;
        if py < 0 || py >= h as i32 {
            continue;
        }
        let ny = dy as f32 / sh_ry.max(1) as f32;
        for dx in -sh_rx..=sh_rx {
            let px = scx + dx;
            if px < 0 || px >= w as i32 {
                continue;
            }
            let nx = dx as f32 / sh_rx.max(1) as f32;
            let r2 = nx * nx + ny * ny;
            if r2 < 1.0 {
                let a = ((1.0 - r2).powf(1.6) * 82.0).round() as u32;
                if a > 0 {
                    buf[py as usize * w + px as usize] = a << 24;
                }
            }
        }
    }

    // Blit 128x128 sprite cell scaled to fit overlay cleanly
    let draw_size = (dog_scale * 21.0).round() as i32;
    let dst_x0 = cx.round() as i32 - draw_size / 2;
    let dst_y0 = ground.round() as i32 - draw_size + (dog_scale * 1.4).round() as i32;
    let src_x_off = frame_idx * CELL;

    for dy in 0..draw_size {
        let py = dst_y0 + dy;
        if py < 0 || py >= h as i32 {
            continue;
        }
        let sy = ((dy as usize * strip.height) / draw_size.max(1) as usize).min(strip.height - 1);
        let row = py as usize * w;
        for dx in 0..draw_size {
            let px = dst_x0 + dx;
            if px < 0 || px >= w as i32 {
                continue;
            }
            let sx_local = ((dx as usize * CELL) / draw_size.max(1) as usize).min(CELL - 1);
            let sx = src_x_off + if input.right { sx_local } else { CELL - 1 - sx_local };
            let col = strip.pixels[sy * strip.width + sx];
            let alpha = col >> 24;
            if alpha > 24 {
                buf[row + px as usize] = col;
            }
        }
    }
}
