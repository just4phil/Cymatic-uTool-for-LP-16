# Songtext in lp16-tool: Übergabe und Anforderungen

Stand: 29.12.2026, geschrieben gegen `main` (Commit 9421372, Version 0.3.0). Status: **auf `feature/songtext` in Arbeit**, Tab, Tippen und Bearbeiten gibt es schon. Für die Bühnenbox siehe `Buehnenbox.md`.
Das Dokument richtet sich an die Entwicklungs-Session, die das baut. Es setzt kein Vorwissen voraus.

## 1. Worum es geht

lp16-tool bekommt einen Tab **„Songtext“**. Dort tippt man die Einsätze der Textzeilen zur Musik mit und sieht den Text danach
mitlaufen, wie auf einem Teleprompter: die gesungene Zeile weiß, die kommenden grau. Dazu eine Vorschau im Vollbild.

**Nutzen:** Wer mit dem LP-16 spielt, hat Musik, Setlist und Text an einem Ort. Texte sind Nutzerdaten, das Programm enthält keine.

**Vorlage:** Es gibt ein funktionierendes Python-Programm mit genau diesem Verhalten, das der Nutzer kennt und mag:
Ordner `teleprompter/` im privaten Repository `just4phil/LED-GIT_on_YULC`, nur noch im Branch `teleprompter` (Commit e987db8, Archiv). Im Folgenden „die Vorlage“. Nur lesen.

| Datei der Vorlage | Inhalt | Übernahme |
|---|---|---|
| `songtext.py` | Dateiformat, Pausen, laufende Zeile | nach Rust übertragen |
| `tippen.py`, Klasse `Tipper` | Logik des Tippens | nach Rust übertragen |
| `anzeige.py` | Bildaufbau, Farben, Umbruch | nach Rust übertragen, neu gezeichnet mit egui |
| `test_prompter.py` | 32 Tests | die Klassen `TextTest` und `TippTest` als Rust-Tests |
| `Teleprompter.html` | Anleitung für den Nutzer | Grundlage für das Handbuch-Kapitel |
| `ton.py`, `ablauf.py`, `prompter.py` | MP3-Wiedergabe, Uhr der LED-Show, Hauptprogramm | entfällt |

### Nicht das Ziel
- Kein Bezug zur LED-Show: keine Parts, keine Songnummern in der Oberfläche.
- Kein automatisches Erkennen der Einsätze, keine Textsuche im Internet, keine mitgelieferten Songtexte.
- Kein Empfang von Funksignalen. Die Bühnenbox (Raspberry Pi) bleibt ein eigenes Programm und liest dieselben Dateien.
- Kein Plugin-System (dazu `Plugin-System.md`, unabhängig hiervon).

### Entscheidungen des Nutzers, die gelten
- Direkt eingebaut, kein Plugin.
- Text **so groß wie möglich**; eine Person liest ihn beim Singen.
- **Weiß ist immer die Zeile, die gerade gesungen wird**, nie die nächste. Am Anfang ist alles grau, erst die erste Leertaste macht die erste Zeile weiß. Eine frühere Fassung machte es anders, dadurch saß jeder Tipp eine Zeile daneben.
- Die Tasten-Legende steht rechts neben dem Text.
- Die Gliederung kommt aus dem Text (Verse, Chorus ...), mit Leerzeile vor jedem Teil.
- Zeilen umbrechen und verschieben darf nie eine Umrechnung nötig machen.
- Akkorde bleiben gespeichert, werden aber noch nicht angezeigt.

## 2. Anforderungen

**Muss** = erste Version. **Soll** = eingeplant, darf folgen. **Kann** = Idee.

### 2.1 Tab und Songauswahl
- **T1 Muss:** Neuer Tab „Songtext“ (englisch „Lyrics“) hinter „Probe“.
- **T2 Muss:** Links die Liste der Songs mit Stand: kein Text, noch nicht getippt, „6 offen“, fertig. Mit Suchfeld. Breite änderbar und gemerkt wie im Tab Probe.
- **T3 Muss:** Ein Klick lädt Song und Text, ohne loszuspielen. Läuft der Song schon im Tab Probe, läuft er weiter.
- **T4 Muss:** Der Songtext-Tab spielt **immer nur diesen einen Song**. Autoplay darf nicht in den nächsten Song laufen (siehe 4.2).
- **T5 Soll:** Umschalten zwischen allen Songs und einer Playlist, damit man eine Setlist der Reihe nach abarbeitet.
- **T6 Soll:** Im Tab Start zeigt ein Song, ob er einen Text hat; im Kontextmenü „Songtext öffnen“.

