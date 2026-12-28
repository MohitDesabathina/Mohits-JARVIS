# Installs JARVIS on a clean Windows computer, runs it, ends it abruptly, runs it
# again and uninstalls it. For CI only: it removes the app when it finishes.
param([Parameter(Mandatory)][string]$Installer, [string]$Screenshot = "jarvis.png")
$ErrorActionPreference = "Stop"

$program = Join-Path $env:LOCALAPPDATA "Mohits-JARVIS"
$exe = Join-Path $program "mohits-jarvis.exe"
$database = Join-Path $env:LOCALAPPDATA "com.mohitdesabathina.jarvis\jarvis.db"

function Assert($condition, $claim) {
    if (-not $condition) { throw "FAILED: $claim" }
    Write-Host "passed: $claim"
}

function Start-Jarvis {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $app = Start-Process $exe -PassThru
    while (-not $app.HasExited -and $watch.Elapsed.TotalSeconds -lt 60) {
        $app.Refresh()
        if ($app.MainWindowTitle -and (Test-Path $database)) { break }
        Start-Sleep -Milliseconds 100
    }
    Assert (-not $app.HasExited) "JARVIS keeps running"
    # The title says so when the engine fails.
    Assert ($app.MainWindowTitle -eq "Mohit's JARVIS") "its window opens and the engine started"
    Assert (Test-Path $database) "its data file exists"
    Write-Host "measured: window after $($watch.ElapsedMilliseconds) ms"
    $app
}

# The app and the WebView2 processes it started.
function Get-Tree($id) {
    $all = Get-CimInstance Win32_Process
    $ids = @($id)
    do {
        $count = $ids.Count
        $ids += $all | Where-Object { $_.ParentProcessId -in $ids -and $_.ProcessId -notin $ids } |
            ForEach-Object ProcessId
    } while ($ids.Count -gt $count)
    Get-Process -Id $ids -ErrorAction SilentlyContinue
}

Assert (-not (Test-Path $database)) "this computer has no JARVIS data"
$setup = Start-Process $Installer -ArgumentList "/S" -Wait -PassThru
Assert ($setup.ExitCode -eq 0) "the installer succeeds"
Assert (Test-Path $exe) "the program is installed for this user only"

$app = Start-Jarvis
Start-Sleep -Seconds 10
$before = (Get-Tree $app.Id | Measure-Object CPU -Sum).Sum
Start-Sleep -Seconds 20
$tree = Get-Tree $app.Id
$cpu = ($tree | Measure-Object CPU -Sum).Sum - $before
$memory = ($tree | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB
Write-Host ("measured: idle CPU {0:P2} of one core, private memory {1:N0} MB, {2} processes" -f
    ($cpu / 20), $memory, @($tree).Count)

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds
$image = New-Object Drawing.Bitmap $screen.Width, $screen.Height
[Drawing.Graphics]::FromImage($image).CopyFromScreen($screen.Location, [Drawing.Point]::Empty, $screen.Size)
$image.Save((Join-Path (Get-Location) $Screenshot))

Stop-Process -Id $app.Id -Force
$app.WaitForExit()
$app = Start-Jarvis
Assert $true "it starts again after being killed"
Start-Process $exe -ArgumentList "--quit" -Wait
Assert $app.WaitForExit(10000) "it closes by itself when asked with --quit"

Start-Process (Join-Path $program "uninstall.exe") -ArgumentList "/S" -Wait
$watch = [Diagnostics.Stopwatch]::StartNew()
while ((Test-Path $exe) -and $watch.Elapsed.TotalSeconds -lt 60) { Start-Sleep -Milliseconds 500 }
Assert (-not (Test-Path $exe)) "it uninstalls"
Assert (Test-Path $database) "uninstalling keeps the person's data"
