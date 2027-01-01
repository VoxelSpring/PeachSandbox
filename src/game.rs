use crate::{
    block::{self, PlacementMode},
    drops::{self, Drop as ItemDrop},
    feedback::Feedback,
    inventory::{Inventory, KINDS, NAMES},
    inventory_ui,
    mining::Mining,
    save::{self, Snapshot},
    world,
};
use glam::{IVec3, Vec3};
use peach_client::{
    Cuboid, DynamicObject, Game, Material, MaterialPack, MeshPart, Model, Overlay, Result,
    ui::{UiEvent, Widget},
};
use peach_core::{Button, Camera, Ray, Tick, character::Character};
use peach_save::SaveStore;
use peach_voxel::{VoxelHit, VoxelWorld};
use std::{collections::BTreeMap, path::PathBuf};

pub struct Sandbox {
    pub world: VoxelWorld,
    pub player: Character,
    pub camera: Camera,
    pub inventory: Inventory,
    pub drops: Vec<ItemDrop>,
    pub seed: u32,
    pub mined: u64,
    pub placed: u64,
    pub ticks: u64,
    pub bag_open: bool,
    /// Presentation/input affordances only; never part of the world snapshot.
    pub touch_ui: bool,
    pub message: String,
    pub placement_mode: PlacementMode,
    pub quarter_turns: u8,
    chunks: BTreeMap<[i32; 3], Vec<MeshPart>>,
    parts: Vec<MeshPart>,
    widgets: Vec<Widget>,
    pack: MaterialPack,
    root: Option<PathBuf>,
    dirty: bool,
    pending: Vec<&'static str>,
    last_save: u64,
    place_cooldown: u8,
    mining: Option<Mining>,
    mining_recovery: u8,
    feedback: Feedback,
    release_required: bool,
    outline: Vec<DynamicObject>,
    outlined: Option<IVec3>,
    ui_state: Option<UiState>,
}

#[derive(PartialEq)]
struct UiState {
    message: String,
    inventory: Inventory,
    bag: bool,
    touch: bool,
    dirty: bool,
    mode: PlacementMode,
    turns: u8,
    target: Option<(IVec3, u16, IVec3)>,
    mining_percent: Option<u16>,
    mined: u64,
    placed: u64,
}

impl Sandbox {
    pub fn new(seed: u32) -> Result<Self> {
        Self::with_world(world::generate(seed), seed)
    }

    fn with_world(world: VoxelWorld, seed: u32) -> Result<Self> {
        let player = Character::new(world::spawn(&world));
        let camera = Camera {
            eye: player.eye(),
            yaw: 0.,
            pitch: -0.35,
            vertical_fov: 1.06,
        };
        let mut game = Self {
            world,
            player,
            camera,
            inventory: Inventory::default(),
            drops: Vec::new(),
            seed,
            mined: 0,
            placed: 0,
            ticks: 0,
            bag_open: false,
            touch_ui: cfg!(target_os = "android"),
            message: "欢迎来到桃野 · 试着搭建营地".into(),
            chunks: BTreeMap::new(),
            parts: Vec::new(),
            widgets: Vec::new(),
            pack: MaterialPack::builtin("classic")?,
            root: None,
            dirty: true,
            pending: Vec::new(),
            last_save: 0,
            placement_mode: PlacementMode::Auto,
            quarter_turns: 0,
            place_cooldown: 0,
            mining: None,
            mining_recovery: 0,
            feedback: Feedback::new(),
            release_required: false,
            outline: Vec::new(),
            outlined: None,
            ui_state: None,
        };
        game.rebuild_all()?;
        game.refresh_ui();
        Ok(game)
    }

    pub fn open(root: PathBuf, seed: u32) -> Result<Self> {
        let store = SaveStore::new(&root);
        let mut game = if store.slots()?.iter().any(|s| s == "world") {
            let (snapshot, world, recovered) = save::read(&root)?;
            let mut game = Self::from_snapshot(snapshot, world)?;
            game.message = if recovered {
                "已从备份恢复存档"
            } else {
                "已继续上次的营地"
            }
            .into();
            game
        } else {
            Self::new(seed)?
        };
        game.root = Some(root);
        // Keep a complete initial checkpoint before accepting any input.
        game.persist()?;
        game.refresh_ui();
        Ok(game)
    }

