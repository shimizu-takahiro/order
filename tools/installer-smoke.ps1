# Exercise trusted x64, per-user Order installers on Windows.
[CmdletBinding(DefaultParameterSetName = 'Run')]
param(
    [Parameter(Mandatory, ParameterSetName = 'Run')][string]$Setup,
    [Parameter(Mandatory, ParameterSetName = 'Run')][ValidatePattern('^[a-fA-F0-9]{64}$')][string]$SetupSha256,
    [Parameter(Mandatory, ParameterSetName = 'Run')][string]$PayloadDirectory,
    [Parameter(ParameterSetName = 'Run')][string]$ExpectedVersion = '0.2.0',
    [Parameter(ParameterSetName = 'Run')][string]$PreviousSetup,
    [Parameter(ParameterSetName = 'Run')][ValidatePattern('^[a-fA-F0-9]{64}$')][string]$PreviousSetupSha256,
    [Parameter(ParameterSetName = 'Run')][string]$PreviousVersion,
    [Parameter(ParameterSetName = 'Run')][string]$NsisCompiler,
    [Parameter(ParameterSetName = 'Run')][switch]$RunApplicationSmoke,
    [Parameter(ParameterSetName = 'Run')][string]$ShellFixture,
    [Parameter(ParameterSetName = 'Run')][string]$ScriptedAgent,
    [Parameter(Mandatory, ParameterSetName = 'Preflight')][switch]$PreflightOnly,
    [switch]$PreserveShellRegistration
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'installer-artifacts.ps1')

$vendorKey = 'Software\Order'
$productKey = "$vendorKey\Order"
$uninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\Order'
$runKey = 'Software\Microsoft\Windows\CurrentVersion\Run'
$views = @('Registry64', 'Registry32')
$bundleId = 'io.github.shimizu-takahiro.order'

function Open-RegistryKey($Hive, $View, [string]$Path, [switch]$Writable) {
    $baseKey = [Microsoft.Win32.RegistryKey]::OpenBaseKey($Hive, $View)
    try {
        $baseKey.OpenSubKey($Path, $Writable.IsPresent)
    } finally {
        $baseKey.Dispose()
    }
}

function Get-RegistryValue($Hive, $View, [string]$Path, [string]$Name) {
    $key = Open-RegistryKey $Hive $View $Path
    if ($key) {
        try {
            if ($key.GetValueNames() -contains $Name) {
                [pscustomobject]@{
                    Name = $Name
                    Kind = $key.GetValueKind($Name).ToString()
                    Data = $key.GetValue($Name, $null, 'DoNotExpandEnvironmentNames')
                }
            }
        } finally {
            $key.Dispose()
        }
    }
}

function Get-StartupEntries {
    foreach ($view in $views) {
        Get-RegistryValue CurrentUser $view $runKey 'Order'
        Get-RegistryValue CurrentUser $view $runKey 'Order Launcher'
    }
}

function Assert-OrderStopped {
    if (Get-Process -Name order -ErrorAction SilentlyContinue) {
        throw 'Close Order before running the installer smoke test.'
    }
}

