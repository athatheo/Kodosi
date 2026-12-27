# Sicurezza

[English](../SECURITY.md) · [Deutsch](../de/SECURITY.md) · [Ελληνικά](../el/SECURITY.md) · [Español](../es/SECURITY.md) · [Français](../fr/SECURITY.md) · **Italiano** · [日本語](../ja/SECURITY.md) · [한국어](../ko/SECURITY.md) · [简体中文](../zh-Hans/SECURITY.md)

Il traffico delle sessioni e i contenuti dei progetti sono crittografati end-to-end dai tuoi
dispositivi, e le chiavi private non lasciano mai i dispositivi senza essere crittografate. Il
backend instrada le connessioni e archivia i dati crittografati dei progetti; non esegue mai comandi
e non ne vede mai il contenuto in chiaro. Per il modello completo delle minacce, i meccanismi
crittografici e i limiti noti, consulta il [design della crittografia](../CRYPTOGRAPHY.md) (in
inglese). Nessuna terza parte indipendente ha ancora sottoposto ad audit questo design o la sua
implementazione.

## Cosa concede la condivisione

Condividere una sessione concede ai destinatari il pieno controllo con i tuoi privilegi di sistema
operativo su quel computer. Condividere una sessione in un progetto la rende accessibile a tutti i
tuoi amici presenti in quel progetto, compresi quelli che si uniscono in seguito. Poiché una
sessione condivisa gira con il tuo utente, chiunque vi acceda può anche eseguire `kodosi` come te e
leggere o modificare i file su quella macchina. Condividi le sessioni solo con persone a cui
affideresti quel computer.

Kodosi non limita ciò che i partecipanti o i loro agenti possono fare dentro una sessione o un
progetto condivisi. Rimuovere un amico revoca immediatamente l'accesso alle tue sessioni e rimuove
ciascuno di voi dai progetti di proprietà dell'altro. Bloccare un utente ha lo stesso effetto e
impedisce future richieste di amicizia.

Prima che qualcuno di nuovo entri nelle tue sessioni o nei tuoi progetti, Kodosi te lo chiede nell'app del
dispositivo da cui parte la modifica, anche quando la chiede il comando `kodosi`, per esempio per un
agente. Questo protegge da errori e agenti; chi scrive in una sessione che hai condiviso agisce come
te e può aggirare questa domanda.

Ciascuno dei tuoi dispositivi approvati può controllare tutte le tue sessioni, scegliere con chi
condividerle, avviarne di nuove sugli altri tuoi computer con Kodosi in esecuzione, inviare messaggi
a Dosi su quei computer e usare il suo canvas (dove Dosi agisce con lo stesso accesso locale di
quando lo usi direttamente). Rimuovere un dispositivo ne revoca l'accesso alle sessioni e a Dosi.

### Canvas e browser condiviso

Chiunque abbia accesso a una sessione può visualizzare e modificare i file sul suo canvas e usare il
suo browser condiviso: accedi nel browser condiviso solo ad account che tutti i partecipanti
possono usare. Le sessioni condivise non riutilizzano mai gli accessi salvati del browser delle
sessioni private. Le sessioni condivise tengono anche i controlli del blocco pubblicità separati
dalle impostazioni del tuo computer, così i partecipanti non possono disattivare il blocco sul tuo
computer né vedere i tuoi siti esclusi. I file del canvas sono normali file sul computer host.

Chiunque partecipi alla sessione può ascoltare la scheda attiva. All’inizio l’audio è
disattivato su ogni dispositivo. Attivare l’audio del browser non accende il microfono del
computer host e non acquisisce l’audio di altre app.

Le pagine HTML e le viste dei documenti dal vivo girano dentro un frame isolato senza accesso alla
rete, senza accesso ai file e senza archiviazione persistente. Un browser condiviso non apre nessuna
porta di debug. Gli agenti raggiungono ogni sua finestra tramite una porta locale che rifiuta
chiunque non abbia il token segreto di quella finestra. I siti nel browser condiviso possono salvare
nella cartella della sessione al massimo un download per ogni azione dell'utente o dell'agente, e
accedono agli appunti solo quando copi esplicitamente.

