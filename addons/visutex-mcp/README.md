# MCP-Dienst (Add-on für VisuTeX)

Schnittstelle nach dem *Model Context Protocol* (MCP), über die ein **vom Nutzer selbst betriebenes**
Programm VisuTeX bedienen kann. VisuTeX enthält selbst keine KI-Funktionen; dieses Add-on ist nur
eine Schnittstelle und standardmäßig ausgeschaltet.

- Betriebsart **Dienst** (`visutex-mcp dienst`): startet VisuTeX, wenn das Add-on eingeschaltet ist.
- Betriebsart **Brücke** (`visutex-mcp bridge`): startet der MCP-Client; spricht MCP über stdio.
- Verbindung nur lokal für den eigenen Benutzer (Windows: Named Pipe mit eigener DACL; Linux:
  Unix-Socket in einem `0700`-Ordner mit `SO_PEERCRED`-Prüfung), zusätzlich gegenseitiger
  Schlüssel-Handschlag. Kein Netzwerk.
- Jede Verbindung muss in VisuTeX freigegeben werden (**Erlauben** / **Nur lesen** / **Ablehnen**).
  Jede Änderung ist für den Nutzer ein eigener Undo-Schritt (Strg+Z).

Einrichtung: in VisuTeX den Befehl **MCP einrichten …** (Reiter *Add-ons*) ausführen; er zeigt die
fertige Konfiguration mit dem richtigen Pfad.

Bauen und Packen (offline, aus dem Projektordner): `node scripts/build-addon-mcp.mjs`.
