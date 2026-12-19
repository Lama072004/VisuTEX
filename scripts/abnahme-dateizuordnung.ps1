# Abnahme Dateizuordnung unter Windows (F41/R0.4) – nur lesend.
# Nach der Installation (Setup.exe bzw. eigene Einrichtung der EXE) ausführen:
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\abnahme-dateizuordnung.ps1
# Prüft, ob .visutex/.vtxaddon/.vtxslides auf VisuTeX zeigen und der Befehl die Datei übergibt ("%1").
$ErrorActionPreference = 'Continue'
$fehler = 0
foreach ($endung in '.visutex', '.vtxaddon', '.vtxslides') {
    $typ = $null
    foreach ($wurzel in 'HKCU:\Software\Classes', 'HKLM:\Software\Classes') {
        $eintrag = Get-ItemProperty -Path "$wurzel\$endung" -ErrorAction SilentlyContinue
        if ($eintrag -and $eintrag.'(default)') { $typ = $eintrag.'(default)'; break }
    }
    if (-not $typ) {
        Write-Host "FEHLT  $endung – keine Zuordnung"
        $fehler++
        continue
    }
    $befehl = $null
    foreach ($wurzel in 'HKCU:\Software\Classes', 'HKLM:\Software\Classes') {
        $eintrag = Get-ItemProperty -Path "$wurzel\$typ\shell\open\command" -ErrorAction SilentlyContinue
        if ($eintrag -and $eintrag.'(default)') { $befehl = $eintrag.'(default)'; break }
    }
    if ($befehl -and $befehl -match 'visutex' -and $befehl -match '%1') {
        Write-Host "OK     $endung → $typ → $befehl"
    } else {
        Write-Host "FEHLER $endung → $typ → $befehl (erwartet: …visutex….exe ""%1"")"
        $fehler++
    }
}
if ($fehler -gt 0) { exit 1 }
