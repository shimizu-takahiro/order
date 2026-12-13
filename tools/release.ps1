# Prepare or verify an unsigned Order release candidate on native x64 Windows.
[CmdletBinding()]
param([switch]$VerifyOnly)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
. (Join-Path $PSScriptRoot 'installer-artifacts.ps1')

$target = 'x86_64-pc-windows-msvc'
$repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$targetDirectory = Join-Path $repo 'target'
$releaseDirectory = Join-Path $targetDirectory 'order-release'
$cargoDirectory = Join-Path $releaseDirectory 'cargo'
$distDirectory = Join-Path $releaseDirectory 'dist'
$auditDirectory = Join-Path $releaseDirectory 'nsis-audit'
$auditFiles = @('installer.nsi', 'nsis-config.json')
$legalFiles = @('LICENSE', 'THIRD-PARTY-NOTICES.txt', 'sbom.cdx.json')
$payloadFiles = @('order.exe') + @($legalFiles | ForEach-Object { "release/$_" })
$utf8 = [Text.UTF8Encoding]::new($false)

function Invoke-ReleaseTool([string]$Tool, [string[]]$Arguments) {
    & $Tool @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "$Tool exited with code $LASTEXITCODE."
    }
}

function Get-CargoRegistryPath {
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    [IO.Path]::GetFullPath([IO.Path]::Combine($repo, $cargoHome, 'registry'))
}

function Get-ReleaseRustFlags {
    $registry = Get-CargoRegistryPath
    @("--remap-path-prefix=$registry=/cargo/registry", "--remap-path-prefix=$repo=/order") -join [char]31
}

function Invoke-ReleaseCargoBuild {
    $previousFlags = [Environment]::GetEnvironmentVariable('CARGO_ENCODED_RUSTFLAGS', 'Process')
    try {
        [Environment]::SetEnvironmentVariable('CARGO_ENCODED_RUSTFLAGS', (Get-ReleaseRustFlags), 'Process')
        Invoke-ReleaseTool cargo @('build', '--release', '--locked', '-p', 'order', '--bin', 'order', '--features', 'custom-protocol')
    } finally {
        if ($null -eq $previousFlags) {
            [Environment]::SetEnvironmentVariable('CARGO_ENCODED_RUSTFLAGS', [NullString]::Value, 'Process')
        } else {
            [Environment]::SetEnvironmentVariable('CARGO_ENCODED_RUSTFLAGS', $previousFlags, 'Process')
        }
    }
}

function Read-Json([string]$Path) {
    ConvertFrom-Json -InputObject ([IO.File]::ReadAllText((Get-PlainArtifact $Path).FullName))
}

function Write-Utf8([string]$Path, [string]$Content) {
    [IO.File]::WriteAllText($Path, $Content, $utf8)
}

function Get-StreamSha256([IO.Stream]$Stream) {
    $sha = [Security.Cryptography.SHA256]::Create()
    try { [BitConverter]::ToString($sha.ComputeHash($Stream)).Replace('-', '').ToLowerInvariant() }
    finally { $sha.Dispose() }
}

function Get-Sha256([string]$Path, [switch]$AllowEmpty) {
    $file = Get-PlainArtifact $Path
    if ($file.PSIsContainer -or (!$AllowEmpty -and !$file.Length)) { throw "Expected a file with release content: $Path" }
    $stream = [IO.File]::OpenRead($file.FullName)
    try { Get-StreamSha256 $stream }
    finally { $stream.Dispose() }
}

function Assert-Directory([string]$Path) {
    if (!(Get-PlainArtifact $Path).PSIsContainer) { throw "Expected a directory: $Path" }
}

function New-ReleaseDirectory([string]$Path) {
    $null = [IO.Directory]::CreateDirectory($Path)
    Assert-Directory $Path
}

function Assert-OutputTree([string]$Path, [string[]]$AllowedFiles) {
    if (!(Test-Path -LiteralPath $Path)) { return }
    Assert-Directory $Path
    foreach ($entry in Get-ChildItem -LiteralPath $Path -Force) {
        $null = Get-PlainArtifact $entry.FullName
        if ($entry.PSIsContainer -and $entry.Name -ceq 'release' -and $AllowedFiles -ccontains 'order.exe') {
            Assert-OutputTree $entry.FullName $legalFiles
        } elseif ($entry.PSIsContainer -or $AllowedFiles -cnotcontains $entry.Name) {
            throw "Unexpected entry in the release output directory: $($entry.FullName)"
        }
    }
}

