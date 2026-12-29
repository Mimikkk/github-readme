// Reads usage from dsh, the DeepSeek agent, which keeps each session as appended zstd frames of JSON lines.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { zstdDecompressSync } from "node:zlib";

export interface DshResponse {
  id: string;
  sessionId: string;
  time: number;
  model: string;
  tokens: number;
  output: number;
}

const MAGIC = Buffer.from([0x28, 0xb5, 0x2f, 0xfd]);

// Node decompresses only the first frame of a file, so the frames are split by their magic number. The same bytes can
// occur inside a frame; then decompression fails and the piece is extended to the next match.
function decompressFrames(data: Buffer): string {
  const starts: number[] = [];
  for (let i = data.indexOf(MAGIC); i >= 0; i = data.indexOf(MAGIC, i + 1)) starts.push(i);
  const parts: Buffer[] = [];
  let first = 0;
  for (let next = 1; next <= starts.length; next++) {
    try {
      parts.push(zstdDecompressSync(data.subarray(starts[first], starts[next] ?? data.length)));
      first = next;
    } catch {
      // Incomplete: either the magic was a coincidence, or the last frame is still being written.
    }
  }
  return Buffer.concat(parts).toString("utf8");
}

export function* readDsh(home: string): Generator<DshResponse> {
  const root = join(home, "sessions");
  if (!existsSync(root)) return;
  for (const file of readdirSync(root, { recursive: true, encoding: "utf8" })) {
    if (!file.endsWith(".jsonl.zstd")) continue;
    const sessionId = file.split(/[\\/]/).at(-2) ?? file;
    for (const line of decompressFrames(readFileSync(join(root, file))).split("\n")) {
      if (!line.includes('"totalTokens"')) continue;
      let entry;
      try {
        entry = JSON.parse(line);
      } catch {
        continue;
      }
      const usage = entry.data?.usage;
      if (!usage || !["assistant/message", "compaction/summary"].includes(entry.type)) continue;
      yield {
        id: entry.data.message?.id ?? `${sessionId}|${entry.seq}`,
        sessionId,
        time: entry.time,
        model: entry.data.message?.source?.model ?? "deepseek-flash",
        tokens: usage.totalTokens,
        output: usage.outputTokens,
      };
    }
  }
}
