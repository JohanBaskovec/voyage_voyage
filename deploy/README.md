# Installer le serveur sur le VPS

Le serveur se déploie tout seul depuis GitHub Actions. Une fois l'installation
ci-dessous faite, chaque modification du serveur sur la branche principale est
testée, compilée, envoyée sur le VPS et redémarrée. Si la nouvelle version ne
démarre pas, l'ancienne est remise automatiquement, et la base est
sauvegardée avant chaque mise à jour.

Ce guide est écrit pour Debian 13 en amd64. Le déploiement ne touche jamais à
la configuration de votre serveur web ni aux autres sites du VPS.

## Méthode rapide : un seul script (Termux ou ordinateur)

Depuis un téléphone Android avec [Termux](https://termux.dev), ou depuis
n'importe quel ordinateur Linux ou macOS :

```bash
pkg install git openssh gh          # dans Termux uniquement
gh auth login                       # GitHub.com → HTTPS → navigateur
gh repo clone JohanBaskovec/voyage_voyage
cd voyage_voyage
bash deploy/termux-setup.sh utilisateur@mon-vps
```

Remplacez `utilisateur@mon-vps` par ce que vous tapez d'habitude après
`ssh`. Le script crée la clé de déploiement, prépare le VPS (sudo vous
demandera peut-être votre mot de passe), enregistre les quatre secrets dans
GitHub et lance le premier déploiement. Suivez-le avec `gh run watch`.

La clé de déploiement n'est gardée que dans GitHub : inutile de la
sauvegarder. Si besoin, relancez simplement le script.

Passez ensuite directement à l'**étape 5** (serveur web).

## Méthode manuelle

### 1. Créer la clé de déploiement (sur votre ordinateur)

```bash
ssh-keygen -t ed25519 -N "" -C github-actions-voyage -f voyage-deploy-key
```

Cette commande crée deux fichiers : `voyage-deploy-key` (clé **privée**, pour
GitHub) et `voyage-deploy-key.pub` (clé publique, pour le VPS). Sur le VPS,
cette clé ne pourra faire qu'une chose : installer une nouvelle version de
Voyage. Pas de shell, pas de tunnel, pas d'autre commande.

### 2. Préparer le VPS

Copiez le script et la clé publique sur le VPS (remplacez `mon-vps` par votre
connexion SSH habituelle) :

```bash
scp deploy/setup-vps.sh voyage-deploy-key.pub mon-vps:
```

Puis, sur le VPS :

```bash
sudo bash setup-vps.sh "$(cat voyage-deploy-key.pub)"
```

Le script installe le service `voyage` (sans le démarrer), la configuration
`/etc/voyage/voyage.env`, la commande `voyage-admin` et l'utilisateur
`voyage-deploy`. À la fin, il affiche les secrets à ajouter dans GitHub. Vous
pouvez le relancer sans risque : il ne remplace ni la configuration ni les
données.

Le serveur écoute sur `127.0.0.1:8471`. Si ce port est déjà pris, changez
`VOYAGE_BIND` dans `/etc/voyage/voyage.env`, ainsi que le port dans la
configuration du serveur web (étape 5).

### 3. Ajouter les secrets dans GitHub

Dans le dépôt, allez dans *Settings → Secrets and variables → Actions → New
repository secret* :

| Secret | Valeur |
|---|---|
| `VPS_HOST` | le nom ou l'IP que vous utilisez pour SSH |
| `VPS_SSH_PORT` | le port SSH, affiché par le script |
| `VPS_HOST_KEY` | l'empreinte du serveur, affichée par le script (`ssh-ed25519 AAAA…`) |
| `VPS_SSH_KEY` | tout le contenu du fichier `voyage-deploy-key` (clé privée) |

Supprimez ensuite les deux fichiers de votre ordinateur et du VPS : inutile de
garder la clé, il suffit d'en recréer une en cas de besoin.

### 4. Premier déploiement

Dans l'onglet **Actions**, choisissez le workflow **Backend**, puis cliquez
sur **Run workflow**. Le job `deploy` doit afficher `Déployé : voyage 0.1.0`.

Vérification sur le VPS : `curl http://127.0.0.1:8471/healthz` répond `ok`.

## 5. Brancher le site sur votre serveur web (une seule fois)

Pour savoir lequel tourne : `systemctl is-active caddy nginx apache2`.

- **Caddy** : ajoutez le bloc de [`Caddyfile`](Caddyfile) à
  `/etc/caddy/Caddyfile`, puis lancez `sudo systemctl reload caddy`. Le HTTPS
  est automatique.
- **Nginx** (le cas de ce VPS) : [`nginx.conf`](nginx.conf) suit les
  conventions des autres sous-domaines (certificat d'origine Cloudflare via
  `snippets/tls-johanbaskovec.fr.conf`, vraie IP réglée dans
  `conf.d/cloudflare-realip.conf`). Copiez-le dans
  `/etc/nginx/sites-available/voyage.johanbaskovec.fr`, puis :

  ```bash
  ln -s /etc/nginx/sites-available/voyage.johanbaskovec.fr /etc/nginx/sites-enabled/
  nginx -t && systemctl reload nginx
  ```

Le site est alors en ligne sur https://voyage.johanbaskovec.fr.

## 6. Vos deux comptes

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

Modifiez `/etc/voyage/voyage.env` (titre, heure de sauvegarde, délai de
publication par défaut...), puis lancez `sudo systemctl restart voyage`. Le
délai réglé depuis l'appli passe avant celui de ce fichier.

## En cas de souci

```bash
sudo systemctl status voyage
sudo journalctl -u voyage -f
```

Si un déploiement échoue, le journal du job `deploy` sur GitHub affiche les
dernières lignes du journal du serveur.
