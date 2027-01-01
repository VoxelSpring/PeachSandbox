#![forbid(unsafe_code)]

pub mod game;
pub mod inventory;
pub mod save;
pub mod validation;
pub mod world;

pub const ENGINE_REVISION: &str = "ba7f8f2bf0009785232f2aa8da262b93865ac89b";
pub const SOURCE: &str = "https://github.com/VoxelSpring/PeachSandbox";

pub fn revision() -> &'static str {
    option_env!("PEACH_SANDBOX_COMMIT").unwrap_or("development")
}

#[cfg(test)]
mod tests;