function Assert-PlainTree([string]$Path) {
    foreach ($entry in Get-ChildItem -LiteralPath $Path -Force) {
        $null = Get-PlainArtifact $entry.FullName
        if ($entry.PSIsContainer) { Assert-PlainTree $entry.FullName }
    }
}

function Get-ReleaseConfig {
    $package = Read-Json 'package.json'
    # Windows PowerShell cannot deserialize the npm lockfile's empty package path as a PSObject property.
    $lockText = [IO.File]::ReadAllText((Get-PlainArtifact 'package-lock.json').FullName)
    $rootKey = [regex]::new('("packages"\s*:\s*\{\s*)""(\s*:)')
    $lock = ConvertFrom-Json -InputObject ($rootKey.Replace($lockText, '$1"@order-workspace"$2', 1))
    $tauri = Read-Json 'src-tauri/tauri.conf.json'
    $version = $package.version
    if ($version -cnotmatch '^\d+\.\d+\.\d+$' -or $lock.name -cne $package.name -or
        $lock.version -cne $version -or $lock.packages.'@order-workspace'.version -cne $version -or
        $lock.packages.'@order-workspace'.name -cne $package.name -or $tauri.version -cne $version -or
        $tauri.productName -cne 'Order') {
        throw 'Order versions and package identities must agree across package.json, package-lock.json and tauri.conf.json.'
    }
    $metadata = (Invoke-ReleaseTool cargo @('metadata', '--locked', '--offline', '--no-deps', '--format-version', '1')) |
        ConvertFrom-Json
    $workspace = [IO.File]::ReadAllText((Get-PlainArtifact 'Cargo.toml').FullName)
    $workspacePackage = [regex]::Match($workspace, '(?ms)^\[workspace\.package\][ \t]*\r?\n(.*?)(?=^\[|\z)')
    if (!$workspacePackage.Success -or $workspacePackage.Groups[1].Value -cnotmatch
        ('(?m)^version\s*=\s*"' + [regex]::Escape($version) + '"[ \t]*\r?$')) {
        throw "The Cargo workspace package version must match Order $version."
    }
    $members = @($metadata.packages | Where-Object { $metadata.workspace_members -contains $_.id })
    if (@($members | Where-Object { $_.name -ceq 'order' }).Count -ne 1) {
        throw 'Expected one Order app in Cargo workspace metadata.'
    }
    $cargoLock = [IO.File]::ReadAllText((Get-PlainArtifact 'Cargo.lock').FullName)
    $packages = $cargoLock -split '(?m)^\[\[package\]\]\r?$'
    foreach ($member in $members) {
        $escapedName = [regex]::Escape($member.name)
        $entries = @($packages | Where-Object {
            $_ -cmatch "(?m)^name = `"$escapedName`"\r?$" -and $_ -cnotmatch '(?m)^source = '
        })
        if ($member.version -cne $version -or $entries.Count -ne 1 -or
            $entries[0] -cnotmatch ('(?m)^version = "' + [regex]::Escape($version) + '"\r?$')) {
            throw "The Cargo.toml and Cargo.lock version of $($member.name) must match Order $version."
        }
    }
    $windows = $tauri.bundle.windows
    if ($windows.nsis.installMode -cne 'currentUser' -or $windows.nsis.compression -cne $nsisPins.compression -or
        $windows.webviewInstallMode.type -cne 'skip' -or $windows.nsis.installerHooks -cne 'installer/hooks.nsh' -or
        ($windows.nsis.installerTarget -and $windows.nsis.installerTarget -cne $nsisTarget) -or
        $windows.nsis.template -or $windows.bundleVCRuntime -or $tauri.build.windows.staticVCRuntime -or $tauri.bundle.resources -or
        $tauri.bundle.externalBin -or $tauri.bundle.createUpdaterArtifacts -or $tauri.build.beforeBundleCommand -or
        (Test-Path -LiteralPath 'src-tauri/tauri.windows.conf.json') -or
        (Test-Path -LiteralPath 'src-tauri/Tauri.windows.toml') -or
        (Test-Path -LiteralPath 'src-tauri/tauri.windows.conf.json5')) {
        throw 'Expected the audited per-user NSIS config with zlib compression and WebView2 Runtime installation skipped.'
    }
    $cli = $lock.packages.'node_modules/@tauri-apps/cli'.version
    $cliNative = $lock.packages.'node_modules/@tauri-apps/cli-win32-x64-msvc'.version
    if ($cli -cne $nsisPins.tauriVersion -or $cliNative -cne $cli) {
        throw 'The locked Tauri CLI and its native binary must match the audited NSIS toolchain.'
    }
    [pscustomobject]@{ Version = $version; TauriCli = $cli }
}

function Assert-InstallerToolchain([string]$Source) {
    $cache = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'tauri'
    Assert-Directory $cache
    foreach ($file in $nsisPins.cacheFiles.PSObject.Properties) {
        $path = Join-Path $cache $file.Name
        if ((Get-Sha256 $path) -cne $file.Value) { throw "Unexpected cached NSIS file content: $($file.Name)" }
    }
    $plugin = Join-Path $cache "NSIS-plugins\nsis_tauri_utils-$($nsisPins.pluginVersion)\Plugins\$nsisTarget"
    $sourceFile = Get-PlainArtifact $Source
    $sourceText = [IO.File]::ReadAllText($sourceFile.FullName)
    $pluginDirective = '(?im)^[ \t]*!addplugindir\b[^\r\n]*'
    $macro = '(?i)\bADDITIONALPLUGINSPATH\b'
    $placeholder = '${ADDITIONALPLUGINSPATH}'
    $pluginLines = @([regex]::Matches($sourceText, $pluginDirective) | ForEach-Object { $_.Value.Trim() })
    # Tauri 2.13 leaves this legacy placeholder unbound in the generated template.
    if ($pluginLines.Count -ne 2 -or $pluginLines -notcontains ('!addplugindir "' + $plugin + '"') -or
        $pluginLines -cnotcontains ('!addplugindir "' + $placeholder + '"') -or
        [regex]::Matches($sourceText, $macro).Count -ne 1 -or
        @(Get-ChildItem -LiteralPath $sourceFile.DirectoryName -Force | Where-Object { $_.Name -eq $placeholder }).Count) {
        throw 'Generated NSIS source must use the pinned Tauri installer plugin.'
    }
    $compiler = Join-Path $cache "NSIS-$($nsisPins.nsisVersion)"
    $includes = @(Get-ChildItem -LiteralPath $sourceFile.DirectoryName -File -Recurse -Filter '*.nsh') +
        @(Get-ChildItem -LiteralPath (Join-Path $compiler 'Include') -File -Recurse -Filter '*.nsh') +
        @(
            Get-PlainArtifact (Join-Path $compiler 'nsisconf.nsh')
            Get-PlainArtifact (Join-Path $repo 'src-tauri/installer/hooks.nsh')
        )
    foreach ($include in $includes) {
        $text = [IO.File]::ReadAllText((Get-PlainArtifact $include.FullName).FullName)
        if ($text -match $macro -or $text -match $pluginDirective) {
            throw "Unexpected NSIS plugin directive or macro in $($include.Name)."
        }
    }
}

function Assert-UnsignedPe([string]$Path, [int]$Machine) {
    $file = Assert-OrderExecutable $Path $config.Version
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($file))
    try {
        $stream = $reader.BaseStream
        if ($stream.Length -lt 64 -or $reader.ReadUInt16() -ne 0x5a4d) { throw "Invalid PE executable: $Path" }
        $stream.Position = 60
        $header = $reader.ReadUInt32()
        if ($header -lt 64 -or ($header + 24) -gt $stream.Length) { throw "Invalid PE header: $Path" }
        $stream.Position = $header
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne $Machine) {
            throw "Unexpected PE architecture: $Path"
        }
        $stream.Position = $header + 20
        $optionalSize = $reader.ReadUInt16()
        $stream.Position = $header + 24
        $magic = $reader.ReadUInt16()
        $directoryLength = if ($Machine -eq 0x8664 -and $magic -eq 0x20b) { 112 } elseif (
            $Machine -eq 0x14c -and $magic -eq 0x10b) { 96 } else { throw "Unexpected PE optional header: $Path" }
        if ($optionalSize -lt ($directoryLength + 40) -or ($header + 24 + $optionalSize) -gt $stream.Length) {
            throw "Truncated PE optional header: $Path"
        }
        $stream.Position = $header + 24 + $directoryLength - 4
        $directoryCount = $reader.ReadUInt32()
        if ($directoryCount -le 4) { throw "Missing PE security directory: $Path" }
        $stream.Position = $header + 24 + $directoryLength + 32
        if ($reader.ReadUInt32() -ne 0 -or $reader.ReadUInt32() -ne 0) {
            throw "Expected an unsigned release candidate: $Path"
        }
    } finally {
        $reader.Dispose()
    }
}

function Assert-InstallerSource([string]$Path, [string]$App, [string]$Stage) {
    $source = [IO.File]::ReadAllText((Get-PlainArtifact $Path).FullName)
    $directives = @(
        "Target $nsisTarget", 'SetCompressor /SOLID "zlib"', '!define ARCH "x64"',
        '!define INSTALLMODE "currentUser"', '!define MAINBINARYNAME "order"',
        ('!define VERSION "' + $config.Version + '"'), '!define INSTALLWEBVIEW2MODE ""',
        '!define WEBVIEW2BOOTSTRAPPERPATH ""', '!define WEBVIEW2INSTALLERPATH ""',
        '!define MINIMUMWEBVIEW2VERSION ""', '!define UNINSTALLERSIGNCOMMAND ""'
    )
    foreach ($directive in $directives) {
        if ($source -cnotmatch ('(?m)^\s*' + [regex]::Escape($directive) + '[ \t]*\r?$')) {
            throw "Expected generated NSIS directive $directive."
        }
    }
    $compressors = [regex]::Matches($source, '(?im)^\s*SetCompressor\b.*$')
    $appSource = [regex]::Match($source, '(?m)^!define MAINBINARYSRCPATH "([^"\r\n]+)"\r?$')
    if ($compressors.Count -ne 1 -or !$appSource.Success -or
        [IO.Path]::GetFullPath($appSource.Groups[1].Value) -ne $App) {
        throw 'Unexpected compression or application file in the generated NSIS source.'
    }
    $files = [regex]::Matches($source, '(?im)^[ \t]*File[ \t]+([^\r\n]+)')
    if ($files.Count -ne $payloadFiles.Count -or
        @($files | Where-Object { $_.Groups[1].Value -ceq '"${MAINBINARYSRCPATH}"' }).Count -ne 1) {
        throw 'NSIS must install one order.exe and exactly three release files.'
    }
    foreach ($name in $legalFiles) {
        $destination = [regex]::Escape("release\$name")
        $matches = @($files | ForEach-Object {
            [regex]::Match($_.Groups[1].Value, '^/a "/oname=' + $destination + '" "([^"\r\n]+)"$')
        } | Where-Object { $_.Success })
        if ($matches.Count -ne 1 -or [IO.Path]::GetFullPath($matches[0].Groups[1].Value) -ne
            (Join-Path $Stage "release\$name")) {
            throw "NSIS resource source or destination does not match the staging directory for $name."
        }
    }
}

function Assert-NoPrivateBuildPaths([string]$Path) {
    $privatePaths = [ordered]@{
        'Cargo registry' = Get-CargoRegistryPath
        'checkout' = $repo
        'user profile' = [IO.Path]::GetFullPath($env:USERPROFILE).TrimEnd('\') + '\'
    }
    # Keep enough bytes from each block to see a complete path across a read boundary.
    $overlap = 4 * [int]($privatePaths.Values | Measure-Object -Property Length -Maximum).Maximum
    $buffer = [byte[]]::new(64KB + $overlap)
    $encodings = @([Text.Encoding]::UTF8, [Text.Encoding]::Unicode, [Text.Encoding]::BigEndianUnicode)
    $comparison = [StringComparison]::OrdinalIgnoreCase
    $stream = [IO.File]::OpenRead((Get-PlainArtifact $Path).FullName)
    try {
        $carried = 0
        while (($read = $stream.Read($buffer, $carried, $buffer.Length - $carried)) -gt 0) {
            $available = $carried + $read
            foreach ($encoding in $encodings) {
                # A UTF-16 string in a PE section can start at either byte alignment.
                $alignments = if ($encoding.CodePage -eq 65001) { 1 } else { 2 }
                for ($offset = 0; $offset -lt [Math]::Min($alignments, $available); $offset++) {
                    $text = $encoding.GetString($buffer, $offset, $available - $offset).Replace('/', '\')
                    foreach ($entry in $privatePaths.GetEnumerator()) {
                        if ($text.IndexOf($entry.Value, $comparison) -ge 0) {
                            throw "Staged order.exe contains a private $($entry.Key) path ($($encoding.WebName))."
                        }
                    }
                }
            }
            $carried = [Math]::Min($available, $overlap)
            [Array]::Copy($buffer, $available - $carried, $buffer, 0, $carried)
        }
    } finally {
        $stream.Dispose()
    }
}

function Get-PayloadHashes([string]$Stage) {
    Assert-OutputTree $Stage @('order.exe')
    $application = Join-Path $Stage 'order.exe'
    Assert-UnsignedPe $application 0x8664
    Assert-NoPrivateBuildPaths $application
    $hashes = [ordered]@{}
    foreach ($name in $payloadFiles) { $hashes[$name] = Get-Sha256 (Join-Path $Stage $name) }
    $projectLicense = [IO.File]::ReadAllText((Get-PlainArtifact (Join-Path $repo 'LICENSE')).FullName).Replace("`r`n", "`n")
    $stagedLicense = [IO.File]::ReadAllText((Get-PlainArtifact (Join-Path $Stage 'release/LICENSE')).FullName)
    if ($stagedLicense -cne $projectLicense) {
        throw 'Staged LICENSE differs from the project license.'
    }
    $sbom = Read-Json (Join-Path $Stage 'release/sbom.cdx.json')
    if ($sbom.bomFormat -cne 'CycloneDX' -or $sbom.metadata.component.version -cne $config.Version -or
        !$sbom.components.Count) {
        throw 'Expected a CycloneDX SBOM for the candidate version.'
    }
    $hashes
}

function Write-PortableZip([string]$Archive, [string]$Stage) {
    $zip = [IO.Compression.ZipFile]::Open($Archive, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($name in $payloadFiles) {
            $entry = $zip.CreateEntry($name, [IO.Compression.CompressionLevel]::Optimal)
            $entry.LastWriteTime = [DateTimeOffset]::new(1980, 1, 1, 0, 0, 0, [TimeSpan]::Zero)
            $inputStream = [IO.File]::OpenRead((Join-Path $Stage $name))
            try {
                $outputStream = $entry.Open()
                try { $inputStream.CopyTo($outputStream) }
                finally { $outputStream.Dispose() }
            } finally {
                $inputStream.Dispose()
            }
        }
    } finally {
        $zip.Dispose()
    }
}

function Assert-PortableZip([string]$Archive, $Hashes) {
    $zip = [IO.Compression.ZipFile]::OpenRead((Get-PlainArtifact $Archive).FullName)
    try {
        $names = @($zip.Entries | ForEach-Object { $_.FullName } | Sort-Object)
        if (($names -join "`n") -cne (($payloadFiles | Sort-Object) -join "`n")) {
            throw 'Portable ZIP must contain exactly the four staged files at their original paths.'
        }
        foreach ($entry in $zip.Entries) {
            $stream = $entry.Open()
            try { $hash = Get-StreamSha256 $stream }
            finally { $stream.Dispose() }
            if ($hash -cne $Hashes[$entry.FullName]) { throw "Portable ZIP content differs for $($entry.FullName)." }
        }
    } finally {
        $zip.Dispose()
    }
}

function Get-CandidateManifest([string]$Dist, $Hashes) {
    $artifacts = [ordered]@{}
    foreach ($name in $artifactFiles) { $artifacts[$name] = Get-Sha256 (Join-Path $Dist $name) }
    [ordered]@{
        schemaVersion = 1
        product = 'Order'
        version = $config.Version
        status = 'candidate'
        target = $target
        signing = 'unsigned'
        build = [ordered]@{
            tauriCli = $config.TauriCli
            nsis = $nsisPins.nsisVersion
            nsisTauriUtils = $nsisPins.pluginVersion
            cargoLockSha256 = Get-Sha256 (Join-Path $repo 'Cargo.lock')
            npmLockSha256 = Get-Sha256 (Join-Path $repo 'package-lock.json')
        }
        installer = [ordered]@{
            name = $setupName
            version = $config.Version
            executableArchitecture = $nsisTarget
            installMode = 'currentUser'
            compression = 'zlib'
            webview2Runtime = 'required-existing-runtime'
        }
        portable = [ordered]@{ name = $zipName; version = $config.Version }
        payloadSha256 = $Hashes
        artifactSha256 = $artifacts
    } | ConvertTo-Json -Depth 8
}

function Get-ChecksumFile([string]$Dist) {
    $lines = foreach ($name in ($artifactFiles + 'release-manifest.json' | Sort-Object)) {
        "$(Get-Sha256 (Join-Path $Dist $name))  $name"
    }
    ($lines -join "`n") + "`n"
}

function Confirm-Candidate([string]$Stage, [string]$Dist) {
    Assert-OutputTree $Dist $distFiles
    $hashes = Get-PayloadHashes $Stage
    foreach ($name in $legalFiles) {
        if ((Get-Sha256 (Join-Path $Dist $name)) -cne $hashes["release/$name"]) {
            throw "External release file differs from the staged file: $name"
        }
    }
    Assert-UnsignedPe (Join-Path $Dist $setupName) 0x14c
    Assert-PortableZip (Join-Path $Dist $zipName) $hashes
    $manifestPath = (Get-PlainArtifact (Join-Path $Dist 'release-manifest.json')).FullName
    if (((Read-Json $manifestPath) | ConvertTo-Json -Depth 8) -cne (Get-CandidateManifest $Dist $hashes)) {
        throw 'The release manifest does not match the candidate and its hashes.'
    }
    $sumsPath = (Get-PlainArtifact (Join-Path $Dist 'SHA256SUMS')).FullName
    if ([IO.File]::ReadAllText($sumsPath) -cne (Get-ChecksumFile $Dist)) {
        throw 'SHA256SUMS does not match the release candidate.'
    }
}

function Invoke-UiBuild([string]$Evidence) {
    $types = (Get-PlainArtifact 'ui/src/types.ts').FullName
    $original = [IO.File]::ReadAllBytes($types)
    $originalHash = Get-Sha256 $types
    $originalText = [IO.File]::ReadAllText($types).Replace("`r`n", "`n")
    $env:ORDER_RELEASE_UI_EVIDENCE = $Evidence
    try {
        Invoke-ReleaseTool npm.cmd @('run', 'build:ui')
        if ([IO.File]::ReadAllText($types).Replace("`r`n", "`n") -cne $originalText) {
            throw 'Generated ui/src/types.ts differs from the release inputs. Update the bindings before packaging.'
        }
    } finally {
        if (!(Test-Path -LiteralPath $types) -or (Get-Sha256 $types -AllowEmpty) -cne $originalHash) {
            [IO.File]::WriteAllBytes($types, $original)
        }
    }
}

function Publish-Candidate([string]$Stage, [string]$Dist, [string]$Audit) {
    $moves = [Collections.Generic.List[object]]::new()
    $previousStage = Join-Path $run 'previous-stage'
    $previousDist = Join-Path $run 'previous-dist'
    $previousAudit = Join-Path $run 'previous-audit'
    try {
        Assert-OutputTree $stageDirectory @('order.exe')
        Assert-OutputTree $distDirectory $distFiles
        Assert-OutputTree $auditDirectory $auditFiles
        $plan = @(
            @{ From = $stageDirectory; To = $previousStage }, @{ From = $distDirectory; To = $previousDist },
            @{ From = $auditDirectory; To = $previousAudit }, @{ From = $Stage; To = $stageDirectory },
            @{ From = $Dist; To = $distDirectory }, @{ From = $Audit; To = $auditDirectory }
        )
        foreach ($move in $plan) {
            if (Test-Path -LiteralPath $move.From) {
                [IO.Directory]::Move($move.From, $move.To)
                $moves.Add($move)
            }
        }
    } catch {
        for ($index = $moves.Count - 1; $index -ge 0; $index--) {
            $move = $moves[$index]
            [IO.Directory]::Move($move.To, $move.From)
        }
        throw
    }
}

function New-Candidate {
    $rust = Invoke-ReleaseTool rustc @('-vV')
    if ($rust -cnotcontains "host: $target") { throw "Order release preparation requires a native $target Rust toolchain." }
    foreach ($package in 'cli', 'cli-win32-x64-msvc') {
        $installed = Read-Json "node_modules/@tauri-apps/$package/package.json"
        if ($installed.version -cne $config.TauriCli) { throw 'Install the locked dependencies with npm ci --ignore-scripts.' }
    }
    $lockHashes = [ordered]@{ 'Cargo.lock' = Get-Sha256 'Cargo.lock'; 'package-lock.json' = Get-Sha256 'package-lock.json' }
    $env:CARGO_TARGET_DIR = $cargoDirectory
    $env:CARGO_BUILD_TARGET = $null
    $env:CARGO_PROFILE_DEV_DEBUG = '0'
    $env:CARGO_INCREMENTAL = '0'
    $env:TAURI_CONFIG = $null
    Invoke-ReleaseTool npm.cmd @('run', 'check:licenses')
    $uiEvidence = Join-Path $releaseDirectory 'ui-modules.json'
    if (Test-Path -LiteralPath $uiEvidence) { $null = Get-Sha256 $uiEvidence }
    Invoke-UiBuild $uiEvidence
    Invoke-ReleaseCargoBuild
    foreach ($name in $lockHashes.Keys) {
        if ((Get-Sha256 $name) -cne $lockHashes[$name]) { throw "$name changed during release preparation." }
    }

    $components = Join-Path $run 'components'
    $stage = Join-Path $run $payloadName
    $legal = Join-Path $stage 'release'
    $dist = Join-Path $run 'dist'
    $audit = Join-Path $run 'nsis-audit'
    New-ReleaseDirectory $legal
    New-ReleaseDirectory $dist
    Invoke-ReleaseTool node @('tools/release/components.mjs', '--out-dir', $components, '--ui-evidence', $uiEvidence)
    Invoke-ReleaseTool node @('tools/release/artifacts.mjs', '--components', $components, '--out-dir', $legal)
    $application = Join-Path $cargoDirectory 'release/order.exe'
    Assert-Directory (Split-Path -Parent $application)
    Copy-Item -LiteralPath (Get-PlainArtifact $application).FullName -Destination (Join-Path $stage 'order.exe')
    $hashes = Get-PayloadHashes $stage

    # The bundler replaces its NSIS work directory. Give it a fresh target tree and an exact copy of the Cargo output.
    $bundleTarget = Join-Path $run 'bundle-target'
    $bundleRelease = Join-Path $bundleTarget 'release'
    New-ReleaseDirectory $bundleRelease
    $bundleApp = Join-Path $bundleRelease 'order.exe'
    Copy-Item -LiteralPath $application -Destination $bundleApp
    if ((Get-Sha256 $bundleApp) -cne $hashes['order.exe']) { throw 'The NSIS application input differs from the staged application.' }
    $resources = [ordered]@{}
    foreach ($name in $legalFiles) {
        $resources["../target/order-release/$runName/$payloadName/release/$name"] = "release/$name"
    }
    $overlay = Join-Path $run 'nsis-config.json'
    Write-Utf8 $overlay (@{ bundle = @{ resources = $resources } } | ConvertTo-Json -Depth 5)
    $env:CARGO_TARGET_DIR = $bundleTarget
    # A missing compiler at this path makes Tauri use its own pinned Windows toolchain.
    $env:NSIS_PATH = $run
    Invoke-ReleaseTool node @('node_modules/@tauri-apps/cli/tauri.js', 'bundle', '--ci', '--no-sign', '--no-binary-patching',
        '--features', 'custom-protocol', '--bundles', 'nsis', '--config', $overlay)
    $nsisSource = Join-Path $bundleRelease 'nsis/x64/installer.nsi'
    Assert-InstallerSource $nsisSource $bundleApp $stage
    Assert-InstallerToolchain $nsisSource
    New-ReleaseDirectory $audit
    Copy-Item -LiteralPath $nsisSource, $overlay -Destination $audit
    if ((Get-Sha256 $bundleApp) -cne $hashes['order.exe']) { throw 'Bundling modified the application binary.' }
    $setup = Join-Path $bundleRelease "bundle/nsis/$setupName"
    Copy-Item -LiteralPath (Get-PlainArtifact $setup).FullName -Destination (Join-Path $dist $setupName)
    foreach ($name in $legalFiles) {
        Copy-Item -LiteralPath (Join-Path $legal $name) -Destination (Join-Path $dist $name)
    }
    Write-PortableZip (Join-Path $dist $zipName) $stage
    Write-Utf8 (Join-Path $dist 'release-manifest.json') ((Get-CandidateManifest $dist $hashes) + "`n")
    Write-Utf8 (Join-Path $dist 'SHA256SUMS') (Get-ChecksumFile $dist)
    Confirm-Candidate $stage $dist
    Publish-Candidate $stage $dist $audit
}

if ($env:OS -ne 'Windows_NT' -or ![Environment]::Is64BitOperatingSystem) {
    throw 'Order release preparation and verification require x64 Windows.'
}
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
Push-Location -LiteralPath $repo
$lock = $null
$run = $null
$success = $false
$originalEnv = @{}
try {
    for ($directory = [IO.DirectoryInfo]::new($repo); $directory; $directory = $directory.Parent) {
        Assert-Directory $directory.FullName
    }
    $nsisPins = Read-Json 'tools/release/nsis-pins.json'
    $nsisTarget = $nsisPins.installerTarget
    $config = Get-ReleaseConfig
    $payloadName = "Order_$($config.Version)_x64"
    $setupName = "$payloadName-setup.exe"
    $zipName = "$payloadName-portable.zip"
    $artifactFiles = @($setupName, $zipName) + $legalFiles
    $distFiles = $artifactFiles + @('release-manifest.json', 'SHA256SUMS')
    $stageDirectory = Join-Path $releaseDirectory $payloadName
    foreach ($directory in $targetDirectory, $releaseDirectory) {
        if ($VerifyOnly) { Assert-Directory $directory } else { New-ReleaseDirectory $directory }
    }
    $lockPath = Join-Path $releaseDirectory '.release.lock'
    if (Test-Path -LiteralPath $lockPath) { $null = Get-PlainArtifact $lockPath }
    $lockMode = if ($VerifyOnly) { 'Open' } else { 'OpenOrCreate' }
    try { $lock = [IO.File]::Open($lockPath, $lockMode, 'ReadWrite', 'None') }
    catch { throw 'The release workspace is locked or its lock file cannot be opened.' }
    if ($VerifyOnly) {
        Confirm-Candidate $stageDirectory $distDirectory
    } else {
        Assert-OutputTree $stageDirectory @('order.exe')
        Assert-OutputTree $distDirectory $distFiles
        Assert-OutputTree $auditDirectory $auditFiles
        New-ReleaseDirectory $cargoDirectory
        $runName = '.release-' + [guid]::NewGuid().ToString('N')
        $run = Join-Path $releaseDirectory $runName
        New-ReleaseDirectory $run
        foreach ($name in 'CARGO_TARGET_DIR', 'CARGO_BUILD_TARGET', 'CARGO_PROFILE_DEV_DEBUG', 'CARGO_INCREMENTAL',
            'TAURI_CONFIG', 'NSIS_PATH', 'ORDER_RELEASE_UI_EVIDENCE') {
            $originalEnv[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
        }
        New-Candidate
    }
    $success = $true
    Write-Output "PASS Order $($config.Version) unsigned candidate at $distDirectory"
} finally {
    try {
        if ($run -and $success) {
            $resolved = (Get-PlainArtifact $run).FullName
            if ([IO.Path]::GetDirectoryName($resolved) -ne $releaseDirectory -or
                [IO.Path]::GetFileName($resolved) -cne $runName) {
                throw "Refusing to remove an unexpected temporary release directory: $resolved"
            }
            Assert-PlainTree $resolved
            Remove-Item -LiteralPath $resolved -Recurse -Force
        } elseif ($run) {
            Write-Warning "Release preparation failed. Its temporary files are at $run."
        }
    } finally {
        foreach ($name in $originalEnv.Keys) { [Environment]::SetEnvironmentVariable($name, $originalEnv[$name], 'Process') }
        if ($lock) { $lock.Dispose() }
        Pop-Location
    }
}
