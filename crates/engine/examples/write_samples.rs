//! Writes made-up workbooks to a folder, for trying the import wizard.
//! Usage: cargo run --release -p osd-engine --example write_samples -- <folder> [seed]

use osd_engine::synthetic::{Plan, generate};
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(args.next().ok_or("Say which folder to write to.")?);
    let seed = args.next().map_or(Ok(1), |s| s.parse())?;
    let data = generate(Plan { seed, ..Plan::FULL }, |_| true).map_err(|e| format!("{e:?}"))?;
    for file in &data.files {
        let path = folder.join(&file.name);
        // Never write over a file that is already there.
        std::io::Write::write_all(&mut std::fs::File::create_new(&path)?, &file.bytes)?;
        println!("{} ({} KB)", path.display(), file.bytes.len() / 1024);
    }
    Ok(())
}
