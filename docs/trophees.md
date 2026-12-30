# Trophées : mode d'emploi

Un trophée est un défi à prouver par une photo. Un administrateur en crée, un joueur en propose. Aucun
rapport avec les succès RetroAchievements (onglet Succès). L'aide des joueurs est dans le launcher :
*Trophées → Comment ça marche*.

La gestion est dans *Admin → Trophées*, pour les administrateurs de RomM, de partout.

## Qui fait quoi

| | Joueur | Auteur (son trophée) | Administrateur |
|---|---|---|---|
| Créer | propose | | publie tout de suite |
| Modifier | | propose, un administrateur accepte | tout de suite |
| Valider ou refuser une photo | | oui, sauf la sienne | oui |
| Archiver, remettre en service | | oui, sauf si un administrateur a archivé | oui |
| Choisir le rang | propose | propose | tout de suite, dernier mot |
| Changer l'ordre, accorder, corriger une date, annuler | | | oui |

Un trophée créé par un administrateur, ou avant la 1.5.2, appartient à tous les administrateurs : il est
dans leurs « Mes créations ».

## Répondre à une proposition

*Admin → Trophées*, « Trophées proposés » : *Publier*, *Modifier puis publier*, ou *Refuser* avec un
message. Une modification montre l'ancienne et la nouvelle version côte à côte. Si une étape disparaît, le
nombre de demandes et de validations perdues est écrit avant d'accepter ; les joueurs touchés sont prévenus.

Le texte a changé pendant votre lecture : rien n'est publié, la nouvelle version s'affiche.

## Créer un trophée

1. *Trophées → Mes créations → Créer un trophée* (ou *Admin → Trophées*) : le jeu, un titre, une description.
2. Son rang, de C à S (ci-dessous).
3. Un seul défi : rien d'autre à faire. Plusieurs : *Découper en étapes*, une ligne par étape.
4. *Publier*. Il apparaît chez tout le monde, et sur Discord.

**Plusieurs trophées qui se ressemblent** : *Dupliquer*, changer le titre, enregistrer. Chaque trophée
publié fait une annonce Discord. Les flèches règlent l'ordre affiché.

**Modifier** : ceux qui l'ont le gardent, même si vous ajoutez une étape. **Archiver** : il n'est plus
proposé, mais reste dans les albums. Rien ne se supprime.

## Les rangs

| Rang | | Pour un défi |
|---|---|---|
| C | Cool ! | accessible à tous |
| B | Badass ! | qui demande de l'entraînement |
| A | Apocalyptic ! | très difficile |
| S | Savage ! | presque impossible |

Le rang est obligatoire pour enregistrer un trophée depuis la 1.5.6. Ceux d'avant n'en ont pas : rien ne
s'affiche tant qu'un administrateur ne l'a pas choisi (*Admin → Trophées → Modifier*). Pas encore obtenu, un
trophée montre sa lettre sans couleur. *Chez les autres* trie les joueurs par nom, ou par nombre de trophées
d'un rang : pas de points, ni de classement général (choix de l'utilisateur).

## Répondre à une demande

