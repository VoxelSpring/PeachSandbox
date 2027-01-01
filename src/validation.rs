//! Actual DX12 readback of gameplay, drop pickup and model-only animation.
use crate::{block::PlacementMode, game::Sandbox, inventory::CAPACITY, revision, save, world};
use glam::{IVec3, Vec3};
use peach_client::{Game, Hud, Offscreen, Result, ui::UiEvent};
use peach_core::{Action, Button, Clock, character::Character};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};

fn take(dir: &Path, name: &str, game: &Sandbox, gpu: &mut Offscreen) -> Result<Value> {
    take_sized(dir, name, game, gpu, [1280, 720])
}

fn take_sized(
    dir: &Path,
    name: &str,
    game: &Sandbox,
    gpu: &mut Offscreen,
    size: [u32; 2],
) -> Result<Value> {
    let mut hud = Hud::default();
    hud.touch = game.touch_ui;
    hud.first_person = true;
    hud.pointer_ui = game.pointer_ui();
    hud.overlay = game.overlay();
    let pixels = gpu.frame(game, game.camera(), &hud)?;
    fs::write(dir.join(format!("{name}.rgba")), pixels)?;
    fs::write(dir.join(format!("{name}-depth.rgba")), gpu.depth_rgba()?)?;
    let layout: Value =
        serde_json::from_str(&hud.layout_with_widgets_json(size[0], size[1], game.widgets()))?;
    let stats = gpu.stats();
    let info = json!({"name":name,"commit":revision(),"layout":layout,"inventory":game.inventory,
        "image_size":size,"bag_open":game.bag_open,"pointer_ui":game.pointer_ui(),"touch_ui":game.touch_ui,
        "widget_ids":game.widgets().iter().map(|widget| widget.id).collect::<Vec<_>>(),
        "part_uploads":stats.part_uploads,"part_buffer_allocations":stats.part_buffer_allocations,
        "part_buffer_reuses":stats.part_buffer_reuses,"part_draws":stats.part_draws,
        "part_culled":stats.part_culled,"static_uploads":stats.static_uploads,"dynamic_uploads":stats.dynamic_uploads,
        "mined":game.mined,"placed":game.placed,"drops":game.drops,
        "mining":game.mining().map(|m| json!({"cell":m.cell.to_array(),"block":m.block,"elapsed":m.elapsed,"total":m.total})),
        "models":game.models().iter().map(|m| json!({"key":m.key,"visible":m.visible,"vertices":m.mesh.vertices.len()})).collect::<Vec<_>>()});
    fs::write(
        dir.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&info)?,
    )?;
    Ok(info)
}

#[derive(Default)]
struct Simulation {
    clock: Clock,
    number: u64,
}

impl Simulation {
    fn step(&mut self, game: &mut Sandbox, actions: &[Action]) {
        let at = Duration::from_nanos(self.number * 1_000_000_000 / 60);
        for action in actions {
            self.clock.push(at, *action);
        }
        self.clock.advance(
            Duration::from_nanos(((self.number + 1) * 1_000_000_000).div_ceil(60)),
            |tick| game.tick(tick),
        );
        self.number += 1;
    }
    fn wait(&mut self, game: &mut Sandbox, ticks: u32) {
        for _ in 0..ticks {
            self.step(game, &[]);
        }
    }
}

// Direction fixtures exercise edit transactions without moving their inspection
// camera. Pickup still uses real ticks, physical proximity and the normal delay.
fn collect_fixture(game: &mut Sandbox) -> Result<()> {
    let feet = game.player.feet;
    let camera = game.camera;
    let mut sim = Simulation::default();
    for _ in 0..128 {
        let Some(drop) = game.drops.first() else {
            break;
        };
        let p = drop.center();
        game.player = Character::new(Vec3::new(p.x, p.y.floor(), p.z));
        game.camera.eye = game.player.eye();
        for _ in 0..90 {
            sim.step(game, &[]);
            if game.drops.is_empty() {
                break;
            }
        }
        if !game.drops.is_empty() {
            return Err("fixture could not pick up its item".into());
        }
    }
    game.player = Character::new(feet);
    game.camera = camera;
    game.refresh_ui();
    Ok(())
}

