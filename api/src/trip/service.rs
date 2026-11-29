use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sqlx::types::Json;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::auth::model::AuthUser;
use crate::error::{AppError, Result};
use crate::fr_time::{day_and_time, time_of_day};
use crate::liane;
use crate::message;
use crate::message::model::{MessageContent, TripReference};
use crate::notification::Notifier;
use crate::notification::push::PushNotification;
use crate::trip::line::{
    self, Habit, Line, Offer, Section, StopOnLine, clamped_section, concerns, rank, suits,
};
use crate::trip::model::{
    AdminProof, AdminTrip, BookingInput, GestureInput, GestureKind, MyGesture, MyTrips,
    PassengerRow, PositionInput, PositionStatus, Trip, TripDetail, TripDirection, TripInput,
    TripLiane, TripPassenger, TripRole, TripRow, TripState, TripStop, TripSummary, TripUser,
};
use crate::trip::proof::{self, Occupant};
use crate::trip::request;
use crate::trip::rules::{
    self, END_CLOSES_AFTER_SECONDS, MAX_SEAT_COUNT, MIN_SEAT_COUNT, Refusal,
    START_CLOSES_AFTER_SECONDS, START_OPENS_BEFORE_SECONDS,
};
use crate::wallet;

const PAST_TRIPS_LIMIT: i64 = 50;
const ADMIN_TRIPS_LIMIT: i64 = 200;

enum TripFilter {
    One(Uuid),
    OpenOfLiane(Uuid),
    OpenOfUser(Uuid),
    ProposedToUser(Uuid),
    PastOfUser(Uuid),
    All,
}

#[derive(Debug, FromRow)]
struct LineStopRow {
    liane_id: Uuid,
    duration_seconds: Option<i32>,
    #[sqlx(flatten)]
    stop: StopOnLine,
}

#[derive(Debug, FromRow)]
struct LockedTrip {
    liane_id: Uuid,
    driver_id: Uuid,
    departure_time: DateTime<Utc>,
    direction: TripDirection,
    from_rp_id: Uuid,
    to_rp_id: Uuid,
    seat_count: i32,
    state: TripState,
}

impl LockedTrip {
    fn section(&self) -> Section<'_> {
        Section {
            direction: self.direction,
            from: &self.from_rp_id,
            to: &self.to_rp_id,
        }
    }
}

pub async fn create(
    db: &PgPool,
    notifier: &Notifier,
    driver: &AuthUser,
    liane_id: &Uuid,
    input: &TripInput,
) -> Result<TripDetail> {
    if !is_public_liane(db, liane_id).await? {
        return Err(AppError::NotFound);
    }
    let (default_from, default_to) =
        member_section(db, liane_id, &driver.id, input.direction).await?;

    if !(MIN_SEAT_COUNT..=MAX_SEAT_COUNT).contains(&input.seat_count)
        || !rules::is_valid_departure(input.departure_time, Utc::now())
    {
        return Err(AppError::BadRequest);
    }

    let from = input.from_stop_id.unwrap_or(default_from);
    let to = input.to_stop_id.unwrap_or(default_to);
    let stops = find_stops(db, liane_id).await?;
    let distance_meters =
        section_distance(&stops, input.direction, &from, &to).ok_or(AppError::BadRequest)?;
    let section_of_trip = Section {
        direction: input.direction,
        from: &from,
        to: &to,
    };
    let answered = match &input.trip_request_id {
        Some(request_id) => Some(
            request::check_answer(
                db,
                request_id,
                liane_id,
                &driver.id,
                &stops,
                section_of_trip,
            )
            .await?,
        ),
        None => None,
    };

    let id: Uuid = sqlx::query_scalar(
        r#"
            INSERT INTO trip (
                liane_id, driver_id, created_by, departure_time, direction,
                from_rp_id, to_rp_id, seat_count, distance_meters
            )
            VALUES ($1, $2, $2, $3, $4, $5, $6, $7, $8)
            RETURNING id
        "#,
    )
    .bind(liane_id)
    .bind(driver.id)
    .bind(input.departure_time)
    .bind(input.direction)
    .bind(from)
    .bind(to)
    .bind(input.seat_count)
    .bind(distance_meters)
    .fetch_one(db)
    .await?;

    let detail = find_detail(db, &id, driver).await?;
    let trip = &detail.trip;
    let text = format!(
        "{} propose un trajet {}, {}",
        pseudo(&trip.driver),
        section(trip),
        day_and_time(trip.departure_time)
    );
    let content = MessageContent::TripProposed(trip_reference(trip));
    announce(db, notifier, trip, &content, &text).await?;

    let requester_id = match answered {
        Some(request) if request::mark_answered(db, &request.id, &id).await? => {
            Some(request.user_id)
        }
        _ => None,
    };
    let concerned_member_ids = find_member_habits_except(db, liane_id, &driver.id)
        .await?
        .into_iter()
        .filter(|member| Some(member.user_id) != requester_id)
        .filter(|member| concerns(&stops, section_of_trip, input.departure_time, &member.habit))
        .map(|member| member.user_id)
        .collect();
    notifier.push(
        db,
        concerned_member_ids,
        trip_notification(
            trip,
            format!("Nouveau trajet · {}", trip.liane.name),
            text.clone(),
        ),
    );
    notifier.push(
        db,
        requester_id.into_iter().collect(),
        trip_notification(trip, "Un trajet pour votre demande".to_string(), text),
    );
    Ok(detail)
}

