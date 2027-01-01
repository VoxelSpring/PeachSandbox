//! Saved item stacks: finite gravity, voxel contacts and proximity pickup.
use crate::{
    inventory::{CAPACITY, Inventory, KINDS},
    world,
};
use glam::{IVec3, Vec3};
use peach_core::{Ray, Tick};
use peach_voxel::VoxelWorld;
use serde::{Deserialize, Serialize};

pub const LIMIT: usize = 128;
pub const HALF: f32 = 0.18;
pub const PICKUP_DELAY: u16 = 24;
const SKIN: f32 = 0.001;
const PICKUP_RADIUS: f32 = 1.25;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drop {
    pub item: u16,
    pub count: u16,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub age: u16,
}

impl Drop {
    pub fn center(&self) -> Vec3 {
        Vec3::from_array(self.position)
    }

    pub fn valid(&self) -> bool {
        let p = self.center();
        let v = Vec3::from_array(self.velocity);
        (1..=KINDS as u16).contains(&self.item)
            && (1..=CAPACITY).contains(&self.count)
            && p.is_finite()
            && v.is_finite()
            && v.abs().max_element() <= 8.
            && (HALF..=world::SIZE as f32 - HALF).contains(&p.x)
            && (HALF..=world::SIZE as f32 - HALF).contains(&p.z)
            && (HALF..=world::HEIGHT as f32 + 2.).contains(&p.y)
    }

    /// The saved physical box, excluding cosmetic bobbing and rotation.
    pub fn overlaps(&self, cell: IVec3) -> bool {
        let lo = self.center() - Vec3::splat(HALF);
        let hi = self.center() + Vec3::splat(HALF);
        lo.cmplt((cell + IVec3::ONE).as_vec3()).all() && hi.cmpgt(cell.as_vec3()).all()
    }
}

fn valid_source(cell: IVec3, item: u16) -> bool {
    world::in_bounds(cell) && cell.y > 0 && (1..=KINDS as u16).contains(&item)
}

pub fn can_spawn(drops: &[Drop], cell: IVec3, item: u16) -> bool {
    valid_source(cell, item) && (drops.len() < LIMIT || merge_target(drops, cell, item).is_some())
}

fn merge_target(drops: &[Drop], cell: IVec3, item: u16) -> Option<usize> {
    let center = cell.as_vec3() + Vec3::splat(0.5);
    drops.iter().position(|d| {
        d.item == item && d.count < CAPACITY && d.center().distance_squared(center) < 1.
    })
}

/// Reserve one item before removing its source block. Failure changes nothing.
pub fn spawn(drops: &mut Vec<Drop>, cell: IVec3, item: u16) -> bool {
    if !valid_source(cell, item) {
        return false;
    }
    if let Some(index) = merge_target(drops, cell, item) {
        drops[index].count += 1;
        // A newly mined item remains visible even when merging into an older stack.
        drops[index].age = 0;
        return true;
    }
    if drops.len() >= LIMIT {
        return false;
    }
    drops.push(Drop {
        item,
        count: 1,
        position: (cell.as_vec3() + Vec3::splat(0.5)).to_array(),
        velocity: [0., 1.6, 0.],
        age: 0,
    });
    true
}

pub fn embedded(world: &VoxelWorld, center: Vec3) -> bool {
    let lo = (center - Vec3::splat(HALF - SKIN)).floor().as_ivec3();
    let hi = (center + Vec3::splat(HALF - SKIN)).floor().as_ivec3();
    for z in lo.z..=hi.z {
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                if world.get(IVec3::new(x, y, z)) != 0 {
                    return true;
                }
            }
        }
    }
    false
}

fn fall(drop: &mut Drop, world: &VoxelWorld) {
    let mut p = drop.center();
    let mut velocity = Vec3::from_array(drop.velocity);
    velocity.y = (velocity.y - 12. * Tick::SECONDS).max(-8.);
    // At the 8 m/s velocity cap, one 60 Hz displacement is below a voxel width.
    // Resolve vertical contact first, then slide along the two horizontal axes.
    for axis in [1, 0, 2] {
        if velocity[axis] == 0. {
            continue;
        }
        let mut next = p;
        next[axis] += velocity[axis] * Tick::SECONDS;
        let lo = (next - Vec3::splat(HALF)).floor().as_ivec3();
        let hi = (next + Vec3::splat(HALF)).floor().as_ivec3();
        let mut contact = false;
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    let cell = IVec3::new(x, y, z);
                    if world.get(cell) == 0 {
                        continue;
                    }
                    if velocity[axis] > 0. {
                        next[axis] = next[axis].min(cell[axis] as f32 - HALF - SKIN);
                    } else {
                        next[axis] = next[axis].max(cell[axis] as f32 + 1. + HALF + SKIN);
                    }
                    contact = true;
                }
            }
        }
        if contact {
            velocity[axis] = 0.;
        }
        p = next;
    }
    for axis in [0, 1, 2] {
        let maximum = if axis == 1 {
            world::HEIGHT as f32 + 2.
        } else {
            world::SIZE as f32 - HALF - SKIN
        };
        let clamped = p[axis].clamp(HALF + SKIN, maximum);
        if clamped != p[axis] {
            velocity[axis] = 0.;
            p[axis] = clamped;
        }
    }
    drop.position = p.to_array();
    drop.velocity = velocity.to_array();
    drop.age = drop.age.saturating_add(1);
}

