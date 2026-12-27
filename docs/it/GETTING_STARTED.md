# Primi passi

[English](../GETTING_STARTED.md) · [Deutsch](../de/GETTING_STARTED.md) · [Ελληνικά](../el/GETTING_STARTED.md) · [Español](../es/GETTING_STARTED.md) · [Français](../fr/GETTING_STARTED.md) · **Italiano** · [日本語](../ja/GETTING_STARTED.md) · [한국어](../ko/GETTING_STARTED.md) · [简体中文](../zh-Hans/GETTING_STARTED.md)

[Scarica Kodosi](README.md#scarica-kodosi) per il tuo computer. Le scorciatoie qui sotto usano i
tasti di macOS; su Linux e Windows sostituisci ⌘ con Ctrl+Maiusc, salvo diversa indicazione.

## 1. Accedi

Apri Kodosi e fai clic su **Accedi** in fondo alla barra laterale. Kodosi apre il browser per
completare l'accesso. Da terminale puoi eseguire `kodosi auth login` per ottenere un codice
dispositivo da inserire in qualsiasi browser.

Puoi usare sessioni locali anche senza accedere. Accedi per collegare gli altri tuoi computer,
aggiungere amici e usare i progetti.

## 2. Avvia un agente

Premi ⌘N (o fai clic su **Nuova**) per aprire il launcher. Scegli un agente e una
cartella, imposta se vuoi un account, un modello e un livello di ragionamento, inserisci un prompt
iniziale e premi Invio. Kodosi digita il comando di avvio in una nuova shell.

<p align="center"><img src="../media/launcher.webp" width="714" alt="Il launcher sul Mac con Claude Code, una cartella e un prompt iniziale. Accanto ad Avvia è selezionata la modalità Chat."></p>

Se un agente non è ancora installato, il launcher mostra il relativo comando di installazione.

### Modi rapidi per aprire le sessioni

- Premi ⌘D (Ctrl+Maiusc+O su Linux e Windows) per aprire una shell semplice nella cartella della
  sessione selezionata.
- Premi ⌘T (Ctrl+Maiusc+T) per aprire una nuova sessione con l'agente, l'account e le impostazioni
  della sessione selezionata.
- Fai clic sul pulsante `+` accanto a una cartella nella barra laterale per avviare un'altra
  sessione con l'agente già in esecuzione in quella cartella, con lo stesso account e le stesse
  impostazioni (o una shell semplice se non ce n'è nessuno).

### Scorciatoie da tastiera

Le scorciatoie riprendono quelle predefinite di Ghostty e si possono personalizzare in
**Impostazioni › Scorciatoie**:

- Da ⌘1 a ⌘9 (da Alt+1 ad Alt+9 su Linux e Windows): passa a una sessione in base alla posizione.
- ⌥⌘ + tasti freccia (Ctrl+Alt + tasti freccia): spostati su una sessione adiacente.
- ⌘W: chiudi la sessione selezionata.
- ⌘F: trova parole nella chat in cui lavori.
- ⌥⌘C, ⌥⌘B e ⌥⌘G (Ctrl+Alt+C, B e G): passa una sessione da chat a terminale, mostra o nascondi
  il suo canvas e passa dalla vista singola a quella a griglia.
- ⌘↑ e ⌘↓: salta da un prompt della shell all'altro in zsh e nelle versioni recenti di bash (non
  in bash 3.2 integrato in macOS).

### Autorizzazioni, verbosità e modalità veloce

- Per impostazione predefinita gli agenti partono senza restrizioni, quindi possono modificare file
  ed eseguire comandi senza chiedere conferma. Fa eccezione Antigravity CLI, che si avvia nella
  propria modalità automatica e chiede comunque conferma prima di azioni irreversibili. Sul Mac,
  fai clic sulla modalità di autorizzazione accanto al modello. Su Linux e Windows, fai clic su
  **Altro**. Seleziona **Chiedi** per far sì che l'agente chieda prima l'autorizzazione.
  Con **Auto**, il controllo di sicurezza dell'agente approva ciò
  che è sicuro e ti chiede conferma per il resto.
- Nello stesso menu puoi regolare la verbosità dell'output per Claude Code, Codex e Antigravity CLI
  nel suo terminale (il valore predefinito è **Essenziale**).
- Claude Code e Codex supportano una modalità veloce (risposte più rapide a un costo maggiore),
  attivabile accanto ai selettori di modello e livello di ragionamento. Vale solo per quel singolo
  avvio e si disattiva di nuovo al lancio successivo.
- Per i modelli di Copilot CLI che offrono una finestra di contesto più lunga, sceglila quando avvii
  una sessione. Una finestra più lunga spesso costa di più; **Auto** mantiene la scelta di Copilot.

### Account e modifiche al volo

- Quando aggiungi un nuovo account, Kodosi gli assegna una cartella di configurazione separata,
  come `~/.claude-work`. Rileva inoltre gli account definiti tramite alias nella shell, ad esempio
  `alias cw='CLAUDE_CONFIG_DIR=~/.claude-work claude'`.
- Mentre un agente è in esecuzione, usa il pulsante delle azioni (due cursori) nell'intestazione
  per cambiare modello, livello di ragionamento, finestra di contesto, modalità veloce e (per gli
  agenti supportati) autorizzazioni senza riavviarlo. Kodosi invia il comando slash dell'agente
  stesso al termine del turno in corso; Copilot CLI cambia livello di ragionamento e finestra di
  contesto tramite la sua chat. Tieni presente che Claude Code ricorda le modifiche a modello,
  livello di ragionamento e modalità veloce anche per le conversazioni future.
- Quando rinomini una sessione, Claude Code e Copilot CLI rinominano anche la loro conversazione, e
  una sessione a cui hai dato un nome li avvia con quel nome, così anche i loro elenchi di
  conversazioni corrispondono.

### Link, immagini, worktree e temi

Tieni premuto ⌘ e fai clic su un link (Ctrl-clic su Linux e Windows) per aprirlo nel browser
predefinito del dispositivo che stai usando; tieni premuto anche Maiusc se il programma in
esecuzione cattura il mouse. Su iPhone, tocca il link (funzione disabilitata mentre un programma
cattura il mouse). Kodosi chiede conferma prima di passare un link a un'altra app e blocca gli URL
`localhost` provenienti da computer remoti. Un file che potrebbe essere eseguito all'apertura, o
che si trova su un altro computer, viene invece mostrato sul canvas della sessione.

Per condividere uno screenshot o un'immagine con un agente, incollala con ⌘V (Ctrl+Maiusc+V su
Linux e Windows, oppure Incolla su iPhone). Kodosi la salva sul computer host della sessione e
incolla il percorso del file così che l'agente possa allegarla, mostrando l'avanzamento del
caricamento per le sessioni remote. La scorciatoia di incolla propria dell'agente (come Ctrl+V in
Claude Code) continua invece a leggere gli appunti del computer su cui l'agente è in esecuzione.

Per dare a un agente qualsiasi altro file, trascinalo sul terminale o incolla un file copiato. In
una sessione del tuo computer, Kodosi digita il percorso del file; in una sessione di un altro
computer, prima invia lì il file, fino a 32 MB per file, e digita il percorso della copia, che la
sessione conserva finché non viene chiusa.

