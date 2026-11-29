-- Les fonctions sont créées avant les tables qu'elles lisent.
SET LOCAL check_function_bodies = false;

CREATE EXTENSION IF NOT EXISTS postgis;

CREATE FUNCTION liane_display(z integer, x integer, y integer) RETURNS bytea
    LANGUAGE sql STABLE PARALLEL SAFE
    AS $$
    SELECT ST_AsMVT(tile, 'liane_display', 4096, 'geom')
    FROM (
        SELECT
            l.id::text AS id,
            l.name,
            l.slug,
            (SELECT COUNT(*) FROM liane_member lm WHERE lm.liane_id = l.id)::integer AS member_count,
            ST_AsMVTGeom(
                ST_Simplify(
                    ST_Transform(l.route, 3857),
                    (ST_XMax(ST_TileEnvelope(z, x, y)) - ST_XMin(ST_TileEnvelope(z, x, y))) / 4096 * 4,
                    true
                ),
                ST_TileEnvelope(z, x, y),
                4096, 64, true
            ) AS geom
        FROM liane l
        WHERE l.is_active
          AND l.route && ST_Transform(ST_TileEnvelope(z, x, y), 4326)
    ) AS tile
    WHERE geom IS NOT NULL
$$;

CREATE FUNCTION liane_segment_display(z integer, x integer, y integer) RETURNS bytea
    LANGUAGE sql STABLE PARALLEL SAFE
    AS $$
    SELECT ST_AsMVT(tile, 'liane_segment_display', 4096, 'geom')
    FROM (
        SELECT
            cardinality(s.liane_ids) AS liane_count,
            (SELECT COUNT(*) FROM liane_member lm WHERE lm.liane_id = ANY(s.liane_ids))::integer AS member_count,
            (SELECT '|' || string_agg(l.slug, '|') || '|' FROM liane l WHERE l.id = ANY(s.liane_ids)) AS slugs,
            ST_AsMVTGeom(
                ST_Simplify(
                    ST_Transform(s.geom, 3857),
                    (ST_XMax(ST_TileEnvelope(z, x, y)) - ST_XMin(ST_TileEnvelope(z, x, y))) / 4096 * 4,
                    true
                ),
                ST_TileEnvelope(z, x, y),
                4096, 64, true
            ) AS geom
        FROM liane_segment s
        WHERE s.geom && ST_Transform(ST_TileEnvelope(z, x, y), 4326)
    ) AS tile
    WHERE geom IS NOT NULL
$$;

CREATE FUNCTION liane_segments_changed() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    PERFORM refresh_liane_segments();
    RETURN NULL;
END
$$;

CREATE FUNCTION liane_stop_display(z integer, x integer, y integer) RETURNS bytea
    LANGUAGE sql STABLE PARALLEL SAFE
    AS $$
    SELECT ST_AsMVT(tile, 'liane_stop_display', 4096, 'geom')
    FROM (
        SELECT
            rp.id::text AS id,
            rp.label,
            rp.city,
            ST_AsMVTGeom(
                ST_Transform(rp.location::geometry, 3857),
                ST_TileEnvelope(z, x, y),
                4096, 64, true
            ) AS geom
        FROM rallying_point rp
        WHERE rp.location::geometry && ST_Transform(ST_TileEnvelope(z, x, y), 4326)
          AND EXISTS (
              SELECT 1
              FROM liane_stop s
              INNER JOIN liane l ON l.id = s.liane_id
              WHERE s.rallying_point_id = rp.id
                AND l.is_active
          )
    ) AS tile
    WHERE geom IS NOT NULL
$$;

CREATE FUNCTION rallying_point_display(z integer, x integer, y integer) RETURNS bytea
    LANGUAGE sql STABLE PARALLEL SAFE
    AS $$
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
$$;

CREATE FUNCTION refresh_liane_segments() RETURNS void
    LANGUAGE plpgsql
    AS $$
