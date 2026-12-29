//! Reads the usage that agents leave on this computer.

use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{io, mem, thread};

use anyhow::{Context, Result};
use chrono::{DateTime, Local, NaiveDate, Utc};
use memchr::memmem;
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::cache::Cache;
use crate::store::{ModelDay, Store, Tally, local_day};
use crate::{dsh, scan};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Request {
    /// Unix time in seconds.
    pub time: i64,
    pub model: String,
    pub tokens: u64,
    pub output: u64,
}

/// Requests by id and the start of every session.
#[derive(Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Found {
    requests: HashMap<String, Request>,
    sessions: HashMap<String, i64>,
}

impl Found {
    /// One response spans several lines, and resumed sessions copy old ones: each request counts once, with its
    /// largest total and its earliest time.
    pub fn add(&mut self, id: String, session: Option<String>, request: Request) {
        if let Some(session) = session {
            let start = self.sessions.entry(session).or_insert(request.time);
            *start = request.time.min(*start);
        }
        self.add_request(id, request);
    }

    fn add_request(&mut self, id: String, mut request: Request) {
        if let Some(seen) = self.requests.get_mut(&id) {
            request.time = request.time.min(seen.time);
            if (request.tokens, request.output) > (seen.tokens, seen.output) {
                *seen = request;
            } else {
                seen.time = request.time;
            }
        } else {
            self.requests.insert(id, request);
        }
    }

    pub fn join(mut self, mut other: Self) -> Self {
        if self.requests.len() < other.requests.len() {
            std::mem::swap(&mut self, &mut other);
        }
        for (id, request) in other.requests {
            self.add_request(id, request);
        }
        for (session, time) in other.sessions {
            let start = self.sessions.entry(session).or_insert(time);
            *start = time.min(*start);
        }
        self
    }

