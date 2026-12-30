# Plein Régime 3.0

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
| `src/health.rs` | page Windows : état du PC, et « Tout régler » (Windows Update, pilotes en panne, fichiers temporaires) |
| `src/drivers.rs` | pilotes : lesquels mettre à jour, vérification avant et après, retour à l'ancien |
| `src/store.rs` | mises à jour des applis avec winget |
| `src/wear.rs` | usure du disque et de la batterie, en lecture seule |
| `src/history.rs` | parties enregistrées |
| `src/sound.rs` | sons courts fabriqués par l'appli, aucun fichier |
| `src/tray.rs` | icône près de l'horloge et son menu |
| `src/overlay.rs` | overlay : mesures dans un coin de l'écran, en jeu ou quand l'appli est réduite |
| `src/frame.rs` | Minecraft : F11 agrandit la fenêtre sans bordure, pour que l'overlay se voie |
| `src/flou.rs` | verre dépoli des fenêtres posées sur la page |
| `src/update.rs`, `outils/publier.py` | mises à jour depuis GitHub ; signature d'une nouvelle version |
| `src/remember.rs` | dernier écran d'accueil, montré dès l'ouverture (`ouverture.bin`) |
| `src/langue.rs` | français ou anglais |
| `src/win.rs` | appels Windows, sans décision : boost, verre, raccourci, écran |
| `src/ui.rs`, `src/charts.rs`, `src/theme.rs`, `src/images.rs` | fenêtre, graphiques, thèmes Classique et Transparent, couleurs |
| `examples/essai.rs` | essais en console |
| `outils/licences.py` | refait `LICENCES-TIERS.txt` quand `Cargo.lock` change |

## Règles à garder

1. Noter l'ancienne valeur **avant** de changer un réglage : `session.json` pour le boost, `allege.json` pour la page Windows.
2. Ne jamais ouvrir le processus d'un jeu qui a un anticheat, ni ajouter de fichier dans son dossier.
3. Ne fermer que les applis de la liste, ou ajoutées par l'utilisateur.
4. Ne jamais couper l'antivirus, le pare-feu ou les mises à jour de Windows. Rien n'est désinstallé. Un pilote ne vient que de Windows Update. Il est noté dans `pilotes.json` avant d'être remplacé, vérifié après, et remis s'il casse quelque chose. Jamais ceux de l'écran, du disque et de la carte mère s'ils marchent, ni un micrologiciel. Le registre n'est jamais « nettoyé ».
5. Internet sert à trois choses : demander à Windows Update et à winget ce qui n'est pas à jour (page Windows), télécharger l'image d'un jeu (Microsoft Store ou Steam), redemandée une fois par mois au plus, et chercher une nouvelle version sur GitHub. En HTTPS, sans rien envoyer d'autre que le nom d'un jeu ajouté à la main ou d'Epic (cherché sur Steam), jamais pendant une partie. Sans Internet, un décor aux couleurs du jeu remplace l'image.
   - Recherche par nom (`art::search`, `games::names`) : `steam_appid.txt` d'abord, puis le nom du programme, celui du fichier et celui du dossier du jeu. Jamais le dossier du dessus, qui peut être personnel. Seul un titre identique est accepté. Rien trouvé : on redemande dans 30 jours.
