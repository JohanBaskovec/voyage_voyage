-- Vidéos courtes : rangées avec les photos (même ordre, même légende).
-- Pour une vidéo, <file>.jpg est l'image d'aperçu et <file>.mp4 la vidéo.
ALTER TABLE photos ADD COLUMN kind TEXT NOT NULL DEFAULT 'photo' CHECK (kind IN ('photo', 'video'));
ALTER TABLE photos ADD COLUMN duration_ms INTEGER;
