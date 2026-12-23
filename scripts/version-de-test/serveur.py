#!/usr/bin/env python3
"""Faux RomM de la version de test : local (127.0.0.1), sans lien avec le vrai serveur.

Il tient les captures d'écran (images et propriétaires) dans son dossier de données, et propose
les jeux donnés dans `jeux.json` (écrit par lancer.py). Bibliothèque standard de Python seulement.

    python3 serveur.py <dossier de données> <port>
"""

import json
import re
import struct
import sys
import threading
import zlib
from datetime import datetime, timedelta, timezone
from email.parser import BytesParser
from email.policy import HTTP
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

DONNEES = Path(sys.argv[1])
IMAGES = DONNEES / "images"
ETAT = DONNEES / "etat.json"
VERROU = threading.RLock()
# Joueurs inventés ; le premier est l'administrateur.
JOUEURS = ["Admin-Test", "Amarante", "Basilic", "Cyprès", "Dahlia", "Eglantine"]
# Images factices : couleur du haut, couleur du bas.
FACTICES = [((40, 60, 90), (190, 170, 130)), ((90, 40, 40), (230, 200, 160)), ((30, 70, 50), (180, 200, 140))]


def png(haut, bas, largeur=960, hauteur=540):
    """Image PNG factice : un dégradé avec une bande claire."""
    lignes = bytearray()
    for y in range(hauteur):
        t = y / hauteur
        c = bytes(round(a + (b - a) * t) for a, b in zip(haut, bas))
        lignes += b"\0" + (bytes((235, 230, 210)) if 0.62 < t < 0.64 else c) * largeur
    def bloc(nom, contenu):
        return struct.pack(">I", len(contenu)) + nom + contenu + struct.pack(">I", zlib.crc32(nom + contenu))
    return (b"\x89PNG\r\n\x1a\n" + bloc(b"IHDR", struct.pack(">IIBBBBB", largeur, hauteur, 8, 2, 0, 0, 0))
            + bloc(b"IDAT", zlib.compress(bytes(lignes), 6)) + bloc(b"IEND", b""))


def etat_neuf():
    """Captures factices des joueurs inventés, sur les premiers jeux."""
    IMAGES.mkdir(parents=True, exist_ok=True)
    for f in IMAGES.iterdir():
        f.unlink()
    captures, numero = [], 0
    for rang, jeu in enumerate(jeux()[:4]):
        # Beaucoup de captures sur le premier jeu (pagination), aucune sur le quatrième.
        for i in range([30, 5, 1, 0][rang]):
            numero += 1
            (IMAGES / str(numero)).write_bytes(png(*FACTICES[i % len(FACTICES)]))
            date = datetime(2026, 11, 30, 20, tzinfo=timezone.utc) - timedelta(days=i, hours=rang)
            captures.append({"id": numero, "rom_id": jeu["id"], "user_id": 2 + i % 5, "file_name": f"factice-{numero}.png",
                             "is_public": True, "created_at": date.isoformat()})
    return {"joueur": 2, "coupe": False, "suivant": numero + 1, "captures": captures}


def jeux():
    return json.loads((DONNEES / "jeux.json").read_text(encoding="utf-8"))


def lire():
    if not ETAT.exists():
        ecrire(etat_neuf())
    return json.loads(ETAT.read_text(encoding="utf-8"))


def ecrire(etat):
    provisoire = ETAT.with_suffix(".tmp")
    provisoire.write_text(json.dumps(etat, ensure_ascii=False, indent=1), encoding="utf-8")
    provisoire.replace(ETAT)


def joueur(i):
    return {"id": i, "username": JOUEURS[i - 1], "role": "admin" if i == 1 else "viewer", "avatar_path": ""}


def fiche_capture(c):
    return {**c, "username": JOUEURS[c["user_id"] - 1], "user_avatar_path": "", "updated_at": c["created_at"],
            "file_name_no_ext": c["file_name"].rsplit(".", 1)[0], "file_extension": c["file_name"].rsplit(".", 1)[-1],
            "file_size_bytes": (IMAGES / str(c["id"])).stat().st_size, "download_path": f"/api/screenshots/{c['id']}/content",
            "missing_from_fs": False, "is_gallery": True}


