//! High-detail smooth 3D cartoon puppy renderer: analytical ellipsoids & capsules,
//! cute chubby puppy proportions, big double-glint eyes, rosy blush cheeks,
//! whisker dots, fluffy chest ruff, toe-padded paws, and warm cartoon outline.

use crate::pet::{AccessoryKind, PetState, ToyKind};

// Warm, cute golden puppy palette
const COAT: u32 = 0xE8AE58;
const COAT_BACK: u32 = 0xD49342;
const COAT_EAR: u32 = 0xB56C34;
const EAR_INNER: u32 = 0xE5A88A;
const CREAM: u32 = 0xF9EBD2;
const BLUSH: u32 = 0xF29F9B;
const NOSE: u32 = 0x2E1D17;
const EYE_IRIS: u32 = 0x4A2B1D;
const EYE_PUPIL: u32 = 0x18100D;
const GLINT: u32 = 0xFFFFFF;
const TONGUE: u32 = 0xF07382;
const MOUTH_DARK: u32 = 0x52252A;
const GOLD: u32 = 0xF7C948;
const SILVER: u32 = 0xE2E8F0;
const OUTLINE: u32 = 0xFF_3B261C;
const ZZZ_BLUE: u32 = 0x6C82D4;

type Vec3 = [f32; 3];

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(v: Vec3) -> Vec3 {
    let l = dot(v, v).sqrt().max(1e-6);
    [v[0] / l, v[1] / l, v[2] / l]
}

#[derive(Clone, Copy)]
struct Mat4 {
    m: [[f32; 3]; 3],
    t: Vec3,
}