### 2.2 Betriebsarten
- **B1 Muss:** Drei Arten, umschaltbar über Knöpfe: **Anhören**, **Tippen**, **Bearbeiten**. Enter wechselt zwischen Anhören und Tippen.
- **B2 Muss:** Ein Text ganz ohne Zeiten öffnet im Tippen, sonst im Anhören. Die Musik startet erst auf Tastendruck.
- **B3 Muss:** Sichtbar sind immer Betriebsart, Spielzeit, laufender Teil und die Zahl offener Zeilen.

### 2.3 Tippen
Verhalten wie `Tipper` in der Vorlage. Tasten in Kapitel 3.
- **P1 Muss:** Leertaste: Die nächste Zeile beginnt jetzt und wird weiß.
- **P2 Muss:** Zurückspringen öffnet alle Zeilen ab dort bis zur aktuellen wieder. Weiter hinten liegende Zeiten bleiben.
- **P3 Muss:** Beim Wechsel ins Tippen geht es mit der Zeile hinter der zuletzt begonnenen weiter, auch wenn weiter vorn noch Zeilen offen sind.
- **P4 Muss:** Beim Verlassen des Tippens werden spätere Zeiten offen, die nicht mehr nach der letzten getippten liegen.
- **P5 Muss:** Zeile löschen, Pause setzen, Hinweis schreiben, Leerzeile umschalten.
- **P6 Muss:** Wiederholte Tastendrücke durch Gedrückthalten zählen nicht.
- **P7 Muss:** Eine getippte Zeit weicht höchstens 20 ms von der hörbaren Stelle beim Tastendruck ab.
- **P8 Kann:** Langsamer abspielen zum Tippen schneller Stellen. Nur, wenn der Player das ohne großen Umbau hergibt.
- **P9 Soll:** Rückgängig und Wiederholen (Strg+Z, Strg+Y), mindestens 50 Schritte, über alle Arten hinweg.

### 2.4 Anhören und Vorschau
- **V1 Muss:** Das Bild im Tab ist dasselbe wie im Vollbild, im Seitenverhältnis 16:9 verkleinert, mit derselben Aufteilung der Zeilen.
- **V2 Muss:** „Vorschau im eigenen Fenster“: frei verschiebbar, F11 oder Doppelklick = Vollbild auf dem Monitor, auf dem es liegt; Esc verlässt erst das Vollbild, dann schließt es das Fenster.
- **V3 Muss:** Die Vorschau läuft weiter, wenn man im Hauptfenster den Tab wechselt, und folgt dann dem Song im Player. So ist sie auch in der Probe nutzbar.
- **V4 Muss:** Die Tasten aus Kapitel 3 wirken auch, wenn das Vorschaufenster den Fokus hat.
- **V5 Muss:** Kein Text: Songname und „kein Text vorhanden“. Text ohne jede Zeit: „Text noch nicht getippt“.
- **V6 Soll:** Das Vorschaufenster merkt sich Lage und Vollbild.
- **V7 Kann:** Akkorde anzeigen.

### 2.5 Bearbeiten
- **E1 Muss:** Der Dateiinhalt als mehrzeiliges Textfeld. Umbrechen mit Enter; die zweite Hälfte hat keine Zeit und ist damit offen.
- **E2 Muss:** Fehler werden mit Zeilennummer gezeigt, während man schreibt. Ein Text mit Fehlern lässt sich speichern, verloren geht nichts. Tippen ist gesperrt, bis die Fehler behoben sind.
- **E3 Muss:** Text aus der Zwischenablage oder einer `.txt`-Datei übernehmen. Vorhandener Text wird nur nach Rückfrage ersetzt.
- **E4 Soll:** Beim Einfügen aufräumen: krumme Apostrophe zu geraden, Zeilen nur mit Akkorden entfernen (`ist_gesang` in `songboard_import.py`), `[Verse 1]` allein in einer Zeile wird zur Überschrift.
- **E5 Kann:** Import aus dem Backup der App „Musicians Songboard“ (ZIP mit XML je Song, Regeln in `songboard_import.py`).