function Assert-CleanInstallContext {
    if (![Environment]::Is64BitOperatingSystem) {
        throw 'This test requires x64 Windows.'
    }
    Assert-OrderStopped
    foreach ($hive in 'CurrentUser', 'LocalMachine') {
        foreach ($view in $views) {
            foreach ($path in $productKey, $uninstallKey, "Software\Classes\AppUserModelId\$bundleId") {
                $key = Open-RegistryKey $hive $view $path
                if ($key) {
                    $key.Dispose()
                    throw "Existing registration at $hive/$view/$path. Use a clean test account."
                }
            }
        }
    }
    $startup = @(Get-StartupEntries)
    if ($startup.Name -contains 'Order' -or ($startup.Count -and !$PreserveShellRegistration)) {
        throw 'Existing Order startup registration. Use a clean test account.'
    }

    $roaming = [Environment]::GetFolderPath('ApplicationData')
    $local = [Environment]::GetFolderPath('LocalApplicationData')
    foreach ($directory in $local, ([Environment]::GetFolderPath('ProgramFiles')),
        ([Environment]::GetFolderPath('ProgramFilesX86'))) {
        if ($directory) {
            foreach ($name in 'order.exe', 'uninstall.exe') {
                if (Test-Path -LiteralPath (Join-Path $directory "Order\$name")) {
                    throw 'An Order application or uninstaller already exists in a default install directory.'
                }
            }
        }
    }
    if (!$PreserveShellRegistration) {
        foreach ($directory in $roaming, $local) {
            foreach ($name in 'Order', $bundleId) {
                if (Test-Path -LiteralPath (Join-Path $directory $name)) {
                    throw 'Order data already exists in this account. Use a clean account or -PreserveShellRegistration.'
                }
            }
        }
    }
    $shortcutPaths = @(
        foreach ($folder in 'DesktopDirectory', 'CommonDesktopDirectory', 'Programs', 'CommonPrograms') {
            $directory = [Environment]::GetFolderPath($folder)
            if ($directory) {
                Join-Path $directory 'Order.lnk'
                Join-Path $directory 'Order\Order.lnk'
            }
        }
        Join-Path $roaming 'Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\Order.lnk'
    )
    foreach ($path in $shortcutPaths) {
        if (Test-Path -LiteralPath $path) {
            throw "Existing Order shortcut: $path. Use a clean test account."
        }
    }
    $edgeKey = 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
    $runtime = Get-RegistryValue LocalMachine Registry32 $edgeKey 'pv'
    if (!$runtime -or !$runtime.Data) {
        $runtime = Get-RegistryValue CurrentUser Registry64 $edgeKey 'pv'
    }
    if (!$runtime -or ($runtime.Data -as [version]) -le [version]'0.0.0.0') {
        throw 'WebView2 Runtime must already be installed before running the smoke test.'
    }
    $shortcutPaths
}

