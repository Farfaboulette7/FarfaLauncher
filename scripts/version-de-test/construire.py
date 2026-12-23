#!/usr/bin/env python3
"""Construit la version de test dans `src-tauri/target-test` (jamais publiée).

    python3 construire.py [--sans-interface]

Elle a son propre identifiant (réglages et données à part) et `VITE_TEST=1` : bandeau « TEST »,
mise à jour coupée, actions sur les vrais jeux installés bloquées.
`--sans-interface` : garde `dist/` tel quel.
"""

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

RACINE = Path(__file__).resolve().parents[2]
RUST = RACINE / "src-tauri"
# cmake (pour SDL) : fourni sous Windows par les Build Tools, absent du PATH.
CMAKE = [Path.home() / ".local/opt/cmake/bin", Path(r"C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin")]
OUTILS = [Path.home() / ".local/opt/node/bin", Path.home() / ".cargo/bin", *CMAKE]


def main():
    chemins = [str(p) for p in OUTILS if p.is_dir()]
    env = {**os.environ, "PATH": os.pathsep.join([*chemins, os.environ["PATH"]]), "VITE_TEST": "1", "CARGO_TARGET_DIR": "target-test"}
    # Le bandeau de test parle au faux serveur local ; la vraie version ne l'autorise pas.
    csp = json.loads((RUST / "tauri.conf.json").read_text(encoding="utf-8"))["app"]["security"]["csp"]
    csp = csp.replace("connect-src ", "connect-src http://127.0.0.1:8791 ")
    env["TAURI_CONFIG"] = json.dumps({"identifier": "fr.farfaboulette.farfalauncher.test", "app": {"security": {"csp": csp}}})

    def lancer(*commande, dossier):
        programme = shutil.which(commande[0], path=env["PATH"]) or sys.exit(f"{commande[0]} introuvable")
        if subprocess.run([programme, *commande[1:]], cwd=dossier, env=env, check=False).returncode:
            sys.exit(f"Échec : {' '.join(commande)}")

    if "--sans-interface" not in sys.argv:
        lancer("npm", "run", "build", dossier=RACINE)
    lancer("cargo", "build", "--features", "tauri/custom-protocol", dossier=RUST)


if __name__ == "__main__":
    main()
