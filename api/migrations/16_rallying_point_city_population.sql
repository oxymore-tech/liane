-- Population de la commune de chaque point, pour classer les communes par importance sur les cartes.
-- Remplie par l'API à partir d'une ressource embarquée ; absente tant que la commune n'est pas reconnue.
ALTER TABLE rallying_point ADD COLUMN city_population INTEGER;

CREATE OR REPLACE FUNCTION rallying_point_display(z integer, x integer, y integer)
RETURNS bytea AS $$
    SELECT ST_AsMVT(tile, 'rallying_point_display', 4096, 'geom')
    FROM (
        SELECT
            rp.id::text AS id,
            rp.label,
            rp.kind,
            rp.city,
            rp.is_active,
            COALESCE(rp.city_population, 0) AS city_population,
            (
                SELECT COUNT(DISTINCT s.liane_id)
                FROM liane_stop s
                INNER JOIN liane l ON l.id = s.liane_id
                WHERE s.rallying_point_id = rp.id
                  AND l.is_active
            )::int AS liane_count,
            ST_AsMVTGeom(
                ST_Transform(rp.location::geometry, 3857),
                ST_TileEnvelope(z, x, y),
                4096, 64, true
            ) AS geom
        FROM rallying_point rp
        WHERE rp.location::geometry && ST_Transform(ST_TileEnvelope(z, x, y), 4326)
          AND rp.is_active = true
    ) AS tile
    WHERE geom IS NOT NULL
$$ LANGUAGE SQL STABLE PARALLEL SAFE;