Su Linux, Kodosi esegue il rendering delle pagine solo dove la sandbox di Chromium può funzionare.
Su Ubuntu, Kodosi include un profilo AppArmor che autorizza l'app, il suo processo di rendering e
Kodosi Browser a creare gli user namespace richiesti dalla sandbox di Chromium. Per lo stesso
motivo, su Linux il browser condiviso non viene eseguito come root.

Le app di Kodosi non includono Kodosi Browser. La prima volta che apri un browser condiviso su un
computer, Kodosi lo scarica dalle release di Kodosi su GitHub, e verifica ogni giorno la
disponibilità di aggiornamenti nel feed degli aggiornamenti di Kodosi su `updates.kodosi.com`. Un
download viene accettato solo se il feed degli aggiornamenti reca una firma valida della chiave di
aggiornamento di Kodosi e se l'hash SHA-256 del file corrisponde a quello indicato nel feed.

### Cosa invia Kodosi Browser a Google

Kodosi Browser è Chromium, che contatta da solo questi servizi di Google, senza mai inviare loro i
tuoi cookie:

- Aggiornamenti dei suoi componenti, come l'elenco dei certificati revocati: circa ogni cinque ore
  chiede a `update.googleapis.com` se ci sono nuove versioni e le scarica dai server di download di
  Google (come `edgedl.me.gvt1.com`). Invia l'ID e la versione di ogni componente, la propria
  versione, il sistema operativo e il processore, ma nessun dato di navigazione.
- Navigazione sicura: mantiene elenchi di siti pericolosi ottenuti da `safebrowsing.googleapis.com`,
  inviando solo lo stato dei propri elenchi. Quando l'indirizzo di una pagina corrisponde a un
  elenco, invia i primi 4 byte di un hash dell'indirizzo, mai l'indirizzo stesso. Se il controllo
  anti-phishing che esegue sul tuo computer ritiene che una pagina sia di phishing, invia
  l'indirizzo di quella pagina a `sb-ssl.google.com` per averne conferma.
- Ora di rete: quando non è sicuro dell'ora, interroga `clients2.google.com`, che gli indica se il
  certificato di un sito è scaduto anche se il tuo orologio è sbagliato. La richiesta non contiene
  nulla su di te.

L'opzione **Previsioni dei moduli da Google** resta disattivata finché non la attivi in
**Impostazioni › Browser**. Una volta attivata, Kodosi Browser invia a
`content-autofill.googleapis.com` un hash di ogni modulo che mostra, calcolato dal nome del sito e
dai nomi dei campi del modulo, e Google risponde indicando a cosa serve ciascun campo. Quando invii
un modulo, indica anche che tipo di dati conteneva ciascun campo, mai ciò che hai digitato. Kodosi
Browser non si connette mai a `www.google.com` in previsione di una ricerca, e non chiede mai a
Google, con i tuoi cookie di Google, se la barra degli indirizzi di Chrome stessa può offrire la
Modalità AI.

Anche l'opzione **Cookie tra siti** resta disattivata finché non la attivi in
**Impostazioni › Browser**. Finché è disattivata, un sito mostrato dentro la pagina di un altro
sito, come un video di YouTube o un pulsante di accesso, lì non riceve i propri cookie, quindi non
può riconoscerti nei diversi siti che visiti.

**Blocca annunci e tracker** funziona localmente dentro Kodosi Browser usando gli elenchi di filtri
EasyList ed EasyPrivacy inclusi, per cui il controllo delle richieste non contatta mai servizi di
terze parti.

### Lo schermo di un computer

