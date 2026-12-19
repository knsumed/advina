# advina

Un environnement de bureau Linux minimaliste, arrondi, écrit en Rust, de zéro.
*A minimalist, rounded Linux desktop environment, written from scratch in Rust.*

advina est un **DE complet**, comme GNOME ou KDE, mais à nous :

- **advina-compositor** : notre propre compositeur Wayland (comme KWin ou Mutter),
  construit sur la bibliothèque [smithay](https://github.com/Smithay/smithay).
  Fenêtres flottantes (pas de tiling), barres de titre avec fermer / réduire /
  plein écran **à gauche**, bordure de la couleur d'accent, coins arrondis,
  ombres, apparition en fondu, 4 bureaux.
- **le shell advina** : barre, panneau rapide, recherche, musique, menu
  d'alimentation, dessinés avec [iced](https://iced.rs).
- **la session** : une entrée « advina » sur l'écran de connexion.

La maquette interactive complète (Réglages, écran de connexion, widgets,
sélecteur de fond d'écran…) est dans [`mockup/`](mockup/).

## Installation

Une seule commande (Arch, Fedora, Debian/Ubuntu) :

```sh
curl -fsSL https://raw.githubusercontent.com/knsumed/advina/main/install.sh | bash
```

Ou avec git :

```sh
git clone https://github.com/knsumed/advina
cd advina
./install.sh
```

Le script installe les paquets nécessaires, Rust si besoin, compile advina et
advina-compositor, les installe dans `/usr/local`, ajoute la session « advina » à
l'écran de connexion et écrit `~/.config/advina/config.toml`.
Ensuite : déconnexion, choisir **advina** sur l'écran de connexion, reconnexion.

| Variable | Effet |
|---|---|
| `ADVINA_NO_PACKAGES=1` | Saute l'installation des paquets |
| `ADVINA_PREFIX=/usr` | Dossier d'installation (défaut `/usr/local`) |
| `ADVINA_BRANCH=main` | Branche à installer |

Pour l'instant advina s'installe seulement ainsi (curl ou git clone). Les
paquets apt / dnf / pacman viendront plus tard (les recettes sont déjà dans
`packaging/`).

### Mettre à jour

```sh
advina-update
```

Il regarde s'il y a du nouveau, affiche la liste des changements, recompile,
installe (mot de passe sudo demandé), puis relance tout de suite la barre, les
widgets et les notifications. Le compositeur (fenêtres, raccourcis) passe à la
nouvelle version à la prochaine connexion ; il le dit quand c'est le cas.

| Option | Effet |
|---|---|
| `--check` | Dit seulement s'il y a une mise à jour |
| `--quick` | Saute l'étape des paquets |
| `--force` | Recompile même si tout est déjà à jour |

Il reprend la source utilisée à l'installation (`~/.local/src/advina`, ou votre
propre clone git, sans jamais écraser vos changements). La première fois,
relancez l'installation une dernière fois pour obtenir `advina-update`.

### Si ça ne démarre pas

La session écrit tout ce que le compositeur affiche dans
`~/.local/state/advina/session.log` (la précédente est gardée dans
`session.old.log`). Si l'écran reste noir ou revient à l'écran de connexion :

1. `Ctrl+Alt+F3` pour une console texte, se connecter ;
2. lancer `advina-report` : il écrit `~/advina-report.txt` (système, carte
   graphique, pilote, état de nvidia-drm, fin du journal de session). Rien
   n'est envoyé nulle part ;
3. joindre ce fichier à une issue.

Dans la session, `Super+Shift+E` quitte advina.

## Raccourcis

| Touches | Action |
|---|---|
| Super seul, Super+Space | Recherche |
| Super+Q, Alt+F4 | Fermer la fenêtre |
| Super+1…4 | Aller au bureau 1…4 |
| Super+Shift+1…4 | Déplacer la fenêtre vers un bureau |
| Alt+Tab, Alt+Shift+Tab | Changer d'appli (icône et nom) |
| Super+A, Super+Tab | Aperçu : toutes les fenêtres, glisser une fenêtre sur un bureau |
| Ctrl+Shift+S, Super+Shift+S, Shift+Impr | Capture d'une zone (ou d'une fenêtre d'un clic) |
| Impr | Capture de l'écran |
| Alt+Impr | Capture de la fenêtre active |
| Super+← / Super+→ | Fenêtre sur la moitié gauche / droite |
| Super+↑ / Super+↓ | Agrandir / restaurer ou réduire |
| Super+D | Afficher le bureau (encore une fois pour revenir) |
| Super+C | Centrer la fenêtre |
| Alt+Super+C | Enregistrer l’écran (encore une fois pour arrêter) |
| Super+Ctrl+← / → , Super+Page préc./suiv. | Bureau précédent / suivant |
| Super+E | Fichiers |
| Super+. (ou Super+;) | Emoji : chercher, cliquer, il est tapé dans l'app (et copié) |
| Ctrl+Alt+T | Terminal |
| Ctrl+Alt+Suppr | Menu d'alimentation |
| Super+F / double-clic sur le titre | Agrandir |
| F11 | Plein écran (et retour) |
| Super+M | Réduire |
| Super+glisser (gauche / droit) | Déplacer / redimensionner (n'importe où dans la fenêtre) |
| Super+H | Réglages |
| Super+W / clic droit sur le bureau → Change wallpaper | Sélecteur de fond d'écran |
| Super+Return | Terminal |
| Super+L | Verrouiller |
| Super+Shift+E | Quitter la session |
| Ctrl+Alt+F1…F12 | Changer de console |

Les captures sont enregistrées dans `Images/Screenshots` (dossier
`XDG_PICTURES_DIR`) et copiées dans le presse-papiers (image PNG).

Les chiffres marchent aussi en AZERTY (&, é, ", ').

Pour redimensionner à la souris, attrapez juste à l'extérieur du bord de la
fenêtre (la flèche apparaît) ; près d'un coin, c'est le coin qui est pris.

## Premier démarrage et Réglages

Au premier démarrage, un assistant de bienvenue règle l'essentiel : écrans,
clavier,
couleurs, fond d'écran, barre (position et transparence), puis montre les
raccourcis. Tout s'applique en direct.

**Réglages** (Super+H) : Apparence (accent, fond, fond d'écran, police,
animations), Barre (haut/bas/gauche/droite, taille, **transparence**, ordre
et côté des icônes, horloge, batterie), Affichage (écrans, luminosité, mode
nuit), Son (volume, sortie audio), Connexions (Wi-Fi, Bluetooth), Clavier et
souris (disposition, touche Super, vitesse, défilement naturel, toucher pour
cliquer, raccourcis), Énergie (mode, mise en veille automatique), Date et
heure, Utilisateurs, À propos.

## Écrans et cartes graphiques

**Réglages → Affichage** (et l'assistant au premier démarrage) : les écrans
dessinés côte à côte, à glisser pour les placer comme sur le bureau ; pour
chacun, allumé ou éteint, écran principal (la barre et les nouvelles
fenêtres), résolution, fréquence, échelle (100 à 300 %) et rotation.
« Apply » demande « Keep these settings? » et revient en arrière tout seul
après 15 secondes si on ne confirme pas (au cas où l'écran reste noir).

Chaque écran est reconnu par son EDID (marque, modèle, numéro de série) :
il garde ses réglages quel que soit le port où on le branche. Tout est dans
`~/.config/advina/displays.toml`. Brancher ou débrancher un écran marche à
chaud.

**Intel, AMD, NVIDIA** : advina-compositor dessine avec OpenGL ES sur GBM,
comme GNOME et KDE.

- Intel et AMD : pilotes libres de Mesa, rien à faire.
- NVIDIA : pilote propriétaire **535 ou plus récent** (495 au minimum) avec
  le paramètre noyau `nvidia-drm.modeset=1` (`install.sh` vérifie et dit
  quoi faire), ou le pilote libre nouveau.
- Portables à deux GPU (Intel + NVIDIA, AMD + NVIDIA) : le GPU principal
  dessine, les écrans branchés sur l'autre marchent aussi. Pour choisir le
  GPU : `ADVINA_DRM_DEVICE=/dev/dri/renderD129`.
- Écran noir ou image cassée avec un pilote : `ADVINA_NO_MODIFIERS=1`.

Ces variables se mettent dans `~/.config/advina/environment` (une ligne
`NOM=valeur` chacune), lu au démarrage de la session.

## Écran de connexion

advina a son propre écran de connexion, avec le même style que l'écran de
verrouillage : l'horloge qui tourne, la liste des comptes, le mot de passe,
le choix de la session (en bas à gauche) et les boutons d'alimentation (en
bas à droite). Il retient le dernier compte et la dernière session.

Il s'appuie sur **greetd**, le petit service qui vérifie le mot de passe et
ouvre la session ; tout ce qu'on voit est advina
(`advina-compositor --greeter` lance `advina greeter`). Pour l'activer :

```sh
sudo apt install greetd        # ou dnf / pacman
advina-use-greeter             # demande confirmation, effet au prochain démarrage
advina-use-greeter --undo      # revenir à l'ancien écran (GDM, SDDM…)
```

Sans ça, advina apparaît simplement dans la liste des sessions de GDM, SDDM
ou LightDM, comme avant.

## Écran de verrouillage

Super+L, « Lock » dans le menu d'alimentation, ou `advina lock`. Le fond
d'écran assombri, l'horloge dans son badge ondulé qui tourne doucement (un
clic montre la date), votre nom, le mot de passe, la musique en cours et le
bouton d'alimentation. L'écran se verrouille aussi avant chaque mise en
veille.

Le mot de passe est vérifié par PAM (service `/etc/pam.d/advina-lock`,
installé avec advina). Le verrouillage passe par le protocole
ext-session-lock : si l'écran de verrouillage plante, advina-compositor garde la
session verrouillée (écran vide) ; depuis une console (Ctrl+Alt+F2),
`WAYLAND_DISPLAY=wayland-1 advina lock` le fait revenir.

## Notifications

`advina notifications` (lancé avec la session) est le service de
notifications du bureau (`org.freedesktop.Notifications` sur D-Bus) : ce que
`notify-send`, le navigateur ou les messageries envoient s'affiche en bulle
en haut à gauche, sous la barre, avec l'icône de l'appli, une croix et les boutons de l'appli
(Répondre…). Un clic sur la bulle ouvre l'appli ; la bulle part toute seule
après quelques secondes (pas tant que la souris est dessus), sauf les
alertes critiques, entourées de la couleur d'accent. Les 50 dernières sont
gardées dans le panneau rapide (section « Notifications », avec « Clear » et
« Do not disturb » qui cache les bulles sans rien perdre).

Sous le volume du panneau rapide, chaque appli qui joue du son (navigateur,
Discord, jeu…) a son propre curseur ; un clic sur sa pastille la coupe.

## Icônes d'apps (zone de notification)

Les apps qui laissent une icône quand on ferme leur fenêtre (Discord, Steam,
Nextcloud, Telegram…) l'affichent dans la barre, juste avant les boutons de
droite. Clic gauche : ouvre l'app. Clic droit : son menu (Quitter, statut…).
Clic milieu : l'action secondaire de l'app. Le protocole est celui de KDE
(StatusNotifierItem), utilisé aussi par libappindicator.

## Emoji

`advina emoji` (Super+. ou Super+;) : cherchez (« heart », « thumbs up »…)
ou parcourez par catégorie (Tab pour passer à la suivante), puis cliquez ou
Entrée : l'emoji est tapé dans l'appli où vous étiez (avec `wtype`) et copié
dans le presse-papier. Les derniers utilisés sont en premier.

## Fichiers

`advina files [dossier]` (Super+E, ou « Files » dans la recherche) : le
gestionnaire de fichiers d'advina. Barre latérale avec les dossiers de
l'utilisateur (noms localisés lus dans `user-dirs.dirs`), Ordinateur et
Corbeille, plus la place libre sur le disque. Fil d'Ariane cliquable, recherche
dans le dossier, vue grille (aperçu des images) ou liste triable (nom, date,
taille). Clic pour choisir (Ctrl / Maj pour plusieurs), double-clic pour
ouvrir (les fichiers s'ouvrent avec l'appli par défaut via `xdg-open`), clic
droit pour le menu : nouveau dossier, copier, couper, coller, renommer,
copier l'emplacement, terminal ici, fichiers cachés. La corbeille est celle
de freedesktop.org (partagée avec les autres bureaux) : restaurer, supprimer
pour de bon, vider. Le dossier se met à jour tout seul quand une autre appli
le change.

| Raccourci | Action |
|---|---|
| Entrée / double-clic | Ouvrir |
| Suppr | Mettre à la corbeille (Maj+Suppr : supprimer pour de bon) |
| F2 | Renommer |
| Ctrl+C / X / V | Copier / couper / coller |
| Ctrl+A | Tout sélectionner |
| Ctrl+Maj+N | Nouveau dossier |
| Ctrl+H | Fichiers cachés |
| Ctrl+F | Chercher dans le dossier |
| Ctrl+L | Copier l'emplacement |
| Ctrl+1 / Ctrl+2 | Grille / liste |
| Retour arrière, Alt+↑ | Dossier parent |
| Alt+← / Alt+→ | Précédent / suivant |
| Flèches, Début, Fin | Se déplacer |

## Terminal (Advine)

`advina terminal` (Super+Return, Ctrl+Alt+T, ou « Advine » / « Terminal »
dans la recherche) : Advine, le terminal d'advina, en verre dépoli : derrière la fenêtre, le
fond d'écran flouté ; dessus, la couleur de fond du thème en transparence. Les
16 couleurs sont des pastels qui tirent vers la couleur d'accent, et tout
suit les Réglages en direct (accent, fond). Onglets arrondis avec un + ;
couleurs 24 bits, souris, liens (Ctrl+clic).

| Raccourci | Action |
|---|---|
| Ctrl+Maj+T / Ctrl+Maj+W | Nouvel onglet / fermer l'onglet |
| Ctrl+Tab, Ctrl+Maj+Tab, Ctrl+Page préc./suiv. | Onglet suivant / précédent |
| Alt+1…9 | Aller à l'onglet |
| Ctrl+Maj+N | Nouvelle fenêtre |
| Ctrl+Maj+C / Ctrl+Maj+V | Copier / coller |
| Ctrl+= / Ctrl+- / Ctrl+0 | Agrandir / réduire / taille normale du texte |

`advina terminal -e commande…` lance une commande, `--dir dossier` démarre
ailleurs. C'est le terminal du bureau (Super+Entrée, Ctrl+Alt+T, menu,
Fichiers). Pour en préférer un autre, mettez `ADVINA_TERMINAL=foot` (par
exemple) dans `~/.config/advina/environment`. Après `advina-update`, fermez
la session et rouvrez-la pour que le compositeur prenne la nouvelle version.

## Widgets

Sur le bureau : attrapez un widget et posez-le où vous voulez ; clic droit
dessus pour le retirer (« Remove ») ou le remettre à sa place habituelle
(« Usual place »). Dans Réglages → Desktop, chaque widget a aussi son
interrupteur, et les changements s'appliquent tout de suite.

`advina widgets` (lancé par le compositeur au démarrage) pose sur le bureau
les widgets de la maquette, au-dessus du fond d'écran et sous les fenêtres :

- **Système** (en haut à droite) : CPU, GPU et RAM dans des badges festonnés
  avec un anneau. Le GPU est lu dans sysfs (AMD, Intel Xe) ou avec
  `nvidia-smi` ; sans chiffre GPU, c'est le disque qui est montré.
- **Lecture en cours** (en bas à gauche) : le disque tourne pendant la musique,
  l'onde avance avec la chanson ; précédent, -10 s, lecture/pause, +10 s,
  suivant (via `playerctl`, donc n'importe quel lecteur MPRIS).
- **Météo** : température, ciel et 3 jours, depuis Open-Meteo (gratuit, sans
  compte). La ville se règle dans Réglages › Desktop ; vide, elle
  est trouvée à partir de la connexion internet. Actualisée toutes les 30 min,
  la dernière prévision est gardée hors ligne.
- **Paroles** (en bas à droite) : paroles synchronisées depuis LRCLIB, la ligne
  chantée en couleur d'accent.
- **Notes** (en haut à gauche) : un pense-bête ; cliquez dedans et écrivez,
  c'est enregistré tout seul dans `~/.config/advina/notes.txt`. Attrapez-le
  par son titre pour le déplacer.

**Les placer** : attrapez un widget par une partie sans bouton, glissez-le et
lâchez-le où vous voulez sur le bureau ; il garde sa place (clés
`widget_usage`, `widget_music`, `widget_weather`, `widget_lyrics`, `widget_notes` du config,
`"x,y"` de 0 à 1, ou `"off"`). Réglages › Desktop montre aussi le bureau en
petit pour les déplacer un par un, un interrupteur par widget et « Usual
places » pour tout remettre.

Les widgets évitent la barre où qu'elle soit, suivent les couleurs, et
s'enlèvent tous avec l'interrupteur « Widgets » des Réglages. Clic droit à
côté : toujours le menu du bureau.

## Boutique (Flatpak)

`advina store` (ou « Store » dans la recherche) : chercher, installer, mettre
à jour et supprimer des applis de Flathub, avec le style advina. Les applis
s'installent pour ton compte (pas de mot de passe) et apparaissent tout de
suite dans la recherche. Il faut le paquet `flatpak` ; si Flathub n'est pas
encore ajouté, la Boutique propose de le faire en un clic.

## Apps X11 (XWayland)

advina est un bureau Wayland. Les vieilles applications et les jeux qui ne
parlent que X11 marchent quand même : le compositeur lance `Xwayland` au
démarrage de la session et règle `DISPLAY` pour tout ce qui est lancé ensuite.
Ces fenêtres ont la même barre de titre, les mêmes ombres et les mêmes
raccourcis que les autres ; leurs menus s'ouvrent au bon endroit, et le
copier-coller passe entre apps X11 et Wayland.

Il faut le paquet `xwayland` (Debian/Ubuntu), `xorg-x11-server-Xwayland`
(Fedora) ou `xorg-xwayland` (Arch) ; il est recommandé par le paquet advina.
Pour s'en passer : `ADVINA_NO_XWAYLAND=1` dans `~/.config/advina/environment`.

## Fond d'écran

Clic droit sur le bureau → **Wallpaper** : un carrousel avec l'image
d'advina, ses 9 variantes de couleur (Haze, Ember, Rose, Lavender, Sage, Glacier, Sand, Crimson, Night) et vos images de `~/Pictures/Wallpapers` ou
`~/.local/share/advina/wallpapers`. Filtre par couleur, favoris, aléatoire ;
le fond change en fondu dès qu'on clique.

## Réglages

`advina settings` (Super+H) : 13 pages comme dans la maquette, à savoir
Apparence, Écran, Son, Connexions, Barre, Bureau (animations, widgets, ville
de la météo), Notifications (bulles, Ne pas déranger, sur l'écran de
verrouillage, historique), Clavier et souris, Date et langue (heure
automatique, fuseau horaire, langue), Confidentialité et sécurité
(verrouiller après, localisation, caméra et micro, pare-feu), Utilisateurs
(nom, mot de passe, connexion automatique, autres utilisateurs), Énergie et
À propos.

Ce qui touche tout l'ordinateur passe par `advina-admin` dans un terminal,
qui dit ce qu'il fait et demande le mot de passe (sudo) : connexion
automatique (greetd, SDDM, LightDM ou GDM), pare-feu (ufw ou firewalld),
heure, fuseau, langue, ajout d'utilisateurs.

Tout est aussi dans `~/.config/advina/config.toml` :

```toml
accent = "peach"      # peach, sky, mint, lilac, rose, butter
background = "brown"  # brown, slate, forest, plum, wine, graphite
font = "Outfit"
clock_24h = true
wallpaper = "advina"  # ou haze, ember…, ou le chemin d'une image
widgets = true
weather_place = ""    # vide : trouvée depuis la connexion
lock_after = 5        # minutes sans utilisation (0 : jamais)
notifications = true
do_not_disturb = false
```

## Ce qui marche / ce qui manque

Fait : le compositeur (fenêtres, décorations, bureaux, layer-shell pour la
barre, presse-papiers, verrouillage), la barre, le panneau rapide, la
recherche floue, le popup musique, le menu d'alimentation, l'écran de
verrouillage, les Réglages, l'assistant de bienvenue et les apps X11
(XWayland), la Boutique, le Terminal et l'écran de connexion. Testé en mode imbriqué
(`advina-compositor --nested`).

Pas encore : le mode matériel (`--tty`) est écrit mais **pas encore testé sur
une vraie machine**. Merci
d'ouvrir une issue si quelque chose casse.

## Développement

```sh
cargo build --workspace
cargo test --workspace
advina-compositor --nested     # dans une session existante, ouvre une fenêtre
```

advina-compositor écoute sur `$XDG_RUNTIME_DIR/advina-compositor.sock`
(`workspaces`, `workspace N`, `close`, `quit`).

---

### English

advina is a full desktop environment written from scratch in Rust: its own
Wayland compositor (advina-compositor, built on smithay; floating windows, title
buttons on the left, accent-coloured borders, rounded corners, shadows) plus
the advina shell (bar, quick panel, search, music, power menu).

**Install:** `curl -fsSL https://raw.githubusercontent.com/knsumed/advina/main/install.sh | bash`
(or clone and run `./install.sh`), then log out and pick **advina** at login.
Shortcuts and settings are in the tables above. The hardware (`--tty`) mode
has not been tested on real machines yet.
