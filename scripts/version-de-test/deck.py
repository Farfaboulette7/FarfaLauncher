#!/usr/bin/env python3
"""Version de test sur le Steam Deck, avec le faux serveur de ce PC.

    python3 deck.py              met NieRDeck en version de test, puis ouvre celle de ce PC
    python3 deck.py --remettre   remet le vrai NieRDeck (fait tout seul à la fermeture)

Le Deck joint le faux serveur par un tunnel SSH (`ssh deck`) : rien n'est ouvert sur le réseau, et
le vrai serveur n'est jamais contacté. Le moteur de test a ses propres réglages (`~/farfa-test`
sur le Deck). Pendant l'essai, aucun jeu de FaRFa project ne se lance sur le Deck : la sauvegarde
d'une partie d'essai finirait sur le vrai serveur. Les captures STEAM + R1 s'essaient donc avec la
vraie version. Sur le Deck on est toujours Amarante ; sur ce PC on peut passer administrateur.
"""

import fcntl
import json
import os
import re
import shlex
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

import construire
import lancer

DECK = "deck"
NIERDECK = construire.RACINE.parent / "NieRDeck"
MOTEUR = construire.RUST / "target-test" / "debug" / "farfalauncherdeck"
SSH = ["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=5", "-o", "LogLevel=ERROR", "-o", "ServerAliveInterval=5", "-o", "ServerAliveCountMax=2"]
CEF = 18080  # port local vers l'interface de Steam (8080 sur le Deck, lui-même)

# Exécuté sur le Deck. `avant/` garde les vrais fichiers : jamais écrasé tant qu'il existe.
SUR_LE_DECK = r'''
import json, os, shutil, subprocess, sys
from pathlib import Path
M, T, A = Path.home(), Path.home() / "farfa-test", Path.home() / "farfa-test/avant"
PLUGIN = M / "homebrew/plugins/NieRDeck"
MOTEUR = M / "homebrew/data/NieRDeck/bin/FarfaLauncherDeck-linux-x86_64"
VRAI = M / ".config/farfalauncherdeck"
FICHIERS = ["dist/index.js", "catalogue.py", "main.py", "package.json"]
def copier(de, vers):
    vers.write_bytes(de.read_bytes())   # le dossier du plugin est à root : on réécrit le fichier
def poser(de):
    provisoire = MOTEUR.with_name("moteur.tmp")
    shutil.copy2(de, provisoire); provisoire.chmod(0o755); os.replace(provisoire, MOTEUR)
if sys.argv[1] == "remettre":
    if A.exists():
        for f in FICHIERS:
            copier(A / Path(f).name, PLUGIN / f)
        poser(A / "moteur")
        # Renommé d'abord : une coupure pendant l'effacement ne laisse pas une copie incomplète.
        shutil.rmtree(T / "avant.fini", ignore_errors=True)
        A.rename(T / "avant.fini")
        print("remis")
    shutil.rmtree(T / "avant.fini", ignore_errors=True)
    sys.exit()
if subprocess.run(["pgrep", "-f", "reaper SteamLaunch"], stdout=subprocess.DEVNULL).returncode == 0:
    sys.exit("Un jeu tourne sur le Deck : fermez-le, puis relancez.")
file = M / "homebrew/settings/NieRDeck/file-installations.json"
attente = json.loads(file.read_text()) if file.exists() else []
if any(not q.get("paused") for q in attente) or subprocess.run(["pgrep", "-f", MOTEUR.name + " installer"], stdout=subprocess.DEVNULL).returncode == 0:
    sys.exit("Un jeu s'installe sur le Deck : attendez la fin, ou mettez-le en pause.")
if not A.exists():
    B = T / "avant.tmp"
    shutil.rmtree(B, ignore_errors=True); B.mkdir(parents=True)
    for f in FICHIERS:
        shutil.copy2(PLUGIN / f, B / Path(f).name)
    shutil.copy2(MOTEUR, B / "moteur")
    B.rename(A)
C = T / "config"
C.mkdir(exist_ok=True)
for nom in ("installed.json", "catalog.json", "recomps.json"):
    if (VRAI / nom).exists():
        shutil.copy2(VRAI / nom, C / nom)
S = sys.argv[2]
(C / "settings.json").write_text(json.dumps({"server_url": S, "assets_url": S, "manager_url": S}))
(C / "token").write_text("rmm_deck"); (C / "token").chmod(0o600)
(T / "lanceur").write_text(sys.argv[3])
(T / "moteur").chmod(0o755)
poser(T / "lanceur")
for f in FICHIERS:
    copier(T / "plugin" / Path(f).name, PLUGIN / f)
jeux = []
for e in json.loads((C / "installed.json").read_text()).get("games", []):
    d = Path(e["gameDir"])
    page = d / ".farfalauncher/pages" / f"{e['romId']}.json" if e.get("page") else d / "farfalauncher.json"
    try:
        nom = json.loads(page.read_text())["name"]
    except (OSError, ValueError, KeyError):
        nom = d.name
    if e["romId"] > 0:
        jeux.append([e["romId"], nom, d.name])
print(json.dumps(jeux))
'''

