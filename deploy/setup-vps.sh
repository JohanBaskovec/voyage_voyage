#!/usr/bin/env bash
# Préparation du VPS (Debian 13) pour Voyage Voyage. À lancer une fois en root :
#
#   sudo bash setup-vps.sh "ssh-ed25519 AAAA... github-actions-voyage"
#
# (deploy/termux-setup.sh le lance pour vous, avec l'option --auto.)
#
# L'argument est la clé SSH *publique* utilisée par GitHub Actions pour
# déployer. On peut relancer le script sans risque : il ne remplace jamais
# /etc/voyage/voyage.env ni les données.
#
# Ce script ne touche pas au serveur web (Caddy, Nginx...) : voir README.md.
set -euo pipefail

PORT=8471   # port local du serveur, derrière le serveur web

die() { echo "Erreur : $*" >&2; exit 1; }

[ "$(id -u)" = 0 ] || die "à lancer en root (sudo bash setup-vps.sh ...)"
PUBKEY="${1:-}"
AUTO="${2:-}"
case "$PUBKEY" in
    ssh-ed25519\ *|ssh-rsa\ *|ecdsa-sha2-*) ;;
    *) die "donnez la clé publique de déploiement en argument (contenu du fichier .pub)" ;;
esac
case "$PUBKEY" in
    *$'\n'*|*\"*) die "clé publique invalide" ;;
esac

echo "==> Paquets nécessaires"
missing=()
for pkg in sudo curl; do
    command -v "$pkg" >/dev/null || missing+=("$pkg")
