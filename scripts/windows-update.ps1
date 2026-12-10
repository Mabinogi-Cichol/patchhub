[CmdletBinding()]
param([ValidateSet('Apply','Recover','Uninstall')][string]$Mode = 'Apply', [Parameter(Mandatory=$true)][string]$Target, [string]$Work = '', [int]$ParentId = 0)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
function Norm([string]$P) { [IO.Path]::GetFullPath($P).TrimEnd('\','/') }
function Write-Json($Path, $Val) { $t = "$Path.tmp"; [IO.File]::WriteAllText($t, ($Val | ConvertTo-Json -Depth 20), [Text.UTF8Encoding]::new($false)); Move-Item -LiteralPath $t -Destination $Path -Force }
function Read-Json($Path) { Get-Content -LiteralPath $Path -Raw -Encoding UTF8 | ConvertFrom-Json }
function Copy-Managed($Src, $Dst) { New-Item -ItemType Directory -Path (Split-Path -Parent $Dst) -Force | Out-Null; Copy-Item -LiteralPath $Src -Destination $Dst -Force }
function Safe-Path($Root, [string]$Rel) {
    $Root = Norm $Root
    if (-not $Rel -or $Rel.Contains('\') -or $Rel.Contains(':') -or $Rel.StartsWith('/') -or ($Rel.Split('/') | Where-Object { $_ -in @('','..','.') }) -or $Rel -match '[<>"|?*]' -or $Rel.Split('/')[0] -in @('install.ini','uninstall.exe','.patchhub-update.json','.patchhub-maintenance.lock')) { throw "Invalid managed path: $Rel" }
    $p = [IO.Path]::GetFullPath((Join-Path $Root $Rel))
    if (-not $p.StartsWith($Root + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) { throw 'Path escapes target' }
    for ($c = $p; $c -and $c.Length -ge $Root.Length; $c = Split-Path -Parent $c) {
        if ((Test-Path -LiteralPath $c) -and ((Get-Item -LiteralPath $c -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "Linked update path: $c" }
    }
    return $p
}
function Read-Manifest($Root) {
    $m = Read-Json (Join-Path $Root 'update-manifest.json')
    if ($m.schema -ne 1 -or $m.version -notmatch '^\d+\.\d+\.\d+([+-].+)?$') { throw 'Invalid update manifest' }
    $seen = @{}
    foreach ($n in $m.files) { $null = Safe-Path $Root $n; if ($seen.ContainsKey($n)) { throw "Duplicate managed path: $n" }; $seen[$n] = $true }
    foreach ($req in @('patchhub.exe','patchhub-core.exe','patchhub-worker.exe','windows-update.ps1','update-manifest.json')) { if (-not $seen.ContainsKey($req)) { throw "Missing managed file: $req" } }
    return $m
}
function Assert-Idle([switch]$Preparing) {
    $names = if ($Preparing) { @('patchhub') } else { @('patchhub','patchhub-core','patchhub-worker') }
    foreach ($p in Get-Process -Name $names -ErrorAction SilentlyContinue) {
        if ($Preparing -and $p.Id -eq $ParentId) { continue }
        if ($p.Path -and [IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($p.Path)).Equals($taskTarget, [StringComparison]::OrdinalIgnoreCase)) { throw "Application still running in target directory: $($p.ProcessName) (PID $($p.Id)). Close other PatchHub windows and retry." }
    }
}
function Restore-Update {
    Assert-Idle
    foreach ($e in $taskJournal.entries) {
        $p = Safe-Path $taskTarget $e.path; $b = Safe-Path (Join-Path $Work 'backup') $e.path
        if ($e.existed) { Copy-Managed $b $p } elseif (Test-Path -LiteralPath $p) { Remove-Item -LiteralPath $p -Force }
    }
    if ($taskJournal.registry) { Set-ItemProperty -LiteralPath $taskJournal.registry.path -Name DisplayVersion -Value $taskJournal.registry.version }
    $taskJournal.phase = 'restored'; Write-Json (Join-Path $Work 'journal.json') $taskJournal
}
function Finish-Transaction($Result) {
    Write-Json (Join-Path (Split-Path -Parent $Work) 'last-update-result.json') (@{work=$Work; target=$taskTarget} + $Result)
    $rw = [IO.Path]::GetFullPath($Work)
    if ($rw.Equals($taskTarget, [StringComparison]::OrdinalIgnoreCase) -or $taskTarget.StartsWith($rw.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase)) { throw 'Unsafe transaction cleanup path' }
    foreach ($s in @('stage','backup')) { $sp = Join-Path $rw $s; if (Test-Path -LiteralPath $sp) { Remove-Item -LiteralPath $sp -Recurse -Force } }
    foreach ($n in @('package.zip','ready.json','commit.json','request.json','prepared.json','apply.json','abort.json','probe.json','ack.json','journal.json','result.json','windows-update.ps1')) {
        $f = Join-Path $rw $n; if (Test-Path -LiteralPath $f) { Remove-Item -LiteralPath $f -Force }
    }
    if (Test-Path -LiteralPath $taskMarker) { $sm = Read-Json $taskMarker; if ((Norm $sm.work) -eq $Work -and (Norm $sm.target) -eq $taskTarget) { Remove-Item -LiteralPath $taskMarker -Force } }
    if (-not (Get-ChildItem -LiteralPath $Work -Force | Select-Object -First 1)) { Remove-Item -LiteralPath $Work }
}

$taskTarget = Norm $Target; if ($Work) { $Work = Norm $Work }
$taskMarker = Join-Path $taskTarget '.patchhub-update.json'; $taskLockPath = Join-Path $taskTarget '.patchhub-maintenance.lock'
$taskLock = $taskChild = $taskJournal = $null
try {
    $taskLock = [IO.File]::Open($taskLockPath, [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
    if ($Mode -eq 'Uninstall') {
        if (Test-Path -LiteralPath $taskMarker) { throw 'Recover pending update before uninstalling' }
        Assert-Idle; $m = Read-Manifest $taskTarget
        foreach ($n in $m.files) { $p = Safe-Path $taskTarget $n; if (Test-Path -LiteralPath $p) { Remove-Item -LiteralPath $p -Force } }
        $dirs = @($m.files | ForEach-Object { for ($d = Split-Path -Parent (Safe-Path $taskTarget $_); $d -and $d.Length -gt $taskTarget.Length; $d = Split-Path -Parent $d) { $d } } | Sort-Object -Unique | Sort-Object Length -Descending)
        foreach ($d in $dirs) { if ((Test-Path -LiteralPath $d) -and -not (Get-ChildItem -LiteralPath $d -Force | Select-Object -First 1)) { Remove-Item -LiteralPath $d } }
        exit 0
    }
    if ($Mode -eq 'Recover') {
        if ($ParentId -and ($par = Get-Process -Id $ParentId -ErrorAction SilentlyContinue)) { $par.WaitForExit() }
        $saved = Read-Json $taskMarker; if ((Norm $saved.target) -ne $taskTarget) { throw 'Transaction target mismatch' }
        $Work = Norm $saved.work; $taskJournal = Read-Json (Join-Path $Work 'journal.json')
        if ((Norm $taskJournal.target) -ne $taskTarget) { throw 'Journal target mismatch' }
        if ($taskJournal.phase -notin @('committed','restored')) { Restore-Update }
        Finish-Transaction @{state=$taskJournal.phase; message='Update recovery completed'}
        if ($ParentId) { Start-Process -FilePath (Join-Path $taskTarget 'patchhub.exe') -WindowStyle Hidden }
        exit 0
    }
    Assert-Idle -Preparing
    $req = Read-Json (Join-Path $Work 'request.json'); if ((Norm $req.target) -ne $taskTarget) { throw 'Request target mismatch' }
    $pkg = Join-Path $Work 'package.zip'; $hs = [IO.File]::OpenRead($pkg); $h = [Security.Cryptography.SHA256]::Create()
    try { $sha = [BitConverter]::ToString($h.ComputeHash($hs)).Replace('-','').ToLowerInvariant() } finally { $hs.Dispose(); $h.Dispose() }
    if ($sha -ne $req.sha256) { throw 'ZIP SHA-256 mismatch' }
    $stage = Join-Path $Work 'stage'; if (Test-Path -LiteralPath $stage) { throw 'Transaction stage already exists' }
    New-Item -ItemType Directory -Path $stage | Out-Null; $arc = [IO.Compression.ZipFile]::OpenRead($pkg)
    try {
        $seen = @{}
        foreach ($e in $arc.Entries) {
            $n = $e.FullName; if ($n.EndsWith('/')) { $null = Safe-Path $stage $n.TrimEnd('/'); continue }
            $p = Safe-Path $stage $n; if ($seen.ContainsKey($n) -or (($e.ExternalAttributes -shr 16) -band 0xF000) -eq 0xA000) { throw 'Duplicate or linked ZIP entry' }
            $seen[$n] = $true; New-Item -ItemType Directory -Path (Split-Path -Parent $p) -Force | Out-Null; [IO.Compression.ZipFileExtensions]::ExtractToFile($e, $p)
        }
    } finally { $arc.Dispose() }
    $oldM = Read-Manifest $taskTarget; $newM = Read-Manifest $stage
    if ($newM.version -ne $req.version) { throw 'Package version does not match frozen Release' }
    if (@($newM.files).Count -ne $seen.Count) { throw 'Unmanaged ZIP entries' }
    foreach ($n in $newM.files) { if (-not $seen.ContainsKey($n)) { throw "Missing ZIP entry: $n" } }
    Write-Json (Join-Path $Work 'prepared.json') @{state='prepared'}
    while (-not (Test-Path -LiteralPath (Join-Path $Work 'apply.json'))) {
        if (Test-Path -LiteralPath (Join-Path $Work 'abort.json')) { throw 'Update cancelled before application' }
        if ($ParentId -and -not (Get-Process -Id $ParentId -ErrorAction SilentlyContinue)) { throw 'Application exited before authorizing update' }
        Start-Sleep -Milliseconds 100
    }
    if ($ParentId -and ($par = Get-Process -Id $ParentId -ErrorAction SilentlyContinue)) {
        while (-not $par.WaitForExit(100)) { if (Test-Path -LiteralPath (Join-Path $Work 'abort.json')) { throw 'Application cancelled update before exiting' } }
    }
    if (Test-Path -LiteralPath (Join-Path $Work 'abort.json')) { throw 'Application cancelled update' }
    Assert-Idle; $entries = @()
    foreach ($n in @(@($oldM.files) + @($newM.files) | Sort-Object -Unique)) {
        $p = Safe-Path $taskTarget $n; $ex = Test-Path -LiteralPath $p
        if ($ex -and $n -notin $oldM.files) { throw "New file conflicts with unmanaged user file: $n" }
        $entries += @{path=$n; existed=$ex}
        if ($ex) { Copy-Managed $p (Safe-Path (Join-Path $Work 'backup') $n) }
    }
    $reg = $null; $ini = Join-Path $taskTarget 'install.ini'
    if (Test-Path -LiteralPath $ini) {
        $prod = [regex]::Match((Get-Content -LiteralPath $ini -Raw -Encoding UTF8), '(?m)^ProductName=(.+)\r?$').Groups[1].Value.Trim()
        if ($prod -ne 'PatchHub') { throw 'Invalid installed product identity' }
        $key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$prod"; $vals = Get-ItemProperty -LiteralPath $key
        if ((Norm $vals.InstallLocation) -ne $taskTarget) { throw 'Installed location mismatch' }
        $reg = @{path=$key; version=$vals.DisplayVersion}
    }
    $taskJournal = @{target=$taskTarget; phase='applying'; entries=$entries; registry=$reg}
    Write-Json (Join-Path $Work 'journal.json') $taskJournal; Write-Json $taskMarker @{target=$taskTarget; work=$Work}
    foreach ($n in $oldM.files) { if ($n -notin $newM.files) { Remove-Item -LiteralPath (Safe-Path $taskTarget $n) -Force -ErrorAction Stop } }
    foreach ($n in $newM.files) { if ($n -ne 'update-manifest.json') { Copy-Managed (Safe-Path $stage $n) (Safe-Path $taskTarget $n) } }
    $probe = Join-Path $Work 'probe.json'; Write-Json $probe @{target=$taskTarget; version=$newM.version; work=$Work}
    $taskChild = Start-Process -FilePath (Join-Path $taskTarget 'patchhub.exe') -ArgumentList @('--update-probe', ('"' + $probe + '"')) -PassThru -WindowStyle Hidden
    while (-not (Test-Path -LiteralPath (Join-Path $Work 'ready.json'))) { if ($taskChild.HasExited) { throw "Updated client initialization failed: $($taskChild.ExitCode)" }; Start-Sleep -Milliseconds 100 }
    $ready = Read-Json (Join-Path $Work 'ready.json'); if ($ready.version -ne $newM.version -or $ready.pid -ne $taskChild.Id) { throw 'Update probe identity mismatch' }
    Copy-Item -LiteralPath (Join-Path $stage 'update-manifest.json') -Destination (Join-Path $taskTarget 'update-manifest.json') -Force
    if ($reg) { Set-ItemProperty -LiteralPath $reg.path -Name DisplayVersion -Value $newM.version }
    $taskJournal.phase = 'committed'; Write-Json (Join-Path $Work 'journal.json') $taskJournal; Write-Json (Join-Path $Work 'commit.json') @{state='committed'}
    while (-not (Test-Path -LiteralPath (Join-Path $Work 'ack.json'))) { if ($taskChild.HasExited) { throw 'Updated client exited before commit acknowledgement' }; Start-Sleep -Milliseconds 100 }
    Finish-Transaction @{state='completed'; version=$newM.version}
} catch {
    $fail = $_.ToString()
    if ($taskJournal -and $taskJournal.phase -eq 'applying') {
        if ($taskChild -and -not $taskChild.HasExited) { Write-Json (Join-Path $Work 'abort.json') @{error=$fail}; $taskChild.WaitForExit() }
        try { Restore-Update } catch { $fail += "; Recovery incomplete: $_" }
    }
    if ($Work -and (Test-Path -LiteralPath $Work)) {
        if (-not $taskJournal -or $taskJournal.phase -in @('restored','committed')) {
            Finish-Transaction @{state='failed'; error=$fail}
            if ($ParentId -and $taskJournal -and $taskJournal.phase -eq 'restored') { Start-Process -FilePath (Join-Path $taskTarget 'patchhub.exe') -WindowStyle Hidden }
        } else { Write-Json (Join-Path $Work 'result.json') @{state='failed'; error=$fail} }
    }
    [Console]::Error.WriteLine($fail); exit 1
} finally {
    if ($taskLock) { $taskLock.Dispose(); if ($Mode -eq 'Uninstall') { Remove-Item -LiteralPath $taskLockPath -Force -ErrorAction SilentlyContinue } }
}