# Prend la place du moteur sur le Deck. Seules passent les commandes qui ne touchent ni aux vrais
# jeux, ni à leurs sauvegardes (`langue` avec un troisième mot change la langue du jeu).
LANCEUR = '''#!/bin/bash
case "$1${3:+ +}" in
  version|info|consoles|jeux*|recherche*|installes*|jeu|image*|avatar|fiche*|succes|noms*|langue|livret*|\
  captures|captures-importer*|capture-supprimer|trophees|trophee-*|\
  avis|avis-publier*|avis-supprimer*|favoris|favori*|amis|stats|classement|stats-masquees|hors-ligne|presence*|\
  historique|modes|executables*|commandes|commandes-regler|commandes-portee*|resultat|signalements|mes-demandes|mes-rapports|support|rapport-fichiers|compte-ra) ;;
  *) echo '{"type":"error","code":"test","message":"Bloqué dans la version de test."}'; exit 1;;
esac
export FARFALAUNCHERDECK_CONFIG="$HOME/farfa-test/config"
exec -a "$0" "$HOME/farfa-test/moteur" "$@"
'''

# Ajouté à la fin de catalogue.py : une mise à jour remettrait le vrai moteur en plein essai ; la table
# des raccourcis Steam et la file des téléchargements sont celles des vrais jeux.
CATALOGUE = '''

async def _bloque(self):
    return {"error": "test", "message": "Bloqué dans la version de test."}


Catalogue.update_cli = Catalogue.update_cli_if_newer = _bloque
Catalogue.set_shortcut = lambda self, rom_id, appid: self.shortcuts()
Catalogue._save_queue = lambda self: None
'''

RECHARGER = """
const pages = await (await fetch("http://127.0.0.1:%d/json")).json();
const page = pages.find((p) => p.title === "SharedJSContext");
const ws = new WebSocket(page.webSocketDebuggerUrl.replace(/\\/\\/[^/]+/, "//127.0.0.1:%d"));
await new Promise((ok, non) => { ws.onopen = ok; ws.onerror = non; });
const expression = `(async () => {
  await DeckyBackend.call("loader/reload_plugin", "NieRDeck");
  await new Promise((r) => setTimeout(r, 4000));
  DFL.Navigation.Navigate("/library");
  await new Promise((r) => setTimeout(r, 1000));
  DFL.Navigation.Navigate("/nierdeck");
})()`;
const fini = new Promise((ok) => (ws.onmessage = (m) => ok(JSON.parse(m.data))));
ws.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params: { expression, awaitPromise: true } }));
const r = await fini;
ws.close();
if (r.error || r.result.exceptionDetails) { console.error(JSON.stringify(r)); process.exit(1); }
""" % (CEF, CEF)


def sur_le_deck(*args):
    r = subprocess.run([*SSH, DECK, shlex.join(["python3", "-", *args])], input=SUR_LE_DECK, text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=False)
    if r.returncode:
        raise RuntimeError(r.stderr.strip().splitlines()[-1] if r.stderr.strip() else "le Deck ne répond pas")
    return r.stdout


def recharger():
    """Fait relire NieRDeck à Decky, sans redémarrer le Deck."""
    chemins = os.pathsep.join([*(str(p) for p in construire.OUTILS), os.environ["PATH"]])
    tunnel = subprocess.Popen([*SSH, "-N", "-o", "ExitOnForwardFailure=yes", "-L", f"127.0.0.1:{CEF}:127.0.0.1:8080", DECK])
    try:
        time.sleep(2)
        subprocess.run([shutil.which("node", path=chemins), "--input-type=module", "-e", RECHARGER], check=True, timeout=40)
    finally:
        tunnel.terminate()
        tunnel.wait()


