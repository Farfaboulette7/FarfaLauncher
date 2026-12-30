#!/usr/bin/env python3
"""Lance la version de test : launcher de `src-tauri/target-test` + faux serveur local.

Tout est à part (identifiant `fr.farfaboulette.farfalauncher.test`) : réglages, captures, cache et
serveur. Le vrai RomM et le vrai FarfaRomManager ne sont jamais contactés. Les jeux installés sur
ce PC sont repris (lecture de `installed.json` du vrai launcher) pour essayer les captures dedans :
y jouer change leur sauvegarde sur le disque, comme une vraie partie ; elle ne part pas pendant l'essai,
mais le vrai launcher l'enverra à la partie suivante.
"""

import hashlib
import json
import os
import shutil
import socket
import subprocess
import sys
import time
import zlib
from pathlib import Path
from urllib.parse import urlsplit

VRAI = "fr.farfaboulette.farfalauncher"
TEST = VRAI + ".test"
PORT = 8791
SERVEUR = f"http://127.0.0.1:{PORT}"
ICI = Path(__file__).resolve().parent
PROGRAMME = ICI.parents[1] / "src-tauri" / "target-test" / "debug" / ("farfalauncher.exe" if os.name == "nt" else "farfalauncher")
# Linux : l'AppImage dépliée (facultative), pour essayer avec les modules son et vidéo des joueurs, pas ceux du système.
APPIMAGE = PROGRAMME.parents[1] / "appimage"
CONFIG = Path(os.environ["APPDATA"]) if os.name == "nt" else Path(os.environ.get("XDG_CONFIG_HOME") or Path.home() / ".config")
CACHE = Path(os.environ["LOCALAPPDATA"]) if os.name == "nt" else Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")