Per dare a un agente una copia isolata di un repository Git, passa il puntatore sulla cartella del
repository nella barra laterale, fai clic sul pulsante del branch e inserisci un nome per il
branch. Kodosi apre la sessione in un nuovo worktree Git e lo rimuove automaticamente alla
chiusura della sessione se non ci sono state modifiche. Puoi configurare dove salvare i worktree in
**Impostazioni › Terminale**.

L'intestazione della sessione mostra quante righe il branch ha aggiunto e rimosso. Fai clic sui
numeri per vedere le modifiche nel canvas.

Ogni terminale è chiaro o scuro come Kodosi sul suo computer host, su tutti i dispositivi da cui
lo visualizzi. I programmi nel terminale ricevono le notifiche del tema, quindi strumenti come
Claude Code (con `/theme` impostato su Auto) si adattano automaticamente. Se preferisci terminali
scuri anche quando Kodosi usa la modalità chiara, attiva **Mantieni i terminali scuri** in
**Impostazioni › Terminale**.

### Note

Premi ⌘P oppure scegli **Note** dal menu accanto al tuo
account per aprire il tuo taccuino nella sua finestra. Resta aperto accanto alle tue sessioni finché
non lo chiudi, e su un Mac o un computer Windows la puntina in alto lo tiene sopra le altre
finestre. Su un telefono ha una propria icona nella barra; in **Impostazioni › Accanto a Sessioni**
scegli quali luoghi hanno un'icona e in quale ordine. Su un iPad o un tablet Android è una delle
schede. Le tue note sono soltanto tue: sono crittografate end-to-end, restano sincronizzate sui tuoi
dispositivi e nessuna delle persone con cui condividi una sessione o un progetto può vederle.

Sul Mac, fai clic con il tasto destro sull'icona di Kodosi nel Dock e scegli **Apri Note** per
portare la finestra del taccuino in primo piano.

Un computer ha il suo taccuino prima che tu acceda, e ciò che scrivi lì passa al tuo account quando
accedi. Le tue note si aprono anche senza connessione e dopo l'uscita: restano sul dispositivo e
tornano a sincronizzarsi quando hai effettuato l'accesso.

- **Note** elenca ciò che scrivi. Fai clic su **Nuova nota**, o premi ⌘N (Ctrl+N su Linux e
  Windows). Puoi dare un nome alla nota subito o più tardi. **Aggiungi categoria**
  classifica la nota, il menu accanto a **Nuova nota** mostra una sola categoria, e la lente cerca
  in tutte le tue note. Nel menu **Altro** di una nota, **Fissa nota** la tiene in cima all'elenco e
  **Rimuovi nota** la rimuove.
- **Calendario** ha una pagina per ogni giorno. Scrivi a cosa serve la giornata e sotto le tue
  attività, e passa da un giorno all'altro nel mese, con la riga della settimana in basso o, su un
  telefono o un tablet, con le frecce accanto alla data. Le attività che lasci aperte passano a oggi
  la prossima volta che apri le note.
- Inizia una riga con `[]` e uno spazio per trasformarla in un'attività. Fai clic sulla casella di
  un'attività, o premi ⌘Return (Ctrl+Invio su Linux e Windows), per spuntarla.
- Digita `/` all'inizio di una riga per aggiungere un titolo, un elenco, una tabella, una citazione,
  un blocco di codice, un divisore, uno schizzo, un file oppure la data e l'ora. **Allega file**
  aggiunge immagini e file piccoli che si sincronizzano con la nota; su un computer, un file più
  grande viene aggiunto con il suo nome e la sua posizione su quel computer, e **Mostra nella
  cartella** sulla sua scheda lo mostra lì.
- **Disegna** porta tre penne accanto alla pagina e, su un telefono, in una riga sotto il titolo.
  Ognuna conserva la propria punta, il colore e lo spessore: fai clic su una per prenderla, e di
  nuovo per cambiarla. Accanto ci sono la gomma, il lazo, le forme e la carta. Su un computer
  disegni con il mouse o il trackpad, e su iPad o su un tablet Android la penna disegna su qualsiasi
  pagina, anche accanto al testo. Il pulsante in alto a destra toglie tutto tranne la pagina, e lo
  riporta.
- Per chiedere a un agente, usa la barra con la **K** in fondo a una nota. La pagina accompagna la
  tua domanda, scrittura a mano compresa, quindi puoi anche scrivere la domanda sulla pagina e fare
  solo clic su **Chiedi**. Seleziona del testo o cerchia dei tratti con il lazo per chiedere solo di
  quella parte. Fai clic sul nome nella barra per scegliere Dosi, una delle tue sessioni o **Nuova
  sessione…**. Attiva **Schizzo** per avere un disegno come risposta. Continua a scrivere mentre
  l'agente lavora: la risposta arriva sotto ciò che hai scritto, e **Annulla** la toglie.
- Scegli **Nascondi** per ridurre la barra a un pulsante con la **K** e il nome dell'agente.
  Fai clic sul pulsante per riaprire la barra. Il dispositivo ricorda la tua scelta per tutte le
  note e tutti i giorni del calendario.
- Nel menu **Altro** di una nota, **Aggiungi dal canvas** mette sulla pagina uno schizzo o
  un'immagine che un agente ti ha mostrato. **Sostituisci schizzo** conserva le annotazioni a mano.
  Sulle immagini la gomma cancella solo i tuoi tratti.
- **Condividi**, nello stesso menu, copia la nota, o il testo che hai selezionato, come Markdown o
  come testo semplice e la esporta come file `.md`, e **Importa .md**, sotto l'elenco, trasforma i
  file Markdown in note.
- **Usa come pagina di prompt**, nel menu **Altro** di una nota, trasforma la nota in un elenco di
  prompt. Scrivi un nome e sotto il prompt, lasciando una riga vuota tra un prompt e l'altro. Fai
  clic sul pulsante di copia accanto a un nome, o premi ⌘C (Ctrl+C) senza nulla di selezionato, per
  copiare il prompt. Su un computer il taccuino resta aperto; su un telefono o un tablet lascia il
  posto a Sessioni, così puoi incollare il prompt direttamente in una sessione.

### Chiusura, uscita e autorizzazioni su macOS

Ogni sessione è una vera shell in esecuzione sul proprio computer host. **Riduci a icona** nasconde
la sessione mantenendola attiva; **Chiudi** termina la shell e tutti i suoi processi figli.
Chiudendo la finestra dell'app, Kodosi e le tue sessioni restano attivi nella barra dei menu o
nell'area di notifica (tranne sui desktop Linux privi di area di notifica, dove chiudere la finestra
chiude Kodosi). La prima volta che la chiudi mentre ci sono sessioni attive, Kodosi chiede se
restare attivo o chiudersi. Puoi cambiare questo comportamento in **Impostazioni**.

