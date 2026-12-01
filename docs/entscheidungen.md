# Entscheidungen und offene Punkte

Ergänzt den Projektplan. Stand: 1. Dezember 2026.

## Vom Projektinhaber entschieden

- **MCP-Server: Ausbaustufe 2.** Er gehört nicht mehr zum ersten Meilenstein. Das Fertig-Kriterium „von einem Agenten abfragbar“ wandert mit. Bis dahin ist die lesende CLI mit `--json` die Schnittstelle für Agenten.
- **Zugang zur API: möglichst sicher und zugleich bequem**, etwa mit einem kurzen Code auf beiden Seiten.

## Daraus abgeleitet

- **Lokaler Zugriff:** Der API-Schlüssel wird automatisch aus `config.xml` gelesen. Ein Code brächte hier keinen Schutz, weil jeder Prozess desselben Benutzers die Datei lesen kann.
- **Kurzer Code:** vorgemerkt für das Onboarding zwischen zwei Geräten. Anforderungen: kurzlebig, nur einmal gültig, Bestätigung nur auf einem bereits vertrauten Gerät. Ein kurzer Code darf nicht selbst das Geheimnis sein, das sich durchprobieren lässt; naheliegend ist ein PAKE-Verfahren (z. B. SPAKE2) oder ein Vergleichscode auf beiden Seiten. Noch nicht entschieden.

## Für den MCP-Server (Stufe 2)

- Auf `Snapshot` aus dem Kern aufsetzen; er enthält nur Metadaten.
- Nur stdio, jede Anfrage protokollieren.
- Offen: Dürfen Agenten Dateinamen von Konfliktkopien sehen? Derzeit nein (nur Anzahl, Zeitpunkt, „KeePass betroffen“).

## Auslegungen in Meilenstein 1 (bitte widersprechen, falls falsch)

- Ein offline oder pausiertes Gerät bedeutet „Handlungsbedarf“, wie im Plan. Bei einem Handheld im Standby ist das vermutlich häufig.
- Der Redundanz-Hinweis ist vom Gesundheitsstatus getrennt: Ein Ordner kann „synchron“ und trotzdem „gefährdet“ sein.
- Leere Ordner gelten nicht als gefährdet.

## Noch nicht enthalten

- Versionierung **standardmäßig aktivieren** und frühere Stände **wiederherstellen**: beides sind Änderungen, der Meilenstein ist lesend. Die App zeigt die geltende Versionierung und warnt, wenn sie aus ist.
- Onboarding mit Code, Checkliste und Vorschau.
- Flatpak-Paketliste und Installation.
- Flatpak-Paket der App. Eine Sandbox braucht Zugriff auf `config.xml` und die synchronisierten Ordner.
- Eigene Controller-Steuerung. Die Bedienelemente sind groß genug für Touch angelegt, auf einem Gerät aber nicht erprobt.

## Nicht geprüft

- Bau und Betrieb unter Linux (Omarchy, SteamOS). Entwickelt und getestet wurde unter macOS mit Syncthing 2.1.7.
- Syncthing 1.x.
- Syncthing mit HTTPS-Oberfläche oder Unix-Socket (Socket wird nicht unterstützt).
