#![forbid(unsafe_code)]

pub mod block;
pub mod drops;
mod feedback;
pub mod game;
pub mod inventory;
pub mod mining;
pub mod save;
pub mod validation;
pub mod world;

pub const ENGINE_REVISION: &str = "030761f82c900ff91103841d35967d807ba895a9";
pub const SOURCE: &str = "https://github.com/VoxelSpring/PeachSandbox";

pub fn revision() -> &'static str {
    option_env!("PEACH_SANDBOX_COMMIT").unwrap_or("development")
}

#[cfg(test)]
mod tests;
