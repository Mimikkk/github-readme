mod cache;
mod collect;
mod config;
mod dsh;
mod github;
mod import;
mod render;
mod scan;
mod store;
mod sync;

use std::path::Path;
use std::{env, fs};

use anyhow::{Context, Result, bail};

use crate::config::Local;
use crate::store::Store;

const USAGE: &str = "usage: github-readme <command>, run in the repository folder

  collect          merge local AI usage into data/<machine>.json
  import FILE...   merge DeepSeek or Cursor usage exports into data/<machine>.json
  generate         draw the card into out/ (needs GITHUB_TOKEN)
  sync             collect, commit and push";

fn main() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["collect"] => {
            let local = Local::load()?;
            println!("{}", collect::run(&local.data(), &local.results)?);
        }
        ["import", files @ ..] if !files.is_empty() => println!("{}", import::run(&Local::load()?.data(), files)?),
        ["generate"] => generate()?,
        ["sync"] => sync::run()?,
        _ => bail!("{USAGE}"),
    }
    Ok(())
}

fn generate() -> Result<()> {
    let token = env::var("GITHUB_TOKEN").context("GITHUB_TOKEN is not set")?;
    let config = config::load(Path::new("config.json"))?;
    let profile = github::fetch(&config, &token)?;
    let stores =
        collect::files(Path::new("data"), ".json").iter().map(|path| Store::load(path)).collect::<Result<Vec<_>>>()?;
    let today = chrono::Utc::now().date_naive();

    fs::create_dir_all("out")?;
    for (file, theme) in [("profile.svg", &render::LIGHT), ("profile-dark.svg", &render::DARK)] {
        fs::write(Path::new("out").join(file), render::card(&config, &profile, &stores, theme, today))?;
    }
    println!("Generated out/ with {} languages and {} computers", profile.languages.len(), stores.len());
    Ok(())
}
