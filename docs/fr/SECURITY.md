# Sécurité

[English](../SECURITY.md) · [Deutsch](../de/SECURITY.md) · [Ελληνικά](../el/SECURITY.md) · [Español](../es/SECURITY.md) · **Français** · [Italiano](../it/SECURITY.md) · [日本語](../ja/SECURITY.md) · [한국어](../ko/SECURITY.md) · [简体中文](../zh-Hans/SECURITY.md)

Le trafic des sessions et le contenu des projets sont chiffrés de bout en bout par vos appareils,
et les clés privées ne quittent jamais vos appareils sans être chiffrées. Le backend achemine les
connexions et stocke les données chiffrées des projets ; il n'exécute jamais de commandes et n'en
voit jamais le texte en clair. Pour le modèle de menaces complet, les mécanismes cryptographiques et
les limites connues, consultez la [conception du chiffrement](../CRYPTOGRAPHY.md) (en anglais).
Aucun tiers indépendant n'a encore audité cette conception ni son implémentation.

## Ce que donne le partage

Partager une session donne aux destinataires le contrôle total, avec vos privilèges système sur cet
ordinateur. Partager une session dans un projet la rend accessible à tous vos amis présents dans ce
projet, y compris ceux qui le rejoignent plus tard. Comme une session partagée s'exécute sous votre
identité, toute personne qui y a accès peut aussi exécuter `kodosi` en votre nom, ainsi que lire ou
modifier des fichiers sur cette machine. Ne partagez des sessions qu'avec des personnes à qui vous
faites confiance pour cet ordinateur.

Kodosi ne restreint pas ce que les participants ou leurs agents peuvent faire dans une session ou
un projet partagés. Retirer un ami révoque immédiatement l'accès à vos sessions et retire chacun de
vous des projets appartenant à l'autre. Bloquer un utilisateur a le même effet et empêche toute
future demande d'ami.

Avant que quelqu'un de nouveau n'accède à vos sessions ou à vos projets, Kodosi vous le demande
dans l'application de l'appareil où le changement commence, y compris quand la commande `kodosi` le
demande, par exemple pour un agent. Cela protège contre les erreurs et les agents ; une personne qui
tape dans une session que vous avez partagée agit en votre nom et peut contourner cette question.

