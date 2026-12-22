# Bedienung

## Installieren und Updates

Die heruntergeladene Programmdatei (`VisuTeX_<Version>_windows_x64.exe` bzw. das AppImage) bringt alles mit. Beim ersten
Start erscheint **„VisuTeX einrichten“**:

- **Installationsort** – Vorschlag `%LOCALAPPDATA%\Programs\VisuTeX` (Windows) bzw. `~/.local/share/VisuTeX` (Linux),
  über *Ändern …* frei wählbar; keine Administratorrechte nötig.
- **Verknüpfung auf dem Desktop**, **Eintrag im Startmenü** (Linux: Anwendungsmenü), **Mit Windows starten** (Linux: beim
  Anmelden) und **Beim Start nach Updates suchen**.
- *Installieren und starten* kopiert das Programm dorthin und startet die installierte Fassung; die heruntergeladene Datei
  kann danach gelöscht werden. *Ohne Installation verwenden* startet direkt (portabel) und fragt nicht erneut.
- Wird später eine neuere heruntergeladene Datei gestartet, erscheint der Bildschirm wieder und ersetzt die installierte
  Version (Einstellungen und Dokumente bleiben erhalten). Über das Installationsprogramm (`…-setup.exe`, `.msi`, `.deb`,
  `.rpm`) installierte Fassungen zeigen keinen Einrichtungsbildschirm.

**Deinstallieren:** Windows *Einstellungen → Apps → VisuTeX* oder *Datei → Info → Deinstallieren …*. Entfernt werden
Programmdatei, Verknüpfungen, Autostart und entpackte Programmdaten – nur Dateien von VisuTeX, der Ordner nur, wenn er
danach leer ist. Dokumente bleiben unverändert.

**Updates:** Beim Start (abschaltbar unter *Datei → Optionen*) und über *Datei → Info → Nach Updates suchen* fragt
VisuTeX bei GitHub nach einer neueren Version (auch Vorabversionen). Der Dialog zeigt die Versionshinweise;
*Jetzt aktualisieren* lädt die neue Programmdatei, ersetzt die laufende und startet neu. *Diese Version überspringen*
unterdrückt den Hinweis bis zur nächsten Version. Ohne Internet passiert nichts. Vor dem Ersetzen wird die Prüfsumme
(SHA-256) der Datei kontrolliert. Wurde mit der Setup.exe installiert, lädt VisuTeX die neue Setup.exe und führt sie
ohne Rückfragen aus (die Version unter „Apps“ stimmt danach). Wurde mit dem **MSI** installiert, lädt VisuTeX das neue
MSI; nach dem Beenden fragt Windows einmal nach Administratorrechten, das Installationsprogramm ersetzt die Installation
im bisherigen Ordner (mit Fortschrittsbalken) und VisuTeX startet neu. Bei `.deb` und `.rpm` öffnet *Release-Seite*
die Download-Seite (Aktualisierung über die Paketverwaltung).

## Überblick

VisuTeX hat zwei Arbeitsbereiche, die jederzeit gewechselt werden können:

| Bereich | Wofür | Datei |
|---|---|---|
| **Dokument** (wie ein Textverarbeitungsprogramm) | Berichte, Abschlussarbeiten, Artikel – visuell oder als LaTeX-Code | `.visutex` oder `.tex` |
| **Folien** (Präsentationen) | Folien frei gestalten, Elemente auf einem Raster platzieren | `.vtxslides` |

### Zwischen Dokument und Präsentation wechseln

- **Über *Datei*:** Dokument und Folien-Editor haben **denselben Datei-Bereich** (Neu mit allen Dokumentvorlagen und
  Präsentationen, Öffnen, Zuletzt verwendet, Speichern, Exportieren, Add-ons, Tastenkürzel, Optionen, Info).
  - *Datei → Neu* → eine Dokumentvorlage wählen → Dokumentansicht; *Neue/Leere Präsentation* → Folien-Editor.
  - *Datei → Neu → Zur offenen Präsentation* bzw. *Zum offenen Dokument* wechselt, ohne etwas zu schließen.
  - *Datei → Öffnen* (oder `Strg+O`, in beiden Bereichen) öffnet Dokumente **und** Präsentationen – `.vtxslides` landen im
    Folien-Editor, `.visutex`/`.tex` in der Dokumentansicht.
  - *Speichern*, *Speichern unter* und *Exportieren* wirken auf den Bereich, aus dem *Datei* geöffnet wurde.
- **Titelleiste oben rechts:** zusätzlich `Visuell` · `LaTeX` · **`Folien`**; im Folien-Editor oben rechts
  **„Zum Dokument“**. Die Präsentation bleibt dabei geöffnet (auch ungespeichert) und erscheint beim nächsten Wechsel wieder.
- Beide Bereiche sind unabhängig: Dokument und Präsentation können gleichzeitig offen sein und werden getrennt gespeichert.

## Dokument

- **Menüband:** Start (Schrift, Absatz, Formatvorlagen), Einfügen (Tabellen, Bilder, Formeln, Skizzen, Diagramme,
  Querverweise, Fußnoten, Umgebungen …), Layout (Seite, Ränder, Spalten, Sprache), Referenzen (Zitate, Verzeichnisse),
  Überprüfen (Abgabe-Check, Versionsverlauf, Vergleichen), Ansicht. Schaltflächen zeigen Symbol **und** Namen; nur
  allgemein bekannte Zeichen (Fett, Zentriert, Liste …) kommen ohne aus.
  - **Kurzbeschreibung:** Mauszeiger kurz auf einer Schaltfläche stehen lassen (oder mit Tab hingehen) – es erscheinen
    Name, aktuelles Tastenkürzel und ein Satz, was sie tut. Gesperrte Schaltflächen nennen in der Code-Ansicht den Grund.
  - **Schmales Fenster:** Gruppen klappen von rechts zu einem Knopf mit dem Gruppennamen ein (z. B. *Elemente ▾*); ein
    Klick zeigt ihren ganzen Inhalt. Ab etwa 1700 px Breite ist alles offen.
- **Schnellzugriff** (Titelleiste links, wie in Office): Speichern, Rückgängig, Wiederholen und beliebige weitere Befehle.
  Das kleine **▾** daneben blendet häufige Befehle ein/aus; *Weitere Befehle …* bzw. *Datei → Optionen →
  Symbolleiste für den Schnellzugriff* bietet alle Befehle zum Hinzufügen, Entfernen und Umsortieren (höchstens 16).
- **Teilen:** Rechtsklick auf die Titelleiste → *Gespeicherte Datei teilen …* (auch als Befehl „Teilen …“ für den
  Schnellzugriff oder ein Tastenkürzel). Der Dialog nennt ausdrücklich, **welche Datei** geteilt wird (Name, Pfad,
  Speicherzeitpunkt): immer die **zuletzt gespeicherte Fassung**. Gibt es ungespeicherte Änderungen, weist er darauf hin
  und bietet *Speichern und teilen* an. Windows öffnet sein Teilen-Fenster (E-Mail, Teams, Nearby Sharing, OneDrive …),
  Linux das E-Mail-Programm mit der Datei als Anhang. Außerdem: *Im Ordner anzeigen* und *Dateipfad kopieren*.
- **Formeln (wie in Word/OneNote):** *Einfügen → Formel* (abgesetzt) bzw. *Inline-Formel* öffnet sofort ein leeres
  Formelfeld. Darin wird **grafisch** getippt: `/` erzeugt einen Bruch, `^` und `_` Hoch-/Tiefstellung, Tab bzw.
  Pfeiltasten springen zwischen den Feldern (Zähler, Nenner, Grenzen …), `\alpha` + Leertaste ergibt α. Sobald eine
  Formel ausgewählt ist, erscheint die Registerkarte **Formel**:
  - *Tools:* neue Formel, Formel im Text, **Häufige Formeln** (Pythagoras, Lösungsformel, binomischer Lehrsatz,
    Fourier-/Taylor-Reihe, Ohmsches Gesetz …).
  - *Bearbeitung:* zwischen **Grafisch** und **LaTeX**-Code umschalten, normalen Text einfügen.
  - *Symbole:* Grundlegende Mathematik, griechische Buchstaben (klein/groß), buchstabenähnliche Symbole (ℕ, ℝ …),
    Operatoren, Relationen, negierte Relationen, Pfeile, Mengen und Logik, Geometrie.
  - *Strukturen:* Bruch, Skript (hoch/tief), Wurzel, Integral, großer Operator (Summe, Produkt …), Klammer (inkl.
    Betrag, Fallunterscheidung), Funktion, Akzent, Grenzwert und Log, Operator, Matrix – jeweils als Galerie mit
    Vorschau; Platzhalter füllt man direkt aus.

  Mehrzeilige Formeln (`align`, `gather` …) öffnen im LaTeX-Modus (mit Live-Vorschau). Eine Formel wird nur
  umgeschrieben, wenn man sie tatsächlich ändert; eine geleerte Formel wird entfernt. Esc kehrt in den Text zurück.
