#!/usr/bin/env python3
"""Rassemble les licences des composants présents dans l'appli, dans LICENCES-TIERS.txt.

    python3 outils/licences.py          à refaire quand Cargo.lock change

Les composants qui servent seulement à compiler n'y sont pas. Quand plusieurs licences sont
au choix, tous les textes livrés par l'auteur sont gardés.
"""
import json
import os
import subprocess
import urllib.request

CIBLE = "x86_64-pc-windows-gnu"
NOMS = ("license", "licence", "copying", "notice", "unlicense", "copyright")
# Ces composants ne livrent pas leur texte : il est lu dans leur dépôt.
AILLEURS = {
    "egui": "emilk/egui/0.31.1/LICENSE-MIT",
    "epaint": "emilk/egui/0.31.1/LICENSE-MIT",
    "egui-winit": "emilk/egui/0.31.1/LICENSE-MIT",
    "eframe": "emilk/egui/0.31.1/LICENSE-MIT",
    "ecolor": "emilk/egui/0.31.1/LICENSE-MIT",
    "emath": "emilk/egui/0.31.1/LICENSE-MIT",
    "egui_glow": "emilk/egui/0.31.1/LICENSE-MIT",
    "profiling": "aclysma/profiling/master/LICENSE-MIT",
    "clipboard-win": "DoumanAsh/clipboard-win/master/LICENSE",
    "winapi-x86_64-pc-windows-gnu": "retep998/winapi-rs/0.3/LICENSE-MIT",
}


def composants():
    brut = subprocess.check_output(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", CIBLE])
    meta = json.loads(brut)
    paquets = {p["id"]: p for p in meta["packages"]}
    liens = {n["id"]: n["deps"] for n in meta["resolve"]["nodes"]}
    racine = meta["resolve"]["root"]
    vus, reste = set(), [racine]
    while reste:
        ici = reste.pop()
        if ici in vus:
            continue
        vus.add(ici)
        reste += [d["pkg"] for d in liens[ici] if any(k["kind"] is None for k in d["dep_kinds"])]
    return sorted((paquets[i] for i in vus if i != racine), key=lambda p: (p["name"], p["version"]))


def textes(p):
    dossier = os.path.dirname(p["manifest_path"])
    fichiers = sorted(f for f in os.listdir(dossier) if f.lower().startswith(NOMS) and os.path.isfile(os.path.join(dossier, f)))
    if fichiers:
        return [open(os.path.join(dossier, f), encoding="utf-8", errors="replace").read() for f in fichiers]
    with urllib.request.urlopen("https://raw.githubusercontent.com/" + AILLEURS[p["name"]], timeout=30) as r:
        return [r.read().decode()]


def main():
    groupes, liste = {}, []
    for p in composants():
        liste.append(f"{p['name']} {p['version']} : {p['license']}")
        for t in textes(p):
            propre = "\n".join(l.rstrip() for l in t.replace("\r", "").strip().split("\n"))
            groupes.setdefault(propre, []).append(f"{p['name']} {p['version']}")
    for nom, fichier in (("Police Onest", "Onest-LICENCE.txt"), ("Icônes Lucide", "Lucide-LICENCE.txt")):
        liste.append(f"{nom} : assets/{fichier}")
    trait = "=" * 78
    with open("LICENCES-TIERS.txt", "w", encoding="utf-8", newline="\n") as f:
        f.write("Composants présents dans Plein Régime, avec leurs licences.\n")
        f.write("Third-party components included in Plein Régime, with their licenses.\n\n")
        f.write("\n".join(liste) + "\n")
        for texte, noms in groupes.items():
            f.write(f"\n{trait}\n{', '.join(sorted(set(noms)))}\n{trait}\n\n{texte}\n")
    print(len(liste), "composants,", len(groupes), "textes")


main()