Quando esci da Kodosi, le sessioni si arrestano e Kodosi salva localmente sul tuo computer lo stato
del loro schermo (mai sul server). Alla riapertura, le sessioni si riaprono nelle stesse cartelle,
negli stessi progetti e nelle stesse posizioni sulla scena, con lo schermo e la cronologia
precedenti sopra un nuovo prompt (su Windows scorri verso l'alto per vederli). Claude Code, Codex
e Copilot CLI riprendono automaticamente le loro conversazioni e, su macOS e Linux, mantengono
anche modello, livello di ragionamento, modalità veloce, autorizzazioni e verbosità scelti in
precedenza. Se Kodosi non riesce a individuare quale conversazione fosse attiva, l'agente elenca le
proprie conversazioni per farti scegliere quale riprendere.

Kodosi installa gli aggiornamenti da solo quando nessuno lo usa, nessun agente è al lavoro e nessun
altro programma è in esecuzione in un terminale. Per scegliere tu il momento, disattiva **Aggiorna
automaticamente** in **Impostazioni › Generale**. Se riavvii tu per un aggiornamento, gli agenti che
erano a metà di un'attività proseguono dopo. Dopo qualsiasi altra interruzione, un agente del genere
aspetta finché non premi **Continua** nella sua sessione.

Su macOS, i programmi in esecuzione dentro Kodosi ereditano le autorizzazioni di sistema concesse a
Kodosi, come in qualsiasi altra app di terminale. Se macOS impedisce a un programma di modificare
un'altra app, abilita Kodosi in **Gestione app** (accessibile da **Impostazioni › Generale**).
Nella stessa schermata puoi concedere anche **Controllo del dispositivo e accesso ai dati**
(chiamato **Accessibilità** prima di macOS 27) e **Registrazione schermo e audio di sistema** per
gli strumenti che automatizzano altre app o catturano lo schermo.

## 3. Scopri quale agente ha bisogno di te

L'icona di ogni sessione indica il suo stato attuale:

| Indicatore | Significato |
| --- | --- |
| Luce calda che ruota attorno all'icona | Al lavoro (un anello che si riempie mostra la percentuale di avanzamento quando disponibile). |
| Mano, punto interrogativo o chiave | In attesa della tua approvazione, di una risposta o dell'accesso. |
| Spunta verde | Completato. |
| Triangolo di avviso giallo | Non riuscito. |

La spunta e l'avviso scompaiono non appena apri quella sessione su un qualsiasi dispositivo.

Quando una sessione passa in attesa, termina o non riesce, Kodosi ti avvisa una sola volta sul
dispositivo che stai usando in quel momento:

- Se Kodosi è in primo piano, vedi semplicemente l'indicatore di stato.
- Se stai usando un'altra app sul computer, Kodosi mostra lì una notifica desktop.
- Se sei lontano da tutti i tuoi computer, Kodosi invia una notifica push al telefono. Se una
  sessione in attesa non è ancora stata vista quando ti allontani dal computer, la notifica viene
  inoltrata al telefono in quel momento.

Solo le sessioni in attesa riproducono un suono di notifica. Puoi silenziare le notifiche per
singolo dispositivo in **Impostazioni**. Un telefono o un tablet ti chiede se Kodosi può avvisarti
la prima volta che esci da una sessione su di esso. I programmi comunicano il proprio stato tramite
il [Program Status Protocol](https://www.superlogical.com/rex/docs/build/program-status) o le
sequenze standard di avanzamento del terminale; i programmi che non comunicano alcuno stato non
mostrano alcun indicatore.

### Vista Chat

Le sessioni con Claude Code, oppure con Codex e Copilot CLI avviati da Kodosi, offrono anche una
vista **Chat** nell'intestazione della sessione. La chat mostra i tuoi messaggi, le risposte e
l'attività degli strumenti dell'agente, oltre alle domande in sospeso con pulsanti selezionabili.
Puoi rispondere o fermare l'agente direttamente dalla chat; se scrivi un testo personalizzato mentre
l'agente sta ponendo una domanda, gli indichi cosa fare in alternativa. Tutto ciò che fai in chat
avviene anche nel terminale sottostante.

Gli agenti con chat si aprono nella **Chat** per impostazione predefinita. Se preferisci il
**Terminale**, usa il selettore accanto ad **Avvia** sul Mac o **Altro › Si apre in** su Linux e
Windows. Puoi anche cambiare **Si apre in** in **Impostazioni › Agenti** sul computer.
Su telefono o tablet, l’opzione **Gli agenti si aprono in** nelle Impostazioni vale per tutti
gli agenti sui tuoi computer online.

Su Mac e Linux, Antigravity CLI usa conversazioni separate per la chat e il terminale. Scegli la
vista prima di iniziare. L’accesso avviene sempre nel terminale.

Per inviare immagini o altri file con il tuo messaggio, incollali nel campo del messaggio,
trascinali sulla chat oppure sceglili con il pulsante degli allegati su iPhone, iPad e Android.
Kodosi comprime le immagini prima di inviarle e invia gli altri file così come sono. Il pulsante di
copia sotto la risposta che chiude un turno copia quella risposta così com'è scritta e, su un
computer, lo stesso pulsante compare accanto a un tuo messaggio quando ci passi sopra con il
puntatore. Su un telefono o un tablet, tieni premuto un messaggio qualsiasi, anche uno che aspetta
ancora l'agente, per copiarlo.

Nella chat vedi le tue immagini, quelle incollate nel terminale dell'agente e quelle che l'agente
disegna. Sotto il riepilogo dei passaggi vedi cosa ha mostrato uno strumento all'agente. Le prime
due immagini restano visibili anche con i passaggi chiusi. Fai clic o tocca **+3**, per esempio,
per aprire la prima di altre tre immagini. Se uno strumento indica solo il nome del file immagine
che ha letto o scritto, vedi il nome al posto dell'immagine. Fai clic o tocca un'immagine per
ingrandirla, poi usa i tasti freccia o scorri con il dito per vedere le altre.

Nella chat, digita `@` per menzionare un altro dei tuoi agenti in esecuzione, così i due possono
parlarsi: Kodosi dice all'agente della chat chi è e come scrivergli. Per passare il lavoro di un
agente all'agente della chat, trascina la sessione di quell'agente sulla chat e scegli **Passa le
consegne** oppure, sul telefono, tieni premuto l'agente nell'elenco `@`. L'agente della chat legge
la conversazione dell'altro agente e prosegue il lavoro; l'altro agente non riceve alcun messaggio.

Con Claude Code, l'ingranaggio sotto il campo del messaggio, oppure `/config`, apre le impostazioni
di Claude Code. Claude Code controlla e salva ogni modifica e spiega il motivo quando non ne accetta
una.

Con Copilot CLI, la vista di utilizzo della chat mostra anche i crediti IA usati dalla conversazione
e il relativo limite, se ne hai impostato uno in Copilot CLI.

Su Mac, iPhone, iPad e Android, seleziona il microfono accanto al campo del messaggio per
dettare. Seleziona ✓ per conservare il testo nella bozza o × per annullare solo questa dettatura.
Se fai una pausa lunga o esci dalla chat, il microfono si spegne e il testo che vedi rimane nella
bozza. Controlla la bozza e scegli **Invia**. La dettatura non invia mai messaggi
automaticamente. Per impostazione predefinita, la voce viene convertita in testo sul dispositivo
e l’audio resta sul dispositivo.

Per parlare in più lingue, accedi e attiva **Usa Soniox per la voce** in Impostazioni (Generali
sul Mac). Inserisci la tua chiave di progetto Soniox e la regione del progetto. Consenti la
trascrizione e la sintesi vocale in tempo reale e la consultazione dell’elenco dei modelli.
Scegli **Verifica e attiva**. La chiave e la tua scelta vengono sincronizzate in forma cifrata
con i dispositivi approvati. Soniox riceve l’audio che detti o trascrivi e il testo da leggere ad
alta voce, incluse le risposte di Dosi, e ti addebita direttamente i costi. Disattiva l’opzione
per tornare all’elaborazione locale. Il **Controllo in tempo reale** elabora sempre la voce sul dispositivo.

## 4. Guarda cosa mostra l'agente sul canvas

Gli agenti possono mostrare pagine HTML, Markdown, immagini, PDF, documenti Office, fogli di
calcolo, presentazioni o web app in esecuzione su un **canvas** accanto alla sessione, oltre a
pilotare un browser condiviso. Per impostazione predefinita, il canvas si apre automaticamente
quando l'agente mostra o aggiorna qualcosa mentre stai guardando quella sessione (a meno che tu non
lo abbia chiuso). Per aprirlo solo tu, disattiva **Apri il canvas automaticamente** in
**Impostazioni › Generale**.

Claude Code, Copilot CLI e Antigravity CLI sanno usare il canvas anche se avviati manualmente,
mentre Codex, Cursor e OpenCode lo sanno fare quando vengono avviati da Kodosi (OpenCode su macOS e
Linux). Per qualsiasi altro agente, chiedigli di eseguire `kodosi skill canvas`.

Quando il canvas contiene qualcosa, nell'intestazione della sessione compaiono i pulsanti **File** e
**Browser**, con un pallino color rame ogni volta che c'è una novità:

- Fai clic su uno dei due pulsanti per aprire il canvas accanto alla sessione.
- Il canvas aperto elenca **File**, **Browser** e, dove il computer può mostrarne uno, **Schermo**.
  Un pulsante più tenue non contiene ancora nulla. Fai clic su **Browser** per aprire il browser
  condiviso. Se la sezione **File** è vuota, aprila e scegli **Aggiungi un file** per aprire la
  finestra di selezione. Il `+` dopo le schede dei file ne aggiunge un altro, così come trascinare
  un file sul canvas. Un file aggiunto viene copiato anche nella cartella della sessione.
- Scegli **Più spazio per il canvas** nel menu delle azioni della sessione per espandere il canvas
  su tutta la scena riducendo la sessione in un angolo. **Affiancati**, nello stesso menu, o un clic
  sulla sessione piccola la riporta al suo posto.
- Su iPhone, iPad e Android il pulsante del canvas si trova nella barra della sessione, e un banner
  nomina ogni elemento nuovo o aggiornato. Tocca il banner per aprire l'elemento.

### Il codice sul computer

In **Impostazioni › Generale › Codice**, attiva **Mostra Codice nel canvas**. Scegli **Codice**
nel canvas della sessione per esplorare i file, esaminare le modifiche Git o vedere un commit.
Fai clic in un file e scrivi. Kodosi scrive il file sul computer che esegue la sessione mezzo
secondo dopo l’ultimo tasto, quindi non c’è niente da salvare. In un file con modifiche,
**Modifiche** ne mostra le modifiche nello stesso punto. Premilo di nuovo per tornare al file.

L’agente apre Codice solo quando glielo chiedi. Può evidenziare le righe con
`kodosi ide file src/retry.ts --lines 16-18`, mostrare le modifiche con `kodosi ide diff` o aprire
l’ultimo commit con `kodosi ide commit HEAD`. Gli agenti di un computer conoscono questi comandi
solo mentre Codice è attivo su quel computer.

Codice mostra il file sul computer della sessione. Se un agente o un’altra sessione lo modifica
mentre scrivi, vedrai la versione più recente, e i tasti non ancora scritti vanno persi. Cmd+S
su Mac o Ctrl+S su Linux e Windows scrive il file subito.

Tieni Codice aperto finché leggi **Salvataggio in attesa**. Kodosi riprova al ripristino
della connessione o al termine del commit. Se chiudi Codice, perdi il testo non salvato.
Se la connessione si interrompe durante un commit, controlla Git prima di riprovare.

Fai clic con il tasto destro su un nome per trovarne la definizione o l’implementazione
in questa cartella. Durante la modifica, usa F12 per la definizione o Alt+F12 per
l’implementazione. Per risultati precisi, Codice usa uno strumento per il linguaggio sul
computer della sessione. Mentre si carica o se manca, puoi scegliere una possibile
corrispondenza per nome. Premi Esc per annullare. Se installi lo strumento suggerito,
scegli **Riprova** senza uscire da Codice.

Uno strumento per il linguaggio può occupare diversi gigabyte di memoria in un progetto grande
mentre è in esecuzione. Per leggere senza, disattiva **Naviga con i server di linguaggio** in
**Impostazioni › Generale › Codice**. La navigazione elenca allora le possibili corrispondenze
per nome e non avvia nulla. In quell’elenco, **Chiedi al server di linguaggio** ottiene una
risposta precisa.

### Documenti dal vivo e pagine

- Documenti (`.docx`), fogli di calcolo (`.xlsx`), presentazioni (`.pptx`), PDF e file di testo
  sono dal vivo: tu, chiunque condivida la sessione e l'agente potete modificarli
  contemporaneamente, mentre restano normali file su disco. Quando un documento contiene revisioni,
  la barra degli strumenti offre un comando per accettarle o rifiutarle. In **Impostazioni ›
  Documenti** puoi attivare o disattivare i singoli visualizzatori, scegliere tra visualizzazione
  impaginata e testo scorrevole, e attivare le pagine scure in modalità scura.
- Le pagine HTML sul canvas vengono eseguite completamente offline, senza accesso alla rete. I link
  in pagine, documenti, fogli di calcolo, slide e PDF si aprono nel tuo browser seguendo le stesse
  regole di sicurezza dei link del terminale (⌘-clic o Ctrl-clic nelle viste modificabili; clic
  normale altrove; tocco su iPhone). I link interni verso slide o celle portano direttamente alla
  destinazione.
- Evidenzia del testo in una pagina o in un documento e fai clic su **Fai una domanda su questo**
  per inviare subito nel terminale, o nel tuo prossimo messaggio nella vista Chat, il nome del
  file e il testo selezionato, così da scrivere la tua domanda.
- Per mostrare a un agente che cosa intendi, fai clic su **Annota** (la matita) in alto nel canvas e
  disegna sulla pagina, sul documento, sull'immagine o sul browser condiviso che hai davanti. Chi
  guarda la stessa cosa vede i tuoi tratti rossi e può disegnare a sua volta. Aggiungi qualche
  parola, se vuoi, e fai clic su **Chiedi**: l'agente riceve immagini di ciò che hai segnato. Su un
  telefono o un tablet un dito disegna e due spostano la pagina. Fai di nuovo clic su **Annota**, o
  premi Esc, per nascondere le annotazioni solo sul tuo dispositivo. Un pallino sul pulsante
  significa che lì ci sono annotazioni in attesa.
- Fai clic destro sulla scheda di un file (o tieni premuto su dispositivo mobile) per salvare una
  copia, rimuovere quel file o tutti i file dal canvas, oppure spostare il file nel Cestino del
  computer host.

### Registrare una riunione sul Mac

In qualsiasi sessione di un agente in esecuzione sul Mac, prova a dire: «Registra questa chiamata
Zoom e prendi appunti. Tutti sanno che la chiamata viene trascritta». Puoi anche fare clic su
**Registra riunione** (la forma d’onda) nella barra dei messaggi della chat della sessione o accanto
al microfono di Dosi, oppure scegliere **Sessione › Registra riunione…** nella barra dei menu.
Scegli l’app della chiamata, **Tutto l’audio di questo Mac** o **Persone in questa stanza** e
conferma che tutti lo sanno. Se usi Soniox, avvia la registrazione nell’app per Mac e conferma che
tutti accettano di inviare l’audio a Soniox, oppure scegli di elaborare la voce sul dispositivo per
questa riunione. Per l’elaborazione locale, Kodosi scarica i modelli vocali la prima volta che apri
il menu. Se usi un hotspot o la modalità «Consumo limitato di dati», aspetta che inizi la
registrazione.

Segui la trascrizione sul canvas. Nelle chiamate, **Tu** indica il tuo microfono. In una stanza,
ogni voce riceve un numero. Fai clic su **Interrompi** nella barra di registrazione o chiedi
all’agente di fermarsi. La registrazione termina anche quando il Mac va in stop o esci da
Kodosi. Se vuoi solo la trascrizione, disattiva **Scrivi le note alla fine** prima di iniziare.

### Browser condiviso

- Fai clic e digita nel browser condiviso esattamente come in un browser normale. L'agente vede le
  stesse pagine e gli stessi accessi, e l'output del suo successivo comando del browser gli dice che
  hai usato il browser.
- Fai clic destro su un testo selezionato nel browser condiviso (o tieni premuto su dispositivo
  mobile) e scegli **Salva in Note** per aggiungerlo alla fine della pagina di oggi in Note.
- Dopo 10 minuti di inattività il browser entra in sospensione, e le sue schede si riaprono quando
  tu o l'agente lo usate di nuovo. La prima volta che apri un browser condiviso su un computer,
  Kodosi scarica automaticamente Kodosi Browser, quindi ci vuole qualche istante.
- Per riutilizzare gli accessi dei tuoi browser nelle sessioni private, fai clic su **Copia…** accanto
  a un browser in **Impostazioni › Browser**. Fai clic su **Rimuovi** per eliminare ciò che hai
  copiato, oppure **Rimuovi tutto** per cancellare tutti gli accessi e i dati dei siti dalle sessioni
  private. Su macOS, se il sistema limita l'accesso ai dati di un browser (come Safari), fai clic su
  **Consenti…** accanto a quel browser per concedere l'Accesso completo al disco.
- All’inizio l’audio è disattivato. Usa l’icona dell’altoparlante per ascoltare la scheda attiva
  su questo dispositivo. Se un video è già in riproduzione, potrebbe essere necessario metterlo
  in pausa e riprenderlo. I comandi di riproduzione valgono per tutti. Quando cambi scheda,
  l’audio si disattiva di nuovo.
- L’icona della chiave mostra le opzioni di accesso. Le passkey rimangono nel browser originale.
  Inserisci il dominio esatto per copiare solo quel sito oppure scegli **Tutti i siti**. Gli
  agenti delle sessioni private su questo computer possono usare gli accessi copiati.
- **Blocca annunci e tracker** è attivo per impostazione predefinita in **Impostazioni › Browser**.
  Fai clic sullo scudo nella barra degli indirizzi per vedere cosa è stato bloccato sul sito
  corrente o disattivare il blocco per quel sito, e gestisci le eccezioni in **Siti esclusi** dentro
  **Impostazioni › Browser**.
- Sempre in **Impostazioni › Browser**, **Previsioni dei moduli da Google** permette a Kodosi
  Browser di chiedere a Google a cosa servono i campi di un modulo, e **Cookie tra siti** permette a
  un sito mostrato dentro la pagina di un altro sito, come un video di YouTube, di riconoscerti lì.
  Entrambe le opzioni restano disattivate finché non le attivi. Kodosi Browser si riavvia quando ne
  cambi una, e le sue pagine aperte si ricaricano.
- Chiunque abbia accesso a una sessione ne vede il canvas e condivide il suo browser. Chiudere la
  sessione svuota il canvas ed elimina gli accessi del browser delle sessioni condivise.

### Lo schermo di un computer

- Per vedere e controllare un computer dal telefono o da un altro computer, attiva la condivisione
  su quel computer: su un Mac, **Consenti ai miei altri dispositivi di vedere e controllare questo
  Mac** in **Impostazioni › Generale**; su Linux e Windows, **Consenti ai miei altri dispositivi di
  vedere e controllare questo computer** in **Impostazioni › Generale**.
  - Per vedere lo schermo di un Mac, consenti a Kodosi di registrarlo. Per controllare il Mac
    serve un'autorizzazione separata. **Consenti…** nelle stesse impostazioni o nel canvas di
    quel Mac apre la sezione corrispondente nelle Impostazioni di Sistema.
  - Su Linux, la condivisione funziona con KDE Plasma 6 e GNOME su Wayland, e con qualsiasi desktop
    su X11, come Xfce, anche uno che raggiungi tramite RDP o VNC. Su KDE e su X11 basta attivare la
    condivisione; GNOME chiede una sola volta se Kodosi può condividere lo schermo e ricorda la tua
    risposta. Un server senza desktop non ha uno schermo da condividere, quindi i tuoi altri
    dispositivi non lo offrono. Se non hai effettuato l'accesso a nessun desktop su un computer con
    un desktop installato, Kodosi avvia il tuo desktop su uno schermo virtuale quando apri lo
    schermo, senza chiedere nulla su quel computer. Lo schermo virtuale richiede Xvfb. Termina, e
    chiude le sue app, quando esci dal desktop, alcuni minuti dopo che nessun dispositivo lo guarda
    più o quando Kodosi si chiude; finché è attivo, Kodosi non si riavvia per un aggiornamento. Se
    il blocco schermo del desktop lo blocca, sbloccalo con la tua password o disattiva il blocco
    nelle impostazioni del desktop.
  - Windows non richiede alcuna autorizzazione. Kodosi non può controllare i programmi eseguiti come
    amministratore, e lo schermo appare bloccato mentre Windows chiede l'approvazione di un
    amministratore. L'icona che indica chi sta guardando può restare nascosta dietro il ^ nella
    barra delle applicazioni finché non la fissi.
- Apri il canvas di una sessione su quel computer e fai clic su **Schermo** (su iPhone, scegli
  **Apri schermo** nel menu delle azioni della sessione), oppure lascia che
  il suo agente esegua `kodosi show screen`. Seleziona un altro monitor o, su un Mac, una sola
  finestra sopra lo schermo, pizzica per ingrandire, e punta, fai clic e scrivi come se fossi
  davanti al computer. Le scorciatoie funzionano in base alla lettera che premi, e ⌘ funziona come
  Ctrl su Linux e Windows. Il testo che copi lì arriva sul tuo dispositivo, e ciò che incolli viene
  dal tuo dispositivo.
- Quando lo schermo non può essere mostrato, indica il motivo in una riga: il computer è bloccato,
  in stop, offline o su un altro account, oppure la condivisione è disattivata. Torna a mostrarsi da
  solo appena la situazione cambia.
- Solo i tuoi dispositivi vedono lo schermo, anche in una sessione che condividi con gli amici.
  Mentre qualcuno guarda, la barra dei menu o l'area di notifica del computer, o una notifica su un
  desktop X11 senza area di notifica, indica quali dispositivi stanno guardando, con un pulsante che
  interrompe la condivisione finché qualcuno davanti al computer non la riattiva.

### Usare un’app nativa

In una sessione privata, chiedi all’agente di usare un’app. Trova da solo il computer e la
finestra. Per usare un altro computer, indicane il nome nella richiesta. Da un altro dispositivo,
**Guarda** mostra la finestra. Fai clic o scrivi nella finestra per mettere in pausa l’agente.
Con **Riprendi**, l’agente vede le modifiche e continua. **Termina controllo** lascia l’app aperta.

Per guidare tu stesso Kodosi su un Mac compatibile, porta l’app in primo piano e scegli
**Menu** > **Controllo in tempo reale**. Non serve un agente in esecuzione. Scrivi
«Where is Dark Mode?» nella barra. Quando il puntatore indica l’interruttore, scrivi «Turn it on».
Per parlare, usa il microfono o ⌘D. Una nuova istruzione sostituisce quella in attesa.
«Stop» lascia aperta la barra.

Nel terminale della sessione, `kodosi desktop use "Editor"` seleziona una finestra e ne legge
i controlli. Se ci sono più risultati, usa `kodosi desktop windows --find "Editor"`, poi
`kodosi desktop use @REF` con il riferimento giusto. `kodosi skill desktop` elenca i comandi.

## 5. Chiedi a Dosi

Dosi coordina gli altri agenti. Attiva **Usa Dosi** in **Impostazioni › Dosi**, poi fai clic
sul volto di Dosi in fondo alla barra laterale (o premi ⌘J) per aprire la chat.

Nelle impostazioni di Dosi, scegli l'agente (Claude Code, Codex o Copilot CLI), l'account, il modello
e il livello di ragionamento. Sul telefono, tocca l'ingranaggio in alto nella chat per modificare
queste impostazioni sul computer selezionato.

<p align="center">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="../media/dosi-still.webp">
    <img src="../media/dosi.gif" width="354" alt="Dal telefono chiedi a Dosi di aggiungere l’aurora boreale a un’immagine sul Mac. La copia appare accanto all’originale.">
  </picture>
</p>

Chiedi a Dosi cosa richiede la tua attenzione, oppure affidagli un compito. Può ispezionare le tue
sessioni e i tuoi progetti, rispondere ai prompt, avviare o chiudere sessioni e inoltrare messaggi.
Quando serve una decisione, Dosi propone dei pulsanti di scelta insieme a un campo per rispondere
con parole tue.

La conversazione con Dosi rimane sincronizzata su tutti i tuoi dispositivi. Su iPhone, iPad e Android puoi
scegliere a quale computer inviare il messaggio proprio sopra il campo di testo (per impostazione
predefinita viene selezionato l'ultimo che ha risposto). I messaggi diretti a un computer offline
restano in coda finché non torna online, e puoi annullare un messaggio in coda con **Non inviare**.

Puoi allegare foto e file a un messaggio per Dosi incollandoli, trascinandoli o scegliendoli con il
pulsante per allegare; Kodosi li invia al computer scelto prima di spedire il messaggio.

Dosi ha un canvas tutto suo, lo stesso che ha una sessione. Quando Dosi mostra lì un file, una
pagina, un sito web o uno schermo, il passaggio corrispondente della sua risposta lo indica: fai
clic sul passaggio per aprirlo. Il pulsante **Canvas** in alto nel pannello di Dosi apre e nasconde
il canvas, e un pallino sul pulsante segnala una novità. Se Dosi è attivo su più dei tuoi computer,
scegli il computer in alto nel canvas. Su iPhone, iPad e Android il pulsante del canvas si trova in
alto nella pagina di Dosi, e un banner ti dice cosa ha appena mostrato Dosi. **Chiedi a Dosi**
inserisce ciò che stai guardando nel tuo prossimo messaggio a Dosi. Solo tu vedi il canvas di Dosi.

Dosi tiene un file di memoria con ciò che conta di te: chi sei, come ti piace che si facciano le
cose, dove si trovano e quali regole seguire. Modificalo sotto **Memoria** in **Impostazioni ›
Dosi** sul tuo computer, o direttamente in `~/.kodosi/dosi/MEMORY.md` (fino a 200 righe e 12 KB).
Si sincronizza su tutti i tuoi computer, cifrato in modo che solo i tuoi dispositivi lo leggano.
Dopo qualche ora di silenzio, Dosi ricomincia da zero: conserva la sua memoria e gli ultimi
messaggi, e cerca nella conversazione precedente quando gli chiedi qualcosa al riguardo. Un piccolo
segno **Nuovo inizio** indica il punto.

Dosi include skill per i compiti più comuni. Chiedigli un briefing del mattino, un riepilogo della
giornata o una revisione di ciò che ha fatto una sessione, oppure digli di affidare del lavoro a un
agente o di mettere in ordine le tue sessioni.

Su iPhone, iPad e Android, tocca il microfono accanto al campo dei messaggi di Dosi per parlare con
Dosi: di norma parli in inglese e Dosi risponde ad alta voce. Risponde quando hai finito il pensiero, e
puoi parlare sopra la sua voce per fermarlo. La conversazione continua a schermo spento e mentre usi
un'altra app, quindi puoi tenere il telefono in tasca e parlare con le cuffie. Per avviare una
conversazione senza aprire Kodosi, di' a Siri «Parla con Dosi in Kodosi» su iPhone o iPad. Su
Android, tieni premuta l'icona di Kodosi e tocca **Parla con Dosi**, oppure aggiungi il riquadro
**Parla con Dosi** alle Impostazioni rapide. Mentre parli, la schermata di blocco mostra Dosi con un
tasto che termina la conversazione. Brevi suoni ti dicono quando Dosi ascolta, quando ha ricevuto le
tue parole e quando la conversazione termina. Mentre parli, Dosi ti dice anche quando una delle tue
sessioni inizia ad aspettarti, ha finito o è fallita. Di' «stop» per fermare Dosi, «say that again»
per riascoltare la risposta e «goodbye» per terminare la conversazione. La conversazione termina
anche quando tocchi il tasto di arresto, quando passi a un'altra pagina di Kodosi, quando le cuffie
si scollegano o quando nessuno parla per qualche minuto. Di norma, il parlato diventa testo sul tuo
dispositivo e la voce di Dosi viene generata lì, quindi nessun audio lo lascia.

La riga di stato accanto al volto di Dosi indica quando sta lavorando, quando ha risposto o quando
attende una tua risposta. Se su quel computer non è ancora installato alcun agente, mostra
**Configura Dosi** e apre **Impostazioni › Dosi**, dove **Installa** ne aggiunge uno. Per
disattivare Dosi su un computer, disattiva **Usa Dosi** in **Impostazioni › Dosi**.

## 6. Aggiungi gli altri tuoi computer e telefoni

Accedi su un nuovo computer con lo stesso account. Sul display compare un codice di verifica e i
tuoi dispositivi esistenti ti chiedono di approvarlo. Fai clic su **Approva** su un computer già
approvato e inserisci il codice, oppure scansionalo da un telefono già approvato.

Aggiungere un telefono o un tablet richiede una sola scansione: su un computer già approvato apri
**Impostazioni**, fai clic su **Mostra un codice** in **Aggiungi un dispositivo** e scansionalo con
il nuovo dispositivo. Dopo l'approvazione, le sessioni di tutti i tuoi computer compaiono ovunque.

### Avviare sessioni da remoto

Per avviare una sessione su un altro computer, seleziona quel computer sul lato destro della barra
del launcher.
Ogni computer ricorda fino a 48 cartelle recenti. Cerca per nome o percorso oppure
usa **Scegli una cartella…** per esplorare le cartelle a partire dalla cartella Inizio.
La freccia verso l’alto apre la cartella superiore. Il pulsante in basso seleziona la cartella aperta.
Su iPhone e iPad tocca `+` in
**Sessioni** oppure accanto a uno specifico computer. Sul computer di destinazione deve essere
aperto Kodosi, oppure deve essere in esecuzione `kodosi host` in un terminale.

Quando due dei tuoi dispositivi riescono a raggiungersi direttamente, il traffico di sessioni e
browser viaggia in modalità peer-to-peer per ridurre la latenza. Sulla rete locale, macOS, iOS e
Android chiedono una sola volta l'autorizzazione alla rete locale; se viene rifiutata, il traffico
passa attraverso il server relay.

### Sospensione e computer attivo

Un computer non va in sospensione da solo mentre un agente lavora in una delle sue sessioni, e può
tornare in sospensione qualche minuto dopo che i suoi agenti si sono fermati. Un agente che aspetta
la tua risposta non lo tiene attivo. Per cambiarlo, scegli **Computer** dal menu accanto al
tuo account, seleziona il computer e imposta **Resta attivo**: **Mentre gli agenti lavorano**,
**Sempre** o **Disattivato**. Un clic destro su un computer nella barra laterale offre
**Impostazioni del computer**, che apre **Computer** su quel computer. Su un telefono, apri
**Computer** da **Altro** o dalla sua icona nella barra, e tocca un computer per aprire la
sua pagina. **Sempre** tiene attivo un computer solo finché è collegato alla corrente; a batteria,
resta attivo mentre gli agenti lavorano. Puoi sempre sospendere un computer tu.

Per sospendere un altro dei tuoi computer, fai clic su **Sospendi…** su di esso, in **I miei
computer** (su un telefono, nella sua pagina). Le sue sessioni restano in pausa finché non si
riattiva. Se poi niente potesse riattivarlo, Kodosi te lo dice prima. **Computer** mostra anche gli
agenti di ogni computer e le loro versioni: **Installa** mette un agente su quel computer, e
**Aggiorna** lo porta alla sua versione più recente. Se una delle due non riesce, **Esegui in una
sessione** apre una sessione su quel computer con il comando, così vedi cosa dice e puoi rispondere.

### Riattivare un computer

Per riattivare un computer in sospensione, fai clic su **Riattiva** su di esso, in **I miei
computer** (su un telefono, nella sua pagina), in una delle sue sessioni o nell'elenco dei computer
di una nuova sessione. Il segnale di riattivazione deve partire dalla rete del computer in
sospensione. Kodosi lo invia dal dispositivo che stai usando quando è sulla stessa rete, altrimenti
da un altro dei tuoi computer attivi su quella rete. Un iPhone o un iPad lo chiede sempre a uno dei
tuoi computer.

Un computer si riattiva tramite cavo di rete, non tramite Wi-Fi, e solo con Wake-on-LAN attivo. **I
miei computer** mostra se Kodosi può riattivare ogni computer.

Un Mac invia il segnale di riattivazione solo se Kodosi può usare la rete locale. Consentilo in
Impostazioni di Sistema, in **Privacy e sicurezza**. Da Android 17, un telefono o un tablet ha
bisogno della stessa cosa: attiva **Rete locale** nelle **Impostazioni** di Kodosi, che Android
chiama «Dispositivi nelle vicinanze».

Per esserne certo, fai clic su **Verifica…** accanto a **Riattivazione dalla sospensione** su un
computer attivo, in **Computer** (su un telefono, nella sua pagina). Kodosi lo sospende, lo
riattiva e conserva il risultato: dopo una riattivazione riuscita lì compare un segno di spunta.
Resta vicino al computer per la prima verifica: se non si riattiva, riattivalo a mano. Un PC Windows
con Modern Standby non ha **Verifica…**, perché Windows non mostra alle app quando va in
sospensione.

### Chiavi di recupero

Crea una chiave di recupero in **Impostazioni** e conservala in un luogo sicuro. Se dovessi perdere
tutti i tuoi dispositivi, accedi da uno nuovo e seleziona **«Usa la mia chiave di recupero»** per
mantenere amici e progetti. Rimuovi i dispositivi smarriti da uno qualsiasi dei dispositivi
rimasti; in caso di furto, genera subito dopo anche una nuova chiave di recupero.

## 7. Lavora con gli amici

Apri **Amici** dal menu accanto al tuo account. Invia il tuo invito, oppure incolla l'invito o il
nome utente di un amico. L'uso di un invito permette a Kodosi di verificare
automaticamente l'identità del tuo amico. Su dispositivo mobile puoi mostrare il tuo invito come
codice QR che un amico può scansionare con la fotocamera o dentro Kodosi; prima dell'invio della
richiesta dovrà comunque confermare di fidarsi di te.

<p align="center"><img src="../media/friends.webp" width="900" alt="La pagina Amici che mostra due amici verificati."></p>

### Condividere una sessione

Apri il menu delle azioni nell'intestazione della sessione, fai clic su **Condividi** e seleziona
amici o progetti. Chiunque riceva la condivisione ottiene il pieno controllo con le tue
autorizzazioni di sistema su quella macchina. Le altre tue sessioni restano private. Puoi
condividere da qualsiasi tuo dispositivo, anche dal telefono, finché il computer che esegue la
sessione è online. Kodosi ti chiede conferma ogni volta che qualcuno di nuovo ottiene l'accesso.

### Progetti

Un progetto riunisce sessioni provenienti da qualsiasi cartella o computer insieme a una chat
condivisa e a un elenco di attività. Fai clic su `+` accanto a **Progetti**, poi avvia nuove
sessioni nel progetto (o condividi quelle esistenti al suo interno) e invita gli amici quando sei
pronto.

<p align="center"><img src="../media/project.webp" width="900" alt="Claude Code aggiorna i turni per innaffiare l’orto comune. Nella chat del progetto, Codex conferma che c’è qualcuno per ogni giorno dal lunedì al venerdì."></p>

- Una sessione di un progetto arriva ai membri che sono amici del suo proprietario, e ogni membro
  può condividere le proprie. Se qualcuno vi condivide sessioni e non siete ancora amici, il progetto
  lo indica e propone di aggiungerlo. Chi si unisce in un secondo momento vede subito l'intera
  cronologia della chat e le sessioni dei propri amici. I file restano sul computer host di ciascuna
  sessione.
- Crea attività libere, prendile in carico, rilasciale, chiudile con una nota riassuntiva o
  riaprile.
- Collega repository GitHub o Gitea per sincronizzare le issue con le attività: aggiornare
  un'attività collegata aggiorna la relativa issue. GitHub utilizza l'accesso di `gh` o il
  credential helper di Git; Gitea utilizza il credential helper di Git oppure `KODOSI_GITEA_TOKEN`
  insieme a `KODOSI_GITEA_URL`. Le credenziali non lasciano mai il tuo computer.
- Menziona una sessione in chat con `@<session-name>` per recapitare il messaggio (accompagnato
  dal tuo nome e dal progetto) direttamente all'agente in esecuzione lì; sarà l'agente a decidere
  come rispondere. Claude Code, Copilot CLI e Antigravity CLI dentro Kodosi (oltre a Codex, Cursor
  e OpenCode quando avviati da Kodosi, con OpenCode su macOS e Linux) sanno automaticamente di
  trovarsi in Kodosi. Esegui `kodosi skill` per stampare la
  [skill](../../runtime/skills/kodosi/SKILL.md) per qualsiasi altro agente. Dentro una sessione di
  Kodosi, i comandi di progetto rilevano automaticamente il progetto corrente; all'esterno, passa
  `--project <name>`.
- Eliminando un messaggio inviato da te o dal tuo agente, al suo posto tutti vedono un segnaposto
  di messaggio eliminato. **Svuota chat** nasconde la cronologia fino a quel momento su tutti i tuoi
  dispositivi, lasciandola intatta per gli altri membri.

## 8. Usa la riga di comando

La CLI `kodosi` controlla esattamente le stesse sessioni dell'app desktop, e ogni modifica
compare subito nell'app.

| Comando | Cosa fa |
| --- | --- |
| `kodosi session start --agent claude --prompt "fix the failing test"` | Avvia un agente con le ultime impostazioni usate. Puoi sostituirle con `--account`, `--model`, `--effort`, `--context`, `--fast`, `--permissions`, `--output` e `--chat`. |
| `kodosi session start --directory <repository> --branch <name>` | Avvia una sessione su un nuovo branch dentro il proprio worktree Git. |
| `kodosi session start --computer <computer> --directory <folder>` | Avvia una sessione su un altro dei tuoi computer. I percorsi relativi e `~` fanno riferimento alla tua directory home su quella macchina. Usa `kodosi devices list` per vedere quali computer sono online. |
| `kodosi agent list` | Elenca gli agenti installati, i loro account e le ultime impostazioni usate. |
| `kodosi agent usage` | Mostra l'utilizzo del piano e gli orari di ripristino per gli account connessi di Claude Code, Codex, Copilot CLI e Antigravity CLI, anche senza sessioni aperte. |
| `kodosi session list` | Elenca le sessioni con i loro nomi e ID (puoi passare uno qualsiasi dei due come `<session>`). |
| `kodosi session read <session>` | Stampa il contenuto attuale dello schermo. Aggiungi `--history` per includere la cronologia di scorrimento, oppure `--conversation` per stampare invece la conversazione dell'agente come la mostra la chat. |
| `kodosi session message <session> "Can you review my branch?"` | Invia un messaggio all'agente di una sessione, indicando mittente e provenienza. |
| `kodosi session agent <session> --model sonnet` | Cambia modello, livello di ragionamento, modalità veloce o autorizzazioni di un agente in esecuzione. |
| `kodosi session input <session> --enter "make test"` | Digita del testo in un terminale. |
| `kodosi session keys <session> ctrl-c` | Invia sequenze di tasti a un terminale. |
| `kodosi session wait <session> --until done,failed` | Resta in attesa finché la sessione non entra in uno degli stati indicati. |
| `kodosi session show <session>` | Porta in primo piano la sessione nell'app. |
| `kodosi dosi say "What needs me?"` | Invia un messaggio a Dosi (aggiungi `--file <path>` per allegare file). Usa `kodosi dosi show` per stampare la conversazione e `kodosi dosi stop` per annullare un turno. |
| `kodosi show <file>` | Apre un file sul canvas di questa sessione, che si apre per chi sta guardando la sessione. Usa `kodosi show <address>` per aprire un URL nel suo browser condiviso, `kodosi show browser` per portare in vista il browser così com'è, `kodosi show screen` o `kodosi show window <words>` per mostrare lo schermo del computer ai dispositivi del suo proprietario, `kodosi canvas` per elencare gli elementi sul canvas e `kodosi canvas remove <file>` per rimuoverne uno. |
| `kodosi browser open <address>` | Apre un URL nel browser condiviso di questa sessione (funzionano anche tutti gli altri comandi di agent-browser). |
| `kodosi skill` | Stampa la skill dell'agente per collaborare in Kodosi; `kodosi skill canvas` stampa la skill per il canvas. |
| `kodosi dosi skill` | Stampa la skill che permette a un altro agente di agire come Dosi. |
| `kodosi devices sleep <computer>` | Sospende un altro dei tuoi computer. Le sue sessioni restano in pausa finché non si riattiva. `kodosi devices keep-awake` con `agents`, `always` o `never` sceglie quando questo computer resta attivo. |
| `kodosi devices wake <computer>` | Riattiva un tuo computer in sospensione e attende che sia online. `kodosi devices check-wake <computer>` controlla che Kodosi possa riattivare un computer. `kodosi devices list` mostra se Kodosi può riattivare ogni computer. |
| `kodosi host` | Esegue l'host in modo indipendente, così le sessioni restano attive anche dopo aver chiuso l'app. Usa `kodosi host stop` per arrestare un host in background. |

`message`, `input` e `keys` rifiutano di essere eseguiti mentre stai digitando attivamente in quel
terminale. `message` si rifiuta anche mentre l'agente è in attesa di una risposta umana.

## Se qualcosa non si connette

- Verifica che il computer host della sessione sia online con Kodosi in esecuzione e che la
  sessione sia ancora condivisa.
- Un dispositivo appena aggiunto potrebbe essere ancora in attesa di approvazione, oppure un amico
  la cui identità è cambiata potrebbe dover essere verificato nuovamente in **Amici**.
- Dopo un'interruzione della connessione, Kodosi mostra di nuovo lo stato attuale. Se una sessione
  remota mostra **Offline**, questo dispositivo non riesce a raggiungere il server: controlla la
  connessione di rete. Kodosi si riconnette automaticamente, oppure puoi fare clic su **Riprova**
  per ritentare subito.
- Quando un computer host va offline, le sue sessioni si riconnettono automaticamente appena torna
  online (a meno che non siano state chiuse nel frattempo). Per rimuovere dalla lista una sessione
  offline, fai clic sulla sua `×`: **Nascondi finché non torna** la nasconde temporaneamente,
  mentre **Chiudi per sempre** la chiude definitivamente appena il computer si riconnette.
- Se Kodosi avvisa che la consegna del tuo input è incerta, controlla lo schermo del terminale
  prima di eseguire di nuovo il comando.
