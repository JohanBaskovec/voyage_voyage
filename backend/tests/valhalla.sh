#!/usr/bin/env bash
# Lance Valhalla (recalage du tracé sur les chemins) pour les tests de
# tests/matching.rs, avec la carte du Liechtenstein que Valhalla utilise pour
# ses propres tests (1,3 Mo, tuiles prêtes en quelques secondes).
#
#   eval "$(tests/valhalla.sh)"   # exporte VOYAGE_TEST_VALHALLA
#   cargo test
#
# Sans VOYAGE_TEST_VALHALLA, ces tests sont sautés. Besoin de Docker.
set -euo pipefail
# Seule la ligne `export` va sur la sortie standard ; le reste, sur stderr.
exec 3>&1 1>&2

# Valhalla 3.9.3, épinglé : même version que sur le VPS.
IMAGE=ghcr.io/valhalla/valhalla@sha256:7fde004ee14a6bcb56f0b0fb15ddf630830436af553528f8bf4206cc4ffb281d
PBF_URL=https://raw.githubusercontent.com/valhalla/valhalla/02dd252e7f29799b61a7b84be945aeda1b483ab2/test/data/liechtenstein-latest.osm.pbf
PBF_SHA256=b8b6c7f2122bd46a65b1d1c669b47c20df4f784a501ace3221d5ea6053121ecc
DIR=${VALHALLA_TEST_DIR:-${RUNNER_TEMP:-/tmp}/voyage-valhalla}
PORT=${VALHALLA_TEST_PORT:-8002}
NAME=voyage-test-valhalla

mkdir -p "$DIR"
cd "$DIR"
check() { echo "$PBF_SHA256  map.osm.pbf" | sha256sum --check --status; }
if ! check 2>/dev/null; then
    curl -fsSL --retry 3 -o map.osm.pbf "$PBF_URL"
    check || { echo "carte de test inattendue" >&2; exit 1; }
fi

run() { docker run --rm -u "$(id -u):$(id -g)" -v "$DIR:/data" "$IMAGE" "$@"; }
if [ ! -s tiles.tar ]; then
    rm -rf tiles
    run valhalla_build_config --mjolnir-tile-dir /data/tiles \
        --mjolnir-tile-extract /data/tiles.tar >valhalla.json
    run valhalla_build_tiles -c /data/valhalla.json /data/map.osm.pbf
    run valhalla_build_extract -c /data/valhalla.json
fi

docker rm -f "$NAME" >/dev/null 2>&1 || true
docker run -d --name "$NAME" -p "127.0.0.1:$PORT:8002" -v "$DIR:/data:ro" \
    "$IMAGE" valhalla_service /data/valhalla.json 1 >/dev/null
for _ in $(seq 60); do
    if curl -fs "http://127.0.0.1:$PORT/status" >/dev/null; then
        echo "export VOYAGE_TEST_VALHALLA=http://127.0.0.1:$PORT" >&3
        exit 0
    fi
    sleep 1
done
docker logs "$NAME"
exit 1