### 2.6 Speichern
- **S1 Muss:** Der Text liegt als eigene Datei neben der `.songprj` (siehe 4.4).
- **S2 Muss:** Automatisch speichern, 800 ms nach der letzten Änderung wie beim Song-Mix, außerdem bei Songwechsel, Tabwechsel und Programmende. In der Vorlage geht bei einem Absturz ein ganzer Durchgang verloren, das soll hier nicht passieren.
- **S3 Muss:** Vor der ersten Änderung nach dem Öffnen wird die bisherige Fassung als Sicherung abgelegt.
- **S4 Muss:** Wurde die Datei inzwischen von außen geändert, wird nicht überschrieben, sondern gefragt.
- **S5 Muss:** Umbenennen, Kopieren und Löschen eines Songs nehmen den Text mit.
- **S6 Muss:** Eine neue Version eines Songs (Import eines neuen Datumsordners) übernimmt den Text der neuesten älteren, mit Hinweis „Zeiten prüfen“, weil sich der Ablauf geändert haben kann.
- **S7 Muss:** Das Bandpaket enthält die Texte. Beim Import wird ein vorhandener, abweichender Text nie still ersetzt.

### 2.7 Export für die Bühnenbox
- **X1 Soll:** Je Playlist oder für alle Songs in einen Ordner schreiben, z.B. auf einen USB-Stick. Format in 4.6.

### 2.8 Allgemein
- **A1 Muss:** Alle Texte der Oberfläche in Deutsch und Englisch (`lang/*.lang`).
- **A2 Muss:** Kein Tonaussetzer durch den Tab oder die Vorschau; im Audio-Callback weder Speicher anfordern noch warten.
- **A3 Muss:** Dateiformat, Tipp-Logik und Bildaufbau (welche Zeile in welcher Farbe) sind ohne Fenster und Soundkarte getestet.
- **A4 Muss:** Handbuch, beide READMEs und `lp16-tool.example.toml` werden mitgezogen.
- **A5 Muss:** Keine echten Songtexte im Repository, auch nicht in Tests, Bildschirmfotos oder Commit-Texten. Es ist öffentlich, Songtexte sind geschützt. Tests nehmen erfundene Zeilen.

## 3. Bedienung

| Taste | Tippen | Anhören |
|---|---|---|
| Leertaste | nächste Zeile beginnt jetzt; steht die Musik: abspielen | Abspielen / Pause |
| Enter | fertig, weiter mit Anhören | ab hier neu tippen |
| ← | 5 s zurück, dort neu tippen | 5 s zurück |
| → | - | 5 s vor |
| Bild auf / ab | - | 30 s zurück / vor |
| Pos1 | - | an den Anfang |
| X | nächste graue Zeile löschen | - |
| A | Leerzeile **nach** der weißen Zeile an/aus | ebenso |
| H | Hinweis an die weiße Zeile; die Musik wartet so lange | ebenso |
| E | Gesang endet hier, ab jetzt Pause | ebenso |
| P | Pause / weiter | ebenso |
| Strg+Z / Strg+Y | rückgängig / wiederholen (Soll) | ebenso |
| F11 | Vorschau im Vollbild | ebenso |

- **Unterschied zur Vorlage:** Dort läuft die Musik nach dem Start sofort, und im Anhören macht die Leertaste nichts. Hier ist sie Abspielen/Pause wie im Tab Probe. Beim Tippen startet die erste Leertaste die Musik, erst danach setzt sie Zeilen.
- **Bedeutung von A:** Beginnt danach ein Teil, nimmt A dessen Überschrift weg, noch einmal A holt sie zurück. Sonst schaltet A das `>` der nächsten Zeile um.
- **Bedeutung von E:** fügt nach der weißen Zeile eine Zeile `{}` ein. Läuft schon eine solche Pause, beginnt stattdessen sie jetzt.
- Während des Hinweis-Dialogs gehören alle Tasten dem Eingabefeld: Enter übernimmt, Esc bricht ab, leer entfernt den Hinweis. Klammern `{}[]` werden aus dem Hinweis entfernt.
- Einzelne Buchstaben wirken nicht, solange ein Textfeld den Fokus hat (Bearbeiten, Suche).
- Die Legende rechts zeigt nur die Tasten der aktuellen Betriebsart. Alle Funktionen sind auch als Knopf erreichbar.

## 4. Technik

### 4.1 Zeitbasis: nur eine Regel
**Alle Zeiten zählen ab dem ersten Sample der WAVs**, also genau wie `position_seconds` des Players. Mehr ist nicht nötig.

Die Vorlage rechnet zusätzlich mit einem Startsignal (`vorlauf`) und 50 ms MP3-Versatz (`MP3_VERSATZ_MS`). Beides **nicht übernehmen**: Es betrifft nur die Bühnenbox und das Mittippen zur MP3.
Gemessen an allen 24 Songs mit Text: Die MP3s laufen gegenüber den WAVs einheitlich 51 ms später, die Zeiten in den vorhandenen Textdateien entsprechen also auf rund 1 ms der WAV-Zeit und **gelten unverändert**.

