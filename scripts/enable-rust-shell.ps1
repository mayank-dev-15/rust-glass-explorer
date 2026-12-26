<#
.SYNOPSIS
    Safely opt in to using Rust-Glass Suite as the current user's Windows shell.

.DESCRIPTION
    Backs up the current HKCU:\Software\Microsoft\Windows NT\CurrentVersion\Winlogon
    Shell value to %APPDATA%\rust-glass-explorer\winlogon-shell-backup.json before
    writing a new per-user Shell value pointing to rust-glass-explorer.exe --shell.

    Supports -WhatIf and prompts for high-impact confirmation before modifying the registry.
    Try Desktop Shell mode on top of Explorer first (`rust-glass-explorer.exe --shell`).

    Emergency recovery:
        Ctrl+Alt+Del -> Task Manager -> Run new task -> explorer.exe

.PARAMETER ExePath
    Path to rust-glass-explorer.exe. Defaults to ..\target\release\rust-glass-explorer.exe.

.PARAMETER BackupPath
    Path to write the JSON backup of the existing HKCU Winlogon Shell value.
    Defaults to %APPDATA%\rust-glass-explorer\winlogon-shell-backup.json.

.EXAMPLE
    .\scripts\enable-rust-shell.ps1 -WhatIf

.EXAMPLE
    .\scripts\enable-rust-shell.ps1
#>
[CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'High')]
param(
    [string]$ExePath = (Join-Path $PSScriptRoot '..\target\release\rust-glass-explorer.exe'),
    [string]$BackupPath = (Join-Path $env:APPDATA 'rust-glass-explorer\winlogon-shell-backup.json')
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$hkcuKey = 'HKCU:\Software\Microsoft\Windows NT\CurrentVersion\Winlogon'
$hklmKey = 'HKLM:\Software\Microsoft\Windows NT\CurrentVersion\Winlogon'

if (-not (Test-Path -LiteralPath $ExePath -PathType Leaf)) {
    throw "Binary not found at '$ExePath'. Build it first with: cargo build --release"
}
$resolvedExe = (Resolve-Path -LiteralPath $ExePath).ProviderPath
$targetShell = "`"$resolvedExe`" --shell"

$wasSet = $false
$previousValue = $null
if (Test-Path -LiteralPath $hkcuKey) {
    $props = Get-ItemProperty -LiteralPath $hkcuKey -ErrorAction SilentlyContinue
    if ($null -ne $props -and $props.PSObject.Properties.Match('Shell').Count -gt 0) {
        $wasSet = $true
        $previousValue = [string]$props.Shell
    }
}

$hklmShell = $null
if (Test-Path -LiteralPath $hklmKey) {
    $hklmProps = Get-ItemProperty -LiteralPath $hklmKey -ErrorAction SilentlyContinue
    if ($null -ne $hklmProps -and $hklmProps.PSObject.Properties.Match('Shell').Count -gt 0) {
        $hklmShell = [string]$hklmProps.Shell
    }
}

Write-Host "Rust-Glass Suite - Safe Winlogon Shell Opt-In" -ForegroundColor Cyan
Write-Host "  Registry key : $hkcuKey (value: Shell)"
Write-Host "  Current HKCU : $(if ($wasSet) { $previousValue } else { '<unset; inherits HKLM>' })"
Write-Host "  Current HKLM : $(if ($null -ne $hklmShell) { $hklmShell } else { 'explorer.exe' })"
Write-Host "  New value    : $targetShell"
Write-Host "  Backup file  : $BackupPath"
Write-Host ""
Write-Host "Recovery runbook if the custom shell fails to start:" -ForegroundColor Yellow
Write-Host "  1. Press Ctrl+Alt+Del -> Task Manager -> Run new task -> explorer.exe"
Write-Host "  2. Run .\scripts\restore-windows-explorer.ps1"
Write-Host ""

$backupDir = Split-Path -Parent $BackupPath
$backupObj = [ordered]@{
    timestamp_utc  = (Get-Date).ToUniversalTime().ToString('o')
    registry_key   = $hkcuKey
    value_name     = 'Shell'
    was_set        = $wasSet
    previous_value = $previousValue
    new_value      = $targetShell
}

if ($PSCmdlet.ShouldProcess("$hkcuKey\Shell", "Back up existing value and set Shell to $targetShell")) {
    if (-not (Test-Path -LiteralPath $backupDir)) {
        New-Item -ItemType Directory -Path $backupDir -Force | Out-Null
    }
    $backupObj | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $BackupPath -Encoding UTF8

    if (-not (Test-Path -LiteralPath $hkcuKey)) {
        New-Item -Path $hkcuKey -Force | Out-Null
    }
    Set-ItemProperty -LiteralPath $hkcuKey -Name 'Shell' -Value $targetShell -Type String

    Write-Host "Backup saved to: $BackupPath" -ForegroundColor Green
    Write-Host "HKCU Winlogon Shell updated. Sign out and sign back in to activate." -ForegroundColor Green
    Write-Host "To revert at any time: .\scripts\restore-windows-explorer.ps1"
}