function Assert-Sha256([string]$Path, [string]$Expected) {
    $actual = (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash
    if ($actual -ne $Expected) {
        throw "SHA-256 mismatch for $Path (expected $Expected, found $actual)."
    }
}

function Invoke-Installer([string]$Path, [string]$Arguments, [int]$ExpectedExitCode = 0) {
    $settings = @{
        FilePath = $Path
        ArgumentList = $Arguments
        WorkingDirectory = $root
        WindowStyle = 'Hidden'
        PassThru = $true
    }
    $process = Start-Process @settings
    try {
        if (!$process.WaitForExit(120000)) {
            $script:installerMayBeRunning = $true
            throw "Installer process $($process.Id) timed out. Temporary fixture retained at $root."
        }
        if ($process.ExitCode -ne $ExpectedExitCode) {
            throw "Installer $(Split-Path -Leaf $Path) exited with code $($process.ExitCode), expected $ExpectedExitCode."
        }
    } finally {
        $process.Dispose()
    }
}

function Invoke-HookFixture(
    [string]$Source,
    [string]$Name,
    [string[]]$Definitions = @(),
    [int]$ExpectedExitCode = 0
) {
    $fixturePath = Join-Path $root "$Name.exe"
    $hook = Join-Path $repo 'src-tauri\installer\hooks.nsh'
    $compilerArguments = @('/V2', '/WX', "/DOUT_FILE=$fixturePath", "/DHOOK_FILE=$hook") +
        $Definitions + (Join-Path $PSScriptRoot $Source)
    & $compiler.FullName @compilerArguments
    if ($LASTEXITCODE -ne 0) {
        throw "Could not compile $Name."
    }
    Invoke-Installer $fixturePath '/S' $ExpectedExitCode
}

function Invoke-InstalledApplicationSmoke {
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = $node
    $start.WorkingDirectory = $repo
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.Arguments = '"{0}" "{1}" "{2}"' -f (Join-Path $PSScriptRoot 'shell-smoke.mjs'),
        (Join-Path $install 'order.exe'), $shellFixtureFile.FullName
    $start.EnvironmentVariables.Clear()
    foreach ($name in 'SystemRoot', 'SystemDrive', 'windir', 'ComSpec', 'ProgramData',
        'ProgramFiles', 'ProgramFiles(x86)', 'ProgramW6432', 'CommonProgramFiles',
        'CommonProgramFiles(x86)', 'CommonProgramW6432', 'TEMP', 'TMP') {
        $value = [Environment]::GetEnvironmentVariable($name, 'Process')
        if ($value) {
            $start.EnvironmentVariables[$name] = $value
        }
    }
    $systemDirectory = Join-Path $start.EnvironmentVariables['SystemRoot'] 'System32'
    $start.EnvironmentVariables['Path'] = $systemDirectory + ';' + (Join-Path $systemDirectory 'WindowsPowerShell\v1.0')
    $start.EnvironmentVariables['ORDER_PROVIDER_SUITE'] = '1'
    $start.EnvironmentVariables['ORDER_SKIP_PERFORMANCE'] = '1'
    $start.EnvironmentVariables['ORDER_SCRIPTED_AGENT'] = $scriptedAgentFile.FullName
    $process = [Diagnostics.Process]::Start($start)
    try {
        $process.WaitForExit()
        if ($process.ExitCode -ne 0) {
            throw "Installed Order failed the private desktop smoke test with exit code $($process.ExitCode)."
        }
    } finally {
        $process.Dispose()
    }
}

function Assert-OwnedRegistration {
    $path = Get-RegistryValue CurrentUser Registry64 $uninstallKey 'InstallLocation'
    $command = Get-RegistryValue CurrentUser Registry64 $uninstallKey 'UninstallString'
    $product = Get-RegistryValue CurrentUser Registry64 $productKey ''
    if (!$path -or $path.Data -ne ('"{0}"' -f $install) -or
        !$command -or $command.Data -ne ('"{0}"' -f $uninstaller) -or
        !$product -or $product.Data -ne $install) {
        throw "The Order registry entries do not identify the test install at $install."
    }
}

function Assert-InstalledVersion([string]$Version) {
    Assert-OwnedRegistration
    $entry = Get-RegistryValue CurrentUser Registry64 $uninstallKey 'DisplayVersion'
    if (!$entry -or $entry.Data -ne $Version) {
        throw "Expected Order $Version in the per-user uninstall registration."
    }
    $null = Assert-OrderExecutable (Join-Path $install 'order.exe') $Version
}

function Invoke-OwnedUninstall([switch]$Update) {
    Assert-OrderStopped
    Assert-OwnedRegistration
    $null = Get-ArtifactInventory $install
    $file = Get-PlainArtifact $uninstaller
    # Running the original uninstaller with _?= keeps its own EXE locked.
    $copy = Join-Path $root ('uninstall-' + [guid]::NewGuid().ToString('N') + '.exe')
    Copy-Item -LiteralPath $file.FullName -Destination $copy
    $flags = if ($Update) { '/S /UPDATE' } else { '/S' }
    Invoke-Installer $copy "$flags _?=$install"
    $key = Open-RegistryKey CurrentUser Registry64 $uninstallKey
    if ($key) {
        $key.Dispose()
        throw 'Uninstall left its registration.'
    }
    if (Test-Path -LiteralPath $install) {
        throw "Uninstall left its payload at $install."
    }
}

function Remove-OwnedProductRegistration([bool]$HadVendorKey) {
    $key = Open-RegistryKey CurrentUser Registry64 $productKey
    if ($key) {
        try {
            if ($key.GetValue('') -ne $install -or $key.SubKeyCount -ne 0 -or
                @($key.GetValueNames() | Where-Object { $_ -notin '', 'Installer Language' }).Count) {
                throw 'The remaining product key is not owned by this test.'
            }
        } finally {
            $key.Dispose()
        }
        $vendor = Open-RegistryKey CurrentUser Registry64 $vendorKey -Writable
        try {
            $vendor.DeleteSubKey('Order')
        } finally {
            $vendor.Dispose()
        }
    }
    if (!$HadVendorKey) {
        $software = Open-RegistryKey CurrentUser Registry64 'Software' -Writable
        try {
            $vendor = $software.OpenSubKey('Order')
            if ($vendor) {
                try {
                    $empty = !$vendor.SubKeyCount -and !$vendor.ValueCount
                } finally {
                    $vendor.Dispose()
                }
                if ($empty) {
                    $software.DeleteSubKey('Order')
                }
            }
        } finally {
            $software.Dispose()
        }
    }
}

function Assert-StagePreserved([string]$Stage) {
    Assert-ArtifactInventory (Get-ArtifactInventory $profile) $profileBefore "$Stage profile"
    $startupNow = ConvertTo-Json -InputObject @(Get-StartupEntries) -Compress
    if ($startupNow -cne $startupBefore) {
        throw "$Stage changed Order startup registration."
    }
    foreach ($path in $shortcutPaths) {
        if (Test-Path -LiteralPath $path) {
            throw "$Stage created an Order shortcut at $path."
        }
    }
    Write-Output "PASS $Stage preserved all $($profileBefore.Count) profile files and startup registration"
}

if ($PreflightOnly) {
    $null = Assert-CleanInstallContext
    Write-Output 'PASS installer smoke preflight'
    return
}

if ([bool]$PreviousSetup -ne [bool]$PreviousSetupSha256 -or [bool]$PreviousSetup -ne [bool]$PreviousVersion) {
    throw 'Specify -PreviousSetup, -PreviousSetupSha256 and -PreviousVersion together.'
}
if ($PreviousSetup -and ($PreviousVersion -as [version]) -ge ($ExpectedVersion -as [version])) {
    throw '-PreviousVersion must precede -ExpectedVersion.'
}
$setupPath = Assert-OrderExecutable $Setup $ExpectedVersion
$payload = Get-PlainArtifact $PayloadDirectory
if (!$payload.PSIsContainer) {
    throw '-PayloadDirectory must be a directory.'
}
$null = Assert-OrderExecutable (Join-Path $payload.FullName 'order.exe') $ExpectedVersion
if ($PreviousSetup) {
    $previousPath = Assert-OrderExecutable $PreviousSetup $PreviousVersion
}
if (!$NsisCompiler) {
    $pins = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'release\nsis-pins.json') -Raw | ConvertFrom-Json
    $NsisCompiler = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) "tauri\NSIS-$($pins.nsisVersion)\makensis.exe"
}
$compiler = Get-PlainArtifact $NsisCompiler

