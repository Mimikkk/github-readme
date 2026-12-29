//! Finds the few interesting lines in gigabytes of JSON lines.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use memchr::{memchr, memmem, memrchr};

/// Blocks fit in the L2 cache, so the search never waits for memory.
const BLOCK: usize = 512 << 10;

/// Calls `visit` with every line that starts inside `range` and contains `needle`. Returns where the last whole line it
/// has read ends, unless none ended.
pub fn lines_with(
    path: &Path,
    range: Range<u64>,
    needle: &memmem::Finder,
    buffer: &mut Vec<u8>,
    mut visit: impl FnMut(&[u8]),
) -> io::Result<Option<u64>> {
    let mut file = File::open(path)?;
    // The byte before the range tells whether the range begins with a new line.
    let mut offset = range.start.saturating_sub(1);
    file.seek(SeekFrom::Start(offset))?;
    let mut skipping = range.start > 0;
    let mut kept = 0;
    let mut end = None;
    while offset < range.end {
        if buffer.len() < kept + BLOCK {
            buffer.resize(kept + BLOCK, 0);
        }
        let read = file.read(&mut buffer[kept..kept + BLOCK])?;
        let filled = kept + read;
        // Whole lines only; the last line of a file may lack its newline.
        let whole = match memrchr(b'\n', &buffer[kept..filled]) {
            Some(newline) => kept + newline + 1,
            None if read == 0 => filled,
            None => {
                kept = filled;
                continue;
            }
        };
        let mut start = 0;
        if skipping {
            start = memchr(b'\n', &buffer[..whole]).map_or(whole, |newline| newline + 1);
            skipping = false;
        }
        while let Some(hit) = needle.find(&buffer[start..whole]) {
            let hit = start + hit;
            let from = memrchr(b'\n', &buffer[start..hit]).map_or(start, |newline| start + newline + 1);
            let to = memchr(b'\n', &buffer[hit..whole]).map_or(whole, |newline| hit + newline + 1);
            if offset + from as u64 >= range.end {
                return Ok(Some(offset + from as u64));
            }
            visit(&buffer[from..to]);
            start = to;
        }
        if read == 0 {
            break;
        }
        buffer.copy_within(whole..filled, 0);
        kept = filled - whole;
        offset += whole as u64;
        end = Some(offset);
    }
    Ok(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_is_visited_once_however_the_file_is_split() {
        let long = "x".repeat(BLOCK * 2);
        let text = format!("a KEY\nb\n\nc KEY KEY\n{long} KEY\nd\nKEY {long}\ne KEY");
        let path = std::env::temp_dir().join(format!("github-readme-scan-{}", std::process::id()));
        std::fs::write(&path, &text).unwrap();
        let expected: Vec<_> = text.split_inclusive('\n').filter(|line| line.contains("KEY")).collect();
        let size = text.len() as u64;
        for step in [1 << 30, BLOCK as u64, 300_007].into_iter().chain((1..30).map(|n| size / 2 + n)) {
            let mut found = Vec::new();
            for start in (0..size).step_by(step as usize) {
                let range = start..(start + step).min(size);
                let visit = |line: &[u8]| found.push(String::from_utf8(line.to_vec()).unwrap());
                lines_with(&path, range, &memmem::Finder::new("KEY"), &mut Vec::new(), visit).unwrap();
            }
            assert!(found == expected, "split every {step} bytes");
        }
        // Ranges around the first lines, where every byte matters.
        for cut in 1..25 {
            let mut count = 0;
            for range in [0..cut, cut..size] {
                lines_with(&path, range, &memmem::Finder::new("KEY"), &mut Vec::new(), |_| count += 1).unwrap();
            }
            assert_eq!(count, expected.len(), "cut at {cut}");
        }
        std::fs::remove_file(path).unwrap();
    }
}
