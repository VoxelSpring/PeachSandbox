use crate::block;
use glam::{IVec3, Vec3};
use peach_client::{Material, Mesh, MeshPart, Result};
use peach_core::character::Collider;
use peach_voxel::{CHUNK_SIZE, VoxelWorld};
use std::collections::BTreeSet;

pub const SIZE: i32 = 64;
pub const HEIGHT: i32 = 32;
pub const DEFAULT_SEED: u32 = 20270101;

pub fn in_bounds(cell: IVec3) -> bool {
    (0..SIZE).contains(&cell.x) && (0..HEIGHT).contains(&cell.y) && (0..SIZE).contains(&cell.z)
}

fn hash(seed: u32, x: i32, z: i32) -> u32 {
    let mut n = seed ^ (x as u32).wrapping_mul(374761393) ^ (z as u32).wrapping_mul(668265263);
    n = (n ^ (n >> 13)).wrapping_mul(1274126177);
    n ^ (n >> 16)
}

pub fn ground(seed: u32, x: i32, z: i32) -> i32 {
    if (x - 32).abs() <= 6 && (z - 32).abs() <= 6 {
        return 5;
    }
    3 + (hash(seed, x / 6, z / 6) % 4) as i32
}

pub fn generate(seed: u32) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    let mut edit = world.begin_edit();
    for z in 0..SIZE {
        for x in 0..SIZE {
            let top = ground(seed, x, z);
            for y in 0..=top {
                let block = if y == 0 || y < top - 2 {
                    1
                } else if y == top {
                    3
                } else {
                    2
                };
                edit.set(IVec3::new(x, y, z), block);
            }
        }
    }
    world.commit(edit).expect("new world transaction");
    for gz in 0..7 {
        for gx in 0..7 {
            let n = hash(seed.wrapping_add(1), gx, gz);
            let x = 4 + gx * 8 + (n % 3) as i32;
            let z = 4 + gz * 8 + ((n >> 8) % 3) as i32;
            if (x - 32).abs() < 9 && (z - 32).abs() < 9 {
                continue;
            }
            let base = ground(seed, x, z) + 1;
            for y in base..base + 4 {
                world.set(IVec3::new(x, y, z), 4);
            }
            for dy in 2..=4_i32 {
                for dx in -2..=2_i32 {
                    for dz in -2..=2_i32 {
                        if dx.abs() + dz.abs() + (dy - 3).abs() > 4 {
                            continue;
                        }
                        let cell = IVec3::new(x + dx, base + dy, z + dz);
                        if in_bounds(cell) && world.get(cell) == 0 {
                            world.set(cell, 5);
                        }
                    }
                }
            }
        }
    }
    world
}

pub fn spawn(world: &VoxelWorld) -> Vec3 {
    let top = (0..HEIGHT)
        .rev()
        .find(|y| world.get(IVec3::new(32, *y, 32)) != 0)
        .unwrap_or(0);
    Vec3::new(32.5, top as f32 + 1.01, 32.5)
}

pub fn solid(cell: IVec3) -> Collider {
    Collider::aabb(cell.as_vec3(), (cell + IVec3::ONE).as_vec3())
}

pub fn colliders(world: &VoxelWorld, feet: Vec3) -> Vec<Collider> {
    let size = SIZE as f32;
    let mut solids = vec![
        Collider::aabb(
            Vec3::new(-1., -1., -1.),
            Vec3::new(size + 1., 0., size + 1.),
        ),
        Collider::aabb(Vec3::new(-1., 0., -1.), Vec3::new(0., 40., size + 1.)),
        Collider::aabb(
            Vec3::new(size, 0., -1.),
            Vec3::new(size + 1., 40., size + 1.),
        ),
        Collider::aabb(Vec3::new(0., 0., -1.), Vec3::new(size, 40., 0.)),
        Collider::aabb(Vec3::new(0., 0., size), Vec3::new(size, 40., size + 1.)),
    ];
    let min = (feet - Vec3::splat(2.)).floor().as_ivec3();
    let max = (feet + Vec3::new(2., 4., 2.)).floor().as_ivec3();
    for z in min.z..=max.z {
        for y in min.y..=max.y {
            for x in min.x..=max.x {
                let cell = IVec3::new(x, y, z);
                if world.get(cell) != 0 {
                    solids.push(solid(cell));
                }
            }
        }
    }
    solids
}

pub fn affected(cell: IVec3) -> BTreeSet<[i32; 3]> {
    let key = cell.div_euclid(IVec3::splat(CHUNK_SIZE));
    let mut keys = BTreeSet::from([key.to_array()]);
    for normal in [
        IVec3::X,
        IVec3::NEG_X,
        IVec3::Y,
        IVec3::NEG_Y,
        IVec3::Z,
        IVec3::NEG_Z,
    ] {
        let next = (cell + normal).div_euclid(IVec3::splat(CHUNK_SIZE));
        if next != key {
            keys.insert(next.to_array());
        }
    }
    keys
}

pub fn mesh_parts(world: &VoxelWorld, key: IVec3) -> Result<Vec<MeshPart>> {
    let mut meshes = vec![Mesh::default(); 3 + 24];
    for face in world.mesh_chunk(key).faces {
        if !block::valid(face.block, 3) {
            return Err("unknown terrain block state".into());
        }
        let (color, material) = match block::item(face.block) {
            1 => ([132, 153, 160], Material::Stone),
            2 => ([153, 108, 76], Material::Matte),
            3 => ([119, 166, 85], Material::Grass),
            4 => ([180, 121, 74], Material::Wood),
            5 => ([70, 130, 79], Material::Matte),
            _ => return Err("unknown terrain block".into()),
        };
        let axis = block::orientation(face.block)
            .map_or(block::texture_axis(face.block) as usize, |r| {
                3 + r.index() as usize
            });
        meshes[axis].quad(face.corners, color, material);
    }
    let mut parts = Vec::new();
    for (axis, mesh) in meshes.into_iter().enumerate() {
        if mesh.indices.is_empty() {
            continue;
        }
        let name = if axis == 0 {
            format!("terrain/{}/{}/{}", key.x, key.y, key.z)
        } else {
            format!("terrain/{}/{}/{}/axis-{axis}", key.x, key.y, key.z)
        };
        let mut part = MeshPart::new(name, mesh)?;
        part.translation = (key * CHUNK_SIZE).as_vec3();
        if axis < 3 {
            part.texture_axis = block::texture_axis([4, 6, 7][axis]);
        } else {
            part.texture_orientation = Some(peach_client::TextureOrientation::from_index(
                (axis - 3) as u8,
            )?);
        }
        parts.push(part);
    }
    Ok(parts)
}
