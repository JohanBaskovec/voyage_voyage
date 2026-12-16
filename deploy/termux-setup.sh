#!/usr/bin/env bash
# Installation complète depuis un téléphone (Termux) ou n'importe quel
# ordinateur : crée la clé de déploiement, prépare le VPS, enregistre les
# secrets dans GitHub et lance le premier déploiement.
#
# À lancer depuis le dossier du dépôt cloné :
#
#   bash deploy/termux-setup.sh utilisateur@mon-vps
#
# (« mon-vps » peut être un nom, une IP ou un alias de ~/.ssh/config.)
# Prérequis dans Termux : pkg install git openssh gh && gh auth login
set -euo pipefail

die() { echo "Erreur : $*" >&2; exit 1; }

TARGET="${1:-}"
[ -n "$TARGET" ] || die "usage : bash deploy/termux-setup.sh utilisateur@mon-vps"
[ -f deploy/setup-vps.sh ] || die "lancez ce script depuis le dossier du dépôt"
for cmd in ssh scp ssh-keygen gh; do
    command -v "$cmd" >/dev/null || die "commande « $cmd » manquante (pkg install openssh gh)"
done
gh auth status >/dev/null 2>&1 || die "connectez d'abord gh à GitHub : gh auth login"

# Nom d'hôte et port réels (résout les alias de ~/.ssh/config).
HOST=$(ssh -G "$TARGET" | awk '$1 == "hostname" { print $2; exit }')
PORT=$(ssh -G "$TARGET" | awk '$1 == "port" { print $2; exit }')
if [ -z "$HOST" ] || [ -z "$PORT" ]; then
    die "impossible de lire la configuration SSH de $TARGET"
fi
echo "==> VPS : $HOST (port $PORT)"

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
ssh-keygen -q -t ed25519 -N "" -C github-actions-voyage -f "$WORK/deploy_key"

echo "==> Copie du script d'installation sur le VPS"
REMOTE_DIR="voyage-setup-$$"
# shellcheck disable=SC2029 # le nom du dossier est choisi ici, côté téléphone
ssh "$TARGET" "mkdir -p $REMOTE_DIR"
scp -q deploy/setup-vps.sh "$WORK/deploy_key.pub" "$TARGET:$REMOTE_DIR/"

echo "==> Installation sur le VPS (sudo peut demander votre mot de passe)"
ssh -t "$TARGET" "sudo bash $REMOTE_DIR/setup-vps.sh \"\$(cat $REMOTE_DIR/deploy_key.pub)\" --auto; status=\$?; rm -rf $REMOTE_DIR; exit \$status"

HOST_KEY=$(ssh "$TARGET" "cut -d' ' -f1,2 /etc/ssh/ssh_host_ed25519_key.pub")
case "$HOST_KEY" in
    ssh-ed25519\ *) ;;
    *) die "empreinte SSH du VPS introuvable" ;;
esac

# GitHub Actions n'a pas d'IPv6 : on enregistre l'adresse IPv4 du VPS.
IPV4=$(ssh "$TARGET" "ip -4 -o addr show scope global | awk '{ split(\$4, a, \"/\"); print a[1]; exit }'")
case "$IPV4" in
    *.*.*.*) HOST="$IPV4" ;;
    *) echo "Attention : adresse IPv4 du VPS introuvable, on garde $HOST" >&2 ;;
esac

echo "==> Secrets GitHub (VPS : $HOST)"
gh secret set VPS_HOST --body "$HOST"
gh secret set VPS_SSH_PORT --body "$PORT"
gh secret set VPS_HOST_KEY --body "$HOST_KEY"
gh secret set VPS_SSH_KEY < "$WORK/deploy_key"

echo "==> Lancement du premier déploiement"
gh workflow run backend.yml
sleep 5
echo
echo "Suivez le déploiement avec : gh run watch"
echo "La clé de déploiement n'existe plus que dans GitHub. Si besoin, relancez ce script pour en créer une nouvelle."
