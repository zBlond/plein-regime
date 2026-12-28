#!/usr/bin/env bash
# Nomme le programme compilé PleinRegime-X.Y.exe, puis vérifie qu'il peut être livré.
#
#     bash outils/controler.sh        après cargo build --release
set -euo pipefail

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
nom="PleinRegime-${version%.0}.exe"
mkdir -p sortie
cp target/x86_64-pc-windows-gnu/release/PleinRegime.exe "sortie/$nom"

# L'option « demo » affiche de fausses mesures : elle ne doit jamais être livrée.
if strings -a "sortie/$nom" | grep -qE 'PR_FOND|PR_DEPOT|PR_NUMERO|PR_SERVEUR|PR_ESSAI'; then
  echo "Le programme contient l'option demo." >&2
  exit 1
fi
# Le numéro écrit dans les propriétés du fichier doit être celui du code.
if ! strings -a -e l "sortie/$nom" | grep -qxF "$version"; then
  echo "Les propriétés du fichier n'indiquent pas la version $version." >&2
  exit 1
fi

sha256sum "sortie/$nom"
if [ -n "${GITHUB_OUTPUT:-}" ]; then
  echo "fichier=sortie/$nom" >> "$GITHUB_OUTPUT"
fi