/// Trajets à venir ou en cours d'une liane, réservés à ses membres (et aux administrateurs).
pub async fn list_open_of_liane(
    db: &PgPool,
    liane_id: &Uuid,
    viewer: &AuthUser,
) -> Result<Vec<Trip>> {
    if !viewer.is_admin && !liane::is_member(db, liane_id, &viewer.id).await? {
        return Err(AppError::Forbidden);
    }
    find_trips(db, &viewer.id, TripFilter::OpenOfLiane(*liane_id)).await
}

const NOBODY: Uuid = Uuid::nil();

pub(super) async fn is_public_liane(db: &PgPool, liane_id: &Uuid) -> Result<bool> {
    let is_active: Option<bool> = sqlx::query_scalar("SELECT is_active FROM liane WHERE id = $1")
        .bind(liane_id)
        .fetch_optional(db)
        .await?;
    Ok(is_active == Some(true))
}

fn is_bookable(trip: &Trip) -> bool {
    trip.is_open && trip.state == TripState::Planned
}

/// Trajets d'une liane active encore ouverts à l'inscription, pour un visiteur sans compte.
pub async fn list_summaries_of_liane(db: &PgPool, liane_id: &Uuid) -> Result<Vec<TripSummary>> {
    if !is_public_liane(db, liane_id).await? {
        return Err(AppError::NotFound);
    }
    Ok(find_trips(db, &NOBODY, TripFilter::OpenOfLiane(*liane_id))
        .await?
        .into_iter()
        .filter(is_bookable)
        .map(Into::into)
        .collect())
}

pub async fn find_summary(db: &PgPool, id: &Uuid) -> Result<TripSummary> {
    let trip = find_trips(db, &NOBODY, TripFilter::One(*id))
        .await?
        .into_iter()
        .next()
        .filter(is_bookable)
        .ok_or(AppError::NotFound)?;
    if !is_public_liane(db, &trip.liane.id).await? {
        return Err(AppError::NotFound);
    }
    Ok(trip.into())
}

pub async fn list_mine(db: &PgPool, user_id: &Uuid) -> Result<MyTrips> {
    let offered = find_trips(db, user_id, TripFilter::ProposedToUser(*user_id)).await?;
    let habits = find_habits(db, user_id).await?;
    let liane_ids: Vec<Uuid> = habits.iter().map(|habit| habit.liane_id).collect();
    let lines = find_lines(db, &liane_ids).await?;
    let (proposed, unsuited): (Vec<Trip>, Vec<Trip>) = offered
        .into_iter()
        .partition(|trip| suits_one_of(trip, &habits, &lines));
    Ok(MyTrips {
        upcoming: find_trips(db, user_id, TripFilter::OpenOfUser(*user_id)).await?,
        proposed,
        unsuited_proposed_count: unsuited.len(),
        past: find_trips(db, user_id, TripFilter::PastOfUser(*user_id)).await?,
    })
}

fn suits_one_of(trip: &Trip, habits: &[Habit], lines: &HashMap<Uuid, Line>) -> bool {
    let offer = Offer {
        section: Section {
            direction: trip.direction,
            from: &trip.from_stop.id,
            to: &trip.to_stop.id,
        },
        departure_time: trip.departure_time,
        seats_left: trip.seats_left,
    };
    habits
        .iter()
        .filter(|habit| habit.liane_id == trip.liane.id)
        .any(|habit| {
            lines
                .get(&habit.liane_id)
                .is_some_and(|line| suits(&line.stops, &offer, habit))
        })
}

#[derive(Debug, FromRow)]
struct MemberHabit {
    user_id: Uuid,
    #[sqlx(flatten)]
    habit: Habit,
}

async fn find_member_habits_except(
    db: &PgPool,
    liane_id: &Uuid,
    user_id: &Uuid,
) -> Result<Vec<MemberHabit>> {
    let habits = sqlx::query_as::<_, MemberHabit>(
        r#"
            SELECT user_id, liane_id, board_rp_id, alight_rp_id, week_days, direction
            FROM liane_member
            WHERE liane_id = $1 AND user_id <> $2
        "#,
    )
    .bind(liane_id)
    .bind(user_id)
    .fetch_all(db)
    .await?;
    Ok(habits)
}

async fn find_habits(db: &PgPool, user_id: &Uuid) -> Result<Vec<Habit>> {
    let habits = sqlx::query_as::<_, Habit>(
        r#"
            SELECT liane_id, board_rp_id, alight_rp_id, week_days, direction
            FROM liane_member
            WHERE user_id = $1
        "#,
    )
    .bind(user_id)
    .fetch_all(db)
    .await?;
    Ok(habits)
}