### 4.2 Player
Anschluss über `RehearsalSession` (`src/rehearsal_session.rs`), nie direkt über `audio_out::Command`.

- **Hörbare Position.** `Status::position_frames` zählt berechnete Frames und steht am **Ende** des zuletzt berechneten Blocks. Außerdem fehlt der Zeitpunkt, und `Callback::fill` überspringt die Übergabe, wenn der Mutex gerade belegt ist (`try_lock`). Die Position ist daher um Puffer, Ausgabeverzögerung und Alter des Status falsch.
  Vorschlag: ein neues Feld in `Status`, gesetzt in `Callback::fill`:
  ```
  heard_at: Option<Instant>   // wann die Stelle position_frames zu hören ist
                              // = Beginn des Callbacks + latency + Blocklänge / output_rate
  hörbar(t) = position_seconds - (heard_at - t)      // nur beim Abspielen; sonst position_seconds
  ```
  Begrenzen auf 0 bis Songlänge. `latency` liefert der Callback schon über `set_latency` (`Source for Callback`), bisher nur für MIDI. `Instant` ist kopierbar, es wird also kein Speicher angefordert. Liefert ein Treiber keine Verzögerung, gilt 0; dann bleibt ein fester kleiner Fehler. Bluetooth-Kopfhörer melden ihre Verzögerung oft nicht: ins Handbuch.
- **Zeitpunkt des Tastendrucks.** egui liefert zu Tasten keine Zeit, sie zählen ab dem nächsten Bild. Beim Tippen deshalb mit `request_repaint()` in voller Bildrate zeichnen, nicht mit den üblichen 33 ms, sonst ist P7 nicht zu halten.
- **Tastenwiederholung.** `key_pressed` und `consume_key` melden auch Wiederholungen. Für P6 die Ereignisse selbst lesen: `Event::Key { pressed: true, repeat: false, .. }`.
- **Nur ein Song.** `load_song` und `play_song` laden bei einem Song der Bibliothek die **ganze Songliste** als Warteschlange (`load_single`). Mit Autoplay liefe danach der nächste Song. Es braucht einen Weg, einen einzelnen Song mit eigener Warteschlange zu laden (`QueueEntry::single` gibt es schon). Die Autoplay-Einstellung des Nutzers darf sich dabei nicht ändern.
- **Springen.** `seek_by` addiert schnelle Sprünge über `last_seek` (400 ms). Beim Tippen muss das Öffnen der Zeilen (P2) das **Sprungziel** verwenden, nicht die alte Position aus dem Status.
- **Nach einem Sprung** meldet der Status bis zum nächsten Block noch die alte Stelle. In dieser Zeit keine Zeile setzen.
- **Tasten im Tab Probe** (`gui_rehearsal.rs`, `keys()`) dürfen im Songtext-Tab nicht zusätzlich wirken.
- MIDI läuft beim Tippen wie in der Probe mit. Der Proben-Mix gilt, so kann man sich den Gesang lauter stellen.

### 4.3 Dateiformat
UTF-8, ein BOM beim Lesen erlauben. Gleich wie in der Vorlage, damit die Bühnenbox dieselben Dateien liest.

```
# Kommentar

== Intro ==

== Verse 1 ==
0:28.310 | Erste [Am]Zeile der Strophe
0:31.466 | Zweite Zeile {STOP}
eine Zeile, die noch keine Zeit hat

== Solo ==

== Chorus 1 ==
1:05.028 | Erste Zeile im Re[C]frain
1:11.075 | > Zeile mit zusätzlicher Leerzeile davor
1:22.000 | {Gitarre wechseln}
```

Muster (reguläre Ausdrücke der Vorlage):
```
Überschrift   ^\s*==\s*(.+?)\s*==\s*$
Zeit          ^\s*(\d+):(\d+(?:\.\d+)?)\s*\|\s*(.*)$
falsche Zeit  ^\s*[-\d.,:]+\s*\|
Akkord        \[[^\]]*\]
Hinweis       \{([^}]*)\}
Leerzeile     ^\s*>\s*
```