- **Markieren und löschen (wie in Word):** Was mit der Maus (Ziehen, Umschalt+Klick) oder der Tastatur (Umschalt+Pfeile,
  Strg+A) markiert ist, löschen `Entf`/`Rücktaste` vollständig – Text, Tabellen, Bilder, Zeichnungen (TikZ), Formeln,
  LaTeX-Blöcke, Verzeichnisse, Umbrüche, Kommentare usw. Alles Markierte erscheint – wie Text – blau hinterlegt, auch
  Skizzen, Bilder, Formeln und ganze Tabellen bzw. Boxen. Innerhalb einer Markierung öffnet sich kein Bearbeitungsfeld.
  Ein **einzelner Block** wird per Klick ausgewählt; `Entf`/`Rücktaste` löschen ihn, ebenso der Knopf *Löschen* im
  Bearbeitungsfeld (Zeichnung, Formel). Bearbeiten: Doppelklick, `Eingabetaste`/`F2` oder einfach lostippen (bei
  Zeichnungen landet der Text im Code); `Esc` kehrt zum ausgewählten Block zurück. Formeln öffnen per Klick sofort den
  Formel-Editor; per Tastatur erreicht (Pfeiltasten, nach dem Löschen eines Nachbarblocks) sind sie nur markiert.
- **Code-Ansicht** (`LaTeX` in der Titelleiste): das vollständige, portable LaTeX-Dokument. Änderungen dort werden beim
  Zurückschalten übernommen; unveränderte Teile bleiben zeichengenau erhalten. **Die Schreibmarke bleibt beim Umschalten
  an derselben Stelle** (in beide Richtungen); ist sie nicht sichtbar, gilt der erste sichtbare Absatz. Markierungen
  werden nicht übertragen.
- **Roh-LaTeX-Blöcke:** Was VisuTeX nicht als Bearbeitungselement kennt, steht als Block mit dauerhaftem Rand und
  Code-Symbol im Text. Ein Klick öffnet den Code zum Bearbeiten; beim Speichern und Exportieren geht davon nichts verloren.
- **Kompilieren:** `F5` bzw. *Ansicht → Kompilieren*. Die eingebaute Engine braucht keine LaTeX-Installation; das PDF
  entsteht auch bei Fehlern. Das zweite und jedes weitere Kompilieren ist deutlich schneller (bei einem Dokument mit
  100 Seiten gemessen etwa dreimal), weil Verzeichnisse und Verweise vom letzten Lauf wiederverwendet werden.
- **Live-PDF (automatisch aktualisieren):** Ist die PDF-Vorschau geöffnet und in den Einstellungen (Backstage) „PDF-Vorschau
  automatisch aktualisieren“ eingeschaltet, setzt VisuTeX das Dokument nach einer kurzen Pause selbst neu (600 ms nach der
  letzten Änderung, in visueller Ansicht und Code-Ansicht). Die Statuszeile zeigt „PDF wird gesetzt …“, danach
  „✓ PDF aktuell (exakt)“. Das ist das echte, mit der eingebauten Engine gesetzte PDF, kein Näherungsbild. Es dauert
  aber **wenige Sekunden**, nicht „sofort“: kleine Dokumente meist unter einer Sekunde, ein Dokument mit etwa 100 Seiten
  im Release-Build gemessen rund drei Sekunden (abhängig von Rechner und Dokument).
  - Tippen Sie weiter, wird der laufende Lauf abgebrochen und neu begonnen; nur der jüngste Stand wird angezeigt.
    Unverändertes LaTeX wird nicht erneut gesetzt.
  - Während des Setzens bleibt das letzte PDF sichtbar; Seiten, die sich nicht geändert haben, werden nicht neu geladen
    (kein Flackern, die Scrollposition bleibt).
  - `F5` setzt jederzeit sofort neu und bricht einen laufenden Live-Lauf ab.
  - **Was sich nicht live aktualisiert:** die Seitenansicht des Editors (bleibt „≈ Vorschau“, siehe unten), die
    Zuordnung PDF ↔ Dokument (SyncTeX gilt für das zuletzt fertige PDF), Block-Vorschauen von Roh-LaTeX und TikZ (Näherung
    auf eigenem Weg) und Folien [zu prüfen: ob der Folien-Editor das Live-PDF nutzt].
- **Fehlermeldungen:** In der PDF-Vorschau erscheint jede Fehlermeldung als Karte in normaler Sprache („Der Befehl
  `\foo` ist unbekannt …“) mit einem Hinweis, was zu tun ist; der Originaltext von TeX bleibt aufklappbar. Gleiche Meldungen
  werden zusammengefasst. **Klick auf die Karte springt zur Stelle** – im visuellen Editor zum betroffenen Absatz (er
  leuchtet kurz auf), in der Code-Ansicht zu Zeile und Spalte. Liegt der Fehler in einer Paketdatei oder in der
  Präambel, steht „in Datei …“ ohne Sprung; dann öffnet sich die Code-Ansicht.
- **Hinweis „≈ Vorschau“ (Statuszeile):** Die Seitenansicht ist eine Näherung. Die Statuszeile zeigt „Seite X von ≈ N“
  und „≈ Vorschau“, solange Fußnoten, Gleitumgebungen, Roh-LaTeX-Blöcke, eingebundene Dateien, lange Tabellen,
  eine fehlende Schrift oder Mehrspaltigkeit den Umbruch gegenüber dem PDF verändern können (der Hinweis nennt die Gründe).
  Nach dem Kompilieren mit gleicher Seitenzahl steht dort „✓ entspricht PDF“; „Exakt setzen (F5)“ kompiliert direkt.
- **PDF ↔ Dokument (SyncTeX):** **Doppelklick ins PDF** springt an die passende Stelle im Dokument (visuell: der Absatz
  blinkt kurz auf; Code-Ansicht: die Zeile). Umgekehrt zeigt *Ansicht → Im PDF zeigen* bzw. `Strg+Alt+J` (auch der
  Fadenkreuz-Knopf in der PDF-Vorschau) die Cursorstelle im PDF mit einer Markierung. Nach Änderungen gilt die Zuordnung
  des letzten Kompilierens – bei Abweichungen neu kompilieren (`F5`).
- **Lange Inhalte in der Seitenansicht:** Absätze und Listen werden wie in LaTeX auf die nächste Seite umbrochen.
  Tabellen bleiben standardmäßig zusammen (Gleitumgebung); ist eine Tabelle höher als eine Seite, wird sie rot markiert –
  dann *Tabelle → „Über Seiten umbrechen“* aktivieren (`longtable`: geht auf der nächsten Seite weiter, Kopfzeile wird
  wiederholt). Bilder werden beim Kompilieren auf höchstens 90 % der Seitenhöhe begrenzt. Andere Blöcke, die höher als
  eine Seite sind (z. B. sehr lange Formeln oder Roh-LaTeX), werden ebenfalls markiert.
- **Bilder nebeneinander** (*Einfügen → Bilder nebeneinander*): Unterabbildungen (a), (b) … mit eigener Unterbeschriftung
  und eigenem Label sowie einer gemeinsamen Beschriftung (Paket `subcaption`). Block anklicken → je Bild „Bild wählen …“,
  Unterbeschriftung, Label und Breite; Pfeile ändern die Reihenfolge, „Bild hinzufügen …“ ergänzt weitere. Querverweise
  auf einzelne Teilbilder (`\ref{fig:teil-a}` → „1a“) und auf die ganze Abbildung sind möglich.
- **Größen** (*Einfügen → Größe*, siunitx): als Wert nur Zahlen (`4.7`, `1,5`, `1e-3`, `3 \pm 0.1`); Text wird abgelehnt.
- **PDF/A** (Archivformat, oft für Abschlussarbeiten verlangt): *Dokumenteinstellungen → PDF-Metadaten → PDF-Standard*
  (PDF/A-2b oder PDF/A-3b). Der LaTeX-Export beginnt dann mit `\DocumentMetadata{pdfstandard=A-2b, …}`; TeX Live,
  MiKTeX und Overleaf (ab 2022) erzeugen daraus ein PDF/A mit eingebetteten Schriften, Metadaten und Farbprofil.
  Die eingebaute Engine kennt diese Angabe nicht, überspringt sie mit Hinweis und erzeugt ein normales PDF.
- **Zoom:** Strg + Mausrad (oder Zwei-Finger-Geste auf dem Touchpad), *Ansicht → Zoom* bzw. der Regler unten rechts.
  Strg + Mausrad wirkt auch in der PDF-Vorschau, im Folien-Editor und im Skizzen-Fenster.
- **Kommentare** (wie in Word): LaTeX-Kommentare (`% …`) erscheinen als Sprechblasen rechts neben der Seite und nehmen im
  Text keinen Platz ein (im PDF sind sie unsichtbar). Klick auf den Text bearbeitet, ✕ löscht; *Einfügen → Kommentar* legt
  einen neuen an (nach dem aktuellen Absatz). Reine Trennlinien wie `% =====` werden nicht angezeigt, bleiben aber im Code.
- **Unsichtbare Layout-Befehle** (`\setcounter`, `\setlength`, `\begingroup`/`\endgroup`, `\setstretch`, `\pagestyle` …),
  die allein in einer Zeile stehen, erzeugen im PDF nichts Sichtbares. Sie erscheinen deshalb als kleine graue Markierung
  am **linken** Seitenrand (rechts stehen die Kommentare) und nehmen im Text keinen Platz ein. Überfahren zeigt den ganzen
  Befehl, Klick bearbeitet, ✕ löscht. Mit eingeschalteten Formatierungszeichen (¶) stehen sie wieder als eigene Zeile im Text.
- **Titelseiten aus LaTeX** (`\begin{titlepage}` in fremden Dokumenten) erscheinen als ganze Seite genau wie im PDF.
- **Formatierungszeichen** (wie „Alle anzeigen“ in Word): *Start → Absatz →* ¶ bzw. `Strg+Umschalt+*` zeigt Absatzmarken (¶),
  Leerzeichen (·), geschützte Leerzeichen (°) und Zeilenumbrüche (↵). Nur Anzeige – Dokument, Seitenumbrüche und
  LaTeX bleiben unverändert; die Einstellung bleibt gespeichert.
