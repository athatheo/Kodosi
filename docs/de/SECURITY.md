# Sicherheit

[English](../SECURITY.md) · **Deutsch** · [Ελληνικά](../el/SECURITY.md) · [Español](../es/SECURITY.md) · [Français](../fr/SECURITY.md) · [Italiano](../it/SECURITY.md) · [日本語](../ja/SECURITY.md) · [한국어](../ko/SECURITY.md) · [简体中文](../zh-Hans/SECURITY.md)

Session-Datenverkehr und Projektinhalte werden von deinen Geräten Ende-zu-Ende-verschlüsselt, und
private Schlüssel verlassen deine Geräte nie unverschlüsselt. Das Backend vermittelt Verbindungen
und speichert verschlüsselte Projektdaten; es führt niemals Befehle aus und sieht nie ihren
Klartext. Das vollständige Bedrohungsmodell, die kryptografischen Verfahren und bekannte
Einschränkungen beschreibt das [Verschlüsselungsdesign](../CRYPTOGRAPHY.md) (Englisch). Weder das
Design noch die Implementierung wurden bisher von einer unabhängigen Stelle geprüft.

## Was Teilen erlaubt

Wenn du eine Session teilst, erhalten die Empfänger die volle Kontrolle mit deinen
Betriebssystemrechten auf diesem Computer. Teilst du eine Session in ein Projekt, können alle deine
Freunde in diesem Projekt darauf zugreifen, auch diejenigen, die später beitreten. Da eine geteilte
Session unter deinem Konto läuft, kann jede Person darin auch `kodosi` als du ausführen sowie
Dateien auf diesem Computer lesen und ändern. Teile Sessions daher nur mit Personen, denen du
diesen Computer anvertraust.

Kodosi schränkt nicht ein, was Beteiligte oder ihre Agents in einer geteilten Session oder einem Projekt
tun können. Wenn du einen Freund entfernst, wird der Zugriff auf deine Sessions sofort entzogen,
und ihr werdet gegenseitig aus den Projekten des jeweils anderen entfernt. Das Blockieren einer
Person hat dieselbe Wirkung und verhindert künftige Freundschaftsanfragen.

Bevor jemand Neues Zugang zu deinen Sessions oder Projekten bekommt, fragt Kodosi dich in der App
des Geräts, auf dem die Änderung beginnt, auch wenn der Befehl `kodosi` sie anfordert, zum Beispiel
für einen Agent. Das schützt vor Versehen und vor Agents; wer in einer Session tippt, die du
geteilt hast, handelt als du und kann diese Frage umgehen.

Jedes deiner freigegebenen Geräte kann alle deine Sessions steuern, bestimmen, mit wem sie geteilt
sind, neue Sessions auf deinen anderen Computern mit laufendem Kodosi starten, Dosi auf diesen
Computern schreiben und sein Canvas nutzen (wo Dosi mit demselben lokalen Zugriff handelt wie bei
direkter Nutzung am Computer). Das Entfernen eines Geräts entzieht ihm den Zugriff auf deine
Sessions und auf Dosi.

### Canvas und geteilter Browser

Alle Personen mit Zugriff auf eine Session können Dateien auf deren Canvas ansehen und bearbeiten
sowie den geteilten Browser nutzen. Melde dich in einem geteilten Browser daher nur bei Konten an,
die alle Beteiligten verwenden dürfen. Geteilte Sessions greifen niemals auf deine gespeicherten
Browser-Anmeldungen aus privaten Sessions zurück. Geteilte Sessions halten auch die Steuerung des
Werbeblockers von den Einstellungen deines Computers getrennt, sodass andere Teilnehmende deinen
Werbeblocker nicht ausschalten und deine ausgenommenen Websites nicht sehen können. Canvas-Dateien
sind reguläre Dateien auf dem Host-Computer.

Alle in der Session können den aktiven Tab hören. Auf jedem Gerät ist der Ton anfangs aus. Wenn
du ihn einschaltest, aktiviert Kodosi weder das Mikrofon des Hostcomputers noch erfasst es den Ton
anderer Apps.

