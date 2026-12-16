# Installer le serveur sur le VPS

Ces commandes sont pour Debian ou Ubuntu, sur un serveur **x86_64**. Le
serveur tourne derrière Caddy, qui s'occupe du HTTPS.

## 1. Le nom de domaine

Chez votre registraire, créez un enregistrement DNS **A** (et **AAAA** si le
VPS a une IPv6) pour `voyage.johanbaskovec.fr`, pointant vers l'IP du VPS.

## 2. Caddy

```bash
sudo apt install -y debian-keyring debian-archive-keyring apt-transport-https curl
curl -1sLf 'https://dl.cloudsmith.io/public/caddy/stable/gpg.key' | sudo gpg --dearmor -o /usr/share/keyrings/caddy-stable-archive-keyring.gpg
curl -1sLf 'https://dl.cloudsmith.io/public/caddy/stable/debian.deb.txt' | sudo tee /etc/apt/sources.list.d/caddy-stable.list
sudo apt update && sudo apt install -y caddy
```

Si Caddy sert déjà d'autres sites sur ce VPS, ajoutez le bloc de
[`Caddyfile`](Caddyfile) à votre `/etc/caddy/Caddyfile` au lieu de le
remplacer.

```bash
sudo cp deploy/Caddyfile /etc/caddy/Caddyfile
sudo systemctl reload caddy
```

## 3. Le programme

Récupérez le binaire `voyage` : sur GitHub, onglet **Actions**, workflow
**Backend**, artefact `voyage-linux-x86_64`. C'est un binaire statique, il n'a
besoin de rien d'autre.

```bash
sudo install -m 755 voyage /usr/local/bin/voyage
```

## 4. Utilisateur système, données et configuration

```bash
sudo useradd --system --home /var/lib/voyage --shell /usr/sbin/nologin voyage
sudo install -d -o voyage -g voyage -m 750 /var/lib/voyage
sudo install -d -m 755 /etc/voyage
sudo cp deploy/voyage.env.example /etc/voyage/voyage.env
sudo cp deploy/voyage.service /etc/systemd/system/voyage.service
sudo systemctl daemon-reload
sudo systemctl enable --now voyage
```

Vérification : `curl https://voyage.johanbaskovec.fr/healthz` doit répondre
`ok`.

## 5. Vos deux comptes

Le mot de passe est demandé au clavier (10 caractères minimum) :

```bash
sudo -u voyage VOYAGE_DATA_DIR=/var/lib/voyage voyage user add johan --display-name Johan
```

Faites de même pour le second compte. Pour changer un mot de passe (ce qui
déconnecte tous les appareils du compte) :

```bash
sudo -u voyage VOYAGE_DATA_DIR=/var/lib/voyage voyage user passwd johan
```

## 6. Zones floues

Les positions situées dans une zone floue ne sont jamais publiées. Pratique
pour le domicile, ou chez des amis :

```bash
sudo -u voyage VOYAGE_DATA_DIR=/var/lib/voyage voyage zone add "Chez Mamie" --lat 45.7640 --lon 4.8357 --radius 500
sudo -u voyage VOYAGE_DATA_DIR=/var/lib/voyage voyage zone list
sudo -u voyage VOYAGE_DATA_DIR=/var/lib/voyage voyage zone remove 1
```

## 7. Sauvegardes

- Chaque nuit, à l'heure `VOYAGE_BACKUP_HOUR_UTC` (2 h UTC par défaut), le
  serveur écrit une copie propre de la base dans `/var/lib/voyage/backups/`.
  Il en garde 7.
- Réglez cette heure un peu **avant** la sauvegarde de votre hébergeur. Sa
  copie du disque contiendra alors toujours une version saine de la base.
- Sauvegarde immédiate :
  `sudo -u voyage VOYAGE_DATA_DIR=/var/lib/voyage voyage backup`

Pour restaurer, arrêtez le service, remplacez
`/var/lib/voyage/voyage.sqlite` par une sauvegarde, supprimez les fichiers
`voyage.sqlite-wal` et `voyage.sqlite-shm` s'ils existent, puis relancez le
service.

## Mettre à jour

```bash
sudo install -m 755 voyage /usr/local/bin/voyage
sudo systemctl restart voyage
```

La base est mise à jour automatiquement au démarrage.

## En cas de souci

```bash
sudo systemctl status voyage
sudo journalctl -u voyage -f
```
