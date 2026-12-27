# Prise en main

[English](../GETTING_STARTED.md) · [Deutsch](../de/GETTING_STARTED.md) · [Ελληνικά](../el/GETTING_STARTED.md) · [Español](../es/GETTING_STARTED.md) · **Français** · [Italiano](../it/GETTING_STARTED.md) · [日本語](../ja/GETTING_STARTED.md) · [한국어](../ko/GETTING_STARTED.md) · [简体中文](../zh-Hans/GETTING_STARTED.md)

[Téléchargez Kodosi](README.md#obtenir-kodosi) pour votre ordinateur. Les raccourcis ci-dessous
utilisent les touches macOS ; sous Linux et Windows, remplacez ⌘ par Ctrl+Maj, sauf mention
contraire.

## 1. Se connecter

Ouvrez Kodosi et cliquez sur **Se connecter** en bas de la barre latérale. Kodosi ouvre votre
navigateur pour vous authentifier. Depuis un terminal, vous pouvez exécuter `kodosi auth login`
pour obtenir un code d'appareil à saisir dans n'importe quel navigateur.

Vous pouvez lancer des sessions locales sans vous connecter. Connectez-vous pour relier vos autres
ordinateurs, ajouter des amis et utiliser les projets.

## 2. Lancer un agent

Appuyez sur ⌘N (ou cliquez sur **Nouveau**) pour ouvrir le lanceur. Choisissez un agent et
un dossier, sélectionnez si besoin un compte, un modèle et un niveau d'effort, saisissez un premier
prompt, puis appuyez sur Retour. Kodosi saisit la commande de lancement dans un nouveau shell.

<p align="center"><img src="../media/launcher.webp" width="714" alt="Le lanceur sur Mac avec Claude Code, un dossier et un premier prompt. Chat est sélectionné à côté de Démarrer."></p>

Si un agent n'est pas encore installé, le lanceur affiche sa commande d'installation.

### Ouvrir des sessions rapidement

- Appuyez sur ⌘D (Ctrl+Maj+O sous Linux et Windows) pour ouvrir un shell simple dans le dossier de la
  session sélectionnée.
- Appuyez sur ⌘T (Ctrl+Maj+T) pour ouvrir une nouvelle session avec l'agent, le compte et les
  réglages de la session sélectionnée.
- Cliquez sur le bouton `+` à côté d'un dossier dans la barre latérale pour lancer une autre
  session avec l'agent qui tourne déjà dans ce dossier, en reprenant le même compte et les mêmes
  réglages (ou un shell simple si aucun agent n'y tourne).

### Raccourcis clavier

Les raccourcis reprennent ceux par défaut de Ghostty et sont personnalisables dans **Réglages ›
Raccourcis** :

- ⌘1 à ⌘9 (Alt+1 à Alt+9 sous Linux et Windows) : passer à une session selon sa position.
- ⌥⌘ + touches fléchées (Ctrl+Alt + touches fléchées) : passer à une session voisine.
- ⌘W : fermer la session sélectionnée.
- ⌘F : rechercher des mots dans le chat où vous travaillez.
- ⌥⌘C, ⌥⌘B et ⌥⌘G (Ctrl+Alt+C, B et G) : basculer une session entre chat et terminal, afficher ou
  masquer son canvas, et passer de la vue unique à la vue en grille.
- ⌘↑ et ⌘↓ : sauter d'une invite de commande à l'autre dans zsh et dans les versions récentes de
  bash (mais pas dans bash 3.2 fourni avec macOS).

### Autorisations, verbosité et mode rapide

- Par défaut, les agents démarrent sans restriction, afin de pouvoir modifier des fichiers et
  exécuter des commandes sans vous demander confirmation. Antigravity CLI fait exception : il
  démarre dans son propre mode automatique, qui demande confirmation avant toute action
  irréversible. Sur Mac, cliquez sur le mode d’autorisation actuel à côté du modèle. Sous Linux et
  Windows, cliquez sur **Plus**. Sélectionnez **Demander** pour que l’agent vous demande d’abord
  l’autorisation. Avec **Auto**, le contrôle de sécurité propre à l'agent
  approuve ce qui est sans risque et vous consulte pour le reste.
- Dans ce même menu, vous pouvez régler la verbosité de sortie de Claude Code, Codex et Antigravity
  CLI dans son terminal (réglée par défaut sur **Discrète**).
- Claude Code et Codex proposent un mode rapide (réponses plus rapides pour un coût plus élevé),
  activable à côté des sélecteurs de modèle et d'effort. Le mode rapide ne s'applique qu'à ce
  lancement et se désactive automatiquement au lancement suivant.
- Pour les modèles de Copilot CLI qui proposent une fenêtre de contexte plus longue, choisissez-la
  en lançant une session. Une fenêtre plus longue coûte souvent plus cher, et **Auto** garde le
  choix de Copilot.

### Comptes et changement à la volée

- L'ajout d'un nouveau compte lui attribue un dossier de configuration isolé, par exemple
  `~/.claude-work`. Kodosi détecte également les comptes définis via des alias de shell, comme
  `alias cw='CLAUDE_CONFIG_DIR=~/.claude-work claude'`.
- Pendant qu'un agent tourne, utilisez le bouton d'actions (deux curseurs) dans l'en-tête pour
  changer son modèle, son niveau d'effort, sa fenêtre de contexte, son mode rapide et (pour les
  agents pris en charge) ses autorisations sans le relancer. Kodosi envoie la commande slash propre
  à l'agent dès que le tour en cours se termine ; Copilot CLI change son niveau d'effort et sa
  fenêtre de contexte via son chat. Notez que Claude Code mémorise aussi les changements de modèle,
  d'effort et de mode rapide pour les conversations suivantes.
- Quand vous renommez une session, Claude Code et Copilot CLI renomment aussi leur conversation, et
  une session que vous avez nommée les lance sous son nom, pour que leurs propres listes de
  conversations correspondent.

### Liens, images, worktrees et thèmes

Maintenez ⌘ et cliquez sur un lien (Ctrl-clic sous Linux et Windows) pour l'ouvrir dans le
navigateur par défaut de l'appareil que vous utilisez ; maintenez aussi Maj si le programme en
cours capture la souris. Sur iPhone, touchez un lien (désactivé lorsqu'un programme capture la
souris). Kodosi demande confirmation avant d'ouvrir un lien dans une autre app et bloque les URL
`localhost` provenant d'ordinateurs distants. Un fichier qui pourrait s'exécuter à l'ouverture, ou
qui se trouve sur un autre ordinateur, s'affiche à la place sur le canvas de la session.

Pour transmettre une capture d'écran ou une image à un agent, collez-la avec ⌘V (Ctrl+Maj+V sous
Linux et Windows, ou Coller sur iPhone). Kodosi l'enregistre sur la machine hôte de la session et
colle le chemin du fichier pour que l'agent puisse la joindre, en affichant la progression de
l'envoi pour les sessions distantes. Le raccourci de collage propre à l'agent (comme Ctrl+V dans
Claude Code) continue de lire le presse-papiers de la machine sur laquelle l'agent s'exécute.

Pour donner un autre fichier à un agent, déposez-le sur le terminal ou collez un fichier copié. Dans
une session de votre propre ordinateur, Kodosi tape le chemin du fichier ; dans une session d'un
autre ordinateur, il y envoie d'abord le fichier, jusqu'à 32 Mo par fichier, et tape le chemin de la
copie, que la session garde jusqu'à sa fermeture.

