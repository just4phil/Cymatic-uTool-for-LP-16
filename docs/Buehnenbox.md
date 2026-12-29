# Bühnenbox: Übergabe aus dem LED-Projekt

Stand: 29.12.2026, geschrieben gegen `feature/songtext` (Commit 59cac10). Status: **Anforderung, noch kein Code.**
Ergänzt `Songtext.md`: Dort steht der Tab „Songtext“, hier alles, was für die Box auf der Bühne noch fehlt.

## 1. Worum es geht

Eine Bodenbox (Raspberry Pi 2, Monitor, ESP32) zeigt auf der Bühne den Songtext. Sie braucht nur das Startsignal des Songs, danach zählt sie selbst.

```
LP-16 → MIDI (CC 22) → Gitarre → Funk (ESP-NOW) → ESP32 → USB → Raspberry Pi → HDMI → Monitor
```

Der erste Entwurf in Python (pygame) lag im LED-Projekt im Ordner `teleprompter/`. Dort wird er gelöscht. Archiv: privates Repository `just4phil/LED-GIT_on_YULC`, Branch `teleprompter`, Commit e987db8. Anzeigen mit
`git show teleprompter:teleprompter/ablauf.py`.

## 2. Übersicht

| Datei im Archiv | Inhalt | Was damit geschieht |
|---|---|---|
| `songtext.py`, `tippen.py`, `anzeige.py` | Dateiformat, Tippen, Bild | **erledigt**: `lyrics*.rs`, `gui_lyrics*.rs` |
| 24 Songtexte | Texte, Akkorde, Zeiten von Maniac | **erledigt**: `.songtext` in der Bibliothek, am 29.12.2026 verglichen, alle gleich |
| `ablauf.py`, Klasse `Showuhr` | Uhr, die den Funkmeldungen folgt | **übernehmen**, Kapitel 3 |
| `test_prompter.py`, Klasse `UhrTest` | 10 Tests dazu | **übernehmen**, außer Vorspann und LED-Unterteilen |
| `prompter.py` | Hauptprogramm der Box, Handbedienung | **übernehmen**, Kapitel 5 |
| `songtext.py`, `blaettere()` | eine Zeile vor/zurück | **übernehmen**, Kapitel 5 |
| `export_ablauf.py` | Zeitpläne aus den LED-Tabellen | **ersetzen** durch den Export, Kapitel 4 |
| `docs/Teleprompter-Plan.md` | Hardware, Reihenfolge, Risiken | **übernommen**, Kapitel 6 |
| `Teleprompter.html` | Anleitung | Grundlage für das Handbuch-Kapitel „Songtext“, das noch fehlt |
| `songboard_import.py` | Import aus der App „Musicians Songboard“ | **nur bei Bedarf**, Kapitel 7 |
| `ton.py`, Vorspann-Sprünge, Warnung vor LED-Part „STOP“ | | **entfällt** |

**Im LED-Projekt bleibt** die Firmware des Funkempfängers (ESP32). Sie braucht `espNowFrame` und `ledSync.h` von dort. Die Grenze zwischen beiden Projekten ist die USB-Schnittstelle in Kapitel 3.

## 3. Uhr und Signale

### 3.1 Vorschlag für die USB-Schnittstelle
Eine Textzeile je Ereignis, 115200 Baud. Der ESP32 hat Funkwiederholungen schon aussortiert.

| Zeile | Funkmeldung | Bedeutung für die Box |
|---|---|---|
| `SONG 30` | SYNC_SONG | Song 30 beginnt jetzt; `SONG 0` = Pause |
| `PART 7` | SYNC_PART | im laufenden Song beginnt jetzt Part 7 |
| `FORCE 30 7` | SYNC_FORCE | Gitarre ist irgendwo **mitten** in Part 7: anhalten und warten |
| `ENTRY 8` | SYNC_ENTRY | jetzt beginnt Part 8; gilt nur nach `FORCE` |
| `LINK 1` / `LINK 0` | HELLO | Funk da / weg (weg nach 3 s Stille) |
| `UP`, `DOWN`, `HOLD` | - | Fußtaster |

