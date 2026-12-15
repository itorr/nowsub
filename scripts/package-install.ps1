param(
    [string]$RuntimeDirectory,
    [string]$OutputDirectory,
    [string]$Compiler,
    [switch]$PortableOnly,
    [switch]$SetupOnly
)

$ErrorActionPreference = 'Stop'
if ($PortableOnly -and $SetupOnly) { throw 'Choose one package type' }
$root = Split-Path -Parent $PSScriptRoot
if (!$RuntimeDirectory) { $RuntimeDirectory = Join-Path $root 'dist/runtime' }
if (!$OutputDirectory) { $OutputDirectory = Join-Path $root 'dist' }
$RuntimeDirectory = (Resolve-Path -LiteralPath $RuntimeDirectory).Path
$OutputDirectory = [IO.Path]::GetFullPath($OutputDirectory)

$app = Join-Path $RuntimeDirectory 'NowSub.exe'
$version = (Get-Item -LiteralPath $app).VersionInfo.ProductVersion
if ($version -notmatch '^\d+\.\d+\.\d+$') {
    throw "Unexpected NowSub executable product version: $version"
}
$files = [ordered]@{
    'nowsub.exe' = $app
    'modules/device.in.nowsub' = Join-Path $RuntimeDirectory 'modules/device.in.nowsub'
    'modules/pcm.in.nowsub' = Join-Path $RuntimeDirectory 'modules/pcm.in.nowsub'
    'modules/sensevoice.asr.nowsub' = Join-Path $RuntimeDirectory 'modules/sensevoice.asr.nowsub'
    'LICENSE' = Join-Path $root 'LICENSE'
    'NOTICE' = Join-Path $root 'NOTICE'
    'THIRD-PARTY.md' = Join-Path $root 'THIRD-PARTY.md'
    'licenses/spout2.txt' = Join-Path $root 'desktop/native/vendor/spout2/LICENSE'
    'licenses/spout2-angle.txt' = Join-Path $root 'desktop/native/vendor/spout2/LICENSE-ANGLE'
}
foreach ($file in Get-ChildItem -LiteralPath (Join-Path $RuntimeDirectory 'modules') -File) {
    if ($file.Name -match '^[a-z0-9][a-z0-9_-]*\.(in|asr|tr)\.nowsub$') {
        $files['modules/' + $file.Name] = $file.FullName
    }
}
if ($files.Contains('modules/aud-io.in.nowsub')) {
    $files['licenses/aud-io.txt'] = Join-Path $root 'inputs/aud-io/vendor/LICENSE'
}
$effects = Join-Path $RuntimeDirectory 'effects'
if (Test-Path -LiteralPath $effects -PathType Container) {
    $effectFiles = Get-ChildItem -LiteralPath $effects -File
    foreach ($suffix in 'fx.audcore', 'vst3') {
        $pattern = '^NowSub-v(\d+\.\d+\.\d+)\.' + [regex]::Escape($suffix) + '$'
        $file = $effectFiles | Where-Object Name -Match $pattern |
            Sort-Object { [version]([regex]::Match($_.Name, $pattern).Groups[1].Value) } -Descending |
            Select-Object -First 1
        if (!$file) { continue }
        $files["effects/$($file.Name)"] = $file.FullName
        $files['licenses/aud-io.txt'] = Join-Path $root 'inputs/aud-io/vendor/LICENSE'
        if ($suffix -eq 'vst3') {
            $files['licenses/steinberg-vst3.txt'] = Join-Path $effects 'steinberg-vst3-license.txt'
        }
    }
}
foreach ($file in @('onnxruntime.dll', 'onnxruntime_providers_shared.dll')) {
    foreach ($relative in @($file, ('modules/' + $file))) {
        $source = Join-Path $RuntimeDirectory $relative
        if (Test-Path -LiteralPath $source -PathType Leaf) { $files[$relative] = $source }
    }
}
foreach ($name in 'translation-sources.json', 'local.tr.nowsub', 'zh-ja-onnx.exe', 'ja-zh-onnx.exe', 'bergamot.dll', 'nowsub-translate-bergamot.exe') {
    $relative = "modules/$name"
    $source = Join-Path $RuntimeDirectory $relative
    if (Test-Path -LiteralPath $source -PathType Leaf) { $files[$relative] = $source }
}
foreach ($source in $files.Values) {
    if (!(Test-Path -LiteralPath $source -PathType Leaf)) { throw "Missing runtime file: $source" }
}

