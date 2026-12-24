# Trophées : mode d'emploi

Un trophée est un défi que vous lancez à vos amis. Vous seul en créez et en accordez. Chaque trophée
obtenu porte la photo du moment. Aucun rapport avec les succès RetroAchievements (onglet Succès).

Tout se fait dans *Fiches → Trophées*, **depuis la maison** (ailleurs : consultation seulement).

## Créer un trophée

1. *Trophées → Nouveau trophée* : le jeu, un titre, une description.
2. Un seul défi : rien d'autre à faire. Plusieurs : *Découper en étapes*, une ligne par étape.
3. *Enregistrer*. Il apparaît aussitôt chez tout le monde.

**Plusieurs trophées qui se ressemblent** (les cartes Zombies) : *Dupliquer*, changer le titre,
enregistrer. Les flèches règlent l'ordre affiché.

**Modifier** : ceux qui l'ont le gardent, même si vous ajoutez une étape. **Archiver** : il n'est plus
proposé, mais reste dans les albums. Il se remet en service depuis *Archivés*. Rien ne se supprime.

## Répondre à une demande

Le nombre sur l'onglet est celui des étapes à valider. Dans *Demandes* : regardez la photo (un clic
l'agrandit), corrigez la date si besoin, ajoutez un message si vous voulez, puis *Valider* ou *Refuser*.

- Le joueur voit votre réponse au prochain affichage. Refusé, il peut renvoyer une photo.
- Tant que ce n'est pas validé, les autres joueurs ne savent rien de la demande. La photo, elle, reste
  visible dans l'onglet Screenshots du jeu, comme toute capture.
- « Nouvelle photo » : le joueur a déjà l'étape et veut changer d'image. L'ancienne reste en attendant.

## Accorder sans demande, ou à plusieurs

*Joueurs → Accorder à plusieurs joueurs* : le trophée, l'étape, les joueurs, la date et, si vous en avez
une, la photo de groupe (n'importe quelle capture du jeu). Sans photo, le trophée montre l'icône ; le
joueur pourra en proposer une plus tard.

## Corriger

*Joueurs* → le joueur : changer la date ou la photo d'une étape, ou l'annuler. Annuler une étape retire le
trophée jusqu'à une nouvelle validation. Chaque décision est notée dans l'historique, sous *Demandes*.

## Les annonces Discord

Un salon, visible par tous, annonce les trophées obtenus : « … a obtenu … ». *Paramètres du salon →
Intégrations → Webhooks → Nouveau webhook → Copier l'URL*, puis coller l'adresse après `DISCORD_TROPHEES=`
dans le `.env` du gestionnaire, sur le NAS, et le redémarrer (runbook du gestionnaire, §5).

Les demandes ne passent pas par Discord : le compteur sur *Fiches* les signale dans le launcher.

Une adresse de webhook est un secret : jamais dans un message, un dépôt ou une capture. Ligne vide : pas
d'annonce, tout le reste marche.

## L'activité, en bas de l'onglet

- **Derniers avis** : les 5 derniers avis publics de l'onglet Communauté. Un avis écrit, modifié ou
  supprimé met jusqu'à 30 minutes pour changer ici.
- **Derniers jeux** : les 3 derniers jeux de chaque joueur, avec son temps de jeu total. « Masquer mes
  statistiques » et « Apparaître hors ligne » retirent les jeux du joueur, pas ses trophées ni ses avis.

## Sur le Steam Deck

Onglet *Farfa project → Trophées*, et la page de chaque jeu. *Demander la validation* propose vos captures
du jeu (STEAM + R1 pendant une partie). Le commentaire, le recadrage et la gestion se font sur PC.
« Derniers avis » et « Derniers jeux » sont en bas de la liste ; A sur une ligne ouvre la page du jeu.

## En cas de problème

- Côté joueur : [runbook.md](runbook.md), « Une demande de trophée ne part pas ».
- Côté serveur, fichiers et réparation : runbook du gestionnaire, §22.
