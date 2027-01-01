//! Bounded, deterministic presentation. Nothing here changes world or inventory.
use crate::{block, mining::Mining};
use glam::{IVec3, Quat, Vec2, Vec3};
use peach_client::{Cuboid, Material, Mesh, Model, Result};
use peach_core::Camera;

const HAND: usize = 0;
const CRACKS: usize = 1;
const DEBRIS: usize = 2;
const BURST_TICKS: u8 = 30;
const SWING_TICKS: u16 = 18;

struct Burst {
    cell: IVec3,
    block: u16,
    age: u8,
}

pub struct Feedback {
    models: Vec<Model>,
    hand: Mesh,
    burst: Option<Burst>,
    placement_age: u8,
    was_mining: bool,
    last_strike: f32,
    settle_age: u8,
    settle_from: f32,
}

fn cube(mesh: &mut Mesh, center: Vec3, size: Vec3, color: [u8; 3]) {
    mesh.cuboid(Cuboid { center, size, color, material: Material::Matte });
}

fn hand() -> Mesh {
    let mut mesh = Mesh::default();
    cube(&mut mesh, Vec3::new(0.50, -0.28, -0.48), Vec3::new(0.16, 0.18, 0.34), [59, 111, 119]);
    cube(&mut mesh, Vec3::new(0.46, -0.20, -0.73), Vec3::new(0.17, 0.18, 0.20), [220, 166, 124]);
    mesh
}

fn smooth(t: f32) -> f32 { let t = t.clamp(0., 1.); t * t * (3. - 2. * t) }

fn swing(t: f32) -> f32 {
    if t < 0.2 { -0.18 * smooth(t / 0.2) }
    else if t < 0.5 { -0.18 + 1.18 * smooth((t - 0.2) / 0.3) }
    else { 1. - smooth((t - 0.5) / 0.5) }
}

fn cracks(progress: f32, cell: IVec3) -> Mesh {
    let lines = [
        ([0., 0.], [-0.13, 0.12]), ([-0.13, 0.12], [-0.21, 0.29]),
        ([0., 0.], [0.16, 0.07]), ([0.16, 0.07], [0.27, 0.24]),
        ([0., 0.], [-0.06, -0.18]), ([-0.06, -0.18], [-0.25, -0.28]),
        ([0.16, 0.07], [0.33, -0.03]), ([-0.13, 0.12], [-0.32, 0.10]),
        ([-0.06, -0.18], [0.10, -0.32]), ([0.27, 0.24], [0.38, 0.37]),
        ([-0.21, 0.29], [-0.17, 0.43]), ([0.10, -0.32], [0.24, -0.43]),
    ];
    let mut mesh = Mesh::default();
    for (normal, right, up) in [
        (Vec3::X, Vec3::NEG_Z, Vec3::Y), (Vec3::NEG_X, Vec3::Z, Vec3::Y),
        (Vec3::Y, Vec3::X, Vec3::NEG_Z), (Vec3::NEG_Y, Vec3::X, Vec3::Z),
        (Vec3::Z, Vec3::X, Vec3::Y), (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y),
    ] {
        let center = cell.as_vec3() + Vec3::splat(0.5) + normal * 0.502;
        for (i, (a, b)) in lines.into_iter().enumerate() {
            let a = Vec2::from_array(a);
            let delta = Vec2::from_array(b) - a;
            let amount = (progress * lines.len() as f32 - i as f32 + 1.).clamp(0.001, 1.);
            let b = a + delta * amount;
            let width = 0.002 + 0.008 * progress;
            let side = Vec2::new(-delta.y, delta.x).normalize() * width;
            let point = |p: Vec2| center + right * p.x + up * p.y;
            mesh.quad([point(a - side), point(b - side), point(b + side), point(a + side)], [32, 25, 22], Material::Unlit);
        }
    }
    mesh
}

