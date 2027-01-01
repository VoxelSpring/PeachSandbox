//! Real DX12 captures exercise the same public Game implementation as the window.
use crate::{block::PlacementMode, game::Sandbox, revision, save, world};
use glam::IVec3;
use peach_client::{Game, Hud, Offscreen, Result};
use peach_core::{Action, Button, Clock};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};

fn take(dir: &Path, name: &str, game: &Sandbox, gpu: &mut Offscreen) -> Result<Value> {
    let mut hud = Hud::default();
    hud.first_person = true;
    hud.overlay = game.overlay();
    let pixels = gpu.frame(game, game.camera(), &hud)?;
    fs::write(dir.join(format!("{name}.rgba")), pixels)?;
    fs::write(dir.join(format!("{name}-depth.rgba")), gpu.depth_rgba()?)?;
    let layout: Value =
        serde_json::from_str(&hud.layout_with_widgets_json(1280, 720, game.widgets()))?;
    let stats = gpu.stats();
    let info = json!({"name":name,"commit":revision(),"layout":layout,"inventory":game.inventory,
        "part_uploads":stats.part_uploads,"part_buffer_allocations":stats.part_buffer_allocations,
        "part_buffer_reuses":stats.part_buffer_reuses,"part_draws":stats.part_draws,
        "part_culled":stats.part_culled,"static_uploads":stats.static_uploads,"dynamic_uploads":stats.dynamic_uploads,
        "mined":game.mined,"placed":game.placed,
        "mining":game.mining().map(|m| json!({"cell":m.cell.to_array(),"block":m.block,"elapsed":m.elapsed,"total":m.total})),
        "models":game.models().iter().map(|m| json!({"key":m.key,"visible":m.visible,"vertices":m.mesh.vertices.len()})).collect::<Vec<_>>()});
    fs::write(
        dir.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&info)?,
    )?;
    Ok(info)
}

pub fn capture(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    let mut game = Sandbox::new(world::DEFAULT_SEED)?;
    let mut gpu = Offscreen::new(&game, 1280, 720)?;
    let cell = game.target(false).ok_or("missing visible mining target")?;
    let block = game.world.get(cell);
    let mut frames = Vec::new();
    frames.push(take(dir, "spawn", &game, &mut gpu)?);
    assert!(game.edit(cell, false));
    frames.push(take(dir, "mined", &game, &mut gpu)?);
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
    fs::write(
        dir.join("capture.json"),
        serde_json::to_vec_pretty(
            &json!({"commit":revision(),"adapter":gpu.adapter_name(),"frames":frames.len(),"mode":"offscreen-synchronous-readback","display_fps_measured":false}),
        )?,
    )?;
    Ok(())
}

fn step(game: &mut Sandbox, clock: &mut Clock, number: u64, actions: &[Action]) {
    let at = Duration::from_nanos(number * 1_000_000_000 / 60);
    for action in actions { clock.push(at, *action); }
    clock.advance(Duration::from_nanos(((number + 1) * 1_000_000_000).div_ceil(60)), |tick| game.tick(tick));
}

fn mining_capture(dir: &Path) -> Result<Vec<Value>> {
    let mut game = Sandbox::new(world::DEFAULT_SEED)?;
    let mut clock = Clock::default();
    for n in 0..120 { step(&mut game, &mut clock, n, &[]); }
    let cell = IVec3::new(32, 6, 29);
    assert!(game.edit_on_face(cell, true, IVec3::Y));
    assert_eq!(game.target(false), Some(cell));
    let terrain = game.world.to_bytes();
    let inventory = game.inventory.clone();
    let mut gpu = Offscreen::new(&game, 1280, 720)?;
    let mut frames = vec![take(dir, "mining-idle", &game, &mut gpu)?];
    for n in 0..72 {
        step(&mut game, &mut clock, 120 + n, if n == 0 { &[Action::Key(Button::Primary, true)] } else { &[] });
        if let Some(name) = match n + 1 { 6 => Some("mining-start"), 36 => Some("mining-mid"), 66 => Some("mining-late"), _ => None } {
            assert_eq!(game.world.to_bytes(), terrain);
            assert_eq!(game.inventory, inventory);
            frames.push(take(dir, name, &game, &mut gpu)?);
        }
    }
    assert_eq!(game.world.get(cell), 0);
    frames.push(take(dir, "mining-broken", &game, &mut gpu)?);
    frames.push(take(dir, "mining-held", &game, &mut gpu)?);
    step(&mut game, &mut clock, 192, &[Action::Key(Button::Primary, false)]);
    for n in 193..198 { step(&mut game, &mut clock, n, &[]); }
    frames.push(take(dir, "mining-debris", &game, &mut gpu)?);
    for n in 198..225 { step(&mut game, &mut clock, n, &[]); }
    frames.push(take(dir, "mining-settled", &game, &mut gpu)?);
    assert!(game.edit_on_face(cell, true, IVec3::Y));
    step(&mut game, &mut clock, 225, &[Action::Key(Button::Primary, true)]);
    for n in 226..245 { step(&mut game, &mut clock, n, &[]); }
    step(&mut game, &mut clock, 245, &[Action::Key(Button::Primary, false)]);
    for n in 246..258 { step(&mut game, &mut clock, n, &[]); }
    assert_eq!(game.world.to_bytes(), terrain);
    frames.push(take(dir, "mining-cancelled", &game, &mut gpu)?);
    step(&mut game, &mut clock, 258, &[Action::Key(Button::Secondary, true)]);
    for n in 259..265 { step(&mut game, &mut clock, n, &[]); }
    frames.push(take(dir, "placement-push", &game, &mut gpu)?);
    Ok(frames)
}
