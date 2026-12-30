#!/usr/bin/env python3
"""Faux serveur de la version de test : local (127.0.0.1), sans lien avec le vrai.

RomM : il tient les captures d'écran (images et propriétaires) dans son dossier de données, et
propose les jeux donnés dans `jeux.json` (écrit par lancer.py).
FarfaRomManager : les trophées et le masquage des statistiques. C'est le vrai code du gestionnaire
(`trophees.py`, `stats.py`, dépôt voisin), sur des données à part ; absent, l'onglet Trophées dit
seulement qu'il est indisponible. Rien ne part jamais sur Discord : ce code-là n'est pas repris.
Bibliothèque standard de Python seulement.

    python3 serveur.py <dossier de données> <port>
"""

import json
import re
import struct
import sys
import shutil
import threading
import time
import uuid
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
# Dépôt voisin, ou copie dans le dossier de la version de test (autre PC).
for dossier in (Path(__file__).resolve().parents[3], Path(__file__).resolve().parents[2]):
    if (dossier / "FarfaRomManager" / "app" / "farfa_manager" / "trophees.py").exists():
        sys.path.insert(0, str(dossier / "FarfaRomManager" / "app"))
        break
try:
    from farfa_manager.stats import Stats
    from farfa_manager.trophees import RANGS, ErreurTrophee, Trophees, empreinte
    TROPHEES = Trophees(DONNEES / "trophees")
except ImportError:
    TROPHEES = None
# Faux YouTube : octets reçus par envoi. La vidéo « arrivée » est celle de la documentation de YouTube.
ENVOIS = {}
VIDEO = "M7lc1UVf-VE"
QUETE = "Terminez la grande quête de la carte."
MANCHE = "Atteignez la manche 30."
CARTES = [("Shadows of Evil", QUETE), ("The Giant", MANCHE), ("Der Eisendrache", QUETE), ("Zetsubou No Shima", QUETE), ("Gorod Krovi", QUETE),
          ("Revelations", QUETE), ("Nacht der Untoten", MANCHE), ("Verrückt", MANCHE), ("Shi No Numa", MANCHE), ("Kino der Toten", MANCHE),
          ("Ascension", QUETE), ("Shangri-La", QUETE), ("Moon", QUETE), ("Origins", QUETE)]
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
    etat = {"joueur": 2, "coupe": False, "trophees": "tous", "suivant": numero + 1, "captures": captures}
    if TROPHEES:
        trophees_neufs(etat)
        activite_neuve(etat)
    return etat


def activite_neuve(etat):
    """Avis et parties factices. Basilic (3) masque ses statistiques ; un avis privé ne doit jamais se voir."""
    tous, jour, maintenant = jeux(), 86400, int(time.time())
    textes = [(2, "Le meilleur mode zombies, surtout à quatre.", ["note:9", "difficulte:7", "completion:50"]), (4, "", ["note:6"]),
              (5, "<b>Texte</b> avec des <balises> & des signes. " + "Une longue phrase pour voir où l'avis est coupé. " * 9, []),
              (6, "Fini en une soirée.", ["completion:100"]), (3, "Un avis reste visible même quand les statistiques sont masquées.", ["note:8"]),
              (2, "Un sixième avis.", [])]
    etat["avis"] = [{"id": i + 1, "rom_id": tous[i % len(tous)]["id"], "user_id": qui, "title": "Avis", "content": texte, "tags": notes,
                     "is_public": True, "updated_at": datetime.fromtimestamp(maintenant - i * jour, timezone.utc).isoformat()} for i, (qui, texte, notes) in enumerate(textes)]
    etat["avis"].append({**etat["avis"][0], "id": 99, "user_id": 6, "content": "Avis privé : personne d'autre ne doit le voir.", "is_public": False})
    shutil.rmtree(DONNEES / "stats", ignore_errors=True)
    stats = Stats(DONNEES / "stats")
    for compte in (2, 3, 4, 5):
        stats.ajouter(compte, [{"id": compte * 100 + i, "romId": tous[(compte + i) % len(tous)]["id"], "start": maintenant - (i * 3 + compte) * jour,
                                "durationMs": (i + 1) * compte * 700_000} for i in range(5)])
    stats.masquer(3, True)


