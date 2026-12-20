<#
  Signs VStarStrap Windows binaries with the "Ander. Tech" code signing certificate.

  Usage:
    powershell -NoProfile -ExecutionPolicy Bypass -File scripts\sign-windows.ps1 <file> [<file> ...]
    npm run sign -- <file> [<file> ...]

  The certificate is located by thumbprint in the machine certificate store first, then the
  current user store. Override with -Thumbprint or the VSTARSTRAP_SIGN_THUMBPRINT variable.
  Pass -TimestampServer '' to skip RFC 3161 timestamping.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true, Position = 0, ValueFromRemainingArguments = $true)]
    [string[]]$Path,
    [string]$Thumbprint = $(if ($env:VSTARSTRAP_SIGN_THUMBPRINT) { $env:VSTARSTRAP_SIGN_THUMBPRINT } else { '1824D95CE3B28028086F36F63380DED866FBFF2F' }),
    [string]$TimestampServer = $(if ($env:VSTARSTRAP_SIGN_TIMESTAMP) { $env:VSTARSTRAP_SIGN_TIMESTAMP } else { 'http://timestamp.digicert.com' })
)

$ErrorActionPreference = 'Stop'

# Windows PowerShell 5.1 fails to load its Security module when a PowerShell 7 module
# directory comes first in PSModulePath (for example when launched by Node with an
# inherited PowerShell 7 environment): the Cert: drive and Set-AuthenticodeSignature
# disappear. Pin the module path to the Windows PowerShell locations before using them.
$winPsModules = @(
    (Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\Modules'),
    (Join-Path $env:ProgramFiles 'WindowsPowerShell\Modules')
) | Where-Object { $_ -and (Test-Path -LiteralPath $_) }
$env:PSModulePath = $winPsModules -join ';'

$normalized = ($Thumbprint -replace '[^0-9A-Fa-f]', '').ToUpperInvariant()
if ($normalized.Length -ne 40) {
    Write-Error "Invalid certificate thumbprint: '$Thumbprint' (expected 40 hex characters)."
    exit 1
}

$cert = $null
foreach ($storeLocation in @('LocalMachine', 'CurrentUser')) {
    $store = New-Object -TypeName System.Security.Cryptography.X509Certificates.X509Store -ArgumentList 'My', $storeLocation
    try {
        $store.Open([System.Security.Cryptography.X509Certificates.OpenFlags]::ReadOnly)
        $found = $store.Certificates.Find([System.Security.Cryptography.X509Certificates.X509FindType]::FindByThumbprint, $normalized, $false)
        if ($found.Count -gt 0) {
            $cert = $found[0]
            break
        }
    } finally {
        $store.Close()
    }
}
if (-not $cert) {
    Write-Error "Code signing certificate $normalized was not found in the certificate stores."
    exit 1
}
if (-not $cert.HasPrivateKey) {
    Write-Error "Certificate $normalized has no private key and cannot sign."
    exit 1
}
Write-Host "Signing with certificate: $($cert.Subject) ($normalized)"

foreach ($item in $Path) {
    foreach ($entry in ($item -split ';')) {
        $file = $entry.Trim()
        if (-not $file) { continue }
        if (-not (Test-Path -LiteralPath $file -PathType Leaf)) {
            Write-Error "File not found: $file"
            exit 1
        }
        $full = (Resolve-Path -LiteralPath $file).ProviderPath
        $sig = $null
        if ($TimestampServer) {
            try {
                $sig = Set-AuthenticodeSignature -LiteralPath $full -Certificate $cert -HashAlgorithm SHA256 -TimestampServer $TimestampServer -ErrorAction Stop
            } catch {
                Write-Warning "Timestamped signing failed for $full ($($_.Exception.Message)); retrying without a timestamp."
                $sig = $null
            }
        }
        if (-not $sig -or $sig.Status -ne 'Valid') {
            $sig = Set-AuthenticodeSignature -LiteralPath $full -Certificate $cert -HashAlgorithm SHA256
        }
        if ($sig.Status -ne 'Valid') {
            Write-Error "Signing failed for $full : $($sig.Status) $($sig.StatusMessage)"
            exit 1
        }
        Write-Host "Signed: $full"
    }
}
