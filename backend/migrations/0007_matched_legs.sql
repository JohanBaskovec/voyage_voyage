-- Tracé qui suit les chemins : pour chaque morceau entre deux positions
-- (identifié par ses deux extrémités), le chemin trouvé par Valhalla, encodé
-- en « polyline » (précision 6), ou NULL pour une ligne droite.
-- C'est un cache : il peut être vidé sans rien perdre.
CREATE TABLE matched_legs (
    key        TEXT    PRIMARY KEY,
    path       TEXT,
    version    INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);
