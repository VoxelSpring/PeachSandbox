//! NativeActivity entry for the same sandbox and atomic checkpoint as desktop.
use crate::{game::Sandbox, world};
use winit::platform::android::activity::AndroidApp;

// NativeActivity resolves this symbol by name. The entry itself uses safe Rust.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    let result = (|| -> peach_client::Result<()> {
        let directory = app
            .internal_data_path()
            .ok_or("Android application internal data directory is unavailable")?;
        if !directory.is_absolute() {
            return Err(format!(
                "Android application internal data directory is not absolute: {}",
                directory.display()
            )
            .into());
        }
        let root = directory.join("worlds/first-camp");
        // Existing checkpoints are validated by open(); a corrupt world is not
        // replaced with a new seed or a fresh inventory after a startup error.
        let game = Sandbox::open(root, world::DEFAULT_SEED)?;
        peach_client::run(game, app)
    })();
    if let Err(error) = result {
        eprintln!("PeachSandbox Android startup failed: {error}");
    }
}