HTML-Seiten und Live-Dokumentansichten laufen in einem isolierten Frame ohne Netzwerkzugriff, ohne
Dateizugriff und ohne dauerhaften Speicher. Ein geteilter Browser öffnet keinen Debug-Port. Agents
erreichen jedes seiner Fenster über einen lokalen Port, der alle ohne das geheime Token dieses
Fensters abweist. Websites im geteilten Browser können pro Aktion einer Person oder eines Agents
höchstens einen Download im Ordner der Session speichern und erhalten nur dann Zugriff auf deine
Zwischenablage, wenn du ausdrücklich kopierst.

Unter Linux rendert Kodosi Seiten nur dort, wo die Chromium-Sandbox laufen kann. Für Ubuntu liefert
Kodosi ein AppArmor-Profil mit, das der App, ihrem Renderer-Prozess und dem Kodosi Browser erlaubt,
die von der Chromium-Sandbox benötigten User-Namespaces anzulegen. Aus demselben Grund läuft der
geteilte Browser unter Linux nicht als root.

Die Kodosi-Apps enthalten den Kodosi Browser nicht im Paket. Wenn du auf einem Computer zum ersten
Mal einen geteilten Browser öffnest, lädt Kodosi ihn aus den Releases von Kodosi auf GitHub herunter
und prüft täglich im Update-Feed von Kodosi auf `updates.kodosi.com`, ob es Updates gibt. Downloads
werden nur akzeptiert, wenn der Update-Feed eine gültige Signatur des Kodosi-Updateschlüssels trägt
und der SHA-256-Wert der Datei mit dem Feed übereinstimmt.

### Was der Kodosi Browser an Google sendet

Der Kodosi Browser ist Chromium und ruft von sich aus diese Dienste von Google auf, aber keinen
davon mit deinen Cookies:

- Updates seiner Komponenten, etwa der Liste widerrufener Zertifikate: Ungefähr alle fünf Stunden
  fragt er bei `update.googleapis.com` nach neuen Versionen und lädt sie von den Download-Servern
  von Google herunter (zum Beispiel `edgedl.me.gvt1.com`). Er sendet die ID und Version jeder
  Komponente, seine eigene Version sowie Betriebssystem und Prozessor, aber keine Browserdaten.
- Safe Browsing: Er führt Listen gefährlicher Websites, die er von `safebrowsing.googleapis.com`
  bezieht, und sendet dabei nur den Stand seiner Listen. Passt die Adresse einer Seite zu einer
  Liste, sendet er die ersten 4 Bytes eines Hashwerts der Adresse, nie die Adresse selbst. Hält die
  Phishing-Prüfung, die er auf deinem Computer ausführt, eine Seite für Phishing, sendet er die
  Adresse dieser Seite zur Bestätigung an `sb-ssl.google.com`.
- Netzwerkzeit: Wenn er sich der Uhrzeit nicht sicher ist, fragt er `clients2.google.com`. Die
  Antwort zeigt ihm, ob das Zertifikat einer Website abgelaufen ist, auch wenn deine Uhr falsch
  geht. Die Anfrage enthält nichts über dich.

**Formularvorhersagen von Google** bleiben ausgeschaltet, bis du sie unter
**Einstellungen › Browser** einschaltest. Dann sendet der Kodosi Browser für jedes Formular, das er
anzeigt, einen Hashwert an `content-autofill.googleapis.com`, gebildet aus dem Namen der Website und
den Namen der Felder des Formulars, und Google antwortet, wofür jedes Feld da ist. Wenn du ein
Formular absendest, teilt er außerdem mit, welche Art von Daten jedes Feld enthielt, nie aber, was
du eingegeben hast. Der Kodosi Browser verbindet sich nie schon vor einer Suche mit `www.google.com`
und fragt Google nie mit deinen Google-Cookies, ob die Adressleiste von Chrome selbst den KI-Modus
anbieten darf.

