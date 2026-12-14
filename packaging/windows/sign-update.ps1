param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][string]$Pfx,
    [Parameter(Mandatory)][string]$Password
)

$ErrorActionPreference = 'Stop'
$path = (Resolve-Path -LiteralPath $Installer).Path
$cert = [Security.Cryptography.X509Certificates.X509Certificate2]::new(
    $Pfx, $Password, [Security.Cryptography.X509Certificates.X509KeyStorageFlags]::EphemeralKeySet)
try {
    $key = [Security.Cryptography.X509Certificates.RSACertificateExtensions]::GetRSAPrivateKey($cert)
    try {
        $pinned = [IO.File]::ReadAllBytes((Join-Path $PSScriptRoot '../signing/windows-update.der'))
        if ([Convert]::ToHexString($key.ExportSubjectPublicKeyInfo()) -cne [Convert]::ToHexString($pinned)) {
            throw 'Update signing key does not match the bundled public key'
        }
        $inputFile = [IO.File]::OpenRead($path)
        try {
            $algorithm = [Security.Cryptography.HashAlgorithmName]::SHA256
            $padding = [Security.Cryptography.RSASignaturePadding]::Pss
            $signature = $key.SignData($inputFile, $algorithm, $padding)
            $inputFile.Position = 0
            if (!$key.VerifyData($inputFile, $signature, $algorithm, $padding)) {
                throw 'Invalid detached update signature'
            }
            [IO.File]::WriteAllBytes("$path.sig", $signature)
        } finally {
            $inputFile.Dispose()
        }
    } finally {
        $key.Dispose()
    }
} finally {
    $cert.Dispose()
}
