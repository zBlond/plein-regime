# Plein Régime 2.10.1

Optimise le PC pendant une partie, montre ce que le jeu utilise, dit ce qui l'a freiné, puis remet tout comme avant.

## Où est quoi

| Fichier | Rôle |
|---|---|
| `src/engine.rs` | applique les réglages, surveille la partie, remet en état |
| `src/games.rs` | cherche les jeux, leurs images et leurs logos |
| `src/art.rs` | image officielle d'un jeu qui n'en a pas sur le PC (Microsoft Store ou Steam) |
| `src/apps.rs` | liste fermée des applis qu'on a le droit de fermer, et des programmes de fond qui passent après le jeu |
| `src/fps.rs` | images par seconde et saccades, données par Windows (ETW) |
| `src/trace.rs` | déroulé d'une partie, gardé avec l'historique |
| `src/metrics.rs`, `src/nvml.rs` | parts du jeu, des applis et de Windows ; température ; watts d'une carte NVIDIA |
| `src/limits.rs`, `src/ram.rs` | ce qui a freiné la partie et quoi changer ; barrettes et emplacements libres |
| `src/laptop.rs` | mode Performance des portables, selon la marque |
| `src/upscale.rs` | DLSS, FSR, XeSS et génération d'images : cherche seulement les noms des fichiers du jeu |
| `src/tidy.rs` | page Windows : coupe ce qui tourne pour rien, et remet tout |
| `src/history.rs` | parties enregistrées |
| `src/sound.rs` | sons courts fabriqués par l'appli, aucun fichier |
| `src/tray.rs` | icône près de l'horloge et son menu |
| `src/overlay.rs` | compteur affiché pendant le jeu |
| `src/flou.rs` | verre dépoli des fenêtres posées sur la page |
| `src/update.rs`, `outils/publier.py` | mises à jour depuis GitHub ; signature d'une nouvelle version |
| `src/langue.rs` | français ou anglais |
| `src/win.rs` | appels Windows, sans décision : boost, verre, raccourci, écran |
| `src/ui.rs`, `src/charts.rs`, `src/theme.rs`, `src/images.rs` | fenêtre, graphiques, thèmes Classique et Transparent, couleurs |
| `examples/essai.rs` | essais en console |

## Règles à garder