Auch **Websiteübergreifende Cookies** bleiben ausgeschaltet, bis du sie unter
**Einstellungen › Browser** einschaltest. Solange sie ausgeschaltet sind, erhält eine Website, die
in der Seite einer anderen Website erscheint, etwa ein YouTube-Video oder ein Anmelde-Button, dort
ihre Cookies nicht und kann dich deshalb nicht über die Websites hinweg erkennen, die du besuchst.

**Werbung und Tracker blockieren** läuft lokal im Kodosi Browser anhand der mitgelieferten
Filterlisten EasyList und EasyPrivacy, sodass beim Prüfen von Anfragen kein Dienst Dritter
kontaktiert wird.

### Der Bildschirm eines Computers

Wenn du in den Kodosi-Einstellungen eines Computers das Teilen des Bildschirms einschaltest, kann
jedes deiner freigegebenen Geräte den ganzen Bildschirm dieses Computers sehen und steuern, nicht
nur seine Sessions, und zwar im Canvas seiner Sessions. Freunde sehen ihn nie, auch nicht in einer
Session, die du mit ihnen teilst, und Video, Eingaben und der Text der Zwischenablage werden
Ende-zu-Ende-verschlüsselt übertragen wie die Sessions selbst. Auf einem Mac braucht das die
Berechtigungen für Bildschirmaufnahme und Bedienungshilfen, die Programme in deinen Terminals wie
die übrigen Berechtigungen von Kodosi erben. Unter Linux erlaubt der Desktop Kodosi das Teilen über
sein Portal zur Bildschirmfreigabe und zeigt einen eigenen Hinweis an, während der Bildschirm
geteilt wird. Ein Desktop unter X11 hat kein solches Portal und lässt jedes Programm auf dem Desktop
den Bildschirm sehen und bedienen; dort genügt es, das Teilen in Kodosi einzuschalten. Kodosi teilt
nur eine Anzeige deines eigenen Kontos, nie die eines anderen Kontos auf demselben Computer. Solange
jemand zusieht, zeigt die Menüleiste oder der Infobereich des Computers, auf einem X11-Desktop ohne
Infobereich eine Mitteilung, welche Geräte zusehen. Wenn du das Teilen ausschaltest oder dort auf
**Teilen beenden** klickst, endet jede Ansicht.

Unter Linux braucht ein Konto, das an keinem Desktop angemeldet ist, diese Einstellung nicht. Wenn
eines deiner freigegebenen Geräte den Bildschirm öffnet, startet Kodosi den Desktop dieses Kontos
auf einem virtuellen Bildschirm, an dem niemand sitzt. Deine Geräte können diesen Desktop sehen und
steuern. Das gibt ihnen nicht mehr, als die Terminals dieses Kontos ihnen schon geben.

Während ein Gerät den Bildschirm steuert, geht auf dem Computer kopierter Text an dieses Gerät, und
wenn du auf dem Gerät einfügst, bekommt der Computer den Text dieses Geräts. Text, den ein
Passwortmanager als privat markiert, bleibt auf dem Computer. Solange die Person am Computer seine
Maus oder Tastatur benutzt, warten die Eingaben der Zuschauer einen Moment, und ein gesperrter
Bildschirm bleibt gesperrt: Zuschauer sehen, dass er gesperrt ist, aber nicht, was er zeigt.

### App-Fenster

In einer privaten Session kann das laufende Programm Fenster auflisten und jeweils eines
bedienen, ohne bei jedem Fenster nachzufragen. Ein anderer Computer muss zu deinem Konto
gehören und die Freigabe erlauben. Geräteverbindungen sind verschlüsselt. Beim Zusehen allein
werden keine Eingaben gesendet. Klicks und Tastatureingaben im Fenster pausieren den Agenten
und werden übertragen. Die Zwischenablage wird nicht geteilt. Die Steuerung endet beim Sperren,
Teilen der Session oder Neustart, nach fünf Minuten Inaktivität oder spätestens nach einer Stunde.
Sie endet auch, wenn das Fenster geschlossen oder minimiert wird oder den sichtbaren Schreibtisch
verlässt. Auf dem Mac beendet sie auch zweimaliges Drücken der Escape-Taste in einer beliebigen App.
Bereits gelesene Inhalte können im Verlauf beim Anbieter bleiben.

