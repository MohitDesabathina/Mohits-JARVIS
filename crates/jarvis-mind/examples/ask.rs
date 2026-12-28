//! Measures the language model on a file of `words|expected command` lines, where `*`
//! stands for anything: `cargo run --release -p jarvis-mind --example ask -- FOLDER FILE`.

use std::sync::atomic::AtomicBool;
use std::time::Instant;
use std::{env, fs};

use jarvis_mind::Mind;

fn main() -> Result<(), String> {
    let mut arguments = env::args().skip(1);
    let (Some(folder), Some(file)) = (arguments.next(), arguments.next()) else {
        return Err("Give a folder for the model and a file of phrases.".into());
    };
    let mind = Mind::new(folder.into());
    if !mind.is_installed() {
        mind.install(&AtomicBool::new(false), |percent| eprint!("\r{percent}%"))?;
    }
    let start = Instant::now();
    mind.command("hello", &|| false)?;
    println!("ready after {:.1?}", start.elapsed());
    let (mut right, mut all, mut slowest) = (0, 0, 0.0_f64);
    let start = Instant::now();
    for line in fs::read_to_string(file).map_err(|error| error.to_string())?.lines() {
        let Some((words, expected)) = line.split_once('|') else { continue };
        let begun = Instant::now();
        let command = mind.command(words, &|| false)?.unwrap_or_default().to_lowercase();
        slowest = slowest.max(begun.elapsed().as_secs_f64());
        let fits = expected
            .strip_suffix('*')
            .map_or_else(|| command == expected, |head| command.starts_with(head.trim_end()));
        all += 1;
        right += usize::from(fits);
        if !fits {
            println!("{words} => {command} (expected {expected})");
        }
    }
    let average = start.elapsed().as_secs_f64() / f64::from(all.max(1));
    println!("{right} of {all} right, {average:.2} s on average, {slowest:.2} s at most");
    Ok(())
}