1. Noter l'ancienne valeur **avant** de changer un réglage : `session.json` pour le boost, `allege.json` pour la page Windows.
2. Ne jamais ouvrir le processus d'un jeu qui a un anticheat, ni ajouter de fichier dans son dossier.
3. Ne fermer que les applis de la liste, ou ajoutées par l'utilisateur.
4. Ne jamais toucher à l'antivirus, au pare-feu et aux mises à jour de Windows. Rien n'est désinstallé.
5. Internet sert à deux choses : télécharger une fois l'image d'un jeu (Microsoft Store ou Steam), et chercher une nouvelle version sur GitHub. En HTTPS, sans rien envoyer, jamais pendant une partie. Sans Internet, un décor aux couleurs du jeu remplace l'image.
6. Un navigateur n'est arrêté sans question que si l'utilisateur l'a demandé.
7. Ne dire que ce qui est mesuré. Quand une cause n'est pas sûre, l'écrire. Le gain du boost ne s'affiche qu'avec une partie d'au moins 8 minutes dans chaque mode, et seulement s'il dépasse l'écart entre deux parties du même mode (`compare` et `versus` dans `history.rs`).
8. Mise en page : onglets en haut au centre, une carte par sujet. Seuls les boutons réagissent à la souris, l'image du jeu ne bouge pas. Dans toutes les cartes, le titre et les boutons d'en-tête sont sur la même ligne de 32 points (`entete` dans `theme.rs`), à 10 points du haut. Les cartes sont à 12 points l'une de l'autre, 14 entre les jeux. Tout ce qui se clique ressort, avec la même matière (`relief` dans `theme.rs`) : lumière en haut, bord clair puis sombre, ombre dessous. Rien n'est en creux ; ce qui est grisé est plat. Un bouton posé sur l'image du jeu (`Genre::Fume`) est en ardoise claire, avec un liseré jusqu'en bas : noir, il disparaissait dans l'ombre.
9. Lisibilité : six tailles de texte (`theme.rs`), 13 points au minimum. Une icône seulement si elle dit plus que le texte (lecture, arrêt, ajout, alerte), jamais devant un titre. Un nombre n'apparaît qu'une fois par page.
10. Un seul bouton de couleur pleine par page ou par fenêtre, celui de l'action principale. Une explication va dans la bulle du réglage ; elle reste à l'écran seulement si on peut perdre quelque chose ou si le réglage est grisé.
11. Une page trop haute défile (barre visible, molette, Page suivante). Elle ne se tasse pas et ses textes ne rétrécissent pas pour tenir. Une longue liste (applis à fermer, applis au démarrage) défile dans sa propre carte (`defiler` dans `ui.rs`), pas la page. À l'accueil, la place en plus va d'abord à la carte des applis, puis se partage entre les rangées.
12. L'image du jeu est cadrée autour de son sujet (`focus` dans `images.rs`), à droite des textes.
13. Augmenter `version` dans `Cargo.toml` à chaque livraison : une version plus récente ferme l'ancienne et prend sa place, le raccourci du Bureau la suit, et l'ancienne propose de l'ouvrir si elle la trouve dans son dossier. Garder `PleinRegime` au début du nom du fichier.
14. L'écran n'est lu que dans le thème transparent, le long du bord des cartes, pour doser leur teinte. Rien n'est gardé, et rien n'est lu pendant un boost.
15. Ne pas borner une valeur avec `clamp` quand le maximum est calculé : un arrondi suffit à le faire passer sous le minimum, et l'appli s'arrête (c'est arrivé en 2.4 avec une fenêtre large). Écrire `.min(max).max(min)`. Après chaque changement d'affichage, redimensionner la fenêtre dans tous les sens sur chaque page.

## Thème transparent

On voit vraiment ce qu'il y a derrière la fenêtre, flouté ou net. Chaque carte se fonce selon la clarté mesurée derrière elle, juste assez pour qu'on puisse lire. Les fenêtres posées sur la page sont en verre dépoli : l'appli reprend son propre dessin, le réduit et le lisse (`flou.rs`). Quand le type de fond est « Net », Windows floute le Bureau le temps qu'une de ces fenêtres est ouverte.

Le flou est celui de `SetWindowCompositionAttribute`, état 3, sans teinte (`set_glass` dans `win.rs`). La 2.6 l'a vérifié avec une mire sur le PC de l'utilisateur, Windows 11 version 26300 : il floute vraiment. L'acrylique de Windows 11, lui, ne se dessine pas ou donne une plaque grise. La mire a été retirée ensuite : elle se voyait. Pendant un boost, Windows ne floute plus : le verre devient net.

## Nouveautés de la 2.7, et leurs règles

- **Avant de lancer** (`manque` dans `ui.rs`) : si la mémoire que le jeu réserve d'habitude ne tiendra pas, même après le boost, l'appli propose de fermer d'autres programmes. S'il y a la place, rien ne s'affiche.
- **Près de l'horloge** : fermer la fenêtre la range. Rangée, elle ne dessine rien. Windows ne redessine pas une fenêtre cachée, et eframe tournerait à vide en attendant : `hide` dans `win.rs` lui accorde une image par seconde. « Quitter » dans le menu ferme pour de bon, après avoir tout remis.
- **Compteur** : une fenêtre ordinaire, posée au-dessus, que la souris traverse. Rien n'est ajouté au jeu. Jamais sur Valorant (`counter_allowed`).
- **Meilleur réglage** : deux réglages joués 10 minutes chacun au moins, et un écart plus grand que leurs variations. Sinon, « Pas encore sûr ».
- **Barre du haut** : la fenêtre reste une vraie fenêtre Windows, seule sa barre de titre est retirée (`window_proc`). winit croit qu'elle est encore là : sa hauteur est retirée des tailles demandées. Le menu système (`WS_SYSMENU`) est retiré aussi : sinon Windows dessine ses trois boutons derrière notre barre, et on les voit à travers le verre.
- **Mini-fenêtre** : une seule carte, jusqu'aux bords. Le reste est retiré.
- **Couleur choisie** : elle colore aussi le fond. « Selon le jeu » garde l'image.
- **Langue** : chaque texte s'écrit dans les deux langues, avec `mot` ou `dire!`. Les noms des listes fixes sont traduits au moment de les montrer (`fixe`). Les bilans des parties déjà jouées restent dans leur langue.

## Nouveautés de la 2.8, et leurs règles

- **Saccades** : une image d'au moins 50 ms, et 2,5 fois plus longue que les précédentes. Plusieurs à la suite en font une seule. La première minute ne compte pas. Un jeu bloqué à 75 images par seconde n'ira pas plus haut avec le boost : c'est là que son gain se voit.
- **Écart affiché** (`smooth` dans `history.rs`) seulement s'il dépasse le hasard et si aucune partie ne dit le contraire. Il faut une partie de 8 minutes dans chaque mode, jouée avec la 2.8.
- **Hors du jeu** : dès qu'une autre fenêtre passe devant, les images, les saccades et le bilan ne comptent plus. Beaucoup de jeux ralentissent exprès dans ce cas, ce qui faussait les moyennes.
- **Déroulé** : 120 tranches au plus, plus larges pour une longue partie. Gardé pour les 80 dernières parties.

## Nouveautés de la 2.9, et leurs règles

- **Comparatif** : l'encadré « Images par seconde » garde ses deux barres et un bouton « Comparer ». La fenêtre montre cinq mesures avec et sans boost (`history::versus`). Un écart n'est chiffré que s'il dépasse un seuil et l'écart entre deux parties du même mode ; sinon, « Pas d'écart net ». Sous 8 minutes de jeu dans un mode : « À confirmer ».
- **Graphiques plats** : le relief essayé dans la 2.9 est retiré. Camemberts, barres, colonnes et courbes n'ont ni lumière ni ombre ; seul ce qui se clique est en relief.
- **Barre de défilement des pages** : à 6 points des encadrés, pas au bord de la fenêtre.
- **Élément choisi** (onglet, réglage, pastille) : verre teinté de la couleur vive avec un bord fin (`choix` et `teinte` dans `theme.rs`), à la place du blanc plein. Le dosage dépend du thème et de la clarté de la couleur, pour garder un contraste de 5 avec le texte. Seuls l'action principale et les interrupteurs allumés ont la couleur pleine.
- **Mesures affichées** : un seul réglage pour le compteur et la petite fenêtre, dans l'encadré « Affichage » des réglages (`Measure` dans `overlay.rs`). Il en reste toujours une. Au-delà de trois, la petite fenêtre prend une deuxième ligne.
- Pas de mesure du ping : refusée, gain trop faible.

## Nouveautés de la 2.10, et leurs règles

- **Mises à jour** : 8 secondes après l'ouverture, puis toutes les 12 heures, jamais pendant un boost. L'appli lit `version.txt` dans la dernière Release, vérifie sa signature Ed25519, télécharge le programme, vérifie sa taille, son empreinte SHA-256 et son numéro, puis le pose à côté d'elle. Rien ne s'ouvre sans un clic sur « Mettre à jour ». Une version plus ancienne est ignorée, même signée.
- **Ancienne version** : rangée dans `Anciennes versions` à la première ouverture de la nouvelle, jamais supprimée.
- **Clé de signature** : jamais dans le dépôt. Sans elle, une version publiée est refusée par l'appli.

- **Messages** : une réponse à un clic reste sous les onglets, sur toutes les pages, même quand on a défilé.

### Publier une version

1. Changer `version` dans `Cargo.toml`, compiler sans l'option `demo`, nommer le programme `PleinRegime-X.Y.exe`.
2. `python3 outils/publier.py fiche plein-regime.key PleinRegime-X.Y.exe` : écrit `version.txt`.
3. Créer la Release `vX.Y` sur GitHub avec ces deux fichiers, et la laisser comme dernière version (« latest »).

## Compiler sous Windows

Installer Rust, supprimer `.cargo/config.toml`, puis `cargo build --release`.
Ne pas activer l'option `demo` : elle affiche de fausses mesures et un faux bureau, pour les captures d'écran et la mesure du contraste des textes.

Réglages, historique, journal et images : `%APPDATA%\PleinRegime`.
Police Onest (licence OFL) et icônes Lucide (licence ISC), textes dans `assets`.