Die übrigen Funkmeldungen (STATE, ASK, REPLY, OTA, BRIGHT) gehen die Box nichts an. **Der ESP32 sendet nie**, auch keine Antwort auf HELLO: Sonst zählt ihn die Gitarre beim Firmware-Update als LED-Gerät mit.

### 3.2 Regeln der Uhr (aus `Showuhr`)
- `Zeit in der Textdatei = Zeit seit SONG + start_ms`. `start_ms` ist der Zeitpunkt von CC 22 in der MIDI-Datei.
- Ein Signal der Gitarre hat immer Vorrang, auch wenn die Box angehalten ist.
- Unbekannte Part-Nummer: nichts ändern. Part in der Pause: nichts tun.
- `FORCE`: am Anfang des Parts stehen bleiben, erst `ENTRY` setzt die Uhr wieder in Gang. Ohne vorheriges `FORCE` wird `ENTRY` ignoriert.
- Songende: zurück in die Pause. Song ohne Text: Titel anzeigen.
- Die Uhr bekommt „jetzt“ immer als Wert übergeben. So läuft ein ganzer Song im Test in einem Augenblick durch. Eine fortlaufende Uhr nehmen (`Instant`), nicht die Uhrzeit.

## 4. Export für die Box

Format wie in `Songtext.md` 4.6 (`songs.json` plus eine Textdatei je Song). Dazu die Prüfung an den 29 MIDI-Dateien der Bibliothek:

- **`start_ms` aus der MIDI-Datei stimmt.** Bei 22 der 24 Songs mit Text ist es auf die Millisekunde der Wert aus der LED-Tabelle. Titanium weicht ab (1905 ms), weil Takt 1 dort anders gezählt ist.
- **Firework:** MIDI-Datei 433 ms, LED-Tabelle 484 ms. Es gilt die MIDI-Datei. Ursache nicht geklärt.
- **Die Regel „erstes CC 22“ reicht nicht.** `KIDS_INTRO` sendet drei: 0 bei 119 ms, 20 bei 47578 ms, 0 bei 258754 ms. Also den ersten Wert **ungleich 0** nehmen.
- **Nummern sind nicht eindeutig.** `KIDS_INTRO` und `KIDS-128` senden beide die 20, zu verschiedenen Zeiten der Aufnahme. Die Box kann sie am Signal nicht unterscheiden. Vorschlag: `KIDS_INTRO` bekommt im LED-Projekt eine eigene Nummer.
- **Partsprünge:** In keiner dieser MIDI-Dateien steht ein CC 23. Wo ein Part beginnt, weiß nur das LED-Projekt. Ohne diese Angabe kann die Box `PART`, `FORCE` und `ENTRY` nicht folgen, nur dem Songstart.

Für Partsprünge ein optionales Feld je Song, Zeiten in der Zeitbasis der Textdatei:
```json
"parts": [ { "number": 7, "ms": 65028 } ]
```
Quelle: Das LED-Projekt schreibt je Song eine MIDI-Datei mit CC 23 auf jedem Part (`songs/<Song>/<Song>.mid`). Ihre Zeitbasis vor der Übernahme an einem Song prüfen.

### Songs mit Vorspann
In der LED-Show springt der Vorspann am Ende ohne neues Funksignal in den Hauptsong. Das muss die Box **nicht** nachbauen: Die Aufnahmen der Intros enthalten den ganzen Song, sind eigene Songs der Bibliothek und haben eine eigene Nummer. Sie brauchen nur einen **eigenen Songtext, der bisher fehlt**.

Die Zeiten lassen sich aus dem Hauptsong verschieben. Aus den LED-Zeitplänen berechnet, noch nicht mit Ton geprüft:

| Vorspann | Hauptsong | Verschiebung | Zeilen des Hauptsongs gelten ab |
|---|---|---|---|
| 1 `PHYSICAL-INTRO` | 2 | + 19,578 s | 56,3 s |
| 80 `I-LOVE-IT__INTRO` | 9 | + 54,000 s | 30,0 s |
| 81 `INTRO-DANCING` | 8 | + 11,804 s | 61,0 s |
| 82 Intro von `ALL-THE-THINGS-SHE-SAID` | 31 | + 61,395 s | 14,0 s |
| `KIDS_INTRO` | 20 | nicht berechnet: Die Aufnahme ist kürzer als Vorlauf plus Hauptsong | |