class Serveur(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, modele, *args):
        print(datetime.now().strftime("%H:%M:%S"), modele % args, flush=True)

    def rendre(self, code, contenu, genre="application/json"):
        corps = contenu if isinstance(contenu, bytes) else json.dumps(contenu, ensure_ascii=False).encode()
        self.send_response(code)
        self.send_header("Content-Type", genre)
        self.send_header("Content-Length", str(len(corps)))
        if self.path == "/test/etat":
            # Bandeau « TEST » du launcher.
            self.send_header("Access-Control-Allow-Origin", "*")
        self.end_headers()
        self.wfile.write(corps)

    def fichier_envoye(self, corps):
        """Le champ `screenshotFile` d'un formulaire multipart."""
        entete = f"Content-Type: {self.headers['Content-Type']}\r\n\r\n".encode()
        for partie in BytesParser(policy=HTTP).parsebytes(entete + corps).iter_parts():
            if partie.get_param("name", header="content-disposition") == "screenshotFile":
                return partie.get_filename(), partie.get_payload(decode=True)
        return None, None

    def traiter(self):
        corps = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        url = urlsplit(self.path)
        with VERROU:
            etat = lire()
            if url.path == "/test/etat":
                # Commandes de test : changer de joueur, couper le serveur, tout remettre à zéro.
                demande = json.loads(corps or b"{}")
                if demande.get("raz"):
                    etat = etat_neuf()
                etat.update({k: demande[k] for k in ("joueur", "coupe") if k in demande})
                ecrire(etat)
                return self.rendre(200, {"joueur": etat["joueur"], "coupe": etat["coupe"], "joueurs": JOUEURS})
            if etat["coupe"]:
                # Serveur éteint : la connexion se ferme sans réponse.
                self.close_connection = True
                return None
            return self.romm(etat, url.path.rstrip("/"), parse_qs(url.query), corps)

    do_GET = do_POST = do_PUT = do_DELETE = do_PATCH = traiter

    def romm(self, etat, chemin, params, corps):
        moi = etat["joueur"]
        if chemin == "/api/heartbeat":
            return self.rendre(200, {"SYSTEM": {"VERSION": "5.5.2"}})
        if chemin == "/api/users/me":
            return self.rendre(200, joueur(moi))
        if chemin == "/api/users":
            return self.rendre(200, [joueur(i + 1) for i in range(len(JOUEURS))])
        if chemin == "/api/platforms":
            vues = {j["platform_id"]: j for j in jeux()}
            return self.rendre(200, [{"id": i, "slug": j["platform_slug"], "fs_slug": j["platform_fs_slug"], "name": j["platform_name"],
                                      "rom_count": sum(x["platform_id"] == i for x in jeux())} for i, j in vues.items()])
        if chemin == "/api/roms":
            voulues = {int(v) for v in params.get("platform_ids", [])}
            mot = params.get("search_term", [""])[0].lower()
            choix = [j for j in jeux() if (not voulues or j["platform_id"] in voulues) and mot in j["name"].lower()]
            debut, nombre = int(params.get("offset", ["0"])[0]), int(params.get("limit", ["100"])[0])
            return self.rendre(200, {"items": choix[debut:debut + nombre], "total": len(choix), "char_index": {}})
        if m := re.fullmatch(r"/api/roms/(-?\d+)", chemin):
            jeu = next((j for j in jeux() if j["id"] == int(m[1])), None)
            if not jeu:
                return self.rendre(404, {"detail": "Rom not found"})
            siennes = [fiche_capture(c) for c in etat["captures"]
                       if c["rom_id"] == jeu["id"] and (c["is_public"] or c["user_id"] == moi)]
            return self.rendre(200, {**jeu, "all_user_screenshots": siennes})
        if chemin == "/api/collections":
            return self.rendre(200, [])
        if chemin == "/api/screenshots" and self.command == "POST":
            nom, image = self.fichier_envoye(corps)
            if not image:
                return self.rendre(400, {"detail": "No screenshot file provided"})
            rom_id = int(params["rom_id"][0])
            # Comme RomM : même joueur, même jeu, même nom → l'image est remplacée.
            c = next((c for c in etat["captures"] if (c["rom_id"], c["user_id"], c["file_name"]) == (rom_id, moi, nom)), None)
            if not c:
                c = {"id": etat["suivant"], "rom_id": rom_id, "user_id": moi, "file_name": nom, "is_public": False,
                     "created_at": datetime.now(timezone.utc).isoformat()}
                etat["suivant"] += 1
                etat["captures"].append(c)
            (IMAGES / str(c["id"])).write_bytes(image)
            ecrire(etat)
            return self.rendre(200, fiche_capture(c))
        if m := re.fullmatch(r"/api/screenshots/(\d+)(/content)?", chemin):
            c = next((c for c in etat["captures"] if c["id"] == int(m[1])), None)
            if not c or not (c["is_public"] or c["user_id"] == moi):
                return self.rendre(404, {"detail": "Screenshot not found"})
            if m[2]:
                return self.rendre(200, (IMAGES / m[1]).read_bytes(), "image/png" if c["file_name"].endswith(".png") else "image/jpeg")
            if c["user_id"] != moi:
                return self.rendre(403, {"detail": "Forbidden"})
            if self.command == "PUT":
                c["is_public"] = bool(json.loads(corps)["is_public"])
                ecrire(etat)
                return self.rendre(200, fiche_capture(c))
            if self.command == "DELETE":
                etat["captures"].remove(c)
                (IMAGES / m[1]).unlink(missing_ok=True)
                ecrire(etat)
                return self.rendre(200, None)
        return self.rendre(404, {"detail": "Absent de la version de test"})


if __name__ == "__main__":
    DONNEES.mkdir(parents=True, exist_ok=True)
    ThreadingHTTPServer(("127.0.0.1", int(sys.argv[2])), Serveur).serve_forever()
