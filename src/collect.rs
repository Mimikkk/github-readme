//! Reads the usage that agents leave on this computer.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::{env, io};

use anyhow::{Context, Result};
use chrono::{DateTime, Local, NaiveDate, Utc};
use memchr::memmem;
use rayon::prelude::*;
use serde::Deserialize;
use walkdir::WalkDir;

use crate::dsh;
use crate::store::{ModelDay, Store, Tally, local_day};

pub struct Request {
    pub date: NaiveDate,
    pub model: String,
    pub tokens: u64,
    pub output: u64,
}

/// Requests by id and the first day of every session.
#[derive(Default)]
pub struct Found {
    requests: HashMap<String, Request>,
    sessions: HashMap<String, NaiveDate>,
}

impl Found {
    /// One response spans several lines, and resumed sessions copy old ones: each request counts once, with its
    /// largest total and its earliest day.
    pub fn add(&mut self, id: String, session: Option<String>, request: Request) {
        if let Some(session) = session {
            let start = self.sessions.entry(session).or_insert(request.date);
            *start = request.date.min(*start);
        }
        self.add_request(id, request);
    }

    fn add_request(&mut self, id: String, mut request: Request) {
        if let Some(seen) = self.requests.get_mut(&id) {
            request.date = request.date.min(seen.date);
            if (request.tokens, request.output) > (seen.tokens, seen.output) {
                *seen = request;
            } else {
                seen.date = request.date;
            }
        } else {
            self.requests.insert(id, request);
        }
    }

    pub fn join(mut self, other: Self) -> Self {
        for (id, request) in other.requests {
            self.add_request(id, request);
        }
        for (session, date) in other.sessions {
            let start = self.sessions.entry(session).or_insert(date);
            *start = date.min(*start);
        }
        self
    }
}

/// Token counts in the Anthropic or the OpenAI spelling.
#[derive(Deserialize)]
struct Usage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    prompt_tokens: Option<u64>,
    completion_tokens: Option<u64>,
}

impl Usage {
    fn output(&self) -> u64 {
        self.output_tokens.or(self.completion_tokens).unwrap_or(0)
    }

