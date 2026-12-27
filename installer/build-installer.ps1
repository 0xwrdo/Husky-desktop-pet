$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Push-Location $Root
try {
    Write-Host "[1/3] Building minecraft-dog-pet.exe (Release)..."
    cmd /c '"C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat" && cargo build --release --offline --bin minecraft-dog-pet'
    if ($LASTEXITCODE -ne 0) { throw "Failed building minecraft-dog-pet.exe" }

    Write-Host "[2/3] Building single-file installer HuskyDesktopPet-Setup.exe..."
    cmd /c '"C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat" && cargo build --release --offline --bin HuskyDesktopPet-Setup --features installer'
    if ($LASTEXITCODE -ne 0) { throw "Failed building HuskyDesktopPet-Setup.exe" }

    Write-Host "[3/3] Packaging into dist\HuskyDesktopPet-Setup.exe..."
    New-Item -ItemType Directory -Force -Path "$Root\dist" | Out-Null
    Copy-Item -Force "$Root\target\release\HuskyDesktopPet-Setup.exe" "$Root\dist\HuskyDesktopPet-Setup.exe"
    $sizeMb = [Math]::Round((Get-Item "$Root\dist\HuskyDesktopPet-Setup.exe").Length / 1MB, 2)
    Write-Host "Done! Distributable installer ready: $Root\dist\HuskyDesktopPet-Setup.exe ($sizeMb MB)"
} finally {
    Pop-Location
}
