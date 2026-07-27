param(
    [Parameter(Mandatory = $false)]
    [string]$TunnelDeskExe = ""
)

$ErrorActionPreference = "Stop"

if ([string]::IsNullOrWhiteSpace($TunnelDeskExe)) {
    $TunnelDeskExe = Join-Path $PSScriptRoot "..\src-tauri\target\debug\tunnel-desk.exe"
}
$TunnelDeskExe = [IO.Path]::GetFullPath($TunnelDeskExe)
if (-not (Test-Path -LiteralPath $TunnelDeskExe -PathType Leaf)) {
    throw "Tunnel Desk executable was not found. Build it first or pass -TunnelDeskExe."
}

$testId = [Guid]::NewGuid().ToString("N")
$pipeLeaf = "tunnel-desk-askpass-e2e-$testId"
$pipePath = "\\.\pipe\$pipeLeaf"
$sessionId = [Guid]::NewGuid()
$tunnelId = [Guid]::NewGuid()
$capability = [Guid]::NewGuid().ToString("N")
$fixtureAnswer = "fixture-answer-$testId"
$tempRoot = Join-Path ([IO.Path]::GetTempPath()) "tunnel-desk-askpass-e2e-$testId"
$fakeSsh = Join-Path $tempRoot "ssh.exe"
$server = $null
$process = $null

try {
    New-Item -ItemType Directory -Path $tempRoot | Out-Null
    Copy-Item -LiteralPath $env:ComSpec -Destination $fakeSsh

    $server = [IO.Pipes.NamedPipeServerStream]::new(
        $pipeLeaf,
        [IO.Pipes.PipeDirection]::InOut,
        1,
        [IO.Pipes.PipeTransmissionMode]::Byte,
        [IO.Pipes.PipeOptions]::Asynchronous
    )

    $startInfo = [Diagnostics.ProcessStartInfo]::new()
    $startInfo.FileName = $fakeSsh
    $startInfo.Arguments = "/d /s /c `"`"$TunnelDeskExe`" `"Password:`"`""
    $startInfo.UseShellExecute = $false
    $startInfo.CreateNoWindow = $true
    $startInfo.RedirectStandardOutput = $true
    $startInfo.RedirectStandardError = $true
    $startInfo.Environment["TUNNEL_DESK_AUTH_PIPE"] = $pipePath
    $startInfo.Environment["TUNNEL_DESK_AUTH_SESSION"] = $sessionId.ToString()
    $startInfo.Environment["TUNNEL_DESK_AUTH_TOKEN"] = $capability
    $startInfo.Environment["TUNNEL_DESK_TUNNEL_ID"] = $tunnelId.ToString()

    $process = [Diagnostics.Process]::new()
    $process.StartInfo = $startInfo
    if (-not $process.Start()) {
        throw "Failed to start the temporary SSH parent process."
    }

    $timeout = [Threading.CancellationTokenSource]::new([TimeSpan]::FromSeconds(15))
    try {
        $null = $server.WaitForConnectionAsync($timeout.Token).GetAwaiter().GetResult()
    }
    finally {
        $timeout.Dispose()
    }

    $reader = [IO.StreamReader]::new(
        $server,
        [Text.UTF8Encoding]::new($false),
        $false,
        4096,
        $true
    )
    $writer = [IO.StreamWriter]::new(
        $server,
        [Text.UTF8Encoding]::new($false),
        4096,
        $true
    )
    $writer.AutoFlush = $true

    $requestLine = $reader.ReadLine()
    if ([string]::IsNullOrWhiteSpace($requestLine)) {
        throw "AskPass helper sent an empty request."
    }
    $request = $requestLine | ConvertFrom-Json
    if ($request.sessionId -ne $sessionId.ToString() -or
        $request.tunnelId -ne $tunnelId.ToString() -or
        $request.capabilityToken -ne $capability -or
        $request.prompt -ne "Password:" -or
        [uint32]$request.sourcePid -eq 0) {
        throw "AskPass helper request validation failed."
    }

    $writer.WriteLine((@{
        type = "answer"
        value = $fixtureAnswer
    } | ConvertTo-Json -Compress))

    $stdout = $process.StandardOutput.ReadToEnd().TrimEnd()
    $stderr = $process.StandardError.ReadToEnd()
    $process.WaitForExit()
    if ($process.ExitCode -ne 0 -or $stdout -ne $fixtureAnswer -or $stderr.Length -ne 0) {
        throw "AskPass helper response validation failed."
    }

    Write-Output "AskPass end-to-end acceptance passed (prompt, SSH parent PID, pipe exchange, response)."
}
finally {
    if ($process -and -not $process.HasExited) {
        $process.Kill($true)
        $process.WaitForExit()
    }
    if ($server) {
        $server.Dispose()
    }
    $resolvedTemp = [IO.Path]::GetFullPath($tempRoot)
    $systemTemp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
    if ($resolvedTemp.StartsWith($systemTemp, [StringComparison]::OrdinalIgnoreCase) -and
        [IO.Path]::GetFileName($resolvedTemp).StartsWith(
            "tunnel-desk-askpass-e2e-",
            [StringComparison]::Ordinal
        ) -and
        (Test-Path -LiteralPath $resolvedTemp)) {
        Remove-Item -LiteralPath $resolvedTemp -Recurse -Force
    }
}