pub async fn find_detail(db: &PgPool, id: &Uuid, viewer: &AuthUser) -> Result<TripDetail> {
    let trip = find_trips(db, &viewer.id, TripFilter::One(*id))
        .await?
        .into_iter()
        .next()
        .ok_or(AppError::NotFound)?;

    let can_see = viewer.is_admin
        || trip.my_role.is_some()
        || liane::is_member(db, &trip.liane.id, &viewer.id).await?;
    if !can_see {
        return Err(AppError::Forbidden);
    }

    let gestures = proof::find_gestures(db, id).await?;
    let driver = Occupant::of(&gestures, &trip.driver.id);
    let viewer_is_driver = trip.my_role == Some(TripRole::Driver);

    let passengers = find_passengers(db, id)
        .await?
        .into_iter()
        .map(|row| {
            let occupant = Occupant::of(&gestures, &row.user_id);
            let can_see_attestation =
                viewer.is_admin || viewer_is_driver || row.user_id == viewer.id;
            TripPassenger {
                started_at: occupant.start.map(|gesture| gesture.recorded_at),
                ended_at: occupant.end.map(|gesture| gesture.recorded_at),
                attestation: row
                    .proof_class
                    .filter(|_| can_see_attestation)
                    .map(Into::into),
                user: TripUser {
                    id: row.user_id,
                    pseudo: row.pseudo,
                },
                from_stop: TripStop {
                    id: row.from_id,
                    label: row.from_label,
                    city: row.from_city,
                },
                to_stop: TripStop {
                    id: row.to_id,
                    label: row.to_label,
                    city: row.to_city,
                },
                distance_meters: row.distance_meters,
            }
        })
        .collect();

    let mine = Occupant::of(&gestures, &viewer.id);
    let next_gesture = trip.my_role.and_then(|_| {
        rules::next_gesture(
            trip.state,
            trip.departure_time,
            Utc::now(),
            mine.start.is_some(),
            mine.end.is_some(),
        )
    });

    Ok(TripDetail {
        driver_started_at: driver.start.map(|gesture| gesture.recorded_at),
        driver_ended_at: driver.end.map(|gesture| gesture.recorded_at),
        passengers,
        my_gestures: [mine.start, mine.end]
            .into_iter()
            .flatten()
            .map(|gesture| MyGesture {
                kind: gesture.kind,
                recorded_at: gesture.recorded_at,
                position_status: gesture.position_status,
            })
            .collect(),
        next_gesture,
        gesture_window: rules::gesture_window(trip.departure_time),
        trip,
    })
}

/// Rappelle les trajets dont les gestes viennent de s'ouvrir, une seule fois chacun. Un trajet proposé
/// moins d'une demi-heure avant son départ n'est pas rappelé : son conducteur vient de le créer.
pub async fn send_due_reminders(
    db: &PgPool,
    notifier: &Notifier,
    now: DateTime<Utc>,
) -> Result<usize> {
    let due: Vec<Uuid> = sqlx::query_scalar(&format!(
        r#"
            UPDATE trip
            SET reminded_at = $1
            WHERE state = 'Planned'
              AND reminded_at IS NULL
              AND departure_time > $1
              AND departure_time <= $1 + make_interval(secs => {START_OPENS_BEFORE_SECONDS})
              AND created_at <= departure_time - make_interval(secs => {START_OPENS_BEFORE_SECONDS})
            RETURNING id
        "#
    ))
    .bind(now)
    .fetch_all(db)
    .await?;

    for id in &due {
        remind(db, notifier, id).await?;
    }
    Ok(due.len())
}

async fn remind(db: &PgPool, notifier: &Notifier, id: &Uuid) -> Result<()> {
    let Some(trip) = find_trips(db, &NOBODY, TripFilter::One(*id))
        .await?
        .into_iter()
        .next()
    else {
        return Ok(());
    };
    let passenger_ids = find_passengers(db, id)
        .await?
        .into_iter()
        .map(|passenger| passenger.user_id)
        .collect();
    let title = format!("Départ à {}", time_of_day(trip.departure_time));
    let route = section(&trip);
    notifier.push(
        db,
        vec![trip.driver.id],
        trip_notification(
            &trip,
            title.clone(),
            format!(
                "Votre trajet {route} part bientôt. Au départ, ouvrez-le et touchez « Je démarre »."
            ),
        ),
    );
    notifier.push(
        db,
        passenger_ids,
        trip_notification(
            &trip,
            title,
            format!("Le trajet {route} part bientôt. Quand vous montez, ouvrez-le et touchez « Je monte »."),
        ),
    );
    tracing::info!(trip_id = %id, "departure reminder sent");
    Ok(())
}