| Element | Regel |
|---|---|
| Kommentar | erstes sichtbares Zeichen `#`. Beim Speichern erhalten (**die Vorlage verwirft ihn**). |
| Überschrift | Name frei, darf mehrfach vorkommen |
| Zeit | Minuten:Sekunden mit Punkt |
| falsche Zeit | sieht aus wie eine Zeit, passt aber nicht: Fehler melden, Zeile nicht anzeigen |
| Akkord | wird nicht angezeigt, bleibt in der Datei |
| Hinweis hinter Text | farbiger Zusatz; mehrere werden mit Leerzeichen verbunden |
| Zeile nur aus Hinweis | ab hier Pause mit diesem Namen; `{}` = Name automatisch |
| `>` vor dem Text | zusätzliche Leerzeile davor |
| leere Zeile | ohne Bedeutung |

- Schreiben: `m:ss.mmm | Text`, vor jeder Überschrift eine leere Zeile, negative Zeiten werden 0.
- Eine Zeit **vor** der größten bisherigen: Meldung „beginnt früher als die Zeile davor“. Für die Anzeige wird nach Zeit sortiert (stabil).
- **Offene Zeilen** werden gleichmäßig zwischen ihre Nachbarn verteilt: Bei n offenen Zeilen zwischen A und B liegt die k-te bei `A + k * (B - A) / (n + 1)`. Vor der ersten Zeit gilt 0, nach der letzten die Songlänge.
- Eine Überschrift gehört zur nächsten Textzeile. Mehrere Überschriften vor einer Zeile: Die **letzte** ist ihr Teil, die früheren sind leere Teile (Solo, Bridge) und benennen die Pause. Überschriften nach der letzten Zeile bleiben erhalten.
- Wird eine Zeile gelöscht, gehen ihre Überschriften auf die nächste Zeile über.
- Lesen und unverändertes Schreiben ergibt denselben Inhalt, bis auf Leerraum und die Schreibweise der Zeiten.

### 4.4 Ablage
- Datei: `<Name der .songprj>.songtext`, Sicherung `.songtext.bak`, wie `.songinfo` (`src/song_info.rs`). Schreiben über `write_bytes_atomic`.
- Anzupassen: `project_lib.rs` (`copy_song`, `rename_song`, `delete_song`, `copy_info`), `song_info::inherit` und sein Aufruf in `lib.rs`, `bandpack.rs` (schreiben, lesen, Vorschau).
- Beim **Löschen eines Songs** den Text nicht vernichten, darin steckt Handarbeit: Die Datei wandert in einen Unterordner `Deleted Lyrics` der Songs. Beim Anlegen eines gleichnamigen Songs wird sie nicht automatisch zurückgeholt.
- **Bandpaket:** Datei `Songs/<Song>.songtext`. Zu prüfen: Ältere Versionen überlesen unbekannte Dateien laut Kommentar in `bandpack.rs`, dann bleibt das Format bei 2. Bei abweichendem eigenen Text: Standard „eigenen behalten“, Auswahl in der Import-Vorschau.
- Zu prüfen: uTool2 darf sich an den zusätzlichen Dateien nicht stören, ebenso die Funktionen, die den Song-Ordner durchsuchen.

### 4.5 Was auf dem Schirm steht
**Laufende Zeile:** die letzte mit `start <= Position + lyrics_lead_ms` (300 ms). Beim **Tippen** ohne diesen Vorlauf und ohne automatische Pausen: weiß ist die zuletzt getippte Zeile.

**Automatische Pausen** (nur Anzeige, stehen nie in der Datei):
1. Dauer einer gesungenen Zeile schätzen: ms je Zeichen = Median über `(Abstand zur nächsten Zeile) / max(1, Zeichenzahl)`, nur für Abstände unter 10 s, sonst 80 ms. Bei gerader Anzahl gilt der obere der beiden mittleren Werte. Dauer = `Zeichen * Median * 1,2`, begrenzt auf 1,5 bis 8 s.
2. Bleiben danach bis zur nächsten Zeile mindestens `lyrics_pause_s` (6 s), beginnt dort eine Pause.
3. Beginnt die erste Zeile nach 0: Pause „INTRO“ ab 0. Bleibt nach der letzten mehr als 1 s: „ENDE“.
4. Name: leere Teile vor der nächsten Zeile in Großbuchstaben, mit ` / ` verbunden, ohne Wiederholungen („BRIDGE / SOLO“), sonst „PAUSE“. INTRO, ENDE und PAUSE sind übersetzt.
5. Hat der Text keine einzige Zeit, wird nichts angezeigt außer dem Hinweis aus V5.

Die Vorlage nimmt Ersatznamen und eine STOP-Warnung aus der LED-Show. **Das entfällt**, der Nutzer schreibt `{STOP}` selbst. Die Tests der Vorlage, die darauf bauen, entsprechend anpassen.