pub fn capture(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    let mut game = Sandbox::new(world::DEFAULT_SEED)?;
    let mut gpu = Offscreen::new(&game, 1280, 720)?;
    let cell = game.target(false).ok_or("missing visible mining target")?;
    let block = game.world.get(cell);
    let mut frames = vec![take(dir, "spawn", &game, &mut gpu)?];
    assert!(game.edit(cell, false));
    frames.push(take(dir, "mined", &game, &mut gpu)?);
    collect_fixture(&mut game)?;
    frames.push(take(dir, "picked-up", &game, &mut gpu)?);
    game.inventory.selected = block as usize - 1;
    assert!(game.edit(cell, true));
    frames.push(take(dir, "replaced", &game, &mut gpu)?);
    game.bag_open = true;
    game.refresh_ui();
    frames.push(take(dir, "inventory", &game, &mut gpu)?);
    game.bag_open = false;
    game.refresh_ui();
    frames.push(take(dir, "restored", &game, &mut gpu)?);
    let checkpoint = save::encode(&game.snapshot(), &game.world)?;
    let (snapshot, world) = save::decode(&checkpoint)?;
    let loaded = Sandbox::from_snapshot(snapshot, world)?;
    let mut rebuilt = Offscreen::new(&loaded, 1280, 720)?;
    frames.push(take(dir, "reloaded", &loaded, &mut rebuilt)?);
    let wood = IVec3::new(32, 6, 29);
    game.inventory.selected = 3;
    for (name, mode) in [
        ("wood-y", PlacementMode::Vertical),
        ("wood-x", PlacementMode::AlongX),
        ("wood-z", PlacementMode::AlongZ),
    ] {
        game.placement_mode = mode;
        if game.world.get(wood) != 0 {
            assert!(game.edit(wood, false));
            collect_fixture(&mut game)?;
        }
        assert!(game.edit_on_face(wood, true, IVec3::Y));
        frames.push(take(dir, name, &game, &mut gpu)?);
    }
    let checkpoint = save::encode(&game.snapshot(), &game.world)?;
    let (snapshot, world) = save::decode(&checkpoint)?;
    let loaded = Sandbox::from_snapshot(snapshot, world)?;
    let mut rebuilt = Offscreen::new(&loaded, 1280, 720)?;
    frames.push(take(dir, "wood-reloaded", &loaded, &mut rebuilt)?);
    game.inventory.selected = 2;
    game.inventory.counts[2] = 1;
    let modes = [
        PlacementMode::Vertical,
        PlacementMode::Down,
        PlacementMode::AlongX,
        PlacementMode::AgainstX,
        PlacementMode::AlongZ,
        PlacementMode::AgainstZ,
    ];
    for (face, mode) in modes.into_iter().enumerate() {
        for turns in 0..4 {
            assert!(game.edit(wood, false));
            collect_fixture(&mut game)?;
            game.placement_mode = mode;
            game.quarter_turns = turns;
            assert!(game.edit_on_face(wood, true, IVec3::Y));
            frames.push(take(
                dir,
                &format!("grass-{}", face * 4 + turns as usize),
                &game,
                &mut gpu,
            )?);
        }
    }
    let checkpoint = save::encode(&game.snapshot(), &game.world)?;
    let (snapshot, world) = save::decode(&checkpoint)?;
    let loaded = Sandbox::from_snapshot(snapshot, world)?;
    let mut rebuilt = Offscreen::new(&loaded, 1280, 720)?;
    frames.push(take(dir, "grass-reloaded", &loaded, &mut rebuilt)?);
    frames.extend(mining_capture(dir)?);
    frames.extend(inventory_capture(dir)?);
    frames.extend(touch_capture(dir)?);
    fs::write(
        dir.join("capture.json"),
        serde_json::to_vec_pretty(&json!({
            "commit":revision(),"adapter":gpu.adapter_name(),"frames":frames.len(),
            "mode":"offscreen-synchronous-readback","display_fps_measured":false,
            "motion_sequence":{"prefix":"motion-","frames":24,"interval_ticks":3,"simulation_hz":60},
            "inventory_sequence":{"frames":13,"resolutions":[[1280,720],[960,540],[800,600]]},
            "touch_inventory_sequence":{"frames":10,"resolutions":[[1280,720],[800,600]]}
        }))?,
    )?;
    Ok(())
}