Arbeitet der Agent auf einem anderen Computer, endet die Fernsteuerung, sobald jemand dort
direkt im Fenster klickt oder tippt. Wer zusieht, kann sie nicht für diese Person fortsetzen.

Bei der **Live-Steuerung** ist das Mikrofon anfangs aus. Spracherkennung und der Abgleich
genauer Namen von Bedienelementen erfolgen auf dem Gerät. Auf unterstützten Macs kann Apple
Intelligence andere Formulierungen deuten. Wählst du Copilot Decisions, erhält Copilot nicht
zugeordnete Formulierungen und die Namen möglicher Bedienelemente, aber weder Ton noch Bilder.
Die Anfragen zählen zu deinem Kontingent.

### Sprache und Agenten

Standardmäßig erkennt dein Gerät das Diktat. Wenn du Soniox mit deinem eigenen Schlüssel
aktivierst, gehen die Audiodaten direkt an dein Soniox-Projekt in der gewählten Region. Ohne
Soniox nutzt Android zum Vorlesen die Systemstimme. Manche Stimmen brauchen eine
Netzwerkverbindung.

Beim Diktieren entsteht ein Entwurf. Sobald du ausgesprochen hast, erhält Dosi auf dem gewählten
Computer den Text. Skizzenaufträge gehen an Dosi oder die gewählte Sitzung. Die Einstellungen
des Agenten bestimmen, ob das Modell lokal läuft oder einen externen Dienst nutzt.

### Mitschriften von Besprechungen

Bei lokaler Sprachverarbeitung kann ein Agent mit `kodosi meeting start` in seiner eigenen Session eine Aufnahme starten. Mit
`--everyone-knows` bestätigt er, dass alle, die sprechen, von der Mitschrift wissen. Kodosi
fragt nicht noch einmal nach. macOS verlangt Zugriff auf das Mikrofon und bei Anrufen auch auf
das Systemaudio. Programme in Kodosis Terminals erben diese Berechtigungen.

Standardmäßig schreibt Kodosi auf deinem Mac mit, ohne den Ton zu speichern oder zu übertragen. Es lädt feste
Versionen der Sprachmodelle über HTTPS von Hugging Face herunter. Die Mitschrift liegt als
Markdown-Datei auf dem Mac. Alle, mit denen du die Session teilst, können auf dem Canvas live
mitlesen. Für Dosis Besprechungen nutzt Dosi sein eigenes Canvas. Wenn der Agent die Mitschrift
für die Notizen liest, erhält sein Anbieter den Text.

Mit **Soniox für Sprache verwenden** sendet dein Gerät Mikrofonton, den Ton des ausgewählten
Anrufs, Sprachhinweise und den Text zum Vorlesen direkt an Soniox in der Region deines Projekts.
Soniox verarbeitet die Inhalte und stellt sie dir in Rechnung. Der Kodosi-Server speichert die
Einstellung und den Schlüssel verschlüsselt für deine bestätigten Geräte, nicht den Ton. Starte
die Aufnahme in der Mac-App und bestätige, dass alle mit der Übertragung einverstanden sind, oder
wähle für diese Besprechung die lokale Verarbeitung. Wenn du den Schlüssel aus Kodosi entfernst,
bleibt er bei Soniox gültig. Wenn du ein Gerät verlierst, widerrufe den Schlüssel bei Soniox und
gib einen neuen ein.

### Agent-Versionen und Installationen

