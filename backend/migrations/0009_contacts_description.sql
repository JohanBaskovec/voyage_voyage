-- Description libre sur une fiche contact privée (ex. lien, contexte de rencontre).
ALTER TABLE contacts ADD COLUMN description TEXT NOT NULL DEFAULT '';