fn inventory_capture(dir: &Path) -> Result<Vec<Value>> {
    let mut game = Sandbox::new(world::DEFAULT_SEED)?;
    let mut sim = Simulation::default();
    sim.wait(&mut game, 120);
    let terrain = game.world.to_bytes();
    let mut gpu = Offscreen::new(&game, 1280, 720)?;
    game.inventory.counts = [0; 5];
    game.inventory.selected = 3;
    game.refresh_ui();
    let mut frames = vec![take(dir, "inventory-hotbar-empty", &game, &mut gpu)?];
    game.inventory.counts = [CAPACITY; 5];
    game.inventory.selected = 4;
    game.refresh_ui();
    frames.push(take(dir, "inventory-hotbar-full", &game, &mut gpu)?);

    let counts = [0, CAPACITY, 1, 42, 0];
    game.inventory.counts = counts;
    game.inventory.selected = 3;
    sim.step(&mut game, &[Action::Key(Button::Reload, true)]);
    sim.step(&mut game, &[Action::Key(Button::Reload, false)]);
    assert!(game.bag_open);
    frames.push(take(dir, "inventory-bag-mixed", &game, &mut gpu)?);
    game.ui_event(UiEvent::Click("bag-grass"));
    assert_eq!(game.inventory.selected, 3);
    sim.step(&mut game, &[]);
    assert_eq!(game.inventory.selected, 2);
    assert_eq!(game.inventory.counts, counts);
    frames.push(take(dir, "inventory-bag-selected", &game, &mut gpu)?);
    game.ui_event(UiEvent::Click("bag-leaves"));
    sim.step(&mut game, &[]);
    assert_eq!(game.inventory.selected, 4);
    assert_eq!(game.inventory.counts, counts);
    frames.push(take(dir, "inventory-bag-empty-selected", &game, &mut gpu)?);
    sim.step(&mut game, &[Action::Key(Button::Reload, true)]);
    sim.step(&mut game, &[Action::Key(Button::Reload, false)]);
    assert!(!game.bag_open);
    frames.push(take(dir, "inventory-returned", &game, &mut gpu)?);
    let checkpoint = save::encode(&game.snapshot(), &game.world)?;
    let (snapshot, world) = save::decode(&checkpoint)?;
    let loaded = Sandbox::from_snapshot(snapshot, world)?;
    assert_eq!(loaded.inventory, game.inventory);
    let mut rebuilt = Offscreen::new(&loaded, 1280, 720)?;
    frames.push(take(
        dir,
        "inventory-selection-reloaded",
        &loaded,
        &mut rebuilt,
    )?);

    game.inventory.counts = [0; 5];
    sim.step(&mut game, &[Action::Key(Button::Reload, true)]);
    assert!(game.bag_open);
    frames.push(take(dir, "inventory-bag-empty", &game, &mut gpu)?);
    game.inventory.counts = [CAPACITY; 5];
    game.refresh_ui();
    frames.push(take(dir, "inventory-bag-full", &game, &mut gpu)?);
    let mut compact = Offscreen::new(&game, 960, 540)?;
    frames.push(take_sized(
        dir,
        "inventory-compact-bag",
        &game,
        &mut compact,
        [960, 540],
    )?);
    let mut narrow = Offscreen::new(&game, 800, 600)?;
    frames.push(take_sized(
        dir,
        "inventory-narrow-bag",
        &game,
        &mut narrow,
        [800, 600],
    )?);
    sim.step(&mut game, &[Action::Key(Button::Reload, false)]);
    sim.step(&mut game, &[Action::Key(Button::Reload, true)]);
    sim.step(&mut game, &[Action::Key(Button::Reload, false)]);
    assert!(!game.bag_open);
    frames.push(take_sized(
        dir,
        "inventory-compact-hotbar",
        &game,
        &mut compact,
        [960, 540],
    )?);
    frames.push(take_sized(
        dir,
        "inventory-narrow-hotbar",
        &game,
        &mut narrow,
        [800, 600],
    )?);
    assert_eq!(game.world.to_bytes(), terrain);
    assert!(game.drops.is_empty());
    Ok(frames)
}

