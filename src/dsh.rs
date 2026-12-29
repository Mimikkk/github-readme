//! dsh, the DeepSeek agent, keeps each session as appended zstd frames of JSON lines.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use anyhow::Result;
use chrono::DateTime;
use memchr::memmem;
use serde::Deserialize;

use crate::collect::{Found, Request};
use crate::store::local_day;

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: String,
    seq: u64,
    time: i64,
    data: Data,
}

#[derive(Deserialize)]
struct Data {
    message: Option<Message>,
    usage: Usage,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    source: Option<MessageSource>,
}

#[derive(Deserialize)]
struct MessageSource {
    model: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Usage {
    total_tokens: u64,
    output_tokens: u64,
}

/// DeepSeek bills versioned names such as `deepseek-v4-flash` as `deepseek-flash`, and its exports use that name.
fn billed_name(model: &str) -> String {
    match model.strip_prefix("deepseek-v").and_then(|rest| rest.split_once('-')) {
        Some((version, name)) if version.chars().all(|c| c.is_ascii_digit() || c == '.') => format!("deepseek-{name}"),
        _ => model.to_owned(),
    }
}

pub fn read(path: &Path) -> Result<Found> {
    let session = path.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned();
    let mut found = Found::default();
    let mut reader = BufReader::new(zstd::Decoder::new(File::open(path)?)?);
    let tokens = memmem::Finder::new(b"\"totalTokens\"");
    let mut line = Vec::new();
    // An error means that the last frame is still being written; everything before it has been read.
    while reader.read_until(b'\n', &mut line).is_ok_and(|size| size > 0) {
        if tokens.find(&line).is_some()
            && let Ok(entry) = serde_json::from_slice::<Line>(&line)
            && matches!(entry.kind.as_str(), "assistant/message" | "compaction/summary")
            && let Some(time) = DateTime::from_timestamp_millis(entry.time)
        {
            let (id, source) = entry.data.message.map_or((None, None), |message| (message.id, message.source));
            let model = source.and_then(|source| source.model).unwrap_or_else(|| "deepseek-flash".to_owned());
            let request = Request {
                date: local_day(time),
                model: billed_name(&model),
                tokens: entry.data.usage.total_tokens,
                output: entry.data.usage.output_tokens,
            };
            let id = id.unwrap_or_else(|| format!("{session}|{}", entry.seq));
            found.add(format!("dsh|{id}"), Some(session.clone()), request);
        }
        line.clear();
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::billed_name;

    #[test]
    fn versions_are_dropped_from_model_names() {
        assert_eq!(billed_name("deepseek-v4.1-flash"), "deepseek-flash");
        assert_eq!(billed_name("deepseek-flash"), "deepseek-flash");
        assert_eq!(billed_name("deepseek-vision-pro"), "deepseek-vision-pro");
    }
}
