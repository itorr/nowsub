param([switch]$Fx, [switch]$Volcengine, [switch]$Test, [string]$Models, [string]$TargetDirectory,
    [string]$RuntimeDirectory, [string]$ZhJaRuntime, [string]$JaZhRuntime, [string]$TranslationSources,
    [string]$Vst3Framework)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$runtime = if ($RuntimeDirectory) { [IO.Path]::GetFullPath($RuntimeDirectory) } else { Join-Path $root 'dist/runtime' }
$modules = Join-Path $runtime 'modules'
$build = Join-Path $root 'build'
if (!$TargetDirectory) { $TargetDirectory = Join-Path $root 'target' }
$TargetDirectory = [IO.Path]::GetFullPath($TargetDirectory)

$guard = [Threading.Mutex]::new($false, 'Global\Utae.StreamingBuild.Single')
$process = Get-Process -Id $PID
$priority = $process.PriorityClass
$reuse = $env:MSBUILDDISABLENODEREUSE
$previousWebViewSdk = $env:NOWSUB_WEBVIEW2_SDK
$held = $false
Push-Location $root
try {
    try { $held = $guard.WaitOne(0) } catch [Threading.AbandonedMutexException] { $held = $true }
    if (!$held -or (Get-Process cargo,rustc,cl,link,cmake,MSBuild -ErrorAction SilentlyContinue)) { throw 'Another build is running' }
    $process.PriorityClass = 'BelowNormal'
    $env:MSBUILDDISABLENODEREUSE = '1'
    if (!$env:NOWSUB_WEBVIEW2_SDK) {
        $webViewVersion = '1.0.3719.77'
        $packages = if ($env:NUGET_PACKAGES) { $env:NUGET_PACKAGES } else { Join-Path $env:USERPROFILE '.nuget/packages' }
        $sdk = Join-Path $packages "microsoft.web.webview2/$webViewVersion"
        if (!(Test-Path -LiteralPath (Join-Path $sdk 'build/native/include/WebView2.h'))) {
            $sdk = Join-Path $build "webview2-sdk/$webViewVersion"
            if (!(Test-Path -LiteralPath (Join-Path $sdk 'build/native/include/WebView2.h'))) {
                New-Item -ItemType Directory -Force -Path $sdk | Out-Null
                $archive = Join-Path $build "Microsoft.Web.WebView2.$webViewVersion.zip"
                $url = "https://api.nuget.org/v3-flatcontainer/microsoft.web.webview2/$webViewVersion/microsoft.web.webview2.$webViewVersion.nupkg"
                Invoke-WebRequest -Uri $url -OutFile $archive
                if ((Get-FileHash -LiteralPath $archive).Hash -ne '2F6BE3A10A1A8D6D1FDE986AF4131DAB344F8181FFFE75590824E0F4B037ED73') {
                    throw 'WebView2 SDK checksum mismatch'
                }
                Expand-Archive -LiteralPath $archive -DestinationPath $sdk -Force
            }
        }
        $env:NOWSUB_WEBVIEW2_SDK = $sdk
    }
    New-Item -ItemType Directory -Force $modules | Out-Null
    & cargo build --locked --workspace --exclude nowsub-core --release --jobs 1 --target-dir $TargetDirectory
    if ($LASTEXITCODE) { throw 'Rust build failed' }
    if ($Test) {
        & cargo test --locked --workspace --release --jobs 1 --target-dir $TargetDirectory -- --test-threads=1
        if ($LASTEXITCODE) { throw 'Rust tests failed' }
    }
    $rust = Join-Path $TargetDirectory 'release'
    Copy-Item -LiteralPath (Join-Path $rust 'nowsub_input_device.dll') -Destination (Join-Path $modules 'device.in.nowsub')
    Copy-Item -LiteralPath (Join-Path $rust 'nowsub_input_pcm.dll') -Destination (Join-Path $modules 'pcm.in.nowsub')
    Copy-Item -LiteralPath (Join-Path $rust 'nowsub_input_aud_io.dll') -Destination (Join-Path $modules 'aud-io.in.nowsub')
    Copy-Item -LiteralPath (Join-Path $rust 'nowsub_asr_sensevoice.dll') -Destination (Join-Path $modules 'sensevoice.asr.nowsub')
    Copy-Item -LiteralPath (Join-Path $rust 'nowsub_asr_tencent.dll') -Destination (Join-Path $modules 'tencent.asr.nowsub')
    Copy-Item -LiteralPath (Join-Path $rust 'nowsub_translate_local.dll') -Destination (Join-Path $modules 'local.tr.nowsub')
    $bergamotPackage = 'bergamottranslatorsharp.0.7.0.nupkg'
    $archive = Join-Path $build $bergamotPackage
    $checksum = 'E5726C239305D6E867F183F6C96A16A25C9B86C5ECF258615AD47006C3CA2228'
    if (!(Test-Path -LiteralPath $archive -PathType Leaf) -or (Get-FileHash -LiteralPath $archive).Hash -ne $checksum) {
        Invoke-WebRequest -Uri "https://api.nuget.org/v3-flatcontainer/bergamottranslatorsharp/0.7.0/$bergamotPackage" -OutFile $archive
        if ((Get-FileHash -LiteralPath $archive).Hash -ne $checksum) { throw 'Bergamot package checksum mismatch' }
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $package = [IO.Compression.ZipFile]::OpenRead($archive)
    try {
        $dll = $package.GetEntry('runtimes/win-x64/native/bergamot.dll')
        [IO.Compression.ZipFileExtensions]::ExtractToFile($dll, (Join-Path $modules 'bergamot.dll'), $true)
    } finally { $package.Dispose() }
    Copy-Item -LiteralPath (Join-Path $rust 'nowsub-translate-bergamot.exe') -Destination $modules
    if ($TranslationSources) {
        Copy-Item -LiteralPath $TranslationSources -Destination (Join-Path $modules 'translation-sources.json')
    }
    $providerRoots = @{ 'zh-ja' = $ZhJaRuntime; 'ja-zh' = $JaZhRuntime }
    foreach ($provider in $providerRoots.Keys) {
        if (!$providerRoots[$provider]) { continue }
        $program = $provider + '-onnx.exe'
        Copy-Item -LiteralPath (Join-Path $providerRoots[$provider] $program) -Destination $modules
    }

    Copy-Item -LiteralPath (Join-Path $rust 'NowSub.exe') -Destination $runtime
    if ($Test) {
        $log = Join-Path $build 'desktop-self-test.txt'
        $testProcess = Start-Process -FilePath (Join-Path $runtime 'NowSub.exe') -ArgumentList @('--self-test', ('"' + $log + '"')) -WindowStyle Hidden -Wait -PassThru
        Get-Content -LiteralPath $log -Encoding UTF8
        if ($testProcess.ExitCode) { throw 'Desktop self-test failed' }
    }

    if ($Fx -or $Vst3Framework) {
        $fxBuild = Join-Path $build 'audcore-fx'
        $framework = if ($Vst3Framework) { (Resolve-Path -LiteralPath $Vst3Framework).Path } else { '' }
        & cmake -S audcore-fx -B $fxBuild -A x64 "-DNOWSUB_VST3_FRAMEWORK=$framework"
        if ($LASTEXITCODE) { throw 'FX configuration failed' }
        $targets = @('NowSubFx')
        $suffixes = @('fx.audcore')
        if ($framework) {
            $targets += 'NowSubVst3'
            $suffixes += 'vst3'
        }
        & cmake --build $fxBuild --config Release --parallel 1 --target @targets
        if ($LASTEXITCODE) { throw 'Host effect build failed' }
        $source = Get-Content -LiteralPath (Join-Path $root 'audcore-fx/CMakeLists.txt') -Raw
        if ($source -notmatch 'project\(NowSubAudcoreFX VERSION (\d+\.\d+\.\d+) ') { throw 'Host effect version missing' }
        $effectVersions = @{ 'fx.audcore' = $Matches[1] }
        if ($framework) {
            if ($source -notmatch 'set\(NOWSUB_VST3_VERSION (\d+\.\d+\.\d+)\)') { throw 'VST3 version missing' }
            $effectVersions['vst3'] = $Matches[1]
        }
        $effects = Join-Path $runtime 'effects'
        New-Item -ItemType Directory -Force -Path $effects | Out-Null
        foreach ($suffix in $suffixes) {
            $file = Join-Path $fxBuild "Release/NowSub-v$($effectVersions[$suffix]).$suffix"
            Copy-Item -LiteralPath $file -Destination $effects
            Copy-Item -LiteralPath $file -Destination (Join-Path $root 'dist')
        }
        if ($framework) {
            Copy-Item -LiteralPath (Join-Path $framework 'sdk/LICENSE.txt') -Destination (Join-Path $effects 'steinberg-vst3-license.txt')
        }
    }

    if ($Volcengine) {
        Copy-Item -LiteralPath (Join-Path $rust 'nowsub_asr_volcengine.dll') -Destination (Join-Path $modules 'volcengine.asr.nowsub')
    }

    if ($Models) {
        $state = Join-Path $runtime 'nowsub-data'
        $settingsPath = Join-Path $state 'nowsub.json'
        $settings = if (Test-Path -LiteralPath $settingsPath) {
            Get-Content -LiteralPath $settingsPath -Raw | ConvertFrom-Json -AsHashtable
        } else { @{} }
        if (!$settings.Contains('assets')) { $settings.assets = @{} }
        $cache = Join-Path $state 'assets'
        New-Item -ItemType Directory -Force -Path $cache | Out-Null
        $files = @{
            'sense-voice/model.int8.onnx' = 'c71f0ce00bec95b07744e116345e33d8cbbe08cef896382cf907bf4b51a2cd51'
            'sense-voice/tokens.txt' = 'f449eb28dc567533d7fa59be34e2abca8784f771850c78a47fb731a31429a1dc'
            'silero_vad.onnx' = '9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6'
        }
        foreach ($relative in $files.Keys) {
            $source = Join-Path $Models $relative
            if ((Get-FileHash -LiteralPath $source).Hash -ne $files[$relative]) { throw "Model checksum mismatch: $relative" }
            $md5 = (Get-FileHash -LiteralPath $source -Algorithm MD5).Hash.ToLowerInvariant()
            $destination = Join-Path $cache $md5
            if (Test-Path -LiteralPath $destination) {
                if ((Get-FileHash -LiteralPath $destination).Hash -ne $files[$relative]) { throw "Existing model differs: $relative" }
            } else { Copy-Item -LiteralPath $source -Destination $destination }
            $settings.assets[$files[$relative]] = $md5
        }
        $staged = Join-Path $state '.nowsub-import.tmp'
        $settings | ConvertTo-Json -Depth 64 | Set-Content -LiteralPath $staged -Encoding utf8NoBOM
        [IO.File]::Move($staged, $settingsPath, $true)
    }
    Write-Output $runtime
} finally {
    Pop-Location
    $process.PriorityClass = $priority
    $env:MSBUILDDISABLENODEREUSE = $reuse
    $env:NOWSUB_WEBVIEW2_SDK = $previousWebViewSdk
    if ($held) { $guard.ReleaseMutex() }
    $guard.Dispose()
}