/// Le conducteur annule un trajet qui n'a pas commencé ; les inscrits sont prévenus.
pub async fn cancel(
    db: &PgPool,
    notifier: &Notifier,
    id: &Uuid,
    driver: &AuthUser,
) -> Result<TripDetail> {
    let mut tx = db.begin().await?;
    let trip = lock(&mut tx, id).await?;
    if trip.driver_id != driver.id {
        return Err(AppError::Forbidden);
    }
    match trip.state {
        TripState::Planned => {}
        TripState::Canceled => return Err(refused(Refusal::TripCanceled)),
        TripState::Started | TripState::Finished => {
            return Err(refused(Refusal::TripAlreadyStarted));
        }
    }
    sqlx::query("UPDATE trip SET state = 'Canceled', canceled_at = NOW() WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    let detail = find_detail(db, id, driver).await?;
    let trip = &detail.trip;
    let text = format!(
        "{} a annulé le trajet {} du {}",
        pseudo(&trip.driver),
        section(trip),
        day_and_time(trip.departure_time)
    );
    let content = MessageContent::TripCanceled(trip_reference(trip));
    announce(db, notifier, trip, &content, &text).await?;
    notifier.push(
        db,
        passenger_ids(&detail),
        trip_notification(trip, "Trajet annulé".to_string(), text),
    );
    Ok(detail)
}

/// Inscription immédiate d'un membre comme passager, sur un tronçon compris dans celui du conducteur.
pub async fn book(
    db: &PgPool,
    notifier: &Notifier,
    id: &Uuid,
    passenger: &AuthUser,
    input: &BookingInput,
) -> Result<TripDetail> {
    let mut tx = db.begin().await?;
    let trip = lock(&mut tx, id).await?;
    let (member_from, member_to) =
        member_section(db, &trip.liane_id, &passenger.id, trip.direction).await?;

    if trip.driver_id == passenger.id {
        return Err(refused(Refusal::DriverCannotBook));
    }
    if trip.state == TripState::Canceled {
        return Err(refused(Refusal::TripCanceled));
    }
    if trip.state != TripState::Planned
        || !rules::is_open(trip.state, trip.departure_time, Utc::now())
    {
        return Err(refused(Refusal::TripClosed));
    }

    let stops = find_stops(db, &trip.liane_id).await?;
    let (from, to) = match (input.from_stop_id, input.to_stop_id) {
        (Some(from), Some(to)) => (from, to),
        (from, to) => {
            let (default_from, default_to) =
                clamped_section(&stops, trip.section(), &member_from, &member_to)
                    .ok_or(AppError::BadRequest)?;
            (from.unwrap_or(default_from), to.unwrap_or(default_to))
        }
    };
    let distance_meters = section_distance(&stops, trip.direction, &from, &to)
        .filter(|_| line::is_within(&stops, trip.section(), &from, &to))
        .ok_or(AppError::BadRequest)?;

    let bookings: Vec<Uuid> = sqlx::query_scalar(
        "SELECT user_id FROM trip_member WHERE trip_id = $1 AND canceled_at IS NULL",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    if bookings.contains(&passenger.id) {
        return Err(refused(Refusal::AlreadyBooked));
    }
    if bookings.len() as i32 >= trip.seat_count {
        return Err(refused(Refusal::TripFull));
    }

    sqlx::query(
        r#"
            INSERT INTO trip_member (trip_id, user_id, from_rp_id, to_rp_id, distance_meters)
            VALUES ($1, $2, $3, $4, $5)
            ON CONFLICT (trip_id, user_id) DO UPDATE
                SET from_rp_id = $3,
                    to_rp_id = $4,
                    distance_meters = $5,
                    canceled_at = NULL,
                    created_at = NOW()
        "#,
    )
    .bind(id)
    .bind(passenger.id)
    .bind(from)
    .bind(to)
    .bind(distance_meters)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    proof::refresh(db, id).await?;

    let detail = find_detail(db, id, passenger).await?;
    let trip = &detail.trip;
    notifier.push(
        db,
        vec![trip.driver.id],
        trip_notification(
            trip,
            "Un passager de plus".to_string(),
            format!(
                "{} a réservé une place sur votre trajet {} du {}",
                passenger_pseudo(&detail, &passenger.id),
                section(trip),
                day_and_time(trip.departure_time)
            ),
        ),
    );
    Ok(detail)
}

/// Désinscription d'un passager, tant qu'il n'a pas déclaré sa montée.
pub async fn unbook(
    db: &PgPool,
    notifier: &Notifier,
    id: &Uuid,
    passenger: &AuthUser,
) -> Result<TripDetail> {
    remove_booking(db, notifier, id, passenger).await?;
    find_detail(db, id, passenger).await
}

async fn remove_booking(
    db: &PgPool,
    notifier: &Notifier,
    id: &Uuid,
    passenger: &AuthUser,
) -> Result<()> {
    let before = find_detail(db, id, passenger).await?;
    let leaver = passenger_pseudo(&before, &passenger.id);

    let mut tx = db.begin().await?;
    let trip = lock(&mut tx, id).await?;
    match trip.state {
        TripState::Planned | TripState::Started => {}
        TripState::Canceled => return Err(refused(Refusal::TripCanceled)),
        TripState::Finished => return Err(refused(Refusal::TripClosed)),
    }
    let has_gesture: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM trip_event WHERE trip_id = $1 AND user_id = $2)",
    )
    .bind(id)
    .bind(passenger.id)
    .fetch_one(&mut *tx)
    .await?;
    if has_gesture {
        return Err(refused(Refusal::AlreadyOnBoard));
    }

    let removed = sqlx::query(
        r#"
            UPDATE trip_member
            SET canceled_at = NOW()
            WHERE trip_id = $1
              AND user_id = $2
              AND canceled_at IS NULL
        "#,
    )
    .bind(id)
    .bind(passenger.id)
    .execute(&mut *tx)
    .await?;
    if removed.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    tx.commit().await?;
    proof::refresh(db, id).await?;

    let trip = &before.trip;
    notifier.push(
        db,
        vec![trip.driver.id],
        trip_notification(
            trip,
            "Un passager en moins".to_string(),
            format!(
                "{leaver} ne vient plus au trajet {} du {}",
                section(trip),
                day_and_time(trip.departure_time)
            ),
        ),
    );
    Ok(())
}