def trophees_neufs(etat):
    """Trophées de départ : les 14 cartes, un seul sur un autre jeu, et tous
    les états possibles (Amarante, compte 2, les a presque tous)."""
    shutil.rmtree(TROPHEES.racine, ignore_errors=True)
    tous, jour, maintenant = jeux(), 86400, int(time.time())
    bo3 = next((j for j in tous if re.search(r"black ops (iii|3)\b", j["name"], re.I)), tous[0])
    autres = [j for j in tous if j["name"].startswith("Jeu factice")]

    def photo(compte, jeu, i):
        """Une capture factice de plus, pour ce joueur et ce jeu."""
        numero = etat["suivant"]
        etat["suivant"] += 1
        (IMAGES / str(numero)).write_bytes(png(*FACTICES[i % len(FACTICES)]))
        date = datetime.fromtimestamp(maintenant - (20 - i) * jour, timezone.utc)
        etat["captures"].append({"id": numero, "rom_id": jeu["id"], "user_id": compte, "file_name": f"factice-{numero}.png",
                                 "is_public": True, "created_at": date.isoformat()})
        return numero

    def texte(jeu, titre, description, rang=None):
        return {"rom": jeu["id"], "game": jeu["name"], "title": titre, "description": description, "steps": [{"text": ""}], "rank": rang}

    def creer(*quoi):
        return TROPHEES.creer(texte(*quoi))

    def proposer(compte, contenu, trophee=None, accepte=None, message=""):
        """Un trophée proposé, ou la modification d'un des siens ; publié ou refusé si `accepte` est donné."""
        ident = uuid.uuid4().hex
        seen = empreinte(trophee) if trophee else None
        p = TROPHEES.proposer(compte, ident, {**contenu, "key": ident, "trophy": trophee and trophee["id"], "seen": seen})
        if accepte is not None:
            return TROPHEES.trancher(1, ident, {"accept": accepte, "version": p["print"], "seen": seen, "message": message})[0]

    def demander(compte, jeu, trophee, i, commentaire="", accepte=None, message="", video=False):
        cle, ident = f"factice-{etat['suivant']:06}", trophee["steps"][0]["id"]
        TROPHEES.demander(compte, trophee["id"], {"key": cle, "steps": [{"step": ident, "shot": photo(compte, jeu, i), "date": maintenant - (20 - i) * jour, "comment": commentaire, "video": video}]})
        if video:
            TROPHEES.attacher_video(compte, trophee["id"], {"key": cle, "step": ident, "video": VIDEO})
        if accepte is not None:
            TROPHEES.decider(1, trophee["id"], {"account": compte, "step": ident, "key": cle, "accept": accepte, "message": message})

    def accorder(comptes, trophee, capture, i):
        TROPHEES.accorder(1, trophee["id"], {"accounts": comptes, "step": trophee["steps"][0]["id"], "shot": capture, "date": maintenant - (20 - i) * jour})

    # Tous les rangs, et des trophées sans rang (d'avant la 1.5.6).
    cartes = {nom: creer(bo3, nom, description, (*RANGS, None)[i % 5]) for i, (nom, description) in enumerate(CARTES)}
    demander(2, bo3, cartes["Der Eisendrache"], 1, commentaire="À trois heures du matin, mais on l'a eue.", accepte=True, message="Bravo !", video=True)
    demander(4, bo3, cartes["Der Eisendrache"], 5, accepte=True)
    demander(2, bo3, cartes["Kino der Toten"], 8, commentaire="Manche 31 au bout.")
    demander(2, bo3, cartes["Moon"], 9, accepte=False, message="On ne voit pas la fin de la quête. Vous avez une autre capture ?")
    accorder([2, 3], cartes["The Giant"], None, 3)
    accorder([2, 3, 4, 5], cartes["Origins"], photo(5, bo3, 6), 6)
    demander(3, bo3, cartes["Shadows of Evil"], 7, accepte=True)
    demander(5, bo3, cartes["Revelations"], 10, commentaire="<b>Texte</b> avec des signes & des <balises>.")
    grand = creer(autres[0], "Le grand tour", "Finissez le jeu en difficile, avec tous les coffres.", "S")
    demander(2, autres[0], grand, 11, commentaire="Au dixième essai.")
    demander(6, autres[0], grand, 6, commentaire="Commentaire privé d'Eglantine.", accepte=True)
    creer(autres[1], "Sans tomber une seule fois", "Traversez le premier niveau sans jamais tomber.")
    for i in (15, 16, 17, 18):  # de quoi demander ce trophée (images de l'aide, aide.mjs)
        photo(2, autres[1], i)
    # Trophées des joueurs : publiés (avec des demandes à valider), en attente, refusés, modifiés, archivés.
    chute = proposer(2, texte(autres[1], "La grande chute", "Tombez du plus haut point de la carte et survivez.", rang="B"), accepte=True)
    demander(3, autres[1], chute, 6, accepte=True)
    demander(4, autres[1], chute, 12, commentaire="Il me restait un point de vie.")
    demander(5, autres[1], chute, 13)
    duo = proposer(2, texte(autres[0], "Le duo parfait", "À deux, sans perdre une seule vie.", "A"), accepte=True)
    demander(4, autres[0], duo, 14)
    proposer(2, {**duo, "description": "À deux, sans perdre une seule vie ni prendre de bonus.", "rank": "S"}, trophee=duo)
    vite = proposer(3, texte(bo3, "Plus vite que la lumière", "Atteignez la manche 20 en moins de trente minutes.", rang="S"), accepte=True)
    demander(2, bo3, vite, 15, commentaire="28 minutes et 12 secondes.")
    demander(6, bo3, vite, 16, accepte=True)
    vieux = proposer(2, texte(autres[2], "Un défi oublié", "Personne ne l'a jamais réussi."), accepte=True)
    TROPHEES.archiver(vieux["id"], True, auteur=2)
    proposer(2, texte(autres[2], "Le tour du monde", "Visitez les douze villes en une seule partie.", rang="C"))
    proposer(2, texte(bo3, "Être très fort", "Jouez vraiment bien."), accepte=False, message="Trop vague : comment le voir sur une photo ?")
    proposer(4, texte(bo3, "Sans <b>recharger</b>", "Une manche complète sans recharger une seule arme. @everyone"))
    proposer(5, texte(autres[0], "Collection complète", "Montrez l'écran des objets.", "A"))


