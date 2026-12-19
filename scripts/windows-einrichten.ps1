# VisuTeX - Windows einrichten: installiert alle Werkzeuge zum Bauen und Testen mit winget.
#
# Aufruf (PowerShell, am besten als normaler Benutzer; der Visual-Studio-Installer fragt nach Administratorrechten):
#   powershell -ExecutionPolicy Bypass -File windows-einrichten.ps1
#
# Danach (neues Terminal): Repository klonen, "npm install", "cargo vcpkg build" - siehe die Ausgabe am Ende
# und docs/ENTWICKLUNG.md. Die Datei enthaelt nur ASCII-Zeichen, damit sie in Windows PowerShell 5.1 ohne BOM laeuft.

$ErrorActionPreference = "Continue"

if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {
    Write-Host "winget fehlt. Im Microsoft Store 'App-Installer' aktualisieren und das Skript erneut starten." -ForegroundColor Red
    exit 1
}

# id, Anzeigename, zusaetzliche Argumente
$pakete = @(
    @{ Id = "Git.Git";                          Name = "Git" },
    @{ Id = "OpenJS.NodeJS.LTS";                Name = "Node.js (LTS)" },
    @{ Id = "Rustlang.Rustup";                  Name = "Rust (rustup)" },
    @{ Id = "Microsoft.VisualStudio.2022.BuildTools"; Name = "Visual Studio Build Tools (C++)";
       Extra = @("--override", "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended") },
    @{ Id = "Microsoft.EdgeWebView2Runtime";    Name = "WebView2-Laufzeit" },
    @{ Id = "Kitware.CMake";                    Name = "CMake" },
    @{ Id = "Python.Python.3.12";               Name = "Python 3.12" },
    @{ Id = "GitHub.cli";                       Name = "GitHub-CLI" }
)

$fehler = @()
foreach ($paket in $pakete) {
    Write-Host ""
    Write-Host "=== $($paket.Name) ($($paket.Id)) ===" -ForegroundColor Cyan
    $argumente = @("install", "--id", $paket.Id, "-e", "--accept-source-agreements", "--accept-package-agreements")
    if ($paket.Extra) { $argumente += $paket.Extra }
    & winget @argumente
    # 0 = installiert, -1978335189 (0x8A15002B) = schon aktuell / nichts zu tun
    if ($LASTEXITCODE -ne 0 -and $LASTEXITCODE -ne -1978335189) {
        Write-Host "  Hinweis: winget meldete Code $LASTEXITCODE fuer $($paket.Id)" -ForegroundColor Yellow
        $fehler += $paket.Id
    }
}

# Pfade der eben installierten Programme in dieser Sitzung bekannt machen
$env:Path = [Environment]::GetEnvironmentVariable("Path", "Machine") + ";" + [Environment]::GetEnvironmentVariable("Path", "User")

if (Get-Command rustup -ErrorAction SilentlyContinue) {
    Write-Host ""
    Write-Host "=== Rust: MSVC-Toolchain festlegen, cargo-vcpkg installieren ===" -ForegroundColor Cyan
    rustup default stable-x86_64-pc-windows-msvc
    cargo install cargo-vcpkg
}

Write-Host ""
if ($fehler.Count -gt 0) {
    Write-Host "Nicht alles lief durch: $($fehler -join ', '). Mit 'winget search <Name>' pruefen und einzeln wiederholen." -ForegroundColor Yellow
} else {
    Write-Host "Alle Werkzeuge sind installiert." -ForegroundColor Green
}
Write-Host @"

Weiter in einem NEUEN Terminal (damit alle Pfade stimmen):

  gh auth login                         (nur wenn das Repository privat ist)
  git clone <Adresse> visutex
  cd visutex
  npm install
  cd src-tauri ; cargo vcpkg build ; cd ..     (20-40 Minuten beim ersten Mal)
  npm run setup                         (prueft alles, bietet Fehlendes an)
  node scripts/test/run-all.mjs         (Typen, Frontend- und Rust-Tests)
  npm run tauri dev                     (App starten)
"@