def lire(chemin, defaut):
    try:
        return json.loads(chemin.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return defaut


def jeu(rom_id, nom, dossier, console="win"):
    """Un jeu tel que RomM le décrit. `console` : slug RomM."""
    fs, plateforme = ("ordinateur", "Ordinateur") if console == "win" else (console, console.upper())
    return {"id": rom_id, "platform_id": 1 if console == "win" else 2 + zlib.crc32(console.encode()), "platform_slug": console, "platform_fs_slug": fs, "platform_name": plateforme,
            "name": nom, "fs_name": dossier, "full_path": f"roms/{fs}/{dossier}", "summary": "Jeu de la version de test.",
            "created_at": "2026-11-01T00:00:00Z", "updated_at": "2026-11-01T00:00:00Z", "files": []}


def preparer(config):
    """Réglages, jeton factice et liste des jeux de la version de test."""
    config.mkdir(parents=True, exist_ok=True)
    vrai = CONFIG / VRAI
    installes, liste = [], []
    for entree in lire(vrai / "installed.json", {}).get("games", []):
        dossier = Path(entree["gameDir"])
        page = dossier / ".farfalauncher" / "pages" / f"{entree['romId']}.json"
        fiche = lire(page if entree.get("page") else dossier / "farfalauncher.json", {})
        installes.append(entree)
        # Identifiant négatif : un émulateur partagé, pas un jeu.
        if entree["romId"] > 0 and fiche.get("name"):
            # Jeu d'émulateur : sa ROM est dans Roms/<console>/<jeu>.
            rom = (fiche.get("shared") or {}).get("romDir")
            liste.append(jeu(entree["romId"], fiche["name"], Path(entree["gameDir"]).name, Path(rom).parent.name if rom else "win"))
    # Jeux installés sur le Steam Deck, relevés par deck.py.
    connus = {j["id"] for j in liste}
    liste += [jeu(i, nom, dossier) for i, nom, dossier in lire(config / "jeux-deck.json", []) if i not in connus]
    liste += [jeu(900001 + i, f"Jeu factice {i + 1}", f"jeu-factice-{i + 1}") for i in range(3)]
    donnees = config / "serveur"
    donnees.mkdir(exist_ok=True)
    (donnees / "jeux.json").write_text(json.dumps(liste, ensure_ascii=False), encoding="utf-8")
    (config / "installed.json").write_text(json.dumps({"games": installes}), encoding="utf-8")
    reglages = {"fullscreen": False, **lire(config / "settings.json", {}), "server_url": SERVEUR, "assets_url": SERVEUR, "manager_url": SERVEUR}
    (config / "settings.json").write_text(json.dumps(reglages), encoding="utf-8")
    (config / "token.json").write_text(json.dumps({SERVEUR: "rmm_test"}), encoding="utf-8")
    if (vrai / "catalog.json").exists():
        shutil.copy(vrai / "catalog.json", config / "catalog.json")
    # Outils (Proton…) et préfixes des jeux déjà installés : les mêmes, pour ne rien retélécharger.
    for nom in ("tools", "prefixes"):
        if (vrai / nom).exists() and not (config / nom).exists() and os.name != "nt":
            (config / nom).symlink_to(vrai / nom)
    return donnees


def sons(vrai, donnees):
    """Musiques et bruitages déjà téléchargés par le vrai launcher : le faux serveur les ressert, sans contacter le vrai."""
    dossier, cache = donnees / "sons", CACHE / VRAI / "cache"
    dossier.mkdir(exist_ok=True)
    reglages = lire(vrai / "settings.json", {})
    hote = urlsplit(reglages.get("server_url") or "").netloc
    # Nom en cache : SHA-1 de l'adresse complète (`cache.rs`). Adresse déduite : l'un de ces deux domaines (`assets.rs`).
    bases = [(reglages.get("assets_url") or "").rstrip("/"), f"https://assets.{hote}", f"https://assets.{hote.partition('.')[2]}"]

    def copier(chemin, sous_dossier):
        nom = Path(chemin).name
        for base in bases:
            source = cache / sous_dossier / (hashlib.sha1(f"{base}/{chemin}".encode()).hexdigest() + Path(nom).suffix)
            if source.exists():
                shutil.copy(source, dossier / nom)
                return True
        return False

    for nom in ("OpeningMenu", "Click", "deplacementFocus", "deplacementOption", "DownloadEnd", "LancementGame", "retourSelection", "Error"):
        copier(f"sfx/{nom}.wav", "sounds")
    morceaux = lire(cache / "music" / "assets.json", {}).get("music", [])
    gardes = [m for m in morceaux if all([copier(m[v]["file"], "music") for v in ("normal", "8bit")])]
    (dossier / "assets.json").write_text(json.dumps({"music": gardes}, ensure_ascii=False), encoding="utf-8")


def jeton_windows(poser):
    """Jeton factice dans le coffre de Windows, où le launcher le lit ; retiré à la fermeture."""
    if os.name == "nt":
        cible = f"{SERVEUR}.FarfaLauncher"
        action = [f"/generic:{cible}", f"/user:{SERVEUR}", "/pass:rmm_test"] if poser else [f"/delete:{cible}"]
        subprocess.run(["cmdkey", *action], stdout=subprocess.DEVNULL, check=False)


def main():
    if not PROGRAMME.exists():
        sys.exit(f"Version de test absente : {PROGRAMME}")
    donnees = preparer(CONFIG / TEST)
    sons(CONFIG / VRAI, donnees)
    jeton_windows(True)
    with open(donnees / "serveur.log", "w", encoding="utf-8") as journal:
        serveur = subprocess.Popen([sys.executable, str(ICI / "serveur.py"), str(donnees), str(PORT)], stdout=journal, stderr=journal)
        try:
            for _ in range(50):
                with socket.socket() as s:
                    if s.connect_ex(("127.0.0.1", PORT)) == 0:
                        break
                time.sleep(0.1)
            programme = PROGRAMME
            if (APPIMAGE / "AppRun").exists():
                shutil.copy2(PROGRAMME, APPIMAGE / "usr" / "bin" / PROGRAMME.name)
                programme = APPIMAGE / "AppRun"
            subprocess.run([str(programme), *sys.argv[1:]], check=False)
        finally:
            serveur.terminate()
            jeton_windows(False)


if __name__ == "__main__":
    main()
