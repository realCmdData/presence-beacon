# Presence Beacon

[English](README.md) · **Deutsch**

Zeigt deinen Status aus Microsoft Teams und Wildix Collaboration 7 auf einem [Kuando Busylight](https://busylight.com/) an. Presence Beacon ist eine kleine, in Rust geschriebene Windows-App im Infobereich der Taskleiste, die das Licht direkt über USB steuert.

- **Keine Anmeldung.** Keine Azure-App-Registrierung, kein Microsoft Graph, keine Zustimmung durch Admins.
- **Keine Herstellersoftware.** App und SDK von Kuando werden nicht benötigt.
- **Klein.** Eine EXE, kein Fenster, kein Dienst.
- **Deutsch und Englisch.** App und Installer richten sich nach der Windows-Anzeigesprache.

| Teams-Status | Wildix-Status | Standardfarbe |
|---|---|---|
| Verfügbar | Verfügbar | 🟢 Grün |
| Beschäftigt, im Anruf oder in einer Besprechung | Beschäftigt, im Anruf | 🔴 Rot |
| Nicht stören | – | 🔴 Rot |
| Abwesend, Bin gleich zurück | Abwesend | 🟡 Gelb |
| Offline oder Teams ist beendet | Offline oder Collaboration 7 ist beendet | ⚫ Aus |

Laufen beide Apps, gilt der erste zutreffende Status in dieser Reihenfolge: Nicht stören, Beschäftigt, Abwesend, Verfügbar, Offline. Bei einem Wildix-Anruf wird das Licht also rot, auch wenn Teams „Verfügbar“ meldet. Jede der beiden Apps funktioniert auch allein.

## Installation

1. Lade **PresenceBeaconSetup.exe** aus dem [neuesten Release](https://github.com/realCmdData/presence-beacon/releases/latest) herunter.
2. Führe die Datei aus. Installiert wird nur für dein Benutzerkonto, Adminrechte sind nicht nötig.

Die App startet sofort und danach bei jeder Windows-Anmeldung. Der Installer ist nicht signiert, deshalb kann Windows SmartScreen eine Warnung anzeigen.

**Voraussetzungen:** Windows 10 oder 11 (64 Bit), das neue Microsoft Teams oder Wildix Collaboration 7 (Desktop-App mit WIService) und ein Kuando Busylight Alpha oder Omega. Beende andere Programme, die das Licht steuern, sonst überschreiben sie sich gegenseitig.

Deinstallieren kannst du die App unter *Einstellungen → Apps → Installierte Apps*.

## Menü

Das Symbol im Infobereich zeigt die aktuelle Farbe. Ein Klick darauf öffnet das Menü:

| Eintrag | Funktion |
|---|---|
| Status manuell setzen | Zeigt einen festen Status oder schaltet das Licht aus, bis du wieder *Teams und Wildix folgen* wählst oder die App neu startest |
| Farben | Legt die Farbe für jeden Status fest |
| Helligkeit | 10 bis 100 % |
| Teams und Wildix abgleichen | Überträgt einen Statuswechsel aus einer App in die andere, siehe unten. Standardmäßig aus |
| Mit Windows starten | Schaltet den Autostart ein oder aus |
| Updates automatisch installieren | Schaltet automatische Updates ein oder aus |
| Nach Updates suchen | Sucht sofort und installiert eine neuere Version, falls vorhanden |
| Protokoll öffnen | Zeigt Statuswechsel und Update-Ergebnisse (auf Englisch) |
| Beenden | Schaltet das Licht aus und beendet die App |

Einstellungen und Protokoll liegen in `%LOCALAPPDATA%\PresenceBeacon`.

## Teams und Wildix abgleichen

Schalte im Menü *Teams und Wildix abgleichen* ein. Änderst du deinen Status in einer App, wird er wenige Sekunden später auch in der anderen gesetzt. Auch das läuft nur lokal, ohne Anmeldung und ohne Cloud-Dienst.

| Änderung | Ergebnis in der anderen App |
|---|---|
| Wildix: Verfügbar | Teams: Der Status wird zurückgesetzt. Teams zeigt also „Verfügbar“, außer eine Besprechung oder ein unbenutzter PC spricht dagegen |
| Wildix: Beschäftigt oder im Anruf | Teams: Beschäftigt |
| Wildix: Abwesend | Teams: Als abwesend anzeigen |
| Teams: Verfügbar | Wildix: Verfügbar |
| Teams: Beschäftigt, im Anruf oder in einer Besprechung, Nicht stören | Wildix: Beschäftigt |
| Teams: Abwesend, Bin gleich zurück oder PC unbenutzt | Wildix: Abwesend |

- **„Beschäftigt“ in Wildix kann sich auf deine Anrufe auswirken.** Je nach deinen Wildix-Anrufeinstellungen für „Beschäftigt“ klingelt es während einer Teams-Besprechung möglicherweise nicht.
- „Offline“ wird nicht übertragen. Beim Einschalten ändert sich nichts, erst der nächste Statuswechsel wird übertragen.
- Keine der beiden Apps hat dafür einen lokalen Befehl. Presence Beacon bedient deshalb ihre Statusmenüs über die Windows-UI-Automatisierung, die auch Bildschirmleseprogramme nutzen. Das Teams-Menü öffnet sich für etwa eine Sekunde und kann in dieser Zeit den Tastaturfokus übernehmen. Ist Teams in den Infobereich geschlossen, erscheint es für diesen Moment in der Taskleiste.
- Beide Apps müssen laufen. Lässt sich ein Status nicht setzen, zum Beispiel weil gerade ein anderes Menü offen ist, versucht es die App jede Minute erneut, höchstens fünfmal.

## Updates

Die App prüft die Releases dieses Repositorys eine Minute nach dem Start und danach alle 6 Stunden. Eine neuere Version lädt sie über HTTPS herunter, vergleicht den SHA-256-Hash mit dem im Release veröffentlichten Wert, installiert sie im Hintergrund und startet neu. Solange ein Status manuell gesetzt ist, warten automatische Updates.

Der Hash schützt vor beschädigten Downloads. Er schützt nicht vor einem gekaperten GitHub-Konto, weil er aus demselben Release stammt. Wenn du selbst entscheiden möchtest, schalte *Updates automatisch installieren* aus.

Abgesehen von dieser Prüfung baut die App keine Netzwerkverbindungen auf.

## Funktionsweise

**Teams-Status.** Das neue Teams schreibt sein Taskleisten-Symbol in eine lokale Protokolldatei:

```
SetBadge Setting badge: GlyphBadge{"busy"}, overlay: Keine Elemente, Status Beschäftigt
SetBadge Setting badge: NumericBadge{2}, overlay: 2 Elemente, Status Beschäftigt
```

Presence Beacon liest alle 2 Sekunden die neuen Zeilen. Bei ungelesenen Nachrichten bleibt nur der übersetzte Text übrig. Was er bedeutet, lernt die App aus den Zeilen, die zusätzlich ein Symbol nennen. So braucht sie keine Übersetzungstabelle. Getestet wurde sie mit Teams auf Deutsch.

**Wildix-Status.** Collaboration 7 meldet jeden Statuswechsel an das lokale Hilfsprogramm WIService. Das schreibt ihn in `%APPDATA%\Wildix\WIService\wislog.txt`:

```
recv [wss:8] <- 'https://app.wildix.com' (340): {…,"message":"M_HEADSET","msgdata":{"command":"setpresence","presence":{"extra":{…,"device-show":"registered",…},"show":"available",…}},…}
```

`show` ist der Status, und `device-show` steht während eines Anrufs auf `talking`. Wenn es nur klingelt, ändert sich die Farbe nicht.

**Licht.** Die App sendet 64 Byte große HID-Reports mit der Farbe und einem Keepalive von 15 Sekunden. Endet die App aus irgendeinem Grund, schaltet sich das Licht von selbst aus.

**Grenzen.** Beide Protokollformate und die Statusmenüs für den Abgleich sind nicht dokumentiert und können sich mit jedem Update von Teams oder Wildix ändern. Das klassische Teams und Wildix im Browser werden nicht unterstützt. WIService kann ein Busylight über seine Headset-Integration auch selbst erkennen, deshalb können sich beide kurz überschreiben.

## Fehlerbehebung

- **Das Licht bleibt aus:** Bewege den Mauszeiger auf das Symbol im Infobereich. Dort steht, ob ein Licht verbunden ist und welcher Status erkannt wurde.
- **Die Farbe stimmt nicht:** Prüfe, ob unter *Status manuell setzen* der Eintrag *Teams und Wildix folgen* ausgewählt ist, und öffne dann das Protokoll. Weicht es von Teams oder Wildix ab, [erstelle bitte ein Issue](https://github.com/realCmdData/presence-beacon/issues) mit Version und Anzeigesprache der betroffenen App. Hänge keine Protokolle von Teams oder Wildix an, denn sie enthalten persönliche Daten.

## Selbst bauen

Du brauchst [Rust](https://rustup.rs/) mit der MSVC-Toolchain und [Inno Setup 6](https://jrsoftware.org/isinfo.php) (`winget install JRSoftware.InnoSetup`).

```powershell
cargo test                 # Unit-Tests
cargo test -- --ignored    # braucht zusätzlich ein angeschlossenes Licht, Teams und Wildix
.\build.ps1                # erzeugt dist\PresenceBeaconSetup.exe und dist\version.txt
```

### Release veröffentlichen

1. Erhöhe `version` in `Cargo.toml`, führe `.\build.ps1` aus, committe und pushe.
2. Erstelle das Release. Der Tag muss aus `v` und dieser Version bestehen, und beide Dateien müssen angehängt sein:

```powershell
gh release create v1.2.3 dist\PresenceBeaconSetup.exe dist\version.txt --generate-notes
```

Installierte Apps übernehmen es innerhalb von 6 Stunden.

## Danksagung

Das USB-Protokoll basiert auf der Arbeit von [busylight-core](https://github.com/JnyJny/busylight-core).

## Lizenz

[GNU General Public License v3.0](LICENSE) (GPL-3.0-only). Du darfst die App nutzen, verändern und weitergeben. Wenn du eine Version davon verbreitest, musst du den Quellcode unter derselben Lizenz bereitstellen.

Dies ist ein unabhängiges Projekt. Es steht in keiner Verbindung zu Plenom (Kuando), Microsoft oder Wildix und wird von ihnen nicht unterstützt.
