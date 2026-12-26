<#
.SYNOPSIS
    Restore Windows Explorer (explorer.exe) as the current user's Winlogon shell.

.DESCRIPTION
    Reverts HKCU:\Software\Microsoft\Windows NT\CurrentVersion\Winlogon\Shell back
    to explorer.exe (or removes the HKCU override if a backup file shows it was
    originally unset). Use -FromBackup to restore the exact previous value recorded
    by enable-rust-shell.ps1, or -ForceExplorer to explicitly write "explorer.exe".

.PARAMETER BackupPath
    Path to the backup JSON created by enable-rust-shell.ps1.
    Defaults to %APPDATA%\rust-glass-explorer\winlogon-shell-backup.json.

.PARAMETER FromBackup
    Restore the exact value recorded in the backup file (removing Shell if it was unset).

.PARAMETER ForceExplorer
    Explicitly set HKCU Winlogon Shell to "explorer.exe" even if a backup exists.

.PARAMETER LaunchExplorer
    Also launch explorer.exe immediately if it is not currently running.

.EXAMPLE
    .\scripts\restore-windows-explorer.ps1 -WhatIf

.EXAMPLE
    .\scripts\restore-windows-explorer.ps1
#>
[CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Medium')]
param(
    [string]$BackupPath = (Join-Path $env:APPDATA 'rust-glass-explorer\winlogon-shell-backup.json'),
    [switch]$FromBackup,
    [switch]$ForceExplorer,
    [switch]$LaunchExplorer
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$hkcuKey = 'HKCU:\Software\Microsoft\Windows NT\CurrentVersion\Winlogon'

$currentValue = $null
$currentlySet = $false
if (Test-Path -LiteralPath $hkcuKey) {
    $props = Get-ItemProperty -LiteralPath $hkcuKey -ErrorAction SilentlyContinue
    if ($null -ne $props -and $props.PSObject.Properties.Match('Shell').Count -gt 0) {
        $currentlySet = $true
        $currentValue = [string]$props.Shell
    }
}

$mode = 'SetExplorer'
$restoreValue = 'explorer.exe'
$backupUsed = $false

if (-not $ForceExplorer -and (Test-Path -LiteralPath $BackupPath -PathType Leaf)) {
    $backup = Get-Content -LiteralPath $BackupPath -Raw | ConvertFrom-Json
    if ($FromBackup) {
        $backupUsed = $true
        if (-not [bool]$backup.was_set) {
            $mode = 'RemoveOverride'
        } elseif (-not [string]::IsNullOrWhiteSpace([string]$backup.previous_value)) {
            $restoreValue = [string]$backup.previous_value
        }
    } elseif (-not [bool]$backup.was_set) {
        # Default clean restore when HKCU Shell was originally unset: remove the override
        # so Windows inherits HKLM Winlogon\Shell (explorer.exe).
        $backupUsed = $true
        $mode = 'RemoveOverride'
    }
}

Write-Host "Rust-Glass Suite - Restore Windows Explorer Shell" -ForegroundColor Cyan
Write-Host "  Registry key : $hkcuKey (value: Shell)"
Write-Host "  Current HKCU : $(if ($currentlySet) { $currentValue } else { '<unset; inherits HKLM>' })"
if ($mode -eq 'RemoveOverride') {
    Write-Host "  Action       : Remove HKCU Shell override (inherits explorer.exe)"
} else {
    Write-Host "  Action       : Set HKCU Shell to '$restoreValue'"
}
if ($backupUsed) {
    Write-Host "  Backup used  : $BackupPath"
}

$actionDesc = if ($mode -eq 'RemoveOverride') {
    "Remove HKCU Winlogon Shell override so Windows starts explorer.exe"
} else {
    "Set HKCU Winlogon Shell to '$restoreValue'"
}

if ($PSCmdlet.ShouldProcess("$hkcuKey\Shell", $actionDesc)) {
    if ($mode -eq 'RemoveOverride') {
        if ($currentlySet) {
            Remove-ItemProperty -LiteralPath $hkcuKey -Name 'Shell'
        }
        Write-Host "HKCU Winlogon Shell override removed. Windows will launch explorer.exe." -ForegroundColor Green
    } else {
        if (-not (Test-Path -LiteralPath $hkcuKey)) {
            New-Item -Path $hkcuKey -Force | Out-Null
        }
        Set-ItemProperty -LiteralPath $hkcuKey -Name 'Shell' -Value $restoreValue -Type String
        Write-Host "HKCU Winlogon Shell set to '$restoreValue'." -ForegroundColor Green
    }

    if ($LaunchExplorer) {
        $running = Get-Process -Name 'explorer' -ErrorAction SilentlyContinue
        if ($null -eq $running) {
            Start-Process 'explorer.exe'
            Write-Host "Launched explorer.exe." -ForegroundColor Green
        } else {
            Write-Host "explorer.exe is already running."
        }
    } else {
        Write-Host "Sign out and sign back in (or run explorer.exe) to apply."
    }
}
