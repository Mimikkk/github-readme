# github-readme

The stats card on [my profile](https://github.com/Mimikkk), in a light and a dark version, written in Rust. It shows the
languages of my public repositories and how many tokens my AI agents use.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/Mimikkk/github-readme/generated/profile-dark.svg">
  <img alt="The card" src="https://raw.githubusercontent.com/Mimikkk/github-readme/generated/profile.svg" width="100%">
</picture>

## How it works

1. Every computer runs `github-readme sync` once a day. It reads the local agent logs, merges them into its own
   `data/<machine>.json` and pushes that file.
2. GitHub Actions adds the files up, draws the card and publishes it to the `generated` branch. This also happens every
   night, and needs no secrets.

The data files hold only dates, model names and counts: no prompts, paths or project names. Agents delete old logs, so a
day that is already saved never shrinks.

`collect.cache` remembers how far every log has been read, so a run reads only what is new. It stays on the computer, and
deleting it is safe: the next run reads everything again.

| Source | Read from |
| --- | --- |
| Claude Code | `~/.claude/projects` |
| dsh (DeepSeek) | `~/.dsh/sessions` |
| `claude -p --output-format json` results | folders listed in `local.json` |
| Scripts that call a model API | `~/.claude/usage-log.jsonl` |
| DeepSeek and Cursor exports | `github-readme import FILE...` |

Tokens include cache reads and writes. Agents started by an orchestrator such as Orca keep their own logs, so they count.

A script takes part by appending one line per response, with `usage` copied from the response:

```json
{"timestamp": "2026-12-29T22:00:00Z", "id": "response id", "model": "deepseek-flash", "usage": {"input_tokens": 5, "output_tokens": 3}}
```

## Add a computer

On Windows, with [Rust](https://rustup.rs) and git installed:

```powershell
git clone https://github.com/Mimikkk/github-readme
cd github-readme
./install.ps1 -Machine laptop
```

This builds the program, sets up the daily task and runs it once. Elsewhere, create `local.json` with
`{ "machine": "laptop" }`, run `cargo run --release -- sync`, and add it to cron.

An export covers the whole account, so import it on one computer only.

## Credits

The design comes from [igorovh/github-readme](https://github.com/igorovh/github-readme). Licensed under
[GPL-3.0](LICENSE), like the original.
