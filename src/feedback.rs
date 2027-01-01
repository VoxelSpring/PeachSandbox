//! Bounded, deterministic presentation. Nothing here changes world or inventory.
use crate::{
    block,
    drops::{Drop, LIMIT},
    mining::Mining,
};
use glam::{IVec3, Quat, Vec2, Vec3};
use peach_client::{Cuboid, Material, Mesh, Model, Result};
use peach_core::Camera;

const DROP_KEYS: [&str; LIMIT] = [
    "drop/000", "drop/001", "drop/002", "drop/003", "drop/004", "drop/005", "drop/006", "drop/007",
    "drop/008", "drop/009", "drop/010", "drop/011", "drop/012", "drop/013", "drop/014", "drop/015",
    "drop/016", "drop/017", "drop/018", "drop/019", "drop/020", "drop/021", "drop/022", "drop/023",
    "drop/024", "drop/025", "drop/026", "drop/027", "drop/028", "drop/029", "drop/030", "drop/031",
    "drop/032", "drop/033", "drop/034", "drop/035", "drop/036", "drop/037", "drop/038", "drop/039",
    "drop/040", "drop/041", "drop/042", "drop/043", "drop/044", "drop/045", "drop/046", "drop/047",
    "drop/048", "drop/049", "drop/050", "drop/051", "drop/052", "drop/053", "drop/054", "drop/055",
    "drop/056", "drop/057", "drop/058", "drop/059", "drop/060", "drop/061", "drop/062", "drop/063",
    "drop/064", "drop/065", "drop/066", "drop/067", "drop/068", "drop/069", "drop/070", "drop/071",
    "drop/072", "drop/073", "drop/074", "drop/075", "drop/076", "drop/077", "drop/078", "drop/079",
    "drop/080", "drop/081", "drop/082", "drop/083", "drop/084", "drop/085", "drop/086", "drop/087",
    "drop/088", "drop/089", "drop/090", "drop/091", "drop/092", "drop/093", "drop/094", "drop/095",
    "drop/096", "drop/097", "drop/098", "drop/099", "drop/100", "drop/101", "drop/102", "drop/103",
    "drop/104", "drop/105", "drop/106", "drop/107", "drop/108", "drop/109", "drop/110", "drop/111",
    "drop/112", "drop/113", "drop/114", "drop/115", "drop/116", "drop/117", "drop/118", "drop/119",
    "drop/120", "drop/121", "drop/122", "drop/123", "drop/124", "drop/125", "drop/126", "drop/127",
];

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
    drop_mesh: Mesh,
    burst: Option<Burst>,
    placement_age: u8,
    was_mining: bool,
    last_strike: f32,
    settle_age: u8,
    settle_from: f32,
}

fn cube(mesh: &mut Mesh, center: Vec3, size: Vec3, color: [u8; 3]) {
    mesh.cuboid(Cuboid {
        center,
        size,
        color,
        material: Material::Matte,
    });
}

fn hand() -> Mesh {
    let mut mesh = Mesh::default();
    cube(
        &mut mesh,
        Vec3::new(0.50, -0.28, -0.48),
        Vec3::new(0.16, 0.18, 0.34),
        [59, 111, 119],
    );
    cube(
        &mut mesh,
        Vec3::new(0.46, -0.20, -0.73),
        Vec3::new(0.17, 0.18, 0.20),
        [220, 166, 124],
    );
    mesh
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn swing(t: f32) -> f32 {
    if t < 0.2 {
        -0.18 * smooth(t / 0.2)
    } else if t < 0.5 {
        -0.18 + 1.18 * smooth((t - 0.2) / 0.3)
    } else {
        1. - smooth((t - 0.5) / 0.5)
    }
}

fn cracks(progress: f32, cell: IVec3) -> Mesh {
    let lines = [
        ([0., 0.], [-0.13, 0.12]),
        ([-0.13, 0.12], [-0.21, 0.29]),
        ([0., 0.], [0.16, 0.07]),
        ([0.16, 0.07], [0.27, 0.24]),
        ([0., 0.], [-0.06, -0.18]),
        ([-0.06, -0.18], [-0.25, -0.28]),
        ([0.16, 0.07], [0.33, -0.03]),
        ([-0.13, 0.12], [-0.32, 0.10]),
        ([-0.06, -0.18], [0.10, -0.32]),
        ([0.27, 0.24], [0.38, 0.37]),
        ([-0.21, 0.29], [-0.17, 0.43]),
        ([0.10, -0.32], [0.24, -0.43]),
    ];
    let mut mesh = Mesh::default();
    for (normal, right, up) in [
        (Vec3::X, Vec3::NEG_Z, Vec3::Y),
        (Vec3::NEG_X, Vec3::Z, Vec3::Y),
        (Vec3::Y, Vec3::X, Vec3::NEG_Z),
        (Vec3::NEG_Y, Vec3::X, Vec3::Z),
        (Vec3::Z, Vec3::X, Vec3::Y),
        (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y),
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
            mesh.quad(
                [
                    point(a - side),
                    point(b - side),
                    point(b + side),
                    point(a + side),
                ],
                [32, 25, 22],
                Material::Unlit,
            );
        }
    }
    mesh
}

