#!/usr/bin/env bash
# Crée la clé de signature de l'appli et l'enregistre dans les secrets GitHub.
# À faire UNE SEULE FOIS, depuis le dossier du dépôt cloné :
#
#   bash android/signing-setup.sh
#
# Prérequis dans Termux : pkg install openssl gh && gh auth login
# (OpenSSL suffit : pas besoin d'installer Java.)
#
# Important : gardez le fichier voyage-keystore.txt et le mot de passe dans
# votre gestionnaire de mots de passe. Sans eux, impossible de publier une
# mise à jour de l'appli sans la désinstaller (et perdre les positions pas
# encore envoyées).
set -euo pipefail

die() { echo "Erreur : $*" >&2; exit 1; }
for cmd in openssl gh base64; do
    command -v "$cmd" >/dev/null || die "commande « $cmd » manquante (pkg install openssl gh)"
done
gh auth status >/dev/null 2>&1 || die "connectez d'abord gh à GitHub : gh auth login"
if gh secret list | grep -q '^VOYAGE_KEYSTORE_BASE64'; then
    die "une clé existe déjà dans GitHub. La remplacer empêcherait les mises à jour de l'appli installée."
fi

read -r -s -p "Mot de passe de la clé (12 caractères minimum) : " PASSWORD
echo
[ ${#PASSWORD} -ge 12 ] || die "mot de passe trop court"
read -r -s -p "Confirmation : " CONFIRM
echo
[ "$PASSWORD" = "$CONFIRM" ] || die "les deux mots de passe ne correspondent pas"

umask 077
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
# Clé RSA 4096 bits et certificat valable 27 ans, réunis dans un fichier
# PKCS12 (le format standard des keystores Java et Android).
openssl req -x509 -newkey rsa:4096 -sha256 -days 10000 -nodes \
    -subj "/CN=Voyage Voyage" -keyout "$WORK/key.pem" -out "$WORK/cert.pem" 2>/dev/null
PASS="$PASSWORD" openssl pkcs12 -export -name voyage \
    -inkey "$WORK/key.pem" -in "$WORK/cert.pem" \
    -out "$WORK/voyage.jks" -passout env:PASS
rm -f "$WORK/key.pem"

base64 -w0 "$WORK/voyage.jks" > "$WORK/voyage-keystore.txt"
gh secret set VOYAGE_KEYSTORE_BASE64 < "$WORK/voyage-keystore.txt"
gh secret set VOYAGE_KEYSTORE_PASSWORD --body "$PASSWORD"
gh secret set VOYAGE_KEY_ALIAS --body "voyage"
gh secret set VOYAGE_KEY_PASSWORD --body "$PASSWORD"

# Copie de sauvegarde à ranger dans le gestionnaire de mots de passe.
OUT="$HOME/voyage-keystore.txt"
if [ -d "$HOME/storage/downloads" ]; then
    OUT="$HOME/storage/downloads/voyage-keystore.txt"
fi
cp "$WORK/voyage-keystore.txt" "$OUT"

echo
echo "Clé créée et enregistrée dans GitHub."
echo "Sauvegarde : $OUT"
echo "  → Ajoutez son contenu (ou le fichier) et le mot de passe dans votre"
echo "    gestionnaire de mots de passe, puis supprimez ce fichier."
echo "Pour produire l'APK signé : gh workflow run android.yml"
