#![forbid(unsafe_code)]

pub mod block;
pub mod drops;
mod feedback;
pub mod game;
pub mod inventory;
mod inventory_ui;
pub mod mining;
pub mod save;
pub mod validation;
pub mod world;

pub const ENGINE_REVISION: &str = "bb564c97f744a5ad5d27550084a5dd7e8e458f4c";
pub const SOURCE: &str = "https://github.com/VoxelSpring/PeachSandbox";

pub fn revision() -> &'static str {
    option_env!("PEACH_SANDBOX_COMMIT").unwrap_or("development")
}

#[cfg(test)]
mod tests;