fn debris(cell: IVec3, block: u16, age: u8) -> Mesh {
    let base: [u8; 3] = match block::item(block) {
        1 => [132, 153, 160],
        2 => [153, 108, 76],
        3 => [119, 166, 85],
        4 => [180, 121, 74],
        _ => [70, 130, 79],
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
        let mut models = vec![
            Model::new("feedback/hand", hand.clone()),
            Model::new("feedback/cracks", cracks(0., IVec3::ZERO)),
            Model::new("feedback/debris", debris(IVec3::ZERO, 1, 0)),
        ];
        models[CRACKS].visible = false;
        models[DEBRIS].visible = false;
        let mut drop_mesh = Mesh::default();
        cube(&mut drop_mesh, Vec3::ZERO, Vec3::splat(0.23), [255; 3]);
        for key in DROP_KEYS {
            let mut model = Model::new(key, drop_mesh.clone());
            model.visible = false;
            models.push(model);
        }
        Self {
            models,
            hand,
            drop_mesh,
            burst: None,
            placement_age: SWING_TICKS as u8,
            was_mining: false,
            last_strike: 0.,
            settle_age: 9,
            settle_from: 0.,
        }
    }

    pub fn models(&self) -> &[Model] {
        &self.models
    }

    pub fn advance(&mut self) {
        self.placement_age = self.placement_age.saturating_add(1);
        self.settle_age = self.settle_age.saturating_add(1);
        if let Some(burst) = &mut self.burst {
            burst.age += 1;
            if burst.age >= BURST_TICKS {
                self.burst = None;
            }
        }
    }

    pub fn broken(&mut self, cell: IVec3, block: u16) {
        self.burst = Some(Burst {
            cell,
            block,
            age: 0,
        });
        self.placement_age = SWING_TICKS as u8 / 2;
    }

    pub fn placed(&mut self) {
        self.placement_age = 0;
    }

    pub fn clear(&mut self) {
        self.burst = None;
        self.placement_age = SWING_TICKS as u8;
        self.was_mining = false;
        self.last_strike = 0.;
        self.settle_age = 9;
        self.settle_from = 0.;
    }

    pub fn update(
        &mut self,
        camera: Camera,
        mining: Option<Mining>,
        hidden: bool,
        drops: &[Drop],
        ticks: u64,
    ) -> Result<()> {
        let forward = camera.direction();
        let right = Vec3::new(camera.yaw.cos(), 0., camera.yaw.sin());
        let up = right.cross(forward);
        let phase = mining.map_or(self.placement_age as f32 / SWING_TICKS as f32, |m| {
            (m.elapsed % SWING_TICKS) as f32 / SWING_TICKS as f32
        });
        if self.was_mining && mining.is_none() {
            self.settle_age = 0;
            self.settle_from = self.last_strike;
        }
        let strike = if phase < 1. {
            swing(phase)
        } else {
            self.settle_from * (1. - smooth(self.settle_age as f32 / 9.))
        };
        self.was_mining = mining.is_some();
        self.last_strike = strike;
        let rotation = Quat::from_rotation_z(0.22 * strike) * Quat::from_rotation_x(0.35 * strike);
        let pivot = Vec3::new(0.58, -0.4, -0.15);
        let mut vertices = self.hand.vertices.clone();
        for vertex in &mut vertices {
            let p =
                pivot + rotation * (vertex.position - pivot) + Vec3::new(-0.08, 0., -0.08) * strike;
            let n = rotation * vertex.normal;
            vertex.position = camera.eye + right * p.x + up * p.y - forward * p.z;
            vertex.normal = right * n.x + up * n.y - forward * n.z;
        }
        self.models[HAND].visible = !hidden;
        self.models[HAND].update_vertices(vertices)?;
        self.models[CRACKS].visible = mining.is_some() && !hidden;
        if let Some(mining) = mining {
            self.models[CRACKS].update_vertices(cracks(mining.progress(), mining.cell).vertices)?;
        }
        self.models[DEBRIS].visible = self.burst.is_some() && !hidden;
        if let Some(burst) = &self.burst {
            self.models[DEBRIS]
                .update_vertices(debris(burst.cell, burst.block, burst.age).vertices)?;
        }
        for index in 0..LIMIT {
            let model = &mut self.models[3 + index];
            model.visible = index < drops.len();
            let Some(drop) = drops.get(index) else {
                continue;
            };
            let seconds = ticks as f32 / 60.;
            let phase = seconds * 0.9 + index as f32 * 0.71;
            let rotation = Quat::from_rotation_y(phase) * Quat::from_rotation_x(0.08);
            let center = drop.center() + Vec3::Y * (0.04 + 0.02 * (phase * 2.).sin());
            let mut vertices = self.drop_mesh.vertices.clone();
            for vertex in &mut vertices {
                vertex.color = match drop.item {
                    1 => {
                        if vertex.normal.y > 0.5 {
                            [160, 175, 180]
                        } else {
                            [125, 145, 152]
                        }
                    }
                    2 => {
                        if vertex.normal.y > 0.5 {
                            [172, 125, 88]
                        } else {
                            [142, 98, 66]
                        }
                    }
                    3 => {
                        if vertex.normal.y > 0.5 {
                            [119, 178, 85]
                        } else {
                            [153, 108, 76]
                        }
                    }
                    4 => {
                        if vertex.normal.y.abs() > 0.5 {
                            [218, 173, 116]
                        } else {
                            [146, 95, 55]
                        }
                    }
                    _ => {
                        if vertex.normal.y > 0.5 {
                            [88, 155, 91]
                        } else {
                            [59, 120, 70]
                        }
                    }
                };
                vertex.position = center + rotation * vertex.position;
                vertex.normal = rotation * vertex.normal;
            }
            model.update_vertices(vertices)?;
        }
        Ok(())
    }
}

impl Default for Feedback {
    fn default() -> Self {
        Self::new()
    }
}
