# Le serveur sur le VPS

Le VPS est configuré depuis un dépôt à part,
[JohanBaskovec/server](https://github.com/JohanBaskovec/server) : le service
(`etc/systemd/system/voyage.service`), ses réglages (`etc/voyage/voyage.env`),
nginx et la commande `voyage-admin`. Il s'installe avec `server-config`.

## Mettre une nouvelle version en ligne

GitHub n'a aucun accès au VPS : c'est le VPS qui va chercher le programme.

1. Poussez ou fusionnez sur la branche `dev`. GitHub lance les tests et, s'ils
   passent, compile le serveur, publie une preuve signée qu'il l'a compilé
   depuis ce commit, puis le met dans la release `dev-build`
   ([`.github/workflows/dev.yml`](../.github/workflows/dev.yml)).
2. Quelques minutes plus tard, le VPS le télécharge, vérifie la preuve et le
   garde de côté (`dev-update`). Rien n'est encore en ligne.
3. Quand vous le décidez, copiez `dev` sur `main` sans nouveau commit :

   ```bash
   git fetch && git push origin origin/dev:main
   ```

4. Puis, sur le VPS :

   ```bash
   sudo deploy-live voyage
   ```

   Il vérifie de nouveau la preuve de GitHub, essaie la nouvelle version sur
   une copie de la base (sans réseau), sauvegarde la base et l'ancien
   programme, installe, et vérifie que le site répond. Sinon, il remet
   l'ancienne version. Voir `docs/live.md` du dépôt `server`.

## Vos deux comptes

Le mot de passe est demandé au clavier (10 caractères minimum) :

```bash
sudo voyage-admin user add johan --display-name Johan
sudo voyage-admin user add <identifiant> --display-name <Prénom>
sudo voyage-admin user list
```

Pour changer un mot de passe (ce qui déconnecte tous les appareils du compte) :

```bash
sudo voyage-admin user passwd johan
```

## Zones floues

Les positions situées dans une zone floue ne sont jamais publiées. C'est
pratique pour le domicile ou pour les amis qui vous hébergent :

```bash
sudo voyage-admin zone add "Chez Mamie" --lat 45.7640 --lon 4.8357 --radius 500
sudo voyage-admin zone list
sudo voyage-admin zone remove 1
```

## Sauvegardes

- Chaque nuit, à l'heure `VOYAGE_BACKUP_HOUR_UTC` (2 h UTC par défaut), le
  serveur écrit une copie propre de la base dans `/var/lib/voyage/backups/`.
  Il en garde 7. Une copie est aussi faite avant chaque mise à jour.
- Réglez cette heure un peu **avant** la sauvegarde de votre hébergeur. Sa
  copie du disque contiendra alors toujours une version saine de la base.
- Sauvegarde immédiate : `sudo voyage-admin backup`.
- Les photos sont des fichiers à part, dans `/var/lib/voyage/media/` (jamais
  modifiés une fois écrits) : la copie quotidienne de l'hébergeur les couvre,
  et pour une copie chez vous, `rsync` de ce dossier suffit.

Pour restaurer, arrêtez le service (`sudo systemctl stop voyage`), remplacez
`/var/lib/voyage/voyage.sqlite` par une sauvegarde, supprimez
`voyage.sqlite-wal` et `voyage.sqlite-shm` s'ils existent, puis relancez le
service (`sudo systemctl start voyage`).

## Changer la configuration

Le fichier `/etc/voyage/voyage.env` (titre, heure de sauvegarde, délai de
publication par défaut...) vient du dépôt `server` : modifiez-le là, installez-le
avec `sudo server-config install /etc/voyage/voyage.env`, puis lancez
`sudo systemctl restart voyage`. Le
délai réglé depuis l'appli passe avant celui de ce fichier.

## En cas de souci

```bash
sudo systemctl status voyage
sudo journalctl -u voyage -f
```

Si `deploy-live voyage` échoue, il affiche les dernières lignes du journal de
l'essai, remet l'ancienne version si besoin, et dit ce qui s'est passé.
