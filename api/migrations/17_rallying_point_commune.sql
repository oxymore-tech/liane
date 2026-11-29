-- Commune de chaque point : son code INSEE quand elle est reconnue, et la clé qui regroupe les points
-- d'une même commune (code INSEE, sinon code postal et nom normalisé). Remplies par l'API comme
-- city_population ; un point sans clé reste seul.
ALTER TABLE rallying_point ADD COLUMN city_insee VARCHAR(5);
ALTER TABLE rallying_point ADD COLUMN commune_key VARCHAR(120);

CREATE INDEX rallying_point_commune_key_idx ON rallying_point (commune_key);