- **Lineal:** *Ansicht → Lineal*; die Dreiecke verschieben den linken/rechten Seitenrand (Alt: feine Schritte).
- **Literatur:** *Referenzen → Zitat einfügen* – Einträge aus Zotero (Zotero muss laufen) oder als BibTeX; die Datei
  `literatur.bib` liegt im Projektordner. Zitierstil unter *Referenzen* bzw. *Dokumenteinstellungen → Literatur*:
  **IEEE (deutsch)** schreibt „und“, „u. a.“, „Hrsg.“, „2. Aufl.“, „Bd.“, „Nr.“, „S.“, deutsche Monatsnamen und
  „Anführungszeichen“; deutsche Vorlagen verwenden ihn automatisch, und beim Wechsel der Dokumentsprache schaltet VisuTeX
  zwischen IEEE und IEEE (deutsch) um. Die Stildatei `visutex-ieee-de.bst` wird beim LaTeX-Export neben das Dokument
  gelegt (kompiliert damit auch in TeX Live, MiKTeX und Overleaf).
- **Literatur per DOI/ISBN:** *Referenzen → Per DOI/ISBN …* (bzw. Reiter *DOI / ISBN* im Zitat-Dialog) – DOI
  (`10.1038/nature14539` oder als Link `https://doi.org/…`) bzw. ISBN eines Buchs eingeben, *Suchen*. VisuTeX holt die
  Literaturangabe (DOI über doi.org, ISBN über OpenLibrary), zeigt Titel, Autoren, Jahr und das BibTeX und vergibt einen
  lesbaren Schlüssel (`lecun2015`, bei Doppelungen `lecun2015a`). *Zur Literaturdatei hinzufügen* schreibt den Eintrag
  in die `.bib`-Datei und wählt ihn zum Zitieren aus. Braucht Internet – nur diese eine Anfrage, nur auf Knopfdruck.
- **Fremde LaTeX-Projekte** (`.tex`, auch mit `\input`/`\include`, Bildern in Unterordnern, eigener Präambel) lassen sich
  öffnen, visuell bearbeiten und wieder als LaTeX speichern.

## Schreibhilfen

- **Chemie** (*Einfügen → Chemie*): Formeln und Reaktionen wie `H2SO4` oder `2 H2 + O2 -> 2 H2O` (Paket `mhchem`).
- **Druckprüfung:** Der Abgabe-Check meldet Bilder, die bei ihrer Breite unter 200 dpi liegen.
- **Glossar** (*Referenzen → Glossarbegriff*, dazu *Verzeichnisse → Glossar*): Ein Begriff mit Beschreibung steht im Text
  (Darstellung `\gls`, `\Gls`, Plural, nur die Beschreibung); das Glossar listet alle verwendeten Begriffe alphabetisch.
  Doppelklick bearbeitet einen Begriff. Im LaTeX-Code: Paket `glossaries` ohne externes Werkzeug
  (`\makenoidxglossaries`, Einträge `\newglossaryentry` in der Präambel). Fremde Dokumente mit `\gls{…}` und
  `\newglossaryentry` werden erkannt. In Word, HTML und Markdown erscheint der Begriff als Text, das Glossar-Verzeichnis
  dort noch nicht.
- **Symbolverzeichnis** (*Referenzen → Glossarbegriff*, Art *Formelzeichen*; dazu *Verzeichnisse → Symbolverzeichnis*): das
  Symbol wird als LaTeX-Mathe eingegeben (z. B. `\omega`), das Verzeichnis listet Symbol und Beschreibung (zweites
  Glossar `symbols` des Pakets `glossaries`). Fremde Dokumente mit `\newglossaryentry{…}{type=symbols,…}` werden erkannt.
- **Bild drehen und zuschneiden** (Bild anklicken → Reiter *Bild* → *Bearbeiten*): in 90°-Schritten drehen und Ränder in
  Millimetern abschneiden (`angle=`, `trim=…,clip` bei `\includegraphics`); die Bilddatei bleibt unverändert.
- **Abgabe-Check:** Jede Prüfregel lässt sich über das Auge-Symbol am Befund ausschalten (gilt für alle Dokumente,
  gespeichert in der App); unter „Ausgeschaltete Regeln“ wieder einschalten.
- **Code-Listings:** *Einfügen → Code-Listing* mit Sprache (Python, C, C++, Java, JavaScript, Bash, SQL, MATLAB, R, HTML/XML,
  VHDL, Verilog, TeX). Im Editor werden Kommentare, Zeichenketten, Zahlen, Schlüsselwörter und Typen farbig hervorgehoben
  (eigene, leichte Zerlegung ohne fremde Bibliothek; nur Anzeige). Im PDF hebt `lstlisting` hervor.
- **SVG als Zeichnung** (*Einfügen → Illustrationen → SVG als Zeichnung*): eine SVG-Datei wird zur bearbeitbaren
  TikZ-Zeichnung (Formen, Kurven, Text als Umrisse, Farben, Linien, Strichelung, Deckkraft; maximal 14 cm breit). Farbverläufe
  werden durch die erste Farbe ersetzt, Muster, Bilder, Masken, Filter und Beschneidungen weggelassen – die Meldung nennt,
  was vereinfacht wurde. Eingebettete oder externe Bilder in der SVG werden nie gelesen.
- **Wörterbuch aus LibreOffice** (*Überprüfen → Wörterbuch …*): neben `.aff`/`.dic` lässt sich eine `.oxt`-Erweiterung
  wählen; jedes darin enthaltene UTF-8-Wörterbuch wird geprüft und übernommen.
- **Serienbriefe** (*Datei → Exportieren → Serienbriefe*): im Dokument Platzhalter wie `{{Name}}` schreiben, dann eine
  CSV- oder Excel-Datei wählen (erste Zeile = Spaltennamen) und einen Zielordner. Je Zeile entsteht ein PDF
  (höchstens 500). Ein Platzhalter muss einheitlich formatiert sein; er gilt auch in Titel und Autor.
- **Literaturansicht** (*Referenzen → Literaturansicht*): Einträge der `.bib` durchsuchen und filtern; zeigt doppelte
  Werke, fehlende Pflichtfelder, Ungenutztes und Zitate ohne Eintrag. *Zitieren* setzt das Zitat an die Schreibmarke.
- **Weitere Formate** (*Datei → Exportieren*): Webseite (`.html`, eine Datei mit Bildern und Formeln), E-Book
  (`.epub`) und Markdown (`.md`). Nummern, Querverweise, Zitate und Fußnoten werden übernommen; Zeichnungen als
  Vorschaubild. Roh-LaTeX steht als Code da (mit Hinweis).
- **Rechtschreibung:** unbekannte Wörter werden rot unterwellt, Rechtsklick zeigt Vorschläge, *Ignorieren* und
  *Zum (Projekt-)Wörterbuch hinzufügen*. Die Sprache folgt der Dokumentsprache. Die Wörterbücher (Hunspell) kommen
  **vom System** – unter Linux z. B. `hunspell-de`, `hunspell-en_us`, unter Windows aus LibreOffice oder über
  *Überprüfen → Wörterbuch …* (`.aff` + `.dic`). Ohne passendes Wörterbuch prüft die Fensterumgebung wie bisher.
  Projektwörter stehen in `visutex-woerter.txt` im Projektordner.
- **Zitieren beim Tippen:** `[@` oder `\cite{` (auch `\citep{`, `\citet{`) öffnet Vorschläge aus der Literaturdatei
  (Autor, Jahr, Titel; Umlaute egal). `Enter` fügt ein, `Tab` nimmt einen Eintrag und lässt den nächsten tippen, `Esc`
  bricht ab. `\ref{`, `\autoref{`, `\eqref{` schlagen die Labels des Dokuments vor.
- **Gliederung** (*Ansicht → Navigation*): Abschnitte samt Inhalt ziehen oder mit `Alt+↑/↓` verschieben; rechts die
  Wörter je Abschnitt.
- **Wortziel:** Klick auf die Wortzahl unten setzt ein Ziel; angezeigt werden Stand und heutiger Zuwachs.
- **Fokus-Modus** (*Ansicht → Fokus* oder `Strg+Alt+Enter`): nur das Dokument, `Esc` beendet.

## Skizzen (TikZ und CircuiTikZ)

*Einfügen → Skizze* öffnet das Skizzen-Fenster (verschiebbar, in der Größe änderbar).

- **Zeichnen:** Linie, Pfeil, Linienzug, Vieleck, Kurve, Freihand, Rechteck, Kreis, Ellipse, Bogen, Text, Verbindungspunkt.
- **Palette links:** alle CircuiTikZ-Bauteile (Widerstände, Quellen, Dioden, Transistoren, Operationsverstärker,
  Logikgatter, Messgeräte, Schalter, Übertrager, Blockschaltbild …) und TikZ-Formen – mit Suche (deutsche/englische Namen
  oder CircuiTikZ-Name).
  - **Zweipole** (Widerstand, Quelle …): vom Anfangs- zum Endpunkt ziehen.
  - **Mehrpole** (Transistor, OPV, Gatter …): klicken. Blaue Punkte zeigen die **Anschlüsse**; Leitungen docken dort an
    und folgen beim Verschieben.
