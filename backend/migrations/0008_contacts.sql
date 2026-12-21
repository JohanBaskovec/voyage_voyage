-- Fiches contacts privées : visibles uniquement par les auteurs dans l'appli.
-- Jamais exposées sur le site public.

-- Suivi d'avancement d'une invitation : date de partage (case cochée dans
-- l'appli) et date du premier clic/ouverture du lien (/api/v1/join/check).
ALTER TABLE invitations ADD COLUMN shared_at INTEGER;
ALTER TABLE invitations ADD COLUMN clicked_at INTEGER;

CREATE TABLE contacts (
    id            INTEGER PRIMARY KEY,
    name          TEXT    NOT NULL,
    phone         TEXT    NOT NULL DEFAULT '',
    email         TEXT    NOT NULL DEFAULT '',
    address       TEXT    NOT NULL DEFAULT '',
    photo_file    TEXT,
    invitation_id INTEGER REFERENCES invitations (id) ON DELETE SET NULL,
    -- Conservé uniquement tant que l'invitation est en attente pour que la
    -- fiche affiche le lien dans l'appli ; effacé dès utilisation ou révocation.
    invite_token  TEXT,
    user_id       INTEGER REFERENCES users (id) ON DELETE SET NULL,
    created_by    INTEGER NOT NULL REFERENCES users (id),
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
);
CREATE INDEX contacts_name ON contacts (name COLLATE NOCASE);
CREATE UNIQUE INDEX contacts_invitation ON contacts (invitation_id) WHERE invitation_id IS NOT NULL;
CREATE UNIQUE INDEX contacts_user ON contacts (user_id) WHERE user_id IS NOT NULL;
