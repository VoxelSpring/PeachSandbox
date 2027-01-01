$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$package = (Resolve-Path -LiteralPath './artifacts/windows-x64').Path
$world = Join-Path $env:RUNNER_TEMP "sandbox-smoke-$env:GITHUB_RUN_ID"
$log = Join-Path $env:RUNNER_TEMP 'sandbox-smoke-stderr.log'
$client = Start-Process -FilePath (Join-Path $package 'peach-sandbox.exe') -WorkingDirectory $package -ArgumentList @('--world', $world) -PassThru -WindowStyle Hidden -RedirectStandardError $log
try {
    $presented = $false
    $deadline = [DateTime]::UtcNow.AddSeconds(90)
    while (!$client.HasExited -and [DateTime]::UtcNow -lt $deadline) {
        $client.Refresh()
        if ($client.MainWindowHandle -ne 0 -and (Select-String -LiteralPath $log -Pattern '^PeachCore first frame presented:' -Quiet)) {
            $presented = $true
            break
        }
        Start-Sleep -Milliseconds 200
    }
    if (!$presented) { throw 'Game failed to present a native frame' }
    if (!$client.CloseMainWindow() -or !$client.WaitForExit(15000) -or $client.ExitCode -ne 0) { throw 'Game failed to exit cleanly' }
} finally {
    if (!$client.HasExited) { $client.Kill() }
    $client.Dispose()
    Get-Content -LiteralPath $log
}
$exe = Join-Path $package 'peach-sandbox.exe'
$info = & $exe describe | ConvertFrom-Json
if ($info.commit -ne $env:GITHUB_SHA -or $info.game -ne 'PeachSandbox') { throw 'Unexpected build identity' }
& $exe verify-save $world
$signature = Get-AuthenticodeSignature -LiteralPath $exe
if ($signature.Status -ne 'NotSigned' -and $signature.Status -ne 'Valid') { throw 'Invalid executable signature' }
foreach ($entry in Get-Content -LiteralPath (Join-Path $package 'SHA256SUMS.txt')) {
    $expected, $file = $entry -split '  ', 2
    if ((Get-FileHash -LiteralPath (Join-Path $package $file) -Algorithm SHA256).Hash -ne $expected) { throw "Checksum mismatch: $file" }
}
@{ commit = $env:GITHUB_SHA; first_frame = $presented; exit_save = 'passed'; signature = $signature.Status.ToString(); checksums = 'passed' } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $package 'smoke-result.json') -Encoding utf8
$sums = Get-ChildItem -LiteralPath $package -File -Recurse | Where-Object Name -ne 'SHA256SUMS.txt' | Sort-Object FullName | ForEach-Object {
    $relative = [IO.Path]::GetRelativePath($package, $_.FullName).Replace('\', '/')
    "{0}  {1}" -f (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant(), $relative
}
$sums | Set-Content -LiteralPath (Join-Path $package 'SHA256SUMS.txt') -Encoding ascii