BEGIN
    LOCK TABLE liane_segment IN EXCLUSIVE MODE;
    DELETE FROM liane_segment;

    INSERT INTO liane_segment (liane_ids, geom)
    WITH line AS (
        SELECT id, route FROM liane WHERE is_active AND route IS NOT NULL
    ),
    -- L'union découpe les tracés à tous leurs points de rencontre et ne garde qu'un exemplaire des parties communes.
    piece AS (
        SELECT ROW_NUMBER() OVER () AS id, dumped.geom
        FROM (SELECT (ST_Dump(ST_Union(route))).geom FROM line) dumped
        WHERE ST_Length(dumped.geom) > 0
    ),
    -- Un morceau appartient aux lianes dont le tracé passe par son milieu (à un centimètre près).
    covered AS (
        SELECT piece.id, piece.geom, array_agg(line.id ORDER BY line.id) AS liane_ids
        FROM piece
        INNER JOIN line ON ST_DWithin(line.route, ST_LineInterpolatePoint(piece.geom, 0.5), 0.0000001)
        GROUP BY piece.id, piece.geom
    )
    SELECT liane_ids, ST_Multi(ST_LineMerge(ST_Collect(geom)))
    FROM covered
    GROUP BY liane_ids;
END
$$;

CREATE FUNCTION uuidv7() RETURNS uuid
    LANGUAGE sql
    AS $$
    SELECT encode(
        set_bit(
            set_bit(
                overlay(
                    uuid_send(gen_random_uuid())
                    PLACING substring(int8send(floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint) FROM 3)
                    FROM 1 FOR 6
                ),
                52, 1
            ),
            53, 1
        ),
        'hex'
    )::uuid
$$;

CREATE TABLE auth_event (
    id bigint NOT NULL,
    kind character varying(20) NOT NULL,
    phone character varying(20) NOT NULL,
    ip character varying(45) NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT auth_event_kind_check CHECK (kind IN ('SmsSent', 'LoginFailed'))
);

ALTER TABLE auth_event ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME auth_event_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);

CREATE TABLE liane (
    id uuid DEFAULT uuidv7() NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    name character varying(255) NOT NULL,
    slug character varying(120) NOT NULL,
    route geometry(LineString,4326),
    is_active boolean DEFAULT true NOT NULL,
    created_by uuid,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    route_source character varying(10) DEFAULT 'Straight'::character varying NOT NULL,
    distance_meters integer DEFAULT 0 NOT NULL,
    duration_seconds integer,
    CONSTRAINT liane_route_source_check CHECK (route_source IN ('Osrm', 'Straight'))
);

CREATE TABLE liane_member (
    liane_id uuid NOT NULL,
    user_id uuid NOT NULL,
    liane_request_id uuid,
    joined_at timestamp with time zone DEFAULT now() NOT NULL,
    last_read_at timestamp with time zone,
    board_rp_id uuid NOT NULL,
    alight_rp_id uuid NOT NULL,
    week_days character varying(7) DEFAULT '0000000'::character varying NOT NULL,
    direction character varying(10) DEFAULT 'Both'::character varying NOT NULL,
    can_drive boolean DEFAULT false NOT NULL,
    outbound_time time without time zone,
    return_time time without time zone,
    CONSTRAINT liane_member_direction_check CHECK (direction IN ('Outbound', 'Return', 'Both')),
    CONSTRAINT liane_member_distinct_stops_check CHECK ((board_rp_id <> alight_rp_id))
);

