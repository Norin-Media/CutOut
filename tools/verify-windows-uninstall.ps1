# Run after the Windows installer smoke test on a disposable GitHub-hosted runner.
param([string]$PreviousPackages)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_OS -ne 'Windows' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'This test installs and uninstalls CutOut. Run it on a disposable GitHub-hosted Windows runner.'
}
$nsisDir = Join-Path $env:RUNNER_TEMP 'CutOutInstalled'
$setup = (Get-Item target/release/bundle/nsis/*.exe).FullName
$msi = (Get-Item target/release/bundle/msi/*.msi).FullName
$expectedSetup = (Get-FileHash (Join-Path $nsisDir 'cutout.exe')).Hash
$uninstallRoots = @(
    'HKCU:/Software/Microsoft/Windows/CurrentVersion/Uninstall',
    'HKLM:/Software/Microsoft/Windows/CurrentVersion/Uninstall',
    'HKLM:/Software/WOW6432Node/Microsoft/Windows/CurrentVersion/Uninstall'
)
function Run-Installer($exe, $arguments) {
    $p = Start-Process -FilePath $exe -ArgumentList $arguments -Wait -PassThru
    if ($p.ExitCode -ne 0) { throw "$exe exited with $($p.ExitCode)" }
}
function Remove-Setup {
    $uninstaller = Join-Path $nsisDir 'uninstall.exe'
    $registration = @($uninstallRoots | ForEach-Object {
        Get-ItemProperty (Join-Path $_ 'cutout') -ErrorAction SilentlyContinue
    } | Where-Object { $_.UninstallString -and $_.UninstallString.Trim('"') -eq $uninstaller })
    if ($registration.Count -ne 1) { throw 'Missing or incorrect Windows Settings uninstall command' }
    Run-Installer ($registration[0].UninstallString.Trim('"')) '/S'
    # NSIS may relaunch the uninstaller from a temporary copy.
    $deadline = (Get-Date).AddSeconds(90)
    do {
        $left = (Test-Path $registration[0].PSPath) -or (Test-Path $uninstaller) -or
                (Test-Path "$nsisDir/cutout.exe") -or (Test-Path "$nsisDir/resources/onnxruntime.dll")
        if (!$left) { Write-Host 'Setup uninstall removed registration, executable and runtime'; return }
        Start-Sleep -Milliseconds 250
    } while ((Get-Date) -lt $deadline)
    throw 'Setup uninstall left registered or installed components'
}
function Product-Code($package) {
    $installer = New-Object -ComObject WindowsInstaller.Installer
    $db = $installer.OpenDatabase($package, 0)
    $view = $db.OpenView("SELECT Value FROM Property WHERE Property = 'ProductCode'")
    [void]$view.Execute()
    return $view.Fetch().StringData(1)
}
function Msi-State($code) {
    $installer = New-Object -ComObject WindowsInstaller.Installer
    return $installer.ProductState($code)
}
function Install-Msi($package, $code) {
    Run-Installer 'msiexec.exe' "/i `"$package`" /qn /norestart"
    $installer = New-Object -ComObject WindowsInstaller.Installer
    $location = $installer.ProductInfo($code, 'InstallLocation')
    if (!$location -or !(Test-Path (Join-Path $location 'cutout.exe'))) {
        throw "Missing installed MSI executable at the registered install location: $location"
    }
    return $location
}
function Remove-Msi($code, $location) {
    if ((Msi-State $code) -ne 5) { throw 'MSI product is not registered as installed' }
    Run-Installer 'msiexec.exe' "/x $code /qn /norestart"
    if ((Msi-State $code) -eq 5 -or (Test-Path "$location/cutout.exe") -or (Test-Path "$location/resources/onnxruntime.dll")) {
        throw 'MSI uninstall left registered or installed components'
    }
    Write-Host 'MSI uninstall removed the product, executable and runtime'
}

Remove-Setup
if ($PreviousPackages) {
    $oldSetup = (Get-Item "$PreviousPackages/*.exe").FullName
    Run-Installer $oldSetup "/S /D=$nsisDir"
    Remove-Setup
    Run-Installer $oldSetup "/S /D=$nsisDir"
    Run-Installer $setup "/S /D=$nsisDir"
    if ((Get-FileHash "$nsisDir/cutout.exe").Hash -ne $expectedSetup) { throw 'Setup update retained the old executable' }
    Remove-Setup
    $oldMsi = (Get-Item "$PreviousPackages/*.msi").FullName
    $oldCode = Product-Code $oldMsi
    $oldLocation = Install-Msi $oldMsi $oldCode
    Remove-Msi $oldCode $oldLocation
    $oldLocation = Install-Msi $oldMsi $oldCode
}
$newCode = Product-Code $msi
$reference = Join-Path $env:RUNNER_TEMP 'CutOutMsiReference'
Run-Installer 'msiexec.exe' "/a `"$msi`" /qn TARGETDIR=`"$reference`""
$payload = @(Get-ChildItem $reference -Recurse -File -Filter cutout.exe)
if ($payload.Count -ne 1) { throw 'Expected one executable in the MSI payload' }
$expectedMsi = (Get-FileHash $payload[0].FullName).Hash
$msiDir = Install-Msi $msi $newCode
if ((Get-FileHash "$msiDir/cutout.exe").Hash -ne $expectedMsi) { throw 'MSI did not install its packaged executable' }
if ($PreviousPackages -and $oldCode -ne $newCode -and (Msi-State $oldCode) -eq 5) { throw 'Duplicate MSI registration after update' }
Remove-Msi $newCode $msiDir
