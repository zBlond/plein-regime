#!/usr/bin/env python3
"""Prépare les fichiers d'une Release GitHub : l'appli et sa fiche signée.

    python3 outils/publier.py cle chemin/de/la/cle          crée la clé de signature
    python3 outils/publier.py fiche chemin/de/la/cle X.exe  écrit version.txt à côté de X.exe

La clé ne va jamais dans le dépôt : sans elle, personne ne peut publier une version que
l'appli accepte. Perdue, il faudra installer une nouvelle version à la main.
"""
import hashlib
import json
import os
import re
import sys

from cryptography.hazmat.primitives import serialization as s
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey


def lire(chemin):
    with open(chemin) as f:
        return Ed25519PrivateKey.from_private_bytes(bytes.fromhex(f.read().strip()))


def publique(cle):
    return cle.public_key().public_bytes(s.Encoding.Raw, s.PublicFormat.Raw).hex()


def main():
    quoi, chemin = sys.argv[1], sys.argv[2]
    if quoi == "cle":
        cle = Ed25519PrivateKey.generate()
        brut = cle.private_bytes(s.Encoding.Raw, s.PrivateFormat.Raw, s.NoEncryption())
        with os.fdopen(os.open(chemin, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as f:
            f.write(brut.hex() + "\n")
        print("clé publique :", publique(cle))
        return
    exe = sys.argv[3]
    nom = re.fullmatch(r"PleinRegime-(\d+\.\d+(?:\.\d+)?)\.exe", os.path.basename(exe))
    if not nom:
        sys.exit("Le fichier doit s'appeler PleinRegime-X.Y.exe ou PleinRegime-X.Y.Z.exe")
    with open(exe, "rb") as f:
        octets = f.read()
    fiche = json.dumps({"app": "plein-regime", "version": nom[1], "size": len(octets), "sha256": hashlib.sha256(octets).hexdigest()})
    cle = lire(chemin)
    sortie = os.path.join(os.path.dirname(exe) or ".", "version.txt")
    with open(sortie, "w", newline="\n") as f:
        f.write(cle.sign(fiche.encode()).hex() + "\n" + fiche)
    print(sortie, fiche, "clé publique :", publique(cle))


main()
