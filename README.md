<img src="logo.png" width="96" align="left" alt="">

# C64-TAP-2-PRG

Macht aus C64-Tapes (`.tap`) startfertige `.prg`-Dateien.
Für Windows 11, macOS (Apple Silicon und Intel) und Linux. Oberfläche in Deutsch und Englisch.

*English version below.*

## So geht es

1. Eine oder mehrere TAP-Dateien oder ganze Ordner (mit Unterordnern) in das Fenster ziehen.
2. Kurz warten.
3. Einzeln oder alles auf einmal in einen Ordner speichern. Vorhandene Dateien werden nicht überschrieben. Das PRG wird normal geladen und mit `RUN` gestartet.

## Format: PRG, Diskette, Modul

- **PRG**: ein Programm, startet mit `RUN`. Level, die ein Spiel später nachlädt, sind nicht dabei.
- **Diskette (D64)**: Programm und nachgeladene Level. Laden mit `LOAD"*",8,1` und `RUN`, das Spiel holt seine Level von Laufwerk 8. Große Spiele werden zu einer D81 (1581).
- **Modul (CRT)**: Programm und Level als Magic-Desk-Modul. Startet beim Einschalten, die Level sind sofort da.

Mehrere Programme eines Tapes passen auf eine Diskette oder in ein Modul mit Auswahlmenü.

**Mehrere Seiten oder Tapes**: `Side 1/2`, `Seite A/B`, `Tape 1/2`, `Part 1/2` im Dateinamen werden erkannt und zusammengelegt. Dazu alle Seiten auf einmal in das Fenster ziehen.

Für die Level sucht der eingebaute C64 die Lade-Routine im Spiel, lädt damit alle Level und ersetzt sie durch eine eigene für Diskette oder Modul. Das klappt nicht bei jedem Spiel, die App zeigt es an. Die Level kommen in der Reihenfolge des Tapes; will ein Spiel nach „Game Over“ zurückspulen, bitte neu starten.

## Packen

Unter „Ausgabe“ wählst du, ob gepackt wird:

- **Nein**: Das PRG bleibt ungepackt. Belegt ein Programm fast den ganzen Speicher, passt es nur gepackt in ein PRG. Dann wird es trotzdem gepackt und die App zeigt das an.
- **Ja**: Packmodus Stark (kleinste Datei) oder Schnell. Beim Entpacken können der Rahmen, ein eigener Text (max. 20 Zeichen, unten rechts) oder beides blinken.

## Cheats

Mit „Cheats: Ja“ sucht das Programm selbst nach Cheats:

- Der eingebaute C64 spielt das Spiel an (Starttasten, Joystick, Sprite-Kollisionen) und beobachtet, welche Zähler sinken. Daraus erkennt er zum Beispiel die Leben.
- In einem zweiten Lauf prüft er, ob der Cheat wirkt und das Spiel weiterläuft. Unsichere Funde sind markiert und nicht vorausgewählt.
- Namen lassen sich ändern, eigene POKEs ergänzen (höchstens 9 Cheats).

Das PRG zeigt dann beim Start einen **Cheat-Selektor**: Cursortasten oder Joystick in Port 2 zum Wählen, RETURN oder Feuer zum Umschalten, F1 startet das Spiel.

Nicht jedes Spiel lässt sich automatisch spielen, dann findet die Suche nichts.

## Wie es funktioniert

- Normale Aufnahmen (Kernal-Format) werden direkt gelesen und Byte für Byte übernommen. Ist die erste Aufnahme beschädigt, hilft die Wiederholung auf dem Tape.
- Für alles andere enthält das Programm einen kleinen C64 (6510 mit illegalen Opcodes, beide CIAs, Datasette). Er führt den Original-Loader vom Tape aus, auch wenn dieser verschlüsselt ist oder mehrere Teile nachlädt.
- Lädt ein BASIC-Programm mehrere Teile nach, folgt ein kleiner BASIC-Interpreter dem Programm. Aus allen Teilen wird ein PRG.
- Sobald das Laden fertig ist und das Programm startet, wird der Speicher als ein einziges PRG gesichert. Dieses PRG wird vor dem Speichern noch einmal im eingebauten C64 geprüft.
- Einzelne „Turbo Tape 64“-Dateien ohne Loader werden ebenfalls erkannt.
- Sicherungskopien auf dem Tape werden erkannt und nur einmal gespeichert.

Es sind **keine Commodore-ROMs** enthalten. Die wenigen ROM-Routinen, die Loader brauchen, sind nachgebildet.

## Grenzen

- Bei manchen Spielen wird die Routine zum Nachladen nicht erkannt. Dann fehlen die weiteren Level, die App weist darauf hin.
- Modul und Diskette passen nicht bei jedem Spiel beide: Für die Disketten-Routine ist im Spiel manchmal kein Platz.
- Programme, die nach dem Start eine Datendatei vom Tape lesen, laufen nicht. Auch das zeigt die App an.
- Manche Kopierschutz-Loader können scheitern, zum Beispiel wenn sie das ROM als Schlüssel benutzen.
- Keine C16/Plus4-Tapes.

## Selbst bauen

```
npm install
npm run tauri build
```

Tests: `cargo test -p tap2prg-core --release`
Ohne Oberfläche: `cargo run --release -p tap2prg-core --example convert -- spiel.tap ausgabeordner`

| Ordner | Inhalt |
|---|---|
| `core` | TAP-Leser, Mini-C64, Erkennung, PRG-Erzeugung |
| `packer` | Packer und Entpacker aus [C64-Packer](https://github.com/IT-DUMMKOPFEN/C64-Packer) |
| `src-tauri`, `ui` | Oberfläche |

---

## English

Turns C64 tapes (`.tap`) into ready-to-run `.prg` files, for Windows 11, macOS (Apple Silicon and Intel) and Linux.

Drop a TAP file into the window, wait a moment, save the PRG, load it and type `RUN`.

Normal recordings are copied byte by byte; parts loaded by a BASIC program become one PRG. For everything else a small built-in C64 runs the original loader from the tape, even encrypted or multi-part ones, and saves the finished memory as one PRG. Packing is optional (strong or fast), with a flashing border, your own text or both while unpacking. Programs that use nearly the whole memory are always packed because they do not fit otherwise. No Commodore ROMs are included.

Drop single tapes or whole folders. With "Cheats: Yes" the built-in C64 plays each game, finds counters such as lives, checks the cheat in a second run and adds a cheat selector (keyboard or joystick 2) to the PRG. You can add your own POKEs.

Output can be a PRG, a disk (D64, D81 for big games) or a cartridge (CRT, Magic Desk). Levels that a game loads later are put on the disk or cartridge, and several programs can share one. Sides or tapes of one game (`Side 1/2`, `Side A/B`, `Tape 1/2`) are recognized by the file name and joined: drop them together.

Limits: the loading routine for later levels is not found in every game, programs that read a data file from tape do not run, and some copy protection loaders may fail.

---

Done by IT-DUMMKOPFEN · MIT License
