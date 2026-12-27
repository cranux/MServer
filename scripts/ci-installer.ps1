# Installs MServer, opens it and uninstalls it. For a test machine, as it changes the PATH and
# adds a Windows service:  pwsh scripts/ci-installer.ps1 <setup.exe>
param([string]$Setup)
$dir = 'C:\MServerTest'
$quiet = '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'
$entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{6F1B7C52-3C0B-4E0C-9A55-8E0D6B1F7A21}_is1'
$links = "$([Environment]::GetFolderPath('Programs'))\MServer.lnk", "$([Environment]::GetFolderPath('Desktop'))\MServer.lnk"
$failed = 0
function Run($Exe, $Arguments) { (Start-Process $Exe -ArgumentList $Arguments -Wait -PassThru).ExitCode }
function Check($Ok, $What) {
    if ($Ok) { "ok   $What" } else { "FAIL $What"; $script:failed++ }
}
function Service { Get-Service MServer -ErrorAction SilentlyContinue }

$code = Run $Setup ($quiet + '/DIR="C:\My Programs\MServer"')
Check ($code -ne 0 -and -not (Test-Path 'C:\My Programs')) "a folder with a space is refused ($code)"
$code = Run $Setup ($quiet + "/DIR=$dir")
Check ($code -eq 0 -and (Test-Path "$dir\MServer.exe")) "installs ($code)"
Check (@($links | Where-Object { Test-Path $_ }).Count -eq 2) 'shortcuts'
$known = Get-ItemProperty $entry -ErrorAction SilentlyContinue
Check ($known.InstallLocation -like "$dir*") "listed in Windows' settings: $($known.DisplayName) $($known.DisplayVersion)"

$app = Start-Process "$dir\MServer.exe" -PassThru
for ($i = 0; $i -lt 60 -and -not (Test-Path "$dir\data\local.json"); $i++) { Start-Sleep 1 }
Check (-not $app.HasExited -and (Test-Path "$dir\data\local.json")) "opens, and scanned after $i s"
$code = Run $Setup ($quiet + "/DIR=$dir")
Check ($code -ne 0 -and -not $app.HasExited) "an open MServer is not overwritten ($code)"

# What MServer starts to update itself.
$update = Start-Process $Setup -ArgumentList '/SILENT', '/NORESTART', '/UPDATE=1', "/DIR=$dir", "/DATA=$dir\data" -PassThru
$null = $update.Handle # without it there is no exit code later
Start-Sleep 3
Check (-not $update.HasExited) 'an update waits for MServer to end'
Stop-Process $app
$app.WaitForExit()
$code = if ($update.WaitForExit(120000)) { $update.ExitCode } else { 'still running' }
Start-Sleep 3
$app = Get-Process MServer -ErrorAction SilentlyContinue | Select-Object -First 1
Check ($code -eq 0 -and $app.Path -eq "$dir\MServer.exe") "an update opens MServer again ($code)"
Stop-Process $app
$app.WaitForExit()
$code = Run $Setup ($quiet + "/DIR=$dir")
Check ($code -eq 0) "installs over itself ($code)"

# What uninstalling has to take back, and what it has to leave.
$code = Run "$dir\MServer.exe" '--install-service'
Start-Service MServer
Check ((Service).Status -eq 'Running') "the Windows service runs ($code)"
$code = Run $Setup ($quiet + "/DIR=$dir")
Check ($code -ne 0) "a running service is not overwritten ($code)"
$path = [Environment]::GetEnvironmentVariable('Path', 'User')
[Environment]::SetEnvironmentVariable('Path', "$dir\data\bin;$path", 'User')
'{"enable_env":true}' | Set-Content "$dir\data\settings.json"
'mine' | Set-Content "$dir\data\keep.txt"
$code = Run "$dir\unins000.exe" $quiet
Check ($code -eq 0 -and -not (Test-Path "$dir\MServer.exe") -and -not (Test-Path $entry)) "uninstalls ($code)"
Check (-not (Service)) 'the service is gone'
Check ([Environment]::GetEnvironmentVariable('Path', 'User').Trim(';') -eq "$path".Trim(';')) 'the PATH is as before'
Check (@($links | Where-Object { Test-Path $_ }).Count -eq 0) 'the shortcuts are gone'
Check ((Get-Content "$dir\data\keep.txt") -eq 'mine') "the data stays; left in the folder: $((Get-ChildItem $dir).Name -join ', ')"
exit $failed
