-- Dénivelé : pour chaque morceau du tracé à pied ou à vélo (identifié par une
-- empreinte de ses positions), les mètres montés et descendus, d'après
-- l'altitude du terrain donnée par Valhalla.
-- C'est un cache : il peut être vidé sans rien perdre.
CREATE TABLE piece_climbs (
    key        TEXT    PRIMARY KEY,
    up_m       REAL    NOT NULL,
    down_m     REAL    NOT NULL,
    version    INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);
