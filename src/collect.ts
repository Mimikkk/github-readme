// Reads local Claude Code transcripts and merges daily totals into data/ai.json.
// Only dates, model names and counts are written: no prompts, paths or project names.
import { createReadStream, existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";

import type { AiData, ModelDay } from "./ai.ts";

const root = join(process.env.CLAUDE_CONFIG_DIR ?? join(homedir(), ".claude"), "projects");
const target = join(import.meta.dirname, "..", "data", "ai.json");
const localDay = (iso: string) => new Date(iso).toLocaleDateString("sv-SE");

interface Request { date: string; model: string; tokens: number; output: number }
const requests = new Map<string, Request>();
const sessionStart = new Map<string, string>();

for (const file of readdirSync(root, { recursive: true, encoding: "utf8" })) {
  if (!file.endsWith(".jsonl")) continue;
  // Streamed, because a single transcript can exceed the longest string Node allows.
  for await (const line of createInterface({ input: createReadStream(join(root, file)), crlfDelay: Infinity })) {
    if (!line.includes('"usage"')) continue;
    let entry;
    try {
      entry = JSON.parse(line);
    } catch {
      continue; // a line still being written
    }
    const usage = entry.message?.usage;
    if (entry.type !== "assistant" || !usage || entry.message.model === "<synthetic>") continue;
    const date = localDay(entry.timestamp);
    const tokens =
      (usage.input_tokens ?? 0) + (usage.output_tokens ?? 0) +
      (usage.cache_read_input_tokens ?? 0) + (usage.cache_creation_input_tokens ?? 0);
    // One response spans several lines, and resumed sessions copy old ones: count each request once.
    const id = `${entry.message.id}|${entry.requestId ?? ""}`;
    const seen = requests.get(id);
    if (!seen || tokens > seen.tokens) {
      requests.set(id, { date: seen && seen.date < date ? seen.date : date, model: entry.message.model, tokens, output: usage.output_tokens ?? 0 });
    }
    const start = sessionStart.get(entry.sessionId);
    if (!start || date < start) sessionStart.set(entry.sessionId, date);
  }
}

const days = new Map<string, ModelDay>();
for (const { date, model, tokens, output } of requests.values()) {
  const id = `${date}|${model}`;
  const day = days.get(id) ?? { date, model, tokens: 0, output: 0, requests: 0 };
  day.tokens += tokens;
  day.output += output;
  day.requests++;
  days.set(id, day);
}
const sessions: Record<string, number> = {};
for (const date of sessionStart.values()) sessions[date] = (sessions[date] ?? 0) + 1;

// Claude Code deletes old transcripts, so a day already saved never shrinks.
const saved: AiData = existsSync(target) ? JSON.parse(readFileSync(target, "utf8")) : { days: [], sessions: {} };
for (const old of saved.days) {
  const id = `${old.date}|${old.model}`;
  if (old.tokens > (days.get(id)?.tokens ?? 0)) days.set(id, old);
}
for (const [date, n] of Object.entries(saved.sessions)) sessions[date] = Math.max(n, sessions[date] ?? 0);

const data: AiData = {
  days: [...days.values()].filter((d) => d.tokens > 0).sort((a, b) => a.date.localeCompare(b.date) || a.model.localeCompare(b.model)),
  sessions: Object.fromEntries(Object.entries(sessions).sort()),
};
writeFileSync(target, `${JSON.stringify(data, null, 1)}\n`);
console.log(`${data.days.length} model-days, ${(data.days.reduce((s, d) => s + d.tokens, 0) / 1e9).toFixed(2)}B tokens`);