**Rechner** zeigt, welche Version jedes Agents ein Computer hat und ob es eine neuere gibt. Um die
neueste Version zu erfahren, fragt dieser Computer beim Herausgeber des Agents nach, nur für die
Agents, die er hat, und höchstens alle 30 Minuten, außer du lässt ihn erneut prüfen: für Claude Code
bei `downloads.claude.ai`, für Codex, Copilot CLI und OpenCode auf ihren Release-Seiten bei
`github.com` (für OpenCode zuerst bei `registry.npmjs.org`), für Cursor bei `cursor.com` und für
Antigravity CLI bei der Adresse seines Updaters in der Google Cloud. Jede Anfrage enthält die
Version von Kodosi und nichts über dich, dein Konto oder deine Sessions. **Installieren** und
**Aktualisieren** führen auf diesem Computer das eigene Installationsprogramm oder den eigenen
Update-Befehl des Agents aus, und nur deine eigenen Geräte können sie starten.

## Direkte Verbindungen

Wenn sich zwei deiner eigenen Geräte direkt erreichen können, im selben lokalen Netzwerk oder per
NAT-Traversal, läuft der Session-Datenverkehr mit derselben Ende-zu-Ende-Verschlüsselung direkt
zwischen ihnen statt über den Relay-Server. Beide Geräte sehen dabei gegenseitig ihre IP-Adressen.
Können sie sich nicht erreichen, läuft der Datenverkehr mit derselben Verschlüsselung per UDP über
den Relay-Server, und keines der Geräte sieht die IP-Adresse des anderen.

Um die eigene öffentliche Adresse zu ermitteln, fragt Kodosi den Kodosi-Server ab,
der diese IP-Adresse ohnehin sieht. Solange ein Gerät eine dieser Verbindungen sucht oder hält (sowie eine
Minute danach), hält es einen einzelnen UDP-Port offen und akzeptiert dort ausschließlich
Verbindungen von Geräten, die eine deiner Sessions ansehen. Sessions, die mit anderen Personen geteilt
sind, laufen immer über den Relay-Server, sodass andere Nutzer deine IP-Adressen nie sehen.

## Was der Dienst sieht

Das Backend sieht Konto- und Gerätedaten, Projektmitgliedschaften, Projekt- und Session-Metadaten,
den Agent-Typ und den gemeldeten Status jeder Session (etwa ob sie arbeitet oder auf eine Freigabe
wartet, niemals jedoch Terminaltext), welche Session Dosis Canvas enthält, ob du diesen Status
bereits gesehen hast, Routing-Header, Zeitpunkte sowie die Größen der Chiffretexte (außer bei
Datenverkehr über eine direkte Peer-to-Peer-Verbindung). Außerdem sieht es den Aktivitätsstatus
jedes Geräts (in Kodosi, in einer anderen Desktop-App oder inaktiv), damit Mitteilungen nur an ein
aktives Gerät gehen. Es sieht nicht, wie deine Computer aufwachen: Ihre Netzwerkadressen und
Aufweck-Einstellungen gehen nur Ende-zu-Ende-verschlüsselt zwischen deinen eigenen Geräten hin und
her.

Deine Notizen werden wie Projektinhalte gespeichert: Deine Geräte verschlüsseln und signieren sie,
und das Backend bewahrt nur den Chiffretext auf. Es kann dennoch erkennen, für welche Wochen es
Notizen gibt, wie viel jede Woche oder Seite enthält und wann sich das ändert, aber nicht, was darin
steht. Jedes Gerät bewahrt außerdem eine Kopie deiner Notizen in seinem eigenen Speicher auf, und
die Kopie bleibt dort, wenn du dich abmeldest. Wenn du dein Konto löschst, werden deine Notizen im
Backend gelöscht, und jedes Gerät behält seine Kopie. Auf dem Gerät, auf dem du das Konto löschst,
werden aus dieser Kopie Notizen ohne Konto, die zu dem Konto kommen, das sich dort als Nächstes
anmeldet. Legst du eine neue Identität an, löscht das Backend sie ebenfalls, und jedes Gerät, das du
erneut genehmigst, bringt die Notizen zurück, die es behalten hat.