Pour donner à un agent une copie isolée d'un dépôt Git, survolez le dossier du dépôt dans la barre
latérale, cliquez sur le bouton de branche et saisissez un nom de branche. Kodosi ouvre la session
dans un nouveau worktree Git et le supprime automatiquement à la fermeture de la session si rien n'a
changé. Vous pouvez choisir où sont stockés les worktrees dans **Réglages › Terminal**.

L'en-tête de la session indique combien de lignes la branche a ajoutées et supprimées. Cliquez sur les
chiffres pour voir les modifications dans le canvas.

Chaque terminal est clair ou sombre comme Kodosi sur son ordinateur hôte, sur tous les appareils
qui l'affichent. Les programmes à l'intérieur du terminal reçoivent les notifications de thème, de
sorte que des outils comme Claude Code (avec `/theme` réglé sur Auto) s'adaptent automatiquement.
Si vous préférez des terminaux sombres lorsque Kodosi est en mode clair, activez **Garder les
terminaux sombres** dans **Réglages › Terminal**.

### Notes

Appuyez sur ⌘P ou choisissez **Notes** dans le menu à côté de votre compte
pour ouvrir votre propre carnet dans sa propre fenêtre. Il reste ouvert à côté de vos sessions
jusqu'à ce que vous le fermiez, et sur un Mac ou un ordinateur Windows, la punaise en haut de la
fenêtre le garde au-dessus de vos autres fenêtres. Sur un téléphone, il a sa propre icône dans la
barre ; dans **Réglages › À côté de Sessions**, vous choisissez les emplacements qui y ont une
icône, et leur ordre. Sur un iPad ou une tablette Android, c'est l'un des onglets. Vos notes
n'appartiennent qu'à vous : elles sont chiffrées de bout en bout, restent synchronisées sur vos
appareils, et aucune des personnes avec qui vous partagez une session ou un projet ne peut les
voir.

Sur Mac, faites un clic droit sur l'icône de Kodosi dans le Dock et choisissez **Ouvrir Notes**
pour ramener la fenêtre du carnet au premier plan.

Un ordinateur a son carnet avant que vous vous connectiez, et ce que vous y écrivez rejoint votre
compte à la connexion. Vos notes s'ouvrent aussi sans connexion réseau et après la déconnexion :
elles restent sur l'appareil et se synchronisent à nouveau dès que vous êtes connecté.

- **Notes** affiche ce que vous écrivez. Cliquez sur **Nouvelle note**, ou appuyez sur ⌘N (Ctrl+N
  sous Linux et Windows). Vous pouvez nommer la note maintenant ou plus tard. **Ajouter une
  catégorie** classe la note, le menu à côté de **Nouvelle note** affiche une seule
  catégorie, et la loupe cherche dans toutes vos notes. Dans le menu **Plus** d'une note, **Épingler
  la note** la garde en haut de la liste et **Supprimer la note** la supprime.
- **Calendrier** contient une page par jour. Écrivez à quoi sert la journée et vos tâches en
  dessous, et passez d'un jour à l'autre dans le mois, avec la rangée de la semaine en bas ou, sur
  un téléphone ou une tablette, avec les flèches à côté de la date. Les tâches que vous laissez
  ouvertes passent à aujourd'hui la prochaine fois que vous ouvrez vos notes.
- Commencez une ligne par `[]` et une espace pour en faire une tâche. Cliquez sur la case d'une
  tâche, ou appuyez sur ⌘Return (Ctrl+Entrée sous Linux et Windows), pour la cocher.
- Tapez `/` au début d'une ligne pour ajouter un titre, une liste, un tableau, une citation, un bloc
  de code, un séparateur, un croquis, un fichier ou la date et l'heure. **Joindre un fichier**
  ajoute des images et de petits fichiers qui se synchronisent avec la note ; sur un ordinateur, un
  fichier plus volumineux est ajouté avec son nom et son emplacement sur cet ordinateur, et
  **Afficher dans le dossier** sur sa carte l'y affiche.
- **Dessiner** fait apparaître trois stylos à côté de la page et, sur un téléphone, en rangée sous
  le titre. Chacun garde sa pointe, sa couleur et son épaisseur : cliquez sur l'un d'eux pour le
  prendre, et une nouvelle fois pour le modifier. La gomme, le lasso, les formes et le papier sont à
  côté. Sur un ordinateur, vous dessinez à la souris ou au trackpad, et sur iPad ou sur une tablette
  Android le stylet dessine sur n'importe quelle page, même à côté du texte. Le bouton en haut à
  droite range tout sauf la page, et le fait revenir.
- Pour interroger un agent, utilisez la barre avec le **K** en bas d'une note. La page accompagne
  votre question, écriture manuscrite comprise : vous pouvez donc écrire la question sur la page
  elle-même et cliquer simplement sur **Demander**. Sélectionnez du texte ou entourez des traits au
  lasso pour n'interroger que sur cette partie. Cliquez sur le nom dans la barre pour choisir Dosi,
  l'une de vos sessions ou **Nouvelle session…**. Activez **Croquis** pour recevoir un dessin en
  réponse. Continuez à écrire pendant que l'agent travaille : la réponse s'ajoute sous votre texte,
  et **Annuler** la retire.
- Choisissez **Masquer** pour réduire la barre à un petit bouton avec le **K** et le nom de
  l'agent. Cliquez dessus pour rouvrir la barre. Cet appareil mémorise votre choix pour toutes
  les notes et tous les jours du calendrier.
- Dans le menu **Plus** d'une note, **Ajouter depuis le canvas** place sur la page un croquis ou une
  image qu'un agent vous a montré. **Remplacer le croquis** conserve vos annotations manuscrites.
  Sur les images, la gomme n'efface que vos traits.
- **Partager**, dans le même menu, copie la note, ou le texte que vous avez sélectionné, en Markdown
  ou en texte brut et l'exporte en fichier `.md`, et **Importer .md**, sous la liste, transforme des
  fichiers Markdown en notes.
- **Utiliser comme page de prompts**, dans le menu **Plus** d'une note, fait de la note une liste de
  prompts. Écrivez un nom et le prompt en dessous, en laissant une ligne vide entre deux prompts.
  Cliquez sur le bouton de copie à côté d'un nom, ou appuyez sur ⌘C (Ctrl+C) sans rien sélectionner,
  pour copier le prompt. Sur un ordinateur, le carnet reste ouvert ; sur un téléphone ou une
  tablette, il laisse la place à Sessions, pour que vous puissiez coller le prompt directement dans
  une session.

### Fermeture, sortie et autorisations macOS

Chaque session est un vrai shell qui tourne sur son ordinateur hôte. **Réduire** masque une session
tout en la laissant active ; **Fermer** met fin au shell et à ses processus enfants. Fermer la
fenêtre de l'app laisse tourner Kodosi et vos sessions dans la barre des menus ou la zone de
notification (sauf sur les bureaux Linux dépourvus de zone de notification, où fermer la fenêtre
quitte Kodosi). La première fois que vous la fermez pendant que des sessions tournent, Kodosi vous
demande s'il doit rester actif ou quitter. Vous pouvez modifier le comportement à la fermeture de la
fenêtre dans **Réglages**.

