// Reads local Claude Code transcripts, dsh sessions, worker results and script logs, and merges daily totals into data/ai.json.
// Only dates, model names and counts are written: no prompts, paths or project names.
import { createReadStream, existsSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";

import { type AiData, dayId, type ModelDay, sortDays } from "./ai.ts";
import { readDsh } from "./dsh.ts";

const claudeDir = process.env.CLAUDE_CONFIG_DIR ?? join(homedir(), ".claude");
const root = join(claudeDir, "projects");
const target = process.env.AI_DATA ?? join(import.meta.dirname, "..", "data", "ai.json");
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

for (const { id, sessionId, time, model, tokens, output } of readDsh(process.env.DSH_HOME ?? join(homedir(), ".dsh"))) {
  const date = localDay(new Date(time).toISOString());
  // DeepSeek bills versioned names such as deepseek-v4-flash as deepseek-flash, and its exports use that name.
  requests.set(`dsh|${id}`, { date, model: model.replace(/^deepseek-v[\d.]+-/, "deepseek-"), tokens, output });
  const start = sessionStart.get(sessionId);
  if (!start || date < start) sessionStart.set(sessionId, date);
}

// Scripts that call a model API directly append {"timestamp", "id", "model", "usage"} lines to this log.
const scriptLog = join(claudeDir, "usage-log.jsonl");
if (existsSync(scriptLog)) {
  for (const line of readFileSync(scriptLog, "utf8").split("\n")) {
    if (!line.trim()) continue;
    let entry;
    try {
      entry = JSON.parse(line);
    } catch {
      console.warn("Skipped a broken line in usage-log.jsonl");
      continue;
    }
    const { timestamp, id, model, usage } = entry;
    if (!timestamp || !id || !model || !usage) {
      console.warn("Skipped a line without timestamp, id, model or usage in usage-log.jsonl");
      continue;
    }
    // OpenAI-style prompt_tokens already include the cached part; Anthropic-style input_tokens do not.
    const output = usage.output_tokens ?? usage.completion_tokens ?? 0;
    const input =
      usage.prompt_tokens ??
      (usage.input_tokens ?? 0) + (usage.cache_read_input_tokens ?? 0) + (usage.cache_creation_input_tokens ?? 0);
    requests.set(`log|${id}`, { date: localDay(timestamp), model, tokens: input + output, output });
  }
}

const days = new Map<string, ModelDay>();
for (const { date, model, tokens, output } of requests.values()) {
  const id = dayId({ date, model, tokens, output, requests: 1 });
  const day = days.get(id) ?? { date, model, tokens: 0, output: 0, requests: 0 };
  day.tokens += tokens;
  day.output += output;
  day.requests++;
  days.set(id, day);
}

// Results of `claude -p --output-format json`, for workers that ran without saving a transcript.
const sourcesFile = join(import.meta.dirname, "..", "sources.local.json");
const resultDirs: string[] =
  process.env.RESULT_DIRS?.split(";") ?? (existsSync(sourcesFile) ? JSON.parse(readFileSync(sourcesFile, "utf8")).results : []);
interface ModelUsage { canonicalModel?: string; inputTokens: number; outputTokens: number; cacheReadInputTokens: number; cacheCreationInputTokens: number }
const seenResults = new Set<string>();
for (const dir of resultDirs.filter((d) => existsSync(d))) {
  for (const file of readdirSync(dir, { recursive: true, encoding: "utf8" })) {
    if (!file.endsWith(".json")) continue;
    let result;
    try {
      result = JSON.parse(readFileSync(join(dir, file), "utf8"));
    } catch {
      continue; // still being written, or not JSON
    }
    if (Array.isArray(result)) result = result.at(-1);
    // Sessions with a transcript are already counted above.
    if (!result?.modelUsage || !result.session_id || sessionStart.has(result.session_id) || seenResults.has(result.session_id)) continue;
    seenResults.add(result.session_id);
    const date = localDay(statSync(join(dir, file)).mtime.toISOString());
    for (const [name, u] of Object.entries<ModelUsage>(result.modelUsage)) {
      const model = u.canonicalModel ?? name.replace(/\[.*\]$/, "");
      const id = dayId({ date, model, tokens: 0, output: 0, requests: 0 });
      const day = days.get(id) ?? { date, model, tokens: 0, output: 0, requests: 0 };
      day.tokens += u.inputTokens + u.outputTokens + u.cacheReadInputTokens + u.cacheCreationInputTokens;
      day.output += u.outputTokens;
      day.requests++; // the result does not say how many requests each model got
      days.set(id, day);
    }
  }
}

const sessions: Record<string, number> = {};
for (const date of sessionStart.values()) sessions[date] = (sessions[date] ?? 0) + 1;

// Claude Code deletes old transcripts, so a day already saved never shrinks.
const saved: AiData = existsSync(target) ? JSON.parse(readFileSync(target, "utf8")) : { days: [], sessions: {} };
for (const old of saved.days) {
  const id = dayId(old);
  if (old.tokens > (days.get(id)?.tokens ?? 0)) days.set(id, old);
}
for (const [date, n] of Object.entries(saved.sessions)) sessions[date] = Math.max(n, sessions[date] ?? 0);

const data: AiData = {
  days: sortDays(days.values()).filter((d) => d.tokens > 0),
  sessions: Object.fromEntries(Object.entries(sessions).sort()),
};
writeFileSync(target, `${JSON.stringify(data, null, 1)}\n`);
console.log(`${data.days.length} model-days, ${(data.days.reduce((s, d) => s + d.tokens, 0) / 1e9).toFixed(2)}B tokens`);