impl Mat4 {
    fn translate(x: f32, y: f32, z: f32) -> Self {
        Self {
            m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            t: [x, y, z],
        }
    }
    fn rot_x(a: f32) -> Self {
        let (s, c) = a.sin_cos();
        Self {
            m: [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]],
            t: [0.0; 3],
        }
    }
    fn rot_y(a: f32) -> Self {
        let (s, c) = a.sin_cos();
        Self {
            m: [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]],
            t: [0.0; 3],
        }
    }
    fn rot_z(a: f32) -> Self {
        let (s, c) = a.sin_cos();
        Self {
            m: [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]],
            t: [0.0; 3],
        }
    }
    fn mul(&self, rhs: &Self) -> Self {
        let mut m = [[0.0; 3]; 3];
        for r in 0..3 {
            for c in 0..3 {
                m[r][c] = self.m[r][0] * rhs.m[0][c]
                    + self.m[r][1] * rhs.m[1][c]
                    + self.m[r][2] * rhs.m[2][c];
            }
        }
        Self {
            m,
            t: self.transform_point(rhs.t),
        }
    }
    fn transform_point(&self, p: Vec3) -> Vec3 {
        [
            self.m[0][0] * p[0] + self.m[0][1] * p[1] + self.m[0][2] * p[2] + self.t[0],
            self.m[1][0] * p[0] + self.m[1][1] * p[1] + self.m[1][2] * p[2] + self.t[1],
            self.m[2][0] * p[0] + self.m[2][1] * p[1] + self.m[2][2] * p[2] + self.t[2],
        ]
    }
    fn transform_dir(&self, d: Vec3) -> Vec3 {
        [
            self.m[0][0] * d[0] + self.m[0][1] * d[1] + self.m[0][2] * d[2],
            self.m[1][0] * d[0] + self.m[1][1] * d[1] + self.m[1][2] * d[2],
            self.m[2][0] * d[0] + self.m[2][1] * d[1] + self.m[2][2] * d[2],
        ]
    }
    fn inv_point(&self, p: Vec3) -> Vec3 {
        let d = sub(p, self.t);
        [
            self.m[0][0] * d[0] + self.m[1][0] * d[1] + self.m[2][0] * d[2],
            self.m[0][1] * d[0] + self.m[1][1] * d[1] + self.m[2][1] * d[2],
            self.m[0][2] * d[0] + self.m[1][2] * d[1] + self.m[2][2] * d[2],
        ]
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EyeStyle {
    Open,
    Happy,
    Closed,
    Wide,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PropKind {
    None,
    Question,
    Zzz,
    Dots,
    Hearts,
}

#[derive(Clone, Copy)]
pub struct AnimPose {
    pub yaw: f32,
    pub bob: f32,
    pub body_drop: f32,
    pub body_pitch: f32,
    pub body_roll: f32,
    pub head_pitch: f32,
    pub head_yaw: f32,
    pub head_roll: f32,
    pub head_drop: f32,
    pub tail_pitch: f32,
    pub tail_yaw: f32,
    pub tail_tip_yaw: f32,
    pub ear_lift: f32,
    pub brow_lift: f32,
    pub front_left: f32,
    pub front_right: f32,
    pub back_left: f32,
    pub back_right: f32,
    pub knee_fl: f32,
    pub knee_fr: f32,
    pub knee_bl: f32,
    pub knee_br: f32,
    pub eyes: EyeStyle,
    pub mouth_open: bool,
    pub prop: PropKind,
}

impl Default for AnimPose {
    fn default() -> Self {
        Self {
            yaw: -0.55,
            bob: 0.0,
            body_drop: 0.0,
            body_pitch: 0.0,
            body_roll: 0.0,
            head_pitch: 0.0,
            head_yaw: 0.0,
            head_roll: 0.0,
            head_drop: 0.0,
            tail_pitch: 0.65,
            tail_yaw: 0.0,
            tail_tip_yaw: 0.0,
            ear_lift: 0.0,
            brow_lift: 0.0,
            front_left: 0.0,
            front_right: 0.0,
            back_left: 0.0,
            back_right: 0.0,
            knee_fl: 0.0,
            knee_fr: 0.0,
            knee_bl: 0.0,
            knee_br: 0.0,
            eyes: EyeStyle::Open,
            mouth_open: false,
            prop: PropKind::None,
        }
    }
}

pub struct PoseInput {
    pub state: PetState,
    pub frame: u64,
    pub right: bool,
    pub thinking: bool,
    pub asleep: bool,
    pub petting: bool,
    pub typing: bool,
    pub panting: bool,
    pub look_x: f32,
    pub look_y: f32,
}

fn wave(t: f32, hz: f32, phase: f32) -> f32 {
    (t * hz * std::f32::consts::TAU + phase).sin()
}

pub fn target_pose(input: &PoseInput) -> AnimPose {
    let t = input.frame as f32 / 60.0;
    let facing = if input.right { 1.0 } else { -1.0 };
    let mut p = AnimPose {
        yaw: if input.right { -0.55 } else { 0.55 },
        ..Default::default()
    };

    if input.asleep || input.state == PetState::Sleeping {
        // Cozy side-lying sleeping pose: belly flat on bed, chin resting on front paws, tail curled
        p.yaw = facing * 1.15;
        p.body_drop = 5.3;
        p.body_pitch = 0.02;
        p.body_roll = 0.0;
        p.head_drop = 3.5;
        p.head_pitch = 0.14;
        p.head_yaw = 0.08 * facing;
        p.head_roll = 0.0;
        p.front_left = -1.52;
        p.front_right = -1.52;
        p.knee_fl = 0.05;
        p.knee_fr = 0.05;
        p.back_left = -1.35;
        p.back_right = -1.35;
        p.knee_bl = 0.55;
        p.knee_br = 0.55;
        p.bob = wave(t, 0.22, 0.0) * 0.18;
        p.tail_pitch = -0.35;
        let dream_twitch = if (t % 6.0) > 5.2 {
            wave(t, 4.5, 0.0) * 0.22
        } else {
            0.0
        };
        p.tail_yaw = 1.1 * facing + dream_twitch;
        p.tail_tip_yaw = 0.8 * facing + dream_twitch * 1.3;
        p.ear_lift = -0.1;
        p.brow_lift = -0.1;
        p.eyes = EyeStyle::Closed;
        p.prop = PropKind::Zzz;
        return p;
    }

    if input.thinking || input.state == PetState::Thinking {
        p.body_pitch = -0.38;
        p.body_drop = 1.6;
        p.back_left = -1.15;
        p.back_right = -1.15;
        p.knee_bl = 0.4;
        p.knee_br = 0.4;
        p.head_pitch = -0.22;
        p.head_yaw = 0.3 * facing;
        p.head_roll = 0.12 + wave(t, 0.35, 0.0) * 0.06;
        p.tail_pitch = 0.1;
        p.tail_yaw = wave(t, 0.5, 0.0) * 0.18;
        p.tail_tip_yaw = wave(t, 0.5, -0.7) * 0.18;
        p.brow_lift = 0.2;
        p.prop = PropKind::Dots;
        return p;
    }

    if input.petting || input.state == PetState::Happy {
        p.bob = wave(t, 1.6, 0.0).abs() * 1.05;
        p.tail_yaw = wave(t, 4.0, 0.0) * 0.65;
        p.tail_tip_yaw = wave(t, 4.0, -0.8) * 0.55;
        p.tail_pitch = 1.1;
        p.ear_lift = 0.35 + wave(t, 1.6, 0.0) * 0.2;
        p.brow_lift = 0.25;
        p.head_pitch = -0.12;
        p.eyes = EyeStyle::Happy;
        p.mouth_open = true;
        p.prop = PropKind::Hearts;
        if input.state == PetState::Sitting {
            p.body_pitch = -0.38;
            p.body_drop = 1.6;
            p.back_left = -1.15;
            p.back_right = -1.15;
            p.knee_bl = 0.4;
            p.knee_br = 0.4;
            p.bob *= 0.25;
        }
        return p;
    }

    match input.state {
        PetState::Walking => {
            let phase_a = wave(t, 2.2, 0.0);
            let phase_b = wave(t, 2.2, std::f32::consts::PI);
            p.yaw = facing * 1.15;
            p.front_left = phase_a * 0.56;
            p.back_right = phase_a * 0.56;
            p.front_right = phase_b * 0.56;
            p.back_left = phase_b * 0.56;

            p.knee_fl = (-phase_a).max(0.0) * 0.55;
            p.knee_br = (-phase_a).max(0.0) * 0.55;
            p.knee_fr = (-phase_b).max(0.0) * 0.55;
            p.knee_bl = (-phase_b).max(0.0) * 0.55;

            p.bob = phase_a.abs() * 0.55;
            p.body_roll = phase_a * 0.06;
            p.head_pitch = -0.06 + phase_a.abs() * 0.08;
            p.tail_yaw = wave(t, 2.2, 0.0) * 0.35;
            p.tail_tip_yaw = wave(t, 2.2, -0.7) * 0.35;
            p.tail_pitch = 0.95;
            p.ear_lift = 0.1 + phase_a.abs() * 0.08;
            p.brow_lift = 0.12;
            p.mouth_open = true;
        }
        PetState::Sitting => {
            p.body_pitch = -0.38;
            p.body_drop = 1.6;
            p.back_left = -1.15;
            p.back_right = -1.15;
            p.knee_bl = 0.45;
            p.knee_br = 0.45;
            p.head_pitch = -0.12 + input.look_y * 0.16;
            p.head_yaw = input.look_x * 0.28;
            p.tail_pitch = 0.15;
            p.tail_yaw = wave(t, 0.7, 0.0) * 0.25;
            p.tail_tip_yaw = wave(t, 0.7, -0.6) * 0.22;
            if input.typing {
                p.ear_lift = 0.28 + wave(t, 4.0, 0.0) * 0.08;
                p.brow_lift = 0.2;
            }
            if t % 4.4 > 4.24 {
                p.eyes = EyeStyle::Closed;
            }
        }
        PetState::Barking => {
            p.bob = wave(t, 2.6, 0.0).abs() * 0.95;
            p.head_pitch = -0.22 + wave(t, 3.0, 0.0) * 0.14;
            p.tail_yaw = wave(t, 3.6, 0.0) * 0.65;
            p.tail_tip_yaw = wave(t, 3.6, -0.7) * 0.5;
            p.tail_pitch = 1.05;
            p.ear_lift = 0.28;
            p.brow_lift = 0.24;
            p.mouth_open = true;
        }
        PetState::Listening => {
            p.head_pitch = -0.14;
            p.head_roll = 0.14;
            p.ear_lift = 0.32;
            p.brow_lift = 0.28;
            p.tail_yaw = wave(t, 1.4, 0.0) * 0.35;
            p.tail_tip_yaw = wave(t, 1.4, -0.7) * 0.3;
            p.eyes = EyeStyle::Wide;
        }
        PetState::HeadTilt | PetState::Confused => {
            p.head_roll = 0.38 + wave(t, 0.5, 0.0) * 0.07;
            p.head_yaw = -0.2 * facing;
            p.ear_lift = 0.22;
            p.brow_lift = 0.22;
            p.tail_pitch = 0.05;
            p.tail_yaw = wave(t, 0.3, 0.0) * 0.12;
            p.eyes = EyeStyle::Wide;
            p.prop = PropKind::Question;
        }
        PetState::Jumping => {
            let jump = wave(t, 1.5, 0.0).max(0.0);
            p.bob = jump * 6.4;
            p.body_pitch = -0.22 * jump;
            p.front_left = -0.55 * jump;
            p.front_right = -0.55 * jump;
            p.back_left = 0.45 * jump;
            p.back_right = 0.45 * jump;
            p.knee_fl = 0.65 * jump;
            p.knee_fr = 0.65 * jump;
            p.ear_lift = 0.25 + jump * 0.55;
            p.brow_lift = 0.28;
            p.head_pitch = -0.18;
            p.tail_yaw = wave(t, 4.2, 0.0) * 0.65;
            p.tail_tip_yaw = wave(t, 4.2, -0.7) * 0.55;
            p.tail_pitch = 1.15;
            p.eyes = EyeStyle::Happy;
            p.mouth_open = true;
        }
        PetState::Playing => {
            // Play-bow & pounce/bat at toy!
            let pounce = wave(t, 1.8, 0.0).max(0.0);
            p.body_pitch = 0.24 - pounce * 0.35;
            p.body_drop = 1.1 * (1.0 - pounce);
            p.bob = pounce * 2.4;
            p.front_left = -0.8 + pounce * 0.9;
            p.front_right = -0.65 - pounce * 0.35;
            p.knee_fl = 0.5;
            p.knee_fr = 0.35;
            p.head_pitch = -0.22;
            p.head_roll = wave(t, 1.8, 0.5) * 0.14;
            p.ear_lift = 0.35 + pounce * 0.25;
            p.brow_lift = 0.25;
            p.tail_yaw = wave(t, 4.5, 0.0) * 0.7;
            p.tail_tip_yaw = wave(t, 4.5, -0.8) * 0.6;
            p.tail_pitch = 1.25;
            p.eyes = EyeStyle::Happy;
            p.mouth_open = true;
        }
        PetState::Idle
        | PetState::Happy
        | PetState::Thinking
        | PetState::Sleeping
        | PetState::Run
        | PetState::Spin
        | PetState::Stretch
        | PetState::Dig
        | PetState::Sniff
        | PetState::Shake
        | PetState::Wave
        | PetState::Roll => {
            p.bob = wave(t, 0.45, 0.0) * 0.18;
            p.tail_yaw = wave(t, 0.85, 0.0) * 0.26;
            p.tail_tip_yaw = wave(t, 0.85, -0.65) * 0.24;
            p.head_yaw = wave(t, 0.11, 0.0) * 0.1 + input.look_x * 0.32;
            p.head_pitch = input.look_y * 0.18;
            p.head_roll = wave(t, 0.07, 1.0) * 0.05;
            if input.typing {
                p.ear_lift = 0.3 + wave(t, 4.0, 0.0) * 0.08;
                p.brow_lift = 0.22;
            }
            if input.panting {
                p.mouth_open = true;
                p.bob += wave(t, 3.0, 0.0).abs() * 0.22;
                p.tail_yaw = wave(t, 2.5, 0.0) * 0.4;
            }
            if t % 4.2 > 4.05 {
                p.eyes = EyeStyle::Closed;
            }
        }
    }
    p
}

pub fn blend_pose(from: &AnimPose, to: &AnimPose, dt: f32, rate: f32) -> AnimPose {
    let k = 1.0 - (-rate * dt).exp();
    let lerp = |a: f32, b: f32| a + (b - a) * k;
    AnimPose {
        yaw: lerp(from.yaw, to.yaw),
        bob: lerp(from.bob, to.bob),
        body_drop: lerp(from.body_drop, to.body_drop),
        body_pitch: lerp(from.body_pitch, to.body_pitch),
        body_roll: lerp(from.body_roll, to.body_roll),
        head_pitch: lerp(from.head_pitch, to.head_pitch),
        head_yaw: lerp(from.head_yaw, to.head_yaw),
        head_roll: lerp(from.head_roll, to.head_roll),
        head_drop: lerp(from.head_drop, to.head_drop),
        tail_pitch: lerp(from.tail_pitch, to.tail_pitch),
        tail_yaw: lerp(from.tail_yaw, to.tail_yaw),
        tail_tip_yaw: lerp(from.tail_tip_yaw, to.tail_tip_yaw),
        ear_lift: lerp(from.ear_lift, to.ear_lift),
        brow_lift: lerp(from.brow_lift, to.brow_lift),
        front_left: lerp(from.front_left, to.front_left),
        front_right: lerp(from.front_right, to.front_right),
        back_left: lerp(from.back_left, to.back_left),
        back_right: lerp(from.back_right, to.back_right),
        knee_fl: lerp(from.knee_fl, to.knee_fl),
        knee_fr: lerp(from.knee_fr, to.knee_fr),
        knee_bl: lerp(from.knee_bl, to.knee_bl),
        knee_br: lerp(from.knee_br, to.knee_br),
        eyes: to.eyes,
        mouth_open: to.mouth_open,
        prop: to.prop,
    }
}

#[derive(Clone, Copy)]
enum Shape {
    Ellipsoid { rx: f32, ry: f32, rz: f32 },
    Capsule { a: Vec3, b: Vec3, r: f32 },
}

struct Part {
    xform: Mat4,
    shape: Shape,
    color: u32,
    cel_shaded: bool,
    glossy: bool,
    outline_group: bool,
}

const HIP_Y: f32 = 6.0;

fn build_parts(
    p: &AnimPose,
    collar_color: u32,
    toy: ToyKind,
    accessory: AccessoryKind,
    asleep: bool,
    time: f32,
) -> Vec<Part> {
    let mut parts = Vec::with_capacity(96);
    let root = Mat4::rot_y(p.yaw);

    // Cozy plush 3D dog bed when sleeping
    if asleep {
        let bed = Mat4::translate(0.0, 0.4, 0.5);
        parts.push(Part {
            xform: bed,
            shape: Shape::Ellipsoid {
                rx: 9.8,
                ry: 1.4,
                rz: 9.0,
            },
            color: 0x3D6A8A,
            cel_shaded: true,
            glossy: false,
            outline_group: true,
        });
        parts.push(Part {
            xform: bed.mul(&Mat4::translate(0.0, 0.55, 0.0)),
            shape: Shape::Ellipsoid {
                rx: 7.4,
                ry: 1.0,
                rz: 6.8,
            },
            color: 0xD9CBB5,
            cel_shaded: true,
            glossy: false,
            outline_group: false,
        });
    }

    // Interactive 3D toys (bouncing ball or chew bone)
    match toy {
        ToyKind::Ball => {
            let bounce = (time * 5.2).sin().abs() * 3.6;
            let bx = if p.yaw < 0.0 { 7.5 } else { -7.5 };
            let ball = Mat4::translate(bx, 1.5 + bounce, 7.5);
            parts.push(Part {
                xform: ball,
                shape: Shape::Ellipsoid {
                    rx: 1.85,
                    ry: 1.85,
                    rz: 1.85,
                },
                color: 0xE64848,
                cel_shaded: true,
                glossy: true,
                outline_group: true,
            });
            parts.push(Part {
                xform: ball,
                shape: Shape::Ellipsoid {
                    rx: 1.9,
                    ry: 0.55,
                    rz: 1.9,
                },
                color: 0xF7D046,
                cel_shaded: true,
                glossy: false,
                outline_group: false,
            });
        }
        ToyKind::Bone => {
            let bx = if p.yaw < 0.0 { 5.2 } else { -5.2 };
            let wiggle = (time * 6.0).sin() * 0.25;
            let bone = Mat4::translate(bx, 1.0, 7.2).mul(&Mat4::rot_y(0.4 + wiggle));
            parts.push(Part {
                xform: bone,
                shape: Shape::Capsule {
                    a: [-1.8, 0.0, 0.0],
                    b: [1.8, 0.0, 0.0],
                    r: 0.6,
                },
                color: CREAM,
                cel_shaded: true,
                glossy: false,
                outline_group: true,
            });
            for (ex, ez) in [(-1.9f32, -0.55f32), (-1.9, 0.55), (1.9, -0.55), (1.9, 0.55)] {
                parts.push(Part {
                    xform: bone.mul(&Mat4::translate(ex, 0.0, ez)),
                    shape: Shape::Ellipsoid {
                        rx: 0.68,
                        ry: 0.62,
                        rz: 0.68,
                    },
                    color: CREAM,
                    cel_shaded: true,
                    glossy: false,
                    outline_group: true,
                });
            }
        }
        ToyKind::None => {}
    }

    let body = root
        .mul(&Mat4::translate(0.0, HIP_Y + p.bob - p.body_drop, 0.0))
        .mul(&Mat4::rot_x(p.body_pitch))
        .mul(&Mat4::rot_z(p.body_roll));

    // Chubby puppy torso + warm back saddle + soft cream belly & fluffy chest ruff
    parts.push(Part {
        xform: body.mul(&Mat4::translate(0.0, 2.5, 0.0)),
        shape: Shape::Ellipsoid {
            rx: 4.35,
            ry: 3.75,
            rz: 5.9,
        },
        color: COAT,
        cel_shaded: true,
        glossy: false,
        outline_group: true,
    });
    parts.push(Part {
        xform: body.mul(&Mat4::translate(0.0, 4.4, -0.4)),
        shape: Shape::Ellipsoid {
            rx: 2.55,
            ry: 1.9,
            rz: 4.0,
        },
        color: COAT_BACK,
        cel_shaded: true,
        glossy: false,
        outline_group: true,
    });
    parts.push(Part {
        xform: body.mul(&Mat4::translate(0.0, 0.75, 0.0)),
        shape: Shape::Ellipsoid {
            rx: 3.35,
            ry: 2.2,
            rz: 4.8,
        },
        color: CREAM,
        cel_shaded: true,
        glossy: false,
        outline_group: true,
    });
    // Fluffy chest ruff (3 overlapping puffs for cute silhouette)
    parts.push(Part {
        xform: body.mul(&Mat4::translate(0.0, 2.2, 4.0)),
        shape: Shape::Ellipsoid {
            rx: 3.15,
            ry: 2.95,
            rz: 2.5,
        },
        color: CREAM,
        cel_shaded: true,
        glossy: false,
        outline_group: true,
    });
    for sx in [-1.5f32, 1.5] {
        parts.push(Part {
            xform: body.mul(&Mat4::translate(sx, 2.6, 3.6)),
            shape: Shape::Ellipsoid {
                rx: 1.75,
                ry: 1.85,
                rz: 1.7,
            },
            color: CREAM,
            cel_shaded: true,
            glossy: false,
            outline_group: true,
        });
    }

    // Collar + silver ring + cute gold tag
    parts.push(Part {
        xform: body.mul(&Mat4::translate(0.0, 4.4, 4.0)),
        shape: Shape::Ellipsoid {
            rx: 4.35,
            ry: 1.05,
            rz: 2.55,
        },
        color: collar_color,
        cel_shaded: true,
        glossy: false,
        outline_group: true,
    });
    parts.push(Part {
        xform: body.mul(&Mat4::translate(0.0, 3.6, 6.4)),
        shape: Shape::Ellipsoid {
            rx: 0.42,
            ry: 0.42,
            rz: 0.35,
        },
        color: SILVER,
        cel_shaded: true,
        glossy: true,
        outline_group: false,
    });
    parts.push(Part {
        xform: body.mul(&Mat4::translate(0.0, 2.6, 6.6)),
        shape: Shape::Ellipsoid {
            rx: 0.98,
            ry: 0.98,
            rz: 0.45,
        },
        color: GOLD,
        cel_shaded: true,
        glossy: true,
        outline_group: true,
    });

    // Fluffy 2-segment curved tail
    let tail_base = body
        .mul(&Mat4::translate(0.0, 4.4, -5.0))
        .mul(&Mat4::rot_y(p.tail_yaw))
        .mul(&Mat4::rot_x(p.tail_pitch));
    parts.push(Part {
        xform: tail_base,
        shape: Shape::Capsule {
            a: [0.0, 0.0, 0.0],
            b: [0.0, 0.0, -3.4],
            r: 1.2,
        },
        color: COAT,
        cel_shaded: true,
        glossy: false,
        outline_group: true,
    });
    let tail_tip = tail_base
        .mul(&Mat4::translate(0.0, 0.0, -3.4))
        .mul(&Mat4::rot_y(p.tail_tip_yaw));
    parts.push(Part {
        xform: tail_tip,
        shape: Shape::Capsule {
            a: [0.0, 0.0, 0.0],
            b: [0.0, 0.35, -2.6],
            r: 1.15,
        },
        color: CREAM,
        cel_shaded: true,
        glossy: false,
        outline_group: true,
    });

    // Big cute puppy head + chubby cheeks + rosy blush + rounded muzzle + button nose
    let head = body
        .mul(&Mat4::translate(0.0, 8.3 - p.head_drop, 6.0))
        .mul(&Mat4::rot_x(p.head_pitch - p.body_pitch))
        .mul(&Mat4::rot_y(p.head_yaw))
        .mul(&Mat4::rot_z(p.head_roll));

    parts.push(Part {
        xform: head,
        shape: Shape::Ellipsoid {
            rx: 5.1,
            ry: 4.5,
            rz: 4.3,
        },
        color: COAT,
        cel_shaded: true,
        glossy: false,
        outline_group: true,
    });
    // Cute chubby cheeks + soft rosy blush spots
    for side in [-1.0f32, 1.0] {
        parts.push(Part {
            xform: head.mul(&Mat4::translate(side * 3.85, -1.35, 1.75)),
            shape: Shape::Ellipsoid {
                rx: 1.8,
                ry: 1.65,
                rz: 1.8,
            },
            color: CREAM,
            cel_shaded: true,
            glossy: false,
            outline_group: true,
        });
        parts.push(Part {
            xform: head.mul(&Mat4::translate(side * 3.25, -0.65, 3.25)),
            shape: Shape::Ellipsoid {
                rx: 0.72,
                ry: 0.45,
                rz: 0.35,
            },
            color: BLUSH,
            cel_shaded: false,
            glossy: false,
            outline_group: false,
        });
    }
    // Cream forehead blaze
    parts.push(Part {
        xform: head.mul(&Mat4::translate(0.0, 1.5, 3.5)),
        shape: Shape::Ellipsoid {
            rx: 1.1,
            ry: 2.35,
            rz: 0.9,
        },
        color: CREAM,
        cel_shaded: true,
        glossy: false,
        outline_group: false,
    });
    // Cute rounded puppy muzzle (2 overlapping cheek-muzzle puffs for ":3" look)
    for side in [-1.0f32, 1.0] {
        parts.push(Part {
            xform: head.mul(&Mat4::translate(side * 0.95, -1.85, 4.4)),
            shape: Shape::Ellipsoid {
                rx: 1.75,
                ry: 1.45,
                rz: 2.0,
            },
            color: CREAM,
            cel_shaded: true,
            glossy: false,
            outline_group: true,
        });
        // Subtle whisker dots
        for wx in [0.4f32, 0.95] {
            parts.push(Part {
                xform: head.mul(&Mat4::translate(side * (1.1 + wx), -1.75, 5.95)),
                shape: Shape::Ellipsoid {
                    rx: 0.14,
                    ry: 0.14,
                    rz: 0.14,
                },
                color: COAT_EAR,
                cel_shaded: false,
                glossy: false,
                outline_group: false,
            });
        }
    }
    // Glossy button nose
    parts.push(Part {
        xform: head.mul(&Mat4::translate(0.0, -0.85, 6.25)),
        shape: Shape::Ellipsoid {
            rx: 1.15,
            ry: 0.78,
            rz: 0.7,
        },
        color: NOSE,
        cel_shaded: true,
        glossy: true,
        outline_group: true,
    });

    // Big expressive anime/cartoon puppy eyes + eyebrows
    for side in [-1.0f32, 1.0] {
        parts.push(Part {
            xform: head.mul(&Mat4::translate(side * 2.4, 2.25 + p.brow_lift, 3.7)),
            shape: Shape::Capsule {
                a: [-0.7, -0.1, 0.0],
                b: [0.7, 0.18, 0.0],
                r: 0.3,
            },
            color: COAT_EAR,
            cel_shaded: false,
            glossy: false,
            outline_group: false,
        });

        match p.eyes {
            EyeStyle::Open => {
                parts.push(Part {
                    xform: head.mul(&Mat4::translate(side * 2.4, 0.65, 3.72)),
                    shape: Shape::Ellipsoid {
                        rx: 1.0,
                        ry: 1.18,
                        rz: 0.48,
                    },
                    color: EYE_IRIS,
                    cel_shaded: false,
                    glossy: false,
                    outline_group: true,
                });
                parts.push(Part {
                    xform: head.mul(&Mat4::translate(side * 2.4, 0.65, 3.94)),
                    shape: Shape::Ellipsoid {
                        rx: 0.7,
                        ry: 0.85,
                        rz: 0.35,
                    },
                    color: EYE_PUPIL,
                    cel_shaded: false,
                    glossy: false,
                    outline_group: false,
                });
                // Big top-left sparkle + tiny bottom-right sparkle
                parts.push(Part {
                    xform: head.mul(&Mat4::translate(side * 2.4 - 0.3, 1.1, 4.16)),
                    shape: Shape::Ellipsoid {
                        rx: 0.36,
                        ry: 0.38,
                        rz: 0.22,
                    },
                    color: GLINT,
                    cel_shaded: false,
                    glossy: false,
                    outline_group: false,
                });
                parts.push(Part {
                    xform: head.mul(&Mat4::translate(side * 2.4 + 0.32, 0.3, 4.12)),
                    shape: Shape::Ellipsoid {
                        rx: 0.17,
                        ry: 0.17,
                        rz: 0.16,
                    },
                    color: GLINT,
                    cel_shaded: false,
                    glossy: false,
                    outline_group: false,
                });
            }
            EyeStyle::Wide => {
                parts.push(Part {
                    xform: head.mul(&Mat4::translate(side * 2.4, 0.7, 3.68)),
                    shape: Shape::Ellipsoid {
                        rx: 1.2,
                        ry: 1.32,
                        rz: 0.42,
                    },
                    color: GLINT,
                    cel_shaded: false,
                    glossy: false,
                    outline_group: true,
                });
                parts.push(Part {
                    xform: head.mul(&Mat4::translate(side * 2.4, 0.7, 3.94)),
                    shape: Shape::Ellipsoid {
                        rx: 0.66,
                        ry: 0.78,
                        rz: 0.32,
                    },
                    color: EYE_PUPIL,
                    cel_shaded: false,
                    glossy: false,
                    outline_group: false,
                });
                parts.push(Part {
                    xform: head.mul(&Mat4::translate(side * 2.4 - 0.24, 1.0, 4.14)),
                    shape: Shape::Ellipsoid {
                        rx: 0.28,
                        ry: 0.28,
                        rz: 0.18,
                    },
                    color: GLINT,
                    cel_shaded: false,
                    glossy: false,
                    outline_group: false,
                });
            }
            EyeStyle::Happy => {
                parts.push(Part {
                    xform: head.mul(&Mat4::translate(side * 2.4, 0.65, 3.85)),
                    shape: Shape::Capsule {
                        a: [-0.75, -0.25, 0.0],
                        b: [0.0, 0.4, 0.0],
                        r: 0.3,
                    },
                    color: EYE_PUPIL,
                    cel_shaded: false,
                    glossy: false,
                    outline_group: false,
                });
                parts.push(Part {
                    xform: head.mul(&Mat4::translate(side * 2.4, 0.65, 3.85)),
                    shape: Shape::Capsule {
                        a: [0.0, 0.4, 0.0],
                        b: [0.75, -0.25, 0.0],
                        r: 0.3,
                    },
                    color: EYE_PUPIL,
                    cel_shaded: false,
                    glossy: false,
                    outline_group: false,
                });
            }
            EyeStyle::Closed => {
                parts.push(Part {
                    xform: head.mul(&Mat4::translate(side * 2.4, 0.4, 3.85)),
                    shape: Shape::Capsule {
                        a: [-0.78, 0.0, 0.0],
                        b: [0.78, 0.0, 0.0],
                        r: 0.26,
                    },
                    color: EYE_PUPIL,
                    cel_shaded: false,
                    glossy: false,
                    outline_group: false,
                });
            }
        }
    }

    // Happy mouth + cute pink tongue
    if p.mouth_open {
        parts.push(Part {
            xform: head.mul(&Mat4::translate(0.0, -2.85, 4.95)),
            shape: Shape::Ellipsoid {
                rx: 1.45,
                ry: 0.65,
                rz: 0.9,
            },
            color: MOUTH_DARK,
            cel_shaded: false,
            glossy: false,
            outline_group: false,
        });
        parts.push(Part {
            xform: head.mul(&Mat4::translate(0.0, -3.45, 5.25)),
            shape: Shape::Ellipsoid {
                rx: 0.98,
                ry: 1.15,
                rz: 0.52,
            },
            color: TONGUE,
            cel_shaded: true,
            glossy: true,
            outline_group: true,
        });
    }

    // Soft floppy rounded puppy ears with warm pink-tan inner lining
    for (idx, side) in [-1.0f32, 1.0].into_iter().enumerate() {
        let ear_rot = if idx == 0 { -p.ear_lift } else { p.ear_lift };
        let ear_holder = head
            .mul(&Mat4::translate(side * 4.5, 2.7, -0.3))
            .mul(&Mat4::rot_z(ear_rot));
        parts.push(Part {
            xform: ear_holder,
            shape: Shape::Capsule {
                a: [side * 0.35, 0.0, 0.0],
                b: [side * 0.95, -4.2, 0.35],
                r: 1.38,
            },
            color: COAT_EAR,
            cel_shaded: true,
            glossy: false,
            outline_group: true,
        });
        parts.push(Part {
            xform: ear_holder,
            shape: Shape::Capsule {
                a: [side * 0.15, -0.45, 0.62],
                b: [side * 0.62, -3.6, 0.85],
                r: 0.72,
            },
            color: EAR_INNER,
            cel_shaded: true,
            glossy: false,
            outline_group: false,
        });
    }

    // 3D Head Accessories (Sunglasses, Crown, Party Hat)
    match accessory {
        AccessoryKind::Sunglasses => {
            for side in [-1.0f32, 1.0] {
                parts.push(Part {
                    xform: head.mul(&Mat4::translate(side * 2.25, 0.7, 4.15)),
                    shape: Shape::Ellipsoid {
                        rx: 1.55,
                        ry: 1.15,
                        rz: 0.45,
                    },
                    color: 0x1A1D24,
                    cel_shaded: false,
                    glossy: true,
                    outline_group: true,
                });
                parts.push(Part {
                    xform: head.mul(&Mat4::translate(side * 2.25 - 0.35, 1.05, 4.48)),
                    shape: Shape::Ellipsoid {
                        rx: 0.42,
                        ry: 0.16,
                        rz: 0.18,
                    },
                    color: GLINT,
                    cel_shaded: false,
                    glossy: false,
                    outline_group: false,
                });
            }
            parts.push(Part {
                xform: head.mul(&Mat4::translate(0.0, 0.95, 4.2)),
                shape: Shape::Capsule {
                    a: [-1.2, 0.0, 0.0],
                    b: [1.2, 0.0, 0.0],
                    r: 0.25,
                },
                color: 0x1A1D24,
                cel_shaded: false,
                glossy: false,
                outline_group: false,
            });
        }
        AccessoryKind::Crown => {
            let crown = head.mul(&Mat4::translate(0.0, 4.3, 0.3));
            parts.push(Part {
                xform: crown,
                shape: Shape::Ellipsoid {
                    rx: 2.3,
                    ry: 0.85,
                    rz: 2.1,
                },
                color: GOLD,
                cel_shaded: true,
                glossy: true,
                outline_group: true,
            });
            for (cx, cz) in [(-1.3f32, 0.8f32), (0.0, 1.3), (1.3, 0.8), (0.0, -1.2)] {
                parts.push(Part {
                    xform: crown.mul(&Mat4::translate(cx, 0.95, cz)),
                    shape: Shape::Ellipsoid {
                        rx: 0.55,
                        ry: 0.95,
                        rz: 0.55,
                    },
                    color: GOLD,
                    cel_shaded: true,
                    glossy: true,
                    outline_group: true,
                });
            }
        }
        AccessoryKind::PartyHat => {
            let hat = head
                .mul(&Mat4::translate(0.0, 4.2, 0.2))
                .mul(&Mat4::rot_z(-0.12));
            for (hy, hr, col) in [
                (0.3f32, 2.1f32, 0xE64865),
                (1.5, 1.5, 0x4CC9F0),
                (2.6, 0.95, 0xF7D046),
            ] {
                parts.push(Part {
                    xform: hat.mul(&Mat4::translate(0.0, hy, 0.0)),
                    shape: Shape::Ellipsoid {
                        rx: hr,
                        ry: 0.9,
                        rz: hr,
                    },
                    color: col,
                    cel_shaded: true,
                    glossy: false,
                    outline_group: true,
                });
            }
            parts.push(Part {
                xform: hat.mul(&Mat4::translate(0.0, 3.6, 0.0)),
                shape: Shape::Ellipsoid {
                    rx: 0.8,
                    ry: 0.8,
                    rz: 0.8,
                },
                color: GLINT,
                cel_shaded: true,
                glossy: false,
                outline_group: true,
            });
        }
        AccessoryKind::None => {}
    }

    // Chubby 2-segment puppy legs + rounded paws + cute toe bumps
    let leg_y = (HIP_Y + p.bob - p.body_drop * 1.05).max(1.5);
    let leg_specs = [
        (2.55f32, 3.7f32, p.front_left, p.knee_fl),
        (-2.55, 3.7, p.front_right, p.knee_fr),
        (2.55, -3.6, p.back_left, p.knee_bl),
        (-2.55, -3.6, p.back_right, p.knee_br),
    ];
    for (lx, lz, hip_angle, knee_angle) in leg_specs {
        let hip = root
            .mul(&Mat4::translate(lx, leg_y, lz))
            .mul(&Mat4::rot_x(hip_angle));
        parts.push(Part {
            xform: hip,
            shape: Shape::Capsule {
                a: [0.0, 0.0, 0.0],
                b: [0.0, -2.4, 0.0],
                r: 1.48,
            },
            color: COAT,
            cel_shaded: true,
            glossy: false,
            outline_group: true,
        });
        let knee = hip
            .mul(&Mat4::translate(0.0, -2.4, 0.0))
            .mul(&Mat4::rot_x(knee_angle));
        parts.push(Part {
            xform: knee,
            shape: Shape::Capsule {
                a: [0.0, 0.0, 0.0],
                b: [0.0, -2.1, 0.0],
                r: 1.32,
            },
            color: COAT,
            cel_shaded: true,
            glossy: false,
            outline_group: true,
        });
        let paw = knee.mul(&Mat4::translate(0.0, -2.65, 0.35));
        parts.push(Part {
            xform: paw,
            shape: Shape::Ellipsoid {
                rx: 1.58,
                ry: 0.95,
                rz: 1.85,
            },
            color: CREAM,
            cel_shaded: true,
            glossy: false,
            outline_group: true,
        });
        for tx in [-0.75f32, 0.0, 0.75] {
            parts.push(Part {
                xform: paw.mul(&Mat4::translate(tx, -0.2, 1.5)),
                shape: Shape::Ellipsoid {
                    rx: 0.45,
                    ry: 0.48,
                    rz: 0.52,
                },
                color: CREAM,
                cel_shaded: true,
                glossy: false,
                outline_group: true,
            });
        }
    }

    // Floating 3D props
    match p.prop {
        PropKind::Question => {
            let slot = Mat4::translate(8.5, 20.0, 6.0);
            add_glyph(
                &mut parts,
                slot,
                &["###", "..#", ".##", ".#.", "...", ".#."],
                collar_color,
                1.0,
            );
        }
        PropKind::Zzz => {
            let z = ["###", ".#.", "###"];
            for (i, u) in [0.5f32, 0.7, 0.9].into_iter().enumerate() {
                let y = 13.5 + i as f32 * 2.8 + (time * 1.5 - i as f32).sin() * 0.5;
                let slot = Mat4::translate(5.5 + i as f32 * 2.0, y, 6.0);
                add_glyph(&mut parts, slot, &z, ZZZ_BLUE, u);
            }
        }
        PropKind::Dots => {
            for i in 0..3 {
                let y = 20.0 + (time * 4.0 - i as f32 * 0.9).sin().max(0.0);
                let slot = Mat4::translate(5.0 + i as f32 * 2.2, y, 6.0);
                add_glyph(&mut parts, slot, &["#"], collar_color, 1.1);
            }
        }
        PropKind::Hearts => {
            let h = ["#.#", "###", ".#."];
            for (i, (x, u)) in [(-8.5f32, 0.85f32), (8.5, 0.68)].into_iter().enumerate() {
                let y = 18.0 + ((time * 2.0 + i as f32 * 2.5) % 5.0);
                let slot = Mat4::translate(x, y, 6.0);
                add_glyph(&mut parts, slot, &h, TONGUE, u);
            }
        }
        PropKind::None => {}
    }

    parts
}

fn add_glyph(out: &mut Vec<Part>, slot: Mat4, rows: &[&str], color: u32, unit: f32) {
    let h = rows.len() as f32;
    for (ry, row) in rows.iter().enumerate() {
        let w = row.len() as f32;
        for (rx, ch) in row.bytes().enumerate() {
            if ch == b'#' {
                let ox = (rx as f32 - (w - 1.0) * 0.5) * unit;
                let oy = ((h - 1.0) * 0.5 - ry as f32) * unit;
                out.push(Part {
                    xform: slot.mul(&Mat4::translate(ox, oy, 0.0)),
                    shape: Shape::Ellipsoid {
                        rx: unit * 0.55,
                        ry: unit * 0.55,
                        rz: unit * 0.55,
                    },
                    color,
                    cel_shaded: false,
                    glossy: false,
                    outline_group: false,
                });
            }
        }
    }
}

pub fn draw(
    buf: &mut [u32],
    w: usize,
    h: usize,
    cx: f32,
    ground: f32,
    scale: f32,
    pose: &AnimPose,
    collar: u32,
    toy: ToyKind,
    accessory: AccessoryKind,
    asleep: bool,
    frame: u64,
) {
    const CAM_PITCH: f32 = 0.35;
    let (sp, cp) = CAM_PITCH.sin_cos();

    // Soft radial-falloff ground shadow (shrinks slightly when jumping)
    let height_factor = (1.0 - pose.bob * 0.055).clamp(0.65, 1.0);
    let shadow_rx = (10.5 * scale * height_factor).round() as i32;
    let shadow_ry = (3.0 * scale * height_factor).round().max(6.0) as i32;
    let scx = cx.round() as i32;
    let scy = ground.round() as i32;
    for dy in -shadow_ry..=shadow_ry {
        let py = scy + dy;
        if py < 0 || py >= h as i32 {
            continue;
        }
        let ny = dy as f32 / shadow_ry.max(1) as f32;
        for dx in -shadow_rx..=shadow_rx {
            let px = scx + dx;
            if px < 0 || px >= w as i32 {
                continue;
            }
            let nx = dx as f32 / shadow_rx.max(1) as f32;
            let r2 = nx * nx + ny * ny;
            if r2 < 1.0 {
                let falloff = (1.0 - r2).powf(1.6);
                let a = (falloff * 96.0).round() as u32;
                if a > 0 {
                    buf[py as usize * w + px as usize] = a << 24;
                }
            }
        }
    }

    let sun = norm([0.38, 0.78, 0.50]);
    let view_dir = [0.0f32, sp, cp];
    let half_vec = norm([
        sun[0] + view_dir[0],
        sun[1] + view_dir[1],
        sun[2] + view_dir[2],
    ]);
    let time = frame as f32 / 60.0;
    let parts = build_parts(pose, collar, toy, accessory, asleep, time);

    let mut depth = vec![f32::MIN; w * h];
    let mut mask = vec![0u8; w * h];

    let ray_dir_world = [0.0f32, -sp, -cp];
    let inv_scale = 1.0 / scale;

    for part in &parts {
        let (center_local, bound_r) = match part.shape {
            Shape::Ellipsoid { rx, ry, rz } => ([0.0, 0.0, 0.0], rx.max(ry).max(rz)),
            Shape::Capsule { a, b, r } => {
                let mid = [
                    (a[0] + b[0]) * 0.5,
                    (a[1] + b[1]) * 0.5,
                    (a[2] + b[2]) * 0.5,
                ];
                let d = sub(b, a);
                (mid, dot(d, d).sqrt() * 0.5 + r)
            }
        };
        let cw = part.xform.transform_point(center_local);
        let sx = cx + cw[0] * scale;
        let sy = ground - (cw[1] * cp - cw[2] * sp) * scale;
        let sr = bound_r * scale + 2.0;

        let min_x = (sx - sr).floor().max(0.0) as usize;
        let max_x = ((sx + sr).ceil() as usize).min(w);
        let min_y = (sy - sr).floor().max(0.0) as usize;
        let max_y = ((sy + sr).ceil() as usize).min(h);

        let rd = [
            part.xform.m[0][0] * ray_dir_world[0]
                + part.xform.m[1][0] * ray_dir_world[1]
                + part.xform.m[2][0] * ray_dir_world[2],
            part.xform.m[0][1] * ray_dir_world[0]
                + part.xform.m[1][1] * ray_dir_world[1]
                + part.xform.m[2][1] * ray_dir_world[2],
            part.xform.m[0][2] * ray_dir_world[0]
                + part.xform.m[1][2] * ray_dir_world[1]
                + part.xform.m[2][2] * ray_dir_world[2],
        ];

        for py in min_y..max_y {
            let wy_cam = (ground - (py as f32 + 0.5)) * inv_scale;
            let row = py * w;
            for px in min_x..max_x {
                let wx = (px as f32 + 0.5 - cx) * inv_scale;
                const Z_CAM_START: f32 = 50.0;
                let ro_world = [
                    wx,
                    wy_cam * cp + Z_CAM_START * sp,
                    -wy_cam * sp + Z_CAM_START * cp,
                ];
                let ro = part.xform.inv_point(ro_world);

                let hit = match part.shape {
                    Shape::Ellipsoid { rx, ry, rz } => {
                        let o = [ro[0] / rx, ro[1] / ry, ro[2] / rz];
                        let d = [rd[0] / rx, rd[1] / ry, rd[2] / rz];
                        let a_q = dot(d, d);
                        let b_q = dot(o, d);
                        let c_q = dot(o, o) - 1.0;
                        let disc = b_q * b_q - a_q * c_q;
                        if disc < 0.0 {
                            None
                        } else {
                            let t = (-b_q - disc.sqrt()) / a_q;
                            let hp = [ro[0] + rd[0] * t, ro[1] + rd[1] * t, ro[2] + rd[2] * t];
                            let n_local =
                                norm([hp[0] / (rx * rx), hp[1] / (ry * ry), hp[2] / (rz * rz)]);
                            Some((t, n_local))
                        }
                    }
                    Shape::Capsule { a, b, r } => intersect_capsule(ro, rd, a, b, r),
                };

                let Some((t_hit, n_local)) = hit else {
                    continue;
                };
                let z_cam = Z_CAM_START - t_hit;
                let idx = row + px;
                if z_cam <= depth[idx] {
                    continue;
                }
                depth[idx] = z_cam;
                if part.outline_group {
                    mask[idx] = 1;
                }

                let wn = part.xform.transform_dir(n_local);
                let mult = if part.cel_shaded {
                    let ndotl = dot(wn, sun);
                    if ndotl > 0.55 {
                        1.10
                    } else if ndotl > 0.05 {
                        0.97
                    } else {
                        0.79
                    }
                } else {
                    1.0
                };

                let spec = if part.glossy && dot(wn, half_vec) > 0.90 {
                    46.0
                } else {
                    0.0
                };
                let cr = (((part.color >> 16) & 0xFF) as f32 * mult + spec).min(255.0) as u32;
                let cg = (((part.color >> 8) & 0xFF) as f32 * mult + spec).min(255.0) as u32;
                let cb = ((part.color & 0xFF) as f32 * mult + spec).min(255.0) as u32;
                buf[idx] = 0xFF00_0000 | (cr << 16) | (cg << 8) | cb;
            }
        }
    }

    // Warm 1px cartoon silhouette outline pass
    for py in 1..h.saturating_sub(1) {
        let row = py * w;
        for px in 1..w.saturating_sub(1) {
            let idx = row + px;
            if mask[idx] == 0 {
                let adj = mask[idx - 1] | mask[idx + 1] | mask[idx - w] | mask[idx + w];
                if adj != 0 {
                    buf[idx] = OUTLINE;
                }
            }
        }
    }
}

fn intersect_capsule(ro: Vec3, rd: Vec3, pa: Vec3, pb: Vec3, r: f32) -> Option<(f32, Vec3)> {
    let ba = sub(pb, pa);
    let oa = sub(ro, pa);
    let baba = dot(ba, ba).max(1e-6);
    let bard = dot(ba, rd);
    let baoa = dot(ba, oa);
    let rdoa = dot(rd, oa);
    let oaoa = dot(oa, oa);

    let a = baba - bard * bard;
    let b = baba * rdoa - baoa * bard;
    let c = baba * oaoa - baoa * baoa - r * r * baba;
    let h = b * b - a * c;

    if h >= 0.0 && a.abs() > 1e-6 {
        let t = (-b - h.sqrt()) / a;
        let y = baoa + t * bard;
        if y > 0.0 && y < baba {
            let hp = [ro[0] + rd[0] * t, ro[1] + rd[1] * t, ro[2] + rd[2] * t];
            let proj = [
                pa[0] + ba[0] * (y / baba),
                pa[1] + ba[1] * (y / baba),
                pa[2] + ba[2] * (y / baba),
            ];
            return Some((t, norm(sub(hp, proj))));
        }
        let oc = if y <= 0.0 { oa } else { sub(ro, pb) };
        let b_s = dot(rd, oc);
        let c_s = dot(oc, oc) - r * r;
        let h_s = b_s * b_s - c_s;
        if h_s >= 0.0 {
            let t_s = -b_s - h_s.sqrt();
            let hp = [
                ro[0] + rd[0] * t_s,
                ro[1] + rd[1] * t_s,
                ro[2] + rd[2] * t_s,
            ];
            let cap_c = if y <= 0.0 { pa } else { pb };
            return Some((t_s, norm(sub(hp, cap_c))));
        }
    } else {
        for cap_c in [pa, pb] {
            let oc = sub(ro, cap_c);
            let b_s = dot(rd, oc);
            let c_s = dot(oc, oc) - r * r;
            let h_s = b_s * b_s - c_s;
            if h_s >= 0.0 {
                let t_s = -b_s - h_s.sqrt();
                let hp = [
                    ro[0] + rd[0] * t_s,
                    ro[1] + rd[1] * t_s,
                    ro[2] + rd[2] * t_s,
                ];
                return Some((t_s, norm(sub(hp, cap_c))));
            }
        }
    }
    None
}