/// Proximity pickup without advancing simulation or bypassing the pickup delay.
/// Full inventories and occluded stacks remain unchanged on the ground.
pub fn collect(
    drops: &mut Vec<Drop>,
    world: &VoxelWorld,
    feet: Vec3,
    inventory: &mut Inventory,
) -> [u16; KINDS] {
    let mut picked = [0; KINDS];
    drops.retain_mut(|drop| {
        let p = drop.center();
        let closest = Vec3::new(feet.x, p.y.clamp(feet.y + 0.2, feet.y + 1.4), feet.z);
        let index = drop.item as usize - 1;
        let room = CAPACITY.saturating_sub(inventory.counts[index]);
        if drop.age < PICKUP_DELAY
            || room == 0
            || p.distance_squared(closest) > PICKUP_RADIUS * PICKUP_RADIUS
        {
            return true;
        }
        let origin = feet + Vec3::Y * 0.8;
        let distance = p.distance(origin);
        let visible = distance < 0.01
            || Ray::new(origin, p - origin, distance).is_some_and(|ray| {
                world
                    .raycast(&ray)
                    .is_none_or(|hit| hit.hit.distance >= distance - HALF)
            });
        if visible {
            let count = drop.count.min(room);
            inventory.counts[index] += count;
            picked[index] += count;
            drop.count -= count;
        }
        drop.count != 0
    });
    picked
}

pub fn step(
    drops: &mut Vec<Drop>,
    world: &VoxelWorld,
    feet: Vec3,
    inventory: &mut Inventory,
) -> [u16; KINDS] {
    for drop in drops.iter_mut() {
        fall(drop, world);
    }
    collect(drops, world, feet, inventory)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor() -> VoxelWorld {
        let mut world = VoxelWorld::default();
        for x in 0..6 {
            for z in 0..6 {
                world.set(IVec3::new(x, 0, z), 1);
            }
        }
        world
    }

    fn stack() -> Drop {
        Drop {
            item: 1,
            count: 3,
            position: [2.5, 1.5, 2.5],
            velocity: [0.; 3],
            age: PICKUP_DELAY,
        }
    }

    #[test]
    fn pickup_waits_and_only_moves_the_available_inventory_capacity() {
        let world = floor();
        let feet = Vec3::new(2.5, 1., 2.5);
        let mut inventory = Inventory::default();
        inventory.counts[0] = CAPACITY - 1;
        let mut drops = vec![stack()];
        drops[0].age = PICKUP_DELAY - 1;
        assert_eq!(
            collect(&mut drops, &world, feet, &mut inventory),
            [0; KINDS]
        );
        assert_eq!(drops[0].count, 3);
        assert_eq!(step(&mut drops, &world, feet, &mut inventory)[0], 1);
        assert_eq!(inventory.counts[0], CAPACITY);
        assert_eq!(drops[0].count, 2);
        let unchanged = drops.clone();
        assert_eq!(
            collect(&mut drops, &world, feet, &mut inventory),
            [0; KINDS]
        );
        assert_eq!(drops, unchanged);
        inventory.counts[0] -= 2;
        assert_eq!(collect(&mut drops, &world, feet, &mut inventory)[0], 2);
        assert!(drops.is_empty());
        assert_eq!(inventory.counts[0], CAPACITY);
    }

    #[test]
    fn item_lands_and_slides_without_crossing_a_voxel_wall() {
        let mut world = floor();
        for y in 1..5 {
            for z in 0..6 {
                world.set(IVec3::new(3, y, z), 1);
            }
        }
        let mut drops = vec![stack()];
        drops[0].position = [2.5, 4.5, 2.5];
        drops[0].velocity = [8., 0., 0.];
        let mut inventory = Inventory::default();
        for _ in 0..180 {
            step(&mut drops, &world, Vec3::new(20., 1., 20.), &mut inventory);
            assert!(drops[0].valid());
            assert!(!embedded(&world, drops[0].center()));
        }
        assert!((drops[0].center().y - (1. + HALF + SKIN)).abs() < 0.0001);
        assert!(drops[0].center().x <= 3. - HALF);
        assert_eq!(drops[0].velocity, [0.; 3]);
    }

    #[test]
    fn full_budget_reserves_before_destruction_and_merging_restarts_visibility_delay() {
        let cell = IVec3::new(2, 3, 2);
        let mut drops = vec![stack(); LIMIT];
        for drop in &mut drops {
            drop.position = [20.5, 20.5, 20.5];
            drop.count = CAPACITY;
        }
        let unchanged = drops.clone();
        assert!(!can_spawn(&drops, cell, 1));
        assert!(!spawn(&mut drops, cell, 1));
        assert_eq!(drops, unchanged);
        drops[0].position = [2.5, 3.5, 2.5];
        drops[0].count -= 1;
        assert!(can_spawn(&drops, cell, 1));
        assert!(spawn(&mut drops, cell, 1));
        assert_eq!(drops.len(), LIMIT);
        assert_eq!(drops[0].count, CAPACITY);
        assert_eq!(drops[0].age, 0);
        assert!(!spawn(&mut drops, cell, 0));
        assert!(!spawn(&mut drops, IVec3::new(2, 0, 2), 1));
    }

    #[test]
    fn pickup_does_not_reach_through_solid_voxels() {
        let mut world = floor();
        world.set(IVec3::new(2, 1, 2), 1);
        let mut drops = vec![stack()];
        drops[0].position = [2.5, 1.5, 3.181];
        let mut inventory = Inventory::default();
        let original = inventory.clone();
        assert_eq!(
            collect(&mut drops, &world, Vec3::new(2.5, 1., 1.95), &mut inventory),
            [0; KINDS]
        );
        assert_eq!(inventory, original);
        assert_eq!(drops.len(), 1);
        assert_eq!(
            collect(&mut drops, &world, Vec3::new(2.5, 1., 3.8), &mut inventory)[0],
            3
        );
        assert!(drops.is_empty());
    }
}
