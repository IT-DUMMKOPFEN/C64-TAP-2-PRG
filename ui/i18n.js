"use strict";

const I18N = {
  de: {
    help: "Hilfe", info: "Info", open: "Dateien …", folder: "Ordner …", drop: "Tapes (.tap) oder Ordner hierher ziehen",
    busy: "Der eingebaute C64 lädt das Tape …", ready: "Bereit.",
    tape: "Tape", programs: "Programme", save: "Speichern …", save_all: "Alle speichern …",
    seg_kernal: "normale Aufnahme (Kernal)", seg_turbo: "Turbo", seg_prog: "gefundene Programme",
    f_size: "Größe", f_length: "Spielzeit", f_version: "TAP-Version", f_pulses: "Impulse", bytes: "Bytes",
    st_plain: "Original 1:1", st_built: "startfertiges PRG", st_raw: "Rohdaten", st_failed: "nicht umgewandelt",
    ld_kernal: "Kernal-Loader", ld_turbo: "Turbo-Loader", ld_turbotape: "Turbo Tape 64",
    tape_name: "Name auf dem Tape", memory: "Speicher", start: "Start", run: "RUN",
    copy: "Sicherungskopie von Programm {n} – identisch",
    done: "{n} Programm(e) gefunden.", none: "Keine Programme gefunden.",
    none_hint: "Auf diesem Tape ist keine normale C64-Aufnahme, mit der der Ladevorgang beginnt.",
    failed_all: "Es konnte kein Programm umgewandelt werden.",
    saved: "Gespeichert: {p}", saved_all: "{n} PRG-Datei(en) gespeichert in {p}",
    not_tap: "Hier sind keine .tap-Dateien.",
    n_checksum: "Lesefehler auf dem Tape: Die Prüfsumme stimmt nicht. Das Programm kann fehlerhaft sein.",
    n_nodata: "Nach dem Vorspann fehlen die Daten.",
    n_nostart: "Es wurde keine Startadresse gefunden. Bitte mit SYS starten.",
    n_multiload: "Auf dem Tape liegen danach noch weitere Daten (Level). Im PRG ist nur, was beim Start geladen wird. Zum Nachladen braucht das Spiel weiter das Tape.",
    n_datafile: "Das Programm lädt beim Start eine Datendatei vom Tape. Das kann das PRG nicht, es wird so nicht laufen.",
    n_notext: "Der Text wird bei diesem Programm nicht gezeigt: Der Entpacker braucht diesen Speicher.",
    n_guess: "Der Startpunkt ist geschätzt. Bitte im Emulator prüfen.",
    n_jam: "Der Loader ist bei ${a} abgestürzt. Vielleicht ist das Tape beschädigt oder der Kopierschutz unbekannt.",
    n_tapeend: "Das Tape war zu Ende, bevor alles geladen war.",
    n_color: "Die Bildschirmfarben des Loaders sind nicht enthalten.",
    tapes: "Tapes", tapes_count: "{a} von {b} fertig", working_n: "Tape {a} von {b} …", all_done: "Fertig: {a} Tapes, {n} Programme.",
    t_wait: "wartet", t_work: "wird geladen …", t_cheat: "Cheat-Suche …", t_programs: "{n} Programm(e)", t_cheats: "{n} Cheat(s)", t_failed: "nicht umgewandelt",
    saving: "Speichere …",
    cheats: "Cheats", cheats_no: "ohne Cheat-Menü", cheats_yes: "sucht Cheats und zeigt beim Start des Spiels ein Auswahlmenü",
    busy_cheat: "Der eingebaute C64 spielt „{n}“ und sucht Cheats …",
    c_lives: "UNENDLICH LEBEN", c_time: "ZEIT/ENERGIE BLEIBT {a}", c_collision: "KEINE KOLLISION", c_counter: "ZAEHLER {a} BLEIBT",
    c_sure: "geprüft: Zähler {a}, Start {s}", c_maybe: "unsicher, bitte testen: Zähler {a}, Start {s}", c_hit: "Sprite-Abfrage aus: evtl. trifft man selbst auch nichts mehr",
    c_own: "eigener POKE", c_add: "Hinzufügen", c_poke_hint: "z. B. POKE 3488,165 oder $0DA0,$A5", c_poke_bad: "So eingeben: POKE 3488,165 oder $0DA0,$A5 (mehrere mit :)",
    c_none: "Keine Cheats gefunden. Bekannte POKEs kannst du selbst eintragen.", c_wait: "Cheat-Suche folgt …", c_max: "Höchstens 9 Cheats passen in das Menü.", c_raw: "Für Rohdaten ohne Startadresse gibt es kein Cheat-Menü.",
    output: "Ausgabe", pack: "Packen", yes: "Ja", no: "Nein",
    pack_no: "Dateien bleiben ungepackt, wenn das möglich ist", pack_yes: "PRG wird kleiner und entpackt sich nach RUN selbst",
    mode: "Packmodus", mode_strong: "Stark", mode_fast: "Schnell", mode_strong_hint: "kleinste Datei", mode_fast_hint: "etwas größer, entpackt schneller",
    effect: "Effekt beim Entpacken", effect_none: "keiner", effect_border: "Rahmen blinkt", effect_text: "Text blinkt", effect_both: "beides",
    text: "Text unten rechts", text_placeholder: "z. B. LOADING...",
    text_needed: "Für den blinkenden Text bitte einen Text eingeben.", text_bad: "Diese Zeichen gibt es auf dem C64 nicht: {c}",
    packed: "gepackt", unpacked: "ungepackt", working: "PRG wird erstellt …",
    n_mustpack: "Wird gepackt, weil das Programm ungepackt nicht in ein PRG passt. Packmodus, Effekt und Text gelten hier auch.",
    n_packstart: "Bleibt ungepackt, weil die Startadresse unbekannt ist.",
    n_usestrong: "Mit „Schnell“ passt das Programm nicht, deshalb wurde „Stark“ benutzt.",
    n_usefast: "Mit „Stark“ passt das Programm nicht, deshalb wurde „Schnell“ benutzt.",
    help_html: `
      <h2>Hilfe</h2>
      <h3>So geht es</h3>
      <p>1. Ein oder mehrere Tapes (<code>.tap</code>) oder ganze Ordner in das Fenster ziehen.<br>
         2. Kurz warten: Der eingebaute kleine C64 lädt das Tape im Zeitraffer.<br>
         3. Namen prüfen und <b>Speichern</b> drücken.</p>
      <p>Das PRG wird wie jedes andere Programm geladen und mit <code>RUN</code> gestartet.</p>
      <h3>Was bedeutet …</h3>
      <p><b>Original 1:1</b> – Das Programm lag normal auf dem Tape und wurde Byte für Byte übernommen.</p>
      <p><b>startfertiges PRG</b> – Das Programm hatte einen Turbo-Loader oder mehrere Teile. Der Original-Loader wurde ausgeführt, danach wurde der Speicher als ein einziges PRG gesichert. Es startet mit <code>RUN</code>.</p>
      <p><b>Rohdaten</b> – Ein Datenblock ohne Start. Die Ladeadresse stimmt, den Start (<code>SYS</code>) muss man kennen.</p>
      <p><b>nicht umgewandelt</b> – Der Loader kam nicht bis zum Ende.</p>
      <h3>Packen</h3>
      <p><b>Nein</b> – Das PRG bleibt ungepackt. Belegt ein Programm fast den ganzen Speicher, passt es nur gepackt in ein PRG. Dann wird es trotzdem gepackt und die App zeigt das an.</p>
      <p><b>Ja</b> – Das PRG wird kleiner. Beim Entpacken können der Rahmen, ein eigener Text (max. 20 Zeichen) oder beides blinken. Den Text kann man auch ohne Effekt anzeigen.</p>
      <h3>Cheats</h3>
      <p>Bei <b>Ja</b> spielt der eingebaute C64 jedes Spiel selbst an und beobachtet, welche Zähler sinken. Danach prüft er, ob der Cheat wirkt. Das dauert etwa 10 bis 30 Sekunden pro Spiel.</p>
      <p>Angehakte Cheats kommen in ein Menü, das vor dem Spiel erscheint: Cursortasten oder Joystick in Port 2 wählen, RETURN oder Feuer schaltet um, F1 startet. Die Namen kannst du ändern und eigene POKEs eintragen.</p>
      <p>Nicht jedes Spiel lässt sich automatisch spielen. Als unsicher markierte Funde bitte ausprobieren.</p>
      <h3>Grenzen</h3>
      <p>Spiele, die später im Spiel weitere Level vom Tape nachladen, werden nur bis zum Spielstart umgewandelt.</p>
      <p>Manche Kopierschutz-Loader können scheitern. Das fertige PRG am besten kurz im Emulator testen.</p>`,
    info_html: `
      <div class="about">
        <img src="logo.png" class="about-logo" alt="">
        <h2>C64-TAP-2-PRG</h2>
        <div class="v">Version 0.4</div>
        <p>Macht aus C64-Tapes (TAP) startfertige PRG-Dateien.</p>
        <p>Done by IT-DUMMKOPFEN · MIT License</p>
        <p><code>github.com/IT-DUMMKOPFEN/C64-TAP-2-PRG</code></p>
        <p class="empty">Enthält keine Commodore-ROMs.</p>
      </div>`,
  },
  en: {
    help: "Help", info: "About", open: "Files …", folder: "Folder …", drop: "Drop tapes (.tap) or folders here",
    busy: "The built-in C64 is loading the tape …", ready: "Ready.",
    tape: "Tape", programs: "Programs", save: "Save …", save_all: "Save all …",
    seg_kernal: "normal recording (KERNAL)", seg_turbo: "turbo", seg_prog: "programs found",
    f_size: "Size", f_length: "Playing time", f_version: "TAP version", f_pulses: "Pulses", bytes: "bytes",
    st_plain: "original 1:1", st_built: "ready-to-run PRG", st_raw: "raw data", st_failed: "not converted",
    ld_kernal: "KERNAL loader", ld_turbo: "Turbo loader", ld_turbotape: "Turbo Tape 64",
    tape_name: "Name on tape", memory: "Memory", start: "Start", run: "RUN",
    copy: "Backup copy of program {n} – identical",
    done: "{n} program(s) found.", none: "No programs found.",
    none_hint: "This tape has no normal C64 recording that starts the loading process.",
    failed_all: "No program could be converted.",
    saved: "Saved: {p}", saved_all: "{n} PRG file(s) saved in {p}",
    not_tap: "There are no .tap files here.",
    n_checksum: "Read error on the tape: the checksum is wrong. The program may be damaged.",
    n_nodata: "The data after the header is missing.",
    n_nostart: "No start address was found. Please start it with SYS.",
    n_multiload: "There is more data (levels) behind it on the tape. The PRG only contains what is loaded at the start. For more levels the game still needs the tape.",
    n_datafile: "The program loads a data file from tape when it starts. The PRG cannot do that, so it will not run.",
    n_notext: "The text is not shown for this program: the unpacker needs that memory.",
    n_guess: "The start point is a guess. Please check it in an emulator.",
    n_jam: "The loader crashed at ${a}. The tape may be damaged or the copy protection is unknown.",
    n_tapeend: "The tape ended before everything was loaded.",
    n_color: "The screen colours of the loader are not included.",
    tapes: "Tapes", tapes_count: "{a} of {b} done", working_n: "Tape {a} of {b} …", all_done: "Done: {a} tapes, {n} programs.",
    t_wait: "waiting", t_work: "loading …", t_cheat: "searching cheats …", t_programs: "{n} program(s)", t_cheats: "{n} cheat(s)", t_failed: "not converted",
    saving: "Saving …",
    cheats: "Cheats", cheats_no: "no cheat menu", cheats_yes: "searches cheats and shows a menu when the game starts",
    busy_cheat: "The built-in C64 is playing \"{n}\" and looking for cheats …",
    c_lives: "INFINITE LIVES", c_time: "KEEP TIME/ENERGY {a}", c_collision: "NO COLLISION", c_counter: "KEEP COUNTER {a}",
    c_sure: "checked: counter {a}, start {s}", c_maybe: "not sure, please test: counter {a}, start {s}", c_hit: "sprite check off: you may not hit anything either",
    c_own: "own POKE", c_add: "Add", c_poke_hint: "e.g. POKE 3488,165 or $0DA0,$A5", c_poke_bad: "Type it like this: POKE 3488,165 or $0DA0,$A5 (several with :)",
    c_none: "No cheats found. You can enter known POKEs yourself.", c_wait: "Cheat search follows …", c_max: "Only 9 cheats fit into the menu.", c_raw: "There is no cheat menu for raw data without a start address.",
    output: "Output", pack: "Pack", yes: "Yes", no: "No",
    pack_no: "files stay unpacked if possible", pack_yes: "smaller PRG that unpacks itself after RUN",
    mode: "Packing mode", mode_strong: "Strong", mode_fast: "Fast", mode_strong_hint: "smallest file", mode_fast_hint: "a bit larger, unpacks faster",
    effect: "Effect while unpacking", effect_none: "none", effect_border: "flashing border", effect_text: "flashing text", effect_both: "both",
    text: "Text bottom right", text_placeholder: "e.g. LOADING...",
    text_needed: "Please enter a text for the flashing text.", text_bad: "These characters do not exist on the C64: {c}",
    packed: "packed", unpacked: "unpacked", working: "Building the PRG …",
    n_mustpack: "Packed because the program does not fit into one PRG otherwise. Packing mode, effect and text are used here, too.",
    n_packstart: "Stays unpacked because the start address is unknown.",
    n_usestrong: "The program does not fit with \"Fast\", so \"Strong\" was used.",
    n_usefast: "The program does not fit with \"Strong\", so \"Fast\" was used.",
    help_html: `
      <h2>Help</h2>
      <h3>How to use it</h3>
      <p>1. Drop one or more tapes (<code>.tap</code>) or whole folders into the window.<br>
         2. Wait a moment: the small built-in C64 loads the tape in fast motion.<br>
         3. Check the name and press <b>Save</b>.</p>
      <p>Load the PRG like any other program and start it with <code>RUN</code>.</p>
      <h3>What does it mean …</h3>
      <p><b>original 1:1</b> – The program was a normal recording and was copied byte by byte.</p>
      <p><b>ready-to-run PRG</b> – The program used a turbo loader or several parts. The original loader was executed, then the memory was saved as one single PRG. It starts with <code>RUN</code>.</p>
      <p><b>raw data</b> – A data block without a start. The load address is right, but you need to know the start (<code>SYS</code>).</p>
      <p><b>not converted</b> – The loader did not reach its end.</p>
      <h3>Packing</h3>
      <p><b>No</b> – The PRG stays unpacked. A program that uses nearly the whole memory only fits into one PRG when it is packed. Then it is packed anyway and the app tells you.</p>
      <p><b>Yes</b> – The PRG gets smaller. While unpacking, the border, your own text (max. 20 characters) or both can flash. The text can also be shown without an effect.</p>
      <h3>Cheats</h3>
      <p>With <b>Yes</b> the built-in C64 plays every game itself and watches which counters go down. Then it checks if the cheat works. This takes about 10 to 30 seconds per game.</p>
      <p>Ticked cheats appear in a menu before the game: move with the cursor keys or a joystick in port 2, change with RETURN or fire, start with F1. You can rename them and add your own POKEs.</p>
      <p>Not every game can be played automatically. Please try finds that are marked as not sure.</p>
      <h3>Limits</h3>
      <p>Games that load more levels from tape later are only converted up to the start of the game.</p>
      <p>Some copy protection loaders may fail. It is best to test the finished PRG in an emulator.</p>`,
    info_html: `
      <div class="about">
        <img src="logo.png" class="about-logo" alt="">
        <h2>C64-TAP-2-PRG</h2>
        <div class="v">Version 0.4</div>
        <p>Turns C64 tapes (TAP) into ready-to-run PRG files.</p>
        <p>Done by IT-DUMMKOPFEN · MIT License</p>
        <p><code>github.com/IT-DUMMKOPFEN/C64-TAP-2-PRG</code></p>
        <p class="empty">Contains no Commodore ROMs.</p>
      </div>`,
  },
};