/// Un occupant déclare le début ou la fin de son trajet. L'heure est celle du serveur ;
/// la position est facultative et ne fait jamais refuser le geste.
/// Un passager descendu doit sa part des frais si le partage s'applique (voir `wallet`).
pub async fn record_gesture(
    db: &PgPool,
    notifier: &Notifier,
    cost_share_cents_per_km: Option<i32>,
    id: &Uuid,
    occupant: &AuthUser,
    input: &GestureInput,
) -> Result<TripDetail> {
    let position = input.position.map(validated_position).transpose()?;
    let position_status = match (position, input.position_status) {
        (Some(_), _) => PositionStatus::Granted,
        (None, Some(PositionStatus::Denied)) => PositionStatus::Denied,
        (None, _) => PositionStatus::Unavailable,
    };

    let mut tx = db.begin().await?;
    let trip = lock(&mut tx, id).await?;
    let is_driver = trip.driver_id == occupant.id;
    let (from, to) = if is_driver {
        (trip.from_rp_id, trip.to_rp_id)
    } else {
        sqlx::query_as(
            r#"
                SELECT from_rp_id, to_rp_id
                FROM trip_member
                WHERE trip_id = $1
                  AND user_id = $2
                  AND canceled_at IS NULL
            "#,
        )
        .bind(id)
        .bind(occupant.id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AppError::Forbidden)?
    };

    let done: Vec<GestureKind> =
        sqlx::query_scalar("SELECT kind FROM trip_event WHERE trip_id = $1 AND user_id = $2")
            .bind(id)
            .bind(occupant.id)
            .fetch_all(&mut *tx)
            .await?;
    rules::check_gesture(
        input.kind,
        trip.state,
        trip.departure_time,
        Utc::now(),
        done.contains(&GestureKind::Start),
        done.contains(&GestureKind::End),
    )
    .map_err(refused)?;

    let expected_stop = match input.kind {
        GestureKind::Start => from,
        GestureKind::End => to,
    };
    sqlx::query(
        r#"
            INSERT INTO trip_event (
                trip_id, user_id, kind, position_status, lat, lng, accuracy_meters,
                expected_rp_id, distance_to_stop_meters
            )
            SELECT
                $1, $2, $3, $4, $5, $6, $7, rp.id,
                ROUND(ST_Distance(
                    rp.location,
                    ST_SetSRID(ST_MakePoint($6, $5), 4326)::geography
                ))::integer
            FROM rallying_point rp
            WHERE rp.id = $8
        "#,
    )
    .bind(id)
    .bind(occupant.id)
    .bind(input.kind)
    .bind(position_status)
    .bind(position.map(|position| position.lat))
    .bind(position.map(|position| position.lng))
    .bind(position.and_then(|position| position.accuracy_meters))
    .bind(expected_stop)
    .execute(&mut *tx)
    .await?;

    if is_driver {
        let state = match input.kind {
            GestureKind::Start => TripState::Started,
            GestureKind::End => TripState::Finished,
        };
        sqlx::query("UPDATE trip SET state = $2 WHERE id = $1")
            .bind(id)
            .bind(state)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    proof::refresh(db, id).await?;
    wallet::service::record_entries(db, cost_share_cents_per_km, id).await?;

    let detail = find_detail(db, id, occupant).await?;
    if is_driver {
        announce_driver_gesture(db, notifier, &detail, input.kind).await?;
    }
    Ok(detail)
}

/// Un membre qui quitte une liane (ou en est exclu) n'y conduit plus et n'y est plus passager :
/// ses trajets pas encore commencés sont annulés, ses inscriptions à venir retirées.
pub async fn withdraw_member(
    db: &PgPool,
    notifier: &Notifier,
    liane_id: &Uuid,
    user_id: &Uuid,
) -> Result<()> {
    let member = AuthUser {
        id: *user_id,
        is_admin: false,
        session_id: Uuid::nil(),
    };

    let driven: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM trip WHERE liane_id = $1 AND driver_id = $2 AND state = 'Planned'",
    )
    .bind(liane_id)
    .bind(user_id)
    .fetch_all(db)
    .await?;
    for trip_id in driven {
        cancel(db, notifier, &trip_id, &member).await?;
    }

    let booked: Vec<Uuid> = sqlx::query_scalar(
        r#"
            SELECT t.id
            FROM trip t
            INNER JOIN trip_member tm ON tm.trip_id = t.id
            WHERE t.liane_id = $1
              AND t.state IN ('Planned', 'Started')
              AND tm.user_id = $2
              AND tm.canceled_at IS NULL
              AND NOT EXISTS (
                  SELECT 1 FROM trip_event e WHERE e.trip_id = t.id AND e.user_id = tm.user_id
              )
        "#,
    )
    .bind(liane_id)
    .bind(user_id)
    .fetch_all(db)
    .await?;
    for trip_id in booked {
        remove_booking(db, notifier, &trip_id, &member).await?;
    }
    request::withdraw_all_of_member(db, liane_id, user_id).await
}

pub async fn list_for_admin(db: &PgPool, admin_id: &Uuid) -> Result<Vec<AdminTrip>> {
    let trips = find_trips(db, admin_id, TripFilter::All).await?;
    let mut admin_trips = Vec::with_capacity(trips.len());
    for trip in trips {
        let proofs = find_passengers(db, &trip.id)
            .await?
            .into_iter()
            .map(|row| AdminProof {
                passenger: TripUser {
                    id: row.user_id,
                    pseudo: row.pseudo,
                },
                from_stop: TripStop {
                    id: row.from_id,
                    label: row.from_label,
                    city: row.from_city,
                },
                to_stop: TripStop {
                    id: row.to_id,
                    label: row.to_label,
                    city: row.to_city,
                },
                distance_meters: row.distance_meters,
                proof_class: row.proof_class,
                proof_detail: row.proof_detail.map(|Json(detail)| detail),
            })
            .collect();
        admin_trips.push(AdminTrip { trip, proofs });
    }
    Ok(admin_trips)
}

