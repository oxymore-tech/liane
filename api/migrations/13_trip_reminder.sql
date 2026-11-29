-- Rappel envoyé au conducteur et aux passagers à l'ouverture des gestes, une seule fois par trajet.
ALTER TABLE trip ADD COLUMN reminded_at TIMESTAMPTZ;
