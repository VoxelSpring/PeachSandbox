use crate::{
    block::{self, PlacementMode},
    inventory::Inventory,
    world,
};
use glam::{IVec3, Vec3};
use peach_client::Result;
use peach_save::SaveStore;
use peach_voxel::VoxelWorld;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const VERSION: u32 = 3;
const MAGIC: &[u8; 8] = b"PCHSBX01";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub schema: String,
    pub seed: u32,
    pub feet: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub inventory: Inventory,
    pub mined: u64,
    pub placed: u64,
    pub ticks: u64,
    #[serde(default, alias = "wood_mode")]
    pub placement_mode: PlacementMode,
    #[serde(default)]
    pub quarter_turns: u8,
}

pub fn encode(snapshot: &Snapshot, world: &VoxelWorld) -> Result<Vec<u8>> {
    let metadata = serde_json::to_vec(snapshot)?;
    let mut data = MAGIC.to_vec();
    data.extend_from_slice(&u32::try_from(metadata.len())?.to_le_bytes());
    data.extend(metadata);
    data.extend(world.to_bytes());
    Ok(data)
}

pub fn decode(data: &[u8]) -> Result<(Snapshot, VoxelWorld)> {
    if data.len() < 12 || !data.starts_with(MAGIC) {
        return Err("unknown sandbox snapshot".into());
    }
    let size = u32::from_le_bytes(data[8..12].try_into()?) as usize;
    if size > 64 * 1024 || size > data.len() - 12 {
        return Err("invalid snapshot metadata length".into());
    }
    let snapshot: Snapshot = serde_json::from_slice(&data[12..12 + size])?;
    let feet = Vec3::from_array(snapshot.feet);
    if !matches!(
        snapshot.schema.as_str(),
        "peach.sandbox/1" | "peach.sandbox/2" | "peach.sandbox/3"
    ) || !snapshot.inventory.valid()
        || snapshot.quarter_turns >= 4
        || !feet.is_finite()
        || !snapshot.yaw.is_finite()
        || !snapshot.pitch.is_finite()
        || feet.x < 0.32
        || feet.x > world::SIZE as f32 - 0.32
        || feet.z < 0.32
        || feet.z > world::SIZE as f32 - 0.32
        || !(0.0..=35.).contains(&feet.y)
        || snapshot.pitch.abs() > 1.55
    {
        return Err("invalid player or inventory snapshot".into());
    }
    let voxels = &data[12 + size..];
    if voxels.len() > 300_000 {
        return Err("snapshot exceeds finite world budget".into());
    }
    let world = VoxelWorld::from_bytes(voxels)?;
    let version = match snapshot.schema.as_str() {
        "peach.sandbox/1" => 1,
        "peach.sandbox/2" => 2,
        _ => 3,
    };
    for key in world.chunk_keys() {
        for (cell, block) in world.cells_in_chunk(key) {
            if !world::in_bounds(cell) || !block::valid(block, version) {
                return Err("invalid saved world cell".into());
            }
        }
    }
    for x in 0..world::SIZE {
        for z in 0..world::SIZE {
            if world.get(IVec3::new(x, 0, z)) != 1 {
                return Err("saved world is missing bedrock".into());
            }
        }
    }
    Ok((snapshot, world))
}

pub fn read(root: &Path) -> Result<(Snapshot, VoxelWorld, bool)> {
    let save = SaveStore::new(root).load("world")?;
    if !(1..=VERSION).contains(&save.version) {
        return Err("save requires another game version".into());
    }
    let (snapshot, world) = decode(&save.data)?;
    if snapshot.schema != format!("peach.sandbox/{}", save.version) {
        return Err("save envelope and game schema disagree".into());
    }
    Ok((snapshot, world, save.recovered))
}
