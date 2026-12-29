# Plugin-System für lp16-tool: Übergabe und Anforderungen

Stand: 29.12.2026, geschrieben gegen `main` (Commit 9421372, Version 0.3.0). Status: **Anforderung, noch kein Code.**
Dieses Dokument richtet sich an die Entwicklungs-Session, die das System baut. Es setzt kein Vorwissen voraus.

## 1. Ziel

lp16-tool soll sich durch Plugins erweitern lassen, **ohne dass sein eigener Code dafür geändert wird**. Vorbild sind
VST-Plugins: eine DLL in einem Ordner, geladen vom Programm, mit eigener Oberfläche.

- Der Autor kann neue Ideen als Plugin umsetzen, statt lp16-tool jedes Mal zu erweitern.
- Andere Nutzer verwenden lp16-tool ohne diese Plugins und können eigene schreiben.
- Plugins werden über ein **Menü** aufgerufen.

Denkbare Plugins: Songtexte zur Musik mittippen, Lichtshow-Simulator, Notizen je Song, Setlist-Statistik, Fernsteuerung.

**Nicht das Ziel:** Audioeffekte (VST) laden, Plugins im Audiopfad, ein Plugin-Marktplatz, automatische Updates von Plugins,
Plugins für die Kommandozeile.

## 2. Entscheidungen

Vom Nutzer festgelegt:

| Nr. | Entscheidung |
|---|---|
| E1 | Echte Plugins als DLL im Prozess, wie bei VST. Eigene Programme mit lokaler Verbindung wurden besprochen und verworfen. |
| E2 | Aufruf über einen Menüpunkt. |
| E3 | lp16-tool bleibt ohne Plugins vollständig benutzbar und enthält nichts, was nur eine einzelne Band braucht. |
| E4 | Ob vorhandene eigene Werkzeuge zu Plugins werden, entscheidet er später. Das System darf davon nicht abhängen. |

Vorschläge dieses Dokuments, bei gutem Grund änderbar:

| Nr. | Vorschlag | Grund |
|---|---|---|
| V1 | Reine **C-Schnittstelle**, nach dem Vorbild von [CLAP](https://github.com/free-audio/clap) | Rust hat keine stabile Binärschnittstelle. Über C passen Plugins aus C, C++ und Rust, gleich mit welchem Compiler gebaut. |
| V2 | Das Plugin zeichnet seine Oberfläche selbst in ein **Fenster, das lp16-tool ihm gibt** | So macht es VST. egui-Objekte dürfen nie über die Grenze, sonst müssten beide Seiten dieselbe egui-Version haben. |
| V3 | Fähigkeiten in **benannten Erweiterungen** (`lp16.transport/1`) | Neues kommt dazu, ohne alte Plugins zu brechen. |
| V4 | Beschreibungsdatei neben der DLL | Menü und Verwaltung funktionieren, ohne fremden Code auszuführen. |
| V5 | Eine DLL wird erst beim ersten Aufruf geladen | Schneller Start, und ein defektes Plugin stört nur, wer es benutzt. |

CLAP selbst zu verwenden passt nicht: Es ist für Klangerzeugung gemacht, und Bibliothek, Playlists und Songwechsel kommen darin nicht vor.

## 3. Ausgangslage im Code

| Thema | Stelle | Bedeutung für Plugins |
|---|---|---|
| Fenster | `src/gui_app.rs`, `run_gui()`; eframe/egui 0.27 mit OpenGL | Eine Menüleiste gibt es nicht, nur `tab_bar()`. |
| Hauptschleife | `impl eframe::App for Lp16App`, `update()` | Läuft nur, wenn neu gezeichnet wird: beim Abspielen alle 33 ms, sonst bei Eingaben. **Als Taktgeber für Plugins ungeeignet**, vor allem bei minimiertem Fenster (zu prüfen). |
| Player | `src/rehearsal_session.rs`, `RehearsalSession` | Der richtige Ansatzpunkt für Steuerbefehle. Sie öffnet Gerät und MIDI, wechselt die Abtastrate und merkt sich Sprünge. Plugins dürfen **nicht** direkt `audio_out::Command` senden. |
| Zustand | `src/rehearsal.rs`, `Status`, `PlayState` | Song, Position, Länge, Warteschlange, MIDI. |
| Position | `Status::position_frames` | Zählt die **berechneten**, nicht die hörbaren Frames. Der Ton kommt um die Ausgabeverzögerung später. Die Verzögerung kennt nur der Audio-Callback (`set_latency` in `src/audio_out.rs`), sie steht nicht in `Status`. |
| Songs | `SongProject`, `PlaylistSong` in `src/lib.rs` | Ein Song hat **keine dauerhafte Kennung**. Es gibt nur Pfad und Name der `.songprj`, beides ändert sich beim Umbenennen. |
| Zusatzdaten je Song | `src/song_info.rs` (`.songinfo`) | Vorbild für Dateien neben dem Song, einschließlich Übernahme in neue Versionen. |
| Einstellungen | `load_config` / `save_config` in `src/lib.rs`, `config_path()` in `src/main.rs` | Einfaches `schluessel = wert`. |
| Sprache | `lang/*.lang`, `tr!`, Rückfall auf Englisch | Alle neuen Texte in beide Dateien. |
| Tests | 288 Tests; `memory::MemoryDevice` ersetzt die Soundkarte | Die Plugin-Logik soll ebenso ohne Fenster und Gerät testbar sein. |
| Auslieferung | Skript für das Release-ZIP | Muss Header, Beispiel und Anleitung mitnehmen. |

## 4. Anforderungen

**Muss** = Teil der ersten Version. **Soll** = eingeplant, darf folgen. **Kann** = Idee.

### 4.1 Finden und Verwalten
- **F1 Muss:** Jedes Plugin ist ein Unterordner von `plugins/`. Gesucht wird neben der `lp16-tool.toml` und neben der exe. Ein zusätzlicher Ordner ist einstellbar.
- **F2 Muss:** Der Ordner enthält eine `plugin.toml` und die DLL. Beim Suchen wird **kein Code ausgeführt**.
- **F3 Muss:** Ein neu gefundenes Plugin ist ausgeschaltet. Der Nutzer schaltet es bewusst ein, mit dem Hinweis, dass ein Plugin alles darf, was lp16-tool darf.
- **F4 Muss:** Die Verwaltung (im Tab Einstellungen) zeigt Name, Version, Autor, Zustand und bei Fehlern den Grund in verständlichen Worten. Dort: ein/aus, neu suchen, Ordner öffnen.
- **F5 Muss:** Zwei Plugins mit derselben `id`: Das erste gilt, das zweite wird mit Grund angezeigt.
- **F6 Muss:** Start mit `--no-plugins` lädt und zeigt keine Plugins.
- **F7 Kann:** Installation, indem man ein ZIP auf die Verwaltung zieht.

```toml
# plugin.toml - gleiches Format wie lp16-tool.toml: schluessel = wert, eine Zeile je Eintrag
id = "org.example.hello"
name = "Hello"
version = "1.0.0"
author = "Example"
description = "Shows song and position"
description.de = "Zeigt Song und Position"
library = "hello.dll"
api = 1
# Menüpunkte: menu.<kommando> = Text, menu.<kommando>.<sprache> = Übersetzung
menu.open = "Show position"
menu.open.de = "Position zeigen"
```

### 4.2 Menü
- **M1 Muss:** Rechts neben den Tabs steht **„Plugins ▾“**. Je eingeschaltetem Plugin ein Eintrag; bei mehreren Kommandos ein Untermenü.
- **M2 Muss:** Die Einträge kommen aus der `plugin.toml`, in der Sprache der Oberfläche, sonst in der Fassung ohne Sprachkürzel.
- **M3 Muss:** Ein Klick lädt das Plugin bei Bedarf und übergibt ihm das Kommando. Ist sein Fenster schon offen, kommt es nach vorn.
- **M4 Muss:** Darunter immer „Plugins verwalten …“.
- **M5 Soll:** Ein Plugin kann Einträge zur Laufzeit sperren oder mit Haken versehen.
- **M6 Kann:** Einträge im Kontextmenü von Songs und Playlists.

### 4.3 Fenster
- **W1 Muss:** lp16-tool erzeugt ein eigenes Fenster (Titel = Plugin-Name) und übergibt dem Plugin dessen Handle (`HWND`). Das Plugin legt darin sein Kindfenster an.
- **W2 Muss:** Das Fenster liegt über dem Hauptfenster, ist verschiebbar und, wenn das Plugin es erlaubt, in der Größe änderbar. Größe und Lage werden gemerkt. Liegt die gemerkte Stelle auf keinem angeschlossenen Monitor, öffnet es auf dem Hauptmonitor.
- **W3 Muss:** Tasten, die im Plugin-Fenster gedrückt werden, erreichen nur das Plugin, auch Leertaste, Pfeile, Enter und Esc.
- **W4 Muss:** Windows-Skalierung (100 bis 200 %) und Monitore mit verschiedener Skalierung funktionieren.
- **W5 Muss:** Beim Schließen darf das Plugin widersprechen, z.B. wegen ungespeicherter Daten. Das gilt auch beim Beenden von lp16-tool.
- **W6 Muss:** Ein Plugin darf ganz ohne Fenster arbeiten.
- **W7 Soll:** Vollbild auf einem wählbaren Monitor.
- **W8 Kann:** Anzeige als Tab im Hauptfenster. Die Schnittstelle verhindert das nicht: Das Plugin sieht nur ein Eltern-Fenster.

### 4.4 Was ein Plugin von lp16-tool bekommt
- **A1 Muss, Player lesen:** Zustand, Song, Länge, Position mit Zeitstempel und Ausgabeverzögerung. Das Plugin soll die **hörbare** Position berechnen können: Fehler höchstens 10 ms gegenüber dem, was lp16-tool selbst zur MIDI-Ausgabe verwendet.
- **A2 Muss, Player steuern:** Play, Pause, Stop, Springen, voriger und nächster Song, Song über seine `.songprj` laden. Mit denselben Folgen wie ein Klick in der Oberfläche.
- **A3 Muss, Ereignisse:** Songwechsel, Zustandswechsel, Sprung, Warteschlange geändert, Bibliothek geändert, Song umbenannt oder gelöscht, Sprache geändert.
- **A4 Muss, Bibliothek lesen:** Songs mit Spuren, WAV- und MIDI-Pfaden, Drucktitel; Playlists mit Reihenfolge; Bibliotheksordner. Als JSON, damit Felder dazukommen können.
- **A5 Muss, Speichern:** je Plugin ein eigener Ordner für Einstellungen und ein Ablageort **je Song**. lp16-tool zieht die Song-Daten beim Umbenennen, Kopieren und Löschen mit; das Plugin muss davon nichts wissen.
- **A6 Muss, Kleines:** Protokollzeile schreiben, kurze Meldung zeigen, Sprache und Farben der Oberfläche abfragen, Rückruf anfordern, Zeitgeber.
- **A7 Soll:** MIDI-Ereignisse des Songs mit Zeiten lesen; MIDI-Nachrichten über die eingestellten Ausgänge senden.
- **A8 Soll:** Song-Daten eines Plugins wandern auf Wunsch ins Bandpaket mit. Unbekannte Plugin-Daten bleiben beim Import erhalten.
- **A9 Kann:** Songs und Playlists ändern. Bewusst nicht in Version 1: Plugins sollen die Bibliothek nicht beschädigen können.

### 4.5 Robustheit
- **R1 Muss:** Plugins haben keinen Zugriff auf den Audio-Callback und den Lese-Thread. Ein langsames oder hängendes Plugin darf **keine Tonaussetzer** verursachen.
- **R2 Muss:** Vor jedem Laden merkt sich lp16-tool das Plugin in einer Datei und löscht den Vermerk, sobald es läuft. Steht er beim nächsten Start noch da, bleibt das Plugin ausgeschaltet, mit Erklärung.
- **R3 Muss:** Fehlt eine Funktion, ist die Version zu neu oder schlägt das Laden fehl, gibt es eine Meldung und keinen Absturz.
- **R4 Muss:** Ungespeicherte Änderungen (Song-Mix, Proben-Mix) werden gesichert, bevor ein Plugin geladen wird.
- **R5 Muss:** Ausgeschaltete Plugins kosten nichts: kein Laden, kein Zeitgeber, keine Ereignisse.
- **R6 Muss:** Falsche Werte vom Plugin (Null-Zeiger, NaN, unbekannte Pfade, ungültiges UTF-8) werden geprüft und abgelehnt.
- **R7 Soll:** Dauert ein Aufruf länger als 250 ms, steht das mit Plugin-Namen im Protokoll.

**Ehrliche Grenze:** Ein Absturz im Plugin (z.B. Zugriffsfehler) beendet auch lp16-tool. `catch_unwind` fängt das nicht ab. Das ist der Preis von E1 und
gehört in die Anleitung, ebenso der Rat, beim Konzert nur erprobte Plugins einzuschalten.

### 4.6 Verträglichkeit
- **K1 Muss:** Ein für `api = 1` gebautes Plugin läuft in allen späteren Versionen mit `api = 1`, ohne neu gebaut zu werden.
- **K2 Muss:** Structs wachsen nur am Ende und tragen ihre Größe. Veröffentlichte Erweiterungen ändern sich nie; statt dessen kommt `/2` dazu.
- **K3 Muss:** Windows x64. Kein Windows-Typ in der Schnittstelle, außer dem Fenster-Handle als `void *`, damit andere Systeme möglich bleiben.
- **K4 Muss:** Ein Bau ohne Plugins bleibt möglich (Cargo-Feature `plugins`, in `gui` enthalten).

## 5. Entwurf der Schnittstelle

Datei `sdk/lp16_plugin.h`. **Entwurf:** Er übersetzt fehlerfrei als C und C++, wurde aber noch nicht mit einem echten Plugin erprobt.
Vor der ersten Veröffentlichung darf sich alles ändern, danach gilt K2.

```c
/* lp16_plugin.h - plugin interface of lp16-tool, API 1 (DRAFT) */
#ifndef LP16_PLUGIN_H
#define LP16_PLUGIN_H
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

#define LP16_API 1u
#if defined(_WIN32)
#define LP16_EXPORT __declspec(dllexport)
#else
#define LP16_EXPORT __attribute__((visibility("default")))
#endif

/* Rules
 * - Strings are UTF-8, zero-terminated. A pointer passed to a function is
 *   valid only during the call: copy what you keep.
 * - Every call in both directions happens on ONE thread, the plugin thread,
 *   unless a function is marked [any thread]. It has a message loop.
 * - Never block: return within a few milliseconds.
 * - No C++ exception and no Rust panic may cross this interface.
 * - Functions that fill a buffer return the size needed including the
 *   terminating zero, or a negative lp16_result. Too small a buffer is left
 *   empty: call again with a larger one.
 */
typedef int32_t lp16_result;
#define LP16_OK 0
#define LP16_ERROR (-1)
#define LP16_INVALID (-2)       /* bad argument */
#define LP16_NOT_AVAILABLE (-3) /* e.g. no song loaded */

typedef struct lp16_host lp16_host;
typedef struct lp16_plugin lp16_plugin;

/* ---- events: host -> plugin ---- */
#define LP16_EVENT_SONG_CHANGED 1u    /* text = path of the .songprj, "" = none */
#define LP16_EVENT_STATE_CHANGED 2u   /* value = LP16_STATE_... */
#define LP16_EVENT_SEEK 3u            /* the position jumped */
#define LP16_EVENT_QUEUE_CHANGED 4u
#define LP16_EVENT_LIBRARY_CHANGED 5u
#define LP16_EVENT_SONG_RENAMED 6u    /* text = old path, text2 = new path */
#define LP16_EVENT_SONG_DELETED 7u    /* text = path */
#define LP16_EVENT_LANGUAGE_CHANGED 8u /* text = "en", "de" ... */
/* A plugin ignores types it does not know. */
typedef struct lp16_event {
    uint32_t struct_size;
    uint32_t type;
    int64_t value;
    const char *text;  /* never NULL */
    const char *text2; /* never NULL */
} lp16_event;

/* ---- the plugin ---- */
struct lp16_plugin {
    uint32_t struct_size;
    uint32_t reserved;
    void *data; /* belongs to the plugin */
    /* a menu item was chosen; command = "open" for menu.open */
    void (*command)(lp16_plugin *self, const char *command);
    void (*event)(lp16_plugin *self, const lp16_event *event);
    /* after host->request_callback */
    void (*callback)(lp16_plugin *self);
    /* extensions the plugin offers (lp16.window/1), NULL = not offered */
    const void *(*get_extension)(lp16_plugin *self, const char *id);
    /* last call; the window is gone already. Stop all own threads here. */
    void (*destroy)(lp16_plugin *self);
};

/* ---- the host ---- */
struct lp16_host {
    uint32_t struct_size;
    uint32_t api; /* LP16_API of the host */
    void *data;   /* belongs to the host */
    const char *version; /* of lp16-tool, "0.4.0" */
    const void *(*get_extension)(const lp16_host *host, const char *id);
    /* [any thread] ask for plugin->callback on the plugin thread */
    void (*request_callback)(const lp16_host *host);
    /* [any thread] level: 0 = info, 1 = warning, 2 = error */
    void (*log)(const lp16_host *host, int32_t level, const char *text);
};

/* The only exported function. Returns NULL if the plugin cannot run. */
typedef lp16_plugin *(*lp16_create_fn)(const lp16_host *host);
LP16_EXPORT lp16_plugin *lp16_plugin_create(const lp16_host *host);

/* ---- plugin extension: window ---- */
#define LP16_EXT_WINDOW "lp16.window/1"
typedef struct lp16_window {
    uint32_t struct_size;
    int32_t resizable;
    /* preferred size in pixels at 100 % scaling */
    void (*get_size)(lp16_plugin *self, uint32_t *width, uint32_t *height);
    /* create a child window in parent (Windows: HWND); scale 1.0 = 100 % */
    lp16_result (*open)(lp16_plugin *self, void *parent, double scale);
    /* the client area changed, in real pixels */
    void (*resized)(lp16_plugin *self, uint32_t width, uint32_t height, double scale);
    /* 0 = keep open (the plugin asks the user itself), 1 = may close */
    int32_t (*may_close)(lp16_plugin *self);
    void (*close)(lp16_plugin *self);
} lp16_window;

/* ---- host extension: player ---- */
#define LP16_EXT_TRANSPORT "lp16.transport/1"
#define LP16_STATE_EMPTY 0
#define LP16_STATE_STOPPED 1
#define LP16_STATE_PLAYING 2
#define LP16_STATE_PAUSED 3
#define LP16_STATE_ENDED 4
#define LP16_STATE_WAITING 5   /* next song loaded, waits for play */
#define LP16_STATE_COUNTDOWN 6 /* next song starts by itself */

/* Audible position at time t (same clock as time_ns), while playing:
 *   position + (t - time_ns) / 1e9 - latency
 * A new seek_count means: forget earlier values. */
typedef struct lp16_transport_state {
    uint32_t struct_size; /* set by the plugin before the call */
    int32_t state;        /* LP16_STATE_... */
    uint64_t seek_count;
    int64_t time_ns;  /* when position was taken, see now_ns */
    double position;  /* seconds in the song */
    double latency;   /* seconds until the output is heard */
    double length;    /* seconds */
    int32_t queue_index; /* -1 = none */
    int32_t queue_length;
} lp16_transport_state;

typedef struct lp16_transport {
    uint32_t struct_size;
    uint32_t reserved;
    /* [any thread] */
    lp16_result (*get_state)(const lp16_host *host, lp16_transport_state *state);
    /* [any thread] monotonic clock */
    int64_t (*now_ns)(const lp16_host *host);
    /* path of the .songprj of the current song */
    int32_t (*get_song)(const lp16_host *host, char *buffer, uint32_t size);
    lp16_result (*play)(const lp16_host *host);
    lp16_result (*pause)(const lp16_host *host);
    lp16_result (*stop)(const lp16_host *host);
    lp16_result (*seek)(const lp16_host *host, double seconds);
    lp16_result (*next)(const lp16_host *host);
    lp16_result (*previous)(const lp16_host *host);
    lp16_result (*load_song)(const lp16_host *host, const char *songprj, int32_t play);
} lp16_transport;

/* ---- host extension: library (read only, JSON) ---- */
#define LP16_EXT_LIBRARY "lp16.library/1"
typedef struct lp16_library {
    uint32_t struct_size;
    uint32_t reserved;
    int32_t (*get_overview)(const lp16_host *host, char *buffer, uint32_t size);
    int32_t (*get_song)(const lp16_host *host, const char *songprj, char *buffer, uint32_t size);
    int32_t (*get_playlist)(const lp16_host *host, const char *playlistprj, char *buffer, uint32_t size);
} lp16_library;

/* ---- host extension: storage ---- */
#define LP16_EXT_STORAGE "lp16.storage/1"
typedef struct lp16_storage {
    uint32_t struct_size;
    uint32_t reserved;
    /* folder for the settings of this plugin; exists after the call */
    int32_t (*get_folder)(const lp16_host *host, char *buffer, uint32_t size);
    /* folder for the data of this plugin about one song; exists after the call */
    int32_t (*get_song_folder)(const lp16_host *host, const char *songprj, char *buffer, uint32_t size);
} lp16_storage;

/* ---- host extension: user interface ---- */
#define LP16_EXT_UI "lp16.ui/1"
typedef struct lp16_ui {
    uint32_t struct_size;
    uint32_t reserved;
    int32_t (*get_language)(const lp16_host *host, char *buffer, uint32_t size);
    /* JSON: {"background":"#262626","text":"#ececec","accent":"#f07a2f", ...} */
    int32_t (*get_colors)(const lp16_host *host, char *buffer, uint32_t size);
    void (*show_message)(const lp16_host *host, const char *title, const char *text);
    lp16_result (*open_window)(const lp16_host *host); /* or bring to front */
    lp16_result (*close_window)(const lp16_host *host);
    /* plugin->callback every interval_ms; 0 = off, at least 10 */
    lp16_result (*set_timer)(const lp16_host *host, uint32_t interval_ms);
} lp16_ui;

#ifdef __cplusplus
}
#endif
#endif
```

### Lebenslauf
1. Suchen: `plugin.toml` lesen, Menü aufbauen.
2. Klick: DLL laden, `lp16_plugin_create` aufrufen, dann `command("open")`.
3. Das Plugin holt sich die nötigen Erweiterungen. Fehlt eine, sagt es das dem Nutzer, statt abzustürzen.
4. Mit `ui->open_window` öffnet es sein Fenster: `get_size`, dann `open`.
5. Schließen: `may_close`, dann `close`. Das Plugin bleibt geladen und bekommt weiter Ereignisse.
6. Ausschalten oder Programmende: `may_close`, `close`, `destroy`. **Die DLL bleibt bis zum Programmende geladen**, denn übrig gebliebene Threads oder Fensterklassen führen beim Entladen zu Abstürzen. Ein Update braucht deshalb einen Neustart.

### Song-Daten je Plugin
Vorschlag: `<Projektbibliothek>\PluginData\<plugin-id>\<Dateiname der .songprj ohne Endung>\`. lp16-tool verschiebt, kopiert und löscht diese Ordner zusammen mit dem Song.
Zu prüfen: Stören fremde Ordner in der Projektbibliothek uTool2 oder Funktionen, die sie durchsuchen? Was geschieht, wenn jemand Songs außerhalb von lp16-tool umbenennt?
Beim Löschen eines Songs besser in einen Papierkorb-Ordner verschieben: Darin kann stundenlange Handarbeit stecken.

## 6. Aufbau im Projekt

| Datei | Aufgabe |
|---|---|
| `sdk/lp16_plugin.h` | die Schnittstelle, unter MIT-Lizenz (siehe 8) |
| `src/plugin_manifest.rs` | `plugin.toml` lesen und prüfen; ohne Fenster, voll getestet |
| `src/plugin_api.rs` | Gegenstück zum Header in Rust (`#[repr(C)]`), mit Tests für Größe und Lage jedes Felds |
| `src/plugin_host.rs` | laden, Lebenslauf, Ereignisse, Prüfung aller Werte; **alles `unsafe` bleibt hier und in `plugin_window.rs`** |
| `src/plugin_window.rs` | Fenster, Skalierung, Lage (nur Windows) |
| `src/gui_plugins.rs` | Menü und Verwaltung |
| `examples/plugin-hello/` | kleines Beispiel in C: zeigt Song und Position, Knopf für Play und Pause |
| `docs/Plugins-entwickeln.html` | Anleitung für Entwickler |

DLLs lädt `libloading` (ISC-Lizenz). Der Plugin-Host spricht mit dem Player über eine kleine Rust-Schnittstelle (Trait), damit Tests ohne Soundkarte laufen.

## 7. Umsetzung in Schritten

Nach jedem Schritt laufen alle Tests, und lp16-tool ist auslieferbar.

### Schritt 0: Versuch zum Fenster (zuerst, Wegwerf-Code)
Das ist das größte Risiko: ein fremdes Kindfenster neben der eframe-Hauptschleife. Eine Test-DLL zeigt Text und reagiert auf Tasten. Zu klären:
- Reicht der Haupt-Thread, oder braucht es einen eigenen Thread für Plugins? Einfacher ist der Haupt-Thread, dort friert ein hängendes Plugin aber die ganze Oberfläche ein. Die Regel „immer derselbe Thread“ lässt beides zu.
- Kommen Tasten, Fokus und Tab-Taste richtig an? Läuft das Plugin weiter, während man das Hauptfenster verschiebt oder minimiert?
- Stimmt die Skalierung auf zwei verschiedenen Monitoren?
- Klappt es auch mit einem Rust-Plugin mit eigener egui-Version (z.B. über `egui-baseview`) und mit WebView2? Beides sind die wahrscheinlichsten Wege für Plugin-Autoren.

**Ergebnis mit dem Nutzer besprechen, bevor es weitergeht.**

### Schritt 1: Finden, Menü, Laden
F1 bis F6, M1 bis M4, R2 bis R6. Fertig, wenn das Beispiel ohne Fenster eine Meldung zeigt.

### Schritt 2: Fenster
W1 bis W6 mit dem Beispiel-Plugin.

### Schritt 3: Player, Bibliothek, Speichern
A1 bis A6. Für A1 muss die Ausgabeverzögerung in den Zustand gelangen, ohne den Audio-Callback zu blockieren.

### Schritt 4: Für andere nutzbar machen
Anleitung, Beispiel, Header im Release-ZIP, Kapitel im Handbuch, README in beiden Sprachen. Erst jetzt gilt `api = 1` als stabil. Vorher sollte **ein ernsthaftes Plugin** damit gebaut worden sein, sonst fallen Lücken zu spät auf.

## 8. Offene Entscheidungen des Nutzers

1. **Lizenz.** lp16-tool steht unter GPL-3.0. Nach Auffassung der Free Software Foundation bildet ein Plugin, das als DLL in den Prozess geladen wird und Datenstrukturen austauscht, meist ein gemeinsames Werk. Weitergegebene Plugins müssten dann GPL-verträglich sein; rein privat genutzte sind davon nicht betroffen. Eine Ausnahme für geschlossene Plugins könnte nur gewährt werden, wenn alle Rechteinhaber zustimmen, und der ASIO-Teil steht selbst unter GPLv3. *Vorschlag:* keine Ausnahme, Header und Beispiel unter MIT, in der Anleitung darauf hinweisen. Das ist keine Rechtsberatung.
2. **Menü ohne Plugins.** *Vorschlag:* „Plugins ▾“ immer zeigen, sonst findet es niemand. Alternative: erst, wenn ein Plugin installiert ist.
3. **Python-Plugins.** Python lässt sich nur über eine Brücken-DLL einbinden. *Vorschlag:* nicht Teil dieses Systems; eine solche Brücke wäre selbst ein Plugin.

## 9. Abnahme

- [ ] Ohne `plugins/`-Ordner verhält sich lp16-tool wie vorher; alle bisherigen Tests laufen.
- [ ] Das Beispiel lässt sich nach der Anleitung bauen, in den Ordner legen, einschalten und über das Menü öffnen.
- [ ] Es folgt Play, Pause, Sprung und Songwechsel, auch bei minimiertem Hauptfenster.
- [ ] Die berechnete hörbare Position weicht höchstens 10 ms ab, geprüft mit WASAPI und ASIO.
- [ ] Ein Plugin, das 5 Sekunden hängt, verursacht keinen Tonaussetzer (`Status::underruns` bleibt gleich).
- [ ] Defekte Plugins (keine DLL, falsche Architektur, fehlende Funktion, `api = 99`, `create` liefert NULL, Absturz beim Laden) ergeben je eine verständliche Meldung; nach einem Absturz startet lp16-tool wieder normal.
- [ ] Song umbenennen, kopieren und löschen: Die Plugin-Daten folgen.
- [ ] Ein vor Monaten gebautes Beispiel läuft unverändert mit der aktuellen Version (als fertige DLL in den Tests aufheben).
- [ ] Deutsch und Englisch vollständig.

## 10. Start der nächsten Session

> Lies `docs/Plugin-System.md`. Prüfe zuerst, ob Kapitel 3 noch zum Code passt. Beginne dann mit Schritt 0 auf einem eigenen Branch und zeig mir das Ergebnis, bevor du weitermachst.
