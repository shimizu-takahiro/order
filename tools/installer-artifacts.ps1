function Get-PlainArtifact([string]$Path) {
    $item = Get-Item -LiteralPath $Path -Force
    if ($item.PSProvider.Name -ne 'FileSystem' -or
        ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Expected a regular filesystem path: $Path"
    }
    $item
}

function Get-ArtifactInventory([string]$Directory) {
    $root = Get-PlainArtifact $Directory
    if (!$root.PSIsContainer) {
        throw "Expected a directory: $Directory"
    }
    $inventory = @{}
    $pending = [Collections.Generic.Stack[string]]::new()
    $pending.Push($root.FullName)
    $prefix = $root.FullName.TrimEnd('\') + '\'
    while ($pending.Count) {
        foreach ($entry in Get-ChildItem -LiteralPath $pending.Pop() -Force) {
            if ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint) {
                throw "Unexpected reparse point: $($entry.FullName)"
            }
            if ($entry.PSIsContainer) {
                $pending.Push($entry.FullName)
            } else {
                $inventory[$entry.FullName.Substring($prefix.Length)] =
                    (Get-FileHash -LiteralPath $entry.FullName -Algorithm SHA256).Hash
            }
        }
    }
    $inventory
}

function Assert-ArtifactInventory([hashtable]$Actual, [hashtable]$Expected, [string]$Stage) {
    foreach ($name in $Expected.Keys) {
        if ($Actual[$name] -ne $Expected[$name]) {
            throw "$Stage is missing $name or its SHA-256 changed."
        }
    }
    foreach ($name in $Actual.Keys) {
        if (!$Expected.ContainsKey($name)) {
            throw "$Stage has an unexpected file: $name"
        }
    }
}

function Assert-OrderExecutable([string]$Path, [string]$Version) {
    $file = Get-PlainArtifact $Path
    $info = [Diagnostics.FileVersionInfo]::GetVersionInfo($file.FullName)
    if ($file.PSIsContainer -or $info.ProductName -ne 'Order' -or $info.FileVersion -ne $Version) {
        throw "Expected Order $Version at $Path. Found '$($info.ProductName)' '$($info.FileVersion)'."
    }
    $file.FullName
}
