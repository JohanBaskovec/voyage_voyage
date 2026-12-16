-- Posts placés sur la carte : texte en Markdown et photos.
CREATE TABLE posts (
    id          INTEGER PRIMARY KEY,
    -- Identifiant choisi par l'appli : renvoyer le même post le met à jour.
    client_id   TEXT NOT NULL UNIQUE,
    user_id     INTEGER NOT NULL REFERENCES users (id),
    title       TEXT NOT NULL DEFAULT '',
    body        TEXT NOT NULL DEFAULT '',
    lat         REAL NOT NULL,
    lon         REAL NOT NULL,
    -- Moment raconté par le post (ms) : le délai de publication part de là.
    happened_at INTEGER NOT NULL,
    -- 1 : publié sans attendre le délai.
    publish_now INTEGER NOT NULL DEFAULT 0,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);
CREATE INDEX posts_happened_at ON posts (happened_at);

CREATE TABLE photos (
    id         INTEGER PRIMARY KEY,
    client_id  TEXT NOT NULL UNIQUE,
    user_id    INTEGER NOT NULL REFERENCES users (id),
    -- NULL : photo envoyée mais pas (ou plus) rattachée à un post.
    post_id    INTEGER REFERENCES posts (id) ON DELETE SET NULL,
    position   INTEGER NOT NULL DEFAULT 0,
    caption    TEXT NOT NULL DEFAULT '',
    -- Nom aléatoire des fichiers <file>.jpg et <file>-s.jpg (vignette).
    file       TEXT NOT NULL UNIQUE,
    width      INTEGER NOT NULL,
    height     INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX photos_post ON photos (post_id, position);