async fn find_trips(db: &PgPool, viewer_id: &Uuid, filter: TripFilter) -> Result<Vec<Trip>> {
    let is_open = format!(
        r#"(
            (t.state = 'Planned' AND t.departure_time > NOW() - make_interval(secs => {START_CLOSES_AFTER_SECONDS}))
            OR (t.state = 'Started' AND t.departure_time > NOW() - make_interval(secs => {END_CLOSES_AFTER_SECONDS}))
        )"#
    );
    let takes_part = r#"(
        t.driver_id = $2
        OR EXISTS (
            SELECT 1 FROM trip_member tm
            WHERE tm.trip_id = t.id AND tm.user_id = $2 AND tm.canceled_at IS NULL
        )
    )"#;
    let (condition, order, parameter) = match filter {
        TripFilter::One(id) => ("t.id = $2".to_string(), "t.id", Some(id)),
        TripFilter::OpenOfLiane(liane_id) => (
            format!("t.liane_id = $2 AND {is_open}"),
            "t.departure_time, t.id",
            Some(liane_id),
        ),
        TripFilter::OpenOfUser(user_id) => (
            format!("{takes_part} AND {is_open}"),
            "t.departure_time, t.id",
            Some(user_id),
        ),
        TripFilter::ProposedToUser(user_id) => (
            format!(
                r#"
                    t.state = 'Planned'
                    AND {is_open}
                    AND NOT {takes_part}
                    AND EXISTS (
                        SELECT 1 FROM liane_member lm
                        WHERE lm.liane_id = t.liane_id AND lm.user_id = $2
                    )
                "#
            ),
            "t.departure_time, t.id",
            Some(user_id),
        ),
        TripFilter::PastOfUser(user_id) => (
            format!("{takes_part} AND NOT {is_open}"),
            "t.departure_time DESC, t.id",
            Some(user_id),
        ),
        TripFilter::All => (
            "$2::uuid IS NULL".to_string(),
            "t.departure_time DESC, t.id",
            None,
        ),
    };
    let limit = match filter {
        TripFilter::PastOfUser(_) => PAST_TRIPS_LIMIT,
        _ => ADMIN_TRIPS_LIMIT,
    };

    let rows = sqlx::query_as::<_, TripRow>(&format!(
        r#"
            SELECT
                t.id,
                t.liane_id,
                l.name AS liane_name,
                l.slug AS liane_slug,
                t.driver_id,
                driver.pseudo AS driver_pseudo,
                t.departure_time,
                t.direction,
                origin.id AS from_id,
                origin.label AS from_label,
                origin.city AS from_city,
                destination.id AS to_id,
                destination.label AS to_label,
                destination.city AS to_city,
                t.seat_count,
                (
                    SELECT COUNT(*) FROM trip_member tm
                    WHERE tm.trip_id = t.id AND tm.canceled_at IS NULL
                ) AS passenger_count,
                t.distance_meters,
                t.state,
                viewer_booking.from_rp_id AS viewer_from_id,
                viewer_membership.board_rp_id AS viewer_board_id,
                viewer_membership.alight_rp_id AS viewer_alight_id,
                driver.wallet_opened_at IS NOT NULL AS driver_has_wallet
            FROM trip t
            INNER JOIN liane l ON l.id = t.liane_id
            INNER JOIN "user" driver ON driver.id = t.driver_id
            INNER JOIN rallying_point origin ON origin.id = t.from_rp_id
            INNER JOIN rallying_point destination ON destination.id = t.to_rp_id
            LEFT JOIN trip_member viewer_booking
                ON viewer_booking.trip_id = t.id
                AND viewer_booking.user_id = $1
                AND viewer_booking.canceled_at IS NULL
            LEFT JOIN liane_member viewer_membership
                ON viewer_membership.liane_id = t.liane_id
                AND viewer_membership.user_id = $1
            WHERE {condition}
            ORDER BY {order}
            LIMIT $3
        "#
    ))
    .bind(viewer_id)
    .bind(parameter)
    .bind(limit)
    .fetch_all(db)
    .await?;

    let liane_ids: Vec<Uuid> = rows.iter().map(|row| row.liane_id).collect();
    let lines = find_lines(db, &liane_ids).await?;
    let no_line = Line::default();
    let now = Utc::now();
    Ok(rows
        .into_iter()
        .map(|row| {
            let line = lines.get(&row.liane_id).unwrap_or(&no_line);
            to_trip(row, viewer_id, now, line)
        })
        .collect())
}

pub async fn find_lines(db: &PgPool, liane_ids: &[Uuid]) -> Result<HashMap<Uuid, Line>> {
    let rows = sqlx::query_as::<_, LineStopRow>(
        r#"
            SELECT
                ls.liane_id,
                l.duration_seconds,
                ls.rallying_point_id,
                rp.label,
                rp.city,
                ls.ordinal,
                ls.distance_meters
            FROM liane_stop ls
            INNER JOIN liane l ON l.id = ls.liane_id
            INNER JOIN rallying_point rp ON rp.id = ls.rallying_point_id
            WHERE ls.liane_id = ANY($1)
            ORDER BY ls.liane_id, ls.ordinal
        "#,
    )
    .bind(liane_ids)
    .fetch_all(db)
    .await?;
    Ok(line::by_liane(
        rows.into_iter()
            .map(|row| (row.liane_id, row.duration_seconds, row.stop))
            .collect(),
    ))
}

