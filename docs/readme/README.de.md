<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../../marka/solis-logo-koyu.svg">
  <img src="../../marka/solis-logo-acik.svg" alt="Solis" width="340">
</picture>

<h3>Die Windows-11-Taskleiste, ganz nach deinen Vorstellungen.</h3>

<p>Wähle deine Widgets, zieh sie an ihren Platz und such dir ein Design aus. Beim Schließen ist die Windows-Taskleiste sofort wieder da.</p>

<p>
<a href="https://github.com/UmutCanYT2009/solis/releases/latest"><img src="https://img.shields.io/github/v/release/UmutCanYT2009/solis?style=flat-square&color=F95F41&label=solis" alt="Release"></a>
<img src="https://img.shields.io/badge/Windows-11-4A201E?style=flat-square" alt="Windows 11">
<img src="https://img.shields.io/badge/Rust-2024-4A201E?style=flat-square" alt="Rust">
<a href="../../LICENSE"><img src="https://img.shields.io/badge/GPL-3.0-F95F41?style=flat-square" alt="GPL-3.0"></a>
</p>

<h3><a href="https://github.com/UmutCanYT2009/solis/releases/latest">⬇ Für Windows herunterladen</a></h3>

<sub><a href="../../README.md">English</a> · <a href="README.tr.md">Türkçe</a> · <b>Deutsch</b> · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a> · <a href="README.pt.md">Português</a> · <a href="README.ru.md">Русский</a> · <a href="README.ar.md">العربية</a> · <a href="README.fa.md">فارسی</a> · <a href="README.zh.md">中文</a></sub>

<br><br>

<img src="../../docs/img/solis-en.png" alt="Solis-Leiste, Inselbereich und Schnelleinstellungen" width="100%">

</div>

## Warum Solis

<table>
<tr>
<td width="50%" valign="top"><b>🧩 Deine Anordnung</b><br>Über 100 Widgets: Uhr, Wetter, Kalender, Aufgaben, System, Märkte, Nachrichten, Notizen und mehr. Auf die Leiste ziehen, zum Entfernen herunterziehen.</td>
<td width="50%" valign="top"><b>🏝️ Die Insel</b><br>Uhr, Musik und Timer in der Mitte der Leiste. Beim Darüberfahren öffnet sich ein Bereich, in dem Sonne oder Mond durch deinen Tag wandern.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>🔎 Alles finden</b><br>Apps, Dateien, Windows-Einstellungen, Rechnungen und Währungen in einem Feld. Auf Wunsch per Win-Taste.</td>
<td width="50%" valign="top"><b>🎛️ Schnelleinstellungen</b><br>Ton, Netzwerk, Bluetooth, Helligkeit, Energiemodus und App-Lautstärken.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>📋 Zwischenablageverlauf</b><br>Text, Bilder und Dateien mit Win+V. Nur im Arbeitsspeicher; Angeheftetes wird verschlüsselt gespeichert.</td>
<td width="50%" valign="top"><b>🪟 Fensterwerkzeuge</b><br>Live-Vorschau, gespeicherte Layouts, Fensterwechsler und eigene Leisten für Arbeit, Spiele oder Schule.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>🎨 Dein Aussehen</b><br>18 Designs mit Glas, Akzentfarben, Ecken und ein klassischer Stil in voller Breite. Unten, oben, links oder rechts, auf jedem Bildschirm.</td>
<td width="50%" valign="top"><b>🌍 10 Sprachen</b><br>Die App folgt der Windows-Sprache, oder du wählst selbst.</td>
</tr>
</table>

<img src="../../docs/img/duzen-en.png" alt="Dein Aussehen" width="100%">

## Installation

1. Lade **solis.exe** aus der [neuesten Version](https://github.com/UmutCanYT2009/solis/releases/latest) herunter.
2. Starte die Datei und wähle, was Solis übernehmen soll. Startet es mit dem Computer, kopiert es sich nach `%USERPROFILE%\.solis\bin`.
3. Rechtsklick auf die Leiste, dann **Leiste bearbeiten**.

> [!NOTE]
> Die Datei ist noch nicht signiert, daher zeigt Windows beim ersten Start eventuell eine blaue SmartScreen-Warnung. Wenn du sie von dieser Seite hast, wähle **Weitere Informationen > Trotzdem ausführen**, oder baue sie selbst.

Für Windows 11 (64 Bit). Zum Entfernen unter Bearbeiten > Verhalten **Mit dem Computer starten** ausschalten, Solis über das Rechtsklickmenü beenden und den Ordner `.solis` löschen.

## Datenschutz

Solis hat keinen Server, kein Konto und keine Telemetrie und sammelt nichts. Widgets sprechen direkt mit ihrer Quelle, und nur wenn du sie benutzt:

| Widget | Verbindet mit | Gesendet wird |
| --- | --- | --- |
| Wetter | open-meteo.com | die eingegebene Stadt und ihre Koordinaten |
| Nachrichten | rss.dw.com, trthaber.com | nichts über dich |
| Kurse | Yahoo Finance | das angezeigte Symbol |
| Latenz | 1.1.1.1 | ein Ping |
| Updates | github.com | nur beim Klick auf Prüfen |

## Selbst bauen

Du brauchst [Rust](https://rustup.rs) und [w64devkit](https://github.com/skeeto/w64devkit/releases) (dessen Ordner `bin` in den PATH aufnehmen). `rust-toolchain.toml` wählt die richtige Version.

```powershell
# once, after installing w64devkit
Get-ChildItem "$(Split-Path (Split-Path (Get-Command gcc).Source))\lib\gcc\*\*\libgcc.a" | Copy-Item -Destination { "$($_.DirectoryName)\libgcc_eh.a" }

git clone https://github.com/UmutCanYT2009/solis.git
cd solis
cargo test
cargo build --release
```

Das Ergebnis ist `target\release\solis.exe`. Die Einstellungen liegen als Textdateien in `%USERPROFILE%\.solis`.

## Mitmachen

Fehlerberichte, Ideen und Korrekturen an Übersetzungen sind in den [Issues](https://github.com/UmutCanYT2009/solis/issues) willkommen. Jede Sprache ist eine Datei: `lang/<Code>/LC_MESSAGES/solis.po`.

## Lizenz

Solis ist freie Software unter der [GNU GPL v3.0](../../LICENSE). Du darfst es nutzen, untersuchen, ändern und weitergeben; verbreitete Versionen müssen unter derselben Lizenz offen bleiben. Hinweise zu den Bibliotheken stehen in [THIRD-PARTY.txt](../../THIRD-PARTY.txt).

Die Oberfläche wurde mit [Slint](https://slint.dev) erstellt.
