//! Usage exports: the DeepSeek platform "amount" CSV and the Cursor (Grok Build) usage events CSV.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, NaiveDate};

use crate::store::{ModelDay, Source, Store, Tally, local_day};

type Row = HashMap<String, String>;

/// Every request is one row, with its token counts as JSON.
fn cursor_day(row: &Row) -> Result<ModelDay> {
    let usage: HashMap<String, String> = match row["Usage"].as_str() {
        "" => HashMap::new(),
        json => serde_json::from_str(json)?,
    };
    let mut tokens = 0;
    for (_, count) in usage.iter().filter(|(name, _)| name.ends_with("-tokens")) {
        tokens += count.parse::<u64>()?;
    }
    let model = match row["Model"].as_str() {
        "" | "auto" | "Auto" => "cursor-auto",
        model => model,
    };
    Ok(ModelDay {
        source: Some(Source::Cursor),
        date: local_day(DateTime::parse_from_rfc3339(&row["Event Time"])?),
        model: model.to_owned(),
        tokens,
        output: usage.get("completion-text-tokens").map_or(Ok(0), |count| count.parse())?,
        requests: 1,
    })
}

/// Every row is one kind of tokens, or the request count, of one day and model.
fn deepseek_day(row: &Row) -> Result<Option<ModelDay>> {
    let kind = row["type"].as_str();
    let is_tokens = kind.ends_with("_tokens");
    if !is_tokens && kind != "request_count" {
        return Ok(None);
    }
    let amount: u64 = row["amount"].parse()?;
    Ok(Some(ModelDay {
        source: None,
        date: row["start_time_iso"].get(..10).context("no date")?.parse::<NaiveDate>()?,
        model: row["model"].clone(),
        tokens: if is_tokens { amount } else { 0 },
        output: if kind == "output_tokens" { amount } else { 0 },
        requests: if is_tokens { 0 } else { amount },
    }))
}

fn read(text: &str, seen: &mut HashSet<String>, tally: &mut Tally) -> Result<()> {
    for row in csv::Reader::from_reader(text.trim_start_matches('\u{feff}').as_bytes()).deserialize() {
        let row: Row = row?;
        if let Some(id) = row.get("Billing Item ID") {
            // Overlapping exports repeat events, so each one counts once.
            if seen.insert(id.clone()) {
                let day = cursor_day(&row)?;
                if day.tokens > 0 {
                    tally.add(day);
                }
            }
        } else if row.contains_key("start_time_iso") && row.contains_key("type") {
            if let Some(day) = deepseek_day(&row)? {
                tally.add(day);
            }
        } else {
            bail!("unknown export format");
        }
    }
    Ok(())
}

pub fn run(data: &Path, files: &[&str]) -> Result<String> {
    let mut tally = Tally::default();
    let mut seen = HashSet::new();
    for file in files {
        let text = fs::read_to_string(file).with_context(|| format!("cannot read {file}"))?;
        read(&text, &mut seen, &mut tally).with_context(|| format!("cannot import {file}"))?;
    }
    let summary = format!("{} model-days, {} tokens imported", tally.len(), tally.tokens());
    let mut store = Store::load(data)?;
    store.merge(tally);
    store.save(data)?;
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeated_cursor_event_counts_once() {
        let csv = "\u{feff}Billing Item ID,Event Time,Usage,Model\n\
            a,2026-12-20T12:00:00.000Z,\"{\"\"prompt-text-tokens\"\":\"\"7\"\",\"\"completion-text-tokens\"\":\"\"2\"\"}\",auto\n";
        let (mut seen, mut tally) = (HashSet::new(), Tally::default());
        read(csv, &mut seen, &mut tally).unwrap();
        read(csv, &mut seen, &mut tally).unwrap();
        assert_eq!((tally.len(), tally.tokens()), (1, 9));
    }
}