fn boarding_stop(row: &TripRow, line: &Line, section: Section) -> Option<TripStop> {
    let usual = || {
        let (board, alight) = (row.viewer_board_id?, row.viewer_alight_id?);
        let (member_from, member_to) = match row.direction {
            TripDirection::Outbound => (board, alight),
            TripDirection::Return => (alight, board),
        };
        clamped_section(&line.stops, section, &member_from, &member_to).map(|(from, _)| from)
    };
    let stop_id = row.viewer_from_id.or_else(usual)?;
    line::find(&line.stops, &stop_id).map(StopOnLine::to_trip_stop)
}

fn to_trip(row: TripRow, viewer_id: &Uuid, now: DateTime<Utc>, line: &Line) -> Trip {
    let viewer_is_driver = &row.driver_id == viewer_id;
    let my_role = if viewer_is_driver {
        Some(TripRole::Driver)
    } else if row.viewer_from_id.is_some() {
        Some(TripRole::Passenger)
    } else {
        None
    };
    let section = Section {
        direction: row.direction,
        from: &row.from_id,
        to: &row.to_id,
    };
    let stop_times = line::stop_times(line, section, row.departure_time);
    let my_boarding_stop = if viewer_is_driver {
        None
    } else {
        boarding_stop(&row, line, section)
    };
    Trip {
        id: row.id,
        liane: TripLiane {
            id: row.liane_id,
            name: row.liane_name,
            slug: row.liane_slug,
        },
        driver: TripUser {
            id: row.driver_id,
            pseudo: row.driver_pseudo,
        },
        departure_time: row.departure_time,
        direction: row.direction,
        from_stop: TripStop {
            id: row.from_id,
            label: row.from_label,
            city: row.from_city,
        },
        to_stop: TripStop {
            id: row.to_id,
            label: row.to_label,
            city: row.to_city,
        },
        seat_count: row.seat_count,
        seats_left: (i64::from(row.seat_count) - row.passenger_count).max(0) as i32,
        distance_meters: row.distance_meters,
        state: row.state,
        is_open: rules::is_open(row.state, row.departure_time, now),
        my_role,
        driver_has_wallet: row.driver_has_wallet,
        stop_times,
        my_boarding_stop,
    }
}

async fn find_passengers(db: &PgPool, trip_id: &Uuid) -> Result<Vec<PassengerRow>> {
    let passengers = sqlx::query_as::<_, PassengerRow>(
        r#"
            SELECT
                tm.user_id,
                u.pseudo,
                origin.id AS from_id,
                origin.label AS from_label,
                origin.city AS from_city,
                destination.id AS to_id,
                destination.label AS to_label,
                destination.city AS to_city,
                tm.distance_meters,
                tm.proof_class,
                tm.proof_detail
            FROM trip_member tm
            INNER JOIN "user" u ON u.id = tm.user_id
            INNER JOIN rallying_point origin ON origin.id = tm.from_rp_id
            INNER JOIN rallying_point destination ON destination.id = tm.to_rp_id
            WHERE tm.trip_id = $1
              AND tm.canceled_at IS NULL
            ORDER BY tm.created_at, tm.user_id
        "#,
    )
    .bind(trip_id)
    .fetch_all(db)
    .await?;
    Ok(passengers)
}

async fn lock(connection: &mut sqlx::PgConnection, id: &Uuid) -> Result<LockedTrip> {
    sqlx::query_as::<_, LockedTrip>(
        r#"
            SELECT liane_id, driver_id, departure_time, direction, from_rp_id, to_rp_id, seat_count, state
            FROM trip
            WHERE id = $1
            FOR UPDATE
        "#,
    )
    .bind(id)
    .fetch_optional(connection)
    .await?
    .ok_or(AppError::NotFound)
}

/// Le tronçon de l'adhésion d'un membre, dans le sens du trajet. Refuse un non-membre.
pub(super) async fn member_section(
    db: &PgPool,
    liane_id: &Uuid,
    user_id: &Uuid,
    direction: TripDirection,
) -> Result<(Uuid, Uuid)> {
    let (board, alight) = liane::find_member_stops(db, liane_id, user_id)
        .await?
        .ok_or(AppError::Forbidden)?;
    Ok(match direction {
        TripDirection::Outbound => (board, alight),
        TripDirection::Return => (alight, board),
    })
}

pub(super) async fn find_stops(db: &PgPool, liane_id: &Uuid) -> Result<Vec<StopOnLine>> {
    let stops = sqlx::query_as::<_, StopOnLine>(
        r#"
            SELECT ls.rallying_point_id, rp.label, rp.city, ls.ordinal, ls.distance_meters
            FROM liane_stop ls
            INNER JOIN rallying_point rp ON rp.id = ls.rallying_point_id
            WHERE ls.liane_id = $1
            ORDER BY ls.ordinal
        "#,
    )
    .bind(liane_id)
    .fetch_all(db)
    .await?;
    Ok(stops)
}

/// Distance le long de la liane entre deux de ses arrêts pris dans le sens du trajet.
pub(super) fn section_distance(
    stops: &[StopOnLine],
    direction: TripDirection,
    from: &Uuid,
    to: &Uuid,
) -> Option<i32> {
    if rank(stops, direction, from)? >= rank(stops, direction, to)? {
        return None;
    }
    let distance_of = |stop_id: &Uuid| line::find(stops, stop_id).map(|stop| stop.distance_meters);
    Some((distance_of(to)? - distance_of(from)?).abs())
}

