# Run in PowerShell as Administrator to set MiniShell as the default Windows shell.
$candidates = @(
    (Join-Path $PSScriptRoot "mini-shell.exe"),
    (Join-Path $PSScriptRoot "target\release\mini-shell.exe")
)
$exe = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $exe) {
    Write-Error "mini-shell.exe not found. Run 'cargo build --release' first or place this script next to mini-shell.exe."
    exit 1
}

$winlogon = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon"
Set-ItemProperty -Path $winlogon -Name "Shell" -Value "`"$exe`" --shell"
Set-ItemProperty -Path $winlogon -Name "AutoRestartShell" -Value 1

Write-Host "Done! MiniShell ($exe) is now set as the default shell." -ForegroundColor Green
Write-Host "Sign out / reboot to apply. Run restore-explorer.ps1 to revert." -ForegroundColor Yellow
