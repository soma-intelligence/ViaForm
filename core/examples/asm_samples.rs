//! Writes the sample projects the apps ship: `cargo run -p viaform-core --example asm_samples --
//! <dir>` writes `<dir>/arm.viaform` and `<dir>/hand.viaform` and prints each reply.

use std::path::PathBuf;

use viaform_core::asm::sample;

fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "apple/Resources/Samples".into()));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("{}: {e}", dir.display());
        std::process::exit(1);
    }
    for (name, make) in [("arm", sample::arm_project as fn(&std::path::Path) -> Result<serde_json::Value, String>), ("hand", sample::hand_project)] {
        let path = dir.join(format!("{name}.viaform"));
        let _ = std::fs::remove_file(&path);
        match make(&path) {
            Ok(r) => println!("{}: {}", path.display(), serde_json::to_string_pretty(&r).unwrap_or_default()),
            Err(e) => {
                eprintln!("{name}: {e}");
                std::process::exit(1);
            }
        }
    }
}
