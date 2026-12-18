# advina

Un bureau Linux minimaliste, aux formes arrondies et ondulées, écrit en Rust.
*A minimalist, rounded, wavy Linux desktop written in Rust.*

advina est un **shell** (barre, panneau rapide, recherche, musique, menu
d'alimentation) qui tourne au-dessus du compositeur Wayland
[niri](https://github.com/YaLTeR/niri). niri gère les fenêtres, les bureaux et
l'aperçu ; advina dessine tout le reste avec [iced](https://iced.rs).

La maquette interactive complète (Settings, écran de connexion, widgets…) est
dans [`mockup/`](mockup/) : ouvrez `mockup/Main.dc.html` dans un navigateur.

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

Le script installe les paquets nécessaires, Rust si besoin, compile advina
dans `~/.local/bin`, installe la police Outfit, écrit
`~/.config/advina/config.toml` et la config niri (l'ancienne est sauvegardée).
Ensuite : déconnexion, choisir **niri** sur l'écran de connexion, reconnexion.

Options :

| Variable | Effet |
|---|---|
| `ADVINA_KEYD=1` | Appuyer sur Super seul ouvre la recherche (installe keyd) |
| `ADVINA_KEEP_NIRI=1` | Ne touche pas à votre config niri |
| `ADVINA_NO_PACKAGES=1` | Saute l'installation des paquets |

Exemple : `curl -fsSL …/install.sh | ADVINA_KEYD=1 bash`

## Raccourcis

| Touches | Action |
|---|---|
| Super+Space (ou Super seul avec keyd) | Barre de recherche |
| Super+A | Aperçu des fenêtres |
| Super+Q, Alt+F4 | Fermer la fenêtre |
| Super+1…4 | Aller au bureau 1…4 |
| Super+Shift+1…4 | Déplacer la fenêtre vers un bureau |
| Alt+Tab | Changer de fenêtre |
| Ctrl+Shift+S | Capture d'une zone |
| Super+H | Réglages (fichier de config pour l'instant) |
| Super+Return | Terminal |

## Réglages

`~/.config/advina/config.toml` :

```toml
accent = "peach"      # peach, sky, mint, lilac, rose, butter
background = "brown"  # brown, slate, forest, plum, wine, graphite
font = "Outfit"
clock_24h = true
```

## Ce qui marche / ce qui manque

Fait : barre (applications, bureaux en petites boules, musique, statut,
alimentation), panneau rapide (Wi-Fi, Bluetooth, mode nuit, son, luminosité,
mode d'énergie, presse-papiers, verrouillage), recherche floue des apps
(« so » → Sober, Spotify), popup musique, menu d'alimentation.

Pas encore : l'app Réglages graphique, l'app Fichiers, la Boutique, l'écran de
connexion, les widgets du bureau, la liste des réseaux Wi-Fi. Le shell n'a pas
encore été testé sur une vraie machine : merci d'ouvrir une issue si quelque
chose casse.

## Développement

```sh
cargo build
cargo test
advina bar      # ou panel, search, music, power
```

Chaque popup est un processus séparé ; relancer la même commande la referme.
L'accès au système passe par les outils standards : `wpctl`, `brightnessctl`,
`nmcli`, `bluetoothctl`, `playerctl`, `powerprofilesctl`, `wlsunset`,
`cliphist`, `niri msg`.

---

### English

**Install:** `curl -fsSL https://raw.githubusercontent.com/knsumed/advina/main/install.sh | bash`
(or clone and run `./install.sh`). Then log out and pick **niri** at login.
advina is the shell (bar, quick panel, search, music, power menu) on top of the
niri compositor. Shortcuts and settings are in the tables above. Settings,
Files, Store, the login screen and desktop widgets exist only in the mockup so
far, and the shell has not been tested on real hardware yet.