6. Un navigateur n'est arrêté sans question que si l'utilisateur l'a demandé.
7. Ne dire que ce qui est mesuré. Quand une cause n'est pas sûre, l'écrire. Le gain du boost est dit « à confirmer » tant qu'il n'est pas prouvé (`versus` dans `history.rs`).
8. Mise en page : onglets en haut au centre, une carte par sujet. Seuls les boutons réagissent à la souris, l'image du jeu ne bouge pas. Dans toutes les cartes, le titre et les boutons d'en-tête sont sur la même ligne de 32 points (`entete` dans `theme.rs`), à 10 points du haut. Les cartes sont à 12 points l'une de l'autre, 14 entre les jeux. Tout ce qui se clique ressort, avec la même matière (`relief` dans `theme.rs`) : lumière en haut, bord clair puis sombre, ombre dessous. Rien n'est en creux ; ce qui est grisé est plat. Un bouton posé sur l'image du jeu (`Genre::Fume`) est en ardoise claire, avec un liseré jusqu'en bas : noir, il disparaissait dans l'ombre.
9. Lisibilité : six tailles de texte (`theme.rs`), 13 points au minimum. Une icône seulement si elle dit plus que le texte (lecture, arrêt, ajout, alerte), jamais devant un titre. Un nombre n'apparaît qu'une fois par page.
10. Un seul bouton de couleur par page ou par fenêtre, celui de l'action principale, en verre teinté plus soutenu (`teinte_vive`). « Fermer » n'est pas une action principale : verre simple. Une explication va dans la bulle du réglage ; elle reste à l'écran seulement si on peut perdre quelque chose ou si le réglage est grisé.
11. Une page trop haute défile (barre visible, molette, Page suivante). Elle ne se tasse pas et ses textes ne rétrécissent pas pour tenir. Une longue liste (applis à fermer, applis au démarrage) défile dans sa propre carte (`defiler` dans `ui.rs`), pas la page.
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
- **Overlay** : une fenêtre ordinaire, posée au-dessus. Rien n'est ajouté au jeu. En jeu, la souris la traverse ; ailleurs, un clic rouvre l'appli. Elle se cache quand la grande fenêtre est ouverte. Coupée sur Valorant (`strictest`, et `barred` dès qu'un programme de ce jeu tourne), sauf si l'utilisateur l'autorise (`overlay_valorant`, éteint par défaut, avec l'avertissement sous l'interrupteur).
- **Barre du haut** : la fenêtre reste une vraie fenêtre Windows, seule sa barre de titre est retirée (`window_proc`). winit croit qu'elle est encore là : sa hauteur est retirée des tailles demandées. Le menu système (`WS_SYSMENU`) est retiré aussi : sinon Windows dessine ses trois boutons derrière notre barre, et on les voit à travers le verre.
- **Couleur choisie** : elle colore aussi le fond. « Selon le jeu » garde l'image.
- **Langue** : chaque texte s'écrit dans les deux langues, avec `mot` ou `dire!`. Les noms des listes fixes sont traduits au moment de les montrer (`fixe`). Les bilans des parties déjà jouées restent dans leur langue.

## Nouveautés de la 2.8, et leurs règles

- **Saccades** : une image d'au moins 50 ms, et 2,5 fois plus longue que les précédentes. Plusieurs à la suite en font une seule. La première minute passée devant le jeu ne compte pas, ni les cinq secondes après un retour d'une autre fenêtre. Les images arrivent avec jusqu'à une seconde de retard : c'est leur heure qui décide, pas celle où l'appli les reçoit. Le journal donne la durée des saccades (corrigé en 3.0). Un jeu bloqué à 75 images par seconde n'ira pas plus haut avec le boost : c'est là que son gain se voit.
- **Écart affiché** (`versus` dans `history.rs`) : les dix dernières longues parties de chaque mode. « à confirmer » tant qu'il n'y en a pas deux de chaque, ou que l'écart ne dépasse pas ce que le hasard donne d'une partie à l'autre (`proven`, loi de Student à 95 %).
- **Hors du jeu** : dès qu'une autre fenêtre passe devant, les images, les saccades et le bilan ne comptent plus. Beaucoup de jeux ralentissent exprès dans ce cas, ce qui faussait les moyennes.
- **Déroulé** : 120 tranches au plus, plus larges pour une longue partie. Gardé pour les 80 dernières parties.
- **Historique** : les 100 dernières parties. Au-delà, la plus ancienne s'efface et son temps s'ajoute à `temps.json`, pour que « Temps par jeu » reste juste. Un clic droit sur une ligne supprime la partie, temps compris ; « Annuler » la remet à sa place.

## Nouveautés de la 2.9, et leurs règles

- **Comparatif** : l'encadré « Images par seconde » garde ses deux barres, le verdict et un bouton « Comparer ». La fenêtre montre cinq mesures avec et sans boost. « Pas d'écart net » : trop petit pour se sentir. Pas de rouge tant que ce n'est pas prouvé.
- **Graphiques plats** : le relief essayé dans la 2.9 est retiré. Camemberts, barres, colonnes et courbes n'ont ni lumière ni ombre ; seul ce qui se clique est en relief.
- **Barre de défilement des pages** : à 6 points des encadrés, pas au bord de la fenêtre.
- **Élément choisi** (onglet, réglage, pastille) : verre teinté de la couleur vive avec un bord fin (`choix` et `teinte` dans `theme.rs`), à la place du blanc plein. Le dosage dépend du thème et de la clarté de la couleur, pour garder un contraste de 5 avec le texte. Seuls les interrupteurs allumés ont la couleur pleine.
- **Réglages de l'overlay** : un encadré à lui, sans aperçu : on le voit en jeu. Position : un petit écran, un quart par coin (`theme::coins`). Taille : une petite barre de verre qui se remplit (220 × 24), de 100 à 200 % par pas de 5 (`theme::glissiere`), choisie parmi cinq dessins le 29/12. Son nombre ne bouge jamais, et la prise s'efface en passant derrière. Il reste toujours une mesure. Dans l'overlay, des abréviations (FPS, RAM, CPU, GPU), expliquées par les pastilles des réglages. Au-delà de trois, il passe sur deux lignes, en colonnes (`overlay::per_line`).
- **Retirer un jeu** : clic droit sur un jeu, dans « Jeux » (`theme::menu`), ou touche Suppr. Un jeu ajouté à la main s'oublie ; un jeu trouvé tout seul est noté dans `hidden_games`, sinon il reviendrait. « Annuler » sur le moment, « Remettre les jeux retirés » ensuite. Ses programmes ne sont jamais proposés à la fermeture, et l'overlay reste coupé si Valorant s'ouvre, sauf autorisation.
- **Widgets** : retirés de la page Windows en 3.0. Windows protège ce réglage (UCPD) et refuse qu'une appli l'écrive. Ne pas y revenir : le 25/12, l'antivirus a fermé et retiré la 2.14.2 deux minutes après son ouverture, juste après deux essais refusés. « Tout remettre » rend encore ce qu'une ancienne version y a vraiment changé.
- **La famille du jeu** (`win::family`) : ce qu'un jeu a lancé lui-même n'est ni fermé, ni ralenti, ni vidé. `EpicWebHelper.exe` n'est plus rattaché à Epic : Valorant et 7DS Origin lancent le leur pour leurs pages web, et l'appli le fermait (corrigé en 2.15).
- **Diagnostic** : dans Historique, à côté de la liste des parties.
- **Mémoire trop petite** (`limits::strained`) : la mémoire est aussi en cause quand le jeu réserve plus de 90 % de celle du PC, ou quand les saccades suivent ses débordements (`trace::choked`). Les parties déjà notées sont rejugées à la lecture (`limits::revise`).
- **En pleine partie** : les programmes de fond ne sont resserrés que si la mémoire dépasse 94 %, toutes les deux minutes au plus, et seulement ceux qui ont regonflé.
- Pas de mesure du ping : refusée, gain trop faible.

## Nouveautés de la 3.0, et leurs règles

- **Fin du boost** : 4 s après la fermeture du jeu, 12 s dans ses trois premières minutes, car un jeu qui se met à jour se relance alors tout seul (`GRACE` et `GRACE_LATER` dans `engine.rs`).
- **Explications** : jamais au survol d'une ligne, mais dans « Infos », un bouton par encadré (`bouton_infos` et `explications` dans `ui.rs`), dans Réglages et sur la page Windows. Au survol d'une ligne de la page Windows, seulement la mémoire qu'elle prend.
- **Applis fermées** : elles restent fermées après la partie (`later` dans `engine.rs`), et « Rouvrir mes applis » les propose. Seules celles sans fenêtre, ou marquées `background`, reviennent, avec les options que Windows leur donne au démarrage (`tidy::quiet_start`), sinon `quiet`.
- **Un seul bouton, « Booster »** : l'appli n'ouvre plus les jeux. Pour certains elle n'ouvrait que leur lanceur, et elle essayait de relancer un jeu déjà ouvert.
- **Parties sans boost** (`Run::Quiet`, `spot_game`) : un jeu ouvert sans boost est suivi de lui-même, et compte à partir de 10 minutes. Rien n'est changé sur le PC. L'appli reste libre pendant ce temps (`shown_phase`), et montre ce jeu à l'accueil. Un boost demandé en route prend la place : le début sans boost compte seulement s'il a duré 10 minutes. Après un boost arrêté à la main, le reste de la partie ne compte pas.
- **Une commande n'est qu'à un endroit.** Accueil : le jeu, son gain, la mémoire, le processeur, la carte graphique ou le disque en direct (`charts::direct`), la température, les applis à fermer (et l'ajout d'une appli). Le bilan d'une partie est dans l'historique. Réglages : la page tient sur un écran.
- **Boost au détail** : les interrupteurs ne se montrent qu'en « Perso ». Restent toujours visibles ceux qui ne font partie d'aucun réglage tout prêt (deuxième écran, navigateurs d'office).
- **Portable** : son mode n'est rappelé que s'il est bridé ou sur batterie, sous la température.
- **Une partie** (`Fenetre::partie`) : la même fenêtre à sa fin et depuis l'historique, avec trois onglets, « Chiffres », « Courbes » et « Répartition ». Les camemberts ne sont que là. Toute la ligne d'une partie l'ouvre.
- **Marges** (`marge` dans `theme.rs`) : ce qui est posé dans une barre se place d'après la barre dessinée, en points d'écran entiers. Arrondis chacun de son côté, l'écart du haut et celui du bas pouvaient différer de deux points.

## Nouveautés de la 2.10, et leurs règles

- **Mises à jour** : 8 secondes après l'ouverture, puis toutes les 12 heures, jamais pendant un boost. L'appli lit `version.txt` dans la dernière Release, vérifie sa signature Ed25519, télécharge le programme, vérifie sa taille, son empreinte SHA-256 et son numéro, puis le pose à côté d'elle. Rien ne s'ouvre sans un clic sur « Mettre à jour ». Une version plus ancienne est ignorée, même signée.
- **Ancienne version** : rangée dans `Anciennes versions` à la première ouverture de la nouvelle, jamais supprimée. Si ce dossier existe déjà un cran plus haut ou dans un dossier voisin, avec d'autres versions dedans, il sert (`update::rangement`).
- **Clé de signature** : jamais dans le dépôt. Sans elle, une version publiée est refusée par l'appli.

- **Messages** : une réponse à un clic reste sous les onglets, sur toutes les pages, même quand on a défilé.

### Publier une version

1. Changer `version` dans `Cargo.toml` et envoyer le code sur `main` : GitHub fabrique et contrôle `PleinRegime-X.Y.exe` (`.github/workflows/construire.yml`, `outils/controler.sh`). Il se récupère dans l'onglet « Actions ».
2. Essayer ce fichier-là, et vérifier que l'antivirus l'accepte : un programme recompilé est un nouveau fichier.
3. `python3 outils/publier.py fiche plein-regime.key PleinRegime-X.Y.exe` : écrit `version.txt`. À faire en dernier : tout changement du programme, même une signature Windows, rend cette fiche fausse.
4. Créer la Release `vX.Y` sur GitHub avec ces deux fichiers, et la laisser comme dernière version (« latest »).

## Compiler sous Windows

Installer Rust, supprimer `.cargo/config.toml`, puis `cargo build --release`.
Ne pas activer l'option `demo` : elle affiche de fausses mesures et un faux bureau, pour les captures d'écran et la mesure du contraste des textes.

Réglages, historique, journal et images : `%APPDATA%\PleinRegime`.
Licence : GNU GPL, version 3 ou plus récente (`LICENSE`). Police Onest (licence OFL) et icônes Lucide (licence ISC), textes dans `assets` ; autres composants dans `LICENCES-TIERS.txt`.