fn debris(cell: IVec3, block: u16, age: u8) -> Mesh {
    let base: [u8; 3] = match block::item(block) {
        1 => [132, 153, 160], 2 => [153, 108, 76], 3 => [119, 166, 85],
        4 => [180, 121, 74], _ => [70, 130, 79],
    };
    let t = age as f32 / 60.;
    let left = (1. - age as f32 / BURST_TICKS as f32).max(0.01);
    let mut mesh = Mesh::default();
    for i in 0..16 {
        let angle = i as f32 * 2.399963;
        let direction = Vec3::new(angle.cos(), 0.7 + (i % 4) as f32 * 0.22, angle.sin());
        let velocity = direction * (1.2 + (i % 3) as f32 * 0.35);
        let origin = cell.as_vec3() + Vec3::splat(0.5) + direction * 0.28;
        let center = origin + velocity * t - Vec3::Y * (3.5 * t * t);
        let size = Vec3::splat((0.045 + (i % 3) as f32 * 0.014) * left);
        let color = base.map(|v| (v as f32 * (0.8 + (i % 3) as f32 * 0.1)) as u8);
        cube(&mut mesh, center, size, color);
    }
    mesh
}

impl Feedback {
    pub fn new() -> Self {
        let hand = hand();
        let mut models = vec![Model::new("feedback/hand", hand.clone()),
            Model::new("feedback/cracks", cracks(0., IVec3::ZERO)),
            Model::new("feedback/debris", debris(IVec3::ZERO, 1, 0))];
        models[CRACKS].visible = false;
        models[DEBRIS].visible = false;
        Self { models, hand, burst: None, placement_age: SWING_TICKS as u8, was_mining: false, last_strike: 0., settle_age: 9, settle_from: 0. }
    }

    pub fn models(&self) -> &[Model] { &self.models }

    pub fn advance(&mut self) {
        self.placement_age = self.placement_age.saturating_add(1);
        self.settle_age = self.settle_age.saturating_add(1);
        if let Some(burst) = &mut self.burst {
            burst.age += 1;
            if burst.age >= BURST_TICKS { self.burst = None; }
        }
    }

    pub fn broken(&mut self, cell: IVec3, block: u16) {
        self.burst = Some(Burst { cell, block, age: 0 });
        self.placement_age = SWING_TICKS as u8 / 2;
    }

    pub fn placed(&mut self) { self.placement_age = 0; }

    pub fn clear(&mut self) {
        self.burst = None;
        self.placement_age = SWING_TICKS as u8;
        self.was_mining = false;
        self.last_strike = 0.;
        self.settle_age = 9;
        self.settle_from = 0.;
    }

    pub fn update(&mut self, camera: Camera, mining: Option<Mining>, hidden: bool) -> Result<()> {
        let forward = camera.direction();
        let right = Vec3::new(camera.yaw.cos(), 0., camera.yaw.sin());
        let up = right.cross(forward);
        let phase = mining.map_or(self.placement_age as f32 / SWING_TICKS as f32, |m| (m.elapsed % SWING_TICKS) as f32 / SWING_TICKS as f32);
        if self.was_mining && mining.is_none() { self.settle_age = 0; self.settle_from = self.last_strike; }
        let strike = if phase < 1. { swing(phase) } else { self.settle_from * (1. - smooth(self.settle_age as f32 / 9.)) };
        self.was_mining = mining.is_some();
        self.last_strike = strike;
        let rotation = Quat::from_rotation_z(0.45 * strike) * Quat::from_rotation_x(0.65 * strike);
        let pivot = Vec3::new(0.58, -0.4, -0.15);
        let mut vertices = self.hand.vertices.clone();
        for vertex in &mut vertices {
            let p = pivot + rotation * (vertex.position - pivot) + Vec3::new(-0.15, 0., -0.12) * strike;
            let n = rotation * vertex.normal;
            vertex.position = camera.eye + right * p.x + up * p.y - forward * p.z;
            vertex.normal = right * n.x + up * n.y - forward * n.z;
        }
        self.models[HAND].visible = !hidden;
        self.models[HAND].update_vertices(vertices)?;
        self.models[CRACKS].visible = mining.is_some() && !hidden;
        if let Some(mining) = mining { self.models[CRACKS].update_vertices(cracks(mining.progress(), mining.cell).vertices)?; }
        self.models[DEBRIS].visible = self.burst.is_some() && !hidden;
        if let Some(burst) = &self.burst { self.models[DEBRIS].update_vertices(debris(burst.cell, burst.block, burst.age).vertices)?; }
        Ok(())
    }
}

impl Default for Feedback { fn default() -> Self { Self::new() } }