def jeux():
    return json.loads((DONNEES / "jeux.json").read_text(encoding="utf-8"))


def lire():
    if not ETAT.exists():
        ecrire(etat_neuf())
    etat = json.loads(ETAT.read_text(encoding="utf-8"))
    if "trophees" not in etat:
        # Données d'une version de test d'avant les trophées : ils s'ajoutent, les captures restent.
        etat.update(trophees="tous")
        if TROPHEES:
            trophees_neufs(etat)
        ecrire(etat)
    # Données d'avant les propositions, d'avant les rangs, ou avec des étapes (jusqu'à la 1.5.7).
    if TROPHEES and not ((TROPHEES.racine / "propositions.json").exists() and any("rank" in t for t in TROPHEES.vue_admin([])["trophies"]) and all(len(t["steps"]) == 1 for t in TROPHEES.vue_admin([])["trophies"])):
        trophees_neufs(etat)
        ecrire(etat)
    if TROPHEES and "avis" not in etat:  # données d'avant l'activité
        activite_neuve(etat)
        ecrire(etat)
    return etat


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
        if url.path.startswith("/youtube/"):
            return self.youtube(url.path, len(corps))
        with VERROU:
            etat = lire()
            # Le Steam Deck (deck.py) reste toujours Amarante, même quand ce PC passe administrateur.
            self.moi = 2 if "rmm_deck" in (self.headers.get("Authorization") or "") else etat["joueur"]
            if url.path == "/test/etat":
                # Commandes de test : changer de joueur, couper le serveur, tout remettre à zéro.
                demande = json.loads(corps or b"{}")
                if demande.get("raz"):
                    etat = etat_neuf()
                etat.update({k: demande[k] for k in ("joueur", "coupe", "trophees") if k in demande})
                ecrire(etat)
                return self.rendre(200, {**{k: etat[k] for k in ("joueur", "coupe", "trophees")}, "joueurs": JOUEURS})
            if etat["coupe"]:
                # Serveur éteint : la connexion se ferme sans réponse.
                self.close_connection = True
                return None
            chemin = url.path.rstrip("/")
            if m := re.fullmatch(r"/(?:music/|sfx/)?(assets\.json|[\w-]+\.(?:ogg|wav))", chemin):
                son = DONNEES / "sons" / m[1]
                return self.rendre(200, son.read_bytes(), "application/octet-stream") if son.is_file() else self.rendre(404, {"detail": "Son absent du cache"})
            if chemin == "/api/me":
                return self.rendre(200, {"id": self.moi, "admin": self.moi == 1})
            if chemin == "/api/fiches" and self.moi == 1:
                return self.rendre(200, {"modification": True, "adresse": "192.0.2.1", "fiches": []})
            if chemin.startswith("/api/presence/avatar/"):
                return self.rendre(200, png(*FACTICES[int(chemin[-1]) % len(FACTICES)], 128, 128), "image/png")
            if TROPHEES and chemin == "/api/stats/prefs":
                Stats(DONNEES / "stats").masquer(self.moi, json.loads(corps)["hidden"])
                return self.rendre(200, {"hidden": json.loads(corps)["hidden"]})
            if TROPHEES and chemin == f"/api/stats/players/{self.moi}":
                profil = Stats(DONNEES / "stats").profil(self.moi, self.moi, dates=True)
                return self.rendre(200, {"id": self.moi, "username": JOUEURS[self.moi - 1], "avatar": False, **profil})
            if TROPHEES and re.match(r"/api/(admin/)?troph(ies|y-proposals)(/|$)", chemin):
                try:
                    return self.rendre(200, self.trophees(etat, chemin, corps))
                except ErreurTrophee as e:
                    return self.rendre(e.code, {"detail": str(e)})
            return self.romm(etat, chemin, parse_qs(url.query), corps)

    do_GET = do_POST = do_PUT = do_DELETE = do_PATCH = traiter

    def youtube(self, envoi, recus):
        """Envoi d'une vidéo par morceaux, comme YouTube ; rien n'est gardé."""
        debut, total = re.fullmatch(r"bytes (\*|\d+)(?:-\d+)?/(\d+)", self.headers["Content-Range"]).groups()
        if recus and int(debut) == ENVOIS.get(envoi, 0):
            time.sleep(1)  # le temps de voir l'avancement
            ENVOIS[envoi] = int(debut) + recus
        recu = ENVOIS.get(envoi, 0)
        if recu == int(total):
            return self.rendre(200, {"id": VIDEO})
        self.send_response(308)
        if recu:
            self.send_header("Range", f"bytes=0-{recu - 1}")
        self.send_header("Content-Length", "0")
        return self.end_headers()

    def trophees(self, etat, chemin, corps):
        """Mêmes routes et mêmes droits que FarfaRomManager (`api.py`)."""
        moi, corps = self.moi, json.loads(corps or b"{}")
        comptes = [{"id": i + 1, "username": nom, "avatar": i % 2} for i, nom in enumerate(JOUEURS)]
        route = [self.command, *chemin.removeprefix("/api/").split("/")]
        match route:
            case ["GET", "trophies"]:
                vue = TROPHEES.vue(moi, comptes, moi == 1)
                # Boutons de test : l'onglet avec un seul trophée, ou aucun (ni création, ni demande).
                gardes = {"tous": None, "un": 1, "aucun": 0}[etat["trophees"]]
                if gardes is not None:
                    vue["trophies"] = vue["trophies"][:gardes]
                    vues = {t["id"] for t in vue["trophies"]}
                    vue.update(created=[i for i in vue["created"] if i in vues], toReview=[d for d in vue["toReview"] if d["trophy"] in vues], proposals=[], reviewed=[])
                return {**vue, "videos": True, **({"pending": TROPHEES.en_attente(), "pendingProposals": TROPHEES.propositions_en_attente()} if moi == 1 else {})}
            case ["GET", "trophies", "shots", capture]:
                return {"linked": TROPHEES.capture_liee(moi, int(capture))}
            case ["POST", "trophies", ident, "request"]:
                return TROPHEES.demander(moi, ident, corps)
            case ["POST", "trophies", ident, "video"]:
                reference, _ = TROPHEES.preparer_video(moi, JOUEURS[moi - 1], ident, corps)
                return {"url": f"http://127.0.0.1:{sys.argv[2]}/youtube/{reference}"}
            case ["PUT", "trophies", ident, "video"]:
                return {"attached": TROPHEES.attacher_video(moi, ident, corps)}
            case ["PUT", "trophies", ident, "display"]:
                return TROPHEES.afficher(moi, ident, corps)
            case ["PUT", "trophy-proposals", ident]:
                return TROPHEES.proposer(moi, ident, corps)
            case ["DELETE", "trophy-proposals", ident]:
                return TROPHEES.retirer(moi, ident)
            case ["POST", "trophies", ident, "archive"]:
                return TROPHEES.archiver(ident, corps.get("archived"), auteur=moi)
            case ["POST", "trophies", ident, "decision"]:
                return {"obtained": TROPHEES.decider_en_auteur(moi, ident, corps)}
        if moi != 1:
            raise ErreurTrophee(403, "Réservé à l'administrateur.")
        if route == ["GET", "admin", "trophies"]:
            return {"modification": True, "adresse": "192.0.2.1", **TROPHEES.vue_admin(comptes)}
        match route:
            case ["POST", "admin", "trophies"]:
                return TROPHEES.creer(corps, moi)
            case ["POST", "admin", "trophy-proposals", ident, "decision"]:
                return {"trophy": TROPHEES.trancher(moi, ident, corps)[0]}
            case ["PUT", "admin", "trophies", "order"]:
                return TROPHEES.ordonner(corps.get("ids"))
            case ["PUT", "admin", "trophies", ident]:
                return TROPHEES.modifier(ident, corps)[0]
            case ["POST", "admin", "trophies", ident, "archive"]:
                return TROPHEES.archiver(ident, corps.get("archived"), admin=moi)
            case ["POST", "admin", "trophies", ident, "decision"]:
                return {"obtained": TROPHEES.decider(moi, ident, corps)}
            case ["POST", "admin", "trophies", ident, "grant"]:
                return {"obtained": TROPHEES.accorder(moi, ident, corps)}
            case ["DELETE", "admin", "trophies", ident, "players", compte, etape]:
                return TROPHEES.annuler(moi, ident, int(compte), etape)
        raise ErreurTrophee(404, "Not Found")

    def romm(self, etat, chemin, params, corps):
        moi = self.moi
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
        if (m := re.fullmatch(r"/api/roms/(-?\d+)/notes(?:/(\d+))?", chemin)) and "avis" in etat:
            jeu, numero = int(m[1]), int(m[2] or 0)
            sien = next((a for a in etat["avis"] if a["id"] == numero and a["user_id"] == moi), None)
            if self.command == "GET":
                return self.rendre(200, [{**a, "username": JOUEURS[a["user_id"] - 1], "user_avatar_path": ""} for a in etat["avis"]
                                         if a["rom_id"] == jeu and (a["is_public"] or a["user_id"] == moi)])
            if self.command == "POST":
                sien = {"id": max((a["id"] for a in etat["avis"]), default=0) + 1, "rom_id": jeu, "user_id": moi}
                etat["avis"].append(sien)
            if not sien:
                return self.rendre(404, {"detail": "Note not found"})
            if self.command == "DELETE":
                etat["avis"].remove(sien)
            else:
                sien.update(json.loads(corps), updated_at=datetime.now(timezone.utc).isoformat())
            ecrire(etat)
            return self.rendre(200, {**sien, "username": JOUEURS[moi - 1], "user_avatar_path": ""})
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
