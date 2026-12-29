// Merges usage exports into data/ai.json: npm run import -- file.csv …
// Accepts the DeepSeek platform "amount" CSV and the Cursor (Grok Build) usage events CSV.
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { type AiData, dayId, type ModelDay, sortDays } from "./ai.ts";

const target = join(import.meta.dirname, "..", "data", "ai.json");

function parseCsv(text: string): Record<string, string>[] {
  const rows = text.replace(/^\uFEFF/, "").trim().split(/\r?\n/).map((line) =>
    [...line.matchAll(/(?:^|,)(?:"((?:[^"]|"")*)"|([^,]*))/g)].map((m) => (m[1] ?? m[2] ?? "").replaceAll('""', '"')),
  );
  const header = rows.shift() ?? [];
  return rows.map((row) => Object.fromEntries(header.map((name, i) => [name, row[i] ?? ""])));
}

const imported = new Map<string, ModelDay>();
function add(day: ModelDay) {
  const id = dayId(day);
  const sum = imported.get(id);
  if (!sum) return void imported.set(id, { ...day });
  sum.tokens += day.tokens;
  sum.output += day.output;
  sum.requests += day.requests;
}

const seen = new Set<string>();
for (const file of process.argv.slice(2)) {
  for (const row of parseCsv(readFileSync(file, "utf8"))) {
    if (row["Billing Item ID"]) {
      // Overlapping exports repeat events, so each one counts once.
      if (seen.has(row["Billing Item ID"])) continue;
      seen.add(row["Billing Item ID"]);
      const usage: Record<string, string> = JSON.parse(row.Usage || "{}");
      const tokens = Object.entries(usage).reduce((sum, [name, n]) => sum + (name.endsWith("-tokens") ? Number(n) : 0), 0);
      if (!tokens) continue;
      const model = row.Model.toLowerCase() === "auto" || !row.Model ? "cursor-auto" : row.Model;
      const date = new Date(row["Event Time"]).toLocaleDateString("sv-SE");
      add({ source: "cursor", date, model, tokens, output: Number(usage["completion-text-tokens"] ?? 0), requests: 1 });
    } else if (row.start_time_iso && row.type) {
      const amount = Number(row.amount);
      const isTokens = row.type.endsWith("_tokens");
      if (!isTokens && row.type !== "request_count") continue;
      add({
        date: row.start_time_iso.slice(0, 10),
        model: row.model,
        tokens: isTokens ? amount : 0,
        output: row.type === "output_tokens" ? amount : 0,
        requests: isTokens ? 0 : amount,
      });
    } else throw new Error(`${file}: unknown export format`);
  }
}

// The DeepSeek export also covers requests made through Claude Code, and a day can be exported twice,
// so the larger total wins instead of adding up.
const data: AiData = JSON.parse(readFileSync(target, "utf8"));
const days = new Map(data.days.map((d) => [dayId(d), d]));
for (const [id, day] of imported) if (day.tokens > (days.get(id)?.tokens ?? 0)) days.set(id, day);
data.days = sortDays(days.values());
writeFileSync(target, `${JSON.stringify(data, null, 1)}\n`);

const total = [...imported.values()].reduce((sum, d) => sum + d.tokens, 0);
console.log(`${imported.size} model-days, ${total} tokens imported, ${seen.size} Cursor events`);
