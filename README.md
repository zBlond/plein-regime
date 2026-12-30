# Plein Régime

[English](README.en.md)

Plein Régime prépare un PC Windows pour un jeu, mesure ce que ça change, puis remet tout comme avant.

![Page Historique de Plein Régime](docs/historique.png)

*Page Historique, avec des chiffres d'essai.*

## Ce qu'il fait

- **Boost** : ferme ou ralentit les applis de fond que tu as choisies, libère de la mémoire, met en pause les téléchargements de Windows et règle l'alimentation au maximum.
- **Mesure** : images par seconde, pires moments, saccades, mémoire et température, avec et sans boost. Un écart n'est affiché que s'il dépasse le hasard.
- **Overlay** : les mesures choisies dans un coin de l'écran, sans gêner la souris en jeu. Hors du jeu, un clic dessus rouvre l'appli.
- **Explication** : après chaque partie, l'appli dit ce qui l'a freinée et quoi changer.
- **Retour en arrière** : tout est remis à la fin de la partie, même après un plantage ou une extinction.

Jeux reconnus tout seuls : Wuthering Waves, The Seven Deadly Sins: Origin, Valorant, Roblox, Minecraft avec TLauncher et les jeux Steam. Seuls ceux qui sont installés s'affichent. Tu peux en ajouter d'autres.

## Installer

1. Télécharge `PleinRegime-X.Y.exe` dans la [dernière version](https://github.com/zBlond/plein-regime/releases/latest).
2. Range-le dans un dossier à lui, puis ouvre-le. Il n'y a pas d'installation.

Windows peut afficher « Windows a protégé votre ordinateur », parce que l'appli n'a pas de certificat payant : choisis « Informations complémentaires », puis « Exécuter quand même ». Il demande ensuite les droits d'administrateur, nécessaires pour régler l'alimentation et les services.

Il faut Windows 10 ou 11, en 64 bits.

## Désinstaller

1. Page Windows : clique sur « Tout remettre ».
2. Page Réglages : coupe « Garder les réglages après la partie », « Démarrer avec Windows » et « Raccourci sur le Bureau ».
3. Clic droit sur l'icône près de l'horloge, puis « Quitter ».
4. Supprime le programme et le dossier `%APPDATA%\PleinRegime` (réglages, historique et images).

## Ce qu'il change sur le PC

| Quand | Quoi | Comment c'est remis |
|---|---|---|
| Pendant une partie, selon les options allumées | alimentation, mode Jeu, carte graphique choisie pour le jeu, priorités, animations, notifications, deuxième écran, résolution de l'écran pour Roblox ; services WSearch, SysMain, DiagTrack, BITS et DoSvc en pause ; applis de fond autorisées fermées | tout seul, à la fin de la partie, sauf les applis : celles qui étaient près de l'horloge reviennent sans fenêtre, les autres se rouvrent avec « Rouvrir mes applis ». L'option « Garder les réglages après la partie », éteinte au départ, laisse le mode Jeu, la carte graphique et les effets de Windows en place |
| Pendant une partie de Minecraft, si l'overlay est allumé | F11 agrandit la fenêtre du jeu sans bordure, à la place de son plein écran, pour que l'overlay se voie | F11 de nouveau, ou tout seul à la fin ; l'option « Plein écran sans bordure (F11) » le coupe |
| Page Windows, seulement à ta demande | Copilot au démarrage, Edge en arrière-plan, recherche web du menu Démarrer, applis suggérées, statistiques envoyées à Microsoft, applis au démarrage | « Tout remettre » |
| Page Windows, « Tout régler », après confirmation | mises à jour de Windows, pilotes proposés par Microsoft (sauf carte graphique, disque et carte mère), applis cochées (avec winget, l'outil de Microsoft), fichiers temporaires de plus d'une semaine | chaque pilote est vérifié, et l'ancien revient tout seul si un appareil, Internet, le son ou un écran ne marche plus ; bouton « Revenir en arrière » pendant un mois ; point de restauration, si la protection de Windows est active ; les fichiers supprimés ne reviennent pas |
| Page Réglages | raccourci du Bureau, tâche planifiée de « Démarrer avec Windows » | les mêmes interrupteurs |

## Mises à jour

À l'ouverture, jamais pendant une partie, l'appli regarde ici s'il existe une version plus récente. Elle la télécharge, vérifie sa signature, puis affiche « Mettre à jour ». L'ancienne version est rangée dans `Anciennes versions`. Rien ne s'installe sans ton clic.

## Ce qu'il ne fait pas

- Il ne coupe jamais l'antivirus, le pare-feu ou les mises à jour de Windows.
- Il ne touche ni au BIOS, ni au pilote de la carte graphique ou du disque, et ne « nettoie » pas le registre.
- Il ne lit pas et ne modifie pas les jeux protégés par un anticheat, et n'ajoute rien dans leur dossier. Son overlay est coupé sur Valorant : tu peux l'y autoriser, à tes risques, dans les réglages.
- Il n'envoie aucune donnée sur toi ou tes parties. Il utilise Internet pour télécharger l'image d'un jeu (Microsoft Store ou Steam) et ses propres mises à jour (GitHub). La page Windows demande à Windows Update et à winget ce qui n'est pas à jour. Pour un jeu d'Epic ou ajouté à la main, son nom est cherché sur Steam.

## Vie privée

L'appli n'a ni compte, ni publicité, ni statistiques d'utilisation. Tes réglages, tes parties et le journal restent dans `%APPDATA%\PleinRegime`, sur ton PC.

Elle contacte seulement ces sites, jamais pendant une partie :

| Site | Pourquoi | Ce qui est envoyé |
|---|---|---|
| Microsoft Store et Steam | télécharger l'image d'un jeu, une fois par mois au plus | le numéro du jeu, ou son nom s'il vient d'Epic ou a été ajouté à la main |
| GitHub | chercher et télécharger une nouvelle version | rien de plus que la demande |
| Windows Update et winget (Microsoft) | page Windows : chercher et installer les mises à jour | la demande faite par Windows lui-même. winget télécharge chaque appli chez son éditeur |

Comme tout site, ils voient ton adresse IP. Leurs règles : [Microsoft](https://privacy.microsoft.com/fr-fr/privacystatement), [Steam](https://store.steampowered.com/privacy_agreement/), [GitHub](https://docs.github.com/fr/site-policy/privacy-policies/github-general-privacy-statement).

## Code signing policy

Le programme n'a pas encore de signature reconnue par Windows. Les règles, pour quand il en aura une :

- Seuls les programmes de ce dépôt sont signés. GitHub les fabrique à partir du code visible ici, avec [construire.yml](.github/workflows/construire.yml).
- Chaque version est approuvée à la main avant d'être signée.
- Auteur, relecteur et approbateur : [zBlond](https://github.com/zBlond).

Les mises à jour ont déjà leur propre signature : l'appli refuse un fichier qui ne vient pas de l'auteur.

## Pour les développeurs

Le code est en Rust, avec egui. [LISEZMOI.md](LISEZMOI.md) décrit les fichiers, les règles du projet et la compilation.

## Licence

Plein Régime est un logiciel libre, sous [licence GNU GPL](LICENSE), version 3 ou plus récente. Tu peux l'utiliser, le modifier et le partager, à condition de garder la même licence et de publier ton code. Il est fourni sans garantie.

© 2026 zBlond. Les composants d'autres auteurs gardent leur licence : [LICENCES-TIERS.txt](LICENCES-TIERS.txt), et `assets` pour la police Onest et les icônes Lucide.
