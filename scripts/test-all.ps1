# Windows PowerShell 5.1 or PowerShell 7. Run in a separate process:
# powershell -NoProfile -ExecutionPolicy Bypass -File ".\scripts\test-all.ps1"
# Requires the project's .venv with dev dependencies, desktop/node_modules,
# Rust + LLVM, and the native libraries used by the Windows engine build.
# Use -Suite DesktopLayout to rebuild and rerun only the Electron layout checks.
[CmdletBinding()]
param(
    [string]$Toolchain,
    [string]$OutputDirectory,
    # A static full build for encoding test media, separate from FFMPEG_DIR.
    [string]$TestFfmpeg = $env:CLAVILUX_TEST_FFMPEG,
    [ValidateRange(1,64)][int]$Jobs = 2,
    [ValidateSet('All','Resume','Rust','Desktop','DesktopLayout','Python','Integration','Build','Clippy','RustTests','RustDoc')]
    [string]$Suite = 'All',
    # Resume runs focused checks first, then the full Rust, integration and desktop suites.
    [string]$RemainingDesktopTests,
    # Only for a split run following a successful Build in this checkout.
    [switch]$UseExistingEngine,
    [switch]$Offline,
    [switch]$IncludeLive,
    # Optional local Electron distribution directory for an offline desktop layout test.
    # Point at the dist directory containing electron.exe, not at the executable.
    [string]$ElectronDist = $env:ELECTRON_OVERRIDE_DIST_PATH
)

