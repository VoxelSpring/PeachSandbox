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
    assert!(!game.edit(cell, false));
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
}

#[test]
fn real_input_mines_and_replaces_one_block_with_conserved_inventory() {
    let mut game = Sandbox::new(42).unwrap();
    let mut clock = Clock::default();
    let cell = game.target(false).unwrap();
    let block = game.world.get(cell);
    let before = game.inventory.counts[block as usize - 1];
    step(
        &mut game,
        &mut clock,
        0,
        &[Action::Key(Button::Primary, true)],
    );
    assert_eq!(game.world.get(cell), 0);
    assert_eq!(game.inventory.counts[block as usize - 1], before + 1);
    game.inventory.selected = block as usize - 1;
    step(
        &mut game,
        &mut clock,
        1,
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
    SaveStore::new(&root).save("world", 2, &data).unwrap();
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
