//! Mining time belongs to each uninterrupted target, measured at 60 Hz.
use crate::block;
use glam::IVec3;

pub fn duration(block: u16) -> u16 {
    match block::item(block) {
        1 => 108,
        2 => 36,
        3 => 42,
        4 => 72,
        5 => 24,
        _ => 108,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mining {
    pub cell: IVec3,
    pub block: u16,
    pub elapsed: u16,
    pub total: u16,
}

impl Mining {
    pub fn new(cell: IVec3, block: u16) -> Self {
        Self {
            cell,
            block,
            elapsed: 0,
            total: duration(block),
        }
    }

    pub fn progress(self) -> f32 {
        self.elapsed as f32 / self.total as f32
    }
}