Chacun de vos appareils approuvés peut contrôler toutes vos sessions, choisir avec qui elles sont
partagées, en lancer de nouvelles sur vos autres ordinateurs exécutant Kodosi, envoyer des messages
à Dosi sur ces ordinateurs et utiliser son canvas (où Dosi agit avec le même accès local que lorsque
vous l'utilisez directement). Retirer un appareil révoque son accès aux sessions et à Dosi.

### Canvas et navigateur partagé

Toute personne ayant accès à une session peut consulter et modifier les fichiers de son canvas et
utiliser son navigateur partagé : ne vous connectez donc dans un navigateur partagé qu'aux comptes
que chaque participant est autorisé à utiliser. Les sessions partagées ne réutilisent jamais les
connexions de navigateur enregistrées dans vos sessions privées. Les sessions partagées gardent
aussi les réglages du bloqueur de publicités séparés de ceux de votre ordinateur, afin que les
participants ne puissent ni désactiver votre bloqueur ni voir vos sites exclus. Les fichiers du
canvas sont des fichiers ordinaires sur l'ordinateur hôte.

Tous les participants à la session peuvent écouter l’onglet actif. Le son est coupé au départ
sur chaque appareil. Activer le son du navigateur n’active pas le micro de l’ordinateur hôte et
ne capte pas le son des autres applications.

Les pages HTML et les vues de documents en direct s'exécutent dans un cadre isolé sans accès réseau,
sans accès aux fichiers et sans stockage persistant. Un navigateur partagé n'ouvre aucun port de
débogage. Les agents accèdent à chacune de ses fenêtres par un port local qui refuse toute connexion
sans le jeton secret de cette fenêtre. Les sites ouverts dans le navigateur partagé peuvent
enregistrer au maximum un téléchargement dans le dossier de la session par action d'un utilisateur
ou d'un agent, et ne peuvent accéder à votre presse-papiers que lorsque vous copiez explicitement.

Sous Linux, Kodosi n'affiche des pages que là où le bac à sable de Chromium peut fonctionner. Sous
Ubuntu, Kodosi fournit un profil AppArmor autorisant l'app, son processus de rendu et Kodosi Browser
à créer les user namespaces requis par le bac à sable de Chromium. Pour la même raison, le
navigateur partagé ne s'exécute pas en root sous Linux.

Les apps Kodosi n'embarquent pas Kodosi Browser. La première fois que vous ouvrez un navigateur
partagé sur un ordinateur, Kodosi le télécharge depuis les versions de Kodosi publiées sur GitHub,
et vérifie chaque jour dans le flux de mise à jour de Kodosi, sur `updates.kodosi.com`, si des mises
à jour sont disponibles. Un téléchargement n'est accepté que si le flux de mise à jour porte une
signature valide de la clé de mise à jour de Kodosi et si le condensat SHA-256 du fichier correspond
à celui indiqué par le flux.

### Ce que Kodosi Browser envoie à Google

Kodosi Browser est Chromium, qui contacte de lui-même les services de Google suivants, sans jamais
leur transmettre vos cookies :

- Mises à jour de ses composants, comme la liste des certificats révoqués : environ toutes les cinq
  heures, il demande à `update.googleapis.com` s'il existe de nouvelles versions, et les télécharge
  depuis les serveurs de téléchargement de Google (comme `edgedl.me.gvt1.com`). Il envoie
  l'identifiant et la version de chaque composant, sa propre version, ainsi que le système
  d'exploitation et le processeur, mais aucune donnée de navigation.
- Navigation sécurisée : il conserve des listes de sites dangereux provenant de
  `safebrowsing.googleapis.com`, en n'envoyant que l'état de ses listes. Quand l'adresse d'une page
  correspond à une liste, il envoie les 4 premiers octets d'un hachage de l'adresse, jamais
  l'adresse elle-même. Si la détection d'hameçonnage qu'il effectue sur votre ordinateur considère
  qu'une page relève de l'hameçonnage, il envoie l'adresse de cette page à `sb-ssl.google.com` pour
  confirmation.
- Heure réseau : quand il n'est pas sûr de l'heure, il interroge `clients2.google.com`, qui lui
  indique si le certificat d'un site a expiré, même si votre horloge est déréglée. La requête ne
  contient rien sur vous.

L'option **Prédictions de formulaires par Google** reste désactivée tant que vous ne l'activez pas
dans **Réglages › Navigateur**. Une fois l'option activée, Kodosi Browser envoie à
`content-autofill.googleapis.com` un hachage de chaque formulaire qu'il affiche, calculé à partir du
nom du site et des noms des champs du formulaire, et Google indique en retour à quoi sert chaque
champ. Quand vous envoyez un formulaire, il indique aussi quel type de données contenait chaque
champ, jamais ce que vous avez saisi. Kodosi Browser ne se connecte jamais à `www.google.com` en
prévision d'une recherche, et ne demande jamais à Google, avec vos cookies Google, si la barre
d'adresse de Chrome elle-même peut proposer le Mode IA.

L'option **Cookies intersites** reste elle aussi désactivée tant que vous ne l'activez pas dans
**Réglages › Navigateur**. Tant qu'elle est désactivée, un site affiché dans la page d'un autre
site, comme une vidéo YouTube ou un bouton de connexion, n'y reçoit pas ses cookies, et ne peut donc
pas vous reconnaître sur les différents sites que vous visitez.

**Bloquer les publicités et traqueurs** fonctionne localement dans Kodosi Browser à partir des
listes de filtres EasyList et EasyPrivacy intégrées, si bien que la vérification des requêtes ne
contacte jamais de service tiers.

### L'écran d'un ordinateur

Activer le partage d'écran dans les réglages Kodosi d'un ordinateur permet à chacun de vos appareils
approuvés de voir et de contrôler tout l'écran de cet ordinateur, pas seulement ses sessions, depuis
le canvas de ses sessions. Vos amis ne le voient jamais, même dans une session que vous partagez
avec eux, et la vidéo, les entrées et le texte du presse-papiers circulent chiffrés de bout en bout
comme les sessions elles-mêmes. Sur un Mac, cela demande les autorisations d'enregistrement d'écran
et d'accessibilité, dont les programmes de vos terminaux héritent comme des autres autorisations de
Kodosi. Sous Linux, le bureau accorde le partage à Kodosi via son portail de partage d'écran et
affiche son propre avis pendant le partage. Un bureau X11 n'a pas de tel portail et laisse tout
programme du bureau voir et contrôler l'écran, il suffit donc d'activer le partage dans Kodosi.
Kodosi ne partage qu'un écran de votre propre compte, jamais celui d'un autre compte sur le même
ordinateur. Tant que quelqu'un regarde, la barre des menus ou la zone de notification de
l'ordinateur, ou une notification sur un bureau X11 sans zone de notification, indique quels
appareils regardent ; désactiver le partage ou cliquer sur **Arrêter le partage** met fin à chaque
vue.

Sous Linux, un compte qui n'est connecté à aucun bureau n'a pas besoin de ce réglage. Quand l'un de
vos appareils approuvés ouvre l'écran, Kodosi démarre le bureau de ce compte sur un écran virtuel
devant lequel personne n'est assis. Vos appareils peuvent voir et contrôler ce bureau. Cela ne leur
donne rien de plus que ce que donnent déjà les terminaux de ce compte.

Pendant qu'un appareil contrôle l'écran, le texte copié sur l'ordinateur va vers cet appareil, et
coller sur cet appareil envoie son texte à l'ordinateur. Le texte qu'un gestionnaire de mots de passe
marque comme privé reste sur l'ordinateur. Pendant que la personne devant l'ordinateur utilise sa
souris ou son clavier, les entrées des spectateurs attendent un instant, et un écran verrouillé reste
verrouillé : les spectateurs voient qu'il est verrouillé, pas ce qu'il affiche.

### Fenêtres des applications

Dans une session privée, le programme peut lister les fenêtres et en contrôler une à la fois sans
demander d’autorisation pour chacune. Un autre ordinateur doit appartenir à votre compte et
autoriser le partage. Les connexions entre appareils sont chiffrées. Regarder la fenêtre ne
transmet aucune saisie. Cliquer ou écrire dedans met l’agent en pause et transmet la saisie.
Le presse-papiers n’est pas partagé. Le contrôle cesse au verrouillage, au
partage de la session, au redémarrage, après cinq minutes d’inactivité ou au bout d’une heure.
Il cesse aussi si la fenêtre se ferme, est réduite ou quitte le bureau visible. Sur Mac, deux
appuis sur Échap dans n’importe quelle app y mettent fin.
Ce que le programme a lu peut rester dans l’historique du fournisseur.

Si l’agent utilise un autre ordinateur, le contrôle à distance prend fin dès que quelqu’un
clique ou écrit dans la fenêtre depuis cet ordinateur. Les personnes qui regardent ne peuvent
pas reprendre le contrôle à sa place.

Le **Contrôle en direct** démarre avec le micro coupé. La reconnaissance vocale et la recherche
des noms exacts des commandes s’effectuent sur l’appareil. Sur un Mac compatible, Apple
Intelligence peut interpréter d’autres formulations. Si vous choisissez Copilot Decisions,
Copilot reçoit les phrases sans correspondance et les noms des commandes possibles, sans audio
ni images. Ces requêtes sont décomptées du quota de votre compte.

### Voix et agents

Par défaut, la dictée utilise la reconnaissance vocale de votre appareil. Si vous activez Soniox
avec votre propre clé, le son va directement à votre projet Soniox dans la région choisie. Sur
Android, la lecture à voix haute utilise la voix du système lorsque Soniox est désactivé.
Certaines voix nécessitent une connexion réseau.

La dictée crée un brouillon. Lorsque vous finissez de parler à Dosi, le texte est envoyé à Dosi
sur l’ordinateur choisi. Les demandes de croquis vont à Dosi ou à la session choisie. Les
réglages de l’agent déterminent si le modèle s’exécute en local ou utilise un service distant.

### Transcriptions de réunions

Avec le traitement local de la voix, un agent peut lancer un enregistrement dans sa propre session avec `kodosi meeting start`.
L’option `--everyone-knows` confirme que toutes les personnes qui parlent sont au courant de la
transcription. Kodosi ne redemande pas de confirmation. macOS exige l’accès au micro et, pour
les appels, aux sons du système. Les programmes exécutés dans les terminaux de Kodosi héritent
de ces autorisations.

Par défaut, Kodosi transcrit la conversation sur votre Mac sans conserver ni transmettre le son. Il
télécharge des versions précises des modèles vocaux depuis Hugging Face via HTTPS. La
transcription est un fichier Markdown sur le Mac. Les personnes qui partagent la session peuvent
la lire en direct sur le canvas. Les réunions de Dosi apparaissent sur son propre canvas. Quand
l’agent lit la transcription pour rédiger les notes, son fournisseur reçoit le texte.

Avec **Utiliser Soniox pour la voix**, le son du micro et de l’appel choisi, les indications de
langue et le texte à lire sont envoyés directement à Soniox dans la région de votre projet.
Soniox traite le contenu et facture votre compte. Le serveur de Kodosi conserve le réglage et la
clé sous forme chiffrée pour vos appareils approuvés, mais pas le son. Démarrez la réunion dans
l’app Mac et confirmez que tout le monde accepte ce transfert, ou choisissez le traitement local
pour cette réunion. Retirer une clé de Kodosi ne la révoque pas. Si vous perdez un appareil,
révoquez la clé dans Soniox et saisissez-en une nouvelle.

### Versions et installations des agents

**Machines** indique quelle version de chaque agent un ordinateur possède et s'il en existe une plus
récente. Pour connaître la version la plus récente, cet ordinateur interroge l'éditeur de l'agent,
uniquement pour les agents qu'il possède et au plus toutes les 30 minutes, sauf si vous lui demandez
de vérifier à nouveau : pour Claude Code sur `downloads.claude.ai` ; pour Codex, Copilot CLI et
OpenCode sur leurs pages de versions sur `github.com` (pour OpenCode, d'abord sur
`registry.npmjs.org`) ; pour Cursor sur `cursor.com` ; et pour Antigravity CLI à l'adresse de son
programme de mise à jour sur Google Cloud. Chaque requête contient la version de Kodosi et rien sur
vous, votre compte ou vos sessions. **Installer** et **Mettre à jour** exécutent sur cet ordinateur
le programme d'installation ou la commande de mise à jour de l'agent lui-même, et seuls vos propres
appareils peuvent les lancer.

## Connexions directes

Lorsque deux de vos propres appareils peuvent se joindre directement, sur le même réseau local ou
par traversée de NAT, le trafic des sessions circule directement entre eux avec le même
chiffrement de bout en bout au lieu de passer par le serveur relais. Les deux appareils voient
alors leurs adresses IP respectives. Lorsqu'ils ne le peuvent pas, le trafic passe en UDP par le
serveur relais avec le même chiffrement, et aucun des deux appareils ne voit l'adresse IP de l'autre.

Pour déterminer son adresse publique, Kodosi interroge le serveur Kodosi, qui voit de toute façon cette
adresse IP. Lorsqu'un appareil recherche ou maintient l'une de ces connexions (et pendant une minute
ensuite), il garde un unique port UDP ouvert et n'accepte de connexions que
d'appareils qui affichent l'une de vos sessions. Les sessions partagées avec d'autres personnes passent toujours par le serveur
relais, de sorte que les autres utilisateurs ne voient jamais vos adresses IP.

## Ce que voit le service

Le backend voit les enregistrements de comptes et d'appareils, l'appartenance aux projets, les
métadonnées des projets et des sessions, le type d'agent et l'état signalé de chaque session
(par exemple en cours ou en attente d'approbation, jamais le texte du terminal), quelle session
héberge le canvas de Dosi, si vous avez déjà consulté cet état, les en-têtes de routage,
l'horodatage et la taille des textes chiffrés (sauf pour le trafic qui emprunte un chemin direct en
pair à pair). Il voit également l'état d'activité de chaque appareil (dans Kodosi, dans une autre
app de bureau ou inactif) afin d'acheminer les notifications uniquement vers un appareil actif. Il
ne voit pas comment vos ordinateurs se réveillent : leurs adresses réseau et leurs réglages de
réveil ne circulent qu'entre vos propres appareils, chiffrés de bout en bout.

Vos notes sont stockées comme le contenu des projets : vos appareils les chiffrent et les signent,
et le backend ne conserve que le texte chiffré. Il peut toutefois savoir quelles semaines ont des
notes, combien contient chaque semaine ou page et quand cela change, mais pas ce qu'elles disent.
Chaque appareil garde aussi une copie de vos notes dans son propre stockage, et cette copie y reste
après la déconnexion. La suppression de votre compte supprime vos notes du backend, et chaque
appareil garde sa copie. Sur l'appareil où vous supprimez le compte, cette copie devient des notes
sans compte, qui rejoignent le compte qui s'y connecte ensuite. Si vous créez une nouvelle identité,
le backend les supprime également, et chaque appareil que vous approuvez à nouveau rapporte les
notes qu'il a gardées.

Votre conversation avec Dosi, les instructions de Dosi et le fichier de mémoire de Dosi sont
stockés de la même façon : le backend ne conserve que le texte chiffré, et seuls vos appareils
approuvés les lisent. L'agent sur lequel Dosi fonctionne, Claude Code, Codex ou Copilot CLI, reçoit les
instructions et la mémoire de Dosi avec chaque conversation, comme il reçoit vos messages.

Les notifications push mobiles transitent par APNs d'Apple ou FCM de Google. Ces fournisseurs
voient les identifiants des sessions en attente, terminées ou en échec, ainsi que leur type d'agent
et leur état, jamais le nom ni le contenu des sessions.

Le chiffrement ne masque pas ces métadonnées et ne protège pas contre les pannes serveur. Retirer un
appareil coupe son accès à partir de ce moment ; si un appareil est perdu ou volé, générez également
une nouvelle clé de récupération pour tenir cet appareil à l'écart. Si quelqu'un crée une nouvelle
identité sur votre compte alors que vous disposez encore d'appareils actifs, le backend retarde
l'opération de 24 heures et avertit vos appareils existants afin que vous puissiez l'annuler. Les
identifiants GitHub et Gitea restent sur votre machine.

Pour signaler une réponse ou une image, faites un appui long ou un clic droit et choisissez
**Signaler…**. Dans un projet, utilisez le menu du message. Pour un croquis, utilisez le sélecteur
de croquis. Une fois la connexion établie, l’app indique quel serveur reçoit le signalement. Son
opérateur peut lire votre identifiant de compte, l’objet du signalement et votre texte. Seul le
texte que vous ajoutez est inclus, sans pièce jointe. Les signalements sont supprimés après 30 jours
ou plus tôt si le compte concerné est supprimé.

Supprimer votre compte efface ses appareils, ses données de récupération, sa liste d'amis, ses
partages actifs et les projets dont vous êtes propriétaire. Vos messages dans les projets des autres
sont supprimés. Les tâches partagées et les liens vers les dépôts sont conservés. Les appareils se
mettent à jour à la reconnexion. Les copies exportées et l’historique signé des membres, qui
comprend le nom des appareils, peuvent subsister. Le backend conserve l'émetteur et le sujet de la
connexion supprimée pendant 30 jours afin de rejeter les jetons émis précédemment.

## Vérifier un téléchargement

Chaque version inclut `SHA256SUMS` (le condensat SHA-256 de chaque fichier distribué) et
`SHA256SUMS.asc`, signé avec la même clé Kodosi que celle qui signe le dépôt apt. Placez les deux
fichiers à côté de votre téléchargement et exécutez :

```sh
curl -fsSLO https://updates.kodosi.com/apt/kodosi-archive-keyring.pgp
gpgv --keyring ./kodosi-archive-keyring.pgp SHA256SUMS.asc SHA256SUMS
shasum -a 256 --ignore-missing -c SHA256SUMS
```

`gpgv` (fourni par GnuPG) doit indiquer une signature valide de la clé
`E8007A36D199B6EE755B1EE9C612C00442E52299`, et `shasum` doit afficher `OK` pour votre fichier.

## Signaler une vulnérabilité

Utilisez le [signalement privé de vulnérabilités sur GitHub](https://github.com/johnkozaris/Kodosi/security/advisories/new)
ou écrivez à [security@kodosi.com](mailto:security@kodosi.com) en indiquant le commit ou la version,
les étapes de reproduction, l'impact et des journaux expurgés. Merci de ne pas publier les détails
d'une vulnérabilité dans les issues publiques.
