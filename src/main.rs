use peach_client::Result;
use peach_sandbox::{ENGINE_REVISION, SOURCE, game::Sandbox, revision, save, validation, world};
use serde_json::json;
use std::path::PathBuf;

fn main() {
    if let Err(error) = run() {
        eprintln!("PeachSandbox: {error}");
        std::process::exit(2);
    }
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|s| s == "describe") {
        println!(
            "{}",
            json!({"game":"PeachSandbox","version":env!("CARGO_PKG_VERSION"),"commit":revision(),"engine_commit":ENGINE_REVISION,"source":SOURCE,"world_size":[world::SIZE,world::HEIGHT,world::SIZE]})
        );
        return Ok(());
    }
    if args.first().is_some_and(|s| s == "verify-save") && args.len() == 2 {
        let (state, world, recovered) = save::read(std::path::Path::new(&args[1]))?;
        println!(
            "{}",
            json!({"status":"passed","seed":state.seed,"chunks":world.chunk_count(),"inventory":state.inventory,"recovered":recovered})
        );
        return Ok(());
    }
    if args.first().is_some_and(|s| s == "capture") && args.len() == 2 {
        return validation::capture(std::path::Path::new(&args[1]));
    }
    let mut root = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|path| path.join("PeachSandbox/worlds/first-camp"));
    let mut seed = world::DEFAULT_SEED;
    let mut i = 0;
    while i < args.len() {
        let value = args
            .get(i + 1)
            .ok_or("usage: peach-sandbox [--world directory] [--seed number]")?;
        match args[i].as_str() {
            "--world" => root = Some(PathBuf::from(value)),
            "--seed" => seed = value.parse()?,
            _ => return Err("unknown option".into()),
        }
        i += 2;
    }
    let root = root.ok_or("LOCALAPPDATA is unavailable; specify --world")?;
    peach_client::run(Sandbox::open(root, seed)?)
}
