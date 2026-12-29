# github-readme

The stats card on [my profile](https://github.com/Mimikkk), in a light and a dark version. GitHub Actions redraws it
every day and publishes the images to the `generated` branch.

Based on [igorovh/github-readme](https://github.com/igorovh/github-readme). The main change: AI usage comes from local
Claude Code transcripts instead of tokenmaxxing.sh.

## AI usage

```sh
npm run collect   # merges ~/.claude/projects into data/ai.json
```

Commit and push `data/ai.json` to redraw the card. The file holds only dates, model names and counts (tokens, requests,
sessions). Claude Code deletes old transcripts, so days already in the file are kept.

Tokens include cache reads and writes. DeepSeek and local models count when they run through Claude Code.
Cursor is not included.

## GitHub stats

Needs an `ACCESS_TOKEN` repository secret. With `"includePrivate": false` in `config.json`, a classic token without any
scopes is enough.

## License

[GPL-3.0](LICENSE), like the original.