    pub fn from_snapshot(snapshot: Snapshot, world: VoxelWorld) -> Result<Self> {
        let mut game = Self::with_world(world, snapshot.seed)?;
        game.player = Character::new(Vec3::from_array(snapshot.feet));
        game.camera = Camera {
            eye: game.player.eye(),
            yaw: snapshot.yaw,
            pitch: snapshot.pitch,
            vertical_fov: 1.06,
        };
        game.inventory = snapshot.inventory;
        game.drops = snapshot.drops;
        game.mined = snapshot.mined;
        game.placed = snapshot.placed;
        game.ticks = snapshot.ticks;
        game.placement_mode = snapshot.placement_mode;
        game.quarter_turns = snapshot.quarter_turns;
        game.last_save = game.ticks;
        game.dirty = false;
        if world::colliders(&game.world, game.player.feet)
            .iter()
            .any(|c| c.overlaps(game.player.feet))
        {
            game.reset_view();
        }
        game.refresh_ui();
        Ok(game)
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            schema: "peach.sandbox/4".into(),
            seed: self.seed,
            feet: self.player.feet.to_array(),
            yaw: self.camera.yaw,
            pitch: self.camera.pitch,
            inventory: self.inventory.clone(),
            drops: self.drops.clone(),
            mined: self.mined,
            placed: self.placed,
            ticks: self.ticks,
            placement_mode: self.placement_mode,
            quarter_turns: self.quarter_turns,
        }
    }

    pub fn persist(&mut self) -> Result<()> {
        let Some(root) = &self.root else {
            return Ok(());
        };
        let data = save::encode(&self.snapshot(), &self.world)?;
        SaveStore::new(root).save("world", save::VERSION, &data)?;
        self.dirty = false;
        self.last_save = self.ticks;
        Ok(())
    }

    fn request_save(&mut self) {
        // A failed automatic save retries after the next interval, not every tick.
        self.last_save = self.ticks;
        self.message = match self.persist() {
            Ok(()) => "世界与背包已保存".into(),
            Err(error) => {
                eprintln!("Save failed: {error}");
                "保存失败 · 请检查目录权限与磁盘".into()
            }
        };
    }

    fn rebuild_all(&mut self) -> Result<()> {
        self.chunks.clear();
        let keys: Vec<_> = self.world.chunk_keys().collect();
        for key in keys {
            self.rebuild(key)?;
        }
        self.parts = self.chunks.values().flatten().cloned().collect();
        Ok(())
    }

    fn rebuild(&mut self, key: IVec3) -> Result<()> {
        let parts = world::mesh_parts(&self.world, key)?;
        if parts.is_empty() {
            self.chunks.remove(&key.to_array());
        } else {
            self.chunks.insert(key.to_array(), parts);
        }
        Ok(())
    }

    pub fn target(&self, place: bool) -> Option<IVec3> {
        let hit = self.aimed()?;
        if place && hit.hit.normal == Vec3::ZERO {
            return None;
        }
        Some(if place {
            hit.cell + hit.hit.normal.as_ivec3()
        } else {
            hit.cell
        })
    }

    fn aimed(&self) -> Option<VoxelHit> {
        let ray = Ray::new(self.camera.eye, self.camera.direction(), 6.)?;
        self.world.raycast(&ray)
    }

    fn reject(&mut self, reason: &str) -> bool {
        self.message = reason.into();
        self.refresh_ui();
        false
    }

    pub fn edit(&mut self, cell: IVec3, place: bool) -> bool {
        let normal = self
            .aimed()
            .map_or(IVec3::Y, |hit| hit.hit.normal.as_ivec3());
        self.edit_on_face(cell, place, normal)
    }

    pub fn edit_on_face(&mut self, cell: IVec3, place: bool, normal: IVec3) -> bool {
        if self.bag_open {
            return self.reject("请先关闭背包再操作");
        }
        if !world::in_bounds(cell) {
            return self.reject("已到达世界的建造边界");
        }
        if cell.y == 0 {
            return self.reject("基岩不能采集或替换");
        }
        if place
            && ![
                IVec3::X,
                IVec3::NEG_X,
                IVec3::Y,
                IVec3::NEG_Y,
                IVec3::Z,
                IVec3::NEG_Z,
            ]
            .contains(&normal)
        {
            return self.reject("请对准方块表面放置");
        }
        let old = self.world.get(cell);
        let block;
        if place {
            if old != 0 {
                return self.reject("这里已有方块");
            }
            if world::solid(cell).overlaps(self.player.feet) {
                return self.reject("不能在角色身体内放置");
            }
            if self.drops.iter().any(|drop| drop.overlaps(cell)) {
                return self.reject("这里有掉落物 · 拾取后再放置");
            }
            block = self
                .placement_mode
                .place(self.inventory.block(), self.quarter_turns, normal);
            if !self.inventory.consume() {
                return self.reject("当前材料不足 · 先采集一些");
            }
            self.placed = self.placed.saturating_add(1);
        } else {
            if old == 0 {
                return self.reject("这里没有可采集的方块");
            }
            if !drops::spawn(&mut self.drops, cell, block::item(old)) {
                return self.reject("地面物品过多 · 请先拾取一些");
            }
            block = 0;
            self.mined = self.mined.saturating_add(1);
        }
        self.world.set(cell, block);
        for key in world::affected(cell) {
            self.rebuild(IVec3::from_array(key))
                .expect("validated terrain produces valid meshes");
        }
        self.parts = self.chunks.values().flatten().cloned().collect();
        self.dirty = true;
        self.message = if place {
            "已放置 · 继续搭建你的营地"
        } else {
            "已挖碎 · 靠近地上的物品拾取"
        }
        .into();
        self.refresh_ui();
        true
    }

    pub fn mining(&self) -> Option<Mining> {
        self.mining
    }

    fn pickup_result(&mut self, picked: [u16; KINDS]) {
        let total: u16 = picked.iter().sum();
        if total == 0 {
            return;
        }
        self.dirty = true;
        self.message = if let Some(index) = picked.iter().position(|count| *count > 0) {
            if picked.iter().filter(|count| **count > 0).count() == 1 {
                format!("已拾取 {} × {}", NAMES[index], total)
            } else {
                format!("已拾取 {total} 个物品")
            }
        } else {
            unreachable!("nonzero pickup total")
        };
    }

    /// Collect nearby mature item stacks without advancing simulation time.
    pub fn pickup_nearby(&mut self) -> [u16; KINDS] {
        if self.bag_open {
            return [0; KINDS];
        }
        let picked = drops::collect(
            &mut self.drops,
            &self.world,
            self.player.feet,
            &mut self.inventory,
        );
        self.pickup_result(picked);
        self.refresh_ui();
        picked
    }

    fn mine_held(&mut self, pressed: bool) {
        let Some(hit) = self.aimed() else {
            self.mining = None;
            if pressed {
                self.message = "请对准 6 米内的方块".into();
            }
            return;
        };
        if hit.cell.y == 0 || !drops::can_spawn(&self.drops, hit.cell, block::item(hit.block)) {
            self.mining = None;
            self.message = if hit.cell.y == 0 {
                "基岩不能采集或替换"
            } else {
                "地面物品过多 · 请先拾取一些"
            }
            .into();
            return;
        }
        if pressed
            || self
                .mining
                .is_none_or(|m| m.cell != hit.cell || m.block != hit.block)
        {
            self.mining = Some(Mining::new(hit.cell, hit.block));
        }
        let mining = self.mining.as_mut().expect("mining target established");
        mining.elapsed += 1;
        if mining.elapsed >= mining.total {
            self.mining = None;
            if self.edit_on_face(hit.cell, false, hit.hit.normal.as_ivec3()) {
                self.feedback.broken(hit.cell, hit.block);
                self.mining_recovery = 9;
            }
        }
    }

    pub fn refresh_ui(&mut self) {
        if self.bag_open
            || self
                .mining
                .is_some_and(|m| self.world.get(m.cell) != m.block)
        {
            self.mining = None;
        }
        self.feedback
            .update(
                self.camera,
                self.mining,
                self.bag_open,
                &self.drops,
                self.ticks,
            )
            .expect("valid feedback poses");
        let mining_percent = self.mining.map(|m| (m.elapsed * 100 / m.total) / 5 * 5);
        let target = self
            .aimed()
            .map(|hit| (hit.cell, hit.block, hit.hit.normal.as_ivec3()));
        self.update_outline(if self.bag_open {
            None
        } else {
            target.map(|hit| hit.0)
        });
        if self.ui_state.as_ref().is_some_and(|state| {
            state.message == self.message
                && state.inventory == self.inventory
                && state.bag == self.bag_open
                && state.touch == self.touch_ui
                && state.dirty == self.dirty
                && state.mode == self.placement_mode
                && state.turns == self.quarter_turns
                && state.target == target
                && state.mining_percent == mining_percent
                && state.mined == self.mined
                && state.placed == self.placed
        }) {
            return;
        }
        self.ui_state = Some(UiState {
            message: self.message.clone(),
            inventory: self.inventory.clone(),
            bag: self.bag_open,
            touch: self.touch_ui,
            dirty: self.dirty,
            mode: self.placement_mode,
            turns: self.quarter_turns,
            target,
            mining_percent,
            mined: self.mined,
            placed: self.placed,
        });
        self.widgets = vec![
            Widget::button(
                "bag",
                if self.bag_open {
                    "返回世界"
                } else {
                    "背包"
                },
            )
            .shortcut("R")
            .place(
                [1., 0.],
                if self.bag_open {
                    [-80., 15.]
                } else {
                    [-104., 68.]
                },
                [96., 48.],
            ),
            Widget::button("save", if self.dirty { "保存*" } else { "已保存" })
                .shortcut("F")
                .place(
                    if self.bag_open { [0.5, 0.] } else { [1., 0.] },
                    if self.bag_open {
                        [184., 292.]
                    } else {
                        [-16., 68.]
                    },
                    [80., 48.],
                ),
        ];
        if !self.bag_open {
            self.widgets
                .push(Widget::label("status", self.message.clone()).place(
                    [0., 0.],
                    [16., 68.],
                    [248., 48.],
                ));
            let hint = target.map_or_else(
                || "对准 6 米内的方块进行拆建".to_owned(),
                |(_, id, normal)| {
                    let name = NAMES[block::item(id) as usize - 1];
                    if self.inventory.block() == 4 {
                        format!(
                            "对准：{name}\n木材将{}",
                            block::axis_label(self.placement_mode.axis(normal))
                        )
                    } else {
                        format!(
                            "对准：{name}\n放置：{} · 旋转 {}°",
                            self.placement_mode.label(),
                            self.quarter_turns as u16 * 90
                        )
                    }
                },
            );
            if !self.touch_ui {
                self.widgets.push(Widget::label("target", hint).place(
                    [0., 0.],
                    [16., 124.],
                    [280., 48.],
                ));
            }
            self.widgets.push(
                Widget::button(
                    "axis",
                    if self.touch_ui {
                        format!("方向 · {}", self.placement_mode.label())
                    } else {
                        self.placement_mode.label().to_owned()
                    },
                )
                .shortcut("F1")
                .place(
                    if self.touch_ui { [0., 0.] } else { [1., 0.] },
                    if self.touch_ui {
                        [16., 124.]
                    } else {
                        [-16., 124.]
                    },
                    [168., 48.],
                ),
            );
            if self.inventory.block() != 4 {
                self.widgets.push(
                    Widget::button(
                        "rotate",
                        format!("旋转 {}°", self.quarter_turns as u16 * 90),
                    )
                    .shortcut("F2")
                    .place(
                        [1., 0.],
                        if self.touch_ui {
                            [-16., 124.]
                        } else {
                            [-16., 180.]
                        },
                        [168., 48.],
                    ),
                );
            }
        }
        if let Some(percent) = mining_percent {
            let filled = (percent / 10) as usize;
            let bar = format!("{}{}", "■".repeat(filled), "□".repeat(10 - filled));
            self.widgets.push(
                Widget::label("mining", format!("挖掘 {percent}%  {bar}")).place(
                    [0.5, 0.5],
                    [0., 64.],
                    [188., 32.],
                ),
            );
        }
        if self.bag_open {
            inventory_ui::backpack(
                &mut self.widgets,
                &self.inventory,
                self.mined,
                self.placed,
                self.touch_ui,
            );
        } else if self.touch_ui {
            inventory_ui::touch_hotbar(&mut self.widgets, &self.inventory);
        } else {
            inventory_ui::hotbar(&mut self.widgets, &self.inventory);
        }
    }

    fn update_outline(&mut self, cell: Option<IVec3>) {
        if self.outlined == cell {
            return;
        }
        self.outlined = cell;
        self.outline.clear();
        let Some(cell) = cell else {
            return;
        };
        let keys = [
            "edge0", "edge1", "edge2", "edge3", "edge4", "edge5", "edge6", "edge7", "edge8",
            "edge9", "edge10", "edge11",
        ];
        for axis in 0..3 {
            for a in [-0.503, 0.503] {
                for b in [-0.503, 0.503] {
                    let mut offset = Vec3::ZERO;
                    offset[(axis + 1) % 3] = a;
                    offset[(axis + 2) % 3] = b;
                    let mut size = Vec3::splat(0.008);
                    size[axis] = 1.014;
                    self.outline.push(DynamicObject {
                        key: keys[self.outline.len()],
                        revision: 0,
                        body: Cuboid {
                            center: cell.as_vec3() + Vec3::splat(0.5) + offset,
                            size,
                            color: [255, 236, 183],
                            material: Material::Unlit,
                        },
                    });
                }
            }
        }
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        if self.dirty
            && let Err(error) = self.persist()
        {
            eprintln!("Exit save failed: {error}");
        }
    }
}