- **Beschreibung:** im Eigenschaftenfeld rechts – Beschriftung (z. B. `R_1`), Wert (z. B. `10 kΩ`), Spannungs-, Strom- und
  Flusspfeil mit Seite/Richtung, Invertieren, Spiegeln; bei Mehrpolen Name, Beschriftung und deren Position, Drehung.
- **Text:** frei platzierbar, Größe, fett/kursiv, Farbe, Drehung, Satz als Text oder Formel (`$…$`, `_`, `\Omega` werden
  automatisch als Formel gesetzt).
- **Stil:** Farbe, Füllung, Linienstärke, Linienart, Pfeilspitzen an beiden Enden.
- **Verschieben:** Werkzeug *Auswählen/Verschieben* (Hand, Taste `V`) – Element greifen und ziehen.
- Tasten: `Entf`/`Rücktaste` löschen · Pfeiltasten verschieben (Umschalt ×5, Alt ½ Raster) · `R` drehen ·
  `Strg+C`/`X`/`V` kopieren/ausschneiden/einfügen · `Strg+D` duplizieren · `Strg+Z`/`Strg+Y` (bzw. `Strg+Umschalt+Z`) ·
  `Strg++`/`Strg+-`/`Strg+0` Zoom · `Enter` beendet Linienzug/Vieleck · `Esc` bricht ab bzw. hebt die Auswahl auf ·
  `L`/`T` Linie/Text. Alt beim Ziehen = halbe Rasterschritte.
- „An Cursorposition einfügen“ setzt den Code ins Dokument; „In Skizze bearbeiten“ an einer eingefügten Skizze öffnet sie wieder.

## Diagramme aus Daten

*Einfügen → Diagramm* (wie „Diagramm einfügen“ in Word) – das Diagramm entsteht als Vektorgrafik mit `pgfplots`
(mitgeliefert) und kompiliert auch in TeX Live, MiKTeX und Overleaf.