**Aufbau** (von oben nach unten, H = Höhe, B = Breite des Bilds):

| Element | Maß / Farbe |
|---|---|
| Hintergrund | Schwarz |
| laufende Zeile, immer ganz oben | Weiß (255,255,255) |
| kommende Zeilen, höchstens 12 | Grau (150,150,150) |
| Hinweis hinter der Zeile, auch wenn sie noch grau ist | Orange (255,170,0) |
| laufende Pause | Blau (90,170,255), darunter „noch n Takte“, bei n ≤ 2 orange |
| kommende Pause | dunkles Blau (60,115,170), „SOLO (16 Takte)“ |
| Schrifthöhe | `lyrics_font_percent` = 17 % von H, erlaubt 5 bis 40 |
| Seitenrand | B / 50 |
| Abstand zwischen Zeilen / Leerzeile | 1/4 / 6/10 der Reihenhöhe |
| Leiste unten | 7 % von H, Hintergrund (25,25,25) |
| Leiste links / rechts | „Song - Teil“ grau / „Chorus 1 in 4 Takten“ blau |

- Lange Zeilen werden an Wortgrenzen umbrochen, nie verkleinert. Unten angeschnittene Zeilen sind in Ordnung.
- Beim Wechsel auf die direkt folgende Zeile rutscht der Text in 180 ms hoch, bei Sprüngen wechselt er sofort.
- Eine Leerzeile steht vor jedem Teil, vor `>` und vor Pausen, aber nie ganz oben.
- **Schrift:** Eine gut lesbare fette Schrift mit freier Lizenz (z.B. SIL OFL) einbinden, mit Umlauten, Akzenten und typografischen Zeichen. Die mitgelieferten Schriften von egui sind dafür zu dünn. Lizenz in `THIRD_PARTY_LICENSES.html` aufnehmen.

**Takte:** verbleibende Takte = `aufrunden((Ziel - Position - 1 ms) / Taktlänge)`, nie unter 0. Das Tempo kommt aus der MIDI-Datei. `parse_midi_events` wertet die Tempowechsel schon aus, gibt sie aber nicht heraus: das Tempo-Verzeichnis ergänzen, dazu die Taktart (Meta-Ereignis 0x58), sonst 4/4. Bei Tempowechseln abschnittsweise rechnen; „Abcdefu“ hat zwei Tempi. **Ohne MIDI-Datei** wird in Sekunden gezählt („noch 12 s“).

### 4.6 Export für die Bühnenbox (Soll)
Die Box kennt nur die Songnummer aus dem Startsignal (MIDI-Kanal 10, CC 22). Deshalb je Song eine Textdatei und eine gemeinsame Übersicht:

```json
{ "format": 1, "songs": [
  { "number": 30, "name": "Maniac", "text": "030.txt", "start_ms": 573, "length_ms": 246510,
    "tempo": [ { "ms": 0, "bpm": 157.0, "beats_per_bar": 4 } ] } ] }
```
- `number` und `start_ms`: Wert und Zeitpunkt des ersten CC 22 auf Kanal 10 in der MIDI-Datei. Es gilt: Zeit in der Textdatei = Zeit seit dem Startsignal + `start_ms`.
- Songs ohne CC 22 oder ohne Text werden übersprungen und genannt. Zwei Songs mit derselben Nummer: Fehler anzeigen, nicht raten.
- Das Programm der Box liest dieses Format noch nicht. **Vor dem Bau mit dem Nutzer abstimmen.** Kanal und Controller einstellbar machen, falls andere Nutzer das verwenden sollen.

### 4.7 Einstellungen in `lp16-tool.toml`

| Schlüssel | Standard | Bedeutung |
|---|---|---|
| `lyrics_font_percent` | 17 | Schrifthöhe in Prozent der Bildhöhe |
| `lyrics_lead_ms` | 300 | so viel früher wird eine Zeile weiß |
| `lyrics_pause_s` | 6 | ab so viel Zeit ohne Gesang erscheint eine Pause |

Sie sind im Tab änderbar; Strg+Plus und Strg+Minus gehören schon dem Zoom von egui.

### 4.8 Aufbau im Projekt

