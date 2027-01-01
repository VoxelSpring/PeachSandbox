use crate::{
    game::Sandbox,
    inventory::{CAPACITY, Inventory},
    save, world,
};
use glam::{IVec3, Vec2, Vec3};
use peach_client::{Game, ui::UiEvent};
use peach_core::{Action, Button, Clock};
use peach_save::SaveStore;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

fn root(name: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "sandbox-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

fn step(game: &mut Sandbox, clock: &mut Clock, number: u64, actions: &[Action]) {
    let at = Duration::from_nanos(number * 1_000_000_000 / 60);
    for action in actions {
        clock.push(at, *action);
    }
    clock.advance(
        Duration::from_nanos(((number + 1) * 1_000_000_000).div_ceil(60)),
        |tick| game.tick(tick),
    );
}

// Transaction fixtures collect mature items without consuming gameplay time.
// The walking test below separately exercises real input, delay and proximity.
fn collect_fixture_drop(game: &mut Sandbox, cell: IVec3) {
    let center = game
        .drops
        .iter()
        .find(|drop| drop.center().distance(cell.as_vec3() + Vec3::splat(0.5)) < 1.)
        .unwrap()
        .center();
    for drop in &mut game.drops {
        drop.age = crate::drops::PICKUP_DELAY;
    }
    let feet = game.player.feet;
    game.player.feet = center - Vec3::Y * 0.4;
    let picked = game.pickup_nearby();
    assert!(picked.iter().sum::<u16>() > 0);
    game.player.feet = feet;
    game.refresh_ui();
}

#[test]
fn terrain_is_deterministic_varies_by_seed_and_has_safe_spawn() {
    let first = world::generate(42);
    assert_eq!(first.to_bytes(), world::generate(42).to_bytes());
    assert_ne!(first.to_bytes(), world::generate(43).to_bytes());
    assert!(
        world::colliders(&first, world::spawn(&first))
            .iter()
            .all(|c| !c.overlaps(world::spawn(&first)))
    );
    assert!(first.chunk_count() <= 32);
    let ids: std::collections::BTreeSet<_> = first
        .chunk_keys()
        .flat_map(|key| first.cells_in_chunk(key).map(|(_, id)| id))
        .collect();
    assert_eq!(ids, (1..=5).collect());
}

#[test]
fn inventory_limits_and_rejected_edits_preserve_all_materials() {
    let mut game = Sandbox::new(42).unwrap();
    let original = game.world.to_bytes();
    let cell = game.target(false).unwrap();
    let block = game.world.get(cell);
    game.inventory.counts[block as usize - 1] = CAPACITY;
    assert!(!game.edit(IVec3::new(2, 0, 2), false));
    assert!(!game.edit(IVec3::new(-1, 5, 2), true));
    assert!(!game.edit(game.player.feet.floor().as_ivec3(), true));
    assert_eq!(game.world.to_bytes(), original);
    game.inventory.selected = 4;
    game.inventory.counts[4] = 0;
    assert!(!game.edit(IVec3::new(20, 20, 20), true));
    assert_eq!(game.world.to_bytes(), original);
    let mut inventory = Inventory::default();
    assert!(!inventory.add(0) && !inventory.add(6));
    assert!(inventory.valid());
    assert!(
        game.edit(cell, false),
        "a full inventory must leave a world drop"
    );
    assert_eq!(game.inventory.counts[block as usize - 1], CAPACITY);
    assert_eq!(game.drops.len(), 1);
    assert_eq!(game.drops[0].item, crate::block::item(block));
}

#[test]
fn real_input_mines_and_replaces_one_block_with_conserved_inventory() {
    let mut game = Sandbox::new(42).unwrap();
    let mut clock = Clock::default();
    let cell = game.target(false).unwrap();
    let block = game.world.get(cell);
    let before = game.inventory.counts[block as usize - 1];
    let duration = crate::mining::duration(block) as u64;
    step(
        &mut game,
        &mut clock,
        0,
        &[Action::Key(Button::Primary, true)],
    );
    assert_eq!(
        game.world.get(cell),
        block,
        "a click must not instantly mine"
    );
    assert_eq!(game.inventory.counts[block as usize - 1], before);
    for n in 1..duration {
        step(&mut game, &mut clock, n, &[]);
    }
    assert_eq!(game.world.get(cell), 0);
    assert_eq!(game.inventory.counts[block as usize - 1], before);
    assert_eq!(game.drops.len(), 1);
    collect_fixture_drop(&mut game, cell);
    assert_eq!(game.inventory.counts[block as usize - 1], before + 1);
    game.inventory.selected = block as usize - 1;
    step(
        &mut game,
        &mut clock,
        duration,
        &[
            Action::Key(Button::Primary, false),
            Action::Key(Button::Secondary, true),
        ],
    );
    assert_eq!(game.world.get(cell), block);
    assert_eq!(game.inventory.counts[block as usize - 1], before);
    assert_eq!((game.mined, game.placed), (1, 1));
    let far_key = game
        .mesh_parts()
        .iter()
        .find(|p| p.key() == "terrain/0/0/0")
        .unwrap()
        .revision();
    game.inventory.selected = 0;
    assert!(game.edit(IVec3::new(45, 20, 45), true));
    assert_eq!(
        game.mesh_parts()
            .iter()
            .find(|p| p.key() == "terrain/0/0/0")
            .unwrap()
            .revision(),
        far_key
    );
}

#[test]
fn character_stands_jumps_moves_and_bag_stops_gameplay() {
    let mut game = Sandbox::new(42).unwrap();
    let mut clock = Clock::default();
    for n in 0..120 {
        step(&mut game, &mut clock, n, &[]);
    }
    assert!(game.player.grounded);
    assert!((game.player.feet.y - 6.).abs() < 0.02);
    let start = game.player.feet;
    step(
        &mut game,
        &mut clock,
        120,
        &[
            Action::Key(Button::Jump, true),
            Action::Key(Button::Forward, true),
        ],
    );
    assert!(game.player.velocity.y > 0.);
    for n in 121..145 {
        step(&mut game, &mut clock, n, &[]);
    }
    assert!(game.player.feet.z < start.z - 0.5 && game.player.feet.y > start.y);
    game.ui_event(UiEvent::Click("bag"));
    step(&mut game, &mut clock, 145, &[]);
    let before = game.player.feet;
    let world = game.world.to_bytes();
    step(
        &mut game,
        &mut clock,
        146,
        &[Action::Key(Button::Primary, true), Action::Look(Vec2::ONE)],
    );
    assert_eq!(game.player.feet, before);
    assert_eq!(game.world.to_bytes(), world);
    game.ui_event(UiEvent::Click("stone"));
    step(&mut game, &mut clock, 147, &[]);
    assert_eq!(game.inventory.selected, 0);
    game.reset_view();
    assert!(game.player.feet.is_finite());
}

#[test]
fn one_checkpoint_restores_world_inventory_camera_and_progress() {
    let root = root("checkpoint");
    let mut game = Sandbox::open(root.clone(), 42).unwrap();
    let cell = game.target(false).unwrap();
    assert!(game.edit(cell, false));
    game.inventory.selected = 0;
    game.camera.yaw = 0.4;
    game.camera.pitch = -0.7;
    game.persist().unwrap();
    let expected = game.snapshot();
    let terrain = game.world.to_bytes();
    drop(game);
    let loaded = Sandbox::open(root.clone(), 99).unwrap();
    assert_eq!(loaded.snapshot(), expected);
    assert_eq!(loaded.world.to_bytes(), terrain);
    drop(loaded);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn normal_drop_saves_changes_and_broken_saves_are_not_reset() {
    let root = root("drop");
    let mut game = Sandbox::open(root.clone(), 42).unwrap();
    let cell = game.target(false).unwrap();
    assert!(game.edit(cell, false));
    drop(game);
    assert_eq!(save::read(&root).unwrap().1.get(cell), 0);
    std::fs::write(root.join("slot-world.sav"), b"damaged").unwrap();
    std::fs::write(root.join("slot-world.bak"), b"damaged backup").unwrap();
    assert!(Sandbox::open(root.clone(), 99).is_err());
    assert_eq!(
        std::fs::read(root.join("slot-world.sav")).unwrap(),
        b"damaged"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn backup_is_used_and_future_or_invalid_payloads_are_rejected() {
    let root = root("backup");
    let mut game = Sandbox::open(root.clone(), 42).unwrap();
    game.persist().unwrap();
    std::fs::write(root.join("slot-world.sav"), b"damaged").unwrap();
    assert!(save::read(&root).unwrap().2);
    let mut snapshot = game.snapshot();
    snapshot.inventory.selected = 9;
    assert!(save::decode(&save::encode(&snapshot, &game.world).unwrap()).is_err());
    snapshot = game.snapshot();
    snapshot.feet = [f32::INFINITY, 0., 0.];
    assert!(save::decode(&save::encode(&snapshot, &game.world).unwrap()).is_err());
    let data = save::encode(&game.snapshot(), &game.world).unwrap();
    for length in [0, 8, 11, 20, data.len() - 1] {
        assert!(save::decode(&data[..length]).is_err());
    }
    SaveStore::new(&root)
        .save("world", save::VERSION + 1, &data)
        .unwrap();
    assert!(save::read(&root).is_err());
    drop(game);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn snapshots_reject_invalid_cells_and_placement_never_intersects_body() {
    let mut game = Sandbox::new(42).unwrap();
    let mut bad = game.world.clone();
    bad.set(IVec3::new(64, 2, 0), 1);
    assert!(save::decode(&save::encode(&game.snapshot(), &bad).unwrap()).is_err());
    let original = game.inventory.clone();
    assert!(!game.edit(game.player.feet.floor().as_ivec3(), true));
    assert_eq!(game.inventory, original);
    game.player.feet = Vec3::new(10.5, 20., 10.5);
    assert!(game.edit(IVec3::new(12, 20, 10), true));
}

#[test]
fn wood_uses_all_six_surface_normals_and_mines_to_one_inventory_slot() {
    use crate::block::{PlacementMode, WOOD_X, WOOD_Y, WOOD_Z};
    use peach_client::TextureAxis;
    let mut game = Sandbox::new(42).unwrap();
    game.inventory.selected = 3;
    let count = game.inventory.counts[3];
    for (i, (normal, id)) in [
        (IVec3::X, WOOD_X),
        (IVec3::NEG_X, WOOD_X),
        (IVec3::Y, WOOD_Y),
        (IVec3::NEG_Y, WOOD_Y),
        (IVec3::Z, WOOD_Z),
        (IVec3::NEG_Z, WOOD_Z),
    ]
    .into_iter()
    .enumerate()
    {
        let cell = IVec3::new(40 + i as i32 * 2, 20, 40);
        assert!(game.edit_on_face(cell, true, normal));
        assert_eq!(game.world.get(cell), id);
        assert!(game.edit(cell, false));
        collect_fixture_drop(&mut game, cell);
    }
    assert_eq!(game.inventory.counts[3], count);
    assert_eq!((game.mined, game.placed), (6, 6));
    for (mode, axis) in [
        (PlacementMode::Vertical, TextureAxis::Y),
        (PlacementMode::AlongX, TextureAxis::X),
        (PlacementMode::AlongZ, TextureAxis::Z),
    ] {
        game.placement_mode = mode;
        assert!(game.edit_on_face(IVec3::new(40, 20, 40), true, IVec3::Y));
        let part = game
            .mesh_parts()
            .iter()
            .find(|p| p.translation == Vec3::new(32., 16., 32.) && p.texture_axis == axis)
            .unwrap();
        assert_eq!(
            part.mesh().bounds(),
            Some((Vec3::new(8., 4., 8.), Vec3::new(9., 5., 9.)))
        );
        assert!(game.edit(IVec3::new(40, 20, 40), false));
        collect_fixture_drop(&mut game, IVec3::new(40, 20, 40));
    }
    assert_eq!(game.inventory.counts[3], count);
    assert!(!game.edit_on_face(IVec3::new(40, 20, 40), true, IVec3::ZERO));
    assert_eq!(game.inventory.counts[3], count);
}

#[test]
fn orientation_survives_save_reload_and_full_inventory_keeps_rotated_wood_drop() {
    use crate::block::{PlacementMode, WOOD_X, WOOD_Z};
    let root = root("wood");
    let mut game = Sandbox::open(root.clone(), 42).unwrap();
    game.inventory.selected = 3;
    assert!(game.edit_on_face(IVec3::new(40, 20, 40), true, IVec3::X));
    assert!(game.edit_on_face(IVec3::new(42, 20, 40), true, IVec3::NEG_Z));
    game.placement_mode = PlacementMode::AlongZ;
    game.persist().unwrap();
    drop(game);
    let mut game = Sandbox::open(root.clone(), 99).unwrap();
    assert_eq!(game.world.get(IVec3::new(40, 20, 40)), WOOD_X);
    assert_eq!(game.world.get(IVec3::new(42, 20, 40)), WOOD_Z);
    assert_eq!(game.placement_mode, PlacementMode::AlongZ);
    game.inventory.counts[3] = CAPACITY;
    assert!(game.edit(IVec3::new(40, 20, 40), false));
    assert_eq!(game.world.get(IVec3::new(40, 20, 40)), 0);
    assert_eq!(game.inventory.counts[3], CAPACITY);
    assert_eq!(game.drops[0].item, 4);
    drop(game);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn first_version_save_without_orientation_loads_without_world_or_inventory_loss() {
    use crate::block::PlacementMode;
    let root = root("legacy");
    let game = Sandbox::new(42).unwrap();
    let mut metadata = serde_json::to_value(game.snapshot()).unwrap();
    metadata["schema"] = "peach.sandbox/1".into();
    metadata.as_object_mut().unwrap().remove("placement_mode");
    metadata.as_object_mut().unwrap().remove("quarter_turns");
    metadata.as_object_mut().unwrap().remove("drops");
    let metadata = serde_json::to_vec(&metadata).unwrap();
    let mut data = b"PCHSBX01".to_vec();
    data.extend_from_slice(&(metadata.len() as u32).to_le_bytes());
    data.extend(metadata);
    data.extend(game.world.to_bytes());
    SaveStore::new(&root).save("world", 1, &data).unwrap();
    let loaded = Sandbox::open(root.clone(), 99).unwrap();
    assert_eq!(loaded.world.to_bytes(), game.world.to_bytes());
    assert_eq!(loaded.inventory, game.inventory);
    assert_eq!(loaded.placement_mode, PlacementMode::Auto);
    assert_eq!(SaveStore::new(&root).load("world").unwrap().version, 4);
    assert_eq!(loaded.snapshot().schema, "peach.sandbox/4");
    drop(loaded);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn continuous_mining_restarts_each_block_and_bag_requires_releasing_the_mouse() {
    let mut game = Sandbox::new(42).unwrap();
    game.inventory.selected = 0;
    for z in 27..=30 {
        assert!(game.edit_on_face(IVec3::new(32, 7, z), true, IVec3::Y));
    }
    game.camera.pitch = 0.;
    game.refresh_ui();
    assert_eq!(game.dynamic().len(), 12);
    let mut clock = Clock::default();
    step(
        &mut game,
        &mut clock,
        0,
        &[Action::Key(Button::Primary, true)],
    );
    assert_eq!(game.mined, 0);
    for n in 1..108 {
        step(&mut game, &mut clock, n, &[]);
    }
    assert_eq!(game.mined, 1);
    for n in 108..128 {
        step(&mut game, &mut clock, n, &[]);
    }
    assert_eq!(game.mined, 1, "the next block needs its own full duration");
    game.ui_event(UiEvent::Click("bag"));
    step(&mut game, &mut clock, 128, &[]);
    assert!(game.mining().is_none());
    assert!(game.dynamic().is_empty());
    assert!(
        game.models()
            .iter()
            .filter(|model| matches!(
                model.key,
                "feedback/hand" | "feedback/cracks" | "feedback/debris"
            ))
            .all(|model| !model.visible)
    );
    game.ui_event(UiEvent::Click("bag"));
    step(&mut game, &mut clock, 129, &[]);
    for n in 130..160 {
        step(&mut game, &mut clock, n, &[]);
    }
    assert_eq!(game.mined, 1);
    step(
        &mut game,
        &mut clock,
        160,
        &[Action::Key(Button::Primary, false)],
    );
    step(
        &mut game,
        &mut clock,
        161,
        &[Action::Key(Button::Primary, true)],
    );
    for n in 162..268 {
        step(&mut game, &mut clock, n, &[]);
    }
    assert_eq!(game.mined, 1);
    step(&mut game, &mut clock, 268, &[]);
    assert_eq!(game.mined, 2);
}

#[test]
fn direction_shortcut_is_deferred_and_rejected_placement_gives_feedback() {
    use crate::block::PlacementMode;
    let mut game = Sandbox::new(42).unwrap();
    assert!(game.select_view(1));
    assert_eq!(game.placement_mode, PlacementMode::Auto);
    let mut clock = Clock::default();
    step(&mut game, &mut clock, 0, &[]);
    assert_eq!(game.placement_mode, PlacementMode::Vertical);
    assert!(!game.edit_on_face(game.player.feet.floor().as_ivec3(), true, IVec3::Y));
    assert!(game.message.contains("身体"));
    assert!(!game.edit_on_face(IVec3::new(64, 10, 20), true, IVec3::Y));
    assert!(game.message.contains("边界"));
}

#[test]
fn every_material_orientation_conserves_inventory_and_has_cube_collision() {
    use crate::block::{self, PlacementMode};
    use peach_client::{TextureFace, TextureOrientation};
    let mut game = Sandbox::new(42).unwrap();
    let cell = IVec3::new(40, 20, 40);
    let modes = [
        PlacementMode::Vertical,
        PlacementMode::Down,
        PlacementMode::AlongX,
        PlacementMode::AgainstX,
        PlacementMode::AlongZ,
        PlacementMode::AgainstZ,
    ];
    for material in [1, 2, 3, 5] {
        game.inventory.selected = material as usize - 1;
        game.inventory.counts[material as usize - 1] = 1;
        for (face, mode) in modes.into_iter().enumerate() {
            for turns in 0..4 {
                game.placement_mode = mode;
                game.quarter_turns = turns;
                assert!(game.edit_on_face(cell, true, IVec3::Y));
                let id = game.world.get(cell);
                assert!(block::valid(id, 3));
                assert_eq!(block::item(id), material);
                let expected = TextureOrientation::from_index(face as u8 * 4 + turns).unwrap();
                assert_eq!(block::orientation(id).unwrap_or_default(), expected);
                assert!(
                    world::colliders(&game.world, cell.as_vec3())
                        .iter()
                        .any(|c| c.overlaps(cell.as_vec3()))
                );
                assert!(game.edit(cell, false));
                assert_eq!(game.inventory.counts[material as usize - 1], 0);
                collect_fixture_drop(&mut game, cell);
                assert_eq!(game.inventory.counts[material as usize - 1], 1);
            }
        }
    }
    // Grass stays upright in auto mode even on the underside of another block.
    assert_eq!(PlacementMode::Auto.face(3, IVec3::NEG_Y), TextureFace::Up);
    assert_eq!(PlacementMode::AlongZ.next_for(4), PlacementMode::Auto);
}

#[test]
fn generic_orientation_and_rotation_controls_survive_a_checkpoint() {
    use crate::block::{self, PlacementMode};
    let root = root("orientation");
    let mut game = Sandbox::open(root.clone(), 42).unwrap();
    let mut clock = Clock::default();
    game.inventory.selected = 2;
    game.inventory.counts[2] = 2;
    game.placement_mode = PlacementMode::Down;
    assert!(game.select_view(2));
    step(&mut game, &mut clock, 0, &[]);
    assert_eq!(game.quarter_turns, 1);
    let cell = IVec3::new(40, 20, 40);
    assert!(game.edit_on_face(cell, true, IVec3::Y));
    let id = game.world.get(cell);
    game.persist().unwrap();
    drop(game);
    let mut loaded = Sandbox::open(root.clone(), 99).unwrap();
    assert_eq!(loaded.world.get(cell), id);
    assert_eq!(loaded.placement_mode, PlacementMode::Down);
    assert_eq!(loaded.quarter_turns, 1);
    let rotation = block::orientation(id).unwrap();
    let part = loaded
        .mesh_parts()
        .iter()
        .find(|p| p.texture_orientation == Some(rotation))
        .unwrap();
    assert_eq!(
        part.mesh().bounds(),
        Some((Vec3::new(8., 4., 8.), Vec3::new(9., 5., 9.)))
    );
    loaded.inventory.counts[2] = CAPACITY;
    assert!(loaded.edit(cell, false));
    assert_eq!(loaded.world.get(cell), 0);
    assert_eq!(loaded.inventory.counts[2], CAPACITY);
    assert_eq!(loaded.drops[0].item, 3);
    drop(loaded);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn version_two_wood_states_migrate_and_invalid_orientation_ids_are_rejected() {
    use crate::block::{self, PlacementMode, WOOD_X, WOOD_Z};
    let root = root("version-two");
    let mut game = Sandbox::new(42).unwrap();
    let cell = IVec3::new(40, 20, 40);
    game.world.set(cell, WOOD_X);
    game.world.set(cell + IVec3::X, WOOD_Z);
    let mut metadata = serde_json::to_value(game.snapshot()).unwrap();
    metadata["schema"] = "peach.sandbox/2".into();
    metadata.as_object_mut().unwrap().remove("placement_mode");
    metadata.as_object_mut().unwrap().remove("quarter_turns");
    metadata.as_object_mut().unwrap().remove("drops");
    metadata["wood_mode"] = "along_z".into();
    let metadata = serde_json::to_vec(&metadata).unwrap();
    let mut data = b"PCHSBX01".to_vec();
    data.extend_from_slice(&(metadata.len() as u32).to_le_bytes());
    data.extend(metadata);
    data.extend(game.world.to_bytes());
    SaveStore::new(&root).save("world", 2, &data).unwrap();
    let loaded = Sandbox::open(root.clone(), 99).unwrap();
    assert_eq!(loaded.world.to_bytes(), game.world.to_bytes());
    assert_eq!(loaded.placement_mode, PlacementMode::AlongZ);
    assert_eq!(loaded.quarter_turns, 0);
    for id in [8, 15, 16, 19, 24, 136, u16::MAX] {
        assert!(!block::valid(id, 3), "{id}");
        let mut bad = game.world.clone();
        bad.set(cell, id);
        assert!(save::decode(&save::encode(&game.snapshot(), &bad).unwrap()).is_err());
    }
    let mut bad = game.snapshot();
    bad.quarter_turns = 4;
    assert!(save::decode(&save::encode(&bad, &game.world).unwrap()).is_err());
    drop(loaded);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn each_material_requires_full_hold_duration_before_spawning_a_drop() {
    for (material, ticks) in [(1, 108), (2, 36), (3, 42), (4, 72), (5, 24)] {
        let mut game = Sandbox::new(42).unwrap();
        let cell = IVec3::new(32, 7, 30);
        game.inventory.selected = material - 1;
        game.inventory.counts[material - 1] = 2;
        assert!(game.edit_on_face(cell, true, IVec3::Y));
        game.camera.pitch = 0.;
        game.refresh_ui();
        assert_eq!(game.target(false), Some(cell));
        let before = game.world.to_bytes();
        let parts: Vec<_> = game.mesh_parts().iter().map(|p| p.revision()).collect();
        let mut clock = Clock::default();
        step(
            &mut game,
            &mut clock,
            0,
            &[Action::Key(Button::Primary, true)],
        );
        for n in 1..ticks - 1 {
            step(&mut game, &mut clock, n, &[]);
        }
        assert_eq!(game.world.to_bytes(), before);
        assert_eq!(
            game.mesh_parts()
                .iter()
                .map(|p| p.revision())
                .collect::<Vec<_>>(),
            parts
        );
        assert_eq!(game.inventory.counts[material - 1], 1);
        assert_eq!(game.mining().unwrap().elapsed as u64, ticks - 1);
        step(&mut game, &mut clock, ticks - 1, &[]);
        assert_eq!(game.world.get(cell), 0);
        assert_eq!(game.inventory.counts[material - 1], 1);
        assert_eq!(game.drops.len(), 1);
        assert_eq!(game.drops[0].item, material as u16);
        assert_eq!(game.drops[0].age, 0);
        assert_eq!(game.mined, 1);
        assert!(game.mining().is_none());
        assert!(
            game.models()
                .iter()
                .find(|m| m.key == "feedback/debris")
                .unwrap()
                .visible
        );
    }
}

#[test]
fn release_and_target_change_cancel_partial_mining_while_full_inventory_can_continue() {
    let mut game = Sandbox::new(42).unwrap();
    let cell = IVec3::new(32, 7, 30);
    game.inventory.selected = 0;
    assert!(game.edit_on_face(cell, true, IVec3::Y));
    assert!(game.edit_on_face(cell + IVec3::X, true, IVec3::Y));
    game.camera.pitch = 0.;
    let mut clock = Clock::default();
    step(
        &mut game,
        &mut clock,
        0,
        &[Action::Key(Button::Primary, true)],
    );
    for n in 1..20 {
        step(&mut game, &mut clock, n, &[]);
    }
    assert_eq!(game.mining().unwrap().elapsed, 20);
    step(
        &mut game,
        &mut clock,
        20,
        &[Action::Key(Button::Primary, false)],
    );
    assert!(game.mining().is_none());
    step(
        &mut game,
        &mut clock,
        21,
        &[Action::Key(Button::Primary, true)],
    );
    assert_eq!(game.mining().unwrap().elapsed, 1);
    game.camera.yaw = 0.5;
    step(&mut game, &mut clock, 22, &[]);
    assert_eq!(game.mining().unwrap().cell, cell + IVec3::X);
    assert_eq!(game.mining().unwrap().elapsed, 1);
    game.inventory.counts[0] = CAPACITY;
    step(&mut game, &mut clock, 23, &[]);
    assert_eq!(game.mining().unwrap().elapsed, 2);
    assert_eq!(game.world.get(cell), 1);
    assert_eq!(game.world.get(cell + IVec3::X), 1);
    game.inventory.counts[0] -= 1;
    game.camera.yaw = std::f32::consts::PI;
    step(&mut game, &mut clock, 24, &[]);
    assert!(game.mining().is_none());
    assert_eq!(game.mined, 0);
}

#[test]
fn incomplete_mining_is_not_saved_and_feedback_settles_without_world_changes() {
    let mut game = Sandbox::new(42).unwrap();
    let cell = game.target(false).unwrap();
    let block = game.world.get(cell);
    let mut clock = Clock::default();
    let idle = game.models()[0].mesh.vertices.clone();
    step(
        &mut game,
        &mut clock,
        0,
        &[Action::Key(Button::Primary, true)],
    );
    for n in 1..9 {
        step(&mut game, &mut clock, n, &[]);
    }
    assert_ne!(game.models()[0].mesh.vertices, idle);
    assert!(
        game.models()
            .iter()
            .find(|m| m.key == "feedback/cracks")
            .unwrap()
            .visible
    );
    let data = save::encode(&game.snapshot(), &game.world).unwrap();
    let (snapshot, world) = save::decode(&data).unwrap();
    let loaded = Sandbox::from_snapshot(snapshot, world).unwrap();
    assert_eq!(loaded.world.get(cell), block);
    assert!(loaded.mining().is_none());
    assert!(
        loaded
            .models()
            .iter()
            .filter(|m| m.key != "feedback/hand")
            .all(|m| !m.visible)
    );
    for n in 9..crate::mining::duration(block) as u64 {
        step(&mut game, &mut clock, n, &[]);
    }
    let terrain = game.world.to_bytes();
    let inventory = game.inventory.clone();
    let start = crate::mining::duration(block) as u64;
    step(
        &mut game,
        &mut clock,
        start,
        &[Action::Key(Button::Primary, false)],
    );
    for n in start + 1..start + 40 {
        step(&mut game, &mut clock, n, &[]);
    }
    assert!(
        game.models()
            .iter()
            .filter(|m| matches!(m.key, "feedback/cracks" | "feedback/debris"))
            .all(|m| !m.visible)
    );
    assert_eq!(game.world.to_bytes(), terrain);
    assert_eq!(game.inventory, inventory);
}

#[test]
fn a_broken_block_stays_on_the_ground_until_real_forward_input_reaches_it() {
    let mut game = Sandbox::new(42).unwrap();
    let cell = IVec3::new(32, 6, 29);
    assert!(game.edit_on_face(cell, true, IVec3::Y));
    assert_eq!(game.target(false), Some(cell));
    let before = game.inventory.counts[3];
    let mut clock = Clock::default();
    step(
        &mut game,
        &mut clock,
        0,
        &[Action::Key(Button::Primary, true)],
    );
    for n in 1..72 {
        step(&mut game, &mut clock, n, &[]);
    }
    assert_eq!(game.world.get(cell), 0);
    assert_eq!(game.inventory.counts[3], before);
    assert_eq!(game.drops.len(), 1);
    assert_eq!(game.drops[0].count, 1);
    assert_eq!(game.drops[0].age, 0);
    step(
        &mut game,
        &mut clock,
        72,
        &[Action::Key(Button::Primary, false)],
    );
    for n in 73..110 {
        step(&mut game, &mut clock, n, &[]);
    }
    assert_eq!(
        game.inventory.counts[3], before,
        "distant items must not teleport into inventory"
    );
    assert_eq!(game.drops.len(), 1);
    assert!(game.drops[0].age >= crate::drops::PICKUP_DELAY);
    let start = game.player.feet;
    step(
        &mut game,
        &mut clock,
        110,
        &[Action::Key(Button::Forward, true)],
    );
    for n in 111..150 {
        step(&mut game, &mut clock, n, &[]);
    }
    assert!(game.player.feet.z < start.z - 1.5);
    assert!(game.drops.is_empty());
    assert_eq!(game.inventory.counts[3], before + 1);
    for n in 150..170 {
        step(&mut game, &mut clock, n, &[]);
    }
    assert_eq!(
        game.inventory.counts[3],
        before + 1,
        "a picked item must not be counted twice"
    );
}

#[test]
fn mature_stacks_pick_only_available_capacity_and_survive_reopening_exactly_once() {
    use crate::drops::{Drop, PICKUP_DELAY};
    let root = root("drop-stack");
    let mut game = Sandbox::open(root.clone(), 42).unwrap();
    game.inventory.counts[3] = CAPACITY - 2;
    game.drops.push(Drop {
        item: 4,
        count: 3,
        position: (game.player.feet + Vec3::new(0., 0.30, -0.8)).to_array(),
        velocity: [0.; 3],
        age: 0,
    });
    for _ in 0..5 {
        assert_eq!(game.pickup_nearby(), [0; 5]);
    }
    assert_eq!(
        game.drops[0].age, 0,
        "render or collection calls may not skip pickup delay"
    );
    game.drops[0].age = PICKUP_DELAY;
    assert_eq!(game.pickup_nearby()[3], 2);
    assert_eq!(game.inventory.counts[3], CAPACITY);
    assert_eq!(game.drops[0].count, 1);
    game.persist().unwrap();
    drop(game);
    let mut loaded = Sandbox::open(root.clone(), 99).unwrap();
    assert_eq!(loaded.drops.len(), 1);
    assert_eq!(loaded.drops[0].count, 1);
    assert_eq!(loaded.pickup_nearby(), [0; 5]);
    assert_eq!(loaded.drops[0].count, 1);
    loaded.inventory.counts[3] -= 1;
    assert_eq!(loaded.pickup_nearby()[3], 1);
    assert_eq!(loaded.inventory.counts[3], CAPACITY);
    assert!(loaded.drops.is_empty());
    loaded.persist().unwrap();
    drop(loaded);
    let mut reopened = Sandbox::open(root.clone(), 99).unwrap();
    assert!(reopened.drops.is_empty());
    assert_eq!(reopened.pickup_nearby(), [0; 5]);
    assert_eq!(reopened.inventory.counts[3], CAPACITY);
    drop(reopened);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn full_ground_budget_refuses_breaking_atomically_and_placement_cannot_bury_items() {
    use crate::drops::{Drop, LIMIT, PICKUP_DELAY};
    let mut game = Sandbox::new(42).unwrap();
    let cell = IVec3::new(40, 20, 40);
    game.inventory.selected = 0;
    assert!(game.edit_on_face(cell, true, IVec3::Y));
    game.drops = vec![
        Drop {
            item: 5,
            count: CAPACITY,
            position: [20.5, 20.5, 20.5],
            velocity: [0.; 3],
            age: PICKUP_DELAY
        };
        LIMIT
    ];
    let world = game.world.to_bytes();
    let inventory = game.inventory.clone();
    let drops = game.drops.clone();
    let mined = game.mined;
    assert!(!game.edit(cell, false));
    assert_eq!(game.world.to_bytes(), world);
    assert_eq!(game.inventory, inventory);
    assert_eq!(game.drops, drops);
    assert_eq!(game.mined, mined);
    assert!(game.message.contains("地面物品过多"));
    let empty = cell + IVec3::X * 2;
    game.drops = vec![Drop {
        item: 1,
        count: 1,
        position: (empty.as_vec3() + Vec3::splat(0.5)).to_array(),
        velocity: [0.; 3],
        age: PICKUP_DELAY,
    }];
    assert!(!game.edit_on_face(empty, true, IVec3::Y));
    assert_eq!(game.world.get(empty), 0);
    assert_eq!(game.inventory, inventory);
    assert_eq!(game.drops[0].count, 1);
    assert!(game.message.contains("掉落物"));
    collect_fixture_drop(&mut game, empty);
    assert!(game.edit_on_face(empty, true, IVec3::Y));
    assert!(game.drops.is_empty());
}

#[test]
fn version_three_snapshots_without_drops_upgrade_without_changing_materials() {
    let root = root("version-three");
    let game = Sandbox::new(42).unwrap();
    let mut metadata = serde_json::to_value(game.snapshot()).unwrap();
    metadata["schema"] = "peach.sandbox/3".into();
    metadata.as_object_mut().unwrap().remove("drops");
    let metadata = serde_json::to_vec(&metadata).unwrap();
    let mut data = b"PCHSBX01".to_vec();
    data.extend_from_slice(&(metadata.len() as u32).to_le_bytes());
    data.extend(metadata);
    data.extend(game.world.to_bytes());
    SaveStore::new(&root).save("world", 3, &data).unwrap();
    let loaded = Sandbox::open(root.clone(), 99).unwrap();
    assert_eq!(loaded.world.to_bytes(), game.world.to_bytes());
    assert_eq!(loaded.inventory, game.inventory);
    assert!(loaded.drops.is_empty());
    assert_eq!(loaded.snapshot().schema, "peach.sandbox/4");
    assert_eq!(SaveStore::new(&root).load("world").unwrap().version, 4);
    drop(loaded);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn inventory_cards_select_empty_or_full_materials_without_moving_items() {
    let mut game = Sandbox::new(42).unwrap();
    game.inventory.counts = [0, CAPACITY, 1, 42, 0];
    game.refresh_ui();
    let counts = game.inventory.counts;
    let terrain = game.world.to_bytes();
    let mut clock = Clock::default();
    assert!(!game.pointer_ui());
    step(
        &mut game,
        &mut clock,
        0,
        &[Action::Key(Button::Reload, true)],
    );
    step(
        &mut game,
        &mut clock,
        1,
        &[Action::Key(Button::Reload, false)],
    );
    assert!(game.bag_open && game.pointer_ui());
    let ids = [
        "bag-stone",
        "bag-soil",
        "bag-grass",
        "bag-wood",
        "bag-leaves",
    ];
    for (index, id) in ids.into_iter().enumerate() {
        let before = game.inventory.selected;
        assert!(game.widgets().iter().any(|widget| widget.id == id));
        game.ui_event(UiEvent::Click(id));
        assert_eq!(game.inventory.selected, before, "UI events apply on ticks");
        step(&mut game, &mut clock, index as u64 + 2, &[]);
        assert_eq!(game.inventory.selected, index);
        assert!(game.bag_open && game.pointer_ui());
        assert_eq!(game.inventory.counts, counts);
        assert_eq!(game.world.to_bytes(), terrain);
        assert!(game.drops.is_empty());
        let widget_ids: std::collections::BTreeSet<_> =
            game.widgets().iter().map(|widget| widget.id).collect();
        assert_eq!(widget_ids.len(), game.widgets().len());
        assert!(!widget_ids.contains("stone"), "bag replaces the hotbar");
    }
    step(
        &mut game,
        &mut clock,
        7,
        &[Action::Key(Button::SwitchWeapon, true)],
    );
    assert_eq!(game.inventory.selected, 0);
    step(
        &mut game,
        &mut clock,
        8,
        &[Action::Key(Button::Reload, true)],
    );
    assert!(!game.bag_open && !game.pointer_ui());
    assert!(game.widgets().iter().any(|widget| widget.id == "stone"));
    assert!(
        game.widgets()
            .iter()
            .all(|widget| !widget.id.starts_with("bag-"))
    );
    assert_eq!(game.inventory.counts, counts);
}

#[test]
fn inventory_selection_survives_returning_to_the_hotbar_and_disk_reload() {
    let root = root("inventory-ui");
    let mut game = Sandbox::open(root.clone(), 42).unwrap();
    game.inventory.counts = [0, CAPACITY, 1, 42, 0];
    let counts = game.inventory.counts;
    let terrain = game.world.to_bytes();
    let mut clock = Clock::default();
    step(
        &mut game,
        &mut clock,
        0,
        &[Action::Key(Button::Reload, true)],
    );
    game.ui_event(UiEvent::Click("bag-leaves"));
    step(
        &mut game,
        &mut clock,
        1,
        &[Action::Key(Button::Reload, false)],
    );
    assert_eq!(game.inventory.selected, 4);
    assert_eq!(game.inventory.counts[4], 0);
    step(
        &mut game,
        &mut clock,
        2,
        &[Action::Key(Button::Reload, true)],
    );
    assert!(!game.bag_open && !game.pointer_ui());
    assert_eq!(game.inventory.counts, counts);
    game.persist().unwrap();
    drop(game);
    let loaded = Sandbox::open(root.clone(), 99).unwrap();
    assert!(!loaded.bag_open && !loaded.pointer_ui());
    assert_eq!(loaded.inventory.selected, 4);
    assert_eq!(loaded.inventory.counts, counts);
    assert_eq!(loaded.world.to_bytes(), terrain);
    assert!(loaded.drops.is_empty());
    drop(loaded);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn touch_material_picker_selects_empty_and_full_stacks_without_keyboard_input() {
    let mut game = Sandbox::new(42).unwrap();
    game.touch_ui = true;
    game.inventory.counts = [0, CAPACITY, 1, 42, 0];
    game.refresh_ui();
    let counts = game.inventory.counts;
    let terrain = game.world.to_bytes();
    let mut clock = Clock::default();
    assert!(
        game.widgets()
            .iter()
            .any(|widget| widget.id == "held-material")
    );
    game.ui_event(UiEvent::Click("held-material"));
    step(&mut game, &mut clock, 0, &[]);
    assert!(game.bag_open && game.pointer_ui());
    for (tick, id, selected) in [(1, "bag-leaves", 4), (2, "bag-soil", 1)] {
        game.ui_event(UiEvent::Click(id));
        step(&mut game, &mut clock, tick, &[]);
        assert_eq!(game.inventory.selected, selected);
        assert_eq!(game.inventory.counts, counts);
        assert!(game.widgets().iter().all(|widget| {
            !widget.text.contains('Q') && !widget.text.contains('R') && !widget.text.contains("Tab")
        }));
    }
    game.ui_event(UiEvent::Click("bag"));
    step(&mut game, &mut clock, 3, &[]);
    assert!(!game.bag_open && !game.pointer_ui());
    assert_eq!(game.inventory.selected, 1);
    assert_eq!(game.inventory.counts, counts);
    assert_eq!(game.world.to_bytes(), terrain);
    assert!(game.drops.is_empty());
    assert!(
        game.widgets()
            .iter()
            .any(|widget| widget.id == "held-material")
    );
}

#[test]
fn background_suspend_saves_pending_world_inventory_and_drops_before_drop() {
    let root = root("suspend");
    let mut game = Sandbox::open(root.clone(), 42).unwrap();
    game.touch_ui = true;
    let cell = game.target(false).unwrap();
    assert!(game.edit(cell, false));
    assert_eq!(game.drops.len(), 1);
    game.inventory.selected = 4;
    game.inventory.counts[1] = CAPACITY;
    let expected = game.snapshot();
    let terrain = game.world.to_bytes();
    assert_ne!(save::read(&root).unwrap().0, expected);
    Game::suspend(&mut game);
    let loaded = Sandbox::open(root.clone(), 99).unwrap();
    assert_eq!(loaded.snapshot(), expected);
    assert_eq!(loaded.world.to_bytes(), terrain);
    assert_eq!(loaded.world.get(cell), 0);
    assert_eq!(loaded.drops, game.drops);
    assert!(game.message.contains("已保存"));
    drop(loaded);
    drop(game);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn background_save_failure_keeps_pending_state_and_can_retry() {
    let root = root("suspend-failure");
    let mut game = Sandbox::open(root.clone(), 42).unwrap();
    let cell = game.target(false).unwrap();
    assert!(game.edit(cell, false));
    let expected = game.snapshot();
    let terrain = game.world.to_bytes();
    std::fs::remove_dir_all(&root).unwrap();
    std::fs::write(&root, b"blocked test save directory").unwrap();
    Game::suspend(&mut game);
    assert!(game.message.contains("保存失败"));
    assert_eq!(game.snapshot(), expected);
    assert_eq!(game.world.to_bytes(), terrain);
    game.refresh_ui();
    assert!(
        game.widgets()
            .iter()
            .find(|widget| widget.id == "save")
            .unwrap()
            .text
            .contains('*')
    );
    std::fs::remove_file(&root).unwrap();
    Game::suspend(&mut game);
    assert!(game.message.contains("已保存"));
    let (loaded, world, _) = save::read(&root).unwrap();
    assert_eq!(loaded, expected);
    assert_eq!(world.to_bytes(), terrain);
    drop(game);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn actual_hold_can_break_with_full_inventory_but_never_loses_the_drop() {
    let mut game = Sandbox::new(42).unwrap();
    let cell = IVec3::new(32, 6, 29);
    assert!(game.edit_on_face(cell, true, IVec3::Y));
    game.inventory.counts[3] = CAPACITY;
    let mut clock = Clock::default();
    step(
        &mut game,
        &mut clock,
        0,
        &[Action::Key(Button::Primary, true)],
    );
    for n in 1..72 {
        step(&mut game, &mut clock, n, &[]);
    }
    assert_eq!(game.world.get(cell), 0);
    assert_eq!(game.inventory.counts[3], CAPACITY);
    assert_eq!(game.drops.len(), 1);
    assert_eq!(game.drops[0].item, 4);
    assert_eq!(game.drops[0].count, 1);
    step(
        &mut game,
        &mut clock,
        72,
        &[Action::Key(Button::Primary, false)],
    );
    for n in 73..110 {
        step(&mut game, &mut clock, n, &[]);
    }
    let center = game.drops[0].center();
    game.player.feet = center - Vec3::Y * 0.4;
    assert_eq!(game.pickup_nearby(), [0; 5]);
    assert_eq!(game.drops[0].count, 1);
    game.inventory.counts[3] -= 1;
    assert_eq!(game.pickup_nearby()[3], 1);
    assert!(game.drops.is_empty());
    assert_eq!(game.inventory.counts[3], CAPACITY);
}
