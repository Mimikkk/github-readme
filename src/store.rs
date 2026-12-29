//! `data/<machine>.json`: tokens per day and model. Every computer has its own file, and the card adds them up.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use chrono::{DateTime, Local, NaiveDate, TimeZone};
use serde::{Deserialize, Serialize};

/// Cursor days are kept apart, because the same model can also run in Claude Code on the same day.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Cursor,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ModelDay {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    pub date: NaiveDate,
    pub model: String,
    pub tokens: u64,
    pub output: u64,
    pub requests: u64,
}

type Key = (NaiveDate, Option<Source>, String);

/// Sums usage per day, source and model.
#[derive(Default)]
pub struct Tally(BTreeMap<Key, ModelDay>);

impl Tally {
    pub fn add(&mut self, day: ModelDay) {
        self.0
            .entry((day.date, day.source, day.model.clone()))
            .and_modify(|sum| {
                sum.tokens += day.tokens;
                sum.output += day.output;
                sum.requests += day.requests;
            })
            .or_insert(day);
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn tokens(&self) -> u64 {
        self.0.values().map(|day| day.tokens).sum()
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Store {
    pub days: Vec<ModelDay>,
    /// Claude Code and dsh sessions by the day they started.
    pub sessions: BTreeMap<NaiveDate, u64>,
    /// Cursor sessions, counted once by hand: its exports do not mention them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cursor_sessions: BTreeMap<NaiveDate, u64>,
}

impl Store {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        serde_json::from_str(&text).with_context(|| format!("invalid {}", path.display()))
    }

    /// The larger total wins instead of adding up: logs get deleted over time, and exports repeat what the logs hold.
    pub fn merge(&mut self, tally: Tally) {
        let mut days: BTreeMap<Key, ModelDay> =
            self.days.drain(..).map(|day| ((day.date, day.source, day.model.clone()), day)).collect();
        for (key, day) in tally.0 {
            if day.tokens > days.get(&key).map_or(0, |saved| saved.tokens) {
                days.insert(key, day);
            }
        }
        self.days = days.into_values().collect();
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let mut json = Vec::new();
        let formatter = serde_json::ser::PrettyFormatter::with_indent(b" ");
        self.serialize(&mut serde_json::Serializer::with_formatter(&mut json, formatter))?;
        json.push(b'\n');
        fs::write(path, json).with_context(|| format!("cannot write {}", path.display()))
    }

    pub fn session_count(&self) -> u64 {
        self.sessions.values().chain(self.cursor_sessions.values()).sum()
    }

    pub fn tokens(&self) -> u64 {
        self.days.iter().map(|day| day.tokens).sum()
    }
}

pub fn local_day<Tz: TimeZone>(time: DateTime<Tz>) -> NaiveDate {
    time.with_timezone(&Local).date_naive()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(source: Option<Source>, tokens: u64) -> ModelDay {
        let date = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        ModelDay { source, date, model: "m".into(), tokens, output: 1, requests: 1 }
    }

    #[test]
    fn merging_keeps_the_larger_day_and_separates_sources() {
        let mut store = Store { days: vec![day(None, 100)], ..Store::default() };
        let mut tally = Tally::default();
        tally.add(day(None, 30));
        tally.add(day(None, 30));
        tally.add(day(Some(Source::Cursor), 5));
        store.merge(tally);
        assert_eq!(store.days, [day(None, 100), day(Some(Source::Cursor), 5)]);
    }
}