Lorsque vous quittez Kodosi, vos sessions s'arrêtent et Kodosi enregistre l'état de leur écran
localement sur votre machine (jamais sur le serveur). À la prochaine ouverture de Kodosi, vos
sessions se rouvrent dans les mêmes dossiers, projets et emplacements sur la scène, avec leur
écran précédent et leur historique de défilement au-dessus d'une nouvelle invite (faites défiler
vers le haut sous Windows pour les voir). Claude Code, Codex et Copilot CLI reprennent
automatiquement leurs conversations, et conservent également sous macOS et Linux le modèle,
l'effort, le mode rapide, les autorisations et la verbosité choisis. Si Kodosi ne parvient pas à
identifier la conversation qu'exécutait un agent, celui-ci affiche la liste de ses conversations
pour vous laisser en sélectionner une.

Kodosi installe les mises à jour tout seul lorsque personne ne l'utilise, qu'aucun agent n'est
occupé et qu'aucun autre programme ne tourne dans un terminal. Pour choisir vous-même le moment,
désactivez **Mettre à jour automatiquement** dans **Réglages › Général**. Si vous redémarrez
vous-même pour une mise à jour, les agents qui étaient au milieu d'une tâche continuent ensuite.
Après tout autre arrêt, un tel agent attend que vous appuyiez sur **Continuer** dans sa session.

Sur macOS, les programmes lancés dans Kodosi héritent des autorisations macOS accordées à Kodosi,
comme dans toute autre app de terminal. Si macOS empêche un programme de modifier une autre app,
activez Kodosi dans **Gestion des apps** (accessible depuis **Réglages › Général**). Vous pouvez
également y accorder **Contrôle de l'appareil et accès aux données** (appelé **Accessibilité**
avant macOS 27) et **Enregistrement de l'écran et des sons du système** pour les outils qui
automatisent des apps ou capturent l'écran.

## 3. Voir quel agent a besoin de vous

L'icône de chaque session indique son état actuel :

| Indicateur | Signification |
| --- | --- |
| Lumière chaude tournant autour de l'icône | En cours (un anneau qui se remplit indique le pourcentage d'avancement lorsqu'il est signalé). |
| Main, point d'interrogation ou clé | En attente de votre approbation, de votre réponse ou de votre connexion. |
| Coche verte | Terminé. |
| Triangle d'avertissement jaune | Échec. |

La coche et l'avertissement disparaissent dès que vous ouvrez cette session sur n'importe lequel de
vos appareils.

Lorsqu'une session passe en attente, termine ou échoue, Kodosi vous avertit une seule fois sur
l'appareil que vous utilisez réellement :

- Si Kodosi est au premier plan, vous voyez simplement l'indicateur d'état.
- Si vous utilisez une autre app sur un ordinateur, Kodosi y affiche une notification de bureau.
- Si vous n'êtes devant aucun de vos ordinateurs, Kodosi envoie une notification push sur votre
  téléphone. Si une session en attente n'a toujours pas été consultée au moment où vous quittez votre
  ordinateur, la notification est alors relayée sur votre téléphone.