La pastille de l'onglet *Trophées* compte les photos à valider pour **vos** trophées ; celle d'*Admin*
compte le reste. Regardez la photo (un clic l'agrandit), ajoutez un message si vous voulez, puis *Valider*
ou *Refuser*. Dans *Admin*, la date se corrige aussi.

- Le joueur voit votre réponse au prochain affichage. Refusé, il peut renvoyer une photo.
- Tant que ce n'est pas validé, les autres joueurs ne savent rien de la demande. La photo, elle, reste
  visible dans l'onglet Captures du jeu : elle est sur le serveur dès la demande.
- « Nouvelle photo » : le joueur a déjà l'étape et veut changer d'image. L'ancienne reste en attendant.
- « Le défi a changé depuis cette demande » : relisez le défi avant de répondre.

## Les vidéos

Depuis la 1.5.7, un joueur peut joindre une vidéo à sa capture. Elle part dès la demande, depuis son PC ou son
Steam Deck, sur la chaîne YouTube des trophées, **non répertoriée**.

- Pas encore arrivée : « Une vidéo est encore en cours d'envoi ». Validez maintenant, et elle s'ajoutera au
  trophée sans que vous l'ayez vue ; attendez si vous voulez la regarder.
- Refuser la demande, annuler l'étape ou accepter une nouvelle vidéo efface l'ancienne de la chaîne. Le fichier
  du joueur, lui, n'est jamais touché.
- Limites : 12 heures par vidéo, 10 vidéos par joueur et par jour, 100 par jour pour tout le monde (YouTube).
- YouTube peut fermer ou effacer une vidéo : téléchargez la chaîne une ou deux fois par an avec Google Takeout.

Les clés sont sur le NAS, jamais dans le launcher (runbook du gestionnaire). Sans elles, le champ « Vidéo »
n'apparaît pas.

## Accorder sans demande, ou à plusieurs

*Joueurs → Accorder à plusieurs joueurs* : le trophée, l'étape, les joueurs, la date et, si vous en avez
une, la photo de groupe (une capture déjà sur le serveur, ou une des vôtres, envoyée au moment du choix). Sans photo, le trophée montre l'icône ; le
joueur pourra en proposer une plus tard.

## Corriger

*Joueurs* → le joueur : changer la date ou la photo d'une étape, ou l'annuler. Annuler une étape retire le
trophée jusqu'à une nouvelle validation. Chaque décision est notée dans l'historique.

## Les annonces Discord

Un salon, visible par tous, annonce les nouveaux défis et les trophées obtenus. *Paramètres du salon →
Intégrations → Webhooks → Nouveau webhook → Copier l'URL*, puis coller l'adresse après `DISCORD_TROPHEES=`
dans le `.env` du gestionnaire, sur le NAS, et le redémarrer (runbook du gestionnaire, §5).

Les demandes et les propositions ne passent pas par Discord : les pastilles du launcher les signalent.

Une adresse de webhook est un secret : jamais dans un message, un dépôt ou une capture. Ligne vide : pas
d'annonce, tout le reste marche.

## Sur le Steam Deck

Onglet *Trophées* de NieRDeck, les cinq parties du launcher (L2 / R2). *Chez les autres* : A ouvre un
joueur, B revient à la liste. Une coupe marque les trophées obtenus par le joueur. On y propose un trophée au clavier virtuel, on
demande une validation avec ses captures (STEAM + R1 pendant une partie), on valide celles de ses trophées,
on archive. Restent sur PC : le cadre de la photo, la recherche et l'écran *Admin*.

## Refaire les images de l'aide

Les 8 images sont dans `src/assets/aide/` (WebP, 128 Ko en tout). À refaire quand un écran montré change.
Elles viennent de la version de test : joueurs, jeux et photos inventés, jamais les vrais.

1. Ouvrir la version de test avec l'inspecteur, sous Linux, en thème clair et en fenêtre de départ
   (1440 px). La reconstruire avant si l'écran vient de changer (`construire.py`) :
   `WEBKIT_INSPECTOR_HTTP_SERVER=127.0.0.1:9333 python3 scripts/version-de-test/lancer.py`
2. `node scripts/version-de-test/aide.mjs` (30 s, demande `ffmpeg`). Il remet le faux serveur à zéro, ouvre
   chaque écran, dessine les cadres et les numéros, et remplace les images.
3. Les regarder toutes. Un numéro a changé de sens : corriger aussi son texte dans
   `src/components/TrophyHelp.tsx`.
4. Reconstruire et relire l'aide dans le launcher.

## En cas de problème

- Côté joueur : [runbook.md](runbook.md), « Une demande de trophée ne part pas ».
- Côté serveur, fichiers et réparation : runbook du gestionnaire, §22.
