# Hands over to tools/install.mjs (needs node >= 20 on PATH); all the logic lives there.
if (-not (Get-Command node -ErrorAction SilentlyContinue)) {
  Write-Error 'herdr-kit: node >= 20 is required and was not found on PATH. Install it from https://nodejs.org, then re-run.'
  exit 1
}
& node (Join-Path $PSScriptRoot 'tools/install.mjs') @args
exit $LASTEXITCODE
