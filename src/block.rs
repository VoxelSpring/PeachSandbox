//! Voxel ids encode material and projection; inventory contains material ids only.
use glam::IVec3;
use peach_client::{TextureAxis, TextureFace, TextureOrientation};
use serde::{Deserialize, Serialize};

pub const WOOD_Y: u16 = 4;
pub const WOOD_X: u16 = 6;
pub const WOOD_Z: u16 = 7;
const ORIENTED: u16 = 16;
const MATERIALS: u16 = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlacementMode {
    #[default]
    Auto,
    Vertical,
    AlongX,
    AlongZ,
    Down,
    AgainstX,
    AgainstZ,
}

impl PlacementMode {
    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::Vertical,
            Self::Vertical => Self::AlongX,
            Self::AlongX => Self::AlongZ,
            Self::AlongZ => Self::Down,
            Self::Down => Self::AgainstX,
            Self::AgainstX => Self::AgainstZ,
            Self::AgainstZ => Self::Auto,
        }
    }
    pub fn next_for(self, material: u16) -> Self {
        if material != WOOD_Y {
            return self.next();
        }
        match self {
            Self::Auto => Self::Vertical,
            Self::Vertical | Self::Down => Self::AlongX,
            Self::AlongX | Self::AgainstX => Self::AlongZ,
            _ => Self::Auto,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动",
            Self::Vertical => "朝上 +Y",
            Self::AlongX => "朝右 +X",
            Self::AlongZ => "朝前 +Z",
            Self::Down => "朝下 -Y",
            Self::AgainstX => "朝左 -X",
            Self::AgainstZ => "朝后 -Z",
        }
    }
    pub fn face(self, material: u16, normal: IVec3) -> TextureFace {
        match self {
            Self::Auto if material == WOOD_Y && normal.x != 0 => TextureFace::Right,
            Self::Auto if material == WOOD_Y && normal.z != 0 => TextureFace::Forward,
            Self::AlongX => TextureFace::Right,
            Self::AlongZ => TextureFace::Forward,
            Self::Down => TextureFace::Down,
            Self::AgainstX => TextureFace::Left,
            Self::AgainstZ => TextureFace::Back,
            _ => TextureFace::Up,
        }
    }
    pub fn axis(self, normal: IVec3) -> TextureAxis {
        match self.face(WOOD_Y, normal) {
            TextureFace::Right | TextureFace::Left => TextureAxis::X,
            TextureFace::Forward | TextureFace::Back => TextureAxis::Z,
            _ => TextureAxis::Y,
        }
    }
    pub fn wood(self, normal: IVec3) -> u16 {
        match self.axis(normal) {
            TextureAxis::Y => WOOD_Y,
            TextureAxis::X => WOOD_X,
            TextureAxis::Z => WOOD_Z,
        }
    }
    pub fn place(self, material: u16, turns: u8, normal: IVec3) -> u16 {
        if material == WOOD_Y {
            return self.wood(normal);
        }
        let rotation = TextureOrientation::new(self.face(material, normal), turns)
            .expect("validated quarter turns");
        if rotation.index() == 0 {
            material
        } else {
            ORIENTED + rotation.index() as u16 * MATERIALS + material - 1
        }
    }
}

pub fn item(block: u16) -> u16 {
    match block {
        WOOD_X | WOOD_Z => WOOD_Y,
        ORIENTED.. => (block - ORIENTED) % MATERIALS + 1,
        _ => block,
    }
}

pub fn valid(block: u16, version: u32) -> bool {
    if (1..=5).contains(&block) {
        return true;
    }
    if version >= 2 && [WOOD_X, WOOD_Z].contains(&block) {
        return true;
    }
    if version < 3
        || !(ORIENTED..ORIENTED + MATERIALS * TextureOrientation::COUNT as u16).contains(&block)
    {
        return false;
    }
    // Wood has a three-axis rule; reserved ids may not bypass that rule.
    item(block) != WOOD_Y && (block - ORIENTED) / MATERIALS != 0
}

pub fn orientation(block: u16) -> Option<TextureOrientation> {
    if block < ORIENTED {
        return None;
    }
    TextureOrientation::from_index(((block - ORIENTED) / MATERIALS) as u8).ok()
}

pub fn texture_axis(block: u16) -> TextureAxis {
    match block {
        WOOD_X => TextureAxis::X,
        WOOD_Z => TextureAxis::Z,
        _ => TextureAxis::Y,
    }
}

pub fn axis_label(axis: TextureAxis) -> &'static str {
    match axis {
        TextureAxis::Y => "竖放 Y",
        TextureAxis::X => "横放 X",
        TextureAxis::Z => "横放 Z",
    }
}