fn validated_position(position: PositionInput) -> Result<PositionInput> {
    let is_valid = (-90.0..=90.0).contains(&position.lat)
        && (-180.0..=180.0).contains(&position.lng)
        && position
            .accuracy_meters
            .is_none_or(|accuracy| accuracy.is_finite() && accuracy >= 0.0);
    if is_valid {
        Ok(position)
    } else {
        Err(AppError::BadRequest)
    }
}

pub(super) fn refused(refusal: Refusal) -> AppError {
    AppError::Conflict(refusal.code().to_string())
}

pub(super) fn pseudo(user: &TripUser) -> &str {
    user.pseudo.as_deref().unwrap_or("Un membre")
}

fn passenger_pseudo(detail: &TripDetail, user_id: &Uuid) -> String {
    detail
        .passengers
        .iter()
        .find(|passenger| &passenger.user.id == user_id)
        .map(|passenger| pseudo(&passenger.user))
        .unwrap_or("Un membre")
        .to_string()
}

fn passenger_ids(detail: &TripDetail) -> Vec<Uuid> {
    detail
        .passengers
        .iter()
        .map(|passenger| passenger.user.id)
        .collect()
}

pub(super) fn section(trip: &Trip) -> String {
    format!("{} → {}", trip.from_stop.name(), trip.to_stop.name())
}

pub(super) fn trip_notification(trip: &Trip, title: String, body: String) -> PushNotification {
    PushNotification {
        title,
        body,
        url: format!("/trajet/{}", trip.id),
        tag: format!("trip-{}", trip.id),
    }
}

async fn announce(
    db: &PgPool,
    notifier: &Notifier,
    trip: &Trip,
    content: &MessageContent,
    text: &str,
) -> Result<()> {
    message::service::post_event(db, notifier, &trip.liane.id, &trip.driver.id, content, text)
        .await?;
    Ok(())
}

fn trip_reference(trip: &Trip) -> TripReference {
    TripReference {
        trip_id: trip.id,
        departure_time: trip.departure_time,
    }
}

/// « X a démarré le trajet » / « X a terminé le trajet » (formulations sans accord en genre) : dans le fil de la liane, et en notification aux passagers.
async fn announce_driver_gesture(
    db: &PgPool,
    notifier: &Notifier,
    detail: &TripDetail,
    kind: GestureKind,
) -> Result<()> {
    let trip = &detail.trip;
    let (content, title, place, reminder) = match kind {
        GestureKind::Start => (
            MessageContent::TripStarted(trip_reference(trip)),
            format!("{} a démarré le trajet", pseudo(&trip.driver)),
            format!("de {}", trip.from_stop.name()),
            "Quand vous montez, ouvrez le trajet et touchez « Je monte ».",
        ),
        GestureKind::End => (
            MessageContent::TripFinished(trip_reference(trip)),
            format!("{} a terminé le trajet", pseudo(&trip.driver)),
            format!("à {}", trip.to_stop.name()),
            "À la descente, ouvrez le trajet et touchez « Je descends ».",
        ),
    };
    announce(db, notifier, trip, &content, &format!("{title} {place}")).await?;
    notifier.push(
        db,
        passenger_ids(detail),
        trip_notification(trip, title, reminder.to_string()),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trip::line::tests::line;

    fn trip(direction: TripDirection, from: Uuid, to: Uuid) -> LockedTrip {
        LockedTrip {
            liane_id: Uuid::nil(),
            driver_id: Uuid::nil(),
            departure_time: Utc::now(),
            direction,
            from_rp_id: from,
            to_rp_id: to,
            seat_count: 3,
            state: TripState::Planned,
        }
    }

    #[test]
    fn a_section_follows_the_direction_of_the_trip() {
        let (stops, ids) = line();
        let distance = |direction, from: usize, to: usize| {
            section_distance(&stops, direction, &ids[from], &ids[to])
        };
        assert_eq!(distance(TripDirection::Outbound, 0, 3), Some(30_000));
        assert_eq!(distance(TripDirection::Outbound, 3, 0), None);
        assert_eq!(distance(TripDirection::Return, 3, 1), Some(20_000));
        assert_eq!(distance(TripDirection::Return, 1, 3), None);
        assert_eq!(distance(TripDirection::Outbound, 1, 1), None);
        assert_eq!(
            section_distance(&stops, TripDirection::Outbound, &ids[0], &Uuid::now_v7()),
            None
        );
    }

    #[test]
    fn a_passenger_section_must_lie_within_the_driver_section() {
        let (stops, ids) = line();
        let outbound = trip(TripDirection::Outbound, ids[1], ids[3]);
        assert!(line::is_within(
            &stops,
            outbound.section(),
            &ids[1],
            &ids[3]
        ));
        assert!(line::is_within(
            &stops,
            outbound.section(),
            &ids[2],
            &ids[3]
        ));
        assert!(!line::is_within(
            &stops,
            outbound.section(),
            &ids[0],
            &ids[2]
        ));
        assert!(!line::is_within(
            &stops,
            outbound.section(),
            &ids[3],
            &ids[2]
        ));

        let back = trip(TripDirection::Return, ids[3], ids[1]);
        assert!(line::is_within(&stops, back.section(), &ids[3], &ids[2]));
        assert!(!line::is_within(&stops, back.section(), &ids[2], &ids[3]));
        assert!(!line::is_within(&stops, back.section(), &ids[2], &ids[0]));
    }
}