Deine Unterhaltung mit Dosi, die Anweisungen von Dosi und die Gedächtnisdatei von Dosi werden
genauso gespeichert: Das Backend bewahrt nur den Chiffretext auf, und nur deine genehmigten Geräte
lesen sie. Der Agent, auf dem Dosi läuft, Claude Code, Codex oder Copilot CLI, bekommt die Anweisungen und das
Gedächtnis von Dosi mit jeder Unterhaltung, so wie er deine Nachrichten bekommt.

Mobile Push-Mitteilungen laufen über APNs von Apple oder FCM von Google. Diese Anbieter sehen die
IDs von wartenden, fertigen oder fehlgeschlagenen Sessions sowie deren Agent-Typ und Status,
niemals aber Session-Namen oder Inhalte.

Die Verschlüsselung verbirgt diese Metadaten nicht und schützt nicht vor Serverausfällen. Das
Entfernen eines Geräts beendet dessen Zugriff ab diesem Zeitpunkt; geht ein Gerät verloren oder
wird es gestohlen, erstelle zusätzlich einen neuen Wiederherstellungsschlüssel, um dieses Gerät
auszusperren. Wenn jemand auf deinem Konto eine neue Identität anlegt, während du noch aktive
Geräte hast, verzögert das Backend diesen Vorgang um 24 Stunden und benachrichtigt deine
bestehenden Geräte, damit du ihn abbrechen kannst. GitHub- und Gitea-Zugangsdaten bleiben auf
deinem Computer.

Um eine Antwort oder ein Bild zu melden, halte es gedrückt oder klicke mit der rechten Maustaste
darauf und wähle **Melden…**. Im Projektchat nimm das Nachrichtenmenü, bei Skizzen die
Skizzenauswahl. Die App zeigt dir nach der Anmeldung den Server, der die Meldung erhält. Dessen
Betreiber kann deine Konto-ID, den Gegenstand der Meldung und deinen Text lesen. Du bestimmst,
welchen Text du hinzufügst. Es werden keine Dateien angehängt. Meldungen verfallen nach 30 Tagen
oder früher, wenn das betreffende Konto gelöscht wird.

Wenn du dein Konto löschst, werden deine Geräte, Wiederherstellungsdaten, Freundesliste, aktiven
Freigaben und eigenen Projekte entfernt. Deine Nachrichten in Projekten anderer werden gelöscht.
Gemeinsame Aufgaben und Repository-Links bleiben erhalten. Geräte aktualisieren den Verlauf beim
erneuten Verbinden. Exportierte Kopien und der signierte Mitgliedschaftsverlauf mit Gerätenamen
können erhalten bleiben. Das Backend speichert Aussteller und Subjekt der gelöschten Anmeldung 30
Tage lang, um zuvor ausgestellte Tokens abzuweisen.

## Einen Download prüfen

Jedes Release enthält `SHA256SUMS` (die SHA-256-Prüfsumme jeder Datei) und `SHA256SUMS.asc`,
signiert mit demselben Kodosi-Schlüssel, der auch das apt-Repository signiert. Lege beide Dateien
neben deinen Download und führe Folgendes aus:

```sh
curl -fsSLO https://updates.kodosi.com/apt/kodosi-archive-keyring.pgp
gpgv --keyring ./kodosi-archive-keyring.pgp SHA256SUMS.asc SHA256SUMS
shasum -a 256 --ignore-missing -c SHA256SUMS
```

`gpgv` (aus GnuPG) muss eine gültige Signatur des Schlüssels
`E8007A36D199B6EE755B1EE9C612C00442E52299` melden, und `shasum` muss für deine Datei `OK` ausgeben.

## Eine Schwachstelle melden

Nutze die [vertrauliche Meldung von Schwachstellen auf GitHub](https://github.com/johnkozaris/Kodosi/security/advisories/new)
oder sende eine E-Mail an [security@kodosi.com](mailto:security@kodosi.com) mit Commit oder
Version, Schritten zur Reproduktion, Auswirkungen und geschwärzten Logs. Bitte veröffentliche keine
Details zu Schwachstellen in öffentlichen Issues.