fn touch_capture(dir: &Path) -> Result<Vec<Value>> {
    let mut frames = Vec::new();
    for (suffix, size) in [("wide", [1280, 720]), ("narrow", [800, 600])] {
        let mut game = Sandbox::new(world::DEFAULT_SEED)?;
        game.touch_ui = true;
        let mut sim = Simulation::default();
        sim.wait(&mut game, 120);
        let counts = [0, CAPACITY, 1, 42, 0];
        game.inventory.counts = counts;
        game.inventory.selected = 3;
        game.refresh_ui();
        let terrain = game.world.to_bytes();
        let mut gpu = Offscreen::new(&game, size[0], size[1])?;
        frames.push(take_sized(
            dir,
            &format!("touch-world-{suffix}"),
            &game,
            &mut gpu,
            size,
        )?);
        game.ui_event(UiEvent::Click("held-material"));
        sim.step(&mut game, &[]);
        assert!(game.bag_open && game.pointer_ui());
        frames.push(take_sized(
            dir,
            &format!("touch-bag-{suffix}"),
            &game,
            &mut gpu,
            size,
        )?);
        game.ui_event(UiEvent::Click("bag-leaves"));
        sim.step(&mut game, &[]);
        assert_eq!(game.inventory.selected, 4);
        assert_eq!(game.inventory.counts[4], 0);
        frames.push(take_sized(
            dir,
            &format!("touch-empty-{suffix}"),
            &game,
            &mut gpu,
            size,
        )?);
        game.ui_event(UiEvent::Click("bag-soil"));
        sim.step(&mut game, &[]);
        assert_eq!(game.inventory.selected, 1);
        assert_eq!(game.inventory.counts[1], CAPACITY);
        frames.push(take_sized(
            dir,
            &format!("touch-full-{suffix}"),
            &game,
            &mut gpu,
            size,
        )?);
        game.ui_event(UiEvent::Click("bag"));
        sim.step(&mut game, &[]);
        assert!(!game.bag_open && !game.pointer_ui());
        frames.push(take_sized(
            dir,
            &format!("touch-returned-{suffix}"),
            &game,
            &mut gpu,
            size,
        )?);
        assert_eq!(game.inventory.counts, counts);
        assert_eq!(game.world.to_bytes(), terrain);
        assert!(game.drops.is_empty());
    }
    Ok(frames)
}

