use serde::{Deserialize, Serialize};

pub const KINDS: usize = 5;
pub const CAPACITY: u16 = 999;
pub const NAMES: [&str; KINDS] = ["青石", "泥土", "草块", "木材", "树叶"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    pub counts: [u16; KINDS],
    pub selected: usize,
}

impl Default for Inventory {
    fn default() -> Self {
        Self {
            counts: [24, 24, 0, 16, 0],
            selected: 3,
        }
    }
}

impl Inventory {
    pub fn valid(&self) -> bool {
        self.selected < KINDS && self.counts.iter().all(|count| *count <= CAPACITY)
    }

    pub fn block(&self) -> u16 {
        self.selected as u16 + 1
    }

    pub fn can_add(&self, block: u16) -> bool {
        block
            .checked_sub(1)
            .and_then(|i| self.counts.get(i as usize))
            .is_some_and(|n| *n < CAPACITY)
    }

    pub fn add(&mut self, block: u16) -> bool {
        if !self.can_add(block) {
            return false;
        }
        self.counts[block as usize - 1] += 1;
        true
    }

    pub fn consume(&mut self) -> bool {
        let Some(count) = self.counts.get_mut(self.selected) else {
            return false;
        };
        if *count == 0 {
            return false;
        }
        *count -= 1;
        true
    }

    pub fn cycle(&mut self) {
        self.selected = (self.selected + 1) % KINDS;
    }
}