Attivando la condivisione dello schermo nelle impostazioni di Kodosi su un computer, ciascuno dei tuoi
dispositivi approvati può vedere e controllare l'intero schermo di quel computer, non solo le sue
sessioni, dal canvas delle sue sessioni. Gli amici non lo vedono mai, nemmeno in una sessione che
condividi con loro, e video, input e testo degli appunti viaggiano cifrati end-to-end come le
sessioni stesse. Su Mac richiede le autorizzazioni di Registrazione schermo e Accessibilità, che i
programmi nei tuoi terminali ereditano come le altre autorizzazioni di Kodosi. Su Linux, il desktop
concede la condivisione a Kodosi tramite il suo portale di condivisione schermo e mostra il proprio
avviso mentre lo schermo è condiviso. Un desktop X11 non ha un simile portale e lascia che ogni
programma sul desktop veda e controlli lo schermo, quindi lì basta attivare la condivisione in
Kodosi. Kodosi condivide solo uno schermo del tuo account, mai quello di un altro account sullo
stesso computer. Mentre qualcuno guarda, la barra dei menu o l'area di notifica del computer, o una
notifica su un desktop X11 senza area di notifica, mostra quali dispositivi stanno guardando;
disattivare la condivisione o fare clic su **Interrompi condivisione** lì chiude ogni vista.

Su Linux, un account non connesso a un desktop non ha bisogno di questa impostazione. Quando uno dei
tuoi dispositivi approvati apre lo schermo, Kodosi avvia il desktop di quell'account su uno schermo
virtuale davanti al quale non c'è nessuno. I tuoi dispositivi possono vedere e controllare quel
desktop. Questo non dà loro nulla di più di quanto già danno i terminali di quell'account.

Mentre un dispositivo controlla lo schermo, il testo copiato sul computer va a quel dispositivo, e
incollare su quel dispositivo consegna al computer il testo di quel dispositivo. Il testo che un
gestore di password marca come privato resta sul computer. Mentre la persona al computer usa mouse o
tastiera, l'input di chi guarda attende un istante, e uno schermo bloccato resta bloccato: chi guarda
vede che è bloccato, non cosa mostra.

### Finestre delle app

In una sessione privata il programma può elencare le finestre e controllarne una alla volta
senza chiedere il permesso per ognuna. Un altro computer deve appartenere al tuo account e
consentire la condivisione. Le connessioni tra dispositivi sono cifrate. Guardare non invia
comandi. Un clic o la digitazione nella finestra mette in pausa l’agente e trasmette l’input.
Gli appunti non vengono condivisi. Il controllo termina al blocco, alla condivisione
della sessione, al riavvio, dopo cinque minuti di inattività o al massimo dopo un’ora.
Termina anche se la finestra si chiude, viene ridotta a icona o lascia la scrivania visibile.
Su Mac termina anche premendo due volte Esc in qualsiasi app.
Quanto già letto dal programma può rimanere nella cronologia del fornitore.

Se l’agente usa un altro computer, il controllo remoto termina quando qualcuno fa clic o
scrive nella finestra direttamente da quel computer. Chi guarda non può riprendere il
controllo per conto di quella persona.

**Controllo in tempo reale** si avvia con il microfono spento. Il riconoscimento vocale e la
ricerca dei nomi esatti dei controlli avvengono sul dispositivo. Su un Mac compatibile, Apple
Intelligence può interpretare altre frasi. Se scegli Copilot Decisions, Copilot riceve le frasi
senza corrispondenza e i nomi dei possibili controlli, ma non audio o immagini. Le richieste
consumano la quota del tuo account.

### Voce e agenti

Per impostazione predefinita, la dettatura usa il riconoscimento vocale sul dispositivo. Se
attivi Soniox con la tua chiave, l’audio va direttamente al tuo progetto Soniox nella regione
scelta. Su Android la lettura ad alta voce usa la voce di sistema quando Soniox è disattivato.
Alcune voci richiedono una connessione di rete.

La dettatura crea una bozza. Quando finisci di parlare con Dosi, il testo viene inviato a Dosi
sul computer scelto. Le richieste di schizzi vanno a Dosi o alla sessione scelta. Le
impostazioni dell’agente determinano se il modello viene eseguito in locale o usa un servizio
remoto.

### Trascrizioni delle riunioni

Con l’elaborazione locale della voce, un agente può avviare una registrazione nella propria sessione con `kodosi meeting start`. Con
l’opzione `--everyone-knows` conferma che tutti quelli che parlano sanno della trascrizione.
Kodosi non chiede un’altra conferma. macOS richiede l’accesso al microfono e, per le chiamate,
all’audio di sistema. I programmi nei terminali di Kodosi ereditano questi permessi.

