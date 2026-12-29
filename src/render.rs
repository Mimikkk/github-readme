//! Draws the card. The background stays transparent, so it sits on GitHub's own page color in both themes.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{Datelike, Days, NaiveDate};

use crate::config::Config;
use crate::github::Profile;
use crate::store::{ModelDay, Store};

pub struct Theme {
    ink: &'static str,
    muted: &'static str,
    line: &'static str,
    seed: &'static str,
    heat: [&'static str; 4],
}

pub const LIGHT: Theme = Theme {
    ink: "#2B2A26",
    muted: "#7A776E",
    line: "#E7E3D9",
    seed: "#E6E2D7",
    heat: ["#F4D3D9", "#EEB3BE", "#E8919F", "#DD6F86"],
};
pub const DARK: Theme = Theme {
    ink: "#EDEBE4",
    muted: "#9AA19A",
    line: "#262C27",
    seed: "#262C27",
    heat: ["#4A2A33", "#7A3E4E", "#B85A70", "#E8919F"],
};

const ROSE: &str = "#E8919F";
const SKY: &str = "#8DB8DD";
const BUTTER: &str = "#F1C75F";
const LILAC: &str = "#AE9BDB";
const CORAL: &str = "#EE9C7F";
const SAGE: &str = "#9CC08F";
const BLUSH: &str = "#E3AFCB";
const LANGUAGE_COLORS: [&str; 7] = [ROSE, SKY, BUTTER, LILAC, CORAL, SAGE, BLUSH];
const MODEL_COLORS: [&str; 5] = [CORAL, ROSE, SAGE, SKY, LILAC];

const WIDTH: i32 = 840;
const LEFT: i32 = 20;
const RIGHT: i32 = WIDTH - 20;
const SECTION_GAP: i32 = 44;

const STYLE: &str = r#"svg{font-size:12px}
text{font-family:ui-sans-serif,-apple-system,BlinkMacSystemFont,"Segoe UI",Helvetica,Arial,sans-serif;fill:MUTED}
.serif{font-family:"Iowan Old Style","Palatino Linotype",Palatino,Georgia,ui-serif,serif;fill:INK}
.ink{fill:INK}
.mono{font-family:ui-monospace,"SF Mono",SFMono-Regular,Menlo,Consolas,monospace}
.eyebrow{font-size:11px;letter-spacing:1.4px;font-weight:600}
.up{animation:up 1.4s cubic-bezier(.2,.7,.2,1) both}
.pop{animation:pop .8s cubic-bezier(.3,1.6,.5,1) both}
.grow{animation:grow 1.8s cubic-bezier(.3,.8,.2,1) both}
@keyframes up{from{opacity:0;transform:translateY(8px)}}
@keyframes pop{from{transform:scale(0)}}
@keyframes grow{from{transform:scaleX(0)}}
@media (prefers-reduced-motion:reduce){*{animation:none!important}}"#;

struct Slice {
    name: String,
    share: f64,
    color: &'static str,
}

struct Section {
    height: i32,
    body: String,
}

fn round2(n: f64) -> f64 {
    (n * 100.0).round() / 100.0
}

/// 1234567 as "1,234,567".
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut text = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

fn compact(n: u64) -> String {
    let value = n as f64;
    match n {
        1_000_000_000.. => format!("{:.1}B", value / 1e9),
        100_000_000.. => format!("{:.0}M", value / 1e6),
        1_000_000.. => format!("{:.1}M", value / 1e6),
        _ => grouped(n),
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Starts late and slow enough to still be visible after the GitHub page has settled.
fn delay(ms: i32) -> String {
    format!("animation-delay:{}ms", (500.0 + f64::from(ms) * 1.4).round())
}

fn label(date: NaiveDate, format: &str) -> String {
    date.format(format).to_string().to_lowercase()
}

fn eyebrow(y: i32, text: &str, ms: i32) -> String {
    format!(r#"<text x="{LEFT}" y="{y}" class="eyebrow up" style="{}">{}</text>"#, delay(ms), text.to_uppercase())
}

fn stat(x: i32, y: i32, value: &str, label: &str, size: i32, ms: i32) -> String {
    format!(
        r#"<g class="up" style="{}"><text x="{x}" y="{y}" class="serif" font-size="{size}">{value}</text><text x="{x}" y="{}">{label}</text></g>"#,
        delay(ms),
        y + 20,
    )
}

fn stacked_bar(id: &str, y: i32, slices: &[Slice], ms: i32) -> String {
    let width = RIGHT - LEFT;
    let mut x = f64::from(LEFT);
    let mut segments = String::new();
    for Slice { share, color, .. } in slices.iter().filter(|slice| slice.share > 0.0) {
        let w = f64::from(width) * share;
        segments += &format!(
            r#"<rect x="{}" y="{y}" width="{}" height="6" fill="{color}"/>"#,
            round2(x),
            round2((w - 2.0).max(1.0)),
        );
        x += w;
    }
    format!(
        r##"<clipPath id="{id}"><rect x="{LEFT}" y="{y}" width="{width}" height="6" rx="3"/></clipPath>
<g clip-path="url(#{id})"><g class="grow" style="transform-origin:{LEFT}px 0;{}">{segments}</g></g>"##,
        delay(ms),
    )
}

/// Fills columns top to bottom, with the name on the left and the share right-aligned.
fn legend(slices: &[Slice], y: i32, columns: usize, ms: i32) -> String {
    let rows = slices.len().div_ceil(columns);
    let column_width = f64::from(RIGHT - LEFT) / columns as f64;
    let item = |(i, Slice { name, share, color }): (usize, &Slice)| {
        let column = i / rows;
        let start = f64::from(LEFT) + column as f64 * column_width;
        let left = start + if column > 0 { 14.0 } else { 0.0 };
        let right = start + column_width - if column < columns - 1 { 14.0 } else { 0.0 };
        let y = y + (i % rows) as i32 * 26;
        format!(
            r#"<g class="up" style="{}"><circle cx="{}" cy="{}" r="4" fill="{color}"/><text x="{}" y="{y}" class="ink" font-size="13">{}</text><text x="{}" y="{y}" class="mono" text-anchor="end">{:.1}%</text></g>"#,
            delay(ms + i as i32 * 50),
            round2(left + 4.0),
            y - 4,
            round2(left + 16.0),
            escape(name),
            round2(right),
            share * 100.0,
        )
    };
    slices.iter().enumerate().map(item).collect::<Vec<_>>().join("\n")
}

/// The largest shares in their colors, and the rest as "Other".
fn top_slices(shares: &[(String, f64)], count: usize, colors: &[&'static str], theme: &Theme) -> Vec<Slice> {
    let mut slices: Vec<_> = shares
        .iter()
        .take(count)
        .zip(colors)
        .map(|((name, share), color)| Slice { name: name.clone(), share: *share, color })
        .collect();
    let rest = 1.0 - slices.iter().map(|slice| slice.share).sum::<f64>();
    if rest > 0.0005 {
        slices.push(Slice { name: "Other".to_owned(), share: rest, color: theme.muted });
    }
    slices
}

/// Turns `**words**` into bold text.
fn bio_line(line: &str) -> String {
    let mut text = String::new();
    let line = escape(line);
    let mut rest = line.as_str();
    while let Some((before, bold, after)) = rest
        .split_once("**")
        .and_then(|(before, tail)| tail.split_once("**").map(|(bold, after)| (before, bold, after)))
    {
        text += &format!(r#"{before}<tspan class="ink" font-weight="600">{bold}</tspan>"#);
        rest = after;
    }
    text + rest
}

fn intro(config: &Config, profile: &Profile, theme: &Theme) -> Section {
    let bio = config.bio.iter().zip(0..).map(|(line, i)| {
        format!(
            r#"<text x="{LEFT}" y="{}" class="up" font-size="15" style="{}">{}</text>"#,
            124 + i * 24,
            delay(200 + i * 80),
            bio_line(line),
        )
    });
    let (radius, cy) = (60, 100);
    let cx = RIGHT - radius;
    let body = format!(
        r##"
<text x="{}" y="84" class="serif up" font-size="52" style="{}">{} <tspan fill="{ROSE}" font-style="italic">{}</tspan></text>
{}
<clipPath id="avatar"><circle cx="{cx}" cy="{cy}" r="{radius}"/></clipPath>
<g class="up" style="{}"><image href="{}" x="{}" y="{}" width="{size}" height="{size}" clip-path="url(#avatar)"/>
<circle cx="{cx}" cy="{cy}" r="{}" fill="none" stroke="{}"/></g>"##,
        LEFT - 2,
        delay(80),
        escape(&config.greeting),
        escape(&config.name),
        bio.collect::<Vec<_>>().join("\n"),
        delay(150),
        profile.avatar,
        cx - radius,
        cy - radius,
        f64::from(radius) - 0.5,
        theme.line,
        size = 2 * radius,
    );
    Section { height: (124 + config.bio.len() as i32 * 24 + 28).max(200), body }
}

fn languages(config: &Config, profile: &Profile, theme: &Theme, y: i32, ms: i32) -> Section {
    let slices = top_slices(&profile.languages, config.languages, &LANGUAGE_COLORS, theme);
    let body = [
        String::new(),
        eyebrow(y, "Languages", ms),
        stacked_bar("langs", y + 20, &slices, ms + 60),
        legend(&slices, y + 52, 4, ms + 110),
    ];
    Section { height: 100, body: body.join("\n") }
}

fn model_shares(usage: &[ModelDay], total: u64) -> Vec<(String, f64)> {
    let mut models = BTreeMap::<&str, u64>::new();
    for day in usage {
        *models.entry(&day.model).or_default() += day.tokens;
    }
    let mut shares: Vec<_> =
        models.into_iter().map(|(name, tokens)| (name.to_owned(), tokens as f64 / total as f64)).collect();
    shares.sort_by(|a, b| b.1.total_cmp(&a.1));
    shares
}

fn longest_streak(dates: &BTreeSet<NaiveDate>) -> u32 {
    let (mut longest, mut current, mut previous) = (0, 0, None);
    for date in dates {
        current = if date.pred_opt() == previous { current + 1 } else { 1 };
        longest = longest.max(current);
        previous = Some(*date);
    }
    longest
}

fn ai_usage(config: &Config, stores: &[Store], usage: &[ModelDay], theme: &Theme, y: i32, ms: i32) -> Section {
    let sessions = grouped(stores.iter().map(Store::session_count).sum());
    let sum = |field: fn(&ModelDay) -> u64| usage.iter().map(field).sum::<u64>();
    let total = sum(|day| day.tokens);
    let output = sum(|day| day.output);
    let dates: BTreeSet<_> = usage.iter().map(|day| day.date).collect();
    let since = dates.first().map(|date| label(*date, "%B %Y")).unwrap_or_default();
    let slices = top_slices(&model_shares(usage, total), config.models, &MODEL_COLORS, theme);
    let x = RIGHT - 392;
    let body = [
        String::new(),
        eyebrow(y, "AI usage", ms),
        format!(
            r#"<text x="{RIGHT}" y="{y}" text-anchor="end" font-size="10" class="up" style="{}">via claude code, deepseek and cursor</text>"#,
            delay(ms),
        ),
        format!(
            r#"<text x="{}" y="{}" class="serif up" font-size="64" style="{}">{}</text>"#,
            LEFT - 3,
            y + 70,
            delay(ms + 40),
            compact(total),
        ),
        format!(
            r#"<text x="{LEFT}" y="{}" class="up" font-size="14" style="{}">tokens across {sessions} sessions since {since}</text>"#,
            y + 100,
            delay(ms + 100),
        ),
        // Input is everything the models read, cache included.
        stat(x - 104, y + 52, &compact(total - output), "input tokens", 26, ms + 80),
        stat(x, y + 52, &compact(output), "output tokens", 26, ms + 120),
        stat(x + 104, y + 52, &grouped(dates.len() as u64), "active days", 26, ms + 160),
        stat(x + 208, y + 52, &format!("{}d", longest_streak(&dates)), "longest streak", 26, ms + 200),
        stat(x + 312, y + 52, &grouped(sum(|day| day.requests)), "requests", 26, ms + 240),
        stacked_bar("models", y + 120, &slices, ms + 180),
        legend(&slices, y + 152, 3, ms + 180),
    ];
    Section { height: 200, body: body.join("\n") }
}

fn busiest_weekday(days: &BTreeMap<NaiveDate, u64>) -> String {
    let mut totals = HashMap::<_, u64>::new();
    for (date, tokens) in days {
        *totals.entry(date.weekday()).or_default() += tokens;
    }
    totals
        .into_iter()
        .max_by_key(|(_, tokens)| *tokens)
        .map(|(day, _)| day.to_string().to_lowercase())
        .unwrap_or_default()
}

fn monday_of(date: NaiveDate) -> NaiveDate {
    date - Days::new(date.weekday().num_days_from_monday().into())
}

fn daily_tokens(usage: &[ModelDay], theme: &Theme, today: NaiveDate, y: i32, ms: i32) -> Section {
    let mut days = BTreeMap::<NaiveDate, u64>::new();
    for day in usage {
        *days.entry(day.date).or_default() += day.tokens;
    }
    let mut sorted: Vec<_> = days.values().copied().collect();
    sorted.sort_unstable();
    let quantile = |p: f64| sorted.get((p * sorted.len().saturating_sub(1) as f64) as usize).copied().unwrap_or(0);
    let thresholds = [0.25, 0.5, 0.75].map(quantile);

    // At least 20 weeks keep the grid wide while the history is short.
    let this_week = monday_of(today);
    let first = days.keys().next().map_or(this_week, |date| monday_of(*date));
    let start = first.clamp(this_week - Days::new(51 * 7), this_week - Days::new(19 * 7));
    let weeks = (this_week - start).num_weeks();

    let stats_x = RIGHT - 196;
    let (grid_x, grid_y) = (LEFT + 40, y + 38);
    // Columns stretch to fill the space up to the stats; rows keep a fixed pitch.
    let column_step = (f64::from(stats_x - 56 - grid_x) / weeks as f64).min(24.0);
    let row_step = 16;
    let radius = round2((column_step * 0.42).min(6.0));

    let mut cells = Vec::new();
    let mut months = String::new();
    let mut last_month = 0;
    for (date, i) in start.iter_days().take_while(|date| *date <= today).zip(0..) {
        let (column, row) = (i / 7, i % 7);
        let x = f64::from(grid_x) + f64::from(column) * column_step;
        if row == 0 && date.month() != last_month && date.day() <= 7 {
            last_month = date.month();
            months += &format!(
                r#"<text x="{}" y="{}" font-size="11">{}</text>"#,
                round2(x - 6.0),
                grid_y - 14,
                label(date, "%b"),
            );
        }
        let (r, fill) = match days.get(&date) {
            Some(tokens) => (radius, theme.heat[thresholds.iter().filter(|threshold| tokens > threshold).count()]),
            None => (round2(radius / 3.0), theme.seed),
        };
        let (cx, cy) = (round2(x), grid_y + row * row_step);
        cells.push(format!(
            r#"<circle cx="{cx}" cy="{cy}" r="{r}" fill="{fill}" class="pop" style="transform-origin:{cx}px {cy}px;{}"/>"#,
            delay(ms + 60 + column * 28 + row * 12),
        ));
    }
    let weekdays: String = [("mon", 0), ("wed", 2), ("fri", 4)]
        .map(|(day, row)| {
            format!(r#"<text x="{LEFT}" y="{}" font-size="11">{day}</text>"#, grid_y + row * row_step + 4)
        })
        .concat();

    let (peak_date, peak) =
        days.iter().max_by_key(|(_, tokens)| **tokens).map_or((today, 0), |(date, tokens)| (*date, *tokens));
    let mean = days.values().sum::<u64>() / days.len().max(1) as u64;
    let body = [
        String::new(),
        eyebrow(y, "Daily tokens", ms),
        format!(r#"<g class="up" style="{}">{months}{weekdays}</g>"#, delay(ms + 40)),
        cells.join("\n"),
        stat(stats_x, y + 46, &compact(peak), &format!("peak day, {}", label(peak_date, "%b %-d")), 24, ms + 260),
        stat(stats_x, y + 104, &compact(mean), "per active day", 24, ms + 340),
        stat(stats_x + 96, y + 46, &busiest_weekday(&days), "busiest day", 24, ms + 420),
        stat(stats_x + 96, y + 104, &compact(quantile(0.5)), "median day", 24, ms + 500),
    ];
    Section { height: 176, body: body.join("\n") }
}

pub fn card(config: &Config, profile: &Profile, stores: &[Store], theme: &Theme, today: NaiveDate) -> String {
    let usage: Vec<ModelDay> = stores.iter().flat_map(|store| store.days.iter().cloned()).collect();
    let Section { height: mut y, mut body } = intro(config, profile, theme);
    let mut ms = 300;
    let mut place = |section: &dyn Fn(i32, i32) -> Section| {
        body += &format!(
            "\n<line x1=\"{LEFT}\" y1=\"{0}\" x2=\"{RIGHT}\" y2=\"{0}\" stroke=\"{1}\" class=\"up\" style=\"{2}\"/>",
            f64::from(y) + 0.5,
            theme.line,
            delay(ms),
        );
        let section = section(y + SECTION_GAP, ms + 20);
        body += &section.body;
        y += SECTION_GAP + section.height;
        ms += 380;
    };
    place(&|y, ms| languages(config, profile, theme, y, ms));
    if !usage.is_empty() {
        place(&|y, ms| ai_usage(config, stores, &usage, theme, y, ms));
        place(&|y, ms| daily_tokens(&usage, theme, today, y, ms));
    }

    let height = y - 24;
    let title = format!("{}: languages{}", escape(&config.name), if usage.is_empty() { "" } else { " and AI usage" });
    let style = STYLE.replace("MUTED", theme.muted).replace("INK", theme.ink);
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{height}" viewBox="0 0 {WIDTH} {height}" role="img" aria-label="{title}">
<title>{title}</title>
<style>
{style}
</style>
{body}
</svg>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_shortened() {
        let shown = [999, 1_234_567, 81_300_000, 205_000_000, 14_230_000_000].map(compact);
        assert_eq!(shown, ["999", "1.2M", "81.3M", "205M", "14.2B"]);
        assert_eq!(grouped(1_072_515), "1,072,515");
    }

    #[test]
    fn double_asterisks_make_bold_text() {
        assert_eq!(bio_line("a **b** <c>"), r#"a <tspan class="ink" font-weight="600">b</tspan> &lt;c&gt;"#);
        assert_eq!(bio_line("2 ** 3"), "2 ** 3");
    }
}