done
if [ ${#missing[@]} -gt 0 ]; then
    apt-get update -q && apt-get install -y -q "${missing[@]}"
fi

echo "==> Utilisateur système « voyage » et dossiers"
id voyage >/dev/null 2>&1 ||
    useradd --system --home-dir /var/lib/voyage --shell /usr/sbin/nologin voyage
install -d -o voyage -g voyage -m 750 /var/lib/voyage
install -d -m 755 /etc/voyage

if [ ! -f /etc/voyage/voyage.env ]; then
    echo "==> Configuration /etc/voyage/voyage.env"
    cat > /etc/voyage/voyage.env <<EOF
VOYAGE_DATA_DIR=/var/lib/voyage
VOYAGE_BIND=127.0.0.1:$PORT
VOYAGE_BASE_URL=https://voyage.johanbaskovec.fr
VOYAGE_SITE_TITLE="Voyage Voyage"
VOYAGE_PUBLIC_DELAY_HOURS=48
VOYAGE_TIMEZONE=Europe/Paris
# Le serveur web est devant : on lit l'IP du visiteur dans X-Forwarded-For.
VOYAGE_TRUST_PROXY=true
# Sauvegarde quotidienne de la base (heure UTC), un peu avant celle de l'hébergeur.
VOYAGE_BACKUP_HOUR_UTC=2
VOYAGE_BACKUP_KEEP=7
RUST_LOG=voyage=info,tower_http=warn
EOF
    chmod 644 /etc/voyage/voyage.env
else
    echo "==> /etc/voyage/voyage.env existe déjà : inchangé"
fi

echo "==> Service systemd"
cat > /etc/systemd/system/voyage.service <<'EOF'
[Unit]
Description=Voyage Voyage (carnet de voyage)
After=network-online.target
Wants=network-online.target

[Service]
User=voyage
Group=voyage
EnvironmentFile=/etc/voyage/voyage.env
ExecStart=/usr/local/bin/voyage serve
Restart=always
RestartSec=3

# Durcissement : le service ne peut écrire que dans son dossier de données.
NoNewPrivileges=true
ProtectSystem=strict
ProtectHome=true
PrivateTmp=true
PrivateDevices=true
ProtectKernelTunables=true
ProtectKernelModules=true
ProtectControlGroups=true
RestrictSUIDSGID=true
LockPersonality=true
ReadWritePaths=/var/lib/voyage

[Install]
WantedBy=multi-user.target
EOF
systemctl daemon-reload
systemctl enable voyage.service >/dev/null

echo "==> Commande d'administration voyage-admin"
cat > /usr/local/bin/voyage-admin <<'EOF'
#!/bin/sh
# Lance une commande du serveur avec la bonne configuration, ex. :
#   sudo voyage-admin user add johan --display-name Johan
set -eu
[ "$(id -u)" = 0 ] || { echo "Utilisez : sudo voyage-admin $*" >&2; exit 1; }
set -a
. /etc/voyage/voyage.env
set +a
exec runuser -u voyage -- /usr/local/bin/voyage "$@"
EOF
chmod 755 /usr/local/bin/voyage-admin

echo "==> Script de déploiement /usr/local/sbin/voyage-deploy"
cat > /usr/local/sbin/voyage-deploy <<'EOF'
#!/bin/sh
# Reçoit le nouveau binaire sur l'entrée standard, l'installe et redémarre
# le service. En cas d'échec du démarrage, l'ancienne version est remise.
# Appelé par GitHub Actions via SSH (clé limitée à cette seule commande).
set -eu
BIN=/usr/local/bin/voyage
ENV_FILE=/etc/voyage/voyage.env

TMP=$(mktemp /usr/local/bin/.voyage.XXXXXX)
trap 'rm -f "$TMP"' EXIT
cat > "$TMP"

size=$(wc -c < "$TMP")
magic=$(head -c 4 "$TMP" | od -An -tx1 | tr -d ' \n')
if [ "$size" -lt 1000000 ] || [ "$magic" != "7f454c46" ]; then
    echo "Fichier reçu invalide ($size octets) : déploiement annulé." >&2
    exit 1
fi
chmod 755 "$TMP"

# Sauvegarde de la base avant une éventuelle migration.
if [ -x "$BIN" ] && [ -f /var/lib/voyage/voyage.sqlite ]; then
    /usr/local/bin/voyage-admin backup || echo "Attention : sauvegarde avant déploiement impossible." >&2
fi

[ -x "$BIN" ] && cp -p "$BIN" "$BIN.prev"
mv "$TMP" "$BIN"
trap - EXIT
systemctl restart voyage

BIND=$(sed -n 's/^VOYAGE_BIND=//p' "$ENV_FILE" | tr -d '"')
i=0
while [ $i -lt 20 ]; do
    if curl -fsS "http://$BIND/healthz" >/dev/null 2>&1; then
        echo "Déployé : $("$BIN" --version)"
        exit 0
    fi
    i=$((i + 1))
    sleep 1
done

echo "Le serveur ne répond pas après le déploiement." >&2
journalctl -u voyage -n 30 --no-pager >&2 || true
if [ -x "$BIN.prev" ]; then
    echo "Retour à la version précédente." >&2
    mv "$BIN.prev" "$BIN"
    systemctl restart voyage
fi
exit 1
EOF
chmod 755 /usr/local/sbin/voyage-deploy

echo "==> Utilisateur de déploiement « voyage-deploy »"
id voyage-deploy >/dev/null 2>&1 ||
    useradd --create-home --shell /bin/sh voyage-deploy
install -d -o voyage-deploy -g voyage-deploy -m 700 /home/voyage-deploy/.ssh
# La clé ne peut lancer QUE le script de déploiement : pas de shell, pas de tunnel.
printf 'restrict,command="sudo -n /usr/local/sbin/voyage-deploy" %s\n' "$PUBKEY" \
    > /home/voyage-deploy/.ssh/authorized_keys
chown voyage-deploy:voyage-deploy /home/voyage-deploy/.ssh/authorized_keys
chmod 600 /home/voyage-deploy/.ssh/authorized_keys

cat > /etc/sudoers.d/voyage-deploy <<'EOF'
voyage-deploy ALL=(root) NOPASSWD: /usr/local/sbin/voyage-deploy ""
EOF
chmod 440 /etc/sudoers.d/voyage-deploy
visudo -cf /etc/sudoers.d/voyage-deploy >/dev/null || {
    rm -f /etc/sudoers.d/voyage-deploy
    die "règle sudo invalide"
}

SSH_PORT=$(sshd -T 2>/dev/null | awk '$1 == "port" { print $2; exit }' || true)
HOST_KEY=$(cut -d' ' -f1,2 /etc/ssh/ssh_host_ed25519_key.pub 2>/dev/null ||
    echo "(introuvable : cat /etc/ssh/ssh_host_ed25519_key.pub)")

if [ "$AUTO" = "--auto" ]; then
    echo "==> VPS prêt."
    exit 0
fi

cat <<EOF

C'est prêt. Ajoutez maintenant ces secrets dans GitHub
(dépôt → Settings → Secrets and variables → Actions → New repository secret) :

  VPS_HOST       le nom ou l'IP que vous utilisez pour vous connecter en SSH
  VPS_SSH_PORT   ${SSH_PORT:-22}
  VPS_HOST_KEY   $HOST_KEY
  VPS_SSH_KEY    le contenu du fichier de clé PRIVÉE (sans .pub)

Puis lancez le workflow « Backend » depuis l'onglet Actions, et configurez
votre serveur web (voir deploy/README.md).
EOF
