-- Étape 4 : invitations, commentaires et messages.

-- Un compte bloqué ne peut plus se connecter et ses commentaires sont masqués.
ALTER TABLE users ADD COLUMN disabled_at INTEGER;

-- Lien à usage unique. Sans user_id : crée un compte invité.
-- Avec user_id : choisit un nouveau mot de passe pour ce compte (pas d'e-mail,
-- c'est vous qui envoyez le lien). Seule l'empreinte du jeton est stockée.
CREATE TABLE invitations (
    id         INTEGER PRIMARY KEY,
    token_hash TEXT    NOT NULL UNIQUE,
    created_by INTEGER NOT NULL REFERENCES users (id),
    note       TEXT    NOT NULL DEFAULT '',
    user_id    INTEGER REFERENCES users (id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    used_at    INTEGER,
    used_by    INTEGER REFERENCES users (id) ON DELETE SET NULL,
    revoked_at INTEGER
);

-- Commentaires publics sous les posts.
CREATE TABLE comments (
    id         INTEGER PRIMARY KEY,
    post_id    INTEGER NOT NULL REFERENCES posts (id) ON DELETE CASCADE,
    user_id    INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    body       TEXT    NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX comments_post ON comments (post_id, created_at);

-- Messages privés : une conversation par invité, lue par vous deux.
-- read_at : lu par le destinataire (l'invité, ou l'un de vous deux).
CREATE TABLE messages (
    id         INTEGER PRIMARY KEY,
    visitor_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    sender_id  INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    body       TEXT    NOT NULL,
    created_at INTEGER NOT NULL,
    read_at    INTEGER
);
CREATE INDEX messages_visitor ON messages (visitor_id, created_at);
