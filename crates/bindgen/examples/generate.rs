//! Generates the bindings by hand.
//!
//! ```text
//! cargo run --release -p patchbay-bindgen --example generate -- index.pbapi StageTour.dll
//! cargo run --release -p patchbay-bindgen --example generate -- index.pbapi StageTour.dll skipped.txt
//! ```
//!
//! The last file receives every member that was left out, with the reason.

use patchbay_bindgen::{Reason, generate};
use patchbay_gameapi::GameApi;
use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;
use std::time::Instant;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let (index, dll, list) = match arguments.as_slice() {
        [index, dll] => (index, dll, None),
        [index, dll, list] => (index, dll, Some(list)),
        _ => return Err("usage: generate <index.pbapi> <StageTour.dll> [skipped.txt]".into()),
    };
    let api = GameApi::read(Path::new(index))?;
    let started = Instant::now();
    let bindings = generate(&api)?;
    let time = started.elapsed();
    std::fs::write(dll, &bindings.dll)?;

    let statistics = &bindings.statistics;
    println!("{dll}: {} bytes in {time:.2?}", bindings.dll.len());
    println!(
        "{} types, {} left out",
        statistics.types, statistics.types_left_out
    );
    println!(
        "{} methods, {} fields, {} properties, {} events",
        statistics.methods, statistics.fields, statistics.properties, statistics.events
    );
    let mut reasons: BTreeMap<Reason, usize> = BTreeMap::new();
    for skipped in &statistics.skipped {
        *reasons.entry(skipped.reason).or_default() += 1;
    }
    println!("{} members skipped", statistics.skipped.len());
    for (reason, count) in reasons {
        println!("  {count:6} {reason}");
    }
    if let Some(list) = list {
        let lines: String = statistics
            .skipped
            .iter()
            .map(|skipped| format!("{:?}\t{}\n", skipped.reason, skipped.member))
            .collect();
        std::fs::write(list, lines)?;
    }
    Ok(())
}
