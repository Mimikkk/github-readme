use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    pub login: String,
    pub name: String,
    pub greeting: String,
    /// Lines under the title. `**Double asterisks**` make words stand out.
    pub bio: Vec<String>,
    #[serde(default)]
    pub exclude_repos: Vec<String>,
    #[serde(default)]
    pub exclude_languages: Vec<String>,
    pub languages: usize,
    pub models: usize,
}

/// `local.json`: what is particular to this computer. It is not committed.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Local {
    /// Names the data file of this computer. The repository is public, so any alias will do.
    pub machine: String,
    /// Folders with `claude -p --output-format json` output.
    #[serde(default)]
    pub results: Vec<PathBuf>,
}

impl Local {
    pub fn load() -> Result<Self> {
        let text = fs::read_to_string("local.json")
            .context("cannot read local.json; create it with { \"machine\": \"a name for this computer\" }")?;
        let local: Self = serde_json::from_str(&text).context("invalid local.json")?;
        let valid = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        ensure!(
            !local.machine.is_empty() && local.machine.chars().all(valid),
            "\"machine\" may hold only a-z, 0-9 and -"
        );
        Ok(local)
    }

    pub fn data(&self) -> PathBuf {
        Path::new("data").join(format!("{}.json", self.machine))
    }
}

pub fn load(path: &Path) -> Result<Config> {
    let text = fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let config: Config = serde_json::from_str(&text).with_context(|| format!("invalid {}", path.display()))?;
    // The legends have 8 and 6 slots, one of which is always "Other".
    ensure!((1..=7).contains(&config.languages), "\"languages\" must be from 1 to 7");
    ensure!((1..=5).contains(&config.models), "\"models\" must be from 1 to 5");
    Ok(config)
}
