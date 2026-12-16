-- Comptes : 'author' pour vous deux, 'visitor' pour les invités (étape 4).
CREATE TABLE users (
    id            INTEGER PRIMARY KEY,
    username      TEXT    NOT NULL UNIQUE COLLATE NOCASE,
    display_name  TEXT    NOT NULL,
    password_hash TEXT    NOT NULL,
    role          TEXT    NOT NULL CHECK (role IN ('author', 'visitor')),
    created_at    INTEGER NOT NULL
);

-- Un « appareil » = un jeton de connexion longue durée (un téléphone, un navigateur...).
-- On ne stocke que l'empreinte SHA-256 du jeton, jamais le jeton lui-même.
CREATE TABLE devices (
    id           INTEGER PRIMARY KEY,
    user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name         TEXT    NOT NULL,
    token_hash   TEXT    NOT NULL UNIQUE,
    created_at   INTEGER NOT NULL,
    last_used_at INTEGER,
    revoked_at   INTEGER
);
CREATE INDEX devices_user ON devices(user_id);

-- Positions GPS. client_id est un UUID généré par le téléphone : renvoyer
-- deux fois le même point (réseau capricieux) ne crée pas de doublon.
CREATE TABLE points (
    id          INTEGER PRIMARY KEY,
    client_id   TEXT    NOT NULL UNIQUE,
    user_id     INTEGER NOT NULL REFERENCES users(id),
    device_id   INTEGER REFERENCES devices(id),
    recorded_at INTEGER NOT NULL, -- millisecondes depuis l'époque Unix (UTC)
    lat         REAL    NOT NULL,
    lon         REAL    NOT NULL,
    accuracy    REAL,
    altitude    REAL,
    speed       REAL,
    bearing     REAL,
    received_at INTEGER NOT NULL
);
CREATE INDEX points_recorded_at ON points(recorded_at);

-- Zones floues : les points situés dans ces cercles ne sont jamais publiés.
CREATE TABLE privacy_zones (
    id       INTEGER PRIMARY KEY,
    label    TEXT    NOT NULL,
    lat      REAL    NOT NULL,
    lon      REAL    NOT NULL,
    radius_m REAL    NOT NULL
);