fn mining_capture(dir: &Path) -> Result<Vec<Value>> {
    let mut game = Sandbox::new(world::DEFAULT_SEED)?;
    let mut sim = Simulation::default();
    sim.wait(&mut game, 120);
    let cell = IVec3::new(32, 6, 29);
    assert!(game.edit_on_face(cell, true, IVec3::Y));
    assert_eq!(game.target(false), Some(cell));
    let terrain = game.world.to_bytes();
    let inventory = game.inventory.clone();
    let feet = game.player.feet;
    let camera = game.camera;
    let mut gpu = Offscreen::new(&game, 1280, 720)?;
    let mut frames = vec![take(dir, "mining-idle", &game, &mut gpu)?];
    for elapsed in 1..=72 {
        if elapsed == 1 {
            sim.step(&mut game, &[Action::Key(Button::Primary, true)]);
        } else {
            sim.step(&mut game, &[]);
        }
        if let Some(name) = match elapsed {
            6 => Some("mining-start"),
            42 => Some("mining-mid"),
            60 => Some("mining-late"),
            _ => None,
        } {
            assert_eq!(game.world.to_bytes(), terrain);
            assert_eq!(game.inventory, inventory);
            assert!(game.drops.is_empty());
            frames.push(take(dir, name, &game, &mut gpu)?);
        }
        if elapsed % 3 == 0 {
            frames.push(take(
                dir,
                &format!("motion-{:03}", elapsed / 3 - 1),
                &game,
                &mut gpu,
            )?);
        }
    }
    assert_eq!(game.world.get(cell), 0);
    assert_eq!(game.inventory, inventory);
    assert_eq!(game.drops.len(), 1);
    frames.push(take(dir, "mining-broken", &game, &mut gpu)?);
    frames.push(take(dir, "mining-held", &game, &mut gpu)?);
    sim.step(&mut game, &[Action::Key(Button::Primary, false)]);
    sim.wait(&mut game, 5);
    frames.push(take(dir, "mining-debris", &game, &mut gpu)?);
    sim.wait(&mut game, 28);
    frames.push(take(dir, "mining-settled", &game, &mut gpu)?);
    let settled = game.drops[0].position;
    sim.wait(&mut game, 30);
    assert_eq!(game.drops[0].position, settled);
    frames.push(take(dir, "drop-rotated", &game, &mut gpu)?);
    let checkpoint = save::encode(&game.snapshot(), &game.world)?;
    let (snapshot, world) = save::decode(&checkpoint)?;
    let mut loaded = Sandbox::from_snapshot(snapshot, world)?;
    let mut rebuilt = Offscreen::new(&loaded, 1280, 720)?;
    frames.push(take(dir, "drop-reloaded", &loaded, &mut rebuilt)?);
    let mut walk = Simulation::default();
    walk.step(&mut loaded, &[Action::Key(Button::Forward, true)]);
    walk.wait(&mut loaded, 29);
    walk.step(&mut loaded, &[Action::Key(Button::Forward, false)]);
    assert!(loaded.drops.is_empty());
    assert_eq!(loaded.inventory.counts[3], inventory.counts[3] + 1);
    frames.push(take(dir, "drop-picked", &loaded, &mut rebuilt)?);
    let picked_inventory = loaded.inventory.clone();
    walk.wait(&mut loaded, 12);
    assert_eq!(loaded.inventory, picked_inventory);
    frames.push(take(dir, "drop-picked-repeat", &loaded, &mut rebuilt)?);
    game.inventory.counts[3] = CAPACITY;
    sim.step(&mut game, &[Action::Key(Button::Forward, true)]);
    sim.wait(&mut game, 29);
    sim.step(&mut game, &[Action::Key(Button::Forward, false)]);
    game.camera.pitch = -1.;
    game.refresh_ui();
    assert_eq!(game.drops.len(), 1);
    frames.push(take(dir, "drop-full", &game, &mut gpu)?);
    game.inventory.counts[3] -= 1;
    sim.step(&mut game, &[]);
    assert!(game.drops.is_empty());
    assert_eq!(game.inventory.counts[3], CAPACITY);
    frames.push(take(dir, "drop-full-picked", &game, &mut gpu)?);
    game.player = Character::new(feet);
    game.camera = camera;
    game.refresh_ui();
    assert!(game.edit_on_face(cell, true, IVec3::Y));
    let cancel_terrain = game.world.to_bytes();
    sim.step(&mut game, &[Action::Key(Button::Primary, true)]);
    sim.wait(&mut game, 19);
    sim.step(&mut game, &[Action::Key(Button::Primary, false)]);
    sim.wait(&mut game, 12);
    assert_eq!(game.world.to_bytes(), cancel_terrain);
    frames.push(take(dir, "mining-cancelled", &game, &mut gpu)?);
    sim.step(&mut game, &[Action::Key(Button::Secondary, true)]);
    sim.wait(&mut game, 6);
    frames.push(take(dir, "placement-push", &game, &mut gpu)?);
    Ok(frames)
}
