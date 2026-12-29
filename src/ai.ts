import { existsSync, readFileSync } from "node:fs";

export interface ModelDay { date: string; model: string; tokens: number; output: number; requests: number }
export interface AiData { days: ModelDay[]; sessions: Record<string, number> }

export interface Day {
  date: string;
  key: string;
  totalTokens: number;
}

export interface AiStats {
  firstDate: string;
  totalTokens: number;
  outputTokens: number;
  requests: number;
  sessionCount: number;
  activeDays: number;
  longestStreakDays: number;
  days: Day[];
}

export function loadAi(path: string): AiStats | null {
  if (!existsSync(path)) return null;
  const { days, sessions }: AiData = JSON.parse(readFileSync(path, "utf8"));
  if (!days.length) return null;
  const dates = [...new Set(days.map((d) => d.date))].sort();
  let longest = 0;
  let current = 0;
  dates.forEach((date, i) => {
    current = i && Date.parse(date) - Date.parse(dates[i - 1]) === 86_400_000 ? current + 1 : 1;
    longest = Math.max(longest, current);
  });
  const sum = (field: "tokens" | "output" | "requests") => days.reduce((total, d) => total + d[field], 0);
  return {
    firstDate: dates[0],
    totalTokens: sum("tokens"),
    outputTokens: sum("output"),
    requests: sum("requests"),
    sessionCount: Object.values(sessions).reduce((a, b) => a + b, 0),
    activeDays: dates.length,
    longestStreakDays: longest,
    days: days.map((d) => ({ date: d.date, key: d.model, totalTokens: d.tokens })),
  };
}