Di norma, Kodosi trascrive la conversazione sul Mac senza conservare né inviare l’audio. Scarica versioni
specifiche dei modelli vocali da Hugging Face tramite HTTPS. La trascrizione è un file Markdown
sul Mac. Chi condivide la sessione può leggerla in diretta sul canvas. Le riunioni di Dosi
appaiono sul suo canvas. Quando l’agente legge la trascrizione per scrivere le note, il suo
provider riceve il testo.

Con **Usa Soniox per la voce**, l’audio del microfono e della chiamata selezionata, le
indicazioni sulla lingua e il testo da leggere vengono inviati direttamente a Soniox nella
regione del progetto. Soniox elabora i contenuti e addebita i costi al tuo account. Il server di
Kodosi conserva l’impostazione e la chiave in forma cifrata per i dispositivi approvati, ma non
l’audio. Avvia la riunione nell’app per Mac e conferma che tutti accettano il trasferimento,
oppure scegli l’elaborazione locale per questa riunione. Rimuovere una chiave da Kodosi non la
revoca. Se perdi un dispositivo, revoca la chiave in Soniox e inseriscine una nuova.

### Versioni e installazioni degli agenti

**Computer** mostra quale versione di ogni agente ha un computer e se ne esiste una più recente. Per
conoscere la versione più recente, quel computer la chiede all'editore dell'agente, solo per gli
agenti che ha e al massimo ogni 30 minuti, a meno che tu non gli chieda di controllare di nuovo: per
Claude Code a `downloads.claude.ai`; per Codex, Copilot CLI e OpenCode alle loro pagine delle
versioni su `github.com` (per OpenCode, prima a `registry.npmjs.org`); per Cursor a `cursor.com`; e
per Antigravity CLI all'indirizzo del suo programma di aggiornamento su Google Cloud. Ogni richiesta
contiene la versione di Kodosi e nulla su di te, sul tuo account o sulle tue sessioni. **Installa**
e **Aggiorna** eseguono su quel computer il programma di installazione o il comando di aggiornamento
dell'agente stesso, e solo i tuoi dispositivi possono avviarli.

## Connessioni dirette

Quando due dei tuoi dispositivi possono raggiungersi direttamente, sulla stessa LAN o tramite
attraversamento NAT, il traffico delle sessioni viaggia direttamente tra loro con la stessa
crittografia end-to-end anziché passare dal server relay. Entrambi i dispositivi vedono gli
indirizzi IP dell'altro. Quando non possono, il traffico passa via UDP dal server relay con la stessa
crittografia, e nessuno dei due dispositivi vede l'indirizzo IP dell'altro.

Per rilevare il proprio indirizzo pubblico, Kodosi interroga il server Kodosi, che
vede comunque quell'IP. Mentre cerca o mantiene una di queste connessioni (e per il minuto successivo), il
dispositivo tiene aperta una sola porta UDP e accetta connessioni unicamente da
dispositivi che visualizzano una delle tue sessioni. Le sessioni condivise con altre persone passano sempre dal server relay, quindi gli
altri utenti non vedono mai i tuoi indirizzi IP.

## Cosa vede il servizio