if (!$PortableOnly) {
    if (!$Compiler) {
        $Compiler = (Get-Command ISCC.exe -CommandType Application -ErrorAction SilentlyContinue).Source
        if (!$Compiler) { $Compiler = Join-Path $env:LOCALAPPDATA 'Programs/Inno Setup 6/ISCC.exe' }
    }
    $Compiler = (Resolve-Path -LiteralPath $Compiler).Path
}

$guard = [Threading.Mutex]::new($false, 'Global\Utae.StreamingBuild.Single')
$held = $false
$process = Get-Process -Id $PID
$priority = $process.PriorityClass
$work = Join-Path $root ('build/installer/' + [guid]::NewGuid().ToString('N'))
$payload = Join-Path $work 'payload'
$bundledSkins = Join-Path $work 'bundled-skins'
$payloadDirectories = @($payload) + @(foreach ($relative in $files.Keys) {
    $parent = Split-Path -Parent $relative
    while ($parent) {
        Join-Path $payload $parent
        $parent = Split-Path -Parent $parent
    }
}) | Sort-Object -Unique
$baseName = "NowSub-v$version"
$zipName = "$baseName-portable.zip"
$setupName = "$baseName-setup.exe"
$zipPath = Join-Path $work $zipName
$setupPath = Join-Path $work $setupName

