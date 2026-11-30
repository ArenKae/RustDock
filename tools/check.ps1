$ErrorActionPreference = 'Stop'

function Invoke-Cargo {
    param([string[]] $Arguments)
    Write-Host "> cargo $($Arguments -join ' ')"
    & cargo @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "cargo $($Arguments -join ' ') failed with exit code $LASTEXITCODE"
    }
}

Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    Invoke-Cargo @('fmt', '--all', '--check')
    Invoke-Cargo @('clippy', '--workspace', '--all-targets', '--', '-D', 'warnings')
    Invoke-Cargo @('test', '--workspace')
}
finally {
    Pop-Location
}
