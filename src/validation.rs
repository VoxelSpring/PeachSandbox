//! Real DX12 captures exercise the same public Game implementation as the window.
use crate::{game::Sandbox, revision, save, world};
use peach_client::{Game, Hud, Offscreen, Result};
use serde_json::{Value, json};
use std::{fs, path::Path};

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
        "part_culled":stats.part_culled,"static_uploads":stats.static_uploads});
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
    fs::write(
        dir.join("capture.json"),
        serde_json::to_vec_pretty(
            &json!({"commit":revision(),"adapter":gpu.adapter_name(),"frames":frames.len(),"mode":"offscreen-synchronous-readback","display_fps_measured":false}),
        )?,
    )?;
    Ok(())
}
