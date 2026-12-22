"use strict";

const I18N = {
  de: {
    help: "Hilfe", info: "Info", open: "Datei öffnen …", drop: "Tape (.tap) hierher ziehen",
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
    not_tap: "Bitte eine .tap-Datei verwenden.",
    n_checksum: "Lesefehler auf dem Tape: Die Prüfsumme stimmt nicht. Das Programm kann fehlerhaft sein.",
    n_nodata: "Nach dem Vorspann fehlen die Daten.",
    n_nostart: "Es wurde keine Startadresse gefunden. Bitte mit SYS starten.",
    n_guess: "Der Startpunkt ist geschätzt. Bitte im Emulator prüfen.",
    n_jam: "Der Loader ist bei ${a} abgestürzt. Vielleicht ist das Tape beschädigt oder der Kopierschutz unbekannt.",
    n_tapeend: "Das Tape war zu Ende, bevor alles geladen war.",
    n_color: "Die Bildschirmfarben des Loaders sind nicht enthalten.",
    help_html: `
      <h2>Hilfe</h2>
      <h3>So geht es</h3>
      <p>1. Tape (<code>.tap</code>) in das Fenster ziehen.<br>
         2. Kurz warten: Der eingebaute kleine C64 lädt das Tape im Zeitraffer.<br>
         3. Namen prüfen und <b>Speichern</b> drücken.</p>
      <p>Das PRG wird wie jedes andere Programm geladen und mit <code>RUN</code> gestartet.</p>
      <h3>Was bedeutet …</h3>
      <p><b>Original 1:1</b> – Das Programm lag normal auf dem Tape und wurde Byte für Byte übernommen.</p>
      <p><b>startfertiges PRG</b> – Das Programm hatte einen Turbo-Loader oder mehrere Teile. Der Original-Loader wurde ausgeführt, danach wurde der Speicher in ein einziges PRG gepackt. Es entpackt sich nach <code>RUN</code> selbst.</p>
      <p><b>Rohdaten</b> – Ein Datenblock ohne Start. Die Ladeadresse stimmt, den Start (<code>SYS</code>) muss man kennen.</p>
      <p><b>nicht umgewandelt</b> – Der Loader kam nicht bis zum Ende.</p>
      <h3>Grenzen</h3>
      <p>Spiele, die später im Spiel weitere Level vom Tape nachladen, werden nur bis zum Spielstart umgewandelt.</p>
      <p>Manche Kopierschutz-Loader können scheitern. Das fertige PRG am besten kurz im Emulator testen.</p>`,
    info_html: `
      <div class="about">
        <img src="logo.png" class="about-logo" alt="">
        <h2>C64-TAP-2-PRG</h2>
        <div class="v">Version 0.1</div>
        <p>Macht aus C64-Tapes (TAP) startfertige PRG-Dateien.</p>
        <p>Done by IT-DUMMKOPFEN · MIT License</p>
        <p><code>github.com/IT-DUMMKOPFEN/C64-TAP-2-PRG</code></p>
        <p class="empty">Enthält keine Commodore-ROMs.</p>
      </div>`,
  },
  en: {
    help: "Help", info: "About", open: "Open file …", drop: "Drop a tape (.tap) here",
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
    not_tap: "Please use a .tap file.",
    n_checksum: "Read error on the tape: the checksum is wrong. The program may be damaged.",
    n_nodata: "The data after the header is missing.",
    n_nostart: "No start address was found. Please start it with SYS.",
    n_guess: "The start point is a guess. Please check it in an emulator.",
    n_jam: "The loader crashed at ${a}. The tape may be damaged or the copy protection is unknown.",
    n_tapeend: "The tape ended before everything was loaded.",
    n_color: "The screen colours of the loader are not included.",
    help_html: `
      <h2>Help</h2>
      <h3>How to use it</h3>
      <p>1. Drop a tape (<code>.tap</code>) into the window.<br>
         2. Wait a moment: the small built-in C64 loads the tape in fast motion.<br>
         3. Check the name and press <b>Save</b>.</p>
      <p>Load the PRG like any other program and start it with <code>RUN</code>.</p>
      <h3>What does it mean …</h3>
      <p><b>original 1:1</b> – The program was a normal recording and was copied byte by byte.</p>
      <p><b>ready-to-run PRG</b> – The program used a turbo loader or several parts. The original loader was executed, then the memory was packed into one single PRG. It unpacks itself after <code>RUN</code>.</p>
      <p><b>raw data</b> – A data block without a start. The load address is right, but you need to know the start (<code>SYS</code>).</p>
      <p><b>not converted</b> – The loader did not reach its end.</p>
      <h3>Limits</h3>
      <p>Games that load more levels from tape later are only converted up to the start of the game.</p>
      <p>Some copy protection loaders may fail. It is best to test the finished PRG in an emulator.</p>`,
    info_html: `
      <div class="about">
        <img src="logo.png" class="about-logo" alt="">
        <h2>C64-TAP-2-PRG</h2>
        <div class="v">Version 0.1</div>
        <p>Turns C64 tapes (TAP) into ready-to-run PRG files.</p>
        <p>Done by IT-DUMMKOPFEN · MIT License</p>
        <p><code>github.com/IT-DUMMKOPFEN/C64-TAP-2-PRG</code></p>
        <p class="empty">Contains no Commodore ROMs.</p>
      </div>`,
  },
};