    fn total(&self) -> u64 {
        // OpenAI-style prompt_tokens already include the cached part; Anthropic-style input_tokens do not.
        let input = self.prompt_tokens.unwrap_or_else(|| {
            [self.input_tokens, self.cache_read_input_tokens, self.cache_creation_input_tokens]
                .into_iter()
                .flatten()
                .sum()
        });
        input + self.output()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TranscriptLine {
    #[serde(rename = "type")]
    kind: String,
    timestamp: DateTime<Utc>,
    session_id: Option<String>,
    request_id: Option<String>,
    message: Message,
}

#[derive(Deserialize)]
struct Message {
    id: String,
    model: String,
    usage: Usage,
}

fn read_transcript(path: &Path) -> io::Result<Found> {
    let mut found = Found::default();
    let mut reader = BufReader::with_capacity(1 << 20, File::open(path)?);
    let usage = memmem::Finder::new(b"\"usage\"");
    let mut line = Vec::new();
    while reader.read_until(b'\n', &mut line)? > 0 {
        // Lines of other kinds, and a line still being written, do not parse.
        if usage.find(&line).is_some()
            && let Ok(entry) = serde_json::from_slice::<TranscriptLine>(&line)
            && entry.kind == "assistant"
            && entry.message.model != "<synthetic>"
        {
            let id = format!("{}|{}", entry.message.id, entry.request_id.unwrap_or_default());
            let request = Request {
                date: local_day(entry.timestamp),
                tokens: entry.message.usage.total(),
                output: entry.message.usage.output(),
                model: entry.message.model,
            };
            found.add(id, entry.session_id, request);
        }
        line.clear();
    }
    Ok(found)
}

/// Scripts that call a model API directly append lines like this to `usage-log.jsonl`.
#[derive(Deserialize)]
struct LogLine {
    timestamp: DateTime<Utc>,
    id: String,
    model: String,
    usage: Usage,
}

fn read_script_log(path: &Path) -> Result<Found> {
    let mut found = Found::default();
    if !path.exists() {
        return Ok(found);
    }
    for (number, line) in fs::read_to_string(path)?.lines().enumerate().filter(|(_, line)| !line.trim().is_empty()) {
        match serde_json::from_str::<LogLine>(line) {
            Ok(LogLine { timestamp, id, model, usage }) => {
                let request =
                    Request { date: local_day(timestamp), model, tokens: usage.total(), output: usage.output() };
                found.add(format!("log|{id}"), None, request);
            }
            Err(error) => eprintln!("Skipped line {} of {}: {error}", number + 1, path.display()),
        }
    }
    Ok(found)
}

/// What `claude -p --output-format json` prints.
#[derive(Deserialize)]
struct WorkerResult {
    session_id: String,
    #[serde(rename = "modelUsage")]
    model_usage: HashMap<String, ModelUsage>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelUsage {
    canonical_model: Option<String>,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_input_tokens: u64,
    cache_creation_input_tokens: u64,
}

/// Counts workers that ran without saving a transcript; the others are already in `sessions`.
fn read_results(dirs: &[PathBuf], sessions: &HashMap<String, NaiveDate>, tally: &mut Tally) -> Result<()> {
    let mut seen = HashSet::new();
    for path in dirs.iter().flat_map(|dir| files(dir, ".json")) {
        // Other JSON files in these folders, and results still being written, do not parse.
        let text = fs::read(&path)?;
        let Some(result) = serde_json::from_slice::<WorkerResult>(&text).ok().or_else(|| {
            serde_json::from_slice::<Vec<serde_json::Value>>(&text)
                .ok()?
                .pop()
                .and_then(|last| serde_json::from_value(last).ok())
        }) else {
            continue;
        };
        if sessions.contains_key(&result.session_id) || !seen.insert(result.session_id) {
            continue;
        }
        let date = local_day(DateTime::<Local>::from(fs::metadata(&path)?.modified()?));
        for (name, usage) in result.model_usage {
            let model = usage.canonical_model.unwrap_or_else(|| name.split('[').next().unwrap_or_default().to_owned());
            tally.add(ModelDay {
                source: None,
                date,
                model,
                tokens: usage.input_tokens
                    + usage.output_tokens
                    + usage.cache_read_input_tokens
                    + usage.cache_creation_input_tokens,
                output: usage.output_tokens,
                requests: 1, // the result does not say how many requests each model got
            });
        }
    }
    Ok(())
}

pub fn files(root: &Path, suffix: &str) -> Vec<PathBuf> {
    WalkDir::new(root)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file() && entry.file_name().to_string_lossy().ends_with(suffix))
        .map(|entry| entry.into_path())
        .collect()
}

pub fn run(data: &Path, results: &[PathBuf]) -> Result<String> {
    let home = env::home_dir().context("no home folder")?;
    let folder = |variable: &str, name: &str| env::var_os(variable).map_or_else(|| home.join(name), PathBuf::from);
    let claude = folder("CLAUDE_CONFIG_DIR", ".claude");

    let transcripts = files(&claude.join("projects"), ".jsonl")
        .par_iter()
        .map(|path| read_transcript(path).with_context(|| format!("cannot read {}", path.display())))
        .try_reduce(Found::default, |a, b| Ok(a.join(b)))?;
    let sessions = files(&folder("DSH_HOME", ".dsh").join("sessions"), ".jsonl.zstd")
        .par_iter()
        .map(|path| dsh::read(path).with_context(|| format!("cannot read {}", path.display())))
        .try_reduce(Found::default, |a, b| Ok(a.join(b)))?;
    let found = transcripts.join(sessions).join(read_script_log(&claude.join("usage-log.jsonl"))?);

    let mut tally = Tally::default();
    for Request { date, model, tokens, output } in found.requests.into_values().filter(|request| request.tokens > 0) {
        tally.add(ModelDay { source: None, date, model, tokens, output, requests: 1 });
    }
    read_results(results, &found.sessions, &mut tally)?;

    let mut started = HashMap::<NaiveDate, u64>::new();
    for date in found.sessions.into_values() {
        *started.entry(date).or_default() += 1;
    }
    let mut store = Store::load(data)?;
    store.merge(tally);
    for (date, count) in started {
        let saved = store.sessions.entry(date).or_default();
        *saved = count.max(*saved);
    }
    store.save(data)?;
    Ok(format!("{} model-days, {:.2}B tokens", store.days.len(), store.tokens() as f64 / 1e9))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(day: u32, tokens: u64) -> Request {
        Request { date: NaiveDate::from_ymd_opt(2026, 12, day).unwrap(), model: "m".into(), tokens, output: 0 }
    }

    #[test]
    fn a_repeated_request_counts_once() {
        let mut first = Found::default();
        first.add("a".into(), Some("s".into()), request(11, 5));
        let mut second = Found::default();
        second.add("a".into(), Some("s".into()), request(10, 3));
        let found = first.join(second);
        assert_eq!((found.requests.len(), found.requests["a"].tokens), (1, 5));
        assert_eq!(found.requests["a"].date, found.sessions["s"]);
    }

    #[test]
    fn both_usage_spellings_are_understood() {
        let total = |json| serde_json::from_str::<Usage>(json).unwrap().total();
        assert_eq!(total(r#"{"prompt_tokens":100,"completion_tokens":10,"prompt_cache_hit_tokens":60}"#), 110);
        assert_eq!(total(r#"{"input_tokens":5,"cache_read_input_tokens":20,"output_tokens":3}"#), 28);
    }
}