$ErrorActionPreference = 'Stop'
if ($UseExistingEngine -and $Suite -notin 'Python','Integration') { throw '-UseExistingEngine requires Python or Integration.' }
if ($IncludeLive -and $Suite -notin 'All','Python') { throw '-IncludeLive requires All or Python.' }
if ($IncludeLive -and $Offline) { throw '-IncludeLive and -Offline cannot be combined.' }
$Repo = Split-Path -Parent $PSScriptRoot
$Parent = Split-Path -Parent $Repo
if (!$Toolchain) { $Toolchain = Join-Path $Parent '_review\toolchain' }
$Toolchain = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Toolchain)
if (!$OutputDirectory) { $OutputDirectory = Join-Path $Parent '_review\test-runs' }
$Run = Join-Path $OutputDirectory ("{0}-{1}" -f (Get-Date -Format 'yyyyMMdd-HHmmss'), $PID)
$Run = (New-Item -ItemType Directory -Path $Run -Force).FullName
$Summary = Join-Path $Run 'summary.csv'
$Results = New-Object System.Collections.ArrayList
$Engine = Join-Path $Repo 'engine'
$Desktop = Join-Path $Repo 'desktop'
$Bin = Join-Path $Repo '.venv\Scripts'
$Python = Join-Path $Bin 'python.exe'
$EnvBefore = @{}
function Set-TestVariable([string]$Name, [AllowNull()][object]$Value) {
    if (!$EnvBefore.ContainsKey($Name)) { $EnvBefore[$Name] = [Environment]::GetEnvironmentVariable($Name, 'Process') }
    [Environment]::SetEnvironmentVariable($Name, $Value, 'Process')
}
function Set-TestDefault([string]$Name, [string]$Value) {
    if (![Environment]::GetEnvironmentVariable($Name) -and (Test-Path -LiteralPath $Value)) {
        Set-TestVariable $Name $Value
    }
}
function Invoke-TestStage([string]$Name, [string]$Folder, [string]$Program, [string[]]$Arguments, [string]$BlockedBy) {
    $Log = Join-Path $Run "$Name.log"
    $Watch = [Diagnostics.Stopwatch]::StartNew()
    $Code = 1
    Write-Host "[$Name] $Log"
    Set-Content -LiteralPath (Join-Path $Run 'current-stage.txt') -Value $Name -Encoding utf8
    $Pushed = $false
    try {
        if ($BlockedBy) { throw $BlockedBy }
        Push-Location -LiteralPath $Folder
        $Pushed = $true
        $null = Get-Command $Program -ErrorAction Stop
        # PS 5.1 wraps redirected native stderr in ErrorRecord. Use the actual exit code.
        $ErrorActionPreference = 'Continue'
        # A local LASTEXITCODE masks the value PowerShell sets on native exit.
        & $Program @Arguments 2>&1 | Out-File -LiteralPath $Log -Encoding utf8 -Width 8192 -ErrorAction Stop
        $Code = $global:LASTEXITCODE
    } catch {
        $_ | Out-File -LiteralPath $Log -Append -Encoding utf8
    } finally {
        if ($Pushed) { Pop-Location }
    }
    $Status = if ($BlockedBy) { 'BLOCKED' } elseif ($Code -eq 0) { 'PASS' } else { 'FAIL' }
    [void]$Results.Add([pscustomobject]@{
        Stage = $Name; Status = $Status; ExitCode = $Code
        Seconds = [math]::Round($Watch.Elapsed.TotalSeconds, 1); Log = $Log
    })
    $Results | Export-Csv -LiteralPath $Summary -NoTypeInformation -Encoding utf8
    Write-Host "[$Name] $Status"
}
Write-Host "Results: $Run"
try {
    Set-TestDefault CARGO_HOME 'D:\dev\cargo'
    Set-TestDefault RUSTUP_HOME 'D:\dev\rustup'
    Set-TestDefault LIBCLANG_PATH 'D:\dev\LLVM\bin'
    Set-TestDefault LIBCLANG_PATH 'C:\Program Files\LLVM\bin'
    # A pre-existing FFmpeg 8 SDK cannot supply this engine's avcodec 63.
    if (!$env:FFMPEG_DIR -or !(Test-Path -LiteralPath (Join-Path $env:FFMPEG_DIR 'bin\avcodec-63.dll'))) {
        Set-TestVariable FFMPEG_DIR (Join-Path $Toolchain 'ffmpeg-lgpl-9.0')
    }
    Set-TestVariable CLAVILUX_PROXY_FFMPEG (Join-Path $env:FFMPEG_DIR 'bin\ffmpeg.exe')
    if (!$TestFfmpeg) {
        $Command = Get-Command ffmpeg.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($Command) { $TestFfmpeg = $Command.Source }
    }
    Set-TestDefault LIBRAW_DIR (Join-Path $Toolchain 'LibRaw-0.22.3')
    Set-TestDefault OCIO_DIR (Join-Path $Toolchain 'ocio-2.6.0\install')
    $Paths = @($Bin)
    if ($TestFfmpeg) {
        $TestFfmpeg = (Get-Item -LiteralPath $TestFfmpeg).FullName
        Set-TestVariable CLAVILUX_TEST_FFMPEG $TestFfmpeg
        $Paths += Split-Path -Parent $TestFfmpeg
    }
    Write-Host "FFmpeg SDK: $env:FFMPEG_DIR / test encoder: $TestFfmpeg"
    foreach ($Dir in @($env:CARGO_HOME, $env:FFMPEG_DIR, $env:LIBRAW_DIR, $env:OCIO_DIR)) {
        if ($Dir) { $Paths += Join-Path $Dir 'bin' }
    }
    Set-TestVariable PATH (($Paths + $env:PATH) -join ';')
    Set-TestVariable CARGO_TARGET_DIR (Join-Path $Engine 'target')
    if ($Offline) { Set-TestVariable CARGO_NET_OFFLINE 'true' }
    Set-TestVariable PYTHONPATH (Join-Path $Repo 'src')
    Set-TestVariable PYTHONUTF8 '1'
    Set-TestVariable COVERAGE_FILE (Join-Path $Run '.coverage')
    Set-TestVariable PYTHON_KEYRING_BACKEND 'keyring.backends.null.Keyring'
    Set-TestVariable CLAVILUX_REQUIRE_FFMPEG '1'
    Set-TestVariable CLAVILUX_ENGINE $null
    Set-TestVariable CLAVILUX_REQUIRE_ENGINE $null
    Set-TestVariable CLAVILUX_HOME (Join-Path $Run 'home')
    # Keep nested pytest fixture paths short, including on older Windows APIs.
    $Scratch = (New-Item -ItemType Directory -Path (Join-Path $Parent ("_review\t\{0}-{1}" -f $PID, (Get-Date -Format 'HHmmssfff')))).FullName
    Write-Host "Test temporary files: $Scratch"
    Set-TestVariable TEMP $Scratch
    Set-TestVariable TMP $Scratch
    $Keys = @('OPENAI_API_KEY','DEEPSEEK_API_KEY','ANTHROPIC_API_KEY','GEMINI_API_KEY','CLAVILUX_API_KEY')
    foreach ($Key in $Keys) { Set-TestVariable $Key $null }
    if (!$IncludeLive) { Write-Host 'Live model tests excluded. -IncludeLive enables paid model calls.' }
    if ($Suite -eq 'Resume') {
        Invoke-TestStage server-audio $Engine cargo @('test','-p','clavilux-server','--bin','clavilux-engine','--locked','--no-fail-fast',"-j$Jobs",'--','--test-threads=1','audio::tests::')
        Invoke-TestStage model-tests $Engine cargo @('test','-p','clavilux-model','--locked','--no-fail-fast',"-j$Jobs",'--','--test-threads=1')
        $ListError = $null
        $Remaining = @()
        try {
            $Remaining = @(Get-Content -LiteralPath $RemainingDesktopTests -Encoding utf8 -ErrorAction Stop)
            if (!$Remaining.Count) { throw 'Empty desktop checkpoint.' }
            foreach ($File in $Remaining) {
                if ($File -notmatch '^tests/[a-zA-Z0-9._/-]+\.test\.tsx?$' -or $File.Contains('..') -or
                    !(Test-Path -LiteralPath (Join-Path $Desktop $File) -PathType Leaf)) {
                    throw "Missing or invalid desktop checkpoint entry: $File"
                }
            }
        } catch {
            $ListError = $_.Exception.Message
            $Remaining = @()
        }
        $UnitArgs = @('run','--project','unit','--maxWorkers=1','--reporter=default','--reporter=junit',"--outputFile.junit=$Run\remaining.xml")
        Invoke-TestStage desktop-remaining $Desktop '.\node_modules\.bin\vitest.cmd' ($UnitArgs + $Remaining) $ListError
    }
    if ($Suite -in 'All','Resume','Rust','Build') {
        Invoke-TestStage rust-fmt $Engine cargo @('fmt','--all','--check')
    }
    if ($UseExistingEngine) {
        Write-Host 'Reusing the existing debug engine by request. Build freshness is not checked.'
    } elseif ($Suite -in 'All','Resume','Rust','Build','Python','Integration') {
        Invoke-TestStage rust-build $Engine cargo @('build','--keep-going','--locked',"-j$Jobs",'--package','clavilux-server','--bin','clavilux-engine')
        $Build = $Results[-1]
    }
    if ($Suite -in 'All','Resume','Rust','RustTests') {
        Invoke-TestStage rust-tests $Engine cargo @('test','--workspace','--locked','--no-fail-fast',"-j$Jobs",'--','--test-threads=1')
    }
    if ($Suite -in 'All','Resume','Rust','Clippy') {
        Invoke-TestStage rust-clippy $Engine cargo @('clippy','--workspace','--all-targets','--all-features','--locked',"-j$Jobs",'--','-D','warnings')
    }
    if ($Suite -in 'All','Resume','Rust','RustDoc') {
        Set-TestVariable RUSTDOCFLAGS (($env:RUSTDOCFLAGS + ' -D warnings').Trim())
        Invoke-TestStage rust-doc $Engine cargo @('doc','--workspace','--no-deps','--locked',"-j$Jobs")
    }
    if ($Suite -in 'All','Resume','Python','Integration') {
        if ($Suite -in 'All','Python') {
            Invoke-TestStage python-lint $Repo (Join-Path $Bin 'ruff.exe') @('check','.')
            Invoke-TestStage python-format $Repo (Join-Path $Bin 'ruff.exe') @('format','--check','.')
            Invoke-TestStage python-types $Repo (Join-Path $Bin 'pyright.exe') @()
        }
        $PyArgs = @('-m','coverage','run','-m','pytest','--timeout=150','--tb=short',"--junitxml=$Run\pytest.xml")
        $PyArgs += @('-m','not live')
        $Exe = Join-Path $Engine 'target\debug\clavilux-engine.exe'
        $Blocked = if (!$UseExistingEngine -and $Build.ExitCode -ne 0) { 'No successful engine build for this run.' }
                   elseif (!(Test-Path -LiteralPath $Exe -PathType Leaf)) { 'Missing debug engine.' }
        # real_engine() searches existing debug and release builds even with the
        # environment cleared. Never let it pick an old binary after a failed build.
        if ($Blocked) {
            $PyArgs += @('--ignore=tests/video', '--ignore=tests/apps/test_video_command.py')
            Write-Host 'Video suites deferred to the blocked integration stage.'
        } else {
            Set-TestVariable CLAVILUX_ENGINE $Exe
        }
        if ($Suite -in 'All','Python') {
            Invoke-TestStage python-tests $Repo $Python $PyArgs
            Invoke-TestStage python-coverage $Repo $Python @('-m','coverage','report')
        }
        Set-TestVariable CLAVILUX_REQUIRE_ENGINE '1'
        Invoke-TestStage engine-integration $Repo $Python @('-m','pytest','--timeout=150','--tb=short',"--junitxml=$Run\integration.xml",'tests/video','tests/apps/test_video_command.py') $Blocked
        Set-TestVariable CLAVILUX_ENGINE $null
        Set-TestVariable CLAVILUX_REQUIRE_ENGINE $null
        if ($IncludeLive -and $Suite -ne 'Integration') {
            # tests/live/conftest.py requires the exact mark expression 'live'.
            try {
                foreach ($Key in $Keys) { Set-TestVariable $Key $EnvBefore[$Key] }
                Invoke-TestStage python-live $Repo $Python @('-m','pytest','tests/live','-m','live','--tb=short',"--junitxml=$Run\live.xml")
            } finally {
                foreach ($Key in $Keys) { Set-TestVariable $Key $null }
            }
        }
    }
    if ($Suite -in 'All','Resume','Desktop') {
        Invoke-TestStage desktop-types $Desktop '.\node_modules\.bin\tsc.cmd' @('--noEmit','-p','.')
        if ($IsMacOS) {
            Invoke-TestStage desktop-view-host $Desktop node @('scripts/build-view-host.mjs')
        } else {
            Write-Host 'Skipping macOS-only desktop-view-host on Windows.'
            [void]$Results.Add([pscustomobject]@{
                Stage = 'desktop-view-host'; Status = 'SKIP'; ExitCode = $null
                Seconds = 0; Log = 'macOS only'
            })
        }
        if ($Suite -eq 'Resume') {
            foreach ($Project in @('unit','perf')) {
                Invoke-TestStage "desktop-$Project" $Desktop '.\node_modules\.bin\vitest.cmd' @('run','--project',$Project,'--maxWorkers=1','--reporter=default','--reporter=junit',"--outputFile.junit=$Run\$Project.xml")
            }
        } else {
            Invoke-TestStage desktop-tests $Desktop '.\node_modules\.bin\vitest.cmd' @('run','--maxWorkers=1','--reporter=default','--reporter=junit',"--outputFile.junit=$Run\vitest.xml")
        }
    }
    if ($Suite -in 'All','Resume','Desktop','DesktopLayout') {
        Invoke-TestStage desktop-build $Desktop npm.cmd @('run','build')
        $LayoutBlocked = if ($Results[-1].Status -ne 'PASS') { 'No current desktop build for the layout test.' }
        if (!$LayoutBlocked -and $ElectronDist) {
            $ElectronDist = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($ElectronDist)
            Set-TestVariable ELECTRON_OVERRIDE_DIST_PATH $ElectronDist
        }
        if (!$LayoutBlocked -and $env:OS -eq 'Windows_NT') {
            $Dist = if ($ElectronDist) { $ElectronDist } else { Join-Path $Desktop 'node_modules\electron\dist' }
            if (!(Test-Path -LiteralPath (Join-Path $Dist 'electron.exe') -PathType Leaf)) {
                $LayoutBlocked = "Missing electron.exe in $Dist. Install desktop dependencies or pass -ElectronDist with a local Electron dist directory."
            } elseif ($ElectronDist -and (Test-Path -LiteralPath (Join-Path $Dist 'version') -PathType Leaf)) {
                $Expected = (Get-Content -LiteralPath (Join-Path $Desktop 'node_modules\electron\package.json') -Raw | ConvertFrom-Json).version
                $Found = (Get-Content -LiteralPath (Join-Path $Dist 'version') -Raw).Trim()
                if ($Found -ne $Expected) { $LayoutBlocked = "Expected Electron $Expected, found $Found in $Dist." }
            }
        }
        Invoke-TestStage desktop-layout $Desktop npm.cmd @('run','test:layout','--',"--user-data-dir=$Run\layout-profile") $LayoutBlocked
    }
} finally {
    foreach ($Name in $EnvBefore.Keys) { [Environment]::SetEnvironmentVariable($Name, $EnvBefore[$Name], 'Process') }
    $Results | Format-Table -AutoSize Stage,Status,ExitCode,Seconds
    Write-Host "Summary: $Summary"
}
if ($Results | Where-Object { $_.Status -notin 'PASS','SKIP' }) { exit 1 }
exit 0
