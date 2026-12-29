//! The daily job: collect and push, which redraws the card.

use std::fs::{self, File};
use std::io::Write;
use std::process::Command;

use anyhow::{Context, Result, ensure};

use crate::collect;
use crate::config::Local;

fn git(log: &mut File, args: &[&str]) -> Result<String> {
    let output = Command::new("git").args(args).output().context("cannot run git")?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr);
    write!(log, "> git {}\n{stdout}{stderr}", args.join(" "))?;
    ensure!(output.status.success(), "git {} failed: {}", args[0], stderr.trim());
    Ok(stdout)
}

fn steps(log: &mut File) -> Result<()> {
    let local = Local::load()?;
    let data = local.data();
    writeln!(log, "{}", collect::run(&data, &local.results)?)?;
    let file = data.to_str().context("the data path is not UTF-8")?;
    git(log, &["add", "--", file])?;
    if !git(log, &["status", "--porcelain", "--", file])?.is_empty() {
        git(log, &["commit", "-m", "Update AI usage", "--", file])?;
    }
    // Always pushed, so a commit left from a day without internet goes out too.
    // Another computer may push between the two commands, as they all start at the same hour.
    let mut attempts = 3;
    loop {
        git(log, &["pull", "--rebase", "--autostash", "origin", "main"])?;
        attempts -= 1;
        match git(log, &["push", "origin", "HEAD:main"]) {
            Err(_) if attempts > 0 => {}
            result => return result.map(drop),
        }
    }
}

pub fn run() -> Result<()> {
    fs::create_dir_all("out")?;
    let mut log = File::create("out/sync.log")?;
    writeln!(log, "Started {}", chrono::Local::now().format("%F %T"))?;
    let result = steps(&mut log);
    match &result {
        Ok(()) => writeln!(log, "Finished {}", chrono::Local::now().format("%F %T"))?,
        Err(error) => writeln!(log, "Failed: {error:#}")?,
    }
    result
}