| Datei | Aufgabe |
|---|---|
| `src/lyrics.rs` | Dateiformat, verteilte Zeiten, Pausen, laufende Zeile, laufender und nächster Teil |
| `src/lyrics_tap.rs` | Tipp-Logik, Rückgängig |
| `src/lyrics_view.rs` | welche Blöcke in welcher Farbe, Takte, Leiste; ohne egui |
| `src/lyrics_file.rs` | Laden, Speichern, Sicherung, Übernahme |
| `src/gui_lyrics.rs` | Tab, Tasten, Legende, Textfeld |
| `src/gui_lyrics_stage.rs` | Zeichnen des Bühnenbilds, Vorschaufenster |

- `gui_app.rs` hat schon 5.500 Zeilen: dort nur den Tab und die Aufrufe ergänzen.
- Vorschaufenster: `Context::show_viewport_immediate` (egui 0.27). Eine Liste der Monitore bietet egui 0.27 nicht, deshalb zieht der Nutzer das Fenster auf den gewünschten Monitor und drückt F11.
- Die vier `lyrics*`-Module dürfen egui, cpal und midir nicht verwenden, damit sie auch mit `--no-default-features` bauen.

## 5. Übernahme der vorhandenen Texte

**Erledigt am 29.12.2026:** Alle 24 Dateien liegen in der Bibliothek und stimmen mit der Vorlage überein, auch die 35 Zeiten von Maniac. Es gilt nur noch die Fassung in der Bibliothek.

Quelle: `teleprompter\texte\<Ordner>.txt` der Vorlage, 24 Dateien. Ziel: `<Song>.songtext` neben der `.songprj` in der eingestellten Bibliothek. Die Dateien passen unverändert.