CREATE TABLE liane_message (
    id uuid DEFAULT uuidv7() NOT NULL,
    liane_id uuid NOT NULL,
    user_id uuid NOT NULL,
    content_type character varying(50) NOT NULL,
    content_value text DEFAULT ''::text NOT NULL,
    content_data jsonb,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

CREATE TABLE liane_report (
    id uuid DEFAULT uuidv7() NOT NULL,
    liane_id uuid NOT NULL,
    reported_user_id uuid NOT NULL,
    reporter_user_id uuid NOT NULL,
    reason character varying(500) NOT NULL,
    status character varying(20) DEFAULT 'Open'::character varying NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    resolved_at timestamp with time zone,
    resolved_by uuid,
    CONSTRAINT liane_report_not_self_check CHECK ((reported_user_id <> reporter_user_id)),
    CONSTRAINT liane_report_status_check CHECK (status IN ('Open', 'Excluded', 'Dismissed'))
);

CREATE TABLE liane_request (
    id uuid DEFAULT uuidv7() NOT NULL,
    user_id uuid NOT NULL,
    name character varying(255) DEFAULT ''::character varying NOT NULL,
    waypoints uuid[] NOT NULL,
    round_trip boolean DEFAULT false NOT NULL,
    arrive_before time without time zone NOT NULL,
    return_after time without time zone NOT NULL,
    can_drive boolean DEFAULT false NOT NULL,
    week_days character varying(7) DEFAULT '0000000'::character varying NOT NULL,
    is_enabled boolean DEFAULT true NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

CREATE TABLE liane_segment (
    id bigint NOT NULL,
    liane_ids uuid[] NOT NULL,
    geom geometry(MultiLineString,4326) NOT NULL
);

ALTER TABLE liane_segment ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME liane_segment_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);

CREATE TABLE liane_stop (
    liane_id uuid NOT NULL,
    rallying_point_id uuid NOT NULL,
    ordinal integer NOT NULL,
    distance_meters integer DEFAULT 0 NOT NULL
);

CREATE TABLE push_subscription (
    id uuid DEFAULT uuidv7() NOT NULL,
    user_id uuid NOT NULL,
    endpoint text NOT NULL,
    p256dh text NOT NULL,
    auth text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

CREATE TABLE rallying_point (
    id uuid DEFAULT uuidv7() NOT NULL,
    label character varying(255) NOT NULL,
    location geography(Point,4326) NOT NULL,
    kind character varying(50) NOT NULL,
    address text DEFAULT ''::text NOT NULL,
    zip_code character varying(10) DEFAULT ''::character varying NOT NULL,
    city character varying(100) DEFAULT ''::character varying NOT NULL,
    place_count integer,
    is_active boolean DEFAULT true NOT NULL,
    source_key character varying(80),
    edited_at timestamp with time zone,
    city_population integer,
    city_insee character varying(5),
    commune_key character varying(120)
);

CREATE TABLE sms_code (
    phone character varying(20) NOT NULL,
    code character varying(10) NOT NULL,
    expires_at timestamp with time zone NOT NULL,
    attempts integer DEFAULT 0 NOT NULL
);

CREATE TABLE trip (
    id uuid DEFAULT uuidv7() NOT NULL,
    liane_id uuid NOT NULL,
    departure_time timestamp with time zone NOT NULL,
    driver_id uuid NOT NULL,
    state character varying(20) DEFAULT 'Planned'::character varying NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    created_by uuid,
    direction character varying(10) NOT NULL,
    from_rp_id uuid NOT NULL,
    to_rp_id uuid NOT NULL,
    seat_count integer DEFAULT 3 NOT NULL,
    distance_meters integer DEFAULT 0 NOT NULL,
    canceled_at timestamp with time zone,
    reminded_at timestamp with time zone,
    CONSTRAINT trip_direction_check CHECK (direction IN ('Outbound', 'Return')),
    CONSTRAINT trip_distinct_stops_check CHECK ((from_rp_id <> to_rp_id)),
    CONSTRAINT trip_seat_count_check CHECK (((seat_count >= 1) AND (seat_count <= 8))),
    CONSTRAINT trip_state_check CHECK (state IN ('Planned', 'Started', 'Finished', 'Canceled'))
);

CREATE TABLE trip_event (
    id uuid DEFAULT uuidv7() NOT NULL,
    trip_id uuid NOT NULL,
    user_id uuid NOT NULL,
    kind character varying(10) NOT NULL,
    recorded_at timestamp with time zone DEFAULT now() NOT NULL,
    position_status character varying(20) NOT NULL,
    lat double precision,
    lng double precision,
    accuracy_meters real,
    expected_rp_id uuid NOT NULL,
    distance_to_stop_meters integer,
    CONSTRAINT trip_event_kind_check CHECK (kind IN ('Start', 'End')),
    CONSTRAINT trip_event_position_check CHECK ((((position_status)::text = 'Granted'::text) = ((lat IS NOT NULL) AND (lng IS NOT NULL)))),
    CONSTRAINT trip_event_position_status_check CHECK (position_status IN ('Granted', 'Denied', 'Unavailable'))
);

CREATE TABLE trip_member (
    trip_id uuid NOT NULL,
    user_id uuid NOT NULL,
    from_rp_id uuid NOT NULL,
    to_rp_id uuid NOT NULL,
    seat_count integer DEFAULT 1 NOT NULL,
    canceled_at timestamp with time zone,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    distance_meters integer DEFAULT 0 NOT NULL,
    contribution_cents integer,
    driver_revenue_cents integer,
    proof_class character varying(1),
    proof_detail jsonb,
    proof_computed_at timestamp with time zone,
    CONSTRAINT trip_member_distinct_stops_check CHECK ((from_rp_id <> to_rp_id)),
    CONSTRAINT trip_member_proof_class_check CHECK (proof_class IN ('A', 'B', 'C'))
);

CREATE TABLE trip_request (
    id uuid DEFAULT uuidv7() NOT NULL,
    liane_id uuid NOT NULL,
    user_id uuid NOT NULL,
    departure_time timestamp with time zone NOT NULL,
    direction character varying(20) NOT NULL,
    from_rp_id uuid NOT NULL,
    to_rp_id uuid NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    withdrawn_at timestamp with time zone,
    answered_by_trip_id uuid,
    CONSTRAINT trip_request_direction_check CHECK (direction IN ('Outbound', 'Return'))
);

CREATE TABLE "user" (
    id uuid DEFAULT uuidv7() NOT NULL,
    phone character varying(20) NOT NULL,
    pseudo character varying(100),
    first_name character varying(100),
    last_name character varying(100),
    gender character varying(20) DEFAULT 'Unspecified'::character varying NOT NULL,
    picture_url text,
    is_admin boolean DEFAULT false NOT NULL,
    is_signed_up boolean DEFAULT false NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    deleted_at timestamp with time zone,
    proof_identity_key character varying(64),
    proof_phone_trunc character varying(20),
    wallet_opened_at timestamp with time zone
);

CREATE TABLE user_session (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    user_id uuid NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    expires_at timestamp with time zone NOT NULL
);

CREATE TABLE wallet_entry (
    id uuid DEFAULT uuidv7() NOT NULL,
    trip_id uuid NOT NULL,
    passenger_id uuid NOT NULL,
    driver_id uuid NOT NULL,
    distance_meters integer NOT NULL,
    cents_per_km integer NOT NULL,
    amount_cents integer NOT NULL,
    month date NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT wallet_entry_amount_check CHECK ((amount_cents >= 0)),
    CONSTRAINT wallet_entry_distinct_users_check CHECK ((passenger_id <> driver_id)),
    CONSTRAINT wallet_entry_month_check CHECK ((EXTRACT(day FROM month) = (1)::numeric))
);

ALTER TABLE ONLY auth_event
    ADD CONSTRAINT auth_event_pkey PRIMARY KEY (id);

ALTER TABLE ONLY liane_member
    ADD CONSTRAINT liane_member_pkey PRIMARY KEY (liane_id, user_id);

ALTER TABLE ONLY liane_message
    ADD CONSTRAINT liane_message_pkey PRIMARY KEY (id);

ALTER TABLE ONLY liane
    ADD CONSTRAINT liane_pkey PRIMARY KEY (id);

ALTER TABLE ONLY liane_report
    ADD CONSTRAINT liane_report_pkey PRIMARY KEY (id);

ALTER TABLE ONLY liane_request
    ADD CONSTRAINT liane_request_pkey PRIMARY KEY (id);

ALTER TABLE ONLY liane_segment
    ADD CONSTRAINT liane_segment_pkey PRIMARY KEY (id);

ALTER TABLE ONLY liane
    ADD CONSTRAINT liane_slug_key UNIQUE (slug);

ALTER TABLE ONLY liane_stop
    ADD CONSTRAINT liane_stop_liane_id_rallying_point_id_key UNIQUE (liane_id, rallying_point_id);

ALTER TABLE ONLY liane_stop
    ADD CONSTRAINT liane_stop_pkey PRIMARY KEY (liane_id, ordinal);

ALTER TABLE ONLY push_subscription
    ADD CONSTRAINT push_subscription_endpoint_key UNIQUE (endpoint);

ALTER TABLE ONLY push_subscription
    ADD CONSTRAINT push_subscription_pkey PRIMARY KEY (id);

ALTER TABLE ONLY rallying_point
    ADD CONSTRAINT rallying_point_pkey PRIMARY KEY (id);

ALTER TABLE ONLY sms_code
    ADD CONSTRAINT sms_code_pkey PRIMARY KEY (phone);

ALTER TABLE ONLY trip_event
    ADD CONSTRAINT trip_event_pkey PRIMARY KEY (id);

ALTER TABLE ONLY trip_event
    ADD CONSTRAINT trip_event_trip_id_user_id_kind_key UNIQUE (trip_id, user_id, kind);

ALTER TABLE ONLY trip_member
    ADD CONSTRAINT trip_member_pkey PRIMARY KEY (trip_id, user_id);

ALTER TABLE ONLY trip
    ADD CONSTRAINT trip_pkey PRIMARY KEY (id);

ALTER TABLE ONLY trip_request
    ADD CONSTRAINT trip_request_pkey PRIMARY KEY (id);

ALTER TABLE ONLY "user"
    ADD CONSTRAINT user_phone_key UNIQUE (phone);

ALTER TABLE ONLY "user"
    ADD CONSTRAINT user_pkey PRIMARY KEY (id);

ALTER TABLE ONLY user_session
    ADD CONSTRAINT user_session_pkey PRIMARY KEY (id);

ALTER TABLE ONLY wallet_entry
    ADD CONSTRAINT wallet_entry_pkey PRIMARY KEY (id);

ALTER TABLE ONLY wallet_entry
    ADD CONSTRAINT wallet_entry_trip_id_passenger_id_key UNIQUE (trip_id, passenger_id);

CREATE INDEX auth_event_ip_idx ON auth_event USING btree (kind, ip, created_at);

CREATE INDEX auth_event_phone_idx ON auth_event USING btree (kind, phone, created_at);

CREATE UNIQUE INDEX liane_member_liane_request_idx ON liane_member USING btree (liane_request_id);

CREATE INDEX liane_member_user_idx ON liane_member USING btree (user_id);

CREATE INDEX liane_message_liane_idx ON liane_message USING btree (liane_id, created_at DESC);

CREATE UNIQUE INDEX liane_report_open_idx ON liane_report USING btree (liane_id, reported_user_id, reporter_user_id) WHERE ((status)::text = 'Open'::text);

CREATE INDEX liane_route_idx ON liane USING gist (route);

CREATE INDEX liane_segment_geom_idx ON liane_segment USING gist (geom);

CREATE INDEX liane_stop_rallying_point_idx ON liane_stop USING btree (rallying_point_id);

CREATE INDEX push_subscription_user_idx ON push_subscription USING btree (user_id);

CREATE INDEX rallying_point_commune_key_idx ON rallying_point USING btree (commune_key);

CREATE INDEX rallying_point_geometry_idx ON rallying_point USING gist (((location)::geometry));

CREATE INDEX rallying_point_label_idx ON rallying_point USING gin (to_tsvector('french'::regconfig, (((label)::text || ' '::text) || (city)::text)));

CREATE INDEX rallying_point_location_idx ON rallying_point USING gist (location);

CREATE UNIQUE INDEX rallying_point_source_key_idx ON rallying_point USING btree (source_key);

CREATE INDEX trip_driver_idx ON trip USING btree (driver_id);

CREATE INDEX trip_liane_departure_idx ON trip USING btree (liane_id, departure_time);

CREATE INDEX trip_member_user_idx ON trip_member USING btree (user_id);

CREATE INDEX trip_request_liane_idx ON trip_request USING btree (liane_id, departure_time);

CREATE INDEX user_session_user_idx ON user_session USING btree (user_id);

CREATE INDEX wallet_entry_driver_month_idx ON wallet_entry USING btree (driver_id, month);

CREATE INDEX wallet_entry_passenger_month_idx ON wallet_entry USING btree (passenger_id, month);

CREATE TRIGGER liane_segments_refresh AFTER INSERT OR DELETE OR UPDATE OF route, is_active ON liane FOR EACH STATEMENT EXECUTE FUNCTION liane_segments_changed();

ALTER TABLE ONLY liane
    ADD CONSTRAINT liane_created_by_fkey FOREIGN KEY (created_by) REFERENCES "user"(id);

ALTER TABLE ONLY liane_member
    ADD CONSTRAINT liane_member_alight_stop_fkey FOREIGN KEY (liane_id, alight_rp_id) REFERENCES liane_stop(liane_id, rallying_point_id) DEFERRABLE;

ALTER TABLE ONLY liane_member
    ADD CONSTRAINT liane_member_board_stop_fkey FOREIGN KEY (liane_id, board_rp_id) REFERENCES liane_stop(liane_id, rallying_point_id) DEFERRABLE;

ALTER TABLE ONLY liane_member
    ADD CONSTRAINT liane_member_liane_id_fkey FOREIGN KEY (liane_id) REFERENCES liane(id) ON DELETE CASCADE;

ALTER TABLE ONLY liane_member
    ADD CONSTRAINT liane_member_liane_request_id_fkey FOREIGN KEY (liane_request_id) REFERENCES liane_request(id);

ALTER TABLE ONLY liane_member
    ADD CONSTRAINT liane_member_user_id_fkey FOREIGN KEY (user_id) REFERENCES "user"(id);

ALTER TABLE ONLY liane_message
    ADD CONSTRAINT liane_message_liane_id_fkey FOREIGN KEY (liane_id) REFERENCES liane(id) ON DELETE CASCADE;

ALTER TABLE ONLY liane_message
    ADD CONSTRAINT liane_message_user_id_fkey FOREIGN KEY (user_id) REFERENCES "user"(id);

ALTER TABLE ONLY liane_report
    ADD CONSTRAINT liane_report_liane_id_fkey FOREIGN KEY (liane_id) REFERENCES liane(id) ON DELETE CASCADE;

ALTER TABLE ONLY liane_report
    ADD CONSTRAINT liane_report_reported_user_id_fkey FOREIGN KEY (reported_user_id) REFERENCES "user"(id);

ALTER TABLE ONLY liane_report
    ADD CONSTRAINT liane_report_reporter_user_id_fkey FOREIGN KEY (reporter_user_id) REFERENCES "user"(id);

ALTER TABLE ONLY liane_report
    ADD CONSTRAINT liane_report_resolved_by_fkey FOREIGN KEY (resolved_by) REFERENCES "user"(id);

ALTER TABLE ONLY liane_request
    ADD CONSTRAINT liane_request_user_id_fkey FOREIGN KEY (user_id) REFERENCES "user"(id);

ALTER TABLE ONLY liane_stop
    ADD CONSTRAINT liane_stop_liane_id_fkey FOREIGN KEY (liane_id) REFERENCES liane(id) ON DELETE CASCADE;

ALTER TABLE ONLY liane_stop
    ADD CONSTRAINT liane_stop_rallying_point_id_fkey FOREIGN KEY (rallying_point_id) REFERENCES rallying_point(id);

ALTER TABLE ONLY push_subscription
    ADD CONSTRAINT push_subscription_user_id_fkey FOREIGN KEY (user_id) REFERENCES "user"(id) ON DELETE CASCADE;

ALTER TABLE ONLY trip
    ADD CONSTRAINT trip_created_by_fkey FOREIGN KEY (created_by) REFERENCES "user"(id);

ALTER TABLE ONLY trip
    ADD CONSTRAINT trip_driver_id_fkey FOREIGN KEY (driver_id) REFERENCES "user"(id);

ALTER TABLE ONLY trip_event
    ADD CONSTRAINT trip_event_expected_rp_id_fkey FOREIGN KEY (expected_rp_id) REFERENCES rallying_point(id);

ALTER TABLE ONLY trip_event
    ADD CONSTRAINT trip_event_trip_id_fkey FOREIGN KEY (trip_id) REFERENCES trip(id) ON DELETE CASCADE;

ALTER TABLE ONLY trip_event
    ADD CONSTRAINT trip_event_user_id_fkey FOREIGN KEY (user_id) REFERENCES "user"(id);

ALTER TABLE ONLY trip
    ADD CONSTRAINT trip_from_rp_id_fkey FOREIGN KEY (from_rp_id) REFERENCES rallying_point(id);

ALTER TABLE ONLY trip
    ADD CONSTRAINT trip_liane_id_fkey FOREIGN KEY (liane_id) REFERENCES liane(id);

ALTER TABLE ONLY trip_member
    ADD CONSTRAINT trip_member_from_rp_id_fkey FOREIGN KEY (from_rp_id) REFERENCES rallying_point(id);

ALTER TABLE ONLY trip_member
    ADD CONSTRAINT trip_member_to_rp_id_fkey FOREIGN KEY (to_rp_id) REFERENCES rallying_point(id);

ALTER TABLE ONLY trip_member
    ADD CONSTRAINT trip_member_trip_id_fkey FOREIGN KEY (trip_id) REFERENCES trip(id) ON DELETE CASCADE;

ALTER TABLE ONLY trip_member
    ADD CONSTRAINT trip_member_user_id_fkey FOREIGN KEY (user_id) REFERENCES "user"(id);

ALTER TABLE ONLY trip_request
    ADD CONSTRAINT trip_request_answered_by_trip_id_fkey FOREIGN KEY (answered_by_trip_id) REFERENCES trip(id) ON DELETE SET NULL;

ALTER TABLE ONLY trip_request
    ADD CONSTRAINT trip_request_from_rp_id_fkey FOREIGN KEY (from_rp_id) REFERENCES rallying_point(id);

ALTER TABLE ONLY trip_request
    ADD CONSTRAINT trip_request_liane_id_fkey FOREIGN KEY (liane_id) REFERENCES liane(id) ON DELETE CASCADE;

ALTER TABLE ONLY trip_request
    ADD CONSTRAINT trip_request_to_rp_id_fkey FOREIGN KEY (to_rp_id) REFERENCES rallying_point(id);

ALTER TABLE ONLY trip_request
    ADD CONSTRAINT trip_request_user_id_fkey FOREIGN KEY (user_id) REFERENCES "user"(id) ON DELETE CASCADE;

ALTER TABLE ONLY trip
    ADD CONSTRAINT trip_to_rp_id_fkey FOREIGN KEY (to_rp_id) REFERENCES rallying_point(id);

ALTER TABLE ONLY user_session
    ADD CONSTRAINT user_session_user_id_fkey FOREIGN KEY (user_id) REFERENCES "user"(id) ON DELETE CASCADE;

ALTER TABLE ONLY wallet_entry
    ADD CONSTRAINT wallet_entry_driver_id_fkey FOREIGN KEY (driver_id) REFERENCES "user"(id);

ALTER TABLE ONLY wallet_entry
    ADD CONSTRAINT wallet_entry_passenger_id_fkey FOREIGN KEY (passenger_id) REFERENCES "user"(id);

ALTER TABLE ONLY wallet_entry
    ADD CONSTRAINT wallet_entry_trip_id_fkey FOREIGN KEY (trip_id) REFERENCES trip(id);