$repo = Split-Path -Parent $PSScriptRoot
if ($RunApplicationSmoke) {
    $examples = Join-Path $repo 'target\order-release\cargo\release\examples'
    if (!$ShellFixture) { $ShellFixture = Join-Path $examples 'shell_fixture.exe' }
    if (!$ScriptedAgent) { $ScriptedAgent = Join-Path $examples 'scripted_agent.exe' }
    $shellFixtureFile = Get-PlainArtifact $ShellFixture
    $scriptedAgentFile = Get-PlainArtifact $ScriptedAgent
    if ($shellFixtureFile.PSIsContainer -or $scriptedAgentFile.PSIsContainer) {
        throw 'The application smoke test requires the shell_fixture and scripted_agent executables.'
    }
    $nodeCommand = Get-Command node.exe -CommandType Application | Select-Object -First 1
    $nodeFile = Get-PlainArtifact $nodeCommand.Source
    if ($nodeFile.PSIsContainer) {
        throw 'The application smoke test requires a regular node.exe file.'
    }
    $node = $nodeFile.FullName
}

$base = (Get-PlainArtifact ([IO.Path]::GetTempPath())).FullName.TrimEnd('\')
$id = [guid]::NewGuid().ToString('N')
$root = Join-Path $base "order-package-$id"
$install = Join-Path $root 'Installed Order'
$uninstaller = Join-Path $install 'uninstall.exe'
$profile = Join-Path $root 'profile'
$mutex = [Threading.Mutex]::new($false, ('Global\OrderInstallerSmoke-' +
    [Security.Principal.WindowsIdentity]::GetCurrent().User.Value))
$locked = $false
$created = $false
$script:installerMayBeRunning = $false
$oldEnv = @{}
$failed = $false
try {
    try {
        $locked = $mutex.WaitOne(0)
    } catch [Threading.AbandonedMutexException] {
        $locked = $true
    }
    if (!$locked) {
        throw 'An Order installer smoke test is already running under this account.'
    }
    $shortcutPaths = @(Assert-CleanInstallContext)
    $startupBefore = ConvertTo-Json -InputObject @(Get-StartupEntries) -Compress
    $vendor = Open-RegistryKey CurrentUser Registry64 $vendorKey
    $hadVendor = $null -ne $vendor
    if ($vendor) { $vendor.Dispose() }

    # Reject junctions or symlinks in the TEMP path before writing or removing a tree.
    for ($directory = [IO.DirectoryInfo]::new($base); $directory; $directory = $directory.Parent) {
        $null = Get-PlainArtifact $directory.FullName
    }
    $null = New-Item -ItemType Directory -Path $root
    $created = $true
    foreach ($name in 'APPDATA', 'LOCALAPPDATA', 'TEMP', 'TMP') {
        $oldEnv[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
    }
    $env:TEMP = $root
    $env:TMP = $root
    $candidate = Join-Path $root 'candidate-setup.exe'
    Copy-Item -LiteralPath $setupPath -Destination $candidate
    Assert-Sha256 $candidate $SetupSha256
    if ($PreviousSetup) {
        $previous = Join-Path $root 'previous-setup.exe'
        Copy-Item -LiteralPath $previousPath -Destination $previous
        Assert-Sha256 $previous $PreviousSetupSha256
    }

    $testKey = "Software\OrderInstallerTest-$id"
    Invoke-HookFixture 'startup-hook-test.nsi' 'startup-hook' @("/DORDER_RUN_KEY=$testKey")
    Write-Output 'PASS uninstall hook preserves update and portable registrations and removes its own value'

    $prerequisiteFixture = 'prerequisite-hook-test.nsi'
    Invoke-HookFixture $prerequisiteFixture 'prerequisites-present'
    $missingKey = "Software\OrderPrerequisiteFixture-$id"
    Invoke-HookFixture $prerequisiteFixture 'missing-webview2' @("/DORDER_WEBVIEW2_REG_KEY=$missingKey") -ExpectedExitCode 2
    $missingDirectory = Join-Path $root 'missing-system-directory'
    Invoke-HookFixture $prerequisiteFixture 'missing-vc-runtime' @("/DORDER_NATIVE_SYSTEM_DIRECTORY=$missingDirectory") -ExpectedExitCode 2
    Write-Output 'PASS silent prerequisite hook accepts installed runtimes and exits 2 for missing WebView2 or VC++'

    $env:APPDATA = Join-Path $profile 'roaming'
    $env:LOCALAPPDATA = Join-Path $profile 'local'
    $threadId = '76182223-d803-4757-88f3-ca54f44e7045'
    $fixture = [ordered]@{
        'roaming\Order\config.toml' = "# Retention fixture" + [Environment]::NewLine + '[launcher]'
        'local\Order\state.json' = '{"positions":{"display":[120,240]},"workspace":"Default"}'
        "local\Order\threads\$threadId\thread.json" = ('{{"id":"{0}"}}' -f $threadId)
        "local\Order\threads\$threadId\events.jsonl" = '{"kind":"user","text":"Retention fixture"}'
        "local\Order\threads\$threadId\attachments\sample.txt" = 'Archived attachment bytes'
        'vault\_assets\sample.txt' = 'Published asset bytes'
        'vault\retention.md' = '[Attachment](_assets/sample.txt)'
    }
    foreach ($relative in $fixture.Keys) {
        $file = Join-Path $profile $relative
        $null = [IO.Directory]::CreateDirectory((Split-Path -Parent $file))
        [IO.File]::WriteAllText($file, $fixture[$relative])
    }
    $profileBefore = Get-ArtifactInventory $profile

    if ($PreviousSetup) {
        Invoke-Installer $previous "/S /NS /D=$install"
        Assert-InstalledVersion $PreviousVersion
        $previousPayload = Get-ArtifactInventory $install
        Assert-StagePreserved "Install $PreviousVersion"
        Invoke-Installer $candidate "/S /NS /UPDATE /D=$install"
    } else {
        Invoke-Installer $candidate "/S /NS /D=$install"
    }
    Assert-InstalledVersion $ExpectedVersion
    $inspection = @{
        InstallDirectory = $install
        PayloadDirectory = $payload.FullName
        ExpectedVersion = $ExpectedVersion
    }
    & (Join-Path $PSScriptRoot 'inspect-installed-payload.ps1') @inspection
    $candidatePayload = Get-ArtifactInventory $install
    $stage = if ($PreviousSetup) { "Upgrade $PreviousVersion to $ExpectedVersion" } else { "Install $ExpectedVersion" }
    Assert-StagePreserved $stage

    if ($RunApplicationSmoke) {
        Invoke-InstalledApplicationSmoke
    }

    if ($PreviousSetup) {
        # A silent downgrade overlays files and leaves resources introduced by the candidate.
        Invoke-OwnedUninstall -Update
        Assert-StagePreserved "Remove $ExpectedVersion for rollback"
        Invoke-Installer $previous "/S /NS /UPDATE /D=$install"
        Assert-InstalledVersion $PreviousVersion
        Assert-ArtifactInventory (Get-ArtifactInventory $install) $previousPayload 'Rolled-back installation'
        Assert-StagePreserved "Rollback $ExpectedVersion to $PreviousVersion"

        Invoke-Installer $candidate "/S /NS /UPDATE /D=$install"
        Assert-InstalledVersion $ExpectedVersion
        Assert-ArtifactInventory (Get-ArtifactInventory $install) $candidatePayload 'Re-upgraded installation'
        Assert-StagePreserved "Re-upgrade $PreviousVersion to $ExpectedVersion"
    }

    Invoke-OwnedUninstall -Update:$PreserveShellRegistration
    $stage = if ($PreserveShellRegistration) { 'Update-mode uninstall' } else { 'Standard uninstall' }
    Assert-StagePreserved "$stage of $ExpectedVersion"
} catch {
    $failed = $true
    throw
} finally {
    try {
        if ($created -and !$installerMayBeRunning) {
            $key = Open-RegistryKey CurrentUser Registry64 $uninstallKey
            if ($key) {
                $key.Dispose()
                Invoke-OwnedUninstall -Update
            }
            Remove-OwnedProductRegistration $hadVendor

            $resolved = (Get-PlainArtifact $root).FullName
            if ([IO.Path]::GetDirectoryName($resolved) -ne $base -or
                [IO.Path]::GetFileName($resolved) -cne "order-package-$id") {
                throw "Refusing to remove an unexpected test directory: $resolved"
            }
            $null = Get-ArtifactInventory $resolved
            Remove-Item -LiteralPath $resolved -Recurse -Force
        }
    } catch {
        if (!$failed) { throw }
        Write-Warning "Cleanup incomplete at $root. $($_.Exception.Message)"
    } finally {
        foreach ($name in $oldEnv.Keys) {
            [Environment]::SetEnvironmentVariable($name, $oldEnv[$name], 'Process')
        }
        if ($locked) { $mutex.ReleaseMutex() }
        $mutex.Dispose()
    }
}
