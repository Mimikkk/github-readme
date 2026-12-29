# Sets up the daily collection on a Windows computer: ./install.ps1 -Machine laptop
# The name ends up in a public file name, so use an alias, different on every computer.
param([Parameter(Mandatory)][ValidatePattern('^[a-z0-9-]+$')][string]$Machine)

$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

cargo install --path . --locked
if ($LASTEXITCODE) { throw 'cargo install failed' }
if (-not (Test-Path local.json)) { "{ `"machine`": `"$Machine`" }" | Set-Content local.json }

$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$HOME\.cargo" }
$program = "$cargoHome\bin\github-readme.exe"
$action = New-ScheduledTaskAction -Execute 'conhost.exe' -Argument "--headless `"$program`" sync" -WorkingDirectory $PSScriptRoot
$trigger = New-ScheduledTaskTrigger -Daily -At 21:00
$settings = New-ScheduledTaskSettingsSet -StartWhenAvailable -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit (New-TimeSpan -Minutes 10)
Register-ScheduledTask -TaskName 'github-readme AI usage' -Action $action -Trigger $trigger -Settings $settings -Description 'Collects AI token usage for the GitHub profile card' -Force | Out-Null

& $program sync
if ($LASTEXITCODE) { throw 'The first sync failed, see out/sync.log' }
Get-Content out/sync.log
