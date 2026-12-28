# Plein Régime

Plein Régime prépare un PC Windows pour un jeu, mesure ce que ça change, puis remet tout comme avant.

![Page Historique de Plein Régime](docs/historique.png)

*Page Historique, avec des chiffres d'essai.*

## Ce qu'il fait

- **Boost** : ferme ou ralentit les applis de fond que tu as choisies, libère de la mémoire, met en pause les téléchargements de Windows et règle l'alimentation au maximum.
- **Mesure** : images par seconde, pires moments, saccades, mémoire et température, avec et sans boost. Un écart n'est affiché que s'il dépasse le hasard.
- **Overlay** : les mesures choisies dans un coin de l'écran, sans gêner la souris en jeu. Hors du jeu, un clic dessus rouvre l'appli.
- **Explication** : après chaque partie, l'appli dit ce qui l'a freinée et quoi changer.
- **Retour en arrière** : tout est remis à la fin de la partie, même après un plantage ou une extinction.

Jeux reconnus tout seuls : Wuthering Waves, The Seven Deadly Sins: Origin, Valorant, Roblox, Minecraft avec TLauncher et les jeux Steam. Tu peux en ajouter d'autres.

## Installer

1. Télécharge `PleinRegime-X.Y.exe` dans la [dernière version](https://github.com/zBlond/plein-regime/releases/latest).
2. Range-le dans un dossier à lui, puis ouvre-le. Il n'y a pas d'installation.

Windows peut afficher « Windows a protégé votre ordinateur », parce que l'appli n'a pas de certificat payant : choisis « Informations complémentaires », puis « Exécuter quand même ». Il demande ensuite les droits d'administrateur, nécessaires pour régler l'alimentation et les services.

Il faut Windows 10 ou 11, en 64 bits.

## Mises à jour

À l'ouverture, jamais pendant une partie, l'appli regarde ici s'il existe une version plus récente. Elle la télécharge, vérifie sa signature, puis affiche « Mettre à jour ». L'ancienne version est rangée dans `Anciennes versions`. Le réglage « Mises à jour automatiques » coupe tout ça.

## Ce qu'il ne fait pas

- Il ne touche ni à l'antivirus, ni au pare-feu, ni aux mises à jour de Windows.
- Il ne lit pas et ne modifie pas les jeux protégés par un anticheat, et n'ajoute rien dans leur dossier. Son overlay est coupé sur Valorant : tu peux l'y autoriser, à tes risques, dans les réglages.
- Il n'envoie aucune donnée sur toi ou tes parties. Il utilise Internet pour télécharger l'image d'un jeu (Microsoft Store ou Steam) et ses propres mises à jour (GitHub). Pour un jeu d'Epic ou ajouté à la main, son nom est cherché sur Steam.

## Pour les développeurs

Le code est en Rust, avec egui. [LISEZMOI.md](LISEZMOI.md) décrit les fichiers, les règles du projet et la compilation.

Le code est visible, mais sans licence libre : demande avant de le réutiliser. La police Onest et les icônes Lucide gardent leur propre licence, dans `assets`.
