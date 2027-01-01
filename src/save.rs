use crate::{
    block::{self, PlacementMode},
    drops::{self, Drop},
    inventory::Inventory,
    world,
};
use glam::{IVec3, Vec3};
use peach_client::Result;
use peach_save::SaveStore;
use peach_voxel::VoxelWorld;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const VERSION: u32 = 4;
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
    #[serde(default)]
    pub drops: Vec<Drop>,
}

pub fn encode(snapshot: &Snapshot, world: &VoxelWorld) -> Result<Vec<u8>> {
    let metadata = serde_json::to_vec(snapshot)?;
    if metadata.len() > 64 * 1024 {
        return Err("snapshot metadata exceeds 64 KiB".into());
    }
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
        "peach.sandbox/1" | "peach.sandbox/2" | "peach.sandbox/3" | "peach.sandbox/4"
    ) || !snapshot.inventory.valid()
        || snapshot.quarter_turns >= 4
        || snapshot.drops.len() > drops::LIMIT
        || snapshot.drops.iter().any(|drop| !drop.valid())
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
        "peach.sandbox/3" => 3,
        _ => 4,
    };
    if version < 4 && !snapshot.drops.is_empty() {
        return Err("saved drops require sandbox schema 4".into());
    }
    if snapshot
        .drops
        .iter()
        .any(|drop| drops::embedded(&world, drop.center()))
    {
        return Err("saved item stack intersects terrain".into());
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn checkpoint() -> (Snapshot, VoxelWorld) {
        let mut world = VoxelWorld::default();
        for x in 0..world::SIZE {
            for z in 0..world::SIZE {
                world.set(IVec3::new(x, 0, z), 1);
            }
        }
        let snapshot = Snapshot {
            schema: "peach.sandbox/4".into(),
            seed: 42,
            feet: [32.5, 1.01, 32.5],
            yaw: 0.,
            pitch: 0.,
            inventory: Inventory::default(),
            mined: 1,
            placed: 0,
            ticks: 60,
            placement_mode: PlacementMode::Auto,
            quarter_turns: 0,
            drops: vec![Drop {
                item: 4,
                count: 2,
                position: [10.5, 2.5, 10.5],
                velocity: [0.1, -0.2, 0.],
                age: 12,
            }],
        };
        (snapshot, world)
    }

    #[test]
    fn dropped_stack_and_remaining_pickup_delay_round_trip_in_the_same_checkpoint() {
        let (snapshot, world) = checkpoint();
        let (loaded, voxels) = decode(&encode(&snapshot, &world).unwrap()).unwrap();
        assert_eq!(loaded, snapshot);
        assert_eq!(voxels.to_bytes(), world.to_bytes());
        assert_eq!(loaded.drops[0].age, 12);
    }

    #[test]
    fn full_ground_budget_fits_and_oversized_metadata_is_rejected_before_writing() {
        let (mut snapshot, world) = checkpoint();
        let mut drop = snapshot.drops[0].clone();
        drop.count = crate::inventory::CAPACITY;
        drop.position = [63.819_996, 33.999_996, 63.819_996];
        drop.velocity = [f32::MIN_POSITIVE, -8., 8.];
        drop.age = u16::MAX;
        assert!(drop.valid());
        snapshot.drops = vec![drop; drops::LIMIT];
        snapshot.seed = u32::MAX;
        snapshot.mined = u64::MAX;
        snapshot.placed = u64::MAX;
        snapshot.ticks = u64::MAX;
        let bytes = encode(&snapshot, &world).unwrap();
        assert_eq!(decode(&bytes).unwrap().0, snapshot);
        snapshot.schema = "x".repeat(64 * 1024);
        assert!(encode(&snapshot, &world).is_err());
    }

    #[test]
    fn legacy_metadata_without_drops_stays_compatible() {
        let (snapshot, world) = checkpoint();
        for version in 1..=3 {
            let mut metadata = serde_json::to_value(&snapshot).unwrap();
            metadata["schema"] = format!("peach.sandbox/{version}").into();
            metadata.as_object_mut().unwrap().remove("drops");
            if version == 1 {
                metadata.as_object_mut().unwrap().remove("placement_mode");
                metadata.as_object_mut().unwrap().remove("quarter_turns");
            }
            let metadata = serde_json::to_vec(&metadata).unwrap();
            let mut data = MAGIC.to_vec();
            data.extend_from_slice(&(metadata.len() as u32).to_le_bytes());
            data.extend(metadata);
            data.extend(world.to_bytes());
            let (loaded, voxels) = decode(&data).unwrap();
            assert!(loaded.drops.is_empty());
            assert_eq!(loaded.inventory, snapshot.inventory);
            assert_eq!(voxels.to_bytes(), world.to_bytes());
        }
    }

    #[test]
    fn invalid_or_embedded_saved_items_are_rejected_without_normalizing_them() {
        let (snapshot, world) = checkpoint();
        let mut cases = Vec::new();
        for item in [0, 6, u16::MAX] {
            let mut bad = snapshot.clone();
            bad.drops[0].item = item;
            cases.push(bad);
        }
        for count in [0, crate::inventory::CAPACITY + 1] {
            let mut bad = snapshot.clone();
            bad.drops[0].count = count;
            cases.push(bad);
        }
        for position in [[-1., 2.5, 10.5], [10.5, 0.5, 10.5], [10.5, 35., 10.5]] {
            let mut bad = snapshot.clone();
            bad.drops[0].position = position;
            cases.push(bad);
        }
        let mut bad = snapshot.clone();
        bad.drops[0].velocity = [8.1, 0., 0.];
        cases.push(bad);
        let mut bad = snapshot.clone();
        bad.drops = vec![bad.drops[0].clone(); drops::LIMIT + 1];
        cases.push(bad);
        let mut bad = snapshot.clone();
        bad.schema = "peach.sandbox/3".into();
        cases.push(bad);
        for bad in cases {
            assert!(decode(&encode(&bad, &world).unwrap()).is_err());
        }
        let mut bad = snapshot.drops[0].clone();
        bad.position[0] = f32::NAN;
        assert!(!bad.valid());
        bad = snapshot.drops[0].clone();
        bad.velocity[2] = f32::INFINITY;
        assert!(!bad.valid());
    }
}
