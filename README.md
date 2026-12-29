# github-readme

The stats card on [my profile](https://github.com/Mimikkk), in a light and a dark version. GitHub Actions redraws it
every day and publishes the images to the `generated` branch.

Based on [igorovh/github-readme](https://github.com/igorovh/github-readme). The main change: AI usage comes from local
Claude Code transcripts and usage exports instead of tokenmaxxing.sh.

## AI usage

```sh
npm run collect            # Claude Code: merges ~/.claude/projects into data/ai.json
npm run import -- *.csv    # DeepSeek and Cursor: merges usage exports into data/ai.json
```

`data/ai.json` holds only dates, model names and counts (tokens, requests, sessions). Pushing it redraws the card.
`sync.ps1` collects and pushes; a Windows scheduled task runs it every day. Claude Code deletes old transcripts, so days
already in the file are kept.

Neither DeepSeek nor Cursor has a usage API for personal accounts, so their exports are downloaded by hand:

- **DeepSeek:** platform.deepseek.com/usage → Export, then import the `amount-….csv` from the ZIP.
- **Cursor (Grok Build):** grok.com/dashboard/usage → Usage events → Export CSV, at most 31 days at a time.

Importing the same period again changes nothing. Tokens include cache reads and writes.

## GitHub stats

Needs an `ACCESS_TOKEN` repository secret. With `"includePrivate": false` in `config.json`, a classic token without any
scopes is enough.

## License

[GPL-3.0](LICENSE), like the original.