Il backend vede i record di account e dispositivi, l'appartenenza ai progetti, i metadati di progetti
e sessioni, il tipo di agente e lo stato segnalato di ciascuna sessione (ad esempio al lavoro o in
attesa di approvazione, mai il testo del terminale), quale sessione ospita il canvas di Dosi, se hai
già visualizzato quello stato, gli header di instradamento, le tempistiche e le dimensioni del testo
cifrato (tranne per il traffico che segue un percorso peer-to-peer diretto). Vede inoltre lo stato
di attività di ciascun dispositivo (in Kodosi, in un'altra app desktop o inattivo), così da inviare
le notifiche solo a un dispositivo attivo. Non vede come si riattivano i tuoi computer: i loro
indirizzi di rete e le impostazioni di riattivazione viaggiano solo tra i tuoi dispositivi,
crittografati end-to-end.

Le tue note sono archiviate come i contenuti dei progetti: i tuoi dispositivi le cifrano e le firmano,
e il backend conserva solo il testo cifrato. Può comunque capire quali settimane hanno note, quanto
contiene ogni settimana o pagina e quando cambia, ma non cosa dicono. Ogni dispositivo conserva anche
una copia delle tue note nella propria memoria, e la copia vi rimane dopo l'uscita. Eliminando il tuo
account, le tue note vengono eliminate dal backend, e ogni dispositivo conserva la sua copia. Sul
dispositivo da cui elimini l'account, quella copia diventa note senza account, che passano all'account
che vi accede dopo. Se avvii una nuova identità, il backend le elimina a sua volta, e ogni dispositivo
che approvi di nuovo riporta le note che ha conservato.

La tua conversazione con Dosi, le istruzioni di Dosi e il file di memoria di Dosi sono archiviati
allo stesso modo: il backend conserva solo il testo cifrato, e solo i tuoi dispositivi approvati
possono leggerli. L'agente su cui funziona Dosi, Claude Code, Codex o Copilot CLI, riceve le istruzioni e la
memoria di Dosi con ogni conversazione, così come riceve i tuoi messaggi.

Le notifiche push mobili transitano tramite APNs di Apple o FCM di Google. Questi provider vedono
gli ID delle sessioni in attesa, completate o non riuscite insieme al tipo di agente e allo stato,
mai i nomi o il contenuto delle sessioni.

La crittografia non nasconde questi metadati né protegge da interruzioni del server. Rimuovere un
dispositivo ne interrompe l'accesso da quel momento in poi; se un dispositivo viene smarrito o
rubato, genera anche una nuova chiave di recupero per tenerlo fuori. Se qualcuno avvia una nuova
identità sul tuo account mentre hai ancora dispositivi attivi, il backend la posticipa di 24 ore e
avvisa i tuoi dispositivi esistenti così che tu possa annullarla. Le credenziali di GitHub e Gitea
restano sul tuo computer.

Per segnalare una risposta o un’immagine, tieni premuto o fai clic con il tasto destro e scegli
**Segnala…**. Nella chat di progetto usa il menu del messaggio. Per uno schizzo, usa il selettore
degli schizzi. Dopo l’accesso, l’app mostra il server che riceve la segnalazione. Il gestore può
leggere l’ID del tuo account, l’oggetto della segnalazione e ciò che scrivi. Viene incluso solo il
testo che aggiungi, senza allegati. Le segnalazioni scadono dopo 30 giorni o prima se viene
eliminato l’account interessato.

L'eliminazione del tuo account rimuove i suoi dispositivi, i dati di recupero, la lista amici, le
condivisioni attive e i progetti di tua proprietà. I tuoi messaggi nei progetti altrui vengono
eliminati. Le attività condivise e i link ai repository rimangono. I dispositivi si aggiornano alla
riconnessione. Le copie esportate e la cronologia firmata dei membri, che include i nomi dei
dispositivi, possono rimanere. Il backend conserva l'emittente e il soggetto dell'accesso eliminato
per 30 giorni al fine di rifiutare i token emessi in precedenza.

## Verificare un download

Ogni release include `SHA256SUMS` (il digest SHA-256 di ciascun artefatto) e `SHA256SUMS.asc`,
firmato con la stessa chiave di Kodosi che firma il repository apt. Posiziona entrambi i file
accanto al file scaricato ed esegui:

```sh
curl -fsSLO https://updates.kodosi.com/apt/kodosi-archive-keyring.pgp
gpgv --keyring ./kodosi-archive-keyring.pgp SHA256SUMS.asc SHA256SUMS
shasum -a 256 --ignore-missing -c SHA256SUMS
```

`gpgv` (parte di GnuPG) deve confermare una firma valida della chiave
`E8007A36D199B6EE755B1EE9C612C00442E52299`, e `shasum` deve restituire `OK` per il tuo file.

## Segnalare una vulnerabilità

Usa la [segnalazione privata delle vulnerabilità su GitHub](https://github.com/johnkozaris/Kodosi/security/advisories/new)
oppure scrivi a [security@kodosi.com](mailto:security@kodosi.com) indicando commit o versione,
passaggi per riprodurre il problema, impatto e log ripuliti da dati sensibili. Non pubblicare
dettagli sulle vulnerabilità nelle issue pubbliche.