Seules les sessions en attente émettent un son de notification. Vous pouvez couper les notifications
par appareil dans **Réglages**. Un téléphone ou une tablette vous demande si Kodosi peut vous
avertir la première fois que vous y quittez une session. Les programmes signalent leur état à l'aide
du [Program Status Protocol](https://www.superlogical.com/rex/docs/build/program-status) ou des
séquences standard de progression de terminal ; les programmes qui ne remontent pas d'état
n'affichent simplement aucun indicateur.

### Vue Chat

Les sessions exécutant Claude Code, ainsi que Codex et Copilot CLI lorsqu'ils sont lancés par
Kodosi, proposent également une vue **Chat** dans l'en-tête de la session. Le chat affiche vos
messages, les réponses et l'activité des outils de l'agent, ainsi que ses questions en attente avec
des boutons cliquables. Vous pouvez répondre à l'agent ou l'arrêter directement depuis le chat ;
si vous saisissez un texte libre pendant qu'il pose une question, cela lui indique quoi faire à la
place. Tout ce que vous faites dans le chat se répercute aussi dans le terminal sous-jacent.

Les agents qui proposent un chat s’ouvrent par défaut dans le **Chat**. Pour démarrer dans le
**Terminal**, utilisez le sélecteur à côté de **Démarrer** sur Mac ou **Plus › S’ouvre dans**
sous Linux et Windows. Vous pouvez aussi modifier **S’ouvre dans** sous **Réglages › Agents** sur votre
ordinateur. Sur téléphone ou tablette, l’option **Les agents s’ouvrent dans** des Réglages
s’applique à tous les agents de vos ordinateurs en ligne.

Sur Mac et Linux, Antigravity CLI utilise des conversations distinctes pour le chat et le
terminal. Choisissez la vue avant de démarrer. La connexion se fait toujours dans le terminal.

Pour envoyer des images ou d'autres fichiers avec votre message, collez-les dans le champ de
message, déposez-les sur le chat ou choisissez-les avec le bouton de pièce jointe sur iPhone, iPad
et Android. Kodosi compresse les images avant de les envoyer et envoie les autres fichiers tels
quels. Le bouton de copie sous la réponse qui termine un tour copie cette réponse telle qu'elle a
été écrite et, sur un ordinateur, le même bouton apparaît à côté d'un de vos messages quand vous le
survolez. Sur un téléphone ou une tablette, maintenez le doigt sur n'importe quel message, même un
message qui attend encore l'agent, pour le copier.

Le chat affiche vos images, celles collées dans le terminal de l'agent et celles que l'agent dessine.
Sous le résumé des étapes, vous voyez ce qu'un outil a montré à l'agent. Les deux premières images
restent visibles même quand les étapes sont repliées. Cliquez ou touchez **+3**, par exemple, pour
ouvrir la première des trois images suivantes. Si un outil indique seulement le nom du fichier
image qu'il a lu ou écrit, ce nom s'affiche à la place de l'image. Cliquez ou touchez une image
pour l'agrandir, puis utilisez les flèches du clavier ou balayez l'écran pour voir les autres.

Dans le chat, tapez `@` pour mentionner un autre de vos agents en cours d'exécution afin que les
deux puissent se parler : Kodosi indique à l'agent du chat de qui il s'agit et comment lui écrire.
Pour transmettre le travail d'un agent à l'agent du chat, faites glisser la session de cet agent
sur le chat et choisissez **Transmettre** ou, sur un téléphone, maintenez le doigt sur l'agent dans
la liste `@`. L'agent du chat lit la conversation de l'autre agent et poursuit le travail ; l'autre
agent ne reçoit aucun message.

Avec Claude Code, la roue dentée sous le champ de message, ou `/config`, ouvre les réglages de
Claude Code. Claude Code vérifie et enregistre chaque modification, et dit pourquoi quand il en
refuse une.

Avec Copilot CLI, la vue d'utilisation du chat affiche aussi les crédits IA consommés par la
conversation, ainsi que leur limite si vous en avez fixé une dans Copilot CLI.

Sur Mac, iPhone, iPad et Android, sélectionnez le micro à côté du champ de message pour dicter du
texte. Sélectionnez ✓ pour conserver le texte dans le brouillon ou × pour annuler uniquement
cette dictée. Une longue pause ou la fermeture du chat coupe le micro et conserve le texte
affiché. Relisez le brouillon, puis sélectionnez **Envoyer**. La dictée n’envoie jamais de
message automatiquement. Par défaut, la voix est convertie en texte sur votre appareil et le son
y reste.

Pour parler dans plusieurs langues, connectez-vous et activez **Utiliser Soniox pour la voix**
dans Réglages (Général sur Mac). Saisissez votre propre clé de projet Soniox et la région du
projet. Autorisez la transcription et la synthèse vocale en temps réel ainsi que la consultation
de la liste des modèles. Choisissez **Vérifier et activer**. La clé et votre choix sont
synchronisés sous forme chiffrée avec vos appareils approuvés. Soniox reçoit le son à transcrire,
y compris les dictées, et le texte à lire à voix haute, notamment les réponses de Dosi. Soniox
vous facture directement. Désactivez cette option pour revenir au traitement local de la voix.
Le **Contrôle en direct** traite toujours la voix sur l’appareil.

## 4. Voir ce qu'un agent affiche sur le canvas

Les agents peuvent afficher des pages HTML, du Markdown, des images, des PDF, des documents Office,
des feuilles de calcul, des présentations ou des apps web en cours d'exécution sur un **canvas** à
côté de la session, et piloter un navigateur partagé. Par défaut, le canvas s'ouvre automatiquement dès
que l'agent affiche ou met à jour un élément pendant que vous regardez cette session (sauf si vous
l'avez fermé). Pour ne l'ouvrir que vous-même, désactivez **Ouvrir le canvas automatiquement**
dans **Réglages › Général**.

Claude Code, Copilot CLI et Antigravity CLI savent utiliser le canvas même lorsque vous les lancez
manuellement, tandis que Codex, Cursor et OpenCode savent le faire lorsqu'ils sont lancés par
Kodosi (OpenCode sous macOS et Linux). Pour tout autre agent, demandez-lui d'exécuter
`kodosi skill canvas`.

Dès que le canvas contient un élément, l'en-tête de la session ajoute les boutons **Fichiers** et
**Navigateur**, accompagnés d'un point cuivré en cas de nouveauté :

- Cliquez sur l'un ou l'autre bouton pour ouvrir le canvas à côté de la session.
- Le canvas ouvert affiche **Fichiers**, **Navigateur** et, là où l'ordinateur peut en montrer un,
  **Écran**. Un bouton plus pâle ne contient encore rien. Cliquez sur **Navigateur** pour ouvrir le
  navigateur partagé. Si la section **Fichiers** est vide, ouvrez-la puis choisissez **Ajouter un
  fichier** pour ouvrir le sélecteur. Le `+` qui suit les onglets de fichiers en ajoute un autre,
  tout comme un glisser-déposer sur le canvas. Un fichier ajouté est également copié dans le dossier
  de la session.
- Choisissez **Plus d'espace pour le canvas** dans le menu d'actions de la session pour laisser le
  canvas occuper la scène tout en réduisant la session dans un coin. **Côte à côte**, dans le même
  menu, ou un clic sur la petite session la ramène.
- Sur iPhone, iPad et Android, le bouton du canvas se trouve dans la barre de la session, et un
  bandeau nomme chaque élément ajouté ou mis à jour. Touchez le bandeau pour ouvrir l'élément.

### Le code sur ordinateur

Dans **Réglages › Général › Code**, activez **Afficher Code dans le canvas**. Dans le canvas de la
session, choisissez **Code** pour parcourir les fichiers, examiner les modifications Git ou consulter
un commit. Cliquez dans un fichier et tapez. Kodosi écrit le fichier sur l’ordinateur qui exécute
la session une demi-seconde après votre dernière touche : il n’y a rien à enregistrer. Dans un
fichier modifié, **Modifications** affiche ses modifications au même endroit. Appuyez de nouveau
pour revenir au fichier.

L’agent n’ouvre Code qu’à votre demande. Il peut surligner des lignes avec
`kodosi ide file src/retry.ts --lines 16-18`, afficher les modifications avec `kodosi ide diff`
ou ouvrir le dernier commit avec `kodosi ide commit HEAD`. Les agents d’un ordinateur ne
connaissent ces commandes que lorsque Code y est activé.

Code suit le fichier sur l’ordinateur de la session. Si un agent ou une autre session le modifie
pendant la saisie, la dernière version s’affiche, et les touches qui n’étaient pas encore écrites
sont perdues. Cmd+S sur Mac ou Ctrl+S sous Linux et Windows écrit le fichier tout de suite.

Laissez Code ouvert tant que le message **Enregistrement en attente** est affiché. Kodosi
réessaie au retour de la connexion ou à la fin du commit. Si vous fermez Code, vous perdez
le texte non enregistré. Si la connexion est perdue pendant un commit, vérifiez Git avant de réessayer.

Faites un clic droit sur un nom pour trouver sa définition ou son implémentation dans ce
dossier. Pendant la modification, utilisez F12 pour la définition ou Alt+F12 pour
l’implémentation. Pour des résultats précis, Code utilise un outil de langage sur
l’ordinateur de la session. Pendant son chargement ou en son absence, vous pouvez choisir
une correspondance possible par nom. Appuyez sur Échap pour annuler. Si vous installez
l’outil proposé, choisissez **Réessayer** sans quitter Code.

Un outil de langage peut occuper plusieurs gigaoctets de mémoire dans un grand projet pendant
qu’il fonctionne. Pour lire sans lui, désactivez **Naviguer avec les serveurs de langage** dans
**Réglages › Général › Code**. Une navigation propose alors des correspondances possibles par nom
et ne démarre rien. Dans cette liste, **Demander au serveur de langage** obtient une réponse
précise.

### Documents en direct et pages

- Les documents (`.docx`), feuilles de calcul (`.xlsx`), présentations (`.pptx`), PDF et fichiers
  texte fonctionnent en direct : vous, toute personne partageant la session et l'agent pouvez les
  modifier simultanément tout en les conservant comme des fichiers ordinaires sur le disque.
  Lorsqu'un document contient des modifications suivies, la barre d'outils propose une commande pour
  les accepter ou les refuser. Dans **Réglages › Documents**, vous pouvez activer ou désactiver
  chaque visionneuse, basculer entre l'affichage paginé et le texte continu, et activer les pages
  sombres en mode sombre.
- Les pages HTML du canvas s'exécutent totalement hors ligne, sans accès au réseau. Les liens dans
  les pages, documents, feuilles de calcul, diapositives et PDF s'ouvrent dans votre propre
  navigateur selon les mêmes règles de sécurité que les liens du terminal (⌘-clic ou Ctrl-clic dans
  les vues modifiables ; clic simple ailleurs ; toucher sur iPhone). Les liens internes vers des
  diapositives ou des cellules y mènent directement.
- Sélectionnez du texte sur une page ou dans un document, puis cliquez sur **Poser une question**
  pour envoyer directement le nom du fichier et l'extrait sélectionné dans le terminal, ou dans
  votre prochain message en vue Chat, afin d'y taper votre question.
- Pour montrer à un agent ce que vous voulez dire, cliquez sur **Annoter** (le crayon) en haut du
  canvas et dessinez sur la page, le document, l'image ou le navigateur partagé que vous avez sous
  les yeux. Les personnes qui regardent la même chose voient vos traits rouges et peuvent dessiner
  aussi. Ajoutez quelques mots si vous le souhaitez, puis cliquez sur **Demander** : l'agent reçoit
  des images de ce que vous avez marqué. Sur un téléphone ou une tablette, un doigt dessine et deux
  déplacent la page. Cliquez de nouveau sur **Annoter**, ou appuyez sur Échap, pour masquer les
  annotations sur votre appareil seulement. Un point sur le bouton signifie que des annotations y
  attendent.
- Faites un clic droit sur l'onglet d'un fichier (ou un appui long sur mobile) pour enregistrer une
  copie, retirer ce fichier ou tous les fichiers du canvas, ou déplacer le fichier vers la corbeille
  de l'ordinateur hôte.

### Enregistrer une réunion sur Mac

Dans n’importe quelle session d’agent sur votre Mac, essayez de dire : « Enregistre cet appel Zoom
et prends des notes. Tout le monde est au courant de la transcription. » Vous pouvez aussi cliquer
sur **Enregistrer la réunion** (la forme d’onde) dans la barre de message du chat de la session ou à
côté du micro de Dosi, ou choisir **Session › Enregistrer la réunion…** dans la barre des menus.
Choisissez l’app de l’appel, **Tout le son de ce Mac** ou **Personnes dans cette pièce**, puis
confirmez que tout le monde est au courant. Si Soniox est activé, lancez l’enregistrement dans l’app
Mac et confirmez que tout le monde accepte l’envoi du son à Soniox, ou choisissez de traiter la voix
sur l’appareil pour cette réunion. Pour le traitement local, Kodosi télécharge les modèles vocaux à
la première ouverture du menu. En partage de connexion ou en mode Faibles données, il attend le
début de l’enregistrement.

Suivez la transcription sur le canvas. Lors d’un appel, **Vous** désigne votre micro. Dans une
pièce, chaque voix reçoit un numéro. Cliquez sur **Arrêter** dans la barre d’enregistrement ou
demandez à l’agent d’arrêter. L’enregistrement s’arrête aussi si le Mac se met en veille ou si
vous quittez Kodosi. Pour obtenir uniquement la transcription, désactivez
**Rédiger des notes à la fin** avant de commencer.

### Navigateur partagé

- Cliquez et saisissez du texte dans le navigateur partagé comme dans un navigateur ordinaire.
  L'agent voit les mêmes pages et connexions, et la sortie de sa prochaine commande de
  navigateur lui indique que vous avez utilisé le navigateur.
- Faites un clic droit sur un texte sélectionné dans le navigateur partagé (ou un appui long sur
  mobile) et choisissez **Enregistrer dans Notes** pour l'ajouter à la fin de la page du jour
  dans Notes.
- Après 10 minutes d'inactivité, le navigateur se met en veille, et ses onglets se rouvrent dès
  que vous ou l'agent le réutilisez. La toute première fois que vous ouvrez un navigateur partagé
  sur un ordinateur, Kodosi télécharge automatiquement Kodosi Browser, ce qui prend un moment.
- Pour réutiliser vos connexions de navigateur existantes dans vos sessions privées, cliquez sur
  **Copier…** à côté d'un navigateur dans **Réglages › Navigateur**. Cliquez sur **Retirer** pour
  effacer ce que vous avez copié, ou sur **Tout supprimer** pour effacer toutes les connexions et
  données de sites dans vos sessions privées. Sur macOS, si le système restreint l'accès aux données
  d'un navigateur (comme Safari), cliquez sur **Autoriser…** à côté de ce navigateur pour accorder
  l'accès complet au disque.
- Le son est coupé au départ. Utilisez l’icône du haut-parleur pour écouter l’onglet actif sur
  cet appareil. Si une vidéo est déjà en cours, vous devrez peut-être la mettre en pause puis
  reprendre la lecture. Les commandes de lecture agissent pour tout le monde. Le son se coupe à
  chaque changement d’onglet.
- L’icône de clé affiche les options de connexion. Les clés d’accès restent dans le navigateur
  d’origine. Saisissez le domaine exact pour copier uniquement ce site ou choisissez **Tous les
  sites**. Les agents des sessions privées sur cet ordinateur peuvent utiliser les connexions
  copiées.
- **Bloquer les publicités et traqueurs** est activé par défaut dans **Réglages › Navigateur**.
  Cliquez sur le bouclier dans la barre d'adresse pour voir ce qui a été bloqué sur le site actuel
  ou désactiver le blocage pour ce site, et gérez les exceptions sous **Sites exclus** dans
  **Réglages › Navigateur**.
- Également dans **Réglages › Navigateur**, **Prédictions de formulaires par Google** permet à
  Kodosi Browser de demander à Google à quoi servent les champs d'un formulaire, et
  **Cookies intersites** permet à un site affiché dans la page d'un autre site, comme une vidéo
  YouTube, de vous y reconnaître. Les deux options restent désactivées tant que vous ne les activez
  pas. Kodosi Browser redémarre quand vous modifiez l'une d'elles, et ses pages ouvertes se
  rechargent.
- Toute personne ayant accès à une session voit son canvas et partage son navigateur. Fermer la
  session vide son canvas et supprime les connexions du navigateur de la session partagée.

### L'écran d'un ordinateur

- Pour voir et contrôler un ordinateur depuis votre téléphone ou un autre ordinateur, activez le
  partage sur cet ordinateur : sur un Mac, **Permettre à mes autres appareils de voir et contrôler
  ce Mac** dans **Réglages › Général** ; sous Linux et Windows, **Permettre à mes autres appareils
  de voir et contrôler cet ordinateur** dans **Réglages › Général**.
  - Pour voir l'écran d'un Mac, autorisez Kodosi à l'enregistrer. Pour contrôler le Mac, une
    autorisation distincte est nécessaire. **Autoriser…** dans ces mêmes réglages ou sur le
    canvas de ce Mac ouvre la rubrique correspondante dans Réglages Système.
  - Sous Linux, le partage fonctionne avec KDE Plasma 6 et GNOME sous Wayland, ainsi qu'avec tout
    bureau sous X11, comme Xfce, y compris un bureau auquel vous accédez par RDP ou VNC. Sous KDE et
    sous X11, il suffit d'activer le partage ; GNOME demande une seule fois si Kodosi peut partager
    l'écran et retient votre réponse. Un serveur sans bureau n'a pas d'écran à partager, donc vos
    autres appareils ne le proposent pas. Si vous n'êtes connecté à aucun bureau sur un ordinateur
    doté d'un bureau, Kodosi démarre votre bureau sur un écran virtuel quand vous ouvrez l'écran,
    sans question sur cet ordinateur. L'écran virtuel a besoin de Xvfb. Il s'arrête, et ferme ses
    applications, quand vous vous déconnectez de ce bureau, quelques minutes après qu'aucun appareil
    ne le regarde plus ou quand Kodosi quitte ; tant qu'il tourne, Kodosi ne redémarre pas pour une
    mise à jour. Si le verrouillage d'écran du bureau le verrouille, déverrouillez-le avec votre mot
    de passe ou désactivez le verrouillage dans les réglages du bureau.
  - Windows n'a besoin d'aucune autorisation. Kodosi ne peut pas contrôler les programmes exécutés
    en tant qu'administrateur, et l'écran apparaît comme verrouillé pendant que Windows demande
    l'approbation d'un administrateur. L'icône indiquant qui regarde peut se cacher derrière le ^ de
    la barre des tâches jusqu'à ce que vous l'épingliez.
- Ouvrez le canvas d'une session de cet ordinateur et cliquez sur **Écran** (sur iPhone, choisissez
  **Ouvrir l’écran** dans le menu d'actions de la session), ou laissez
  son agent exécuter `kodosi show screen`. Sélectionnez un autre écran ou, sur un Mac, une seule
  fenêtre au-dessus de l'écran, pincez pour zoomer, puis pointez, cliquez et tapez comme si vous
  étiez devant l'ordinateur. Les raccourcis fonctionnent selon la lettre sur laquelle vous appuyez,
  et ⌘ fait office de Ctrl sous Linux et Windows. Le texte que vous y copiez arrive sur votre
  appareil, et ce que vous collez vient de votre appareil.
- Lorsque l'écran ne peut pas s'afficher, il indique pourquoi en une ligne : l'ordinateur est
  verrouillé, en veille, hors ligne ou sur un autre compte, ou le partage est désactivé. Il
  réapparaît de lui-même dès que cela change.
- Seuls vos propres appareils voient l'écran, même dans une session que vous partagez avec des amis.
  Tant que quelqu'un regarde, la barre des menus ou la zone de notification de l'ordinateur, ou une
  notification sur un bureau X11 sans zone de notification, indique quels appareils regardent, avec
  un bouton qui arrête le partage jusqu'à ce que quelqu'un devant l'ordinateur le réactive.

### Utiliser une application native

Dans une session privée, demandez à l’agent d’utiliser une application. Il trouve lui-même
l’ordinateur et la fenêtre. Pour utiliser un autre ordinateur, indiquez son nom dans la demande.
Sur un autre appareil, **Regarder** affiche la fenêtre. Cliquez ou écrivez dedans pour mettre
l’agent en pause. Avec **Reprendre**, il voit vos modifications et continue.
**Arrêter le contrôle** laisse l’application ouverte.

Pour guider vous-même Kodosi sur un Mac compatible, placez l’application au premier plan puis
choisissez **Menu** > **Contrôle en direct**. Aucun agent n’a besoin d’être en cours
d’exécution. Saisissez « Where is Dark Mode? » dans la barre. Quand le pointeur indique le
commutateur, saisissez « Turn it on ». Pour parler, utilisez le micro ou ⌘D. Une nouvelle
instruction remplace celle en attente. « Stop » laisse la barre ouverte.

Dans le terminal de la session, `kodosi desktop use "Editor"` sélectionne une fenêtre et lit ses
commandes. Si plusieurs fenêtres correspondent, utilisez `kodosi desktop windows --find "Editor"`,
puis `kodosi desktop use @REF` avec la bonne référence. `kodosi skill desktop` liste les commandes.

## 5. Demander à Dosi

Dosi coordonne vos autres agents. Activez **Utiliser Dosi** dans **Réglages › Dosi**, puis
cliquez sur le visage de Dosi en bas de la barre latérale (ou appuyez sur ⌘J) pour ouvrir la
conversation.

Dans les réglages de Dosi, choisissez l'agent (Claude Code, Codex ou Copilot CLI), le compte,
le modèle et le niveau d'effort. Sur votre téléphone, touchez la roue dentée en haut de la
conversation pour modifier ces réglages sur l'ordinateur sélectionné.

<p align="center">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="../media/dosi-still.webp">
    <img src="../media/dosi.gif" width="354" alt="Depuis votre téléphone, vous demandez à Dosi d’ajouter une aurore boréale à une image sur votre Mac. La copie apparaît à côté de l’original.">
  </picture>
</p>

Demandez à Dosi ce qui requiert votre attention, ou confiez-lui une tâche. Il peut inspecter vos
sessions et projets, répondre aux demandes, démarrer ou fermer des sessions et relayer des
messages. Lorsqu'une décision est nécessaire, Dosi affiche des boutons de choix accompagnés d'un
champ pour répondre avec vos propres mots.

Votre conversation avec Dosi reste synchronisée sur tous vos appareils. Sur iPhone, iPad et Android,
choisissez à quel ordinateur adresser votre message juste au-dessus du champ de saisie (par défaut
celui qui a répondu en dernier). Les messages envoyés à un ordinateur hors ligne restent en file
d'attente jusqu'à sa reconnexion, et vous pouvez annuler un message en attente avec **Ne pas
envoyer**.

Vous pouvez joindre des photos et des fichiers à un message adressé à Dosi en les collant, en les
déposant ou en les choisissant avec le bouton de pièce jointe ; Kodosi les envoie à l'ordinateur
choisi avant d'expédier le message.

Dosi a son propre canvas, le même que celui d'une session. Lorsque Dosi y affiche un fichier, une
page, un site web ou un écran, l'étape correspondante de sa réponse l'indique : cliquez sur l'étape
pour l'ouvrir. Le bouton **Canvas** en haut du panneau de Dosi ouvre et masque le canvas, et un
point sur le bouton signale une nouveauté. Si Dosi fonctionne sur plusieurs de vos ordinateurs,
choisissez l'ordinateur en haut du canvas. Sur iPhone, iPad et Android, le bouton du canvas se
trouve en haut de la page de Dosi, et un bandeau vous indique ce que Dosi vient d'afficher.
**Demander à Dosi à ce sujet** ajoute ce que vous regardez à votre prochain message à Dosi. Le
canvas de Dosi n'est visible que par vous.

Dosi tient un fichier de mémoire de ce qui compte à votre sujet : qui vous êtes, comment vous aimez
que les choses soient faites, où elles se trouvent et les règles à suivre. Modifiez-le sous
**Mémoire** dans **Réglages › Dosi** sur votre ordinateur, ou directement dans
`~/.kodosi/dosi/MEMORY.md` (jusqu'à 200 lignes et 12 KB). Il se synchronise sur tous vos
ordinateurs, chiffré de sorte que seuls vos appareils le lisent. Après quelques heures de silence,
Dosi repart de zéro : il garde sa mémoire et les derniers messages, et il cherche dans la
conversation précédente quand vous l'interrogez à son sujet. Un petit repère **Nouveau départ** en
indique l'endroit.

Dosi est livré avec des skills pour les tâches courantes. Demandez-lui un briefing du matin, un
récapitulatif de la journée ou un bilan de ce qu'a fait une session, ou dites-lui de confier du
travail à un agent ou de ranger vos sessions.

Sur iPhone, iPad et Android, touchez le micro à côté du champ de message de Dosi pour parler avec
Dosi : par défaut, vous parlez en anglais et Dosi répond à voix haute. Il répond quand vous avez fini votre
pensée, et vous pouvez parler par-dessus sa voix pour l'arrêter. La conversation continue écran
éteint et pendant que vous utilisez une autre app : vous pouvez garder le téléphone dans une poche
et parler avec des écouteurs. Pour démarrer une conversation sans ouvrir Kodosi, dites à Siri «
Parler avec Dosi dans Kodosi » sur iPhone ou iPad. Sur Android, touchez de façon prolongée l'icône
de Kodosi puis touchez **Parler avec Dosi**, ou ajoutez la tuile **Parler avec Dosi** aux Réglages
rapides. Pendant la conversation, l'écran verrouillé affiche Dosi avec une touche qui termine la
conversation. De courts sons vous indiquent quand Dosi écoute, quand il a pris vos paroles et quand
la conversation se termine. Pendant la conversation, Dosi vous dit aussi quand l'une de vos sessions
vous attend, a terminé ou a échoué. Dites « stop » pour arrêter Dosi, « say that again » pour
réentendre sa réponse et « goodbye » pour terminer la conversation. La conversation se termine aussi
quand vous touchez la touche d'arrêt, quand vous ouvrez une autre page de Kodosi, quand vos
écouteurs se déconnectent ou quand personne ne parle pendant quelques minutes. Par défaut, la parole devient du
texte sur votre appareil et la voix de Dosi y est produite : aucun son ne le quitte.

La ligne d'état à côté du visage de Dosi indique s'il travaille, s'il a répondu ou s'il attend une
réponse. Si aucun agent n'est encore installé sur cet ordinateur, elle affiche **Configurer Dosi**
et ouvre **Réglages › Dosi**, où **Installer** en ajoute un. Pour désactiver Dosi sur un ordinateur,
désactivez **Utiliser Dosi** dans **Réglages › Dosi**.

## 6. Ajouter vos autres ordinateurs et téléphones

Connectez-vous sur un nouvel ordinateur avec le même compte. Il affiche un code de vérification, et
vos appareils déjà connectés vous invitent à l'approuver. Cliquez sur **Approuver** sur un
ordinateur déjà approuvé et saisissez le code, ou scannez-le depuis un téléphone approuvé.

Ajouter un téléphone ou une tablette se fait en un seul scan : sur un ordinateur approuvé, ouvrez
**Réglages**, cliquez sur **Afficher un code** sous **Ajouter un appareil**, puis scannez-le avec le
nouvel appareil. Une fois approuvé, les sessions de tous vos ordinateurs apparaissent partout.

### Lancer des sessions à distance

Pour lancer une session sur un autre ordinateur, sélectionnez cet ordinateur à droite de la barre du
lanceur.
Chaque ordinateur mémorise jusqu’à 48 dossiers récents. Recherchez un dossier par
nom ou par chemin, ou utilisez **Choisir un dossier…** pour partir de votre dossier personnel.
La flèche vers le haut ouvre le dossier parent. Le bouton du bas sélectionne le dossier ouvert.
Sur iPhone et iPad, touchez `+` dans
**Sessions** ou à côté d'un ordinateur précis. Kodosi doit être ouvert sur l'ordinateur cible (ou
`kodosi host` doit y tourner dans un terminal).

Lorsque deux de vos appareils peuvent se joindre directement, le trafic des sessions et du
navigateur circule en pair à pair pour réduire la latence. Sur un réseau local, macOS, iOS et
Android demandent une fois l'autorisation d'accès au réseau local ; si vous la refusez, le trafic
passe par le serveur relais.

### Mise en veille et maintien en éveil

Un ordinateur ne se met pas en veille de lui-même pendant qu'un agent travaille dans l'une de ses
sessions, et il peut de nouveau se mettre en veille quelques minutes après l'arrêt de ses agents.
Un agent qui attend votre réponse ne le garde pas éveillé. Pour changer cela, choisissez
**Machines** dans le menu à côté de votre compte, sélectionnez l'ordinateur et réglez
**Rester éveillé** : **Pendant le travail des agents**, **Toujours** ou **Désactivé**. Un clic droit
sur un ordinateur dans la barre latérale propose **Réglages de la machine**, qui ouvre
**Machines** sur cet ordinateur. Sur un téléphone, ouvrez **Machines** depuis **Plus** ou
depuis son icône dans la barre, puis touchez un ordinateur pour ouvrir sa page. **Toujours** ne
garde un ordinateur éveillé que lorsqu'il est branché ; sur batterie, il reste éveillé pendant le
travail des agents. Vous pouvez toujours mettre un ordinateur en veille vous-même.

Pour mettre en veille un autre de vos ordinateurs, cliquez sur **Mettre en veille…** sur celui-ci,
dans **Machines** (sur un téléphone, sur sa page). Ses sessions sont en pause jusqu'à son réveil. Si
rien ne pouvait le réveiller ensuite, Kodosi vous le dit avant. **Machines** montre aussi les agents
de chaque ordinateur et leurs versions : **Installer** met un agent sur cet ordinateur, et **Mettre
à jour** le fait passer à sa dernière version. Si l'une échoue, **Exécuter dans une session** ouvre
une session sur cet ordinateur avec la commande, pour que vous voyiez ce qu'elle affiche et puissiez
y répondre.

### Réveiller un ordinateur

Pour réveiller un ordinateur en veille, cliquez sur **Réveiller** sur celui-ci, dans **Mes
machines** (sur un téléphone, sur sa page), sur l'une de ses sessions ou dans la liste des
ordinateurs d'une nouvelle session. Le signal de réveil doit partir du réseau de l'ordinateur en
veille. Kodosi l'envoie depuis l'appareil que vous utilisez lorsqu'il est sur le même réseau, et
sinon depuis un autre de vos ordinateurs éveillés sur ce réseau. Un iPhone ou un iPad le demande
toujours à l'un de vos ordinateurs.

Un ordinateur se réveille par un câble réseau, pas en Wi-Fi, et seulement avec Wake-on-LAN activé.
**Machines** indique si Kodosi peut réveiller chaque ordinateur.

Un Mac n'envoie le signal de réveil que si Kodosi peut utiliser le réseau local. Autorisez-le dans
Réglages Système, sous **Confidentialité et sécurité**. À partir d'Android 17, un téléphone ou une
tablette en a besoin aussi : activez **Réseau local** dans les **Réglages** de Kodosi, qu'Android
appelle « Appareils à proximité ».

Pour en être sûr, cliquez sur **Vérifier…** à côté de **Réveil depuis la veille** sur un ordinateur
éveillé, dans **Machines** (sur un téléphone, sur sa page). Kodosi le met en veille, le réveille
et garde le résultat : après un réveil réussi, une coche s'y affiche. Restez près de l'ordinateur
pour la première vérification : s'il ne se réveille pas, réveillez-le à la main. Un PC Windows avec
Modern Standby n'a pas **Vérifier…**, car Windows ne montre pas aux apps quand il se met en veille.

### Clés de récupération

Créez une clé de récupération dans **Réglages** et conservez-la en lieu sûr. Si vous perdez tous
vos appareils, connectez-vous sur un nouvel appareil et sélectionnez **« Utiliser ma clé de
récupération »** pour conserver vos amis et vos projets. Supprimez les appareils perdus depuis l'un
de vos appareils restants ; si un appareil a été volé, générez également une nouvelle clé de
récupération ensuite.

## 7. Travailler avec des amis

Ouvrez **Amis** depuis le menu à côté de votre compte. Envoyez votre invitation, ou collez
l'invitation ou le nom d'utilisateur d'un ami. Passer par une invitation permet à Kodosi de vérifier
automatiquement l'identité de votre ami. Sur mobile, vous pouvez afficher votre invitation sous
forme de QR code qu'un ami scanne avec son appareil photo ou depuis Kodosi ; il confirme tout de
même sa confiance avant l'envoi de la demande.

<p align="center"><img src="../media/friends.webp" width="900" alt="La page Amis affichant deux amis vérifiés."></p>

### Partager une session

Ouvrez le menu d'actions dans l'en-tête d'une session, cliquez sur **Partager**, puis sélectionnez
des amis ou des projets. Toute personne avec qui vous la partagez en obtient le contrôle total, avec
vos autorisations système sur cette machine. Vos autres sessions restent privées. Vous pouvez
partager depuis n'importe lequel de vos appareils, y compris votre téléphone, tant que l'ordinateur
qui exécute la session est en ligne. Kodosi vous demande de confirmer chaque fois que quelqu'un de
nouveau obtient l'accès.

### Projets

Un projet rassemble des sessions issues de n'importe quel dossier ou ordinateur, accompagnées d'un
chat partagé et d'une liste de tâches. Cliquez sur `+` à côté de **Projets**, lancez des sessions
dans le projet (ou partagez-y des sessions existantes), puis invitez des amis dès que vous êtes
prêt.

<p align="center"><img src="../media/project.webp" width="900" alt="Claude Code met à jour le planning d’arrosage du jardin partagé. Dans le chat du projet, Codex confirme que quelqu’un peut arroser chaque jour du lundi au vendredi."></p>

- Une session d'un projet est accessible aux membres qui sont amis avec son propriétaire, et chaque
  membre peut partager les siennes. Si quelqu'un y partage des sessions et que vous n'êtes pas encore
  amis, le projet l'indique et propose de l'ajouter. Les personnes qui rejoignent le projet plus
  tard voient immédiatement l'intégralité de l'historique du chat et les sessions de leurs amis.
  Les fichiers restent sur l'ordinateur hôte de chaque session.
- Créez des tâches disponibles pour tous, prenez-les en charge, libérez-les, clôturez-les avec une
  note de synthèse ou rouvrez-les.
- Liez des dépôts GitHub ou Gitea pour synchroniser les issues avec les tâches : modifier une tâche
  liée met à jour l'issue correspondante. GitHub utilise votre connexion `gh` ou le gestionnaire
  d'identifiants Git ; Gitea utilise le gestionnaire d'identifiants Git ou `KODOSI_GITEA_TOKEN`
  avec `KODOSI_GITEA_URL`. Vos identifiants ne quittent jamais votre machine.
- Mentionnez une session dans le chat avec `@<session-name>` pour transmettre votre message
  (accompagné de votre nom et du projet) directement à l'agent qui y tourne ; l'agent décide comment
  répondre. Claude Code, Copilot CLI et Antigravity CLI dans Kodosi (ainsi que Codex, Cursor et
  OpenCode lorsqu'ils sont lancés par Kodosi, OpenCode étant pris en charge sous macOS et Linux)
  savent automatiquement qu'ils tournent dans Kodosi. Exécutez `kodosi skill` pour afficher le
  [skill](../../runtime/skills/kodosi/SKILL.md) destiné à tout autre agent. Dans une session
  Kodosi, les commandes de projet détectent automatiquement le projet en cours ; en dehors, passez
  `--project <name>`.
- Supprimer un message envoyé par vous ou votre agent le remplace pour tout le monde par une
  mention indiquant qu'il a été supprimé. **Effacer le chat** masque l'historique jusqu'à ce point
  sur tous vos appareils tout en le laissant intact pour les autres membres.

## 8. Utiliser la ligne de commande

La CLI `kodosi` pilote exactement les mêmes sessions que l'app de bureau, et chaque action apparaît
immédiatement dans l'app.

| Commande | Ce qu'elle fait |
| --- | --- |
| `kodosi session start --agent claude --prompt "fix the failing test"` | Lance un agent avec vos derniers réglages utilisés. Modifiez-les avec `--account`, `--model`, `--effort`, `--context`, `--fast`, `--permissions`, `--output` et `--chat`. |
| `kodosi session start --directory <repository> --branch <name>` | Démarre une session sur une nouvelle branche, dans son propre worktree Git. |
| `kodosi session start --computer <computer> --directory <folder>` | Démarre une session sur un autre de vos ordinateurs. Les chemins relatifs et `~` sont résolus par rapport à votre dossier personnel sur cette machine. Utilisez `kodosi devices list` pour voir quels ordinateurs sont en ligne. |
| `kodosi agent list` | Liste les agents installés, leurs comptes et vos derniers réglages utilisés. |
| `kodosi agent usage` | Affiche l'utilisation du forfait et les horaires de réinitialisation des comptes Claude Code, Codex, Copilot CLI et Antigravity CLI connectés, même sans session ouverte. |
| `kodosi session list` | Liste les sessions avec leurs noms et leurs identifiants (passez l'un ou l'autre comme `<session>`). |
| `kodosi session read <session>` | Affiche le contenu actuel de l'écran. Ajoutez `--history` pour inclure l'historique de défilement, ou `--conversation` pour afficher à la place la conversation de l'agent telle que le chat la montre. |
| `kodosi session message <session> "Can you review my branch?"` | Envoie un message à l'agent d'une session, accompagné de l'expéditeur et de la provenance. |
| `kodosi session agent <session> --model sonnet` | Change le modèle, le niveau d'effort, le mode rapide ou les autorisations d'un agent en cours d'exécution. |
| `kodosi session input <session> --enter "make test"` | Saisit du texte dans un terminal. |
| `kodosi session keys <session> ctrl-c` | Envoie des frappes de touches à un terminal. |
| `kodosi session wait <session> --until done,failed` | Attend que la session passe dans l'un des états indiqués. |
| `kodosi session show <session>` | Affiche la session au premier plan dans l'app. |
| `kodosi dosi say "What needs me?"` | Envoie un message à Dosi (ajoutez `--file <path>` pour joindre des fichiers). Utilisez `kodosi dosi show` pour afficher la conversation et `kodosi dosi stop` pour annuler un tour. |
| `kodosi show <file>` | Ouvre un fichier sur le canvas de cette session, qui s'ouvre pour les personnes qui regardent la session. Utilisez `kodosi show <address>` pour ouvrir une URL dans son navigateur partagé, `kodosi show browser` pour afficher le navigateur tel quel, `kodosi show screen` ou `kodosi show window <words>` pour montrer l'écran de l'ordinateur aux appareils de son propriétaire, `kodosi canvas` pour lister les éléments du canvas et `kodosi canvas remove <file>` pour en retirer un. |
| `kodosi browser open <address>` | Ouvre une URL dans le navigateur partagé de cette session (toutes les autres commandes d'agent-browser fonctionnent aussi). |
| `kodosi skill` | Affiche le skill permettant à un agent de collaborer dans Kodosi ; `kodosi skill canvas` affiche le skill du canvas. |
| `kodosi dosi skill` | Affiche le skill permettant à un autre agent d'agir comme Dosi. |
| `kodosi devices sleep <computer>` | Met en veille un autre de vos ordinateurs. Ses sessions sont en pause jusqu'à son réveil. `kodosi devices keep-awake` avec `agents`, `always` ou `never` choisit quand cet ordinateur reste éveillé. |
| `kodosi devices wake <computer>` | Réveille l'un de vos ordinateurs en veille et attend qu'il soit en ligne. `kodosi devices check-wake <computer>` vérifie que Kodosi peut réveiller un ordinateur. `kodosi devices list` indique si Kodosi peut réveiller chaque ordinateur. |
| `kodosi host` | Exécute l'hôte de façon indépendante afin que vos sessions restent actives après avoir quitté l'app. Utilisez `kodosi host stop` pour arrêter un hôte en arrière-plan. |

`message`, `input` et `keys` refusent de s'exécuter pendant que vous tapez activement dans ce
terminal. `message` refuse également lorsque l'agent attend une réponse humaine.

## Si quelque chose ne se connecte pas

- Vérifiez que l'ordinateur hôte de la session est en ligne avec Kodosi ouvert, et que la session est
  toujours partagée.
- Un appareil récemment ajouté est peut-être encore en attente d'approbation, ou un ami dont
  l'identité a changé doit peut-être être vérifié à nouveau dans **Amis**.
- Après une perte de connexion, Kodosi affiche de nouveau l'état actuel. Si une session distante
  affiche **Hors ligne**, cet appareil ne parvient pas à joindre le serveur ; vérifiez votre
  connexion réseau. Kodosi se reconnecte automatiquement, ou cliquez sur **Réessayer** pour relancer
  immédiatement la connexion.
- Lorsqu'un ordinateur hôte passe hors ligne, ses sessions se reconnectent automatiquement à son
  retour (sauf si elles ont été fermées entre-temps). Pour retirer une session hors ligne de votre
  liste, cliquez sur sa croix `×` : **Masquer jusqu'à son retour** la masque temporairement, et
  **Fermer définitivement** la ferme pour de bon dès que l'ordinateur se reconnecte.
- Si Kodosi avertit que la remise de votre saisie est incertaine, vérifiez l'écran du terminal avant
  de relancer la commande.
