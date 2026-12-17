-- Activité détectée par les capteurs du téléphone quand la position a été
-- prise : 'still', 'walking', 'running', 'cycling', 'vehicle' (ou inconnue).
-- Elle aide à distinguer un vrai déplacement du bruit GPS à l'intérieur.
ALTER TABLE points ADD COLUMN activity TEXT;
