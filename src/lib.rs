#![deny(unsafe_code)]

#[cfg(target_os = "android")]
mod android;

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

pub const ENGINE_REVISION: &str = "32c988cc033dbac21bbe5f6f8980f7acee70550a";
pub const SOURCE: &str = "https://github.com/VoxelSpring/PeachSandbox";

pub fn revision() -> &'static str {
    option_env!("PEACH_SANDBOX_COMMIT").unwrap_or("development")
}

#[cfg(test)]
mod tests;