try {
    try { $held = $guard.WaitOne(0) } catch [Threading.AbandonedMutexException] { $held = $true }
    if (!$held -or (Get-Process cargo,rustc,cl,link,cmake,MSBuild,dotnet,ISCC -ErrorAction SilentlyContinue)) {
        throw 'Another build is running'
    }
    $process.PriorityClass = 'BelowNormal'
    New-Item -ItemType Directory -Force -Path $work | Out-Null
    New-Item -ItemType Directory -Path $bundledSkins | Out-Null
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $report = Join-Path $work 'skin-check.json'
    foreach ($id in 'first-snow', 'moon-letter', 'sakura-story', 'strawberry-milk', 'mint-soda', 'starrail-protocol', 'terminal', 'bubble', 'christmas-eve') {
        $source = Join-Path $root "skins/$id"
        $manifestPath = Join-Path $source 'manifest.json'
        $skin = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
        $skinName = "$($skin.name)-v$($skin.version).skin.nowsub"
        $skinPath = Join-Path $bundledSkins $skinName
        $archive = [IO.Compression.ZipFile]::Open($skinPath, [IO.Compression.ZipArchiveMode]::Create)
        try {
            $resources = [ordered]@{ 'manifest.json' = $manifestPath }
            foreach ($resource in @($skin.preview, $skin.background, $skin.fontResource) | Where-Object { $_ }) {
                $resources[$resource] = Join-Path $source $resource
            }
            if ($skin.web) {
                foreach ($resource in Get-ChildItem -LiteralPath (Join-Path $source 'web') -Recurse -File) {
                    $relative = [IO.Path]::GetRelativePath($source, $resource.FullName).Replace('\', '/')
                    $resources[$relative] = $resource.FullName
                }
            }
            if ($skin.fontResource -eq 'KNMaiyuan-Regular.woff2') {
                $fontSource = Join-Path $root 'skins/strawberry-milk'
                $resources[$skin.fontResource] = Join-Path $fontSource $skin.fontResource
                $resources['OFL.txt'] = Join-Path $fontSource 'OFL.txt'
            } elseif ($id -eq 'terminal') {
                $resources['OFL.txt'] = Join-Path $source 'OFL.txt'
                foreach ($license in Get-ChildItem -LiteralPath (Join-Path $source 'LICENSES') -Recurse -File) {
                    $relative = [IO.Path]::GetRelativePath($source, $license.FullName).Replace('\', '/')
                    $resources[$relative] = $license.FullName
                }
            }
            foreach ($resource in $resources.GetEnumerator()) {
                [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $resource.Value, $resource.Key)
            }
        } finally { $archive.Dispose() }
        $check = Start-Process -FilePath $app -ArgumentList @('--check-skin', ('"{0}"' -f $skinPath), ('"{0}"' -f $report)) -WindowStyle Hidden -Wait -PassThru
        if ($check.ExitCode) { throw "Invalid bundled skin ${skinName}: $(Get-Content -LiteralPath $report -Raw)" }
        $files["bundled-skins/$skinName"] = $skinPath
    }

    if (!$PortableOnly) {
        $marker = Join-Path $work '.nowsub-installed'
        Set-Content -LiteralPath $marker -Value $version -Encoding ascii
        $files['.nowsub-installed'] = $marker
        foreach ($directory in @($payloadDirectories) + @(Join-Path $payload 'bundled-skins')) {
            New-Item -ItemType Directory -Force -Path $directory | Out-Null
        }
        foreach ($entry in $files.GetEnumerator()) {
            Copy-Item -LiteralPath $entry.Value -Destination (Join-Path $payload $entry.Key)
        }
        $setupScript = Join-Path $root 'installer/nowsub.iss'
        & $Compiler '/Qp' "/DVersion=$version" "/DPayloadDir=$payload" "/DOutputDir=$work" $setupScript
        if ($LASTEXITCODE -or !(Test-Path -LiteralPath $setupPath -PathType Leaf)) {
            throw 'NowSub installer build failed'
        }
    }

    if (!$SetupOnly) {
        $zip = [IO.Compression.ZipFile]::Open($zipPath, [IO.Compression.ZipArchiveMode]::Create)
        try {
            foreach ($entry in $files.GetEnumerator()) {
                if ($entry.Key -eq '.nowsub-installed') { continue }
                $name = if ($entry.Key -eq 'nowsub.exe') { "$baseName-portable.exe" } else { $entry.Key }
                [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                    $zip, $entry.Value, $name, [IO.Compression.CompressionLevel]::Fastest
                )
            }
        } finally { $zip.Dispose() }
    }

    New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null
    $products = if ($PortableOnly) { @($zipName) } elseif ($SetupOnly) { @($setupName) } else { @($setupName, $zipName) }
    foreach ($name in $products) {
        $destination = Join-Path $OutputDirectory $name
        Move-Item -LiteralPath (Join-Path $work $name) -Destination $destination -Force
        Get-Item -LiteralPath $destination
    }
} finally {
    $process.PriorityClass = $priority
    if ($held) { $guard.ReleaseMutex() }
    $guard.Dispose()
    foreach ($relative in $files.Keys) {
        $stagedFile = Join-Path $payload $relative
        if (Test-Path -LiteralPath $stagedFile -PathType Leaf) { Remove-Item -LiteralPath $stagedFile }
    }
    foreach ($artifact in @($setupPath, $zipPath)) {
        if (Test-Path -LiteralPath $artifact -PathType Leaf) { Remove-Item -LiteralPath $artifact }
    }
    if (Test-Path -LiteralPath $bundledSkins -PathType Container) {
        Get-ChildItem -LiteralPath $bundledSkins -File | Remove-Item
        [IO.Directory]::Delete($bundledSkins)
    }
    if ($report -and (Test-Path -LiteralPath $report)) { Remove-Item -LiteralPath $report }
    if ($marker -and (Test-Path -LiteralPath $marker)) { Remove-Item -LiteralPath $marker }
    $directories = @($work) + @($payloadDirectories) + @(Join-Path $payload 'bundled-skins') | Sort-Object Length -Descending
    foreach ($directory in $directories) {
        if (Test-Path -LiteralPath $directory -PathType Container) {
            [IO.Directory]::Delete($directory)
        }
    }
}
