# installed by candi
# managed by candi; reinstalling or updating the integration overwrites this file.
# add custom hooks beside this file instead of editing it.
# CANDI_INTEGRATION_ID=qodercli
# CANDI_INTEGRATION_VERSION=4

param([string]$Action = "")

if ($Action -ne "session") { exit 0 }
if ($env:CANDI_ENV -ne "1") { exit 0 }
if ([string]::IsNullOrWhiteSpace($env:CANDI_PANE_ID)) { exit 0 }

# Read hook input as raw bytes so UTF-8 payloads decode correctly even when the
# console input code page is not UTF-8 (for example CP949 on Korean Windows).
$stdinReader = New-Object System.IO.StreamReader([Console]::OpenStandardInput(), [System.Text.Encoding]::UTF8)
$inputText = $stdinReader.ReadToEnd()
try {
    $payload = if ([string]::IsNullOrWhiteSpace($inputText)) { $null } else { $inputText | ConvertFrom-Json }
} catch {
    $payload = $null
}

if ($null -eq $payload -or [string]::IsNullOrWhiteSpace($payload.session_id)) { exit 0 }

$seq = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
$candi = if ([string]::IsNullOrWhiteSpace($env:CANDI_BIN_PATH)) { "candi" } else { $env:CANDI_BIN_PATH }
try {
    & $candi pane report-agent-session $env:CANDI_PANE_ID --source candi:qodercli --agent qodercli --agent-session-id $payload.session_id --seq $seq 2>$null | Out-Null
} catch {
}
