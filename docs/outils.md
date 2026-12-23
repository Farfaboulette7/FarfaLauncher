# Outils à double-cliquer (sans IA)

Des outils pour faire soi-même, sans Claude, les gestes courants du launcher. Ils sont dans
`scripts\`. Chacun est un `.bat` à **double-cliquer** : une ligne par étape (**OK** en vert,
**ATTENTION** en jaune, **ÉCHEC** en rouge), puis la fenêtre attend une touche. Rien ne part
sur GitHub ni sur Discord sans taper **`oui`**. Aucun secret n'est affiché.

Les outils du gestionnaire et du NAS (vérifier la santé, redémarrer, déployer, sauvegarder)
sont dans l'autre dépôt : FarfaRomManager, `outils\` et `docs/outils.md`.

## Tableau

| Outil | À quoi ça sert | Quand l'utiliser | Ce qu'il fait exactement | En cas d'échec |
|---|---|---|---|---|
| `scripts\smoke-test.bat` | Vérifier que toute la chaîne marche : RomM, gestionnaire, et le vrai code du launcher (connexion, liste, installation, lancement d'un petit jeu SNES) | Après une mise à jour de RomM, avant une publication, ou si les amis disent que rien ne marche | **Ne fait que lire** côté serveurs. Compile le moteur sans interface dans `src-tauri\target-test`, installe et lance un jeu 10 s dans `%TEMP%\farfa-smoke`, puis efface tout | Tableau des 15 étapes dans [`docs/smoke-test.md`](smoke-test.md) |
| `scripts\publier.bat` | Publier une nouvelle version du launcher pour tous les joueurs | Seulement **après avoir testé soi-même** la version de test | Voir [Publier](#publier-une-version) : main propre et à jour, type de version, `bump-version.mjs`, notes, tsc + cargo test, commit et tag, **« oui »**, push, annonce Discord | Voir [Publier](#en-cas-déchec) |

| `scripts/version-de-test/Version de test` (`.cmd` ou `.desktop`) | Essayer le launcher sans toucher au vrai serveur | Avant de valider une nouveauté | Lance un faux serveur sur ce PC et la version de test (voir [tests.md](tests.md#version-de-test-isolée)) | Journal du faux serveur : `serveur/serveur.log`, dans les réglages de la version de test |

Options utiles (ouvrir une invite de commandes dans `scripts\`) :

- `smoke-test.bat -ApiSeulement` : seulement la partie réseau (30 s, sans compiler) ;
  autres options dans `docs/smoke-test.md` ;
- `publier.bat -Essai` : fait les vérifications (dont tsc et cargo test) et montre tout ce qui
  serait fait, **sans rien changer ni envoyer** ;
- `publier.bat -Type correctif` (ou `mineure`, `majeure`) : évite la question du type.

## Publier une version

Toujours depuis le dossier du launcher sur la branche `main` (le dossier principal
`FarfaLauncher`). Étapes de `publier.bat` :

1. **Branche `main`, sans modification en cours, à jour** (`git pull`). Le réglage local
   `[profile.dev]` de `src-tauri\Cargo.toml` est toléré (seulement s'il ne change rien en dehors
   des sections `[profile.dev…]`) : il n'est jamais commité. Un fichier nouveau, pas encore dans
   git, dans `src\` ou `src-tauri\` est refusé (code oublié). Une bêta lancée par
   `publier-beta.bat` (correctif d'un rapport) est poussée sur `main` depuis une autre copie :
   `git pull` la récupère.
2. **Type de version** : `1` correctif (+0.0.1, par défaut, Entrée), `2` mineure (+0.1.0),
   `3` majeure (+1.0.0). Depuis une bêta `X.Y.Z-beta.N`, « correctif » donne la stable `X.Y.Z`.
3. **`node scripts/bump-version.mjs X.Y.Z`** : le numéro dans `package.json`,
   `package-lock.json`, `tauri.conf.json`, `Cargo.toml` et `Cargo.lock`.
4. **Notes de version** : le bloc-notes s'ouvre sur `docs\changelog\vX.Y.Z.md` (un modèle
   « Nouveautés / Corrections » s'il n'existe pas). Écrire pour les joueurs, en français,
   enregistrer, **fermer le bloc-notes**. Tant qu'il reste « (à remplir…) », il se rouvre.
   Ces notes sont le texte de la release GitHub et de l'onglet « Nouvelles versions ».
5. **Vérifications** : `npx tsc --noEmit -p .` puis `cargo test` (dans `src-tauri\target-test`,
   1 à 10 minutes ; le cache `debug\incremental` est vidé après).
6. **Commit « Version X.Y.Z »** des fichiers de version et des notes seulement (jamais
   `git commit -am`), puis **tag `vX.Y.Z`**.
7. **Taper « oui »**, puis `git push origin main` et `git push origin vX.Y.Z`. GitHub compile la
   version (`release.yml`, 20 à 40 min), **après votre approbation** dans l'onglet Actions
   (job `build`, environnement `signature`, voir `docs/release.md` §6 bis) ; les launchers des
   amis se mettent ensuite à jour seuls.
8. **Annonce Discord** dans le salon farfalauncher (webhook `DISCORD_LAUNCHER` lu dans
   `Z:\FarfaRomManager\.env`, jamais affiché) : titre, notes, et « **Disponible dans un petit
   moment** ». Elle part tout de suite, sans attendre la compilation.
9. **Lien de suivi** : https://github.com/Farfaboulette7/FarfaLauncher/actions/workflows/release.yml

Les **bêtas** (`X.Y.Z-beta.N`, seulement pour ceux qui ont coché « Recevoir les versions de
test ») ne passent pas par cet outil : `publier-beta.bat <rapport>` pour le correctif d'un
rapport (après avoir relu son code), ou `docs/release.md` pour une bêta à la main.

### En cas d'échec

Au premier ÉCHEC, tout s'arrête, et le script dit exactement où on en est :

- **avant le commit** : rien n'est parti. Si le numéro de version avait déjà été changé, il est
  remis tout seul ; les notes déjà écrites sont gardées et resservent au prochain essai. Si
  c'est le commit lui-même qui échoue, les fichiers sont aussi retirés de l'index ;
- **après le commit, avant l'envoi** : rien n'est parti ; le commit (et le tag) restent sur ce
  PC, avec les commandes pour publier plus tard ou tout annuler ;
- **main envoyé mais pas le tag** : la version n'est pas compilée ; lancer
  `git push origin vX.Y.Z`, puis faire l'annonce Discord à la main.

| Ligne | Que faire |
|---|---|
| Branche main | Ouvrir le bon dossier (`FarfaLauncher`, branche `main`). Ne pas changer de branche dans un dossier où une autre session travaille. |
| Aucune modification en cours | Commiter (ou annuler) les fichiers listés, puis relancer. « changé ailleurs que dans [profile.dev] » : `src-tauri\Cargo.toml` a d'autres changements que le réglage local, à commiter ou annuler. |
| Aucun fichier de code oublié | Fichier nouveau dans `src\` ou `src-tauri\` : le commiter, le supprimer, ou l'ajouter à `.gitignore`. |
| À jour avec GitHub (`git pull`) | Conflit avec les commits de GitHub : à régler à la main (ou avec Claude). |
| Nouvelle version | Le tag existe déjà : choisir un autre type, ou vérifier sur GitHub que cette version n'est pas déjà publiée. |
| Dépendances de l'interface | Lancer `npm install` dans le dossier du launcher. |
| Types TypeScript (tsc) | Erreur dans `src\` : le message donne `fichier.tsx(ligne,colonne)`. Corriger, commiter, relancer. |
| Tests Rust (cargo test) | Un test échoue ou le code ne compile pas : voir `docs/tests.md`, « Lire un échec ». |
| Envoi de main | Rien n'est parti. Souvent, GitHub a reçu d'autres commits entre-temps : `git pull`, puis `git push origin main` et `git push origin vX.Y.Z`, puis l'annonce Discord à la main. |
| Envoi du tag | main est parti **sans** le tag : relancer `git push origin vX.Y.Z`, puis l'annonce Discord à la main. |
| Annonce Discord (ATTENTION) | La version est publiée ; faire l'annonce à la main dans le salon farfalauncher. |

Si on répond autre chose que « oui » à l'envoi : le commit et le tag restent sur ce PC. Le
script affiche les commandes pour publier plus tard, ou pour tout annuler
(`git tag -d vX.Y.Z` puis `git reset --keep HEAD~1`).

Si la compilation sur GitHub échoue (croix rouge) : rien n'est publié aux joueurs. Voir
`docs/tests.md`, « Release ou version de test bloquée par les tests ».

## Comment c'est fait

- `scripts\publier.ps1` : tout le travail, commenté étape par étape (UTF-8 avec BOM pour
  Windows PowerShell 5.1).
- `scripts\indexer-version-cargo.mjs` : met dans le commit **seulement** la ligne `version` de
  `src-tauri\Cargo.toml`, à partir du dernier commit, sans toucher au fichier sur le disque (le
  réglage local `[profile.dev]` y reste).
- `scripts\bump-version.mjs` : change le numéro partout (le même outil remet l'ancien numéro en
  cas d'échec).