def installer():
    """Envoie le plugin et le moteur de test, puis les met en place. Renvoie les jeux du Deck."""
    with tempfile.TemporaryDirectory() as d:
        d = Path(d)
        (d / "plugin").mkdir()
        interface = (NIERDECK / "dist/index.js").read_text(encoding="utf-8")
        # Onglet marqué « TEST », et numéro toujours nouveau (sinon Steam garde l'ancienne interface).
        interface, marques = re.subn(r'(tabSocial: ")', r"\1TEST : ", interface)
        # Les raccourcis Steam des vrais jeux ne sont ni créés, ni changés, ni supprimés.
        interface, raccourcis = re.subn(r"SteamClient\.Apps\.(AddShortcut|RemoveShortcut|SetShortcut\w+|SetCustomArtworkForApp)\(", "((...x) => 0)(", interface)
        assert marques and raccourcis >= 6, "interface de NieRDeck changée : deck.py à adapter"
        (d / "plugin/index.js").write_text(interface, encoding="utf-8")
        for f in ("catalogue.py", "main.py"):
            shutil.copy(NIERDECK / f, d / "plugin")
        with open(d / "plugin/catalogue.py", "a", encoding="utf-8") as f:
            f.write(CATALOGUE)
        paquet = json.loads((NIERDECK / "package.json").read_text(encoding="utf-8"))
        paquet["version"] = f"1.5.0-test{int(time.time())}"
        (d / "plugin/package.json").write_text(json.dumps(paquet, indent=2), encoding="utf-8")
        subprocess.run(["strip", "-o", str(d / "moteur"), str(MOTEUR)], check=True)
        subprocess.run([*SSH, DECK, "mkdir -p farfa-test"], check=True)
        subprocess.run(["rsync", "-a", "-e", " ".join(SSH), f"{d}/", f"{DECK}:farfa-test/"], check=True)
    return json.loads(sur_le_deck("installer", lancer.SERVEUR, LANCEUR))


def tunnel(arret):
    """Le faux serveur de ce PC, vu du Deck ; refait après une veille du Deck."""
    port = f"127.0.0.1:{lancer.PORT}:127.0.0.1:{lancer.PORT}"
    while not arret.is_set():
        p = subprocess.Popen([*SSH, "-N", "-o", "ExitOnForwardFailure=yes", "-R", port, DECK])
        while p.poll() is None and not arret.wait(1):
            pass
        p.terminate()
        p.wait()
        arret.wait(3)


def ouvrir():
    """Recharge NieRDeck une fois le faux serveur démarré : sinon il se croit déconnecté et cache son onglet."""
    try:
        for _ in range(100):
            with socket.socket() as s:
                if s.connect_ex(("127.0.0.1", lancer.PORT)) == 0:
                    break
            time.sleep(0.1)
        recharger()
        dire("Prêt. Fermez le launcher de test de ce PC pour remettre le vrai NieRDeck.")
    except (OSError, subprocess.SubprocessError) as e:
        dire(f"NieRDeck n'a pas pu être rechargé ({e}) : fermez le launcher de test, puis relancez.")


def dire(texte):
    try:
        print(texte, flush=True)
    except OSError:
        pass  # terminal fermé : le Deck doit quand même être remis


def remettre(a_recharger=False):
    """Remet les vrais fichiers, puis recharge NieRDeck, en insistant jusqu'à ce que les deux soient faits."""
    while True:
        try:
            # Rien n'avait été changé (un jeu tournait) : ne pas recharger NieRDeck pour rien.
            a_recharger = bool(sur_le_deck("remettre")) or a_recharger
            if a_recharger:
                recharger()
            return dire("Le vrai NieRDeck est en place sur le Deck.")
        except (RuntimeError, OSError, subprocess.SubprocessError) as e:
            a_recharger = True  # les fichiers ont pu être remis juste avant la coupure
            dire(f"Deck pas encore remis ({e}). Réveillez-le : nouvel essai dans 10 s.")
            time.sleep(10)


def main():
    config = lancer.CONFIG / lancer.TEST
    config.mkdir(parents=True, exist_ok=True)
    verrou = open(config / "deck.lock", "w", encoding="utf-8")
    try:
        fcntl.flock(verrou, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        sys.exit("La version de test du Deck est déjà ouverte : fermez d'abord son launcher.")
    # Terminal fermé : on continue (le launcher de test reste ouvert), puis le Deck est remis.
    signal.signal(signal.SIGHUP, signal.SIG_IGN)
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    if "--remettre" in sys.argv:
        return remettre(a_recharger=True)
    if subprocess.run([*SSH, DECK, "test -s .config/farfalauncherdeck/installed.json"], check=False).returncode:
        sys.exit("Le Deck ne répond pas, ou aucun jeu de FaRFa project n'y est installé.")
    dire("Installation de la version de test sur le Deck…")
    arret = threading.Event()
    try:
        jeux = installer()
        (config / "jeux-deck.json").write_text(json.dumps(jeux, ensure_ascii=False), encoding="utf-8")
        threading.Thread(target=tunnel, args=(arret,), daemon=True).start()
        threading.Thread(target=ouvrir, daemon=True).start()
        lancer.main()
    except RuntimeError as e:
        dire(f"Arrêt : {e}")
    finally:
        arret.set()
        remettre()


if __name__ == "__main__":
    main()