- **Maniac** ist getippt: 41 Zeilen, 35 mit Zeit, 6 nach dem Umbrechen noch offen. **Diese Zeiten sind Handarbeit und dürfen nicht verloren gehen.** Die übrigen 23 hatten am 29.12.2026 noch keine Zeiten. Der Nutzer kann inzwischen weitergetippt haben: immer den aktuellen Stand nehmen.
- Nicht übernehmen: Unterordner `alt\` und Dateien `*.bak`.
- Vorhandene `.songtext` nie überschreiben. Vor dem Schreiben die Zuordnung zeigen und bestätigen lassen.
- Einmaliger Vorgang, also kein eigener Menüpunkt: Er lässt sich über E3 von Hand oder mit einem kleinen Skript außerhalb des Repositorys erledigen.
- Danach gilt **nur noch die Fassung in der Bibliothek**. Das muss der Nutzer wissen, sonst pflegt er zwei Stände.

Zuordnung:

| Textdatei | Song in der Bibliothek |
|---|---|
| `Abcdefu_v1.txt` | `ABCDEFU_(2026-05-10_RF)` |
| `AllTheThingsSheSaid_v1.txt` | `ALL-THE-THINGS-SHE-SAID_(2026-10-12_v2)` |
| `Apt_v1.txt` | `APT_(2026-05-10_RF)` |
| `BeMine_v1.txt` | `BEMINE_(2026-05-10_RF)` |
| `BillieJean_v1.txt` | `BILLIEJEAN_(2026-05-10_RF)` |
| `BloodyMary_v1.txt` | `BLOODYMARY_(2026-05-10_RF)` |
| `DancingOnMyOwn_v1.txt` | `DANCINGONMYOWN_(2026-05-10_RF)` |
| `DontStopTheMusic_v1.txt` | `DONTSTOPTHEMUSIC_(2026-05-10_RF)` |
| `EnjoyTheSilence_v1.txt` | `ENJOY-INTRO_(2026-05-10_gekuerzt_RF)` |
| `Firework_v1.txt` | `FIREWORK_kurz_(2026-05-10_RF)` |
| `FridayImInLove_v1.txt` | `FRIDAY-IM-IN-LOVE_(2026-05-10_RF)` |
| `GirlsJustWannaHaveFun_v1.txt` | `GIRLS-JUST-WANNA-HAVE-FUN_(2026-10-17_kuerzer)` |
| `ILoveIt_v1.txt` | `I-LOVE-IT_(2026-05-10_RF)` |
| `IWannaDanceWithSomebody_v1.txt` | `IWANNADANCEWITH_(2026-05-10_RF)` |
| `InTheDark_v1.txt` | `INTHEDARK_(2026-05-10_RF)` |
| `Kids_v1.txt` | `KIDS-128_(2026-05-10_RF)` |
| `Maniac_v1.txt` | `MANIAC_T-1_(2026-05-10_RF)` |
| `NoRoots_v1.txt` | `NOROOTS_(2026-05-10_RF)` |
| `Physical_v1.txt` | `PHYSICAL_(2026-05-10_RF)` |
| `Shivers_v1.txt` | `SHIVERS_(2026-05-10_RF)` |
| `SuchAShame_v1.txt` | `SUCHASHAME_(2026-05-10_RF)` |
| `TakeOnMe_v1.txt` | `TAKEONME-154_(2026-05-10_RF)` |
| `TellItToMyHeart_v1.txt` | `TELLITTOMYHEART_(2026-05-10_RF)` |
| `Titanium_v1.txt` | `TITANIUM_(2026-05-10_RF)` |

**Titanium:** In der LED-Tabelle beginnt Takt 1 erst beim zweiten Takt der Aufnahme (1,905 s später). Für lp16-tool ist das ohne Bedeutung, weil hier nur die WAV-Zeit zählt. Beim Export nach 4.6 kommt `start_ms` aus der MIDI-Datei und ist damit richtig.

## 6. Umsetzung in Schritten

Nach jedem Schritt laufen alle Tests, und lp16-tool ist auslieferbar.

1. **Textlogik ohne Oberfläche:** `lyrics.rs`, `lyrics_tap.rs`, `lyrics_view.rs` mit den übertragenen Tests. Gegenprobe: Die 24 vorhandenen Dateien lesen, schreiben und wieder lesen ergibt dasselbe (lokal, nicht im Repository).
2. **Ablage:** Speichern, Sicherung, Umbenennen, Kopieren, Löschen, neue Version. Danach die Texte übernehmen.
3. **Player:** `heard_at`, einzelner Song ohne Autoplay, Tempo-Verzeichnis.
4. **Tab mit Anhören und Tippen.** **Hier dem Nutzer zeigen**, er tippt einen Song zur Probe.
5. **Bearbeiten, Vorschaufenster, Vollbild.**
6. **Bandpaket, Handbuch, README, Sprachen.** Danach auslieferbar.
7. **Export für die Bühnenbox**, nach Absprache.

## 7. Abnahme

- [ ] Alle bisherigen Tests laufen (288 am 29.12.2026), dazu die übertragenen.
- [ ] `cargo build --no-default-features` baut.
- [ ] Maniac: Alle 35 Zeiten sind nach der Übernahme gleich, auf die Millisekunde.
- [ ] Automatischer Test: Ein Tastendruck zu bekannter Zeit ergibt bei verschiedenen Puffern (64 bis 2048) und Verzögerungen die richtige Stelle, Abweichung höchstens 20 ms.
- [ ] Hörprobe mit WASAPI und ASIO: Einen Song im Takt des Klicks tippen, beim Anhören wechseln die Zeilen gleichmäßig zum Klick.
- [ ] Leertaste gedrückt halten setzt nur eine Zeile.
- [ ] Mit eingeschaltetem Autoplay bis zum Songende tippen: Es startet kein weiterer Song, und die Einstellung ist danach unverändert.
- [ ] Zeile hinten nachtippen, während vorn noch Zeilen offen sind: Es wird die richtige gesetzt.
- [ ] Programm während des Tippens über den Task-Manager beenden: Höchstens die letzte Sekunde fehlt.
- [ ] Song umbenennen, kopieren, löschen, neue Version importieren: Der Text folgt wie in 2.6.
- [ ] Bandpaket an eine zweite Bibliothek: Texte kommen an, ein eigener Text bleibt erhalten.
- [ ] Vorschau im Vollbild auf einem zweiten Monitor mit anderer Skalierung; Umbrüche wie im Tab.
- [ ] Song ohne MIDI-Datei: Countdown in Sekunden, kein Fehler.
- [ ] Ein ganzer Song mit offener Vorschau: `Status::underruns` bleibt gleich.
- [ ] Deutsch und Englisch vollständig; im Repository steht kein echter Songtext.

## 8. Offene Fragen an den Nutzer

Die Vorschläge gelten, wenn er nichts anderes sagt.
1. Dateiendung `.songtext`? *Vorschlag:* ja.
2. Leertaste im Anhören = Abspielen/Pause, anders als bisher? *Vorschlag:* ja, wie im Tab Probe.
3. Gelöschte Songs: Text in „Deleted Lyrics“ aufheben? *Vorschlag:* ja.
4. Export für die Bühnenbox jetzt oder erst mit der Box? *Vorschlag:* erst mit der Box.

## 9. Start der nächsten Session

> Lies `docs/Songtext.md` und die dort genannten Dateien der Vorlage. Prüfe zuerst, ob die Angaben zum Code noch stimmen. Arbeite dann auf einem eigenen Branch die Schritte 1 bis 4 ab und zeig mir den Tab, bevor du weitermachst.