impl Game for Sandbox {
    fn scenery(&self) -> &[Cuboid] {
        &[]
    }
    fn mesh_parts(&self) -> &[MeshPart] {
        &self.parts
    }
    fn models(&self) -> &[Model] {
        self.feedback.models()
    }
    fn dynamic(&self) -> &[DynamicObject] {
        &self.outline
    }
    fn select_view(&mut self, index: u8) -> bool {
        if ![1, 2].contains(&index) {
            return false;
        }
        self.pending
            .push(if index == 1 { "axis" } else { "rotate" });
        true
    }
    fn widgets(&self) -> &[Widget] {
        &self.widgets
    }
    fn material_pack(&self) -> Option<&MaterialPack> {
        Some(&self.pack)
    }
    fn title(&self) -> &'static str {
        "桃野 · PeachSandbox"
    }
    fn first_person(&self) -> bool {
        true
    }
    fn camera(&self) -> Camera {
        self.camera
    }
    fn time(&self) -> f32 {
        self.ticks as f32 * Tick::SECONDS
    }
    fn reset_view(&mut self) {
        self.player = Character::new(world::spawn(&self.world));
        self.camera.eye = self.player.eye();
        self.camera.yaw = 0.;
        self.camera.pitch = -0.35;
        self.dirty = true;
        self.release_required = true;
        self.mining = None;
        self.mining_recovery = 0;
        self.feedback.clear();
        self.refresh_ui();
    }
    fn overlay(&self) -> Overlay {
        Overlay {
            objective: if self.bag_open {
                "桃野 · 背包"
            } else {
                "桃野 · 采集与建造"
            },
            touch_objective: Some(if self.bag_open {
                "桃野 · 背包"
            } else {
                "桃野 · 单机沙盒"
            }),
            action_labels: &[
                (Button::Primary, "采集"),
                (Button::Secondary, "放置"),
                (Button::SwitchWeapon, "换材"),
                (Button::Reload, "背包"),
            ],
            ..Overlay::default()
        }
    }
    fn ui_event(&mut self, event: UiEvent) {
        if let UiEvent::Click(id) = event {
            self.pending.push(id);
        }
    }
    fn pointer_ui(&self) -> bool {
        self.bag_open
    }
    fn suspend(&mut self) {
        self.request_save();
    }
    fn tick(&mut self, step: Tick<'_>) {
        self.ticks = self.ticks.saturating_add(1);
        self.feedback.advance();
        self.mining_recovery = self.mining_recovery.saturating_sub(1);
        let input = step.input;
        let pending = std::mem::take(&mut self.pending);
        let mut save = input.pressed(Button::Interact);
        if input.pressed(Button::Reload)
            || pending.contains(&"bag")
            || pending.contains(&inventory_ui::HELD_ID)
        {
            self.bag_open = !self.bag_open;
            self.place_cooldown = 0;
            self.mining = None;
            self.mining_recovery = 0;
            self.feedback.clear();
            self.release_required = true;
        }
        if input.pressed(Button::SwitchWeapon) {
            self.inventory.cycle();
            self.dirty = true;
        }
        for id in pending {
            if id == "axis" {
                self.placement_mode = self.placement_mode.next_for(self.inventory.block());
                self.dirty = true;
            }
            if id == "rotate" && self.inventory.block() != 4 {
                self.quarter_turns = (self.quarter_turns + 1) % 4;
                self.dirty = true;
            }
            if id == "save" {
                save = true;
            }
            if let Some(index) = inventory_ui::selection(id) {
                self.inventory.selected = index;
                self.dirty = true;
            }
        }
        if !self.bag_open {
            let before = (self.player.feet, self.camera.yaw, self.camera.pitch);
            self.camera.yaw += input.look.x;
            self.camera.pitch = (self.camera.pitch - input.look.y).clamp(-1.55, 1.55);
            self.player.step(
                input.movement(),
                self.camera.yaw,
                input.pressed(Button::Jump),
                &world::colliders(&self.world, self.player.feet),
            );
            self.camera.eye = self.player.eye();
            self.dirty |= before != (self.player.feet, self.camera.yaw, self.camera.pitch);
            if !self.drops.is_empty() {
                let picked = drops::step(
                    &mut self.drops,
                    &self.world,
                    self.player.feet,
                    &mut self.inventory,
                );
                self.dirty = true;
                self.pickup_result(picked);
            }
            let primary = input.held(Button::Primary) || input.pressed(Button::Primary);
            let secondary = input.held(Button::Secondary) || input.pressed(Button::Secondary);
            if !primary && !secondary {
                self.release_required = false;
                self.place_cooldown = 0;
                self.mining_recovery = 0;
            }
            self.place_cooldown = self.place_cooldown.saturating_sub(1);
            if !self.release_required && primary && !secondary {
                if input.pressed(Button::Primary) {
                    self.mining_recovery = 0;
                }
                if self.mining_recovery == 0 {
                    self.mine_held(input.pressed(Button::Primary));
                }
            } else {
                self.mining = None;
                if !self.release_required
                    && secondary
                    && (input.pressed(Button::Secondary) || self.place_cooldown == 0)
                {
                    match self.aimed() {
                        Some(hit) => {
                            if self.edit_on_face(
                                hit.cell + hit.hit.normal.as_ivec3(),
                                true,
                                hit.hit.normal.as_ivec3(),
                            ) {
                                self.feedback.placed();
                            }
                        }
                        None => {
                            self.message = "请对准 6 米内的方块".into();
                        }
                    }
                    self.place_cooldown = 12;
                }
            }
        }
        if save || self.dirty && self.ticks.saturating_sub(self.last_save) >= 1800 {
            self.request_save();
        }
        self.refresh_ui();
    }
}
