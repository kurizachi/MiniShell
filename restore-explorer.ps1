# Run in PowerShell as Administrator to restore the stock Windows explorer.exe shell.
$winlogon = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon"
Set-ItemProperty -Path $winlogon -Name "Shell" -Value "explorer.exe"
Set-ItemProperty -Path $winlogon -Name "AutoRestartShell" -Value 1

Stop-Process -Name "mini-shell" -Force -ErrorAction SilentlyContinue
Start-Process "explorer.exe"

Write-Host "Done! Stock explorer.exe shell restored." -ForegroundColor Green
