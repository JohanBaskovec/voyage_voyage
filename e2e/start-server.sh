#!/usr/bin/env bash
# Lance un serveur de test vierge pour les tests du site : base neuve dans
# un dossier temporaire, deux comptes auteurs. Utilisé par playwright.config.js
# et par la CI de l'appli (test de contrat).
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
bin="${VOYAGE_BIN:-$here/../backend/target/debug/voyage}"
port="${VOYAGE_TEST_PORT:-8099}"
data="$(mktemp -d)"
trap 'rm -rf "$data"' EXIT

export VOYAGE_DATA_DIR="$data"
export VOYAGE_BIND="127.0.0.1:$port"
export VOYAGE_BASE_URL="http://127.0.0.1:$port"
export VOYAGE_PUBLIC_DELAY_HOURS=48

echo "un mot de passe solide" | "$bin" user add johan --display-name Johan --password-stdin
echo "un mot de passe solide" | "$bin" user add lea --display-name Léa --password-stdin

"$bin" serve
