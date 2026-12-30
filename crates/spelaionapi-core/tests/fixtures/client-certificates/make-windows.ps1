# Makes `windows.pfx` again, once `make.sh` has made the rest: what Windows writes of the same
# certificate, its key and the ones that sign it. Nothing goes to a store of the person's.
$all = [Security.Cryptography.X509Certificates.X509Certificate2Collection]::new()
$all.Import("$PSScriptRoot/aes-256.pfx", 'hunter2', 'EphemeralKeySet, Exportable')
[IO.File]::WriteAllBytes("$PSScriptRoot/windows.pfx", $all.Export('Pfx', 'hunter2'))