    pub fn forget_before(&mut self, time: i64) {
        self.requests.retain(|_, request| request.time >= time);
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

/// Large files are read in pieces, so that one of them does not keep a single core busy while the others wait.
const PIECE: u64 = 16 << 20;

enum Job {
    Dsh(PathBuf, u64),
    Transcript(Arc<Path>, Range<u64>),
}

/// Lists what the logs have gained since they were last read.
fn plan(projects: &Path, dsh: &Path, read: &HashMap<PathBuf, u64>) -> Result<Vec<Job>> {
    let changed = |root: &Path, suffix: &str| {
        let sized = |path: PathBuf| {
            let size = fs::metadata(&path)?.len();
            let done = read.get(&path).copied().unwrap_or(0);
            // Logs only grow; a smaller one was written anew.
            Ok((size, if done > size { 0 } else { done }, path))
        };
        let logs = files(root, suffix).into_iter().map(sized).collect::<io::Result<Vec<_>>>();
        logs.map(|logs| logs.into_iter().filter(|(size, done, _)| size > done))
    };
    // Compressed files cannot be split or continued, so they are read whole, and the largest go first.
    let mut sessions: Vec<_> = changed(dsh, ".jsonl.zstd")?.collect();
    sessions.sort_unstable_by(|a, b| b.cmp(a));
    let mut jobs: Vec<_> = sessions.into_iter().map(|(size, _, path)| Job::Dsh(path, size)).collect();
    let mut pieces = Vec::new();
    for (size, done, path) in changed(projects, ".jsonl")? {
        let path = Arc::<Path>::from(path);
        for start in (done..size).step_by(PIECE as usize) {
            pieces.push((start as f64 / size as f64, path.clone(), start..size.min(start + PIECE)));
        }
    }
    // Reads of one file block each other, so pieces of a large file are spread over the whole list.
    pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
    jobs.extend(pieces.into_iter().map(|(_, path, piece)| Job::Transcript(path, piece)));
    Ok(jobs)
}

/// Every thread takes the next job until none is left.
fn read_all(jobs: &[Job], cache: &mut Cache) -> Result<()> {
    let usage = memmem::Finder::new(b"\"usage\"");
    let next = AtomicUsize::new(0);
    let work = || {
        let (mut found, mut read, mut buffer) = (Found::default(), Vec::new(), Vec::new());
        while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
            let (path, end) = match job {
                Job::Dsh(path, size) => (path.as_path(), dsh::read(path, &mut found).map(|()| Some(*size))),
                Job::Transcript(path, piece) => {
                    let visit = |line: &[u8]| add_response(&mut found, line);
                    (&**path, scan::lines_with(path, piece.clone(), &usage, &mut buffer, visit).map_err(Into::into))
                }
            };
            let end = end.with_context(|| format!("cannot read {}", path.display()))?;
            read.extend(end.map(|end| (path, end)));
        }
        anyhow::Ok((found, read))
    };
    thread::scope(|scope| {
        // The limit is memory, so a second thread per core only burns power.
        let cores = thread::available_parallelism().map_or(1, |threads| threads.get().div_ceil(2));
        let workers: Vec<_> = (0..cores.min(jobs.len())).map(|_| scope.spawn(work)).collect();
        for worker in workers {
            let (found, read) = worker.join().expect("a worker panicked")?;
            cache.found = mem::take(&mut cache.found).join(found);
            for (path, end) in read {
                // Pieces finish in any order, and the last one holds the end of the file.
                let done = cache.read.entry(path.to_owned()).or_default();
                *done = end.max(*done);
            }
        }
        Ok(())
    })
}

fn add_response(found: &mut Found, line: &[u8]) {
    // Lines of other kinds, and a line still being written, do not parse.
    let Ok(TranscriptLine { kind, timestamp, session_id, request_id, message }) = serde_json::from_slice(line) else {
        return;
    };
    if kind == "assistant" && message.model != "<synthetic>" {
        let id = format!("{}|{}", message.id, request_id.unwrap_or_default());
        let (tokens, output) = (message.usage.total(), message.usage.output());
        found.add(id, session_id, Request { time: timestamp.timestamp(), model: message.model, tokens, output });
    }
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
                    Request { time: timestamp.timestamp(), model, tokens: usage.total(), output: usage.output() };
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
fn read_results(dirs: &[PathBuf], sessions: &HashMap<String, i64>, tally: &mut Tally) -> Result<()> {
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

/// Remembers local days, because asking Windows about time zones takes longer than parsing a response.
#[derive(Default)]
struct Calendar(HashMap<i64, NaiveDate>);

impl Calendar {
    fn day(&mut self, time: i64) -> NaiveDate {
        // Every time zone changes its date on a quarter of an hour.
        let quarter = time.div_euclid(15 * 60);
        *self.0.entry(quarter).or_insert_with(|| local_day(DateTime::from_timestamp(time, 0).unwrap_or_default()))
    }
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

    // Without the data file, what the cache has forgotten would be missing.
    let mut cache = if data.exists() { Cache::load() } else { Cache::default() };
    let jobs = plan(&claude.join("projects"), &folder("DSH_HOME", ".dsh").join("sessions"), &cache.read)?;
    // A log that was written anew is read from the start, so its old end does not count.
    for job in &jobs {
        match job {
            Job::Dsh(path, _) => cache.read.remove(path),
            Job::Transcript(path, Range { start: 0, .. }) => cache.read.remove(&**path),
            Job::Transcript(..) => None,
        };
    }
    read_all(&jobs, &mut cache)?;
    cache.found = mem::take(&mut cache.found).join(read_script_log(&claude.join("usage-log.jsonl"))?);
    let found = &cache.found;

    let mut calendar = Calendar::default();
    let mut tally = Tally::default();
    for request in found.requests.values().filter(|request| request.tokens > 0) {
        let Request { time, model, tokens, output } = request.clone();
        tally.add(ModelDay { source: None, date: calendar.day(time), model, tokens, output, requests: 1 });
    }
    read_results(results, &found.sessions, &mut tally)?;

    let mut started = HashMap::<NaiveDate, u64>::new();
    for time in found.sessions.values() {
        *started.entry(calendar.day(*time)).or_default() += 1;
    }
    let mut store = Store::load(data)?;
    store.merge(tally);
    for (date, count) in started {
        let saved = store.sessions.entry(date).or_default();
        *saved = count.max(*saved);
    }
    store.save(data)?;
    cache.save(Utc::now().timestamp())?;
    Ok(format!("{} model-days, {:.2}B tokens", store.days.len(), store.tokens() as f64 / 1e9))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Reads the logs in `root` the way `run` does.
    fn update(cache: &mut Cache, root: &Path) -> usize {
        let jobs = plan(root, &root.join("none"), &cache.read).unwrap();
        read_all(&jobs, cache).unwrap();
        jobs.len()
    }

    #[test]
    fn only_what_was_added_is_read_and_nothing_is_lost() {
        let root = env::temp_dir().join(format!("github-readme-cache-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let mut log = fs::File::create(root.join("a.jsonl")).unwrap();
        let line = |id: u32| {
            format!(
                r#"{{"type":"assistant","timestamp":"2026-12-10T12:00:00Z","sessionId":"s","message":{{"id":"{id}","model":"m","usage":{{"output_tokens":{id}}}}}}}"#
            ) + "\n"
        };
        let mut cache = Cache::default();
        write!(log, "{}{}", line(1), line(2)).unwrap();
        assert_eq!((update(&mut cache, &root), cache.found.requests.len()), (1, 2));
        assert_eq!(update(&mut cache, &root), 0);
        // Half of a line is read again once the other half is there.
        let third = line(3);
        let (half, rest) = third.split_at(60);
        write!(log, "{half}").unwrap();
        assert_eq!((update(&mut cache, &root), cache.found.requests.len()), (1, 2));
        write!(log, "{rest}{}", line(4)).unwrap();
        assert_eq!((update(&mut cache, &root), cache.found.requests.len()), (1, 4));

        let mut whole = Cache::default();
        update(&mut whole, &root);
        assert_eq!((&cache.found, &cache.read), (&whole.found, &whole.read));
        fs::remove_dir_all(root).unwrap();
    }

    fn request(day: u32, tokens: u64) -> Request {
        Request { time: i64::from(day) * 86_400, model: "m".into(), tokens, output: 0 }
    }

    #[test]
    fn a_repeated_request_counts_once() {
        let mut first = Found::default();
        first.add("a".into(), Some("s".into()), request(11, 5));
        let mut second = Found::default();
        second.add("a".into(), Some("s".into()), request(10, 3));
        let found = first.join(second);
        assert_eq!((found.requests.len(), found.requests["a"].tokens), (1, 5));
        assert_eq!(found.requests["a"].time, found.sessions["s"]);
    }

    #[test]
    fn both_usage_spellings_are_understood() {
        let total = |json| serde_json::from_str::<Usage>(json).unwrap().total();
        assert_eq!(total(r#"{"prompt_tokens":100,"completion_tokens":10,"prompt_cache_hit_tokens":60}"#), 110);
        assert_eq!(total(r#"{"input_tokens":5,"cache_read_input_tokens":20,"output_tokens":3}"#), 28);
    }
}