Nützlich dafür: im Tab eine Funktion „Text aus anderem Song übernehmen, Zeiten um x verschieben“ (Soll).

## 5. Programm der Box

- **Gleiche Logik wie im Tab:** `lyrics.rs` und `lyrics_view.rs` brauchen weder egui noch cpal. Die Box kann sie direkt verwenden, dann sieht ihr Bild aus wie die Vorschau, und das Dateiformat wird nur einmal gepflegt.
- **Offen ist das Zeichnen auf dem Pi 2.** Ob egui dort flüssig läuft, ist nicht geprüft. Zuerst einen kleinen Versuch machen. Ersatz: das Python-Programm aus dem Archiv, das dann die neuen Exportdateien lesen lernt.
- Alle Texte beim Start laden, damit beim Songstart nichts wartet. Fehler in einer Datei melden, den Rest trotzdem zeigen.
- **Fußtaster:** kurz = eine Zeile vor/zurück, lang = anhalten/weiter. Vor/zurück stellt die Uhr so, dass die Zielzeile gerade beginnt (`blaettere()`).
- **Tastatur zum Testen ohne Funk:** Ziffern + Enter = Song starten, Leertaste = anhalten, Pfeile = Zeile.
- In der Pause: „Bereit“ und der Funkstatus.

## 6. Hardware

- **Raspberry Pi 2:** Raspberry Pi OS Lite, Start direkt ins Vollbild, Dateisystem schreibgeschützt, damit hartes Ausschalten nicht schadet. Texte per USB-Stick oder Netzwerkkabel.
- **Monitor:** 15,6 Zoll, Full HD, matt, möglichst hell. Er muss nach Stromausfall von selbst wieder angehen: vor dem Kauf prüfen.
- **Gehäuse:** Multiplex-Keil mit 30 bis 40° Neigung, entspiegelte Scheibe, Lüftung, Gummifüße. Fertige Netzteile, keine offene 230-V-Verdrahtung. ESP32-Antenne nicht hinter Metall. Vorher ein Pappmodell: Lesbarkeit aus 2 m im Stehen.
- **Monitor und Holz erst kaufen, wenn der Funk im Proberaum funktioniert.**

Bekannte Grenzen: Stoppt der LP-16 mitten im Song, läuft der Text weiter, bis jemand den Fußtaster drückt. Startet die Box mitten im Song neu, kennt sie die Stelle erst beim nächsten Signal.

## 7. Nur bei Bedarf

**Songboard-Import** (`Songtext.md` E5): Die 24 Songs sind schon da. Lohnt sich nur für neue Songs. Die Regeln stehen in `songboard_import.py`: Zeilen nur aus Akkorden weglassen, krumme Apostrophe ersetzen, Teilnamen vereinheitlichen, Teile ohne Gesang als Überschrift behalten.

## 8. Reihenfolge

1. `feature/songtext` abschließen: Handbuch, READMEs, Bandpaket (`Songtext.md`, Schritt 6).
2. Texte tippen: Nur Maniac hat Zeiten, dort sind 6 Zeilen offen. 23 Songs und die Intros fehlen.
3. Export nach Kapitel 4, mit Tests an erfundenen Songs.
4. Uhr nach Kapitel 3 in Rust, mit den Tests aus `UhrTest`.
5. ESP32-Empfänger im LED-Projekt. **Test im Proberaum** mit Gitarre und LP-16, Anzeige noch am PC: Songstart, Partsprung, Abgleich, Not-Stopp, Intro.
6. Raspberry Pi: Zeichnen erproben, Startzeit messen, 10-mal hart ausschalten, 3 Stunden Dauerlauf.
7. Gehäuse.

## 9. Offene Fragen an den Nutzer

1. Soll die Box Partsprüngen folgen? *Vorschlag:* erst nur dem Songstart, Partsprünge danach.
2. Box-Programm in Rust oder das alte in Python? *Vorschlag:* Rust, wenn der Versuch auf dem Pi 2 gelingt.
3. Eigene LED-Songnummer für `KIDS_INTRO`? *Vorschlag:* ja.
