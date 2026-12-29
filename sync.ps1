# Daily job: collect local AI usage and push it, which redraws the card. Log: out/sync.log
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location $PSScriptRoot
New-Item -ItemType Directory -Force out | Out-Null
Start-Transcript -Path out/sync.log | Out-Null
try {
  node src/collect.ts
  if (git status --porcelain data/ai.json) { git commit -m 'Update AI usage' -- data/ai.json }
  git pull --rebase --autostash origin main
  git push origin HEAD:main
} finally {
  Stop-Transcript | Out-Null
}
