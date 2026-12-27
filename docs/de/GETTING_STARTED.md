# Erste Schritte

[English](../GETTING_STARTED.md) · **Deutsch** · [Ελληνικά](../el/GETTING_STARTED.md) · [Español](../es/GETTING_STARTED.md) · [Français](../fr/GETTING_STARTED.md) · [Italiano](../it/GETTING_STARTED.md) · [日本語](../ja/GETTING_STARTED.md) · [한국어](../ko/GETTING_STARTED.md) · [简体中文](../zh-Hans/GETTING_STARTED.md)

[Lade Kodosi](README.md#kodosi-herunterladen) für deinen Computer herunter. Die Kurzbefehle unten
verwenden macOS-Tasten; unter Linux und Windows ersetzt du ⌘ durch Strg+Umschalt, sofern nichts
anderes angegeben ist.

## 1. Anmelden

Öffne Kodosi und klicke unten in der Seitenleiste auf **Anmelden**. Kodosi öffnet deinen Browser,
damit du dich anmelden kannst. In einem Terminal erhältst du mit `kodosi auth login` einen
Gerätecode, den du in einem beliebigen Browser eingeben kannst.

Lokale Sessions funktionieren auch ohne Anmeldung. Melde dich an, um deine anderen Computer zu
verbinden, Freunde hinzuzufügen und Projekte zu nutzen.

## 2. Einen Agent starten

Drücke ⌘N (oder klicke auf **Neu**), um den Launcher zu öffnen. Wähle einen Agent und
einen Ordner, bei Bedarf zusätzlich ein Konto, ein Modell und den Denkaufwand, gib einen ersten
Prompt ein und drücke die Eingabetaste. Kodosi tippt den Startbefehl in eine neue Shell.

<p align="center"><img src="../media/launcher.webp" width="714" alt="Der Launcher auf dem Mac mit Claude Code, einem Ordner und einem ersten Prompt. Neben „Starten“ ist „Chat“ ausgewählt."></p>

Ist ein Agent noch nicht installiert, zeigt der Launcher den passenden Installationsbefehl an.

### Sessions schnell öffnen

- Drücke ⌘D (Strg+Umschalt+O unter Linux und Windows) für eine normale Shell im Ordner der
  ausgewählten Session.
- Drücke ⌘T (Strg+Umschalt+T), um eine neue Session mit demselben Agent, demselben Konto und
  denselben Einstellungen wie in der ausgewählten Session zu öffnen.
- Klicke in der Seitenleiste auf den `+`-Button neben einem Ordner, um eine weitere Session mit
  dem Agent zu starten, der dort bereits läuft, mit demselben Konto und denselben Einstellungen
  (oder eine normale Shell, falls dort keiner läuft).

### Tastaturkurzbefehle

Die Kurzbefehle entsprechen den Ghostty-Standards und lassen sich unter **Einstellungen ›
Kurzbefehle** anpassen:

- ⌘1 bis ⌘9 (Alt+1 bis Alt+9 unter Linux und Windows): nach Position zu einer Session wechseln.
- ⌥⌘ + Pfeiltasten (Strg+Alt + Pfeiltasten): zur benachbarten Session wechseln.
- ⌘W: die ausgewählte Session schließen.
- ⌘F: Wörter im Chat suchen, in dem du arbeitest.
- ⌥⌘C, ⌥⌘B und ⌥⌘G (Strg+Alt+C, B und G): eine Session zwischen Chat und Terminal umschalten, ihr
  Canvas ein- oder ausblenden und zwischen Einzel- und Rasteransicht wechseln.
- ⌘↑ und ⌘↓: in zsh und aktuellem bash zwischen Shell-Prompts springen (nicht in der mit macOS
  gelieferten bash 3.2).

### Berechtigungen, Ausführlichkeit und Schnellmodus

- Standardmäßig starten Agents ohne Einschränkungen, sodass sie Dateien bearbeiten und Befehle
  ausführen können, ohne nachzufragen. Eine Ausnahme ist Antigravity CLI: Es startet im eigenen
  Auto-Modus, der vor nicht umkehrbaren Aktionen weiterhin nachfragt. Klicke auf dem Mac neben dem
  Modell auf die aktuelle Berechtigungsstufe, unter Linux und Windows auf **Mehr**. Wähle
  **Fragen**, damit der Agent vorher um Erlaubnis fragt. Mit **Auto** genehmigt die eigene
  Sicherheitsprüfung des Agents, was sicher ist, und fragt dich bei allem anderen.
- Im selben Menü legst du die Ausführlichkeit der Ausgabe für Claude Code, Codex und Antigravity
  CLI im Terminal fest (standardmäßig **Knapp**).
- Claude Code und Codex bieten einen Schnellmodus (schnellere Antworten zu höheren Kosten), der
  neben der Auswahl für Modell und Denkaufwand umgeschaltet wird. Der Schnellmodus gilt nur für
  diesen einen Start und ist beim nächsten Mal wieder ausgeschaltet.
- Für Modelle von Copilot CLI mit einem längeren Kontextfenster wählst du es, wenn du eine Session
  startest. Ein längeres Fenster kostet oft mehr; **Auto** behält die Wahl von Copilot bei.

### Konten und Wechsel im laufenden Betrieb

- Wenn du ein neues Konto hinzufügst, erhält es einen eigenen, getrennten Konfigurationsordner, zum
  Beispiel `~/.claude-work`. Kodosi erkennt auch Konten, die über Shell-Aliase eingerichtet sind,
  etwa `alias cw='CLAUDE_CONFIG_DIR=~/.claude-work claude'`.
- Während ein Agent läuft, kannst du über den Aktionen-Button (zwei Regler) in der Kopfzeile ohne
  Neustart das Modell, den Denkaufwand, das Kontextfenster, den Schnellmodus und (bei unterstützten
  Agents) die Berechtigungen wechseln. Kodosi sendet dafür den eigenen Slash-Befehl des Agents,
  sobald der laufende Schritt abgeschlossen ist; Copilot CLI ändert seinen Denkaufwand und sein
  Kontextfenster über seinen Chat. Beachte, dass Claude Code Änderungen an Modell, Denkaufwand und
  Schnellmodus auch für künftige Unterhaltungen speichert.
- Wenn du eine Session umbenennst, benennen Claude Code und Copilot CLI auch ihre Unterhaltung um,
  und in einer Session, die du benannt hast, starten sie gleich mit deren Namen, damit ihre eigenen
  Unterhaltungslisten dazu passen.

### Links, Bilder, Worktrees und Designs

Halte ⌘ gedrückt und klicke auf einen Link (Strg-Klick unter Linux und Windows), um ihn im
Standardbrowser des Geräts zu öffnen, das du gerade nutzt; halte zusätzlich die Umschalttaste
gedrückt, wenn das laufende Programm die Maus abfängt. Auf dem iPhone tippst du auf einen Link
(deaktiviert, solange ein Programm die Maus abfängt). Kodosi fragt nach, bevor ein Link an eine
andere App übergeben wird, und blockiert `localhost`-URLs von entfernten Computern. Eine Datei, die
beim Öffnen etwas ausführen könnte oder auf einem anderen Computer liegt, erscheint stattdessen auf
dem Canvas der Session.

Um einem Agent einen Screenshot oder ein Bild zu zeigen, füge es mit ⌘V ein (Strg+Umschalt+V unter
Linux und Windows oder **Einsetzen** auf dem iPhone). Kodosi speichert die Datei auf dem Computer,
auf dem die Session läuft, und fügt den Dateipfad ein, sodass der Agent sie anhängen kann; bei
entfernten Sessions wird dabei der Übertragungsfortschritt angezeigt. Die eigene
Einfüge-Tastenkombination eines Agents (etwa Strg+V in Claude Code) liest weiterhin die
Zwischenablage des Computers, auf dem der Agent läuft.

Um einem Agent eine andere Datei zu geben, ziehe sie auf das Terminal oder füge eine kopierte Datei
ein. In einer Session auf deinem eigenen Computer tippt Kodosi den Pfad der Datei; in einer Session
auf einem anderen Computer sendet Kodosi die Datei zuerst dorthin, bis 32 MB pro Datei, und tippt
den Pfad der Kopie, die die Session behält, bis sie geschlossen wird.

Um einem Agent eine eigene Kopie eines Git-Repositorys zu geben, fahre in der Seitenleiste über den
Repository-Ordner, klicke auf den Branch-Button und gib einen Branch-Namen ein. Kodosi öffnet die
Session in einem neuen Git-Worktree und entfernt diesen beim Schließen der Session automatisch
wieder, wenn nichts geändert wurde. Wo Worktrees gespeichert werden, legst du unter **Einstellungen
› Terminal** fest.

Die Kopfzeile der Session zeigt, wie viele Zeilen der Branch hinzugefügt und entfernt hat. Klicke
auf die Zahlen, um die Änderungen im Canvas zu sehen.

Jedes Terminal ist hell oder dunkel wie Kodosi auf seinem Host-Computer, und zwar auf allen
Geräten, die es anzeigen. Programme im Terminal erhalten Hinweise zum Designwechsel, sodass sich
Werkzeuge wie Claude Code (mit `/theme` auf Auto) automatisch anpassen. Wenn du dunkle Terminals
bevorzugst, während Kodosi selbst im hellen Modus läuft, aktiviere **Terminals dunkel lassen**
unter **Einstellungen › Terminal**.

### Notizen

Mit ⌘P oder über **Notizen** im Menü neben deinem Konto öffnest du dein eigenes Notizbuch
in einem eigenen Fenster. Es bleibt neben deinen Sessions offen, bis du es
schließt, und auf einem Mac oder Windows-Computer hält die Stecknadel oben im Fenster es über deinen
anderen Fenstern. Auf einem Smartphone hat es ein eigenes Symbol in der Leiste; unter
**Einstellungen › Neben Sessions** wählst du, welche Orte dort ein Symbol haben und in welcher
Reihenfolge. Auf einem iPad oder Android-Tablet ist es einer der Tabs. Deine Notizen gehören nur
dir: Sie sind Ende-zu-Ende-verschlüsselt, bleiben auf deinen Geräten synchron, und niemand, mit dem
du eine Session oder ein Projekt teilst, kann sie sehen.

Um das Notizbuch auf dem Mac in den Vordergrund zu holen, klicke mit der rechten Maustaste
auf das Kodosi-Symbol im Dock und wähle **Notizen öffnen**.

Ein Computer hat sein Notizbuch schon, bevor du dich anmeldest, und was du dort schreibst, kommt bei
der Anmeldung zu deinem Konto. Deine Notizen öffnen sich auch ohne Verbindung und nach dem Abmelden:
Sie bleiben auf dem Gerät und werden wieder synchronisiert, sobald du angemeldet bist.

- **Notizen** listet auf, was du schreibst. Klicke auf **Neue Notiz** oder drücke ⌘N (Strg+N unter
  Linux und Windows). Du kannst die Notiz sofort oder später benennen. **Kategorie hinzufügen**
  ordnet die Notiz ein, das Menü neben **Neue Notiz** zeigt eine einzelne Kategorie,
  und die Lupe durchsucht alle deine Notizen. Im Menü **Mehr** einer Notiz hält **Notiz anheften**
  sie oben in der Liste, und **Notiz entfernen** entfernt sie.
- **Kalender** hat für jeden Tag eine Seite. Schreib, wofür der Tag da ist, und darunter deine
  Aufgaben; im Monat, mit der Wochenleiste unten oder auf Smartphone und Tablet mit den Pfeilen
  neben dem Datum wechselst du zwischen den Tagen. Offene Aufgaben wandern auf den heutigen Tag,
  wenn du deine Notizen das nächste Mal öffnest.
- Beginne eine Zeile mit `[]` und einem Leerzeichen, um daraus eine Aufgabe zu machen. Klicke auf
  das Kästchen einer Aufgabe oder drücke ⌘Return (Strg+Eingabe unter Linux und Windows), um sie
  abzuhaken.
- Tippe `/` am Anfang einer Zeile, um eine Überschrift, eine Liste, eine Tabelle, ein Zitat, einen
  Codeblock, eine Trennlinie, eine Skizze, eine Datei oder Datum und Uhrzeit einzufügen. **Datei
  anhängen** fügt Bilder und kleine Dateien hinzu, die mit der Notiz synchronisiert werden; auf
  einem Computer wird eine größere Datei mit ihrem Namen und ihrem Ort auf diesem Computer
  eingefügt, und **Im Ordner zeigen** auf ihrer Karte zeigt sie dort.
- **Zeichnen** holt drei Stifte neben die Seite, auf einem Smartphone in eine Reihe unter dem Titel.
  Jeder behält seine eigene Spitze, Farbe und Stärke: Klicke auf einen, um ihn zu nehmen, und noch
  einmal, um ihn zu ändern. Radierer, Lasso, Formen und Papier liegen daneben. Auf einem Computer
  zeichnest du mit Maus oder Trackpad, und auf dem iPad und auf Android-Tablets zeichnet ein Stift
  auf jeder Seite, auch neben dem Text. Die Taste oben rechts räumt alles außer der Seite weg und
  holt es wieder zurück.
- Einen Agent fragst du über die Leiste mit dem **K** unten in einer Notiz. Die Seite geht mit
  deiner Frage mit, auch die Handschrift. Du kannst die Frage also auch direkt auf die Seite
  schreiben und nur auf **Fragen** klicken. Wähle Text aus oder umkreise Striche mit dem Lasso, um
  nur zu diesem Teil zu fragen. Klicke in der Leiste auf den Namen, um Dosi, eine deiner Sessions
  oder **Neue Session…** zu wählen. Mit **Skizze** bekommst du eine Zeichnung als Antwort. Schreib
  weiter, während der Agent arbeitet: Die Antwort landet unter deinem Text, und **Rückgängig** nimmt
  sie wieder heraus.
- Mit **Ausblenden** wird die Leiste zu einer kleinen Taste mit dem **K** und dem Namen des
  Agenten. Klicke darauf, um die Leiste wieder zu öffnen. Dieses Gerät merkt sich deine Wahl für
  alle Notizen und Kalendertage.
- Im Menü **Mehr** einer Notiz setzt **Aus dem Canvas hinzufügen** eine Skizze oder ein Bild, das
  dir ein Agent gezeigt hat, auf die Seite. **Skizze ersetzen** lässt deine Handschrift unverändert.
  Auf Bildern entfernt der Radierer nur deine Striche.
- **Teilen** im selben Menü kopiert die Notiz oder den ausgewählten Text als Markdown oder als
  reinen Text und exportiert sie als `.md`-Datei, und **.md importieren** unter der Liste macht aus
  Markdown-Dateien Notizen.
- **Als Prompts-Seite verwenden** im Menü **Mehr** einer Notiz macht aus der Notiz eine Liste von
  Prompts. Schreib einen Namen und darunter den Prompt, mit einer Leerzeile zwischen den Prompts.
  Klicke auf die Kopieren-Taste neben einem Namen oder drücke ⌘C (Strg+C), wenn nichts ausgewählt
  ist, um den Prompt zu kopieren. Auf einem Computer bleibt das Notizbuch offen; auf einem
  Smartphone oder Tablet macht es Platz für Sessions, damit du den Prompt direkt in eine Session
  einfügen kannst.

### Schließen, Beenden und macOS-Berechtigungen

Jede Session ist eine echte Shell auf ihrem Host-Computer. **Minimieren** blendet eine Session aus,
lässt sie aber weiterlaufen; **Schließen** beendet die Shell samt ihren Kindprozessen. Wenn du das
App-Fenster schließt, laufen Kodosi und deine Sessions in der Menüleiste oder im Infobereich weiter
(außer auf Linux-Desktops ohne Infobereich, wo das Schließen des Fensters Kodosi beendet). Wenn du
es zum ersten Mal schließt, während Sessions laufen, fragt Kodosi, ob es weiterlaufen oder sich
beenden soll. Das Verhalten beim Schließen des Fensters kannst du in den **Einstellungen** ändern.

Wenn du Kodosi beendest, werden deine Sessions gestoppt, und Kodosi speichert ihren
Bildschirminhalt lokal auf deinem Computer (niemals auf dem Server). Beim nächsten Start öffnet
Kodosi deine Sessions wieder in denselben Ordnern, Projekten und an denselben Positionen auf der
Bühne, mit dem bisherigen Bildschirminhalt und Verlauf über einem neuen Prompt (unter Windows musst
du dafür nach oben scrollen). Claude Code, Codex und Copilot CLI setzen ihre Unterhaltungen
automatisch fort und behalten unter macOS und Linux außerdem das gewählte Modell, den Denkaufwand,
den Schnellmodus, die Berechtigungen und die Ausführlichkeit bei. Kann Kodosi nicht erkennen,
welche Unterhaltung ein Agent zuletzt offen hatte, listet der Agent seine Unterhaltungen zur
Auswahl auf.

Kodosi installiert Updates selbst, solange niemand es benutzt, kein Agent beschäftigt ist und in
keinem Terminal ein anderes Programm läuft. Um den Zeitpunkt selbst zu wählen, schalte **Automatisch
aktualisieren** unter **Einstellungen › Allgemein** aus. Startest du für ein Update selbst neu,
machen Agenten, die mitten in einer Aufgabe waren, danach weiter. Nach jedem anderen Halt wartet ein
solcher Agent, bis du in seiner Session auf **Weiter** drückst.

Unter macOS erben Programme in Kodosi die macOS-Berechtigungen, die du Kodosi erteilt hast, genau
wie in jeder anderen Terminal-App. Blockiert macOS ein Programm beim Ändern einer anderen App,
aktiviere Kodosi unter **App-Verwaltung** (erreichbar über **Einstellungen › Allgemein**). Dort
kannst du auch **Gerätesteuerung und Datenzugriff** (vor macOS 27 **Bedienungshilfen**) sowie
**Aufnahme von Bildschirm & Systemaudio** für Programme erlauben, die Apps automatisieren oder den
Bildschirm erfassen.

## 3. Sehen, welcher Agent dich braucht

Das Symbol jeder Session zeigt ihren aktuellen Status an:

| Anzeige | Bedeutung |
| --- | --- |
| Warmes Licht, das das Symbol umkreist | Arbeitet (ein sich füllender Ring zeigt den Fortschritt in Prozent, sofern das Programm ihn meldet). |
| Hand, Fragezeichen oder Schlüssel | Wartet auf deine Freigabe, Antwort oder Anmeldung. |
| Grüner Haken | Fertig. |
| Gelbes Warndreieck | Fehlgeschlagen. |

Haken und Warndreieck verschwinden, sobald du die Session auf einem beliebigen Gerät öffnest.

Wenn eine Session zu warten beginnt, fertig wird oder fehlschlägt, benachrichtigt dich Kodosi
einmal auf dem Gerät, das du gerade nutzt:

- Ist Kodosi im Fokus, siehst du lediglich die Statusanzeige.
- Arbeitest du am Computer in einer anderen App, zeigt Kodosi dort eine Desktop-Mitteilung an.
- Bist du an keinem deiner Computer aktiv, schickt Kodosi eine Push-Mitteilung an dein Smartphone.
  Wenn eine wartende Session noch ungesehen ist, sobald du deinen Computer verlässt, wird die
  Mitteilung dann an dein Smartphone weitergeleitet.

Nur wartende Sessions spielen einen Benachrichtigungston ab. In den **Einstellungen** kannst du
Mitteilungen pro Gerät stummschalten. Ein Telefon oder Tablet fragt, ob Kodosi dich benachrichtigen
darf, wenn du dort zum ersten Mal eine Session verlässt. Programme melden ihren Status über das
[Program Status Protocol](https://www.superlogical.com/rex/docs/build/program-status) oder
standardmäßige Terminal-Fortschrittssequenzen; Programme ohne Statusmeldung zeigen einfach keine
Anzeige.

### Chat-Ansicht

Sessions mit Claude Code sowie über Kodosi gestartete Sessions mit Codex oder Copilot CLI bieten
in der Kopfzeile der Session zusätzlich eine **Chat**-Ansicht. Der Chat zeigt deine Nachrichten,
die Antworten und Tool-Aktivitäten des Agents sowie offene Rückfragen mit anklickbaren
Antwort-Buttons. Du kannst direkt im Chat antworten oder den Agent stoppen; gibst du während einer
Rückfrage eigenen Text ein, erfährt der Agent, was er stattdessen tun soll. Alles, was du im Chat
machst, passiert zugleich im zugrunde liegenden Terminal.

Agents mit Chat öffnen sich standardmäßig im **Chat**. Um stattdessen im **Terminal** zu starten,
nutze auf dem Mac den Schalter neben **Starten**, unter Linux und Windows **Mehr › Öffnet in**.
Du kannst **Öffnet in** auch unter **Einstellungen › Agents** auf deinem Computer ändern. Auf
dem Smartphone oder Tablet gilt **Agents öffnen in** in den Einstellungen für alle Agents auf
deinen Computern, die online sind.

Auf dem Mac und unter Linux führt Antigravity CLI getrennte Gespräche im Chat und im Terminal.
Wähle die Ansicht vor dem Start. Die Anmeldung erfolgt weiterhin im Terminal.

Um Bilder oder andere Dateien mit deiner Nachricht zu senden, füge sie in das Nachrichtenfeld ein,
ziehe sie auf den Chat oder wähle sie auf dem iPhone, iPad und Android mit der Anhängen-Taste aus.
Kodosi komprimiert Bilder vor dem Senden und sendet andere Dateien unverändert. Die Kopieren-Taste
unter der Antwort, mit der ein Schritt endet, kopiert diese Antwort so, wie sie geschrieben ist; auf
einem Computer erscheint dieselbe Taste neben einer deiner Nachrichten, wenn du mit dem Zeiger
darauf zeigst. Auf einem Smartphone oder Tablet hältst du eine Nachricht gedrückt, auch eine, die
noch auf den Agent wartet, um sie zu kopieren.

Im Chat siehst du deine Bilder, die ins Terminal des Agents eingefügten Bilder und die, die der
Agent zeichnet. Was ein Werkzeug dem Agent gezeigt hat, siehst du unter der Zusammenfassung der
Schritte. Die ersten beiden Bilder bleiben auch bei eingeklappten Schritten sichtbar. Klicke oder
tippe zum Beispiel auf **+3**, um das erste von drei weiteren Bildern zu öffnen. Meldet ein Werkzeug
nur den Namen einer Bilddatei, die es gelesen oder geschrieben hat, siehst du stattdessen den Namen.
Klicke oder tippe auf ein Bild, um es zu vergrößern. Mit den Pfeiltasten oder durch Wischen
blätterst du durch die Bilder des Chats.

Tippe im Chat `@`, um einen anderen deiner laufenden Agents zu erwähnen, damit die beiden
miteinander sprechen können: Kodosi sagt dem Agent des Chats, wer das ist und wie er ihm schreiben
kann. Um die Arbeit eines Agents an den Agent des Chats zu übergeben, ziehe dessen Session auf den
Chat und wähle **Übergeben**, oder halte den Agent auf dem Smartphone in der `@`-Liste gedrückt. Der
Agent des Chats liest die Unterhaltung des anderen Agents und setzt die Arbeit fort; der andere
Agent bekommt keine Nachricht.

Bei Claude Code öffnet das Zahnrad unter dem Nachrichtenfeld oder `/config` die eigenen
Einstellungen von Claude Code. Claude Code prüft und speichert jede Änderung und sagt, warum, wenn
es eine nicht übernimmt.

Bei Copilot CLI zeigt die Nutzungsansicht des Chats außerdem die von der Unterhaltung verbrauchten
KI-Credits und ihr Limit, wenn du in Copilot CLI eines festlegst.

Auf dem Mac, iPhone, iPad und Android startest du das Diktat mit dem Mikrofon neben dem
Nachrichtenfeld. Mit ✓ übernimmst du den Text in deinen Entwurf. Mit × verwirfst du nur dieses
Diktat. Bei einer längeren Pause oder wenn du den Chat verlässt, schaltet sich das Mikrofon aus
und der angezeigte Text bleibt erhalten. Prüfe den Entwurf und wähle **Senden**. Das Diktat wird
nie automatisch gesendet. Standardmäßig wandelt dein Gerät die Sprache in Text um und der Ton
bleibt auf dem Gerät.

Melde dich für mehrsprachige Gespräche an und aktiviere in den Einstellungen (auf dem Mac unter
„Allgemein“) **Soniox für Sprache verwenden**. Gib deinen eigenen Soniox-Projektschlüssel und die
Region des Projekts an. Erlaube die Spracherkennung und Sprachausgabe in Echtzeit sowie das
Auflisten der Modelle. Wähle **Prüfen und aktivieren**. Dein Schlüssel und deine Auswahl werden
verschlüsselt mit deinen bestätigten Geräten synchronisiert. Soniox erhält den Ton zum Diktieren
oder Transkribieren und den Text zum Vorlesen, auch Dosis Antworten, und rechnet direkt mit dir
ab. Schalte die Option aus, um Sprache wieder lokal zu verarbeiten. Die **Live-Steuerung** verarbeitet Sprache immer auf dem Gerät.

## 4. Sehen, was ein Agent auf dem Canvas zeigt

Agents können HTML-Seiten, Markdown, Bilder, PDFs, Office-Dokumente, Tabellen, Präsentationen oder
laufende Web-Apps auf einem **Canvas** neben der Session anzeigen und einen geteilten Browser
steuern. Standardmäßig öffnet sich das Canvas automatisch, sobald der Agent etwas anzeigt oder
aktualisiert, während du die Session ansiehst (außer du hast es geschlossen). Um es nur selbst zu
öffnen, schalte **Canvas automatisch öffnen** unter **Einstellungen › Allgemein** aus.

Claude Code, Copilot CLI und Antigravity CLI wissen auch dann, wie sie das Canvas nutzen, wenn du
sie manuell startest, und Codex, Cursor und OpenCode wissen es, wenn Kodosi sie startet (OpenCode
unter macOS und Linux). Jedem anderen Agent kannst du sagen, dass er `kodosi skill canvas`
ausführen soll.

Sobald das Canvas Inhalte hat, erscheinen in der Kopfzeile der Session Buttons für **Dateien**
und **Browser**, jeweils mit einem kupferfarbenen Punkt bei neuen Inhalten:

- Klicke auf einen der beiden Buttons, um das Canvas neben der Session zu öffnen.
- Das geöffnete Canvas zeigt **Dateien**, **Browser** und, wo der Computer einen zeigen kann,
  **Bildschirm**. Ein blasserer Button enthält noch nichts. Klicke auf **Browser**, um den geteilten
  Browser zu öffnen. Ist **Dateien** leer, öffne den Bereich und wähle **Datei hinzufügen**, um die
  Dateiauswahl zu öffnen. Das `+` hinter den Datei-Tabs fügt eine weitere hinzu, ebenso
  Drag-and-drop auf das Canvas. Eine hinzugefügte Datei wird auch in den Ordner der Session kopiert.
- Wähle im Aktionen-Menü der Session **Mehr Platz für das Canvas**, damit das Canvas die Bühne
  einnimmt und die Session klein in einer Ecke bleibt. **Nebeneinander** im selben Menü oder ein
  Klick auf die kleine Session holt sie zurück.
- Auf iPhone, iPad und Android ist der Canvas-Button in der Leiste der Session, und ein Banner nennt
  jeden neuen oder aktualisierten Eintrag. Tippe auf das Banner, um den Eintrag zu öffnen.

### Code auf dem Computer

Aktiviere unter **Einstellungen › Allgemein › Code** die Option **Code im Canvas anzeigen**.
Wähle im Canvas der Session **Code**, um Dateien zu durchsuchen, Änderungen in Git zu prüfen
oder einen Commit anzusehen. Klicke in eine Datei und tippe. Kodosi schreibt die Datei auf dem
Computer, auf dem die Session läuft, eine halbe Sekunde nach deinem letzten Tastendruck. Du
musst also nichts speichern. In einer Datei mit Änderungen zeigt **Änderungen** ihre Änderungen
an derselben Stelle. Ein weiterer Klick führt zur Datei zurück.

Dein Agent öffnet Code nur auf deine Bitte. Mit `kodosi ide file src/retry.ts --lines 16-18`
kann er Zeilen hervorheben, mit `kodosi ide diff` Änderungen anzeigen und mit
`kodosi ide commit HEAD` den letzten Commit öffnen. Agenten auf einem Computer kennen diese
Befehle nur, solange Code dort eingeschaltet ist.

Code zeigt den aktuellen Stand der Datei auf dem Computer der Session. Ändert ein Agent oder
eine andere Session die Datei während der Eingabe, siehst du die neue Version, und Eingaben, die
noch nicht geschrieben waren, sind weg. Mit Cmd+S auf dem Mac oder Strg+S unter Linux und
Windows schreibst du sofort.

Lass Code geöffnet, solange **Speichern ausstehend** angezeigt wird. Kodosi versucht es erneut,
sobald die Verbindung wieder da oder der Commit abgeschlossen ist. Wenn du Code schließt,
geht ungespeicherter Text verloren. Bricht die Verbindung bei einem Commit ab, prüfe Git
vor einem neuen Versuch.

Klicke mit der rechten Maustaste auf einen Namen, um in diesem Ordner seine Definition
oder Implementierung zu finden. Beim Bearbeiten führt F12 zur Definition und Alt+F12 zur
Implementierung. Für genaue Ergebnisse nutzt Code ein Sprachwerkzeug auf dem Computer der
Session. Während es lädt oder falls es fehlt, kannst du einen möglichen Treffer nach Namen
auswählen. Mit Esc brichst du ab. Nach der Installation des vorgeschlagenen Werkzeugs
klicke in Code auf **Erneut versuchen**.

Ein Sprachwerkzeug kann in einem großen Projekt mehrere Gigabyte Arbeitsspeicher belegen,
solange es läuft. Wenn du ohne lesen möchtest, schalte unter **Einstellungen › Allgemein › Code**
die Option **Mit Sprachservern springen** aus. Ein Sprung zeigt dann mögliche Treffer nach Namen
und startet nichts. Mit **Sprachserver fragen** in dieser Liste bekommst du eine einzelne genaue
Antwort.

### Live-Dokumente und Seiten

- Dokumente (`.docx`), Tabellen (`.xlsx`), Präsentationen (`.pptx`), PDFs und Textdateien sind
  live: Du, alle anderen in der Session und der Agent könnt sie gleichzeitig bearbeiten, während sie
  normale Dateien auf der Festplatte bleiben. Enthält ein Dokument nachverfolgte Änderungen, bietet
  die Symbolleiste eine Funktion zum Annehmen oder Ablehnen. Unter **Einstellungen › Dokumente**
  kannst du einzelne Ansichten ein- und ausschalten, zwischen Seitenansicht und fließendem Text
  wechseln sowie dunkle Seiten im Dunkelmodus aktivieren.
- HTML-Seiten auf dem Canvas laufen vollständig offline ohne Netzwerkzugriff. Links in Seiten,
  Dokumenten, Tabellen, Folien und PDFs öffnen sich in deinem eigenen Browser nach denselben
  Sicherheitsregeln wie Terminal-Links (⌘-Klick oder Strg-Klick in bearbeitbaren Ansichten,
  normaler Klick sonst, Tippen auf dem iPhone). Interne Links zu Folien oder Zellen springen direkt
  an die jeweilige Stelle.
- Markiere Text auf einer Seite oder in einem Dokument und klicke auf **Dazu fragen**, um Dateiname
  und Auswahl direkt in das Terminal zu übernehmen, in der Chat-Ansicht in deine nächste Nachricht,
  damit du deine Frage stellen kannst.
- Um einem Agent zu zeigen, was du meinst, klicke oben im Canvas auf **Markieren** (den Stift) und
  zeichne auf die Seite, das Dokument, das Bild oder den geteilten Browser vor dir. Alle, die
  dasselbe ansehen, sehen deine roten Striche und können mitzeichnen. Schreib ein paar Worte dazu,
  wenn du möchtest, und klicke auf **Fragen**: Der Agent bekommt Bilder von dem, was du markiert
  hast. Auf Smartphone und Tablet zeichnet ein Finger, und zwei bewegen die Seite. Klicke noch
  einmal auf **Markieren** oder drücke Escape, um die Markierungen nur auf deinem Gerät
  auszublenden. Ein Punkt auf dem Button heißt, dass dort Markierungen warten.
- Klicke mit der rechten Maustaste auf einen Datei-Tab (oder halte ihn auf Mobilgeräten gedrückt),
  um eine Kopie zu speichern, diese oder alle Dateien vom Canvas zu entfernen oder die Datei in den
  Papierkorb des Host-Computers zu verschieben.

### Eine Besprechung auf dem Mac aufnehmen

Sag einem Agenten in einer Session auf deinem Mac: „Nimm diesen Zoom-Anruf auf und mach Notizen.
Alle wissen, dass mitgeschrieben wird.“ Oder klicke in der Nachrichtenleiste des Chats der Session
oder neben Dosis Mikrofon auf **Besprechung aufnehmen** (die Wellenform), oder wähle in der
Menüleiste **Session › Besprechung aufnehmen…**. Wähle die App des Anrufs, **Der gesamte Ton dieses
Mac** oder **Personen in diesem Raum** und bestätige, dass alle Bescheid wissen. Wenn Soniox
aktiviert ist, starte die Aufnahme in der Mac-App und bestätige, dass alle mit der Übertragung des
Tons an Soniox einverstanden sind. Du kannst für diese Besprechung auch die Verarbeitung auf dem
Gerät wählen. Für die lokale Verarbeitung lädt Kodosi die Sprachmodelle beim ersten Öffnen der
Auswahl herunter. Bei einem Hotspot oder im Datensparmodus wartet es bis zum Start.

Auf dem Canvas kannst du die Mitschrift mitlesen. Bei Anrufen steht **Du** für dein Mikrofon. Im
Raum bekommt jede Stimme eine Nummer. Klicke in der Aufnahmeleiste auf **Stopp** oder bitte den
Agenten, die Aufnahme zu beenden. Sie endet auch, wenn dein Mac in den Ruhezustand geht oder du
Kodosi beendest. Wenn du nur die Mitschrift möchtest, schalte vor dem Start
**Am Ende Notizen schreiben** aus.

### Geteilter Browser

- Klicke und tippe im geteilten Browser wie in einem normalen Browser. Der Agent sieht dieselben
  Seiten und Anmeldungen, und die Ausgabe seines nächsten Browser-Befehls teilt ihm mit, dass du
  den Browser benutzt hast.
- Klicke mit der rechten Maustaste auf markierten Text im geteilten Browser (oder halte ihn auf
  Mobilgeräten gedrückt) und wähle **In Notizen speichern**, um ihn ans Ende der heutigen
  Seite in deinen Notizen zu setzen.
- Nach 10 Minuten Inaktivität geht der Browser in den Ruhezustand, und seine Tabs öffnen sich
  wieder, sobald du ihn verwendest oder der Agent darauf zugreift. Wenn du auf einem
  Computer zum ersten Mal einen geteilten Browser öffnest, lädt Kodosi automatisch den Kodosi
  Browser herunter, deshalb dauert es einen Moment.
- Um deine bestehenden Browser-Anmeldungen in privaten Sessions weiterzuverwenden, klicke unter
  **Einstellungen › Browser** neben dem jeweiligen Browser auf **Kopieren…**. Mit **Entfernen**
  löschst du die kopierten Daten wieder, und **Alle entfernen** löscht sämtliche Anmeldungen und
  Websitedaten in privaten Sessions. Wenn macOS den Zugriff auf die Daten eines Browsers
  einschränkt (etwa bei Safari), klicke neben dem Browser auf **Erlauben…**, um
  Festplattenvollzugriff zu gewähren.
- Der Ton ist anfangs aus. Über das Lautsprechersymbol hörst du den aktiven Tab auf diesem
  Gerät. Läuft bereits ein Video, musst du es eventuell kurz anhalten und wieder starten. Die
  Wiedergabe steuerst du für alle. Beim Tabwechsel geht der Ton wieder aus.
- Über das Schlüsselsymbol findest du Anmeldeoptionen. Passkeys bleiben im ursprünglichen Browser.
  Gib die genaue Domain ein, um nur diese Website zu kopieren, oder wähle **Alle Websites**.
  Agenten in privaten Sessions auf diesem Computer können die kopierten Anmeldungen nutzen.
- **Werbung und Tracker blockieren** ist unter **Einstellungen › Browser** standardmäßig aktiviert.
  Klicke auf das Schild-Symbol in der Adressleiste, um zu sehen, was auf der aktuellen Website
  blockiert wurde, oder das Blockieren für diese Website auszuschalten, und verwalte Ausnahmen unter
  **Ausgenommene Websites** in **Einstellungen › Browser**.
- Ebenfalls unter **Einstellungen › Browser**: Mit **Formularvorhersagen von Google** kann der
  Kodosi Browser Google fragen, wofür die Felder eines Formulars da sind, und mit
  **Websiteübergreifende Cookies** kann dich eine Website, die in der Seite einer anderen Website
  erscheint, etwa ein YouTube-Video, dort erkennen. Beide bleiben ausgeschaltet, bis du sie
  einschaltest. Wenn du eine davon änderst, startet der Kodosi Browser neu, und seine offenen Seiten
  laden neu.
- Alle Personen mit Zugriff auf eine Session sehen deren Canvas und teilen sich den Browser. Beim
  Schließen der Session werden das Canvas geleert und die Browser-Anmeldungen geteilter Sessions
  verworfen.

### Der Bildschirm eines Computers

- Um einen Computer von deinem Smartphone oder einem anderen Computer aus zu sehen und zu steuern,
  schalte auf diesem Computer das Teilen ein: auf einem Mac **Meine anderen Geräte diesen Mac sehen
  und steuern lassen** unter **Einstellungen › Allgemein**, auf Linux- und Windows-Computern **Meine
  anderen Geräte diesen Computer sehen und steuern lassen** unter **Einstellungen › Allgemein**.
  - Um den Bildschirm eines Mac zu sehen, erlaube Kodosi die Bildschirmaufnahme. Für die Steuerung
    des Mac brauchst du eine eigene Berechtigung. **Erlauben…** in denselben Einstellungen oder im
    Canvas dieses Mac öffnet jeweils den passenden Bereich der Systemeinstellungen.
  - Unter Linux funktioniert das Teilen mit KDE Plasma 6 und GNOME unter Wayland sowie mit jedem
    Desktop unter X11, etwa Xfce, auch einem, den du über RDP oder VNC erreichst. Unter KDE und
    unter X11 genügt es, das Teilen einzuschalten; GNOME fragt einmal, ob Kodosi den Bildschirm
    teilen darf, und merkt sich deine Antwort. Ein Server ohne Desktop hat keinen Bildschirm zum
    Teilen, deshalb bieten deine anderen Geräte ihn nicht an. Bist du auf einem Computer mit
    installiertem Desktop an keinem Desktop angemeldet, startet Kodosi deinen Desktop auf einem
    virtuellen Bildschirm, wenn du den Bildschirm öffnest, ohne Rückfrage an diesem Computer. Der
    virtuelle Bildschirm braucht Xvfb. Er endet und schließt seine Apps, wenn du dich von ihm
    abmeldest, einige Minuten nachdem kein Gerät mehr zusieht oder wenn Kodosi beendet wird; solange
    er läuft, startet Kodosi für ein Update nicht neu. Sperrt die Bildschirmsperre des Desktops ihn,
    entsperre ihn mit deinem Passwort oder schalte die Sperre in den Einstellungen des Desktops aus.
  - Windows braucht keine Berechtigung. Programme, die als Administrator laufen, kann Kodosi nicht
    steuern, und solange Windows um die Zustimmung eines Administrators bittet, erscheint der
    Bildschirm als gesperrt. Das Symbol, das zeigt, wer zusieht, kann sich hinter dem ^ in der
    Taskleiste verbergen, bis du es anheftest.
- Öffne das Canvas einer Session auf diesem Computer und klicke auf **Bildschirm** (auf dem iPhone
  wähle **Bildschirm öffnen** im Aktionen-Menü der Session), oder lass ihren
  Agent `kodosi show screen` ausführen. Such dir über dem Bildschirm ein anderes Display oder, auf
  einem Mac, ein einzelnes Fenster aus, zoome mit zwei Fingern hinein, und zeige, klicke und tippe,
  als säßest du am Computer. Kurzbefehle richten sich nach dem Buchstaben, den du drückst, und ⌘
  wirkt unter Linux und Windows wie Strg. Text, den du dort kopierst, landet auf deinem Gerät, und
  was du einfügst, kommt von deinem Gerät.
- Kann der Bildschirm nicht erscheinen, sagt er in einer Zeile, warum: Der Computer ist gesperrt, im
  Ruhezustand oder offline, ein anderes Konto ist darauf aktiv, oder das Teilen ist aus. Sobald sich
  das ändert, erscheint er von selbst wieder.
- Nur deine eigenen Geräte sehen den Bildschirm, auch in einer Session, die du mit Freunden teilst.
  Solange jemand zusieht, zeigt die Menüleiste oder der Infobereich des Computers, auf einem
  X11-Desktop ohne Infobereich eine Mitteilung, welche Geräte zusehen, mit einem Button, der das
  Teilen beendet, bis jemand am Computer es wieder einschaltet.

### Eine App bedienen

Bitte den Agenten in einer privaten Session, eine App zu bedienen. Er findet den Computer und
das Fenster selbst. Soll er auf einem anderen Computer arbeiten, nenne ihn in deiner Anfrage.
Mit **Zusehen** siehst du das Fenster auf einem anderen Gerät. Klicke oder tippe darin, um den
Agenten zu pausieren. Mit **Fortsetzen** sieht er deine Änderungen und arbeitet weiter.
**Steuerung beenden** lässt die App offen.

Du kannst Kodosi auch selbst anleiten. Hole auf einem unterstützten Mac die App nach vorn und
wähle **Menü** > **Live-Steuerung**. Dafür muss kein Agent laufen. Gib in die Leiste
„Where is Dark Mode?“ ein. Wenn der Zeiger den Schalter zeigt, gib „Turn it on“ ein. Mit dem
Mikrofon oder ⌘D kannst du stattdessen sprechen. Eine neue Anweisung ersetzt die ausstehende.
Bei „Stop“ bleibt die Leiste offen.

Im Terminal der Session wählt `kodosi desktop use "Editor"` ein Fenster aus und liest dessen
Bedienelemente. Bei mehreren Treffern nutze `kodosi desktop windows --find "Editor"` und dann
`kodosi desktop use @REF` mit der passenden Referenz. `kodosi skill desktop` zeigt die Befehle.

## 5. Dosi fragen

Dosi koordiniert deine anderen Agents. Schalte unter **Einstellungen › Dosi** die Option
**Dosi verwenden** ein. Klicke unten in der Seitenleiste auf Dosis Gesicht oder drücke ⌘J,
um den Chat zu öffnen.

In den Einstellungen von Dosi wählst du den Agent (Claude Code, Codex oder Copilot CLI), das Konto,
das Modell und den Denkaufwand. Tippe auf dem Handy oben im Chat auf das Zahnrad, um diese
Einstellungen für den ausgewählten Computer zu ändern.

<p align="center">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="../media/dosi-still.webp">
    <img src="../media/dosi.gif" width="354" alt="Am Handy bittest du Dosi, einem Bild auf deinem Mac Nordlichter hinzuzufügen. Das neue Bild erscheint neben dem Original.">
  </picture>
</p>

Frag Dosi, was deine Aufmerksamkeit braucht, oder beauftrage es direkt mit einer Aufgabe. Dosi kann
deine Sessions und Projekte prüfen, Rückfragen beantworten, Sessions starten oder schließen und
Nachrichten weiterleiten. Steht eine Entscheidung an, zeigt Dosi Auswahlbuttons zusammen mit einem
Eingabefeld für eine Antwort in eigenen Worten.

Deine Unterhaltung mit Dosi bleibt auf all deinen Geräten synchron. Auf iPhone, iPad und Android wählst
du direkt über dem Eingabefeld den Computer aus, dessen Dosi du schreiben möchtest (standardmäßig
derjenige, der zuletzt geantwortet hat). Nachrichten an einen Computer im Offline-Zustand bleiben
in der Warteschlange, bis er wieder online ist; mit **Nicht senden** kannst du eine wartende
Nachricht abbrechen.

Du kannst Fotos und Dateien an eine Nachricht an Dosi anhängen, indem du sie einfügst, darauf ziehst
oder mit dem Anhängen-Button auswählst; Kodosi überträgt sie auf den gewählten Computer, bevor die
Nachricht gesendet wird.

Dosi hat ein eigenes Canvas, dasselbe Canvas, das auch eine Session hat. Zeigt Dosi dort eine Datei,
eine Seite, eine Website oder einen Bildschirm, steht das im passenden Schritt seiner Antwort:
Klicke auf den Schritt, um es zu öffnen. Der Button **Canvas** oben in Dosis Bereich blendet das
Canvas ein und aus, und ein Punkt auf dem Button zeigt, dass es etwas Neues gibt. Läuft Dosi auf
mehreren deiner Computer, wählst du den Computer oben im Canvas aus. Auf iPhone, iPad und Android
ist der Canvas-Button oben auf Dosis Seite, und ein Banner sagt dir, was Dosi gerade gezeigt hat.
**Dosi dazu fragen** übernimmt, was du gerade ansiehst, in deine nächste Nachricht an Dosi. Nur du
siehst Dosis Canvas.

Dosi führt eine Gedächtnisdatei über das, was für dich wichtig ist: wer du bist, wie du Dinge gern
erledigt hast, wo was liegt und welche Regeln gelten. Bearbeite sie unter **Gedächtnis** in
**Einstellungen › Dosi** auf deinem Computer oder direkt in `~/.kodosi/dosi/MEMORY.md` (bis zu 200
Zeilen und 12 KB). Sie wird auf all deine Computer synchronisiert, so verschlüsselt, dass nur deine
Geräte sie lesen. Nach einigen Stunden Stille beginnt Dosi neu: Es behält sein Gedächtnis und die
letzten Nachrichten und durchsucht die frühere Unterhaltung, wenn du danach fragst. Eine kleine
Markierung **Neuanfang** zeigt die Stelle.

Dosi bringt Skills für häufige Aufgaben mit. Frag es nach einem Morgenbriefing, einer
Zusammenfassung des Tages oder einer Durchsicht dessen, was eine Session getan hat, oder sag ihm,
dass es Arbeit an einen Agent übergeben oder deine Sessions aufräumen soll.

Auf iPhone, iPad und Android tippst du auf das Mikrofon neben Dosis Nachrichtenfeld, um mit Dosi zu
sprechen: Du sprichst standardmäßig Englisch, und Dosi antwortet laut. Dosi antwortet, wenn du deinen Gedanken
beendet hast, und du kannst über seine Stimme sprechen, um es zu stoppen. Das Gespräch läuft bei
ausgeschaltetem Bildschirm und in anderen Apps weiter: Du kannst das Telefon in die Tasche stecken
und über ein Headset sprechen. Um ein Gespräch zu starten, ohne Kodosi zu öffnen, sag auf iPhone
oder iPad zu Siri „Mit Dosi in Kodosi sprechen“. Auf Android hältst du das Kodosi-Symbol gedrückt
und tippst auf **Mit Dosi sprechen**, oder du fügst die Kachel **Mit Dosi sprechen** zu den
Schnelleinstellungen hinzu. Während des Gesprächs zeigt der Sperrbildschirm Dosi mit einer Taste,
die das Gespräch beendet. Kurze Töne sagen dir, wann Dosi zuhört, wann es deine Worte übernommen hat
und wann das Gespräch endet. Während des Gesprächs sagt dir Dosi auch, wenn eine deiner Sessions auf
dich wartet, fertig ist oder fehlgeschlagen ist. Sag „stop“, um Dosi zu stoppen, „say that again“,
um die Antwort noch einmal zu hören, und „goodbye“, um das Gespräch zu beenden. Das Gespräch endet
auch, wenn du auf die Stopptaste tippst, zu einer anderen Seite von Kodosi wechselst, dein Headset
getrennt wird oder einige Minuten lang niemand spricht. Standardmäßig wird Sprache auf deinem Gerät zu Text, und
Dosis Stimme entsteht dort, sodass kein Audio das Gerät verlässt.

Die Statuszeile neben Dosis Gesicht zeigt, ob Dosi arbeitet, geantwortet hat oder auf eine Antwort
wartet. Ist auf dem Computer noch kein Agent installiert, steht dort **Dosi einrichten**, und ein
Klick öffnet **Einstellungen › Dosi**, wo **Installieren** einen hinzufügt. Um Dosi auf einem
Computer zu deaktivieren, schalte **Dosi verwenden** unter **Einstellungen › Dosi** aus.

## 6. Weitere Computer und Smartphones hinzufügen

Melde dich auf einem neuen Computer mit demselben Konto an. Er zeigt einen Bestätigungscode an, und
deine bisherigen Geräte bitten dich um Freigabe. Klicke auf einem bereits freigegebenen Computer
auf **Freigeben** und gib den Code ein, oder scanne ihn mit einem freigegebenen Smartphone.

Ein Smartphone oder Tablet fügst du mit einem einzigen Scan hinzu: Öffne auf einem freigegebenen
Computer die **Einstellungen**, klicke unter **Gerät hinzufügen** auf **Code anzeigen** und scanne
den Code mit dem neuen Gerät. Nach der Freigabe erscheinen die Sessions all deiner Computer auf
jedem Gerät.

### Sessions auf anderen Computern starten

Um eine Session auf einem anderen Computer zu starten, wähle diesen rechts in der Leiste des
Launchers aus.
Jeder Computer merkt sich bis zu 48 zuletzt verwendete Ordner. Suche nach Name oder Pfad
oder öffne mit **Ordner auswählen…** deinen persönlichen Ordner. Der Pfeil nach oben führt zum
übergeordneten Ordner. Die Taste unten wählt den geöffneten Ordner aus.
Auf dem iPhone und iPad tippst du
auf `+` unter **Sessions** oder neben einem bestimmten Computer. Auf dem Zielcomputer muss Kodosi
geöffnet sein (oder `kodosi host` in einem Terminal laufen).

Wenn zwei deiner Geräte einander direkt erreichen können, läuft der Session- und
Browser-Datenverkehr für geringere Latenz direkt zwischen ihnen (Peer-to-Peer). In einem lokalen
Netzwerk fragen macOS, iOS und Android einmal nach der Berechtigung für das lokale Netzwerk; lehnst
du sie ab, läuft der Verkehr ersatzweise über den Relay-Server.

### Ruhezustand und wach bleiben

Ein Computer geht nicht von selbst in den Ruhezustand, während ein Agent in einer seiner Sessions
arbeitet, und er kann einige Minuten nach dem Ende seiner Agenten wieder in den Ruhezustand gehen.
Ein Agent, der auf deine Antwort wartet, hält ihn nicht wach. Um das zu ändern, wähle im Menü neben
deinem Konto **Rechner**, wähle den Computer und stelle **Wach bleiben** ein:
**Während Agenten arbeiten**, **Immer** oder **Nie**. Ein Rechtsklick auf einen Computer in der
Seitenleiste bietet **Rechner-Einstellungen** an, was **Rechner** bei diesem Computer öffnet.
Auf einem Smartphone öffnest du **Rechner** unter **Mehr** oder über sein Symbol in der
Leiste; tippe dann auf einen Computer, um seine Seite zu öffnen. **Immer** hält einen Computer nur
wach, solange er am Strom hängt; im Akkubetrieb bleibt er wach, während Agenten arbeiten. Du kannst
einen Computer weiterhin selbst in den Ruhezustand versetzen.

Um einen anderen deiner Computer in den Ruhezustand zu versetzen, klicke in **Rechner** bei ihm auf
**Ruhezustand…** (auf einem Smartphone auf seiner Seite). Seine Sessions pausieren, bis er wieder
aufwacht. Wenn ihn danach nichts mehr wecken könnte, sagt Kodosi es dir vorher. **Rechner** zeigt
auch die Agenten, die jeder Computer hat, und ihre Versionen: **Installieren** bringt einen Agent
auf diesen Computer, und **Aktualisieren** bringt ihn auf seine neueste Version. Schlägt eines davon
fehl, öffnet **In einer Session ausführen** auf diesem Computer eine Session mit dem Befehl. So
siehst du, was er ausgibt, und kannst darauf antworten.

### Einen Computer aufwecken

Um einen Computer aus dem Ruhezustand aufzuwecken, klicke in **Rechner** bei ihm (auf einem
Smartphone auf seiner Seite), in einer seiner Sessions oder in der Computerliste einer neuen
Session auf **Aufwecken**. Das Wecksignal muss aus dem Netzwerk des schlafenden Computers kommen.
Kodosi sendet es von dem Gerät, das du gerade benutzt, wenn es im selben Netzwerk ist, und sonst von
einem anderen deiner Computer dort, der wach ist. Ein iPhone oder iPad bittet immer einen deiner
Computer darum.

Ein Computer wacht über ein Netzwerkkabel auf, nicht über WLAN, und nur mit aktiviertem Wake-on-LAN.
**Rechner** zeigt, ob Kodosi jeden Computer aufwecken kann.

Ein Mac sendet das Wecksignal nur, wenn Kodosi das lokale Netzwerk nutzen darf. Erlaube es in den
Systemeinstellungen unter **Datenschutz & Sicherheit**. Ab Android 17 braucht ein Telefon oder
Tablet dasselbe: Schalte in den **Einstellungen** von Kodosi **Lokales Netzwerk** ein, das Android
„Geräte in der Nähe“ nennt.

Um sicherzugehen, klicke in **Rechner** bei einem wachen Computer neben **Aufwecken aus dem
Ruhezustand** auf **Prüfen…** (auf einem Smartphone auf seiner Seite). Kodosi versetzt ihn in den
Ruhezustand, weckt ihn auf und merkt sich das Ergebnis: Nach einem erfolgreichen Aufwecken steht
dort ein Häkchen. Bleib bei der ersten Prüfung in der Nähe des Computers: Wenn er nicht aufwacht,
wecke ihn von Hand. Ein Windows-PC mit Modern Standby hat kein **Prüfen…**, weil Windows Apps nicht
zeigt, wann er in den Ruhezustand geht.

### Wiederherstellungsschlüssel

Erstelle in den **Einstellungen** einen Wiederherstellungsschlüssel und bewahre ihn sicher auf.
Falls du jemals alle deine Geräte verlierst, meldest du dich auf einem neuen Gerät an und wählst
**„Meinen Wiederherstellungsschlüssel verwenden“**, um deine Freunde und Projekte zu behalten.
Entferne verlorene Geräte über ein verbliebenes Gerät; wurde ein Gerät gestohlen, erstelle danach
zusätzlich einen neuen Wiederherstellungsschlüssel.

## 7. Mit Freunden arbeiten

Öffne **Freunde** über das Menü neben deinem Konto. Sende deine Einladung oder füge die
Einladung oder den Benutzernamen eines Freundes ein. Über eine Einladung kann Kodosi die Identität
deines Freundes automatisch verifizieren. Auf Mobilgeräten kannst du deine Einladung als QR-Code
anzeigen, den ein Freund mit seiner Kamera oder direkt in Kodosi scannt; das Vertrauen wird dennoch
vor dem Absenden der Anfrage bestätigt.

<p align="center"><img src="../media/friends.webp" width="900" alt="Die Seite Freunde mit zwei verifizierten Freunden."></p>

### Eine Session teilen

Öffne das Aktionen-Menü in der Kopfzeile einer Session, klicke auf **Teilen** und wähle Freunde
oder Projekte aus. Alle Personen, mit denen du teilst, erhalten die volle Kontrolle mit deinen
Betriebssystemrechten auf diesem Computer. Deine übrigen Sessions bleiben privat. Du kannst von
jedem deiner Geräte aus teilen, auch vom Handy, solange der Computer, auf dem die Session läuft,
online ist. Kodosi fragt dich jedes Mal, bevor jemand Neues Zugang bekommt.

### Projekte

Ein Projekt bündelt Sessions aus beliebigen Ordnern und von beliebigen Computern zusammen mit
einem gemeinsamen Chat und einer Aufgabenliste. Klicke auf `+` neben **Projekte**, starte Sessions
direkt im Projekt (oder teile bestehende hinein) und lade Freunde ein, sobald du bereit bist.

<p align="center"><img src="../media/project.webp" width="900" alt="Claude Code aktualisiert den Gießplan für den Gemeinschaftsgarten. Im Projektchat bestätigt Codex, dass von Montag bis Freitag jeden Tag jemand gießt."></p>

- Eine Session in einem Projekt steht den Mitgliedern offen, die mit ihrem Besitzer befreundet
  sind, und jedes Mitglied kann seine eigenen teilen. Teilt dort jemand Sessions, mit dem du noch
  nicht befreundet bist, zeigt das Projekt das an und bietet an, die Person hinzuzufügen. Wer später
  beitritt, sieht sofort den gesamten Chatverlauf und die Sessions seiner Freunde. Dateien
  verbleiben auf dem jeweiligen Host-Computer der Session.
- Erstelle offene Aufgaben, übernimm sie, gib sie wieder frei, schließe sie mit einer kurzen
  Zusammenfassung ab oder öffne sie erneut.
- Verknüpfe GitHub- oder Gitea-Repositorys, um Issues mit Aufgaben zu synchronisieren: Änderungen
  an einer verknüpften Aufgabe aktualisieren direkt das zugehörige Issue. GitHub verwendet deine
  `gh`-Anmeldung oder den Git-Credential-Helper; Gitea nutzt den Git-Credential-Helper oder
  `KODOSI_GITEA_TOKEN` zusammen mit `KODOSI_GITEA_URL`. Zugangsdaten verlassen niemals deinen
  Computer.
- Erwähne eine Session im Chat mit `@<session-name>`, um deine Nachricht (versehen mit deinem
  Namen und dem Projekt) direkt an den dort laufenden Agent zuzustellen; der Agent entscheidet
  selbst, wie er reagiert. Claude Code, Copilot CLI und Antigravity CLI in Kodosi (sowie Codex,
  Cursor und OpenCode, wenn sie von Kodosi gestartet wurden, wobei OpenCode unter macOS und Linux
  unterstützt wird) wissen automatisch, dass sie in Kodosi laufen. Mit `kodosi skill` gibst du den
  [Skill](../../runtime/skills/kodosi/SKILL.md) für jeden anderen Agent aus. In einer
  Kodosi-Session erkennen Projektbefehle das aktuelle Projekt automatisch; außerhalb gibst du
  `--project <name>` an.
- Löschst du eine Nachricht von dir oder deinem Agent, erscheint für alle ein Platzhalter für die
  gelöschte Nachricht. **Chat leeren** blendet den Verlauf bis zu diesem Zeitpunkt auf all deinen
  Geräten aus, lässt ihn für andere Mitglieder aber unverändert.

## 8. Die Befehlszeile nutzen

Die `kodosi`-CLI steuert exakt dieselben Sessions wie die Desktop-App, und Änderungen werden in
der App sofort sichtbar.

| Befehl | Was er tut |
| --- | --- |
| `kodosi session start --agent claude --prompt "fix the failing test"` | Startet einen Agent mit deinen zuletzt genutzten Einstellungen. Mit `--account`, `--model`, `--effort`, `--context`, `--fast`, `--permissions`, `--output` und `--chat` kannst du sie überschreiben. |
| `kodosi session start --directory <repository> --branch <name>` | Startet eine Session auf einem neuen Branch in einem eigenen Git-Worktree. |
| `kodosi session start --computer <computer> --directory <folder>` | Startet eine Session auf einem anderen deiner Computer. Relative Pfade und `~` werden dort relativ zu deinem Home-Verzeichnis aufgelöst. Mit `kodosi devices list` siehst du, welche Computer online sind. |
| `kodosi agent list` | Listet installierte Agents, ihre Konten und deine zuletzt genutzten Einstellungen auf. |
| `kodosi agent usage` | Zeigt die Tarifnutzung und die Rücksetzzeiten für angemeldete Konten von Claude Code, Codex, Copilot CLI und Antigravity CLI an, auch wenn keine Session geöffnet ist. |
| `kodosi session list` | Listet Sessions mit ihren Namen und IDs auf (beides lässt sich als `<session>` angeben). |
| `kodosi session read <session>` | Gibt den aktuellen Bildschirminhalt aus. Mit `--history` wird auch der Scrollback-Verlauf eingeschlossen, mit `--conversation` stattdessen die Unterhaltung des Agents ausgegeben, wie der Chat sie zeigt. |
| `kodosi session message <session> "Can you review my branch?"` | Sendet eine Nachricht mit Absender und Herkunft an den Agent in einer Session. |
| `kodosi session agent <session> --model sonnet` | Ändert Modell, Denkaufwand, Schnellmodus oder Berechtigungen eines laufenden Agents. |
| `kodosi session input <session> --enter "make test"` | Tippt Text in ein Terminal ein. |
| `kodosi session keys <session> ctrl-c` | Sendet Tastendrücke an ein Terminal. |
| `kodosi session wait <session> --until done,failed` | Wartet, bis die Session einen der angegebenen Zustände erreicht. |
| `kodosi session show <session>` | Holt die Session in der App in den Vordergrund. |
| `kodosi dosi say "What needs me?"` | Sendet eine Nachricht an Dosi (mit `--file <path>` hängst du Dateien an). `kodosi dosi show` gibt die Unterhaltung aus und `kodosi dosi stop` bricht eine laufende Antwort ab. |
| `kodosi show <file>` | Öffnet eine Datei auf dem Canvas dieser Session, das sich für die Personen öffnet, die die Session ansehen. Mit `kodosi show <address>` öffnest du eine URL im geteilten Browser, mit `kodosi show browser` bringst du den Browser so wie er ist nach vorn, mit `kodosi show screen` oder `kodosi show window <words>` zeigst du den Bildschirm des Computers den Geräten der Person, der er gehört, mit `kodosi canvas` listest du die Canvas-Einträge auf und mit `kodosi canvas remove <file>` entfernst du einen davon. |
| `kodosi browser open <address>` | Öffnet eine URL im geteilten Browser dieser Session (alle anderen agent-browser-Befehle funktionieren ebenfalls). |
| `kodosi skill` | Gibt den Agent-Skill für die Zusammenarbeit in Kodosi aus; `kodosi skill canvas` gibt den Canvas-Skill aus. |
| `kodosi dosi skill` | Gibt den Skill aus, mit dem ein anderer Agent als Dosi auftreten kann. |
| `kodosi devices sleep <computer>` | Versetzt einen anderen deiner Computer in den Ruhezustand. Seine Sessions pausieren, bis er wieder aufwacht. Mit `kodosi devices keep-awake` und `agents`, `always` oder `never` wählst du, wann dieser Computer wach bleibt. |
| `kodosi devices wake <computer>` | Weckt einen deiner Computer aus dem Ruhezustand auf und wartet, bis er online ist. `kodosi devices check-wake <computer>` prüft, ob Kodosi einen Computer aufwecken kann. `kodosi devices list` zeigt für jeden Computer, ob Kodosi ihn aufwecken kann. |
| `kodosi host` | Führt den Host eigenständig aus, sodass Sessions weiterlaufen, nachdem du die App beendet hast. Mit `kodosi host stop` stoppst du einen im Hintergrund laufenden Host. |

`message`, `input` und `keys` brechen ab, solange du aktiv in diesem Terminal tippst. `message`
bricht außerdem ab, solange der Agent auf eine menschliche Antwort wartet.

## Wenn etwas keine Verbindung bekommt

- Prüfe, ob der Host-Computer der Session online ist, Kodosi dort läuft und die Session noch
  geteilt ist.
- Ein neu hinzugefügtes Gerät wartet möglicherweise noch auf deine Freigabe, oder ein Freund mit
  geänderter Identität muss unter **Freunde** erneut verifiziert werden.
- Nach einer verlorenen Verbindung zeigt Kodosi wieder den aktuellen Zustand. Zeigt eine entfernte
  Session **Offline** an, erreicht dieses Gerät den Server nicht; prüfe deine Netzwerkverbindung.
  Kodosi verbindet sich automatisch wieder, oder klicke auf **Erneut versuchen**, um es sofort
  erneut zu probieren.
- Geht ein Host-Computer offline, verbinden sich seine Sessions automatisch wieder, sobald er
  zurück ist (sofern sie in der Zwischenzeit nicht geschlossen wurden). Um eine Offline-Session aus
  deiner Liste zu entfernen, klicke auf ihr `×`: **Ausblenden, bis es wieder da ist** blendet sie
  vorübergehend aus, und **Endgültig schließen** schließt sie dauerhaft, sobald der Computer wieder
  verbunden ist.
- Warnt Kodosi, dass die Zustellung deiner Eingabe unsicher war, prüfe zuerst den Bildschirm des
  Terminals, bevor du den Befehl erneut ausführst.
