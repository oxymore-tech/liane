-- Un membre sans trajet proposé dit ce qu'il cherche ; un conducteur y répond en proposant un trajet.
-- Une demande est ouverte tant que son heure n'est pas passée, qu'elle n'est pas retirée et qu'aucun trajet n'y répond.
CREATE TABLE trip_request (
    id                  UUID PRIMARY KEY DEFAULT uuidv7(),
    liane_id            UUID NOT NULL REFERENCES liane(id) ON DELETE CASCADE,
    user_id             UUID NOT NULL REFERENCES "user"(id) ON DELETE CASCADE,
    departure_time      TIMESTAMPTZ NOT NULL,
    direction           VARCHAR(20) NOT NULL,
    from_rp_id          UUID NOT NULL REFERENCES rallying_point(id),
    to_rp_id            UUID NOT NULL REFERENCES rallying_point(id),
    created_at          TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    withdrawn_at        TIMESTAMPTZ,
    answered_by_trip_id UUID REFERENCES trip(id) ON DELETE SET NULL,
    CONSTRAINT trip_request_direction_check CHECK (direction IN ('Outbound', 'Return'))
);

CREATE INDEX trip_request_liane_idx ON trip_request (liane_id, departure_time);
