use crate::{
    inventory::{Inventory, KINDS, NAMES},
    save::{self, Snapshot},
    world,
};
use glam::{IVec3, Vec3};
use peach_client::{
    Cuboid, Game, MaterialPack, MeshPart, Overlay, Result,
    ui::{UiEvent, Widget},
};
use peach_core::{Button, Camera, Ray, Tick, character::Character};
use peach_save::SaveStore;
use peach_voxel::VoxelWorld;
use std::{collections::BTreeMap, path::PathBuf};

const SLOT_IDS: [&str; KINDS] = ["stone", "soil", "grass", "wood", "leaves"];

pub struct Sandbox {
    pub world: VoxelWorld,
    pub player: Character,
    pub camera: Camera,
    pub inventory: Inventory,
    pub seed: u32,
    pub mined: u64,
    pub placed: u64,
    pub ticks: u64,
    pub bag_open: bool,
    pub message: String,
    chunks: BTreeMap<[i32; 3], MeshPart>,
    parts: Vec<MeshPart>,
    widgets: Vec<Widget>,
    pack: MaterialPack,
    root: Option<PathBuf>,
    dirty: bool,
    pending: Vec<&'static str>,
    last_save: u64,
}

impl Sandbox {
    pub fn new(seed: u32) -> Result<Self> {
        let world = world::generate(seed);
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
            seed,
            mined: 0,
            placed: 0,
            ticks: 0,
            bag_open: false,
            message: "欢迎来到桃野 · 试着搭建营地".into(),
            chunks: BTreeMap::new(),
            parts: Vec::new(),
            widgets: Vec::new(),
            pack: MaterialPack::builtin("classic")?,
            root: None,
            dirty: true,
            pending: Vec::new(),
            last_save: 0,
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
        let mut game = Self::new(snapshot.seed)?;
        game.world = world;
        game.player = Character::new(Vec3::from_array(snapshot.feet));
        game.camera = Camera {
            eye: game.player.eye(),
            yaw: snapshot.yaw,
            pitch: snapshot.pitch,
            vertical_fov: 1.06,
        };
        game.inventory = snapshot.inventory;
        game.mined = snapshot.mined;
        game.placed = snapshot.placed;
        game.ticks = snapshot.ticks;
        game.last_save = game.ticks;
        game.dirty = false;
        if world::colliders(&game.world, game.player.feet)
            .iter()
            .any(|c| c.overlaps(game.player.feet))
        {
            game.reset_view();
        }
        game.rebuild_all()?;
        game.refresh_ui();
        Ok(game)
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            schema: "peach.sandbox/1".into(),
            seed: self.seed,
            feet: self.player.feet.to_array(),
            yaw: self.camera.yaw,
            pitch: self.camera.pitch,
            inventory: self.inventory.clone(),
            mined: self.mined,
            placed: self.placed,
            ticks: self.ticks,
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
        self.parts = self.chunks.values().cloned().collect();
        Ok(())
    }

    fn rebuild(&mut self, key: IVec3) -> Result<()> {
        match world::mesh_part(&self.world, key)? {
            Some(part) => {
                self.chunks.insert(key.to_array(), part);
            }
            None => {
                self.chunks.remove(&key.to_array());
            }
        }
        Ok(())
    }

    pub fn target(&self, place: bool) -> Option<IVec3> {
        let ray = Ray::new(self.camera.eye, self.camera.direction(), 6.)?;
        let hit = self.world.raycast(&ray)?;
        if place && hit.hit.normal == Vec3::ZERO {
            return None;
        }
        Some(if place {
            hit.cell + hit.hit.normal.as_ivec3()
        } else {
            hit.cell
        })
    }

    pub fn edit(&mut self, cell: IVec3, place: bool) -> bool {
        if !world::in_bounds(cell) || cell.y == 0 || self.bag_open {
            return false;
        }
        let old = self.world.get(cell);
        let block;
        if place {
            if old != 0 || world::solid(cell).overlaps(self.player.feet) {
                return false;
            }
            block = self.inventory.block();
            if !self.inventory.consume() {
                self.message = "当前材料不足 · 先采集一些".into();
                return false;
            }
            self.placed = self.placed.saturating_add(1);
        } else {
            if old == 0 || !self.inventory.add(old) {
                self.message = "该材料已满或没有可采集方块".into();
                return false;
            }
            block = 0;
            self.mined = self.mined.saturating_add(1);
        }
        self.world.set(cell, block);
        for key in world::affected(cell) {
            self.rebuild(IVec3::from_array(key))
                .expect("validated terrain produces valid meshes");
        }
        self.parts = self.chunks.values().cloned().collect();
        self.dirty = true;
        self.message = if place {
            "已放置 · 继续搭建你的营地"
        } else {
            "已采集 · 材料已放入背包"
        }
        .into();
        self.refresh_ui();
        true
    }

    pub fn refresh_ui(&mut self) {
        self.widgets = vec![
            Widget::label("status", self.message.clone()).place([0., 0.], [16., 68.], [300., 48.]),
            Widget::button(
                "bag",
                if self.bag_open {
                    "关闭背包"
                } else {
                    "背包"
                },
            )
            .shortcut("R")
            .place([1., 0.], [-104., 68.], [80., 48.]),
            Widget::button("save", if self.dirty { "保存*" } else { "已保存" })
                .shortcut("F")
                .place([1., 0.], [-16., 68.], [80., 48.]),
        ];
        for (i, id) in SLOT_IDS.iter().enumerate() {
            let text = format!(
                "{}{}\n{}",
                if self.inventory.selected == i {
                    "· "
                } else {
                    ""
                },
                NAMES[i],
                self.inventory.counts[i]
            );
            self.widgets.push(Widget::button(id, text).place(
                [0.5, 1.],
                [(i as f32 - 2.) * 76., -16.],
                [68., 48.],
            ));
        }
        if self.bag_open {
            self.widgets.push(Widget::label("inventory", format!("背包 · 每种材料最多 999\n青石 {}   泥土 {}   草块 {}\n木材 {}   树叶 {}\n采集 {} 次 · 建造 {} 次 · R 返回", self.inventory.counts[0], self.inventory.counts[1], self.inventory.counts[2], self.inventory.counts[3], self.inventory.counts[4], self.mined, self.placed)).place([0.5, 0.5], [0., 0.], [392., 112.]));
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
    }
    fn overlay(&self) -> Overlay {
        Overlay {
            objective: "桃野 · 采集与建造",
            touch_objective: Some("桃野 · 单机沙盒"),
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
    fn tick(&mut self, step: Tick<'_>) {
        self.ticks = self.ticks.saturating_add(1);
        let input = step.input;
        let pending = std::mem::take(&mut self.pending);
        let mut save = input.pressed(Button::Interact);
        if input.pressed(Button::Reload) || pending.contains(&"bag") {
            self.bag_open = !self.bag_open;
        }
        if input.pressed(Button::SwitchWeapon) {
            self.inventory.cycle();
            self.dirty = true;
        }
        for id in pending {
            if id == "save" {
                save = true;
            }
            if let Some(index) = SLOT_IDS.iter().position(|slot| *slot == id) {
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
            let place = input.pressed(Button::Secondary);
            if (place || input.pressed(Button::Primary))
                && let Some(cell) = self.target(place)
            {
                self.edit(cell, place);
            }
        }
        if save || self.dirty && self.ticks.saturating_sub(self.last_save) >= 1800 {
            self.request_save();
        }
        self.refresh_ui();
    }
}