- **Diagrammart:** Säulen, Balken, Linie, Fläche, Punkte (XY), Kreis.
- **Daten:** Tabelle im Dialog – erste Zeile = Namen der Datenreihen, erste Spalte = Kategorien bzw. x-Werte. Einen
  Bereich in **Excel/LibreOffice kopieren** und mit `Strg+V` in eine Zelle einfügen (in die erste Zelle: ersetzt die
  ganze Tabelle). Dateien: CSV (Trennzeichen `;`, `,` oder Tabulator). Zahlen mit Dezimalkomma (`12,5`),
  Tausenderpunkt (`1.234,5`) und `%` werden erkannt. `Eingabetaste` springt eine Zeile tiefer, Knöpfe fügen
  Zeilen/Reihen an, *Tauschen* vertauscht Zeilen und Spalten. *Aus Datei (CSV, Excel) …* verknüpft die Daten mit
  einer Datei (siehe [Verknüpfte Daten](#verknüpfte-daten-csv-excel)).
- **Optionen:** Titel, Achsenbeschriftungen, Legende (Standard: unter dem Diagramm), Breite, Gitternetz, gestapelt
  (Säulen/Balken), Datenpunkte markieren und Linien glätten (Linie/Fläche), Dezimalkomma (richtet sich nach der
  Dokumentsprache). Jahreszahlen als x-Werte erscheinen ohne Tausendertrennung.
- **Beschriftung und Label:** werden zur Abbildungsunterschrift bzw. zum Ziel für Querverweise (`fig:…`).
- Die Vorschau im Dialog erzeugt die eingebaute Engine. **Doppelklick** auf ein eingefügtes Diagramm (oder
  *Diagramm bearbeiten* im Bearbeitungsfeld) öffnet den Dialog wieder mit allen Daten. Das Modell steht als erste
  Kommentarzeile (`% VisuTeX-Diagramm: …`) im Code; von Hand geänderter Diagrammcode bleibt erhalten, lässt sich danach
  aber nur noch als Code bearbeiten.

## Verknüpfte Daten (CSV, Excel)

*Einfügen → Aus Datei* holt eine Tabelle oder einen einzelnen Wert aus einer CSV-, TSV-, TXT-, Excel- (`.xlsx`,
`.xlsm`) oder LibreOffice-Datei (`.ods`; altes `.xls` bitte als `.xlsx` speichern).

- **Ablauf:** Datei wählen, bei Excel das Blatt, dann den Bereich – als `A1:C10` eintippen oder in der Vorschau
  aufziehen (leer = alles Belegte). Zahlenformat: Nachkommastellen, Dezimalzeichen (Standard: wie die
  Dokumentsprache), Tausendertrennzeichen, Prozent. Ohne Vorgaben erscheinen Excel-Zahlen und -Daten wie in der Datei
  formatiert, CSV-Werte unverändert.
- **Tabelle** einfügen, **Wert** in den Text setzen (eine Zelle gewählt: *Als Wert in den Text*; nur in Absätzen und
  Überschriften) oder im **Diagramm**-Dialog *Aus Datei …*.
- **Wo die Datei liegt:** Sie wird in den Projektordner nach `Daten/` kopiert und reist mit dem Projekt (auch in der
  `.visutex`). Woher sie stammt, merkt sich nur dieser Rechner: *Aus Original neu laden* im Daten-Dialog holt den
  neuen Stand.
- **Aktualisieren:** Ändert sich die Datei, erscheint beim Zurückkehren ins Fenster eine Leiste mit *Aktualisieren*
  (ein Undo-Schritt). *Referenzen → Verknüpfte Daten* zeigt alle Verknüpfungen mit Zustand, zum Bearbeiten, Lösen oder
  „beim Öffnen automatisch aktualisieren“. Wurde eine verknüpfte Tabelle von Hand geändert, fragt VisuTeX vor dem
  Ersetzen.
- **Im LaTeX-Code** stehen die Werte selbst; die Verknüpfung steht als Kommentar (`%% VisuTeX-begin: daten …`) daneben.
  Die `.tex` kompiliert deshalb auch ohne die Datendatei und ohne zusätzliche Pakete. Formeln einer Excel-Datei werden
  nicht berechnet – es gilt der gespeicherte Wert.

## Überprüfen

*Überprüfen → Abgabe-Check* prüft auch **Stil** (sehr lange Sätze, Füllwörter, doppelte Wörter, Leerzeichen und
Striche, gerade Anführungszeichen, von Hand geschriebene „Abbildung 3“ – Deutsch und Englisch) sowie **Formeln und
Einheiten** (fehlendes Leerzeichen „5kg“, falsch geschriebene Einheiten, falsches Dezimalzeichen, Klammern,
`\left`/`\right`, Funktionsnamen ohne Befehl). Ein Klick springt zum Absatz; geändert wird nichts von selbst.

### Abgabe-Check

*Überprüfen → Abgabe-Check* prüft das Dokument vor der Abgabe und listet die Funde links, gruppiert nach Bereich
(Fehler zuerst); ein Klick springt zur Stelle:

- **Querverweise:** Verweis auf unbekanntes Label, doppelt vergebene oder nie verwendete Labels.
- **Literatur:** zitierte Quelle fehlt in der `.bib`, Zitate ohne Literaturdatei, Literaturdatei nicht gefunden.
- **Abbildungen und Tabellen:** ohne Beschriftung, Bilddatei fehlt.
- **Gliederung:** leere Abschnitte, übersprungene Ebenen (z. B. Kapitel → Unterabschnitt).
- **Inhalt:** Platzhalter und Notizen (`TODO`, `FIXME`, `XXX`, „Lorem ipsum“, Vorlagenfelder wie `[Titel der Arbeit]`),
  leere Titelseitenfelder, Kommentare.
- **Kompilieren und Seitenlayout:** Fehler des letzten Kompilierens, über den Rand ragender Text (Overfull hbox) und zu
  volle Seiten – dafür vorher kompilieren (`F5`).

Nach Änderungen *Erneut prüfen* (↻).

### Versionsverlauf

Jedes **Speichern** legt automatisch eine Version an – mit Text, Bildern und Literatur (unveränderter Stand: keine
neue). *Überprüfen → Versionsverlauf* zeigt sie nach Tagen mit Uhrzeit, Name und Wortzahl (inkl. Zu-/Abnahme) und oben,
wo sie liegen:

- **Version speichern …** sichert den aktuellen Stand unter einem Namen (z. B. „Abgabe“). Benannte Versionen bleiben
  immer erhalten; von den automatischen alle der letzten 24 Stunden, davor die letzte je Tag.
- **Klick** auf eine Version vergleicht sie mit dem aktuellen Stand; über die Knöpfe daneben: vergleichen,
  **wiederherstellen** (der aktuelle Stand wird vorher als Version gesichert; Bilder und Literatur der Version kommen
  zurück, wenn sie abweichen; übernommen ist die alte Fassung erst nach dem Speichern), umbenennen, löschen.
- **Projektdateien (`.visutex`)** tragen ihren Verlauf in sich (siehe unten) – er reist beim Verschieben, Umbenennen
  und Kopieren mit. Abschalten: *Datei → Optionen → „Versionsverlauf in der Projektdatei speichern“* (dann nur auf
  diesem Computer). *Speichern unter* nimmt den Verlauf mit.
- **Einzelne `.tex`-Dateien:** Ort wählbar unter *Datei → Optionen → „Versionsverlauf einzelner .tex-Dateien“* –
  auf diesem Computer (App-Datenordner, Standard), neben dem Dokument (Ordner `.visutex-versionen`) oder ein eigener
  Ordner (z. B. in der Cloud).

### Projektdatei (`.visutex`) – eine Datei wie `.docx`

Eine `.visutex`-Datei ist ein **ZIP** mit allem, was zum Dokument gehört:

```text
Bachelorarbeit.visutex
├── Bachelorarbeit.tex      vollständiges LaTeX-Dokument
├── Abbildungen/…, literatur.bib, Teildateien
├── LIESMICH.txt            Hinweis für alle ohne VisuTeX
└── visutex/                nur für VisuTeX: Ansicht, Einstellungen, Versionsverlauf
```

- **Ohne VisuTeX weiterarbeiten:** Datei entpacken (oder in `.zip` umbenennen) und `Bachelorarbeit.tex` in einem
  beliebigen LaTeX-Editor öffnen (TeXstudio, TeXworks, VS Code …) – oder das ZIP bei Overleaf hochladen. Der Ordner
  `visutex/` kann dabei ignoriert werden.
- **Teilen** schickt standardmäßig eine Kopie **ohne** Versionsverlauf (Empfänger sehen keine früheren Fassungen);
  „Versionsverlauf mitschicken“ im Teilen-Dialog nimmt ihn mit.
- **Datei → Exportieren → LaTeX-Projekt (ZIP):** `.tex`, Bilder und Literatur ohne VisuTeX-Daten – zum Hochladen bei
  Overleaf oder für jeden anderen Editor.
- Gespeichert wird immer erst in eine temporäre Datei, die dann die alte ersetzt: Ein Absturz beim Speichern lässt die
  bisherige Datei unversehrt. Ältere `.visutex`-Dateien (JSON) öffnen weiterhin und werden beim nächsten Speichern
  zur Projektdatei. Beim Öffnen entpackt VisuTeX in einen Arbeitsordner im App-Datenordner; neu eingefügte Bilder
  landen beim Speichern in der Datei.

### Word-Dokumente (.docx)

Für Betreuerinnen und Kollegen, die mit Word arbeiten, liest und schreibt VisuTeX Word-Dokumente (`.docx`) –
ohne Word, ohne Internet und ohne Zusatzprogramme.

- **Öffnen:** *Datei → Öffnen* zeigt auch `.docx`-Dateien. Der Inhalt wird zu einem **neuen, noch nicht
  gespeicherten** Dokument (die Word-Datei bleibt unverändert); Bilder landen im Ordner `Abbildungen/`. Was sich
  nicht genau übernehmen ließ, zeigt ein Hinweisfenster (gezählt, z. B. „Form oder Textfeld nicht übernommen (2×)“).
- **Exportieren:** *Datei → Exportieren → Word-Dokument (.docx)*. Im Dialog wählen, ob `%`-Kommentarblöcke als
  Word-Kommentare und nachverfolgte Änderungen als Word-Änderungen mitgehen (sonst werden die Änderungen
  angenommen). Word fragt beim Öffnen, ob die Felder aktualisiert werden sollen – *Ja* füllt Inhaltsverzeichnis
  und Seitenzahlen der Querverweise.

| Inhalt | Öffnen (Word → VisuTeX) | Exportieren (VisuTeX → Word) |
|---|---|---|
| Überschriften 1–6, Titel | ✓ (auch Word in anderen Sprachen) | ✓ mit Nummerierung |
| Fett, kursiv, unterstrichen, Farbe, Größe, Schrift, hoch/tief | ✓ | ✓ |
| Listen (auch verschachtelt, Startwert, eigene Nummern wie „a)“) | ✓ | ✓ |
| Tabellen mit verbundenen Zellen | ✓ | ✓ (Linien je Tabellenstil) |
| Bilder mit Beschriftung | ✓ (eingebettete; verknüpfte nie; SVG ohne Verweise auf Dateien) | ✓ (PDF-Grafiken als Bild; nur Bilder aus dem Projektordner bis 64 MB) |
| Formeln | ✓ (Word-Formeleditor → LaTeX) | ✓ als Word-Formel, sonst als Bild |
| Fußnoten, Endnoten | ✓ (Endnoten werden Fußnoten) | ✓ als Fußnoten |
| Kommentare, Änderungen | ✓ (`%`-Kommentare bzw. Änderungen) | ✓ (wählbar) |
| Verzeichnisse, Querverweise | ✓ | ✓ als Word-Felder |
| Zitate, Literaturverzeichnis | Zitate aus Zotero oder anderen Literaturprogrammen als Text | ✓ als Text aus der `.bib`-Datei; beim erneuten Öffnen wieder Zitate |
| TikZ, Diagramme, eigene LaTeX-Umgebungen, Titelseite | – | als Bild (mit der eingebauten TeX-Engine gesetzt) |

Bekannte Grenzen: Formen, Textfelder, SmartArt, Word-Diagramme, eingebettete Fremddokumente (`altChunk`),
ausgeblendeter Text und Ruby-Aussprachehilfen werden nicht übernommen (Hinweis); sehr umfangreiche Dateien werden
nach einer festen Menge Inhalt abgeschnitten (Hinweis); Kopf- und
Fußzeilen werden nicht gelesen (beim Export: Seitenzahl unten Mitte); weitere Absätze in einem Listenpunkt werden
beim Öffnen eigene Absätze; Sprungmarken bekommen beim Öffnen neue Namen (`sec:…`, `fig:…`).

### Vergleichen

Der Vergleich zeigt geänderte Stellen mit etwas Kontext: gelöschte Zeilen rot, neue grün, **geänderte Wörter
hervorgehoben**; oben die Bilanz (Änderungen, Wörter mehr/weniger) und Pfeile zur vorherigen/nächsten Änderung.
*Überprüfen → Mit Datei vergleichen …* vergleicht den aktuellen Stand mit einer beliebigen `.tex`-Datei (z. B. der
Fassung mit Anmerkungen der Betreuerin oder des Betreuers).

## Folien

- **Datei** (links neben den Registern): derselbe Datei-Bereich wie im Dokument, zusätzlich *Eigenschaften* der
  Präsentation (Titel, Untertitel, Autor, Datum, Sprache); Exportieren bietet PDF und LaTeX-Beamer.
- **Schrittweises Aufdecken:** Element wählen → Feld *Erscheint ab Klick* (Format rechts) auf 2, 3 … setzen; am Element
  steht die Klicknummer. Das PDF hat je Klick eine Seite (Beamer-Überlagerung `\only<n->`); Handzettel zeigen nur die fertige
  Folie. In geöffneten Beamer-Dokumenten zeigt *Vorschau der Folie* die Seite, auf der der Rahmen beginnt.
- **Fremde Beamer-Dokumente:** Eine `.tex`-Datei mit `\documentclass{beamer}` fragt beim Öffnen, ob sie im
  Folien-Editor erscheinen soll. Jede Folie (`\begin{frame}…\end{frame}`) ist dann ein Eintrag in der Folienliste, ihr
  **LaTeX-Code** wird in der Mitte bearbeitet; „Text vor dieser Folie“ enthält z. B. `\section`. Präambel, Thema und
  alles zwischen den Folien bleiben **wörtlich** erhalten – ohne Änderung ist die exportierte Datei bytegleich zum
  Original. Neue Folien sind leere Rahmen, ausgeblendete Folien entfallen beim Export. Gesetzt wird im Ordner der
  Originaldatei (relative Bilder funktionieren). Mitgeliefert sind die Standard-Beamer-Themen (Madrid, Berlin,
  Copenhagen, CambridgeUS, Singapore … und Metropolis, jeweils mit Farb-, Schrift-, Innen- und Außenthemen); ohne die
  Themen Warsaw, shadow und plain (sie brauchen neuere Beamer-Dateien als das Bundle). Andere Themen setzen, wenn
  *Optionen → Fehlende TeX-Pakete online nachladen* eingeschaltet ist.
- **Folien** links (Ziehen ordnet um), **Arbeitsfläche** in der Mitte, **Format** rechts (Position, Größe, Drehung,
  Füllung, Linie, Text, Formel), **Notizen** unten.
- **Einfügen:** Textfeld, Formen, Bild, Formel; Textfelder und Formen werden auf der Fläche aufgezogen.
- **Bearbeiten:** Doppelklick auf Text; Ziehen verschiebt mit Raster und intelligenten Hilfslinien (Alt: frei), Anfasser
  skalieren (Umschalt: Seitenverhältnis) und drehen.
- **Tasten:** `Entf`/`Rücktaste` löschen, Pfeiltasten verschieben, `Strg+C/X/V/D`, `Strg+Z/Y`, `Esc`.
- **Anordnen:** Vordergrund/Hintergrund, Ausrichten, Verteilen, Raster und Rasterweite. **Gruppieren** (`Strg+G`, lösen
  mit `Strg+Umschalt+G`): Die Gruppe wird gemeinsam gewählt, verschoben und ausgerichtet; `Alt`+Klick wählt ein
  einzelnes Element darin. **Position sperren** hält Elemente fest (gestrichelter Rahmen; weder Ziehen noch
  Pfeiltasten noch `Entf` wirken). **Gleiche Breite/Höhe** übernimmt die Maße des zuerst gewählten Elements.
- **Entwurf:** 16:9 oder 4:3, Hintergrund, Text- und Akzentfarbe, Schrift, **Folienmaster**.
- **Folienmaster** (*Entwurf → Folienmaster*): bearbeitet die Layouts. Platzhalter geben Lage, Größe und Format vor;
  eine Änderung wirkt auf alle Folien dieses Layouts, soweit dort nichts von Hand geändert wurde. Alles andere, was du
  hinzufügst (Logo, Balken, fester Text), erscheint auf jeder Folie des Layouts; dazu Fußzeile mit Foliennummer, Datum
  und Text. *Start → Layout* wechselt das Layout einer Folie, die Inhalte wandern mit. Im LaTeX-Code steht je Layout ein
  Makro (`\vtxlayout…`), das jede Folie aufruft. Präsentationen aus früheren Versionen behalten ihr Aussehen; der
  Master wirkt auf sie, sobald eine Folie ein Layout zugewiesen bekommt.
- **Präsentieren:** *Präsentieren* bzw. `F11`; Pfeiltasten/Leertaste/Klick weiter, `Esc` beendet.
  *Bildschirmpräsentation → Als PDF vorführen* setzt die Folien vorher mit LaTeX und zeigt genau das Ergebnis.
- **Handzettel** (*Bildschirmpräsentation → Handzettel (PDF)*): 1, 2, 4 oder 6 Folien je A4-Seite, auf Wunsch mit
  Notizseiten.
- **Speichern** (`Strg+S`) als `.vtxslides`; **Exportieren** als PDF oder als LaTeX-Beamer (`.tex`).

## Mehrere Fenster

VisuTeX läuft nur **einmal** (ein Prozess). Öffnet man eine Datei per Doppelklick, während VisuTeX läuft, erscheint sie
im laufenden Programm: im leeren Fenster, sonst in einem **neuen Fenster** (je Dokument eines). Ist die Datei schon offen,
kommt dieses Fenster nach vorn.

- *Ansicht → Fenster*: Liste aller offenen Dokumente (● = dieses Fenster), *Neues Fenster* (`Strg+Alt+N`) und
  *Nebeneinander anordnen mit …* (zwei Fenster teilen sich den Bildschirm). `Strg+Tab` / `Strg+Umschalt+Tab` wechseln
  das Fenster. *Datei → Öffnen* und *Neu* fragen bei geändertem Dokument nicht mehr nach, sondern nutzen ein neues Fenster.
- **LaTeX-Spiegel:** In der Seitenleiste lässt sich neben *PDF* der Reiter *LaTeX* wählen: der Code des Dokuments, nur
  lesend, mit markierter Zeile der Schreibmarke – so sieht man beim visuellen Schreiben den Code mit. „Im Code bearbeiten“
  wechselt an dieselbe Stelle in die Code-Ansicht.
- **Wiederherstellung je Fenster:** Jedes Fenster sichert für sich. Nach einem Absturz bietet VisuTeX die Sicherungen
  nacheinander an (Wiederherstellen · Später · Verwerfen).
- Vor Update, Einrichtung oder Deinstallation nennt VisuTeX die Fenster mit ungespeicherten Änderungen und fragt nach;
  die Änderungen werden vorher gesichert.
- Speichern unter dem Namen einer Datei, die in einem anderen Fenster offen ist, warnt.

## Tastenkürzel

*Datei → Tastenkürzel* (oder *Ansicht → Tastenkürzel*): alle Befehle mit Belegung, „+“ klicken und die gewünschte
Kombination drücken. Konflikte werden angezeigt, jeder Befehl lässt sich auf den Standard zurücksetzen.

## Sprachen

- **Oberfläche:** *Datei → Optionen → Sprache der Oberfläche* – Deutsch, English, Français, Español, Italiano, Português,
  Nederlands, Polski. Beim ersten Start gilt die Systemsprache.
- **Dokumentsprache:** *Layout → Sprache* oder *Dokumenteinstellungen* – 24 Sprachen. Sie bestimmt Silbentrennung,
  Anführungszeichen, Dezimalzeichen bei Größen, Datumsformat, die Namen der Verzeichnisse und die Rechtschreibprüfung.
  Neue leere Dokumente übernehmen die Sprache der Oberfläche.

## Add-ons

Add-ons funktionieren wie Add-ins bei Office: Ein Add-on ist eine Datei mit dem Dateityp **`.vtxaddon`**. Sie bringen
Präambelzeilen, TeX-Dateien, Bausteine im Menüband und Vorlagen mit – deklarativ, ohne ausführbaren Code. Add-ons **mit**
Code gibt es als eigene Art (siehe unten).

- **Installieren:** Doppelklick auf die `.vtxaddon`-Datei, *Datei → Öffnen* oder *Datei → Add-ons → Aus Datei
  installieren …* (auch `.zip`) bzw. *Aus Ordner installieren …*. Vorher zeigt eine **Sicherheitsabfrage**, was das
  Add-on mitbringt (Schaltflächen, Vorlagen, TeX-Dateien, alle Präambelzeilen) und ob eine vorhandene Version ersetzt
  wird.
- **Verwenden:** Reiter **Add-ons** im Menüband oder *Einfügen → Meine Add-ons*; Vorlagen unter *Datei → Neu*.
- **Verwalten** (*Datei → Add-ons*): ein-/ausschalten, bearbeiten, **als Add-on-Datei exportieren**, entfernen.
  *Add-on-Ordner öffnen* und *Neu laden* helfen beim Entwickeln; fehlerhafte Add-ons stehen mit Ursache unter
  „Wird nicht geladen“.
- **Eigene Add-ons erstellen:** *Eigenes Add-on erstellen* (ohne Programmieren); Add-on und Menüband-Schaltflächen
  erhalten auf Wunsch ein eigenes **SVG-Symbol** (*SVG wählen …*), das sich dem hellen bzw. dunklen Design anpasst.

### Add-ons mit Code

Manche Add-ons bringen **Programmcode** mit (z. B. ein Wortzähler oder ein Add-on, das Abkürzungen vereinheitlicht).
Sie können das Dokument lesen und ändern, eigene Befehle im Reiter **Add-ons** und in der Befehlspalette anbieten,
Dialoge zeigen und auf Speichern oder Kompilieren reagieren.

> **Achtung:** Ein Add-on mit Code läuft mit **Ihren Rechten** – wie jedes Programm, das Sie starten. Installieren Sie
> es nur aus einer Quelle, der Sie vertrauen.

- **Installieren:** wie jedes Add-on. Die Sicherheitsabfrage zeigt zusätzlich einen **roten Warnblock** und listet, was
  ausgeführt wird (Startbefehl, Dateien mit Ausführungsrecht, Befehle, Ereignisse). Sie müssen das Häkchen „Ich verstehe das
  und vertraue dem Autor“ setzen.
- **An/aus:** Nach der Installation ist das Add-on **ausgeschaltet** und führt keinen Code aus. Mit dem Schalter
  **Code aktiv** in der Add-on-Verwaltung (*Datei → Add-ons*) starten Sie es; beim Ausschalten wird es samt aller
  Teilprozesse beendet. Fehlt eine benötigte Laufzeit (z. B. Python), steht dort eine klare Meldung („… nicht gefunden“);
  gibt es das Add-on nicht für Ihr System, steht dort „Nicht für diese Plattform verfügbar“.
- **Verwenden:** Die Befehle stehen im Reiter **Add-ons** (Gruppen wie vom Add-on vorgesehen) und in der
  **Befehlspalette** als „*Add-on-Name*: *Befehl*“; Tastenkürzel lassen sich unter *Datei → Tastenkürzel* belegen. Ein Befehl,
  der nur in der visuellen Ansicht oder nur in der Code-Ansicht funktioniert, ist in der anderen ausgegraut. Dauert ein
  Befehl länger, erscheint in der Statuszeile „… läuft … [Abbrechen]“. Jede Änderung, die ein Add-on am Dokument
  vornimmt, ist **ein Schritt für Strg+Z**; unten erscheint der Hinweis „*Name* hat das Dokument geändert – Strg+Z macht es
  rückgängig“. Einträge der Add-ons in der Statuszeile (z. B. „1 234 Wörter“) lassen sich anklicken, wenn das Add-on das vorsieht.
  Dialoge von Add-ons zeigen immer den Namen und das Symbol des Add-ons.
- **Verwalten** (*Datei → Add-ons*, beim jeweiligen Add-on): Der **Status** (läuft, startet …, Fehler, gestoppt) mit Grund
  und seit wann; **Neu starten**; **Einstellungen** (ein Formular mit den Optionen des Add-ons); **Daten-Ordner öffnen**;
  **Add-on beenden** bei einem Add-on, das nicht mehr antwortet. Stürzt ein Add-on ab, startet VisuTeX es bis zu
  dreimal automatisch neu („Automatischer Neustart in …“), danach steht der Fehler dort und Sie starten es von Hand neu.
- **Protokoll:** **Protokoll anzeigen** zeigt die letzten 1000 Zeilen (Start, Ende, Meldungen des Add-ons) mit
  **Kopieren** und **Ordner öffnen** – nützlich, wenn ein Add-on nicht tut, was es soll, oder um dem Autor einen Fehler
  zu melden. Geheime Einstellungen (Schlüssel, Kennwörter) werden dort durch `***` ersetzt.
- **Entwicklermodus:** Wer selbst Add-ons baut, schaltet beim Add-on den **Entwicklermodus** ein: Er schreibt zusätzlich
  einen **Mitschnitt aller Nachrichten** zwischen VisuTeX und dem Add-on (`<id>.trace.jsonl` im Protokoll-Ordner) und startet das Add-on nach einem
  Absturz nicht von selbst neu. Für alle anderen ist er aus.
- **Entfernen:** Bei Add-ons mit Code fragt VisuTeX, ob die **Einstellungen und Daten** des Add-ons ebenfalls gelöscht
  werden sollen (Vorgabe: **Behalten**).

### MCP-Add-on (Schnittstelle für eigene Programme)

**Was es ist.** Das Add-on **MCP-Dienst** (`visutex-mcp`) ist eine Schnittstelle nach dem *Model Context Protocol*
(MCP). Über sie kann ein **von Ihnen selbst betriebenes Programm** (ein „MCP-Client“) VisuTeX bedienen: das Dokument
lesen, gezielt ändern, kompilieren und Projektdateien lesen. **VisuTeX selbst enthält keine KI-Funktionen**; das Add-on
ist nur die Schnittstelle. Es ist ein separates Add-on und nach der Installation **ausgeschaltet**.

**Installieren.** Die Datei `visutex-mcp-<Version>.vtxaddon` aus dem Release herunterladen und doppelklicken
(Installationsabfrage bestätigen), oder aus dem Projektordner selbst bauen: `node scripts/build-addon-mcp.mjs`
(offline; Ergebnis `dist/visutex-mcp-<Version>.vtxaddon`).

**Einschalten.** *Datei → Add-ons*: Das Add-on enthält Programmcode und läuft mit Ihren Rechten; schalten Sie es daher
bewusst ein.

**Einrichten.** Im Reiter *Add-ons* den Befehl **MCP einrichten …** ausführen. VisuTeX zeigt die fertige Konfiguration
mit dem richtigen Pfad zum Programm (zum Kopieren):

```json
{
  "mcpServers": {
    "visutex": {
      "command": "<Pfad>/visutex-mcp-<Plattform>",
      "args": ["bridge"]
    }
  }
}
```

Diesen Eintrag in die MCP-Einstellungen Ihres Clients übernehmen. Clients mit Kommandozeilen-Einrichtung brauchen
meist nur eine Zeile: `<client> mcp add visutex -- "<Pfad>" bridge` (Pfad wie in der angezeigten Konfiguration). Der
Pfad bleibt bei Updates des Add-ons gleich. Liegen die Add-on-Daten nicht am üblichen Ort, ergänzt VisuTeX in der
Konfiguration `--daten <Ordner>`.

**Freigabe je Sitzung.** Verbindet sich ein Programm, fragt VisuTeX im aktiven Fenster (der Name des Programms ist
dessen eigene Angabe und wird nur als Text angezeigt):

| Knopf | Wirkung |
|---|---|
| **Erlauben** | Lesen und Ändern der geöffneten Dokumente (jede Änderung mit Strg+Z rückgängig). |
| **Nur lesen** | Nur Lesen, Suchen und Stellen zeigen. |
| **Ablehnen** | Kein Zugriff. |

Die Freigabe gilt nur für diese eine Verbindung; bei einer neuen Verbindung wird neu gefragt. Es gibt keine dauerhafte
„immer erlauben“-Option. Bis zur Antwort sind alle Werkzeuge gesperrt. Nach **Ablehnen** oder **Trennen** verbindet
sich das Programm 30 Sekunden lang nicht neu (keine Dialogflut). Ist schon ein MCP-Dialog offen, öffnen die Befehle
*MCP einrichten …* und *MCP-Verbindungen …* keinen zweiten, sondern weisen darauf hin.

**Statuszeile und Trennen.** In der Statuszeile steht z. B. *MCP: verbunden (Name)*, *MCP: nur lesen*,
*MCP: Freigabe offen* oder *MCP: N Verbindungen*. Ein Klick (oder der Befehl **MCP-Verbindungen …**) zeigt die
Verbindungen und bietet **Trennen** bzw. **Alle trennen**; der Befehl **MCP: alle Verbindungen trennen**
(Befehlspalette) tut dasselbe. Es sind höchstens 4 Programme gleichzeitig verbunden. Die Verbindung endet auch beim
Ausschalten des Add-ons und beim Beenden von VisuTeX.

**Einstellungen** (*Datei → Add-ons*, beim Add-on):

| Einstellung | Vorgabe |
|---|---|
| Änderungen erlauben, wenn freigegeben | an |
| Kompilieren erlauben | an |
| Projektdateien schreiben erlauben (wirkt nur zusammen mit „Änderungen erlauben“) | **aus** |
| Mehrere Dokumentfenster: aktives Fenster nehmen oder Angabe verlangen | aktiv |

**Werkzeuge.** Das Programm sieht diese Werkzeuge:

| Werkzeug | Zweck | Bei „Nur lesen“ |
|---|---|---|
| `visutex_list_windows` | offene Dokumentfenster auflisten | ja |
| `visutex_get_document` | Dokument lesen (Gliederung oder Blöcke mit Klartext und LaTeX, `revision`) | ja |
| `visutex_get_selection` | Markierung bzw. Schreibmarke lesen | ja |
| `visutex_find` | suchen wie die Suchleiste | ja |
| `visutex_replace_blocks` | Blöcke durch neues LaTeX ersetzen (visuelle Ansicht) | nein |
| `visutex_insert_blocks` | Blöcke einfügen (visuelle Ansicht) | nein |
| `visutex_delete_blocks` | Blöcke löschen (visuelle Ansicht) | nein |
| `visutex_edit_latex` | gezielte Änderung: eindeutigen Ausschnitt ersetzen (beide Ansichten) | nein |
| `visutex_replace_text` | Suchen und Ersetzen (bei vielen Treffern bestätigen Sie eine Vorschau) | nein |
| `visutex_select` | Schreibmarke setzen und Stelle zeigen (ändert nichts; höchstens einmal je Sekunde) | ja |
| `visutex_compile` | kompilieren (PDF-Vorschau aktualisiert sich), liefert Meldungen | nein |
| `visutex_get_compile_messages` | Meldungen des letzten Kompilierlaufs | ja |
| `visutex_list_project_files` | Dateien im Projektordner auflisten | ja |
| `visutex_read_project_file` | Textdatei im Projektordner lesen (Binärdateien nur beschrieben) | ja |
| `visutex_write_project_file` | Textdatei im Projektordner schreiben (Einstellungen „Projektdateien schreiben“ **und** „Änderungen erlauben“; Vorgabe aus; nicht das offene Hauptdokument) | nein |
| `visutex_save_document` | Dokument speichern wie Strg+S | nein |

Ändernde Werkzeuge brauchen die zuletzt gelesene `revision`; hat sich das Dokument inzwischen geändert, wird nichts geändert und das Werkzeug meldet einen Revisionskonflikt – dann neu lesen und erneut versuchen. Sehr große Antworten
(über 200 000 Zeichen) werden gekürzt; das Werkzeug sagt dann, wie man in Teilen liest.

**Sicherheit.**
- Die Verbindung ist **nur lokal und nur für Ihren eigenen Benutzer** (Windows: Named Pipe mit eigener Zugriffsliste;
  Linux: Unix-Socket in einem nur für Sie zugänglichen Ordner mit Prüfung des Benutzers). Zusätzlich gibt es einen
  gegenseitigen **Schlüssel-Handschlag**. **Kein Netzwerk.**
- Jede Verbindung braucht Ihre Freigabe; „Nur lesen“ sperrt alle ändernden Werkzeuge.
- **Jede Änderung ist ein eigener Undo-Schritt** (Strg+Z).
- Projektdateien nur im Projektordner (keine absoluten Pfade, kein `..`); Schreiben ist standardmäßig aus.

**Fehlersuche.**
- *Das Programm erreicht VisuTeX nicht:* VisuTeX muss laufen und das Add-on eingeschaltet sein (Status in
  *Datei → Add-ons*). Danach das Programm bzw. die Brücke neu starten (nach einem Neustart von VisuTeX gilt ein neuer
  Schlüssel).
- *„MCP: nicht verfügbar“ in der Statuszeile:* Der MCP-Dienst läuft schon in einer **anderen VisuTeX-Instanz**. Nur eine
  Instanz kann die Schnittstelle bereitstellen; die andere beenden.
- *„MCP: Fehler“ mit dem Hinweis „von einem anderen Benutzerkonto belegt“:* Ein anderes Benutzerkonto auf diesem
  Rechner hat den Namen der Schnittstelle besetzt. VisuTeX weicht dann selbst auf einen anderen, zufälligen Namen aus
  (die Brücke findet ihn über die Schlüsseldatei); nur wenn das mehrmals scheitert, erscheint diese Meldung – dann den
  Rechner-Administrator fragen. Unter Linux erscheint „MCP: Fehler“ auch, wenn der Ordner der Schnittstelle für andere
  zugänglich ist; VisuTeX ändert vorhandene Ordner nicht selbst, sondern lehnt sie ab.
- *Ein Werkzeug meldet „nicht freigegeben“ oder „nur Lesezugriff“:* In VisuTeX **Erlauben** wählen bzw. neu verbinden.
- *Protokoll:* `mcp.log` im Daten-Ordner des Add-ons (*Datei → Add-ons → Daten-Ordner öffnen*; ab 1 MB rollierend zu
  `mcp.log.1`). Je Aufruf eine Zeile mit Zeit, Programm, Werkzeug, Fenster, Ergebnis-Code und Dauer – **ohne Inhalte**.
  Das Protokoll des Add-ons selbst steht in der Verwaltung unter *Protokoll*.

Die vollständige Anleitung für Add-on-Entwickler (Dateityp, `addon.json`, Symbole, TeX-Dateien, Beispiel,
Fehlermeldungen) steht in [ADDONS.md](ADDONS.md); Add-ons mit Code beschreibt
[ADDONS-ENTWICKLUNG.md](ADDONS-ENTWICKLUNG.md).

## Änderungen nachverfolgen

Wie in einer Textverarbeitung lassen sich Einfügungen und Löschungen markieren – etwa wenn die Betreuerin
die Arbeit durchsieht oder man selbst Korrekturen sichtbar machen möchte.

- **Einschalten:** *Überprüfen → Nachverfolgung → Änderungen nachverfolgen* oder **Strg+Umschalt+E**.
  Neuer Text erscheint farbig unterstrichen, gelöschter Text bleibt durchgestrichen stehen, bis die
  Änderung angenommen wird. Markieren und Überschreiben ergibt eine **Ersetzung** (neu und alt nebeneinander).
  Eigener, noch nicht angenommener Text verschwindet beim Löschen wirklich.
- **Name und Kürzel:** *Datei → Optionen → Name für Änderungen und Kommentare / Kürzel*. Das Kürzel steht
  in der `.tex` bei jeder Änderung (`id=AB`); ohne Angabe bildet VisuTeX es aus dem Namen bzw. dem Autor
  des Dokuments.
- **Annehmen/Ablehnen:** *Annehmen ▾* bzw. *Ablehnen ▾* – die Änderung an der Schreibmarke, alle Änderungen
  oder alle eines Autors. *Vorherige/Nächste Änderung* springt durch das Dokument. Jeder Schritt lässt sich
  mit Strg+Z rückgängig machen. Der *Abgabe-Check* listet alle Änderungen mit Knöpfen zum Annehmen und
  Ablehnen und warnt, solange noch welche offen sind.
- **Anzeige:** *Anzeige ▾* zeigt alle Markierungen, nur die Endfassung (Löschungen ausgeblendet) oder das
  Original (Einfügungen ausgeblendet) – das Dokument selbst ändert sich dabei nicht.
  *Im PDF nur die Endfassung zeigen* setzt die Paketoption `final`; sonst zeigt auch das PDF die Markierungen.
  Lädt die eigene Präambel eines fremden Dokuments `changes` selbst, wirkt der Schalter nicht – VisuTeX weist
  beim Kompilieren darauf hin; dann `final` in der Präambel ergänzen.
- **Annehmen/Ablehnen nur in der visuellen Ansicht:** In der LaTeX-Ansicht sind die Knöpfe gesperrt; ein
  Klick in der Seitenleiste wechselt vorher zur visuellen Ansicht. Hat sich eine Änderung inzwischen
  verändert (z. B. nach dem Laden einer Version), aktualisiert VisuTeX die Liste und führt nichts blind aus.
- **Kopieren, Einfügen, Ziehen:** Kopiert wird immer die Endfassung – gelöschter Text kommt beim Einfügen
  nicht zurück.
- **Grenzen:** Markiert werden Änderungen am Text (auch in Überschriften, Listen, Tabellenzellen; Zitate,
  Formeln und Zeilenumbrüche im Text werden mitmarkiert). Eine Löschung über mehrere Absätze wird je Absatz
  als Löschung markiert, die Absätze bleiben getrennt. Neue oder gelöschte Absätze, Tabellen, Bilder und
  Formelblöcke werden ausgeführt, aber nicht markiert – VisuTeX weist bei jedem solchen Vorfall darauf hin
  (höchstens alle paar Sekunden). Ob die Nachverfolgung an ist, wird nicht im Dokument gespeichert.
- **In der `.tex`:** Änderungen stehen als `\added[id=AB]{…}`, `\deleted[id=AB]{…}` und
  `\replaced[id=AB]{neu}{alt}` des Standardpakets `changes` (in TeX Live, MiKTeX und Overleaf enthalten,
  bei VisuTeX mitgeliefert; geladen mit `commentmarkup=margin`, also ohne `todonotes`). Die Datei lässt
  sich deshalb in jedem LaTeX-Editor öffnen und kompilieren.
  Fremde Dokumente mit diesen Befehlen zeigt VisuTeX als Änderungen an, sofern ihre Präambel `changes`
  lädt; eigene Makros gleichen Namens bleiben unangetastet. Lädt die eigene Präambel `changes` nicht selbst
  (auch wenn es nur in einer eingebundenen Datei wie `\input{makros}` steht), schreibt VisuTeX neue
  Änderungen als `\chadded`, `\chdeleted` und `\chreplaced` (Option `commandnameprefix=always`) – so
  kommen sie eigenen Makros `\added` usw. nie in die Quere. Bei einer eigenen Präambel ergänzt VisuTeX nur
  am Ende (kommentiert) `\PassOptionsToPackage{…}{changes}`, `\usepackage{changes}`, je eine Zeile
  `\providecommand{\chadded}{\added}` (falls eine eingebundene Datei das Paket schon ohne Präfix lädt) und
  fehlende `\definechangesauthor`-Zeilen (geschützt durch `\ifcsname`, falls das Kürzel schon in einer
  eingebundenen Datei definiert ist). Lädt die eigene Präambel `changes` mit `commandnameprefix=ifneeded`
  erst nach einer eingelesenen Datei (`\input{makros}` …), schreibt und erkennt VisuTeX ebenfalls nur
  `\chadded` usw. (mit Rückfallzeile `\providecommand`), eigene `\added` bleiben LaTeX-Code. Steht
  „Im PDF nur die Endfassung zeigen“ an und lädt eine eingelesene Datei `changes` womöglich schon selbst,
  weist VisuTeX darauf hin, dass die Option dort ergänzt werden muss.
- **Teildateien ohne Präambel** (z. B. ein Kapitel, das das Hauptdokument mit `\input` einbindet), allein
  geöffnet: Die Titelleiste zeigt „Teildatei“. Zum Anzeigen, Setzen und in der Code-Ansicht ergänzt VisuTeX
  eine Präambel, **gespeichert wird aber nur der Inhalt** – die Datei bleibt für `\input` brauchbar.
  `\added` usw. bleiben dort LaTeX-Code (ihre Bedeutung steht im Hauptdokument), neue Änderungen heißen
  `\chadded`, `\chdeleted` und `\chreplaced` und werden beim nächsten Öffnen wieder als Änderungen erkannt.
  Das Hauptdokument muss `changes` laden: Lädt es das Paket gar nicht oder ohne Präfix, ergänzt VisuTeX
  die nötigen Zeilen (bzw. `\providecommand{\chadded}{\added}`), sobald das Hauptdokument in VisuTeX
  bearbeitet und gespeichert wird. Wer in der Code-Ansicht eine eigene Präambel schreibt, macht die
  Datei zu einem vollständigen Dokument. Über das Hauptdokument geöffnet gelten dessen Regeln.

## PDF-Notizen übernehmen

Hat die Betreuerin das PDF mit Notizen versehen (Notizzettel, Textfelder, Hervorhebungen, Unterstreichungen
usw. in einem PDF-Programm), holt *Überprüfen → Rückmeldung → PDF-Notizen übernehmen …* diese Notizen als
Randkommentare ins Dokument.

1. Das kommentierte PDF auswählen. VisuTeX liest die Notizen samt Antworten; das PDF selbst wird nicht verändert.
2. Jede Notiz wird über SyncTeX dem Absatz zugeordnet, auf den sie zeigt. Dafür braucht es eine Kompilierung
   des **aktuellen** Stands – ist die letzte Kompilierung veraltet, kompiliert VisuTeX vorher neu.
3. Die Liste zeigt je Notiz Art, Seite, Autor, Text und das Ziel mit der **Güte der Zuordnung**:
   - *Genau* – die Seite des kommentierten PDFs stimmt mit der aktuellen Kompilierung überein;
   - *Ungefähr* – das Dokument hat sich seit dem kommentierten PDF geändert, die Seite ist gedreht oder die
     Kompilierung passt nicht zum aktuellen Stand;
   - *Nicht zuordenbar* – kein passender Absatz gefunden.
   *Nur genau zugeordnete zeigen* blendet die übrigen aus (ausgeblendete werden nicht übernommen).
   *Nicht zuordenbare am Dokumentende sammeln* legt diese am Ende ab, statt sie wegzulassen.
4. *Übernehmen* fügt die gewählten Notizen als `%`-Kommentarblöcke hinter ihrem Absatz ein (ein
   Rückgängig-Schritt). Schon übernommene Notizen sind gekennzeichnet und werden nicht doppelt eingefügt.

Die Kommentare stehen nur im Quelltext (`% Notiz (B. Treuer, 12.11.2026, S. 3): …`) – das PDF ändert sich
nicht, und kein Notiztext kann als LaTeX ausgeführt werden. Fremde PDFs liest VisuTeX in einem eigenen
Hilfsprozess mit Zeit- und Größengrenzen (höchstens 300 MB, 5000 Notizen); ein beschädigtes PDF kann die App
so nicht beenden. Verschlüsselte PDFs werden nicht unterstützt.

## Linux: Grafikprobleme

Bleibt das Fenster leer oder flackert es, kann VisuTeX vorsichtiger zeichnen. Modus wählen mit der Umgebungsvariable
`VISUTEX_GRAFIK` oder dauerhaft mit einer Zeile in `~/.config/VisuTeX/grafik`:

| Modus | Wirkung |
|---|---|
| `auto` (Standard) | im AppImage und mit NVIDIA-Treiber ohne DMA-BUF |
| `gpu` | nichts ändern |
| `kompatibel` | immer ohne DMA-BUF |
| `software` | ohne DMA-BUF und ohne Compositing (langsamster, aber robustester Weg) |

Selbst gesetzte `WEBKIT_DISABLE_…`-Variablen haben Vorrang. `VISUTEX_GRAFIK_LOG=1` schreibt den gewählten Modus ins
Terminal. Beispiel: `VISUTEX_GRAFIK=software ./VisuTeX.AppImage`
